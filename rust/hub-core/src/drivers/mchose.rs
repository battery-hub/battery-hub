//! MCHOSE V9 Turbo+ wireless headset (3837:600A). Port of src/main/hid/drivers/mchose.js, of the
//! long-lived reader src/main/hid/headset_reader.py, and of the part of src/main/monitor.js that ran
//! it (upgrade-electron). The JS was ported from the user's working Python (hidapi) widget.
//!
//! The headset sends its battery frame on its own whenever the level or its state changes, and it
//! answers the same frame when asked the way MCHOSE's own app (M HUB, profile V9_TURBO) asks:
//! output report 0x55, 65 01, on the 0xFF90 collection (checked on the user's headset: asked, it
//! answered 55 65 1e 02, 30 % on battery).
//!
//! Frame layout (M HUB parseBatteryReport):
//!   55 65 <level> <state>   state 2 on battery, 3 charging, 4 full, 0x1A asleep or off (level 0)
//! Other 55 xx frames (settings, audio mode) are not battery. 3837:6008 is the headset's dock (no
//! battery in M HUB); 3837:6009 is the headset on its USB cable.
//!
//! The headset is read by a listener ([`spawn_reader`]) instead of polls: it only pushes a frame
//! when the battery changes or it is power-cycled, and powering on re-enumerates the USB dongle,
//! which invalidates any HID handle opened beforehand. The Electron app ran the Python reader as a
//! subprocess and read its JSON events; here the same loop runs on a thread with a [`Hid`] of its
//! own (handles stay on the thread that opened them), and the events come to a callback.
//!
//! Robustness detail learned from live testing: when the headset is power-cycled, at least one
//! collection (e.g. usage page 0xFF22) starts failing every read, while the real battery frame
//! arrives on a different one. So a read error on one collection is skipped, not taken for a
//! disconnect; the reader only starts over when the dongle disappears from the device list. (The
//! Python kept the failing handle and read it again each pass; the `Hid` closes a handle whose read
//! failed and opens it again on the next read, which also skips it while it fails.)
//!
//! On its USB cable the headset shows up as a device of its own, 3837:6009 "MCHOSE V9 Turbo+
//! HEADSET" (seen on hardware), and leaves the dongle, which then reports it off. So while that
//! device is there the headset is charging: "cable" is sent instead of "off", and "uncabled" when
//! it is pulled out.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::exchange::pad;
use super::Driver;
use crate::system::usb_watch;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

pub const VENDOR_ID: u16 = 0x3837;
pub const PRODUCT_ID: u16 = 0x600a;
/// The headset on its USB cable.
pub const CABLE_PRODUCT_ID: u16 = 0x6009;
const BATTERY_PAGE: u16 = 0xff90;
const ASLEEP: u8 = 0x1a;
/// M HUB's battery request: report 0x55, command 0x65, 1, padded to the 64-byte report.
const POLL: [u8; 3] = [0x55, 0x65, 0x01];
const POLL_LENGTH: usize = 64;
const POLL_EVERY_S: f64 = 60.0;
/// The dongle says "off" about a second before Windows shows the headset on its cable (seen on
/// hardware), so "off" waits this long for the cable before it is passed on.
const OFF_GRACE_S: f64 = 3.0;
/// A headset that is off, or resting in its charging base, may not answer at all (seen on hardware:
/// nothing in 20 s while docked). An answer takes under a second, so after ANSWER_WAIT_S with none
/// the question is asked again RETRY_S later, and a second silence counts as "off". Otherwise the
/// app kept showing the last level as if it were current.
const ANSWER_WAIT_S: f64 = 3.0;
const RETRY_S: f64 = 5.0;
/// The pause while the dongle isn't there.
const ABSENT_SLEEP_S: f64 = 2.0;
/// How often the reader checks the dongle is still there (and the cable).
const ENUM_CHECK_S: f64 = 2.0;
/// How long a list of the dongle's collections stands while Windows reports no USB change. Asking for
/// it makes Windows look at every HID device: done every 2 s, it was three quarters of the CPU time
/// the whole app used.
const LIST_STANDS_S: f64 = 60.0;
/// The pause between passes over the collections: longer after one gave a frame.
const AFTER_READ_SLEEP_S: f64 = 0.4;
const IDLE_SLEEP_S: f64 = 0.15;
/// Sent instead of the reader's first event when HID can't be started at all (the Python reader
/// gave up the same way when its hid module was missing).
const UNAVAILABLE: &str = "unavailable";

pub struct Mchose;

/// Turn one raw input frame into a reading, or `None` if it isn't a usable battery frame.
pub fn parse_frame(arr: &[u8]) -> Option<Reading> {
    if arr.len() < 4 || arr[0] != 0x55 || arr[1] != 0x65 {
        return None;
    }
    let (level, state) = (arr[2], arr[3]);
    if level == 0 || state == ASLEEP {
        return None;
    }
    if !(2..=4).contains(&state) || level > 100 {
        return None;
    }
    Some(Reading::new(level, state == 3))
}

impl Driver for Mchose {
    fn id(&self) -> &'static str {
        "mchose"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR_ID && d.product_id == PRODUCT_ID
    }

    /// Never polled: [`spawn_reader`] reads it.
    fn read_battery(&self, _hid: &mut Hid, _d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        Err("read by its listener".into())
    }

    fn event_driven(&self) -> bool {
        true
    }
}

/// What the reader says (one JSON line each from the Python reader).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadsetEvent {
    /// The reader is running.
    Ready,
    /// A battery frame: state 3 is charging, 4 full. Sent when the level or state changes, and again
    /// after the dongle came back.
    Battery { capacity: u8, charging: bool, full: bool },
    /// "connected": the dongle is there (again). "disconnected": it is not. "off": the headset
    /// didn't answer twice in a row, or the dongle said it is off and the cable didn't show up within
    /// 3 s. "cable": the headset is on its USB cable (charging). "uncabled": it was pulled out (an
    /// "off" the dongle said meanwhile follows). "unavailable": HID couldn't be started, and the
    /// reader has ended.
    Status(String),
}

/// What the reader last told the app (Python `last_emitted`). "cable" and "uncabled" don't count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last {
    Nothing,
    Connected,
    Disconnected,
    Off,
    /// (level, state) of the last battery frame passed on.
    Battery(u8, u8),
}

/// The system as the reader loop sees it: the clock, the stop request, the event sink and the HID
/// calls. A trait so the tests can drive the loop with a simulated clock and device.
trait ReaderIo {
    /// Seconds on a monotonic clock.
    fn now(&mut self) -> f64;
    /// time.sleep; false when the reader was asked to stop meanwhile.
    fn sleep(&mut self, secs: f64) -> bool;
    fn stopping(&self) -> bool;
    fn emit(&mut self, event: HeadsetEvent);
    /// hid.enumerate(VENDOR_ID, product_id): (path, usage page) of each collection.
    fn enumerate(&mut self, product_id: u16) -> Vec<(CString, u16)>;
    fn open(&mut self, path: &CStr) -> Res<()>;
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<()>;
    /// A non-blocking read: the next input report, or an empty vec when none is waiting.
    fn read(&mut self, path: &CStr) -> Res<Vec<u8>>;
    fn close(&mut self, path: &CStr);
}

/// The reader's state across passes (Python `run()` locals and `state`).
struct Reader {
    last_emitted: Last,
    /// When the dongle was last looked for. Starts long ago, as Python's 0.0 does.
    last_enum_check: f64,
    /// The headset is on its USB cable; `None` until the first look.
    cabled: Option<bool>,
    /// The dongle's last word was "headset off".
    off: bool,
    /// When that "off" came, while it waits to see if the cable shows up.
    off_since: Option<f64>,
}

fn status(io: &mut impl ReaderIo, state: &str) {
    io.emit(HeadsetEvent::Status(state.to_string()));
}

/// Open every collection of the dongle; one that can't be opened is left out.
fn open_all(io: &mut impl ReaderIo) -> Vec<(CString, u16)> {
    let mut handles = Vec::new();
    for (path, page) in io.enumerate(PRODUCT_ID) {
        if io.open(&path).is_ok() {
            handles.push((path, page));
        }
    }
    handles
}

/// Ask for the battery on the 0xFF90 collection; the answer comes in like any battery frame.
fn ask(io: &mut impl ReaderIo, handles: &[(CString, u16)]) {
    let poll = pad(&POLL, POLL_LENGTH);
    for (path, page) in handles {
        if *page == BATTERY_PAGE {
            let _ = io.write(path, &poll);
        }
    }
}

impl Reader {
    fn new() -> Self {
        Reader { last_emitted: Last::Nothing, last_enum_check: f64::NEG_INFINITY, cabled: None, off: false, off_since: None }
    }

    fn update_cable(&mut self, io: &mut impl ReaderIo) {
        let now = !io.enumerate(CABLE_PRODUCT_ID).is_empty();
        if Some(now) == self.cabled {
            return;
        }
        let was = self.cabled;
        self.cabled = Some(now);
        if now {
            status(io, "cable");
        } else if was.is_some() {
            status(io, "uncabled");
            // what the dongle said while the cable was in, held back until now
            if self.off {
                status(io, "off");
                self.last_emitted = Last::Off;
            }
        }
    }

    /// The inner loop: keep the same handles open and read them all, ask every minute, and look for
    /// the dongle every 2 s. Returns true when asked to stop, false when the dongle is gone.
    fn listen(&mut self, io: &mut impl ReaderIo, handles: &[(CString, u16)]) -> bool {
        let mut last_ask = f64::NEG_INFINITY; // Python 0.0: a question is due at once
        let mut waiting = false; // an asked question has had no 55 65 answer yet
        let mut misses = 0u32;
        loop {
            if io.stopping() {
                return true;
            }
            if waiting && io.now() - last_ask >= ANSWER_WAIT_S {
                waiting = false;
                misses += 1;
                if misses == 1 {
                    last_ask = io.now() - POLL_EVERY_S + RETRY_S; // ask once more soon
                } else if self.cabled != Some(true) && self.last_emitted != Last::Off {
                    self.off = true;
                    status(io, "off");
                    self.last_emitted = Last::Off;
                }
            }
            if io.now() - last_ask >= POLL_EVERY_S {
                last_ask = io.now();
                waiting = true;
                ask(io, handles);
            }
            let mut got_read = false;
            for (path, _page) in handles {
                // a collection that went bad after a power-cycle: skip it, keep the others
                let Ok(data) = io.read(path) else { continue };
                if data.is_empty() {
                    continue;
                }
                got_read = true;
                // 55 65 <level> <state>; other 55 xx frames (settings, audio mode) are not battery
                if data.len() >= 4 && data[0] == 0x55 && data[1] == 0x65 {
                    let (level, state) = (data[2], data[3]);
                    waiting = false;
                    misses = 0;
                    if level == 0 || state == ASLEEP {
                        // on its cable the headset leaves the dongle: charging, not off
                        if !self.off {
                            self.off_since = Some(io.now());
                        }
                        self.off = true;
                    } else if (2..=4).contains(&state) && level <= 100 {
                        let was_off = self.off;
                        self.off = false;
                        self.off_since = None;
                        let key = Last::Battery(level, state);
                        if self.last_emitted != key {
                            io.emit(HeadsetEvent::Battery { capacity: level, charging: state == 3, full: state == 4 });
                            self.last_emitted = key;
                        }
                        if was_off {
                            last_ask = f64::NEG_INFINITY; // back on: ask again soon for a settled level
                        }
                    }
                }
            }

            // A "headset off" from the dongle, once the cable has had its chance to show up.
            if self.off_since.is_some() {
                self.update_cable(io);
                if self.cabled == Some(true) || !self.off {
                    self.off_since = None;
                } else if self.off_since.is_some_and(|since| io.now() - since >= OFF_GRACE_S) {
                    self.off_since = None;
                    if self.last_emitted != Last::Off {
                        status(io, "off");
                        self.last_emitted = Last::Off;
                    }
                }
            }

            // Only start over when the dongle genuinely disappears.
            let now = io.now();
            if now - self.last_enum_check > ENUM_CHECK_S {
                self.last_enum_check = now;
                self.update_cable(io);
                if io.enumerate(PRODUCT_ID).is_empty() {
                    return false; // -> the outer loop closes the handles and waits for it
                }
            }

            if !io.sleep(if got_read { AFTER_READ_SLEEP_S } else { IDLE_SLEEP_S }) {
                return true;
            }
        }
    }
}

/// headset_reader.py `run()`, until asked to stop.
fn run(io: &mut impl ReaderIo) {
    io.emit(HeadsetEvent::Ready);
    let mut reader = Reader::new();
    while !io.stopping() {
        reader.update_cable(io);
        let handles = open_all(io);
        if handles.is_empty() {
            if reader.last_emitted != Last::Disconnected {
                status(io, "disconnected");
                reader.last_emitted = Last::Disconnected;
            }
            if !io.sleep(ABSENT_SLEEP_S) {
                return;
            }
            continue;
        }

        // The headset only speaks when something changes, so say the dongle is back rather than
        // leaving the app showing "not connected" until the next battery change.
        if matches!(reader.last_emitted, Last::Nothing | Last::Disconnected) {
            status(io, "connected");
            reader.last_emitted = Last::Connected;
        }

        let stopped = reader.listen(io, &handles);
        for (path, _page) in &handles {
            io.close(path);
        }
        if stopped {
            return;
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The stop request and the running flag, shared by the reader thread and its handle.
struct Control {
    stop: Mutex<bool>,
    wake: Condvar,
    running: AtomicBool,
}

impl Control {
    fn stopping(&self) -> bool {
        *lock(&self.stop)
    }

    fn request_stop(&self) {
        *lock(&self.stop) = true;
        self.wake.notify_all();
    }

    /// Sleep `secs`, waking early when asked to stop; true when the whole time passed.
    fn sleep(&self, secs: f64) -> bool {
        let deadline = Instant::now() + Duration::from_secs_f64(secs.max(0.0));
        let mut stop = lock(&self.stop);
        while !*stop {
            let now = Instant::now();
            if now >= deadline {
                return true;
            }
            stop = self.wake.wait_timeout(stop, deadline - now).unwrap_or_else(PoisonError::into_inner).0;
        }
        false
    }
}

/// Clears the running flag when the reader thread ends, however it ends.
struct RunningFlag(Arc<Control>);

impl Drop for RunningFlag {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

/// The last list of one product's collections.
struct Listed {
    /// [`usb_watch::changes`] before it was asked for.
    changes: Option<u64>,
    at: f64,
    list: Vec<(CString, u16)>,
}

impl Listed {
    /// Whether it still stands. Without Windows reporting changes it never does.
    fn stands(&self, changes: Option<u64>, now: f64) -> bool {
        changes.is_some() && self.changes == changes && now - self.at < LIST_STANDS_S
    }
}

/// The reader thread's view of the real system: its own `Hid`, for the handles and for the list of
/// the dongle's collections (about 50 ms here against 120 ms for a full `Hid::list`).
///
/// The `Hid`'s reads don't wait (Python's set_nonblocking), so nearly every handle has a read
/// pending. Dropping the `Hid` when the reader ends leaves those open until the process ends
/// (closing them under the kernel would corrupt the heap, see hid.rs) and closes the others: a few
/// handles per reader started.
struct Live<F> {
    control: Arc<Control>,
    epoch: Instant,
    on_event: F,
    hid: Hid,
    listed: HashMap<u16, Listed>,
}

impl<F: Fn(HeadsetEvent)> Live<F> {
    fn new(control: Arc<Control>, on_event: F) -> Option<Self> {
        match Hid::new() {
            Ok(hid) => Some(Live { control, epoch: Instant::now(), on_event, hid, listed: HashMap::new() }),
            Err(_) => {
                on_event(HeadsetEvent::Status(UNAVAILABLE.into()));
                None
            }
        }
    }
}

impl<F: Fn(HeadsetEvent)> ReaderIo for Live<F> {
    fn now(&mut self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    fn sleep(&mut self, secs: f64) -> bool {
        self.control.sleep(secs)
    }

    fn stopping(&self) -> bool {
        self.control.stopping()
    }

    /// Nothing more is passed on once a stop was asked for.
    fn emit(&mut self, event: HeadsetEvent) {
        if !self.stopping() {
            (self.on_event)(event);
        }
    }

    /// An enumeration error reads as "nothing there" (hidapi's C enumeration can't tell the two apart).
    fn enumerate(&mut self, product_id: u16) -> Vec<(CString, u16)> {
        let (changes, at) = (usb_watch::changes(), self.now());
        if let Some(last) = self.listed.get(&product_id).filter(|l| l.stands(changes, at)) {
            return last.list.clone();
        }
        let list = self.hid.paths_of(VENDOR_ID, product_id).unwrap_or_default();
        self.listed.insert(product_id, Listed { changes, at, list: list.clone() });
        list
    }

    fn open(&mut self, path: &CStr) -> Res<()> {
        self.hid.acquire(path)
    }

    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        self.hid.write(path, bytes).map(|_| ())
    }

    fn read(&mut self, path: &CStr) -> Res<Vec<u8>> {
        self.hid.read(path, 0)
    }

    fn close(&mut self, path: &CStr) {
        self.hid.drop_handle(path);
    }
}

/// How long a stop waits for the reader's thread.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// A running headset reader (monitor.js kept the Python process for it). Dropping the handle stops
/// the reader too, so a reader can never be left running with nothing able to stop it.
pub struct ReaderHandle {
    control: Arc<Control>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl ReaderHandle {
    /// Stop the reader and wait until its thread has ended. It notices at once while it
    /// pauses, which is most of the time, and otherwise right after the HID call it is in (a write
    /// gives up after 1 s). One stuck in a call is left behind after [`STOP_WAIT`]; it ends when the
    /// call returns. Called from the reader's own callback, it only asks.
    pub fn stop(&self) {
        self.control.request_stop();
        let thread = lock(&self.thread).take();
        if let Some(thread) = thread {
            if thread.thread().id() != std::thread::current().id() {
                let since = Instant::now();
                while !thread.is_finished() && since.elapsed() < STOP_WAIT {
                    std::thread::sleep(Duration::from_millis(2));
                }
                if thread.is_finished() {
                    let _ = thread.join();
                }
            }
        }
    }

    /// Whether the reader thread is still running (monitor.js `isActive`). It ends when stopped, or
    /// on its own when HID can't be started.
    pub fn is_running(&self) -> bool {
        self.control.running.load(Ordering::SeqCst)
    }
}

impl Drop for ReaderHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start the MCHOSE V9 Turbo+ reader on a thread of its own. `on_event` is called on that thread:
/// first [`HeadsetEvent::Ready`], then battery levels and status changes as headset_reader.py sent
/// them. The reader finds the dongle by itself and keeps going while it comes and goes.
pub fn spawn_reader(on_event: impl Fn(HeadsetEvent) + Send + 'static) -> ReaderHandle {
    spawn_with(move |control| Live::new(control, on_event))
}

fn spawn_with<I: ReaderIo + 'static>(make: impl FnOnce(Arc<Control>) -> Option<I> + Send + 'static) -> ReaderHandle {
    let control = Arc::new(Control { stop: Mutex::new(false), wake: Condvar::new(), running: AtomicBool::new(true) });
    let shared = Arc::clone(&control);
    let spawned = std::thread::Builder::new().name("mchose-headset".into()).spawn(move || {
        let _running = RunningFlag(Arc::clone(&shared));
        // A panic ends this reader; the poller starts a new one on its next poll.
        crate::reader::guard(|| {
            if let Some(mut io) = make(shared) {
                run(&mut io);
            }
        });
    });
    let thread = match spawned {
        Ok(thread) => Some(thread),
        Err(_) => {
            control.running.store(false, Ordering::SeqCst);
            None
        }
    };
    ReaderHandle { control, thread: Mutex::new(thread) }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::device::test_device;

    // ---------- the driver and its frame ----------

    /// 55 <cmd> <level> <state>
    fn frame(level: u8, state: u8) -> Vec<u8> {
        vec![0x55, 0x65, level, state]
    }

    #[test]
    fn mchose_matches_only_its_own_vid_pid() {
        assert!(Mchose.matches(&test_device(0x3837, 0x600a, "MCHOSE V9 Turbo+", &[])));
        assert!(!Mchose.matches(&test_device(0x3837, 0x0001, "", &[])));
        assert!(!Mchose.matches(&test_device(0x0000, 0x600a, "", &[])));
        assert!(!Mchose.matches(&test_device(0x3837, CABLE_PRODUCT_ID, "MCHOSE V9 Turbo+ HEADSET", &[])));
    }

    #[test]
    fn mchose_reads_the_level_and_the_headsets_own_charging_state() {
        assert_eq!(parse_frame(&frame(0x1e, 2)), Some(Reading::new(30, false)));
        assert_eq!(parse_frame(&frame(55, 3)).unwrap().charging, Some(true));
        assert_eq!(parse_frame(&frame(100, 4)), Some(Reading::new(100, false)));
        assert_eq!(parse_frame(&frame(2, 2)).unwrap().capacity, 2, "a low level is a level");
        assert_eq!(parse_frame(&pad(&frame(77, 2), 64)), Some(Reading::new(77, false)), "as the dongle sends it");
    }

    #[test]
    fn mchose_ignores_frames_that_are_not_battery_frames() {
        assert_eq!(parse_frame(&[0x56, 0x65, 87, 2]), None);
        assert_eq!(parse_frame(&[0x55, 0x11, 1, 0]), None, "55 11: audio mode, not battery");
        assert_eq!(parse_frame(&frame(87, 9)), None, "unknown state");
        assert_eq!(parse_frame(&frame(87, 1)), None, "unknown state");
        assert_eq!(parse_frame(&[0x55, 0x65, 87]), None, "short frame");
        assert_eq!(parse_frame(&[]), None);
    }

    #[test]
    fn mchose_asleep_or_off_is_not_a_level() {
        assert_eq!(parse_frame(&frame(0, 0x1a)), None);
        assert_eq!(parse_frame(&frame(40, 0x1a)), None);
        assert_eq!(parse_frame(&frame(0, 2)), None);
    }

    #[test]
    fn mchose_rejects_out_of_range_levels() {
        assert_eq!(parse_frame(&frame(101, 2)), None);
    }

    #[test]
    fn mchose_is_read_by_its_listener() {
        assert!(Mchose.event_driven());
        assert_eq!(crate::drivers::by_id("mchose").id(), "mchose");
        assert!(crate::drivers::by_id("mchose").event_driven());
    }

    // ---------- the reader loop, on a simulated clock and dongle ----------

    /// The dongle's collections as Windows lists them (seen on this PC).
    const COLLECTIONS: [(&str, u16); 6] =
        [("ff21", 0xff21), ("ff22", 0xff22), ("000c", 0x000c), ("000b", 0x000b), ("ff90", 0xff90), ("ff82", 0xff82)];

    struct Fake {
        t: f64,
        end: f64,
        events: Vec<(f64, HeadsetEvent)>,
        writes: Vec<(f64, String, Vec<u8>)>,
        /// 3837:600A is plugged in at that time.
        dongle: Box<dyn Fn(f64) -> bool>,
        /// 3837:6009 (the headset on its cable) is there at that time.
        cable: Box<dyn Fn(f64) -> bool>,
        /// What the headset answers a question asked at that time with: 55 65 <level> <state>.
        answer: Box<dyn Fn(f64) -> Option<(u8, u8)>>,
        answer_path: &'static str,
        /// Frames due on a collection: (time, path, frame).
        queue: Vec<(f64, String, Vec<u8>)>,
        /// Collections whose every read fails.
        broken: Vec<&'static str>,
        opened: usize,
        closed: usize,
    }

    fn fake(end: f64) -> Fake {
        Fake {
            t: 0.0,
            end,
            events: Vec::new(),
            writes: Vec::new(),
            dongle: Box::new(|_| true),
            cable: Box::new(|_| false),
            answer: Box::new(|_| None),
            answer_path: "ff90",
            queue: Vec::new(),
            broken: Vec::new(),
            opened: 0,
            closed: 0,
        }
    }

    fn battery_frame(level: u8, state: u8) -> Vec<u8> {
        pad(&[0x55, 0x65, level, state], 64)
    }

    impl ReaderIo for Fake {
        fn now(&mut self) -> f64 {
            self.t
        }
        fn sleep(&mut self, secs: f64) -> bool {
            self.t += secs;
            self.t < self.end
        }
        fn stopping(&self) -> bool {
            self.t >= self.end
        }
        fn emit(&mut self, event: HeadsetEvent) {
            self.events.push((self.t, event));
        }
        fn enumerate(&mut self, product_id: u16) -> Vec<(CString, u16)> {
            match product_id {
                PRODUCT_ID if (self.dongle)(self.t) => {
                    COLLECTIONS.iter().map(|(p, page)| (CString::new(*p).unwrap(), *page)).collect()
                }
                CABLE_PRODUCT_ID if (self.cable)(self.t) => vec![(CString::new("cable").unwrap(), 0xff00)],
                _ => Vec::new(),
            }
        }
        fn open(&mut self, _path: &CStr) -> Res<()> {
            if !(self.dongle)(self.t) {
                return Err("cannot open device".into());
            }
            self.opened += 1;
            Ok(())
        }
        fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
            if !(self.dongle)(self.t) {
                return Err(crate::hid::ERR_WRITE.into());
            }
            let path = path.to_string_lossy().into_owned();
            self.writes.push((self.t, path.clone(), bytes.to_vec()));
            if path == "ff90" && bytes[..3] == POLL {
                if let Some((level, state)) = (self.answer)(self.t) {
                    self.queue.push((self.t + 0.2, self.answer_path.to_string(), battery_frame(level, state)));
                }
            }
            Ok(())
        }
        fn read(&mut self, path: &CStr) -> Res<Vec<u8>> {
            let path = path.to_string_lossy();
            if !(self.dongle)(self.t) || self.broken.contains(&path.as_ref()) {
                return Err(crate::hid::ERR_READ.into());
            }
            match self.queue.iter().position(|(due, p, _)| *due <= self.t && *p == path) {
                Some(i) => Ok(self.queue.remove(i).2),
                None => Ok(Vec::new()),
            }
        }
        fn close(&mut self, _path: &CStr) {
            self.closed += 1;
        }
    }

    fn simulate(mut f: Fake) -> Fake {
        run(&mut f);
        f
    }

    fn st(state: &str) -> HeadsetEvent {
        HeadsetEvent::Status(state.into())
    }

    fn bat(capacity: u8, charging: bool, full: bool) -> HeadsetEvent {
        HeadsetEvent::Battery { capacity, charging, full }
    }

    fn events(f: &Fake) -> Vec<HeadsetEvent> {
        f.events.iter().map(|(_, e)| e.clone()).collect()
    }

    fn time_of(f: &Fake, event: &HeadsetEvent) -> f64 {
        f.events.iter().find(|(_, e)| e == event).map(|(t, _)| *t).unwrap()
    }

    fn write_times(f: &Fake) -> Vec<f64> {
        f.writes.iter().map(|(t, _, _)| *t).collect()
    }

    fn within(t: f64, from: f64, to: f64) -> bool {
        (from..=to).contains(&t)
    }

    #[test]
    fn a_headset_on_battery_is_asked_at_once_and_then_every_minute() {
        let mut f = fake(130.0);
        f.answer = Box::new(|_| Some((0x1e, 2)));
        let f = simulate(f);
        assert_eq!(events(&f), [HeadsetEvent::Ready, st("connected"), bat(30, false, false)]);
        let times = write_times(&f);
        assert_eq!(times.len(), 3, "{times:?}");
        assert_eq!(times[0], 0.0);
        assert!(within(times[1], 60.0, 60.5) && within(times[2], 120.0, 121.0), "{times:?}");
        // Only the 0xFF90 collection is asked, with M HUB's 64-byte request.
        for (_, path, bytes) in &f.writes {
            assert_eq!(path, "ff90");
            assert_eq!(bytes.len(), 64);
            assert_eq!(bytes[..3], [0x55, 0x65, 0x01]);
            assert!(bytes[3..].iter().all(|b| *b == 0));
        }
        assert_eq!(f.opened, 6, "every collection opened once");
    }

    #[test]
    fn a_new_level_or_state_is_passed_on_once() {
        let mut f = fake(200.0);
        f.answer = Box::new(|t| Some(if t < 50.0 { (0x1e, 2) } else if t < 100.0 { (0x1e, 3) } else { (100, 4) }));
        let f = simulate(f);
        assert_eq!(events(&f), [HeadsetEvent::Ready, st("connected"), bat(30, false, false), bat(30, true, false), bat(100, false, true)]);
    }

    #[test]
    fn a_headset_that_never_answers_is_off_after_two_silent_questions() {
        let f = simulate(fake(75.0));
        assert_eq!(events(&f), [HeadsetEvent::Ready, st("connected"), st("off")]);
        // Asked at once, again 5 s after the first silence (3 s), then a minute after that.
        let times = write_times(&f);
        assert_eq!(times.len(), 3, "{times:?}");
        assert!(within(times[1], 7.9, 8.5) && within(times[2], 67.9, 68.6), "{times:?}");
        assert!(within(time_of(&f, &st("off")), 10.9, 11.6));
    }

    #[test]
    fn the_dongle_saying_off_is_passed_on_after_the_grace_for_the_cable() {
        let mut f = fake(30.0);
        f.answer = Box::new(|_| Some((0, 0x1a)));
        let f = simulate(f);
        assert_eq!(events(&f), [HeadsetEvent::Ready, st("connected"), st("off")]);
        assert!(within(time_of(&f, &st("off")), 3.2, 3.8));
    }

    #[test]
    fn asleep_with_a_level_is_off_too() {
        let mut f = fake(10.0);
        f.answer = Box::new(|_| Some((40, 0x1a)));
        assert_eq!(events(&simulate(f)), [HeadsetEvent::Ready, st("connected"), st("off")]);
    }

    #[test]
    fn on_its_cable_the_headset_is_charging_not_off_until_it_is_pulled_out() {
        let mut f = fake(20.0);
        f.answer = Box::new(|_| Some((0, 0x1a)));
        f.cable = Box::new(|t| (1.0..10.0).contains(&t));
        let f = simulate(f);
        assert_eq!(events(&f), [HeadsetEvent::Ready, st("connected"), st("cable"), st("uncabled"), st("off")]);
        assert!(within(time_of(&f, &st("cable")), 1.0, 1.3));
        assert!(within(time_of(&f, &st("uncabled")), 10.0, 12.5));
    }

    #[test]
    fn a_headset_already_on_its_cable_is_never_called_off() {
        let mut f = fake(80.0);
        f.cable = Box::new(|_| true);
        let silent = simulate(f);
        assert_eq!(events(&silent), [HeadsetEvent::Ready, st("cable"), st("connected")]);
        let mut f = fake(30.0);
        f.cable = Box::new(|_| true);
        f.answer = Box::new(|_| Some((0, 0x1a)));
        assert_eq!(events(&simulate(f)), [HeadsetEvent::Ready, st("cable"), st("connected")]);
    }

    #[test]
    fn back_on_after_off_the_level_comes_and_is_asked_again() {
        let mut f = fake(40.0);
        f.answer = Box::new(|t| (t >= 20.0).then_some((0x1e, 2)));
        f.queue.push((20.0, "ff21".into(), battery_frame(0x1e, 2))); // the headset speaks when switched on
        let f = simulate(f);
        assert_eq!(events(&f), [HeadsetEvent::Ready, st("connected"), st("off"), bat(30, false, false)]);
        let times = write_times(&f);
        assert_eq!(times.len(), 3, "{times:?}");
        assert!(within(times[2], 20.0, 21.0), "asked again at once: {times:?}");
    }

    #[test]
    fn an_unplugged_dongle_is_disconnected_and_connected_again_when_it_is_back() {
        let mut f = fake(30.0);
        f.answer = Box::new(|_| Some((0x1e, 2)));
        f.dongle = Box::new(|t| !(10.0..20.0).contains(&t));
        let f = simulate(f);
        assert_eq!(
            events(&f),
            [HeadsetEvent::Ready, st("connected"), bat(30, false, false), st("disconnected"), st("connected"), bat(30, false, false)]
        );
        assert!(within(time_of(&f, &st("disconnected")), 10.0, 12.5));
        let reconnected = f.events.iter().filter(|(_, e)| *e == st("connected")).nth(1).unwrap().0;
        assert!(within(reconnected, 20.0, 22.0));
        assert_eq!(f.opened, 12, "every collection opened again");
        assert_eq!(f.closed, 12, "closed when the dongle went, and when the reader stopped");
    }

    #[test]
    fn a_dongle_missing_at_the_start_is_said_once_until_it_comes() {
        let mut f = fake(12.0);
        f.dongle = Box::new(|t| t >= 5.0);
        let f = simulate(f);
        assert_eq!(events(&f), [HeadsetEvent::Ready, st("disconnected"), st("connected")]);
        assert!(within(time_of(&f, &st("connected")), 5.0, 6.0));
    }

    #[test]
    fn a_collection_that_fails_every_read_is_skipped() {
        let mut f = fake(10.0);
        f.answer = Box::new(|_| Some((55, 2)));
        f.answer_path = "ff21";
        f.broken = vec!["ff22", "ff90"];
        let f = simulate(f);
        assert_eq!(events(&f), [HeadsetEvent::Ready, st("connected"), bat(55, false, false)]);
    }

    #[test]
    fn frames_that_are_not_battery_still_slow_the_pass_but_change_nothing() {
        let mut f = fake(10.0);
        f.queue.push((1.0, "ff82".into(), pad(&[0x55, 0x11, 0x01], 64)));
        f.queue.push((1.0, "ff21".into(), vec![0x55, 0x65, 50])); // too short
        f.queue.push((1.5, "ff21".into(), battery_frame(87, 9))); // unknown state: answers, no level
        let f = simulate(f);
        assert_eq!(events(&f), [HeadsetEvent::Ready, st("connected")], "an answer stops the silence counting");
        assert_eq!(write_times(&f), [0.0]);
    }

    #[test]
    fn the_loop_ends_as_soon_as_it_is_asked_to_stop() {
        let mut f = fake(0.0);
        run(&mut f);
        assert_eq!(events(&f), [HeadsetEvent::Ready]);
        assert!(f.writes.is_empty());
    }

    #[test]
    fn the_list_stands_until_windows_reports_a_change() {
        let listed = Listed { changes: Some(4), at: 10.0, list: Vec::new() };
        assert!(listed.stands(Some(4), 12.0));
        assert!(!listed.stands(Some(5), 12.0), "something came or went");
        assert!(!listed.stands(Some(4), 10.0 + LIST_STANDS_S), "now and then anyway");
        assert!(!listed.stands(None, 12.0), "nobody would tell");
        assert!(!Listed { changes: None, ..listed }.stands(None, 12.0));
    }

    // ---------- the thread ----------

    /// A system with no dongle, on the real clock, to try the thread and its stop.
    struct Quiet {
        control: Arc<Control>,
        epoch: Instant,
        events: mpsc::Sender<HeadsetEvent>,
    }

    impl ReaderIo for Quiet {
        fn now(&mut self) -> f64 {
            self.epoch.elapsed().as_secs_f64()
        }
        fn sleep(&mut self, secs: f64) -> bool {
            self.control.sleep(secs)
        }
        fn stopping(&self) -> bool {
            self.control.stopping()
        }
        fn emit(&mut self, event: HeadsetEvent) {
            let _ = self.events.send(event);
        }
        fn enumerate(&mut self, _product_id: u16) -> Vec<(CString, u16)> {
            Vec::new()
        }
        fn open(&mut self, _path: &CStr) -> Res<()> {
            Err("cannot open device".into())
        }
        fn write(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<()> {
            Err(crate::hid::ERR_WRITE.into())
        }
        fn read(&mut self, _path: &CStr) -> Res<Vec<u8>> {
            Ok(Vec::new())
        }
        fn close(&mut self, _path: &CStr) {}
    }

    fn quiet_reader() -> (ReaderHandle, mpsc::Receiver<HeadsetEvent>) {
        let (tx, rx) = mpsc::channel();
        let handle = spawn_with(move |control| Some(Quiet { control, epoch: Instant::now(), events: tx }));
        (handle, rx)
    }

    #[test]
    fn a_stopped_reader_ends_at_once_even_in_its_two_second_pause() {
        let (reader, rx) = quiet_reader();
        let wait = Duration::from_secs(2);
        assert_eq!(rx.recv_timeout(wait), Ok(HeadsetEvent::Ready));
        assert_eq!(rx.recv_timeout(wait), Ok(st("disconnected")));
        assert!(reader.is_running());
        let asked = Instant::now();
        reader.stop();
        assert!(asked.elapsed() < Duration::from_millis(500), "took {:?}", asked.elapsed());
        assert!(!reader.is_running());
        reader.stop(); // a second stop is harmless
    }

    #[test]
    fn a_reader_that_ends_on_its_own_is_no_longer_running() {
        let handle = spawn_with(|_control| None::<Quiet>);
        let deadline = Instant::now() + Duration::from_secs(2);
        while handle.is_running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!handle.is_running());
    }

    /// monitor.js had to make sure a stopped reader exiting late doesn't untrack its replacement;
    /// here each reader has its own handle.
    #[test]
    fn stopping_one_reader_leaves_its_replacement_running_and_dropping_a_handle_stops_its_reader() {
        let (first, _rx1) = quiet_reader();
        let (second, rx2) = quiet_reader();
        assert_eq!(rx2.recv_timeout(Duration::from_secs(2)), Ok(HeadsetEvent::Ready));
        first.stop();
        assert!(!first.is_running());
        assert!(second.is_running());
        let control = Arc::clone(&second.control);
        drop(second);
        assert!(!control.running.load(Ordering::SeqCst));
    }

    #[test]
    fn the_pause_wakes_when_a_stop_is_asked_from_another_thread() {
        let control = Arc::new(Control { stop: Mutex::new(false), wake: Condvar::new(), running: AtomicBool::new(true) });
        assert!(control.sleep(0.01), "the whole pause when nothing asks");
        let other = Arc::clone(&control);
        let started = Instant::now();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            other.request_stop();
        });
        assert!(!control.sleep(10.0));
        assert!(started.elapsed() < Duration::from_secs(2));
        stopper.join().unwrap();
        assert!(!control.sleep(1.0), "stays stopped");
    }
}
