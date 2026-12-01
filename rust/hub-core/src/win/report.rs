//! HID reports on a handle of their own: the port of three PowerShell helpers of the Electron app
//! (src/main/hid on upgrade-electron), for the calls node-hid doesn't have:
//! - get-input-report.ps1 asks for one input report with HidD_GetInputReport (drivers::elecom,
//!   drivers::pulse3d);
//! - input-report.ps1 writes one request with WriteFile, then asks for an input report every 50 ms
//!   (drivers::audeze);
//! - output-report.ps1 sends output reports with HidD_SetOutputReport, a USB control transfer, which
//!   some receivers need when they ignore the same report sent as a plain write (drivers::compx).
//!
//! Each script opened the collection itself (CreateFile with read and write access, sharing read
//! and write, no flags), made its calls and closed it. So whatever happened, the app's long-lived
//! handle on the collection (hid.rs), and the input reports queued on it, were left alone; a reply
//! arrives as an input report on every open handle, so the caller reads it on its own. The Electron
//! app killed a script that ran past its time (6 s in every driver), which also ended a call stuck
//! in the driver.
//!
//! [`OwnHandle`] makes the same calls on the same kind of handle. The handle lives on a worker
//! thread of its own, which opens it, makes the calls one at a time and closes it. The caller gives
//! the whole exchange a time limit and waits for each answer until it runs out. A call still running
//! then is cancelled (CancelSynchronousIo, which is what ending the script did to it) and reported
//! as [`Failure::TimedOut`], and nothing more is asked on that handle. The worker closes the handle
//! only after its last call has returned, so the handle is never closed with an I/O pending on it
//! (see hid.rs), even when a driver never finishes the call: the worker then stays blocked in it,
//! with the handle open.

// Without Windows nothing is ever opened, so the calls' buffers are only read by the tests.
#![cfg_attr(not(windows), allow(dead_code))]

use std::ffi::CStr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Why a call on an [`OwnHandle`] came to nothing: the cases the drivers tell apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The collection couldn't be opened (the scripts' exit code 2).
    CannotOpen,
    /// Windows refused the call (for input-report.ps1's write, its exit code 3).
    Refused,
    /// The exchange's time ran out, with this call still running or before it started: the
    /// Electron app had killed the script by then.
    TimedOut,
}

/// One call on the handle, with its buffer.
enum Call {
    /// WriteFile of the whole buffer.
    Write(Vec<u8>),
    /// HidD_GetInputReport into the buffer, which holds the report id at [0].
    GetInputReport(Vec<u8>),
    /// HidD_SetOutputReport of the whole buffer.
    SetOutputReport(Vec<u8>),
}

/// The handle the worker holds: the Win32 calls on a real one, or a stand-in in the tests.
/// Dropping it closes it.
trait Device {
    /// Make the call and wait for it. The buffer comes back (filled in, for an input report) when
    /// the call worked; `None` when it failed.
    fn call(&mut self, call: Call) -> Option<Vec<u8>>;
}

/// How a call that ran out of time is stopped: CancelSynchronousIo on the worker thread.
type Cancel = fn(&JoinHandle<()>);

/// A HID collection opened for one exchange, with a time limit for all of it (see the module docs).
/// Dropping it lets the worker close the handle once no call is running on it.
pub struct OwnHandle {
    calls: Sender<Call>,
    answers: Receiver<Option<Vec<u8>>>,
    worker: JoinHandle<()>,
    cancel: Cancel,
    deadline: Instant,
    /// A call ran out of time and may still be running: nothing more is asked.
    stuck: bool,
}

impl OwnHandle {
    /// Open `path` as the scripts did, for an exchange that may take `limit` in all, the open
    /// included.
    pub fn open(path: &CStr, limit: Duration) -> Result<OwnHandle, Failure> {
        let path = path.to_string_lossy().into_owned();
        start(move || imp::open(&path), imp::cancel, limit)
    }

    /// WriteFile of `report` as it is (input-report.ps1 wrote its whole request buffer).
    pub fn write(&mut self, report: &[u8]) -> Result<(), Failure> {
        self.ask(Call::Write(report.to_vec())).map(|_| ())
    }

    /// HidD_GetInputReport for report `report_id` into a `length`-byte buffer: the whole buffer
    /// comes back, report id at [0], zeros where the device filled nothing in, as the scripts
    /// printed it.
    pub fn get_input_report(&mut self, report_id: u8, length: usize) -> Result<Vec<u8>, Failure> {
        let mut buffer = vec![0u8; length.max(1)];
        buffer[0] = report_id;
        self.ask(Call::GetInputReport(buffer))
    }

    /// HidD_SetOutputReport of `report` as it is: output-report.ps1 passed each report with its own
    /// length, unpadded (Windows refuses one shorter than the collection's output reports).
    pub fn send_output_report(&mut self, report: &[u8]) -> Result<(), Failure> {
        self.ask(Call::SetOutputReport(report.to_vec())).map(|_| ())
    }

    /// What is left of the exchange's time.
    pub fn time_left(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    fn ask(&mut self, call: Call) -> Result<Vec<u8>, Failure> {
        let left = self.time_left();
        if self.stuck || left.is_zero() {
            return Err(Failure::TimedOut);
        }
        if self.calls.send(call).is_err() {
            return Err(Failure::Refused); // the worker ended (it only does when it can't go on)
        }
        match self.answers.recv_timeout(left) {
            Ok(Some(answer)) => Ok(answer),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => Err(Failure::Refused),
            Err(RecvTimeoutError::Timeout) => {
                self.stuck = true;
                (self.cancel)(&self.worker);
                Err(Failure::TimedOut)
            }
        }
    }
}

/// Start the worker: it opens the device with `open`, then makes the calls it is sent until the
/// `OwnHandle` is dropped, and drops (closes) the device only after its last call returned.
fn start<D: Device>(open: impl FnOnce() -> Option<D> + Send + 'static, cancel: Cancel, limit: Duration) -> Result<OwnHandle, Failure> {
    let deadline = Instant::now() + limit;
    let (calls, incoming) = mpsc::channel::<Call>();
    let (outgoing, answers) = mpsc::channel::<Option<Vec<u8>>>();
    let worker = std::thread::Builder::new()
        .name("hid-own-handle".into())
        .spawn(move || {
            let Some(mut device) = open() else {
                let _ = outgoing.send(None);
                return;
            };
            if outgoing.send(Some(Vec::new())).is_err() {
                return; // the caller stopped waiting for the open; nothing runs on the handle
            }
            while let Ok(call) = incoming.recv() {
                let answer = device.call(call);
                if outgoing.send(answer).is_err() {
                    break;
                }
            }
            // `device` is dropped (closed) here, with no call running on it.
        })
        .map_err(|_| Failure::CannotOpen)?;
    match answers.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(Some(_)) => Ok(OwnHandle { calls, answers, worker, cancel, deadline, stuck: false }),
        Ok(None) | Err(RecvTimeoutError::Disconnected) => Err(Failure::CannotOpen),
        Err(RecvTimeoutError::Timeout) => {
            cancel(&worker);
            Err(Failure::TimedOut)
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::io::AsRawHandle;
    use std::ptr::addr_of_mut;
    use std::thread::JoinHandle;

    use windows::core::PCWSTR;
    use windows::Win32::Devices::HumanInterfaceDevice::{HidD_GetInputReport, HidD_SetOutputReport};
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::CancelSynchronousIo;

    use super::{Call, Device};
    use crate::win::wide;

    /// A collection opened the way the scripts opened it. Its calls are synchronous: each returns
    /// only once Windows is done with its buffer.
    pub struct File(HANDLE);

    /// `CreateFile(path, 0xC0000000, 3, null, 3, 0, null)`: read and write access, sharing read and
    /// write, OPEN_EXISTING, no flags.
    pub fn open(path: &str) -> Option<File> {
        let name = wide(path);
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .ok()?;
        Some(File(handle))
    }

    impl Device for File {
        fn call(&mut self, call: Call) -> Option<Vec<u8>> {
            // SAFETY: the handle is open and synchronous, and each buffer outlives its call.
            unsafe {
                match call {
                    Call::Write(report) => {
                        let mut written = 0u32;
                        WriteFile(self.0, Some(&report), Some(addr_of_mut!(written)), None).ok()?;
                        Some(report)
                    }
                    Call::GetInputReport(mut buffer) => {
                        let length = u32::try_from(buffer.len()).ok()?;
                        HidD_GetInputReport(self.0, buffer.as_mut_ptr().cast(), length).then_some(buffer)
                    }
                    Call::SetOutputReport(report) => {
                        let length = u32::try_from(report.len()).ok()?;
                        HidD_SetOutputReport(self.0, report.as_ptr().cast(), length).then_some(report)
                    }
                }
            }
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// The call the worker is blocked in fails with ERROR_OPERATION_ABORTED, as when the script was
    /// ended. Nothing happens when it isn't in one.
    pub fn cancel(worker: &JoinHandle<()>) {
        unsafe {
            let _ = CancelSynchronousIo(HANDLE(worker.as_raw_handle()));
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::thread::JoinHandle;

    use super::{Call, Device};

    /// Without Windows the scripts never ran: nothing opens.
    pub enum File {}

    pub fn open(_path: &str) -> Option<File> {
        None
    }

    impl Device for File {
        fn call(&mut self, _call: Call) -> Option<Vec<u8>> {
            match *self {}
        }
    }

    pub fn cancel(_worker: &JoinHandle<()>) {}
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::{Arc, Mutex};

    use super::*;

    type Log = Arc<Mutex<Vec<String>>>;

    thread_local! {
        /// Cancels asked for by this test's thread (the caller's side cancels).
        static CANCELS: Cell<usize> = const { Cell::new(0) };
    }

    fn count_cancel(_worker: &JoinHandle<()>) {
        CANCELS.with(|c| c.set(c.get() + 1));
    }

    fn cancels() -> usize {
        CANCELS.with(Cell::get)
    }

    /// A stand-in device: each call takes `delay`, and with a `gate` also waits until the test
    /// lets it go; the first `refuse` calls fail. An input report comes back with 50 at [1].
    struct Fake {
        log: Log,
        gate: Option<Receiver<()>>,
        delay: Duration,
        refuse: usize,
        calls: usize,
    }

    impl Fake {
        fn note(&self, what: String) {
            self.log.lock().unwrap().push(what);
        }
    }

    impl Device for Fake {
        fn call(&mut self, call: Call) -> Option<Vec<u8>> {
            let (name, mut buffer) = match call {
                Call::Write(b) => ("write", b),
                Call::GetInputReport(b) => ("get", b),
                Call::SetOutputReport(b) => ("set", b),
            };
            self.note(format!("{name} started"));
            if let Some(gate) = &self.gate {
                let _ = gate.recv();
            }
            std::thread::sleep(self.delay);
            self.note(format!("{name} returned"));
            self.calls += 1;
            if self.calls <= self.refuse {
                return None;
            }
            if name == "get" && buffer.len() > 1 {
                buffer[1] = 50;
            }
            Some(buffer)
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.note("closed".into());
        }
    }

    fn fake(log: &Log) -> Fake {
        Fake { log: Arc::clone(log), gate: None, delay: Duration::ZERO, refuse: 0, calls: 0 }
    }

    fn entries(log: &Log) -> Vec<String> {
        log.lock().unwrap().clone()
    }

    /// Wait up to a second for `entry` to show up in the log.
    fn shows_up(log: &Log, entry: &str) -> bool {
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until {
            if entries(log).iter().any(|e| e == entry) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn calls_answer_in_order_and_dropping_closes_the_handle() {
        let log = Log::default();
        let device = fake(&log);
        let mut own = start(move || Some(device), count_cancel, Duration::from_secs(5)).unwrap();
        assert_eq!(own.get_input_report(3, 8), Ok(vec![3, 50, 0, 0, 0, 0, 0, 0]), "the whole buffer, report id first");
        assert_eq!(own.write(&[6, 7, 0x80]), Ok(()));
        assert_eq!(own.send_output_report(&[0x13, 5, 1]), Ok(()));
        assert_eq!(own.get_input_report(7, 0), Ok(vec![7]), "a buffer always has room for the id");
        drop(own);
        assert!(shows_up(&log, "closed"));
        let calls: Vec<String> = entries(&log).into_iter().filter(|e| e.ends_with("started")).collect();
        assert_eq!(calls, ["get started", "write started", "set started", "get started"]);
        assert_eq!(cancels(), 0);
    }

    #[test]
    fn a_refused_call_fails_and_the_handle_stays_usable() {
        let log = Log::default();
        let mut device = fake(&log);
        device.refuse = 1;
        let mut own = start(move || Some(device), count_cancel, Duration::from_secs(5)).unwrap();
        assert_eq!(own.send_output_report(&[0x13]), Err(Failure::Refused));
        assert_eq!(own.send_output_report(&[0x13]), Ok(()));
        assert!(!entries(&log).contains(&"closed".to_string()));
    }

    #[test]
    fn a_collection_that_does_not_open() {
        let started = Instant::now();
        assert!(matches!(start(|| None::<Fake>, count_cancel, Duration::from_secs(5)), Err(Failure::CannotOpen)));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_stuck_call_times_out_and_its_handle_closes_only_after_it_returned() {
        let log = Log::default();
        let (release, gate) = mpsc::channel();
        let mut device = fake(&log);
        device.gate = Some(gate);
        let begun = Instant::now();
        let mut own = start(move || Some(device), count_cancel, Duration::from_millis(300)).unwrap();
        assert_eq!(own.get_input_report(0xb0, 8), Err(Failure::TimedOut));
        let waited = begun.elapsed();
        assert!(waited >= Duration::from_millis(300) && waited < Duration::from_secs(1), "{waited:?}");
        assert_eq!(cancels(), 1, "the stuck call was cancelled");
        // Nothing more is asked of that handle.
        assert_eq!(own.write(&[1]), Err(Failure::TimedOut));
        drop(own);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(entries(&log), ["get started"], "not closed while the call is still running");
        release.send(()).unwrap();
        assert!(shows_up(&log, "closed"));
        assert_eq!(entries(&log), ["get started", "get returned", "closed"]);
    }

    #[test]
    fn the_limit_is_for_the_whole_exchange() {
        let log = Log::default();
        let mut device = fake(&log);
        device.delay = Duration::from_millis(150);
        let mut own = start(move || Some(device), count_cancel, Duration::from_millis(400)).unwrap();
        assert!(own.get_input_report(7, 62).is_ok());
        assert!(own.get_input_report(7, 62).is_ok());
        assert!(own.time_left() <= Duration::from_millis(100));
        assert_eq!(own.get_input_report(7, 62), Err(Failure::TimedOut), "150 ms more is past the 400");
        assert_eq!(cancels(), 1);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(own.time_left(), Duration::ZERO);
        assert_eq!(own.write(&[1]), Err(Failure::TimedOut), "not started: the time is up");
        drop(own);
        assert!(shows_up(&log, "closed"));
        assert_eq!(entries(&log).iter().filter(|e| e.ends_with("started")).count(), 3);
    }

    #[test]
    fn opening_counts_against_the_limit() {
        let log = Log::default();
        let device = fake(&log);
        let slow_open = move || {
            std::thread::sleep(Duration::from_millis(300));
            Some(device)
        };
        let started = Instant::now();
        assert!(matches!(start(slow_open, count_cancel, Duration::from_millis(100)), Err(Failure::TimedOut)));
        assert!(started.elapsed() < Duration::from_millis(250));
        assert_eq!(cancels(), 1);
        // The open finishes later; with nobody waiting any more, the handle is closed at once.
        assert!(shows_up(&log, "closed"));
        assert_eq!(entries(&log), ["closed"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_path_that_does_not_open_fails_at_once() {
        let path = std::ffi::CString::new(r"\\?\hid#vid_0000&pid_0000#0&00000000&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}").unwrap();
        let started = Instant::now();
        assert!(matches!(OwnHandle::open(&path, Duration::from_secs(6)), Err(Failure::CannotOpen)));
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
