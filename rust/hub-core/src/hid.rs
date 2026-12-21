//! Long-lived HID handles, one per collection path: the Rust side of src/main/hid/session.js plus
//! the node-hid calls the drivers make. Error texts are node-hid's, so the poller and the drivers
//! can classify them the way the JS does (e.g. `/cannot write/i`, `/could not read/i`).
//!
//! Handles stay open across polls. A handle is closed only after a call on it fails (usually an
//! unplugged device), and never while an I/O is still pending on it: hidapi leaves a timed-out
//! overlapped read running (and a write that timed out, see [`Hid::write`]), and freeing its
//! buffer under the kernel corrupts the heap. Such a handle is parked until the process ends, as
//! the JS worker does. Dropping a `Hid` does the same: the handles with an I/O pending are parked
//! (left open) and the others are closed.
//!
//! Each open gets a new generation number ([`Hid::generation`]), so a driver can tell a reopened
//! handle from the one it read before (the JS compared the handle objects).
//!
//! The calls node-hid didn't have, HidD_GetInputReport and HidD_SetOutputReport, go through a
//! handle of their own ([`OwnHandle`], win/report.rs), opened for the one exchange and closed after
//! it with a time limit, as the Electron app's PowerShell helpers did. They never touch the
//! long-lived handles.
//!
//! Everything here runs on the thread that owns the `Hid` (reader.rs's worker).

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice, HidError};

use crate::device::{self, LogicalDevice, RawInfo};
use crate::Res;

pub use crate::win::report::{Failure as OwnFailure, OwnHandle};

/// More than the OS input buffer holds (session.js MAX_QUEUED_FRAMES).
const MAX_QUEUED_FRAMES: usize = 64;
/// Bigger than any input report a supported device sends.
const READ_BUFFER: usize = 4096;
/// How long [`Hid::send_output_report`] may take: the Electron app killed output-report.ps1 after
/// this long (compx.js SCRIPT_TIMEOUT_MS).
pub const OUTPUT_REPORT_LIMIT: Duration = Duration::from_millis(6000);

pub const ERR_READ: &str = "could not read data from device";
pub const ERR_WRITE: &str = "Cannot write to hid device";
pub const ERR_GET_FEATURE: &str = "could not get feature report from device";
pub const ERR_SEND_FEATURE: &str = "could not send feature report to device";
/// HidD_SetOutputReport failed (the Electron app did this through PowerShell).
pub const ERR_SEND_OUTPUT: &str = "could not send output report to device";
/// The time for this read is up ([`Hid::set_deadline`]): what hid-client.js `call` gave up with.
pub const ERR_TIMED_OUT: &str = "readBattery timed out";

/// hidapi keeps one error text for the whole process and replaces it on every listing and open, so
/// two threads doing that at once could free it twice.
static LIST_OR_OPEN: Mutex<()> = Mutex::new(());

/// Wait for the turn to list or open. A thread stuck in there never gives it back, so after 2 s it
/// goes on without.
fn list_or_open() -> Option<MutexGuard<'static, ()>> {
    let since = Instant::now();
    loop {
        match LIST_OR_OPEN.try_lock() {
            Ok(turn) => return Some(turn),
            Err(TryLockError::Poisoned(p)) => return Some(PoisonError::into_inner(p)),
            Err(TryLockError::WouldBlock) if since.elapsed() > Duration::from_secs(2) => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(2)),
        }
    }
}

/// Where generation numbers come from: one counter for the whole process, so a number is never
/// given twice, not even by two `Hid`s (the poller's and the MCHOSE reader's).
static GENERATIONS: AtomicU64 = AtomicU64::new(0);

pub struct Hid {
    api: HidApi,
    sessions: Sessions<HidDevice>,
    deadline: Option<Instant>,
    /// The Windows container id of each path without a serial number seen so far. Kept, so a
    /// device's id can't change because Windows once didn't say.
    containers: HashMap<CString, String>,
}

impl Hid {
    pub fn new() -> Res<Self> {
        let _turn = list_or_open();
        let api = HidApi::new().map_err(|e| format!("HID unavailable: {e}"))?;
        Ok(Hid { api, sessions: Sessions::default(), deadline: None, containers: HashMap::new() })
    }

    /// The time by which the work in progress has to be done. After it every call that needs the
    /// device fails with [`ERR_TIMED_OUT`], and a read that would wait past it waits less. The open
    /// handles are left as they are.
    pub fn set_deadline(&mut self, at: Option<Instant>) {
        self.deadline = at;
    }

    /// What is left until the deadline (`None`: no deadline), or [`ERR_TIMED_OUT`].
    fn time_left(&self) -> Res<Option<Duration>> {
        time_left(self.deadline, Instant::now())
    }

    /// The collections of one product (or of all a maker's, with `product_id` 0) with their usage
    /// pages: quicker than [`Hid::list`], as only these are opened for their names.
    pub fn paths_of(&mut self, vendor_id: u16, product_id: u16) -> Res<Vec<(CString, u16)>> {
        let _turn = list_or_open();
        self.api.reset_devices().and_then(|()| self.api.add_devices(vendor_id, product_id)).map_err(|e| format!("could not list HID devices: {e}"))?;
        Ok(self.api.device_list().map(|d| (d.path().to_owned(), d.usage_page())).collect())
    }

    /// Every HID device connected now, grouped into logical devices (catalog.js
    /// listLogicalDevices). Lightspeed receivers are split by drivers::lightspeed afterwards.
    pub fn list(&mut self) -> Res<Vec<LogicalDevice>> {
        let _turn = list_or_open();
        self.api.refresh_devices().map_err(|e| format!("could not list HID devices: {e}"))?;
        let raw: Vec<RawInfo> = self
            .api
            .device_list()
            .map(|i| RawInfo {
                path: i.path().to_owned(),
                vendor_id: i.vendor_id(),
                product_id: i.product_id(),
                serial: i.serial_number().unwrap_or("").to_string(),
                product: i.product_string().unwrap_or("").to_string(),
                manufacturer: i.manufacturer_string().unwrap_or("").to_string(),
                usage_page: i.usage_page(),
                usage: i.usage(),
                interface: i.interface_number(),
            })
            .collect();
        let containers = &mut self.containers;
        Ok(device::group(raw, |path| {
            if let Some(known) = containers.get(path) {
                return Some(known.clone());
            }
            let id = crate::system::container_of_path(&path.to_string_lossy())?;
            containers.insert(path.to_owned(), id.clone());
            Some(id)
        }))
    }

    /// Open the collection if it isn't open yet (session.js acquire).
    pub fn acquire(&mut self, path: &CStr) -> Res<()> {
        self.time_left()?;
        if self.sessions.dev(path).is_none() {
            let _turn = list_or_open();
            let dev = self.api.open_path(path).map_err(|_| cannot_open(path))?;
            self.sessions.open(path, dev);
        }
        Ok(())
    }

    /// The generation of the handle open on `path` now, or `None` when none is. Every open gets a
    /// number never given before in this process, so a different number means a different handle,
    /// and the input reports that came in between the two were lost: Windows only keeps them for a
    /// handle that is open. pulse3d.js compared the handle objects for this.
    pub fn generation(&self, path: &CStr) -> Option<u64> {
        self.sessions.generation(path)
    }

    fn handle(&mut self, path: &CStr) -> Res<&HidDevice> {
        self.acquire(path)?;
        self.sessions.dev(path).ok_or_else(|| cannot_open(path))
    }

    /// session.js drop(): forget the handle so the next call opens a fresh one; close it unless an
    /// I/O is pending on it, which parks it instead.
    pub fn drop_handle(&mut self, path: &CStr) {
        self.sessions.drop_handle(path);
    }

    /// The next input report (report id first), or an empty vec if none came within `timeout_ms`
    /// (session.js read). A failed read closes the handle: it leaves no read pending.
    pub fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        let timeout_ms = clamp_wait(timeout_ms, self.time_left()?);
        let mut buf = vec![0u8; READ_BUFFER];
        let result = self.handle(path)?.read_timeout(&mut buf, timeout_ms);
        match result {
            Ok(0) => {
                self.sessions.read_left_running(path, true);
                Ok(Vec::new())
            }
            Ok(n) => {
                self.sessions.read_left_running(path, false);
                buf.truncate(n);
                Ok(buf)
            }
            Err(_) => {
                self.sessions.read_left_running(path, false);
                self.sessions.drop_handle(path);
                Err(ERR_READ.to_string())
            }
        }
    }

    /// Everything that arrived since the last poll, oldest first (session.js readQueued).
    pub fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        let mut frames = Vec::new();
        while frames.len() < MAX_QUEUED_FRAMES {
            let frame = self.read(path, 0)?;
            if frame.is_empty() {
                break;
            }
            frames.push(frame);
        }
        Ok(frames)
    }

    /// session.js write: an output report, `bytes[0]` the report id (0 for unnumbered); a failed
    /// one drops the handle, since it usually means the device was unplugged; one Windows refused
    /// for its form ([`refused_form`]) doesn't. hidapi pads a short
    /// write to the collection's report length; a longer one is refused by Windows.
    ///
    /// hidapi waits 1 s for the device to take the report and then gives up without cancelling
    /// the write, which stays pending like a timed-out read: such a handle is never closed.
    pub fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        self.write_on(path, bytes, false)
    }

    /// node-hid's own `dev.write`, which drivers call on the handle without session.js: the same
    /// write, but a refused one leaves the handle open, and the reports queued on it with it.
    /// generic.js writes its trigger this way and inspector.js its pings, every time, refused or
    /// not.
    pub fn write_keeping_handle(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        self.write_on(path, bytes, true)
    }

    fn write_on(&mut self, path: &CStr, bytes: &[u8], keep: bool) -> Res<usize> {
        let result = self.handle(path)?.write(bytes);
        result.map_err(|e| {
            if write_left_running(&e) {
                self.sessions.write_left_running(path);
            }
            if !keep && !refused_form(&e) {
                self.sessions.drop_handle(path);
            }
            ERR_WRITE.to_string()
        })
    }

    /// session.js getFeatureReport: feature report `report_id` into a `length`-byte buffer; returns
    /// what hidapi returned (report id at [0]), like node-hid. A failure drops the handle.
    pub fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        self.get_feature_report_on(path, report_id, length, false)
    }

    /// node-hid's own `dev.getFeatureReport`: the same, but a refused report leaves the handle
    /// open. inspector.js sweeps report ids and lengths this way, most of which a collection
    /// refuses.
    pub fn get_feature_report_keeping_handle(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        self.get_feature_report_on(path, report_id, length, true)
    }

    fn get_feature_report_on(&mut self, path: &CStr, report_id: u8, length: usize, keep: bool) -> Res<Vec<u8>> {
        let mut buf = vec![0u8; length.max(1)];
        buf[0] = report_id;
        let result = self.handle(path)?.get_feature_report(&mut buf);
        match result {
            Ok(n) => {
                buf.truncate(n);
                Ok(buf)
            }
            Err(e) => {
                if !keep && !refused_form(&e) {
                    self.sessions.drop_handle(path);
                }
                Err(ERR_GET_FEATURE.to_string())
            }
        }
    }

    /// Send a feature report; `bytes[0]` is the report id. A failure drops the handle.
    pub fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        let result = self.handle(path)?.send_feature_report(bytes);
        result.map_err(|e| {
            if !refused_form(&e) {
                self.sessions.drop_handle(path);
            }
            ERR_SEND_FEATURE.to_string()
        })
    }

    /// output-report.ps1 for one report: HidD_SetOutputReport, an output report sent as a control
    /// transfer, which some receivers need when they ignore a plain write. `bytes[0]` is the
    /// report id; the report goes as it is, unpadded, as the script sent it.
    ///
    /// Like the script, it opens a handle of its own for the report and closes it after, within
    /// [`OUTPUT_REPORT_LIMIT`]. So whatever happens, the handle the caller reads on, and the
    /// input reports queued on it, are left alone; the reply arrives as an input report there.
    pub fn send_output_report(&self, path: &CStr, bytes: &[u8]) -> Res<()> {
        let limit = self.time_left()?.map_or(OUTPUT_REPORT_LIMIT, |left| left.min(OUTPUT_REPORT_LIMIT));
        OwnHandle::open(path, limit)
            .and_then(|mut own| own.send_output_report(bytes))
            .map_err(|_| ERR_SEND_OUTPUT.to_string())
    }

    /// get-input-report.ps1: HidD_GetInputReport, asking the device for input report `report_id`
    /// now, into a `length`-byte buffer. Like the script, it opens a handle of its own for the
    /// question, and `limit` is the time the Electron app gave the script (a call still running
    /// then is cancelled, see [`OwnHandle`]). Returns the whole buffer, report id at [0], as the
    /// script printed it.
    pub fn get_input_report(&self, path: &CStr, report_id: u8, length: usize, limit: Duration) -> Result<Vec<u8>, OwnFailure> {
        let limit = match self.time_left() {
            Ok(left) => left.map_or(limit, |left| left.min(limit)),
            Err(_) => return Err(OwnFailure::TimedOut),
        };
        OwnHandle::open(path, limit)?.get_input_report(report_id, length)
    }
}

fn time_left(deadline: Option<Instant>, now: Instant) -> Res<Option<Duration>> {
    match deadline {
        Some(at) if now >= at => Err(ERR_TIMED_OUT.to_string()),
        at => Ok(at.map(|at| at - now)),
    }
}

/// A read's wait (`-1`: for ever) kept within what is left.
fn clamp_wait(timeout_ms: i32, left: Option<Duration>) -> i32 {
    let Some(left) = left else { return timeout_ms };
    let left = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
    if timeout_ms < 0 {
        left
    } else {
        timeout_ms.min(left)
    }
}

fn cannot_open(path: &CStr) -> String {
    format!("cannot open device with path {}", path.to_string_lossy())
}

/// Whether a failed hidapi write left the write running: hid_write gives up when the device hasn't
/// taken the report within its 1 s wait ("hid_write/WaitForSingleObject: ..."), without
/// cancelling it. Any other failure is WriteFile refusing it outright.
fn write_left_running(e: &HidError) -> bool {
    matches!(e, HidError::HidApiError { message } if message.starts_with("hid_write/WaitForSingleObject"))
}

/// Whether Windows refused a report for its form: a length or report id this collection doesn't
/// have (ERROR_INVALID_PARAMETER, ERROR_INVALID_FUNCTION). The device is there and the handle is
/// good. Dropping it then lost the reports queued on it, and with a read pending it could only be
/// parked: one more handle open for ever at every poll of a device that takes the second form.
fn refused_form(e: &HidError) -> bool {
    matches!(e, HidError::HidApiError { message } if message.contains("(0x00000057)") || message.contains("(0x00000001)"))
}

/// One open handle, and the I/O that may still be running on it.
struct Session<D> {
    dev: D,
    /// The last read timed out: hidapi left that overlapped read running. Cleared when a read
    /// comes back with data or fails.
    read_running: bool,
    /// A write timed out ([`write_left_running`]). Nothing tells when it ends, so it stays set.
    write_running: bool,
    generation: u64,
}

impl<D> Session<D> {
    fn busy(&self) -> bool {
        self.read_running || self.write_running
    }
}

/// session.js's bookkeeping: the open handles by path, and the parked ones. Generic over the handle
/// so the tests can count closes without devices.
///
/// What may still be running is kept with each handle, not by path: a handle that replaces a
/// parked one starts with nothing pending. Dropping the `Sessions` closes the idle handles and
/// leaves every busy or parked one open: the kernel may still write into their buffers.
struct Sessions<D> {
    open: HashMap<CString, Session<D>>,
    /// Handles forgotten with an I/O pending; closed only when the process ends.
    parked: Vec<D>,
}

impl<D> Default for Sessions<D> {
    fn default() -> Self {
        Sessions { open: HashMap::new(), parked: Vec::new() }
    }
}

impl<D> Sessions<D> {
    fn dev(&self, path: &CStr) -> Option<&D> {
        self.open.get(path).map(|s| &s.dev)
    }

    fn generation(&self, path: &CStr) -> Option<u64> {
        self.open.get(path).map(|s| s.generation)
    }

    /// A newly opened handle for `path`, with a new generation. One already open there is dropped
    /// first (`Hid::acquire` only opens when none is).
    fn open(&mut self, path: &CStr, dev: D) -> u64 {
        self.drop_handle(path);
        let generation = GENERATIONS.fetch_add(1, Ordering::Relaxed) + 1;
        self.open.insert(path.to_owned(), Session { dev, read_running: false, write_running: false, generation });
        generation
    }

    fn read_left_running(&mut self, path: &CStr, running: bool) {
        if let Some(s) = self.open.get_mut(path) {
            s.read_running = running;
        }
    }

    fn write_left_running(&mut self, path: &CStr) {
        if let Some(s) = self.open.get_mut(path) {
            s.write_running = true;
        }
    }

    /// Forget the handle: close it, or park it when an I/O is pending on it.
    fn drop_handle(&mut self, path: &CStr) {
        if let Some(s) = self.open.remove(path) {
            if s.busy() {
                self.parked.push(s.dev);
            }
        }
    }
}

impl<D> Drop for Sessions<D> {
    fn drop(&mut self) {
        for (_, s) in self.open.drain() {
            if s.busy() {
                std::mem::forget(s.dev);
            }
        }
        for dev in self.parked.drain(..) {
            std::mem::forget(dev);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    type Log = Rc<RefCell<Vec<&'static str>>>;

    /// A handle that notes when it is closed (dropped).
    struct Probe {
        name: &'static str,
        log: Log,
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            self.log.borrow_mut().push(self.name);
        }
    }

    fn probe(name: &'static str, log: &Log) -> Probe {
        Probe { name, log: Rc::clone(log) }
    }

    fn closed(log: &Log) -> Vec<&'static str> {
        log.borrow().clone()
    }

    #[test]
    fn past_the_deadline_nothing_is_asked_and_a_wait_ends_at_it() {
        let now = Instant::now();
        let s = Duration::from_secs(1);
        assert_eq!(time_left(None, now), Ok(None));
        assert_eq!(time_left(Some(now + s), now), Ok(Some(s)));
        assert_eq!(time_left(Some(now), now), Err(ERR_TIMED_OUT.into()));
        assert_eq!(time_left(Some(now), now + s), Err(ERR_TIMED_OUT.into()));
        assert_eq!(clamp_wait(3000, None), 3000);
        assert_eq!(clamp_wait(3000, Some(s)), 1000);
        assert_eq!(clamp_wait(200, Some(s)), 200);
        assert_eq!(clamp_wait(0, Some(s)), 0);
        assert_eq!(clamp_wait(-1, Some(s)), 1000);
        // shown and counted like any device that didn't answer
        assert!(crate::diagnostics::is_expected_failure(ERR_TIMED_OUT, true));
    }

    #[test]
    fn a_handle_that_replaces_a_parked_one_has_no_read_pending() {
        let log = Log::default();
        let mut s = Sessions::default();
        s.open(c"p", probe("first", &log));
        s.read_left_running(c"p", true); // a read timed out: hidapi left it running
        s.drop_handle(c"p");
        assert_eq!(closed(&log), Vec::<&str>::new(), "parked, not closed");
        assert_eq!(s.parked.len(), 1);
        s.open(c"p", probe("second", &log));
        s.drop_handle(c"p");
        assert_eq!(closed(&log), ["second"], "nothing was pending on the new handle, so it is closed at once");
        assert_eq!(s.parked.len(), 1);
    }

    // test/hid-session.test.js: "session: a failed write closes the handle only when no read is
    // pending on it".
    #[test]
    fn a_failed_write_closes_the_handle_only_when_no_read_is_pending_on_it() {
        let log = Log::default();
        let mut s = Sessions::default();
        s.open(c"quiet", probe("quiet", &log));
        s.read_left_running(c"quiet", true);
        s.drop_handle(c"quiet");
        assert!(closed(&log).is_empty(), "a read may still be pending");

        s.open(c"idle", probe("idle", &log));
        s.read_left_running(c"idle", true);
        s.read_left_running(c"idle", false); // the last read came back with data: nothing pending
        s.drop_handle(c"idle");
        assert_eq!(closed(&log), ["idle"]);
    }

    #[test]
    fn a_write_that_timed_out_keeps_its_handle_open() {
        let log = Log::default();
        let mut s = Sessions::default();
        s.open(c"w", probe("w", &log));
        s.write_left_running(c"w");
        s.read_left_running(c"w", false); // a read coming back says nothing about the write
        s.drop_handle(c"w");
        assert!(closed(&log).is_empty());
        assert_eq!(s.parked.len(), 1);
        // Calls on paths that aren't open change nothing.
        s.write_left_running(c"none");
        s.read_left_running(c"none", true);
        s.drop_handle(c"none");
        assert!(s.open.is_empty());
    }

    #[test]
    fn hidapi_write_failures_that_leave_the_write_running() {
        let timed_out = HidError::HidApiError {
            message: "hid_write/WaitForSingleObject: (0x000003E5) Overlapped I/O operation is in progress.".into(),
        };
        assert!(write_left_running(&timed_out));
        let refused = HidError::HidApiError { message: "WriteFile: (0x00000057) The parameter is incorrect.".into() };
        assert!(!write_left_running(&refused));
        assert!(!write_left_running(&HidError::HidApiErrorEmpty));
    }

    #[test]
    fn only_a_report_refused_for_its_form_keeps_the_handle() {
        let e = |m: &str| HidError::HidApiError { message: m.into() };
        assert!(refused_form(&e("WriteFile: (0x00000057) The parameter is incorrect.")));
        assert!(refused_form(&e("HidD_SetFeature: (0x00000001) Incorrect function.")));
        for gone in [
            "WriteFile: (0x0000048F) The device is not connected.",
            "WriteFile: (0x0000001F) A device attached to the system is not functioning.",
            "hid_write/WaitForSingleObject: (0x000003E5) Overlapped I/O operation is in progress.",
        ] {
            assert!(!refused_form(&e(gone)), "{gone}");
        }
        assert!(!refused_form(&HidError::HidApiErrorEmpty));
    }

    #[test]
    fn dropping_parks_the_busy_handles_and_closes_the_rest() {
        let log = Log::default();
        let mut s = Sessions::default();
        s.open(c"reading", probe("reading", &log));
        s.read_left_running(c"reading", true);
        s.open(c"writing", probe("writing", &log));
        s.write_left_running(c"writing");
        s.open(c"idle", probe("idle", &log));
        s.open(c"parked", probe("parked", &log));
        s.read_left_running(c"parked", true);
        s.drop_handle(c"parked");
        drop(s);
        assert_eq!(closed(&log), ["idle"], "only the handle with nothing pending is closed");
    }

    #[test]
    fn every_open_gets_a_new_generation() {
        let log = Log::default();
        let mut s = Sessions::default();
        assert_eq!(s.generation(c"a"), None);
        let a1 = s.open(c"a", probe("a1", &log));
        assert_eq!(s.generation(c"a"), Some(a1));
        let b = s.open(c"b", probe("b", &log));
        assert_ne!(a1, b);
        assert_eq!(s.generation(c"a"), Some(a1), "unchanged while the handle stays open");
        s.drop_handle(c"a");
        assert_eq!(s.generation(c"a"), None);
        let a2 = s.open(c"a", probe("a2", &log));
        assert!(a2 > a1);
        // Opening over an open handle replaces it (closing the idle one) with a new number.
        let a3 = s.open(c"a", probe("a3", &log));
        assert!(a3 > a2);
        assert_eq!(closed(&log), ["a1", "a2"]);
        // Never given twice in the process, not even by another `Sessions`.
        let mut other = Sessions::default();
        let elsewhere = other.open(c"a", probe("elsewhere", &log));
        assert!(![a1, a2, a3, b].contains(&elsewhere));
    }

    /// On this PC's DualSense (054c:0ce6), the first question of the inspector's sweep: feature
    /// report 1 in an 8-byte buffer, which its gamepad collection refuses. The keeping variant
    /// leaves the handle open; session.js's drops it.
    /// `cargo test -p hub-core -- --ignored --nocapture lists_the_connected`: the ids of what is
    /// connected, to compare with the Electron app's, and what the container ids cost.
    #[test]
    #[ignore = "lists this PC's devices"]
    fn lists_the_connected_devices() {
        let mut hid = Hid::new().unwrap();
        let first = hid.list().unwrap();
        for d in &first {
            println!("ID {}|{}", d.id, d.channels.len());
        }
        let bare: Vec<String> = first.iter().filter(|d| d.serial.is_empty()).flat_map(|d| &d.channels).map(|c| c.path_str()).collect();
        let started = Instant::now();
        let found = bare.iter().filter(|p| crate::system::container_of_path(p).is_some()).count();
        println!("{found} of {} paths without a serial have a container id, asked in {:?}", bare.len(), started.elapsed());
        assert_eq!(hid.list().unwrap().iter().map(|d| &d.id).collect::<Vec<_>>(), first.iter().map(|d| &d.id).collect::<Vec<_>>());
    }

    #[test]
    #[ignore = "needs the DualSense connected"]
    fn a_refused_feature_report_keeps_or_drops_the_handle() {
        let mut hid = Hid::new().unwrap();
        let Some(path) = hid
            .list()
            .unwrap()
            .into_iter()
            .filter(|d| d.vendor_id == 0x054c && d.product_id == 0x0ce6)
            .flat_map(|d| d.channels)
            .find(|c| c.usage_page == 0x01 && c.usage == 0x05)
            .map(|c| c.path)
        else {
            eprintln!("no DualSense connected");
            return;
        };
        hid.acquire(&path).unwrap();
        let generation = hid.generation(&path);
        let refused = hid.get_feature_report_keeping_handle(&path, 1, 8);
        println!("feature report 1, 8 bytes: {refused:?}");
        if refused.is_err() {
            assert_eq!(hid.generation(&path), generation, "kept");
            assert!(hid.get_feature_report(&path, 1, 8).is_err());
            assert_eq!(hid.generation(&path), None, "dropped");
        }
    }

    /// The new handle API on this PC's hardware, sending only what the MCHOSE reader itself sends:
    /// M HUB's battery request (55 65 01, padded to 64 bytes) on the V9 Turbo+ dongle's 0xFF90
    /// collection, written on a handle of its own while the long-lived handle listens. Run with
    /// `cargo test -p hub-core -- --ignored own_handle`.
    #[test]
    #[ignore = "needs the MCHOSE V9 Turbo+ dongle (3837:600a)"]
    fn own_handle_write_on_the_mchose_dongle() {
        let mut hid = Hid::new().unwrap();
        let Some(path) = hid
            .list()
            .unwrap()
            .into_iter()
            .filter(|d| d.vendor_id == 0x3837 && d.product_id == 0x600a)
            .flat_map(|d| d.channels)
            .find(|c| c.usage_page == 0xff90)
            .map(|c| c.path)
        else {
            eprintln!("no MCHOSE dongle connected");
            return;
        };
        hid.acquire(&path).unwrap();
        let generation = hid.generation(&path).unwrap();
        hid.read_queued(&path).unwrap();
        let mut request = vec![0u8; 64];
        request[..3].copy_from_slice(&[0x55, 0x65, 0x01]);
        let started = std::time::Instant::now();
        let mut own = OwnHandle::open(&path, Duration::from_secs(6)).unwrap();
        let written = own.write(&request);
        drop(own);
        println!("write on its own handle: {written:?} in {:?}", started.elapsed());
        let mut frames = Vec::new();
        for _ in 0..20 {
            let frame = hid.read(&path, 100).unwrap();
            if !frame.is_empty() {
                frames.push(frame);
            }
        }
        println!("{} frames on the long-lived handle: {:02x?}", frames.len(), frames.iter().map(|f| &f[..4.min(f.len())]).collect::<Vec<_>>());
        assert_eq!(hid.generation(&path), Some(generation), "the long-lived handle was left alone");
        assert!(started.elapsed() < Duration::from_secs(6));
    }
}
