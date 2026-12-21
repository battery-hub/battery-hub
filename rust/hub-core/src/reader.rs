//! The thread that talks to the devices, and what happens when it doesn't come back: the Rust side
//! of src/main/hid/hid-client.js.
//!
//! hidapi waits without a limit for some answers (a feature report, a device's name while listing),
//! so one broken device could hold the thread that owns the [`Hid`] for ever, and with it every
//! other card. The poller therefore hands each piece of work to a worker thread and waits only so
//! long:
//! - at `limit` the worker's `Hid` refuses further calls ([`Hid::set_deadline`]), so a read that is
//!   only slow ends by itself;
//! - [`GRACE`] later the worker is taken to be stuck inside Windows. It is left behind, still holding
//!   its handles (closing one under a running call isn't safe, see hid.rs), and the next piece of
//!   work gets a new worker. The device it was on is held back until that call has come back, and for
//!   a while after: a minute, twice as long each time in a row, so a broken device can't keep
//!   replacing the reader the others use.
//!
//! A panic while reading a device is caught here too: that read fails, the app goes on.

use std::cell::Cell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::hid::ERR_TIMED_OUT;
use crate::{log, Hid, Res};

/// From the limit until the worker counts as stuck: more than a write hidapi still waits for (1 s).
pub const GRACE: Duration = Duration::from_secs(3);
/// How long a device that got the worker stuck is left alone, doubled each time in a row.
const HOLD: Duration = Duration::from_secs(60);
const HOLD_MAX: Duration = Duration::from_secs(60 * 60);
/// A panic while reading a device.
pub const ERR_CRASHED: &str = "the device reader stopped";

thread_local! {
    static GUARDED: Cell<bool> = const { Cell::new(false) };
}

/// Whether a panic on this thread is caught ([`guard`]); the app's panic hook ends the process for
/// any other.
pub fn is_guarded() -> bool {
    GUARDED.with(Cell::get)
}

/// Run `f`; a panic in it comes back as `None`.
pub fn guard<T>(f: impl FnOnce() -> T) -> Option<T> {
    let before = GUARDED.with(|g| g.replace(true));
    let result = catch_unwind(AssertUnwindSafe(f)).ok();
    GUARDED.with(|g| g.set(before));
    result
}

/// What a worker works with: the [`Hid`], or a stand-in in the tests.
pub trait Session: Sized + 'static {
    fn open() -> Res<Self>;
    fn set_deadline(&mut self, at: Option<Instant>);
}

impl Session for Hid {
    fn open() -> Res<Self> {
        Hid::new()
    }
    fn set_deadline(&mut self, at: Option<Instant>) {
        Hid::set_deadline(self, at);
    }
}

type Job<S> = Box<dyn FnOnce(Res<&mut S>) + Send>;

/// Set when the call it belongs to has ended, however it ended.
struct Ended(Arc<AtomicBool>);
impl Drop for Ended {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct Hold {
    /// The call that got stuck has come back.
    ended: Arc<AtomicBool>,
    until: Instant,
    /// How often in a row.
    times: u32,
}

/// The poller's end: hands work to the worker, one piece at a time, and replaces a stuck one.
pub struct Reader<S: Session = Hid> {
    worker: Option<Sender<Job<S>>>,
    holds: HashMap<String, Hold>,
    grace: Duration,
    hold: Duration,
}

impl<S: Session> Default for Reader<S> {
    fn default() -> Self {
        Reader { worker: None, holds: HashMap::new(), grace: GRACE, hold: HOLD }
    }
}

impl<S: Session> Reader<S> {
    /// Whether `key` got a worker stuck and is still left alone.
    fn held(&self, key: &str) -> bool {
        self.holds.get(key).is_some_and(|h| !h.ended.load(Ordering::SeqCst) || Instant::now() < h.until)
    }

    /// As if `key` had got a worker stuck.
    #[cfg(test)]
    pub fn hold_for_test(&mut self, key: &str) {
        let hold = Hold { ended: Arc::default(), until: Instant::now() + HOLD_MAX, times: 1 };
        self.holds.insert(key.to_string(), hold);
    }

    /// Ask every device again whose stuck call has come back (a manual Refresh, a USB change).
    pub fn release_holds(&mut self) {
        for h in self.holds.values_mut() {
            h.until = Instant::now();
        }
    }

    /// Do `job` on the worker and wait for it, at most `limit` (and [`GRACE`]). `key` says what it
    /// is about: a device id, "list". The errors: [`ERR_TIMED_OUT`] when it took too long or `key` is
    /// held back for that, [`ERR_CRASHED`] when it panicked, else why HID can't be used.
    pub fn run<T: Send + 'static>(&mut self, key: &str, limit: Duration, job: impl FnOnce(&mut S) -> T + Send + 'static) -> Res<T> {
        if self.held(key) {
            return Err(ERR_TIMED_OUT.into());
        }
        let (tx, rx) = mpsc::channel::<Res<Option<T>>>();
        let ended = Arc::new(AtomicBool::new(false));
        let mark = Ended(ended.clone());
        let deadline = Instant::now() + limit;
        self.send(Box::new(move |session| {
            let _mark = mark;
            let _ = tx.send(session.map(|s| {
                s.set_deadline(Some(deadline));
                let result = guard(|| job(s));
                s.set_deadline(None);
                result
            }));
        }))?;
        match rx.recv_timeout(limit + self.grace) {
            Ok(Ok(Some(result))) => {
                self.holds.remove(key);
                Ok(result)
            }
            Ok(Ok(None)) => {
                log::error(&format!("reading {key} crashed; the device is left out until the next try"));
                self.worker = None;
                Err(ERR_CRASHED.into())
            }
            Ok(Err(no_hid)) => {
                self.worker = None;
                Err(no_hid)
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.worker = None;
                Err(ERR_CRASHED.into())
            }
            Err(RecvTimeoutError::Timeout) => {
                log::error(&format!("device reader replaced: {key} did not come back"));
                self.worker = None; // it ends once the call it is in returns
                let times = self.holds.get(key).map_or(0, |h| h.times);
                let wait = self.hold.saturating_mul(1u32 << times.min(16)).min(HOLD_MAX);
                self.holds.insert(key.to_string(), Hold { ended, until: Instant::now() + wait, times: times + 1 });
                Err(ERR_TIMED_OUT.into())
            }
        }
    }

    fn send(&mut self, job: Job<S>) -> Res<()> {
        let worker = match &self.worker {
            Some(w) => w,
            None => {
                let (tx, rx) = mpsc::channel::<Job<S>>();
                std::thread::Builder::new()
                    .name("hid".into())
                    .spawn(move || {
                        // Opening lists the devices, which can get stuck like any other call: the
                        // first job's limit covers it.
                        let mut session = None;
                        for job in rx {
                            if session.is_none() {
                                match S::open() {
                                    Ok(s) => session = Some(s),
                                    Err(e) => {
                                        job(Err(e));
                                        return;
                                    }
                                }
                            }
                            if let Some(s) = session.as_mut() {
                                job(Ok(s));
                            }
                        }
                    })
                    .map_err(|e| format!("HID unavailable: {e}"))?;
                self.worker.insert(tx)
            }
        };
        worker.send(job).map_err(|_| ERR_CRASHED.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    /// Counts how often it was opened, per test (each test has its own type).
    struct Fake<const N: usize> {
        opened: usize,
        deadline: Option<Instant>,
    }
    static OPENED: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];

    impl<const N: usize> Session for Fake<N> {
        fn open() -> Res<Self> {
            if N == 7 {
                return Err("HID unavailable: no".into());
            }
            Ok(Fake { opened: OPENED[N].fetch_add(1, Ordering::SeqCst) + 1, deadline: None })
        }
        fn set_deadline(&mut self, at: Option<Instant>) {
            self.deadline = at;
        }
    }

    const MS: Duration = Duration::from_millis(1);
    const LONG: Duration = Duration::from_secs(20);

    fn reader<const N: usize>(grace: Duration, hold: Duration) -> Reader<Fake<N>> {
        Reader { grace, hold, ..Default::default() }
    }

    #[test]
    fn one_worker_does_all_the_work_and_knows_its_deadline() {
        let mut r = reader::<0>(LONG, LONG);
        assert_eq!(r.run("a", LONG, |s| s.opened), Ok(1));
        assert_eq!(r.run("b", LONG, |s| s.opened), Ok(1), "the same one");
        assert_eq!(r.run("b", LONG, |s| s.deadline.is_some_and(|d| d > Instant::now())), Ok(true));
    }

    #[test]
    fn a_stuck_device_costs_its_own_time_only() {
        let mut r = reader::<1>(MS * 20, Duration::ZERO);
        let (free, stuck) = mpsc::channel::<()>();
        let (back, returned) = mpsc::channel::<()>();
        let got = r.run("bad", MS * 20, move |_| {
            let _ = stuck.recv();
            let _ = back.send(());
        });
        assert_eq!(got, Err(ERR_TIMED_OUT.into()));
        // the others go on with a new worker
        assert_eq!(r.run("good", LONG, |s| s.opened), Ok(2));
        // the bad one isn't asked while its call is still running, not even after a Refresh
        r.release_holds();
        assert_eq!(r.run("bad", LONG, |s| s.opened), Err(ERR_TIMED_OUT.into()));
        free.send(()).unwrap();
        returned.recv().unwrap();
        let since = Instant::now();
        while r.held("bad") && since.elapsed() < LONG {
            std::thread::sleep(MS);
        }
        assert_eq!(r.run("bad", LONG, |s| s.opened), Ok(2), "asked again, on the worker the others use");
        assert!(r.holds.is_empty(), "an answer starts the count over");
    }

    #[test]
    fn a_device_that_keeps_getting_stuck_is_left_alone_longer() {
        let mut r = reader::<2>(MS, LONG);
        let mut waits = Vec::new();
        for _ in 0..3 {
            let (free, stuck) = mpsc::channel::<()>();
            assert!(r
                .run("bad", MS, move |_| {
                    let _ = stuck.recv();
                })
                .is_err());
            let h = &r.holds["bad"];
            waits.push(h.until.saturating_duration_since(Instant::now()).as_secs_f64() / LONG.as_secs_f64());
            drop(free);
            let since = Instant::now();
            while !r.holds["bad"].ended.load(Ordering::SeqCst) && since.elapsed() < LONG {
                std::thread::sleep(MS);
            }
            assert!(r.held("bad"), "back, but still left alone");
            r.release_holds();
            assert!(!r.held("bad"));
        }
        for (wait, times) in waits.iter().zip([1.0, 2.0, 4.0]) {
            assert!((wait - times).abs() < 0.5, "{waits:?}");
        }
    }

    #[test]
    fn a_panic_fails_that_read_only() {
        let mut r = reader::<3>(LONG, LONG);
        assert_eq!(r.run("bad", LONG, |_| -> u8 { panic!("a test's own panic") }), Err(ERR_CRASHED.into()));
        assert_eq!(r.run("bad", LONG, |s| s.opened), Ok(2), "asked again, on a new worker");
        assert!(!is_guarded());
        assert_eq!(guard(is_guarded), Some(true));
    }

    #[test]
    fn without_hid_every_read_says_so() {
        let mut r = reader::<7>(LONG, LONG);
        for _ in 0..2 {
            assert_eq!(r.run("a", LONG, |s| s.opened), Err("HID unavailable: no".into()));
        }
    }
}
