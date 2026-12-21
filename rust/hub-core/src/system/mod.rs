//! Batteries read through Windows rather than HID: paired Bluetooth devices (Classic and LE), Xbox
//! controllers and Misiom headsets (through Misiom's audio driver), plus Windows' notice when a HID
//! device comes or goes. Port of
//! src/main/system-batteries.js and src/main/usb-watch.js (upgrade-electron branch).
//!
//! The Electron app ran small C# helper programs for these (batteries/SystemBatteries.cs,
//! BleBatteries.cs and UsbWatch.cs; before them PowerShell, which held about 125 MB) and read
//! their output lines. Here they are direct Windows calls, on threads of our own:
//! - [`read_windows`]: the levels Windows keeps on Bluetooth device nodes (cfgmgr32) and for
//!   wireless Xbox controllers (XInput), and Misiom headsets asked through Misiom's audio driver:
//!   ids "bt:<Windows device id>", "xinput:<slot>" and "audio:<vid>:<pid>".
//! - [`read_ble`]: Bluetooth LE devices whose level Windows doesn't show, read from their Battery
//!   Service (WinRT GATT): ids "ble:<MAC>". Slower, and it wakes the radio.
//! - [`SystemBatteries`]: what system-batteries.js kept: the latest Windows scan, refreshed every
//!   10 s while any saved card reads through Windows, and the LE levels, read every 5 minutes for
//!   the LE devices the cards read.
//! - [`UsbWatch`]: HID arrival and removal, so a device switching to its charging cable is seen
//!   in seconds instead of at the next USB scan.

mod apple;
mod ble;
#[cfg(windows)]
mod devnode;
mod misiom;
mod scan;
pub(crate) mod usb_watch;
mod xppen;

use std::sync::{mpsc, Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The container id Windows gave the physical device with this HID path (32 hex digits).
#[cfg(windows)]
pub(crate) fn container_of_path(path: &str) -> Option<String> {
    devnode::container_of(&crate::device::instance_of_path(path)?)
}
#[cfg(not(windows))]
pub(crate) fn container_of_path(_path: &str) -> Option<String> {
    None
}

pub use ble::read_ble;
pub use scan::read_windows;
pub use usb_watch::{UsbWatch, MAX_RESTARTS, RESTART_MS, SETTLE_MS};

/// While a card reads through Windows, it is scanned this often: cheap once running, as it asks
/// the device manager directly.
pub const WATCH_EVERY_MS: u64 = 10_000;
/// A one-off Windows scan (Add device, the support check) is given up after this long.
pub const SCAN_TIMEOUT_MS: u64 = 20_000;
/// The Bluetooth LE read is slower and wakes the radio, so it runs less often.
pub const BLE_EVERY_MS: u64 = 5 * 60 * 1000;
/// An LE read still running after this long counts as failed; what it finds later is dropped.
pub const BLE_TIMEOUT_MS: u64 = 60_000;
/// The LE read can take a while per sleeping device, so the Add device list doesn't wait for it
/// long: what it hasn't read yet shows up on the next look.
pub const BLE_SCAN_WAIT_MS: u64 = 8000;
/// An LE device not read for two rounds (switched off, flat, unpaired) is shown as not
/// connected, with its last level, as the Bluetooth entries Windows keeps are.
pub const BLE_STALE_MS: u64 = 2 * BLE_EVERY_MS + BLE_TIMEOUT_MS;

/// One battery Windows reports: what the helper programs printed per device (and the JSON this
/// serializes to is the same).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// "bt:<Windows device id>", "ble:<MAC>", "xinput:<slot>" or "audio:<vid>:<pid>".
    pub id: String,
    pub name: String,
    /// "bluetooth", "xinput" or "misiom".
    pub kind: String,
    /// The level as Windows or the device gives it. [`read_windows`] passes on whatever byte
    /// Windows has; [`SystemBatteries`] keeps only 0-100.
    pub capacity: u8,
    /// Connected now. A Bluetooth device that isn't keeps the last level Windows saw.
    pub connected: bool,
    /// What Windows made of a Bluetooth device: "keyboard" or "mouse" when its container holds
    /// only that kind of device (issue #378), else none.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub device_type: Option<String>,
    /// Whether it charges, when the reader can tell (Apple's proximity pairing message, XP-Pen's
    /// frame; eef765b, 7ec2315); Windows' own levels don't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charging: Option<bool>,
}

/// system-batteries.js `parseScan(line)`: one JSON line from a helper program, a list or a single
/// device, keeping the entries that have an id and a level of 0-100; `None` when the line isn't
/// JSON. (The JS also let JSON values other than numbers through its comparisons; no helper ever
/// printed those, so only a number counts as a level here.)
pub fn parse_scan(line: &str) -> Option<Vec<Found>> {
    let parsed: Value = serde_json::from_str(line).ok()?;
    let items = match parsed {
        Value::Array(items) => items,
        one => vec![one],
    };
    Some(items.iter().filter_map(found_in).collect())
}

fn found_in(d: &Value) -> Option<Found> {
    let id = d.get("id")?.as_str().filter(|id| !id.is_empty())?;
    let capacity = d.get("capacity")?.as_f64().filter(|c| (0.0..=100.0).contains(c))?;
    let text = |key: &str| d.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    Some(Found {
        id: id.to_string(),
        name: text("name"),
        kind: text("kind"),
        capacity: capacity as u8,
        connected: d.get("connected").and_then(Value::as_bool).unwrap_or(false),
        device_type: d.get("type").and_then(Value::as_str).map(str::to_string),
        charging: d.get("charging").and_then(Value::as_bool),
    })
}

/// parseScan's filter, for levels that come straight from Windows now: an id and 0-100.
fn valid(d: &Found) -> bool {
    !d.id.is_empty() && d.capacity <= 100
}

/// system-batteries.js `isSystemId(id)`: read through Windows rather than HID.
pub fn is_system_id(id: &str) -> bool {
    ["bt:", "ble:", "xinput:", "audio:"].iter().any(|prefix| id.starts_with(prefix))
}

/// Which Bluetooth LE devices the 5-minute reader asks (startWatching's `opts.ble`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum BleWatch {
    /// No LE reader (`opts.ble` left out, false, or an empty list).
    #[default]
    Off,
    /// Every paired LE device Windows has no level for (`opts.ble === true`).
    All,
    /// Just these devices: the 12-digit MACs of their "ble:" ids (poller.js passes them upper
    /// case and sorted). An empty list is [`BleWatch::Off`].
    Only(Vec<String>),
}

impl BleWatch {
    /// `None` when no LE timer should run, else the list it reads (`bleOnly`; `None` for all).
    fn timer(self) -> Option<Option<Vec<String>>> {
        match self {
            BleWatch::Off => None,
            BleWatch::All => Some(None),
            BleWatch::Only(macs) if macs.is_empty() => None,
            BleWatch::Only(macs) => Some(Some(macs)),
        }
    }
}

impl From<Vec<String>> for BleWatch {
    fn from(macs: Vec<String>) -> Self {
        BleWatch::Only(macs)
    }
}

impl From<&[String]> for BleWatch {
    fn from(macs: &[String]) -> Self {
        BleWatch::Only(macs.to_vec())
    }
}

impl From<bool> for BleWatch {
    fn from(all: bool) -> Self {
        if all {
            BleWatch::All
        } else {
            BleWatch::Off
        }
    }
}

/// Where the levels come from: Windows, or a fake in the tests.
trait Source: Send + Sync + 'static {
    /// `process.platform === 'win32'`: anything to read at all.
    fn supported(&self) -> bool;
    /// One SystemBatteries.cs scan.
    fn scan(&self) -> Vec<Found>;
    /// One BleBatteries.cs run on the calling thread (a thread of our own). `so_far` gets the
    /// list read so far after each device found (each line the C# printed).
    fn read_ble(&self, only: Option<&[String]>, so_far: &dyn Fn(&[Found])) -> Vec<Found>;
}

struct Windows;

impl Source for Windows {
    fn supported(&self) -> bool {
        cfg!(windows)
    }

    fn scan(&self) -> Vec<Found> {
        read_windows()
    }

    fn read_ble(&self, only: Option<&[String]>, so_far: &dyn Fn(&[Found])) -> Vec<Found> {
        ble::read_on_this_thread(only, false, so_far)
    }
}

/// SCAN_STALE_MS: a scan older than this says nothing about now. Its levels aren't passed on, and
/// the watcher that should have made a newer one is replaced. Well above a slow scan.
const SCAN_STALE: Duration = Duration::from_secs(90);

/// The module's timings; shorter in the tests.
#[derive(Debug, Clone, Copy)]
struct Timing {
    watch_every: Duration,
    scan_timeout: Duration,
    ble_every: Duration,
    ble_timeout: Duration,
    ble_scan_wait: Duration,
    scan_stale: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            watch_every: Duration::from_millis(WATCH_EVERY_MS),
            scan_timeout: Duration::from_millis(SCAN_TIMEOUT_MS),
            ble_every: Duration::from_millis(BLE_EVERY_MS),
            ble_timeout: Duration::from_millis(BLE_TIMEOUT_MS),
            ble_scan_wait: Duration::from_millis(BLE_SCAN_WAIT_MS),
            scan_stale: SCAN_STALE,
        }
    }
}

impl Timing {
    /// BLE_STALE_MS: two rounds and a timeout.
    fn ble_stale(&self) -> Duration {
        self.ble_every * 2 + self.ble_timeout
    }
}

/// The batteries Windows reads, kept up to date in the background: the state and API of
/// system-batteries.js. Cheap to clone (all clones share one state); the background threads stop
/// when the last clone is dropped, or on [`stop_watching`](Self::stop_watching).
#[derive(Clone)]
pub struct SystemBatteries {
    inner: Arc<Inner>,
}

struct Inner {
    source: Arc<dyn Source>,
    timing: Timing,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// `latest`: the last Windows scan, by id in scan order.
    latest: Vec<Found>,
    /// `seenAt`: when it came.
    seen_at: Option<Instant>,
    /// `ble`: every LE level read so far, by id, with when it was read.
    ble: Vec<(Found, Instant)>,
    /// `watcher`: the thread scanning every 10 s.
    watcher: Option<Worker>,
    /// `watchingSince`: when it was started.
    watching_since: Option<Instant>,
    /// `bleTimer`: the thread starting an LE read every 5 minutes.
    ble_timer: Option<Worker>,
    /// `bleOnly`: the MACs the timer reads (`None`: every LE device without a Windows level).
    ble_only: Option<Vec<String>>,
    /// `bleRun`: the LE read in progress, so a scan and the timer never start two.
    ble_run: Option<Arc<Run>>,
}

impl State {
    /// `remember(list)`: `new Map(list.map((d) => [d.id, d]))`, so a repeated id keeps its first
    /// place and its last value.
    fn remember(&mut self, list: Vec<Found>) {
        self.latest.clear();
        for d in list {
            match self.latest.iter_mut().find(|known| known.id == d.id) {
                Some(known) => *known = d,
                None => self.latest.push(d),
            }
        }
        self.seen_at = Some(Instant::now());
    }

    /// `ble.set(d.id, { ...d, seenAt })` for each level read.
    fn remember_ble(&mut self, list: Vec<Found>, now: Instant) {
        for d in list {
            match self.ble.iter_mut().find(|(known, _)| known.id == d.id) {
                Some(known) => *known = (d, now),
                None => self.ble.push((d, now)),
            }
        }
    }
}

/// A stop flag a thread sleeps on.
#[derive(Default)]
struct Signal {
    stopped: Mutex<bool>,
    cv: Condvar,
}

impl Signal {
    fn stop(&self) {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.cv.notify_all();
    }

    fn is_stopped(&self) -> bool {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sleeps for `period`; true (at once) when stopped.
    fn sleep(&self, period: Duration) -> bool {
        let deadline = Instant::now() + period;
        let mut stopped = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        while !*stopped {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            stopped = self.cv.wait_timeout(stopped, deadline - now).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

/// A background thread with its stop flag (the watcher process, or the LE interval).
struct Worker {
    signal: Arc<Signal>,
    thread: JoinHandle<()>,
}

impl Worker {
    fn spawn(name: &str, body: impl FnOnce(Arc<Signal>) + Send + 'static) -> Option<Worker> {
        let signal = Arc::new(Signal::default());
        let theirs = signal.clone();
        let thread = thread::Builder::new().name(name.into()).spawn(move || body(theirs)).ok()?;
        Some(Worker { signal, thread })
    }

    /// The watcher program could exit on its own; then the next start runs it again.
    fn alive(&self) -> bool {
        !self.thread.is_finished()
    }

    /// `watcher.kill()` / `clearInterval`: the thread ends at its next check. Nothing waits for it.
    fn stop(self) {
        self.signal.stop();
    }
}

/// One LE read in progress: a scan and the timer join it rather than start a second one.
#[derive(Default)]
struct Run {
    done: Mutex<bool>,
    cv: Condvar,
}

impl Run {
    fn finish(&self) {
        *self.done.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.cv.notify_all();
    }

    /// Waits up to `timeout`; true when the read has ended.
    fn wait(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        while !*done {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            done = self.cv.wait_timeout(done, deadline - now).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `bleNow(d)`: an LE level not refreshed for two rounds is shown as not connected.
    fn ble_now(&self, (d, seen_at): &(Found, Instant), now: Instant) -> Found {
        let mut d = d.clone();
        if now.saturating_duration_since(*seen_at) > self.timing.ble_stale() {
            d.connected = false;
        }
        d
    }

    fn get_at(&self, id: &str, now: Instant) -> Option<Found> {
        let st = self.lock();
        if self.recent(&st, now) {
            if let Some(d) = st.latest.iter().find(|d| d.id == id) {
                return Some(d.clone());
            }
        }
        st.ble.iter().find(|(d, _)| d.id == id).map(|entry| self.ble_now(entry, now))
    }

    fn list_at(&self, now: Instant) -> Vec<Found> {
        let st = self.lock();
        let latest: &[Found] = if self.recent(&st, now) { &st.latest } else { &[] };
        latest.iter().cloned().chain(st.ble.iter().map(|entry| self.ble_now(entry, now))).collect()
    }

    /// `recent()`: Windows' own list, only while it is recent (after sleep, or when a scan hangs,
    /// it isn't). The Bluetooth LE readings have their own age limit ([`ble_now`](Self::ble_now)).
    fn recent(&self, st: &State, now: Instant) -> bool {
        st.seen_at.is_some_and(|at| now.saturating_duration_since(at) <= self.timing.scan_stale)
    }

    /// `runScript()`: one Windows scan on a thread of its own, given up after 20 s (execFile's
    /// timeout); `None` then. Only the entries parseScan would keep.
    fn run_scan(&self) -> Option<Vec<Found>> {
        let (tx, rx) = mpsc::channel();
        let source = self.source.clone();
        thread::Builder::new()
            .name("system-batteries-scan".into())
            .spawn(move || {
                if let Some(list) = crate::reader::guard(|| source.scan()) {
                    let _ = tx.send(list);
                }
            })
            .ok()?;
        let list = rx.recv_timeout(self.timing.scan_timeout).ok()?;
        Some(list.into_iter().filter(valid).collect())
    }

    /// The end of an LE read: its levels replace the ones it read again; a device that didn't
    /// answer this time (asleep) keeps its last level until it does. A read that failed or took
    /// too long changes nothing.
    fn ble_done(&self, run: &Arc<Run>, list: Option<Vec<Found>>) {
        let mut st = self.lock();
        if let Some(list) = list {
            st.remember_ble(list.into_iter().filter(valid).collect(), Instant::now());
        }
        if st.ble_run.as_ref().is_some_and(|running| Arc::ptr_eq(running, run)) {
            st.ble_run = None;
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let st = self.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Some(watcher) = st.watcher.take() {
            watcher.stop();
        }
        if let Some(timer) = st.ble_timer.take() {
            timer.stop();
        }
    }
}

/// `readBle(only)`: the LE read in progress, or a new one for `only` (`None`: every paired LE
/// device Windows has no level for). The read runs on a thread of its own and is given up after
/// BLE_TIMEOUT_MS (execFile's timeout): what it had read by then is kept, as system-batteries.js
/// `lastList` keeps the last full line of a run stopped early (issue #329, upgrade-electron
/// c6788cd); with nothing read it counts as failed, and what it finds after that is dropped. (The
/// JS killed the helper then; a WinRT read can't be killed, so the thread runs on
/// until its own 45 s stop and current call end, and a new read may start beside it.)
fn start_ble_run(inner: &Arc<Inner>, st: &mut State, only: Option<Vec<String>>) -> Arc<Run> {
    if let Some(running) = &st.ble_run {
        return running.clone();
    }
    let run = Arc::new(Run::default());
    st.ble_run = Some(run.clone());
    let weak: Weak<Inner> = Arc::downgrade(inner);
    let source = inner.source.clone();
    let timeout = inner.timing.ble_timeout;
    let this = run.clone();
    let started = thread::Builder::new().name("ble-batteries-run".into()).spawn(move || {
        let (tx, rx) = mpsc::channel();
        let so_far: Arc<Mutex<Option<Vec<Found>>>> = Arc::new(Mutex::new(None));
        let found = so_far.clone();
        let reader = thread::Builder::new().name("ble-batteries".into()).spawn(move || {
            let keep = |list: &[Found]| *found.lock().unwrap_or_else(PoisonError::into_inner) = Some(list.to_vec());
            if let Some(list) = crate::reader::guard(|| source.read_ble(only.as_deref(), &keep)) {
                let _ = tx.send(list);
            }
        });
        let list = reader
            .ok()
            .and_then(|_| rx.recv_timeout(timeout).ok())
            .or_else(|| so_far.lock().unwrap_or_else(PoisonError::into_inner).take());
        if let Some(inner) = weak.upgrade() {
            inner.ble_done(&this, list);
        }
        this.finish();
    });
    if started.is_err() {
        st.ble_run = None;
        run.finish();
    }
    run
}

/// The watcher (system-batteries.exe --every 10): a Windows scan now and every 10 s after.
fn spawn_watcher(inner: &Arc<Inner>) -> Option<Worker> {
    let weak = Arc::downgrade(inner);
    let source = inner.source.clone();
    let every = inner.timing.watch_every;
    Worker::spawn("system-batteries", move |signal| loop {
        let list: Vec<Found> = source.scan().into_iter().filter(valid).collect();
        let Some(inner) = weak.upgrade() else { return };
        {
            let mut st = inner.lock();
            if signal.is_stopped() {
                return; // killed mid-scan: its line never arrives
            }
            st.remember(list);
        }
        drop(inner);
        if signal.sleep(every) {
            return;
        }
    })
}

/// `setInterval(() => readBle(bleOnly), BLE_EVERY_MS)`: re-armed from when it fired, like a
/// Node interval, and reading `bleOnly` as it is then.
fn spawn_ble_timer(inner: &Arc<Inner>) -> Option<Worker> {
    let weak = Arc::downgrade(inner);
    let every = inner.timing.ble_every;
    Worker::spawn("ble-batteries-timer", move |signal| loop {
        if signal.sleep(every) {
            return;
        }
        let Some(inner) = weak.upgrade() else { return };
        let mut st = inner.lock();
        if signal.is_stopped() {
            return; // cleared meanwhile
        }
        let only = st.ble_only.clone();
        start_ble_run(&inner, &mut st, only);
    })
}

impl Default for SystemBatteries {
    fn default() -> Self {
        SystemBatteries::new()
    }
}

impl SystemBatteries {
    /// Nothing read yet; nothing runs until [`scan`](Self::scan) or
    /// [`start_watching`](Self::start_watching).
    pub fn new() -> Self {
        SystemBatteries::with_source(Arc::new(Windows), Timing::default())
    }

    /// The one instance for the whole app, as system-batteries.js kept its state at module level
    /// (`latest`, `ble`, the watcher and the LE timer). [`new`](Self::new) gives a separate one.
    pub fn global() -> &'static SystemBatteries {
        static GLOBAL: LazyLock<SystemBatteries> = LazyLock::new(SystemBatteries::new);
        &GLOBAL
    }

    fn with_source(source: Arc<dyn Source>, timing: Timing) -> Self {
        SystemBatteries { inner: Arc::new(Inner { source, timing, state: Mutex::new(State::default()) }) }
    }

    /// `isSystemId(id)`: read through Windows rather than HID ("bt:", "ble:", "xinput:", "audio:").
    pub fn is_system_id(id: &str) -> bool {
        is_system_id(id)
    }

    /// `list()`: the last Windows scan, then every LE level read so far (an LE device not read
    /// for two rounds shows as not connected, keeping its level).
    pub fn list(&self) -> Vec<Found> {
        self.inner.list_at(Instant::now())
    }

    /// `get(id)`: from the last Windows scan, else from the LE levels (with the same staleness
    /// rule as [`list`](Self::list)).
    pub fn get(&self, id: &str) -> Option<Found> {
        self.inner.get_at(id, Instant::now())
    }

    /// `hasScanned()`: a Windows scan has come in lately. Until then the poller leaves cards read
    /// through Windows as they are, with their last level and its age, rather than off.
    pub fn has_scanned(&self) -> bool {
        self.inner.recent(&self.inner.lock(), Instant::now())
    }

    /// `scan()`: one fresh look, for the Add device list. One Windows scan (given up after 20 s),
    /// and the LE read of every paired LE device Windows has no level for, which this waits for
    /// at most 8 s (the read goes on, and what it finds shows up on the next look). An LE read
    /// already running (the timer's) is joined, not started twice. Returns that scan, then every
    /// LE level read so far as it was read (`Array.from(ble.values())`: no staleness rule here).
    /// Blocks; empty when not on Windows.
    pub fn scan(&self) -> Vec<Found> {
        let inner = &self.inner;
        if !inner.source.supported() {
            return Vec::new();
        }
        let started = Instant::now();
        let run = {
            let mut st = inner.lock();
            start_ble_run(inner, &mut st, None)
        };
        let list = inner.run_scan();
        run.wait((started + inner.timing.ble_scan_wait).saturating_duration_since(Instant::now()));
        let mut st = inner.lock();
        if let Some(list) = &list {
            st.remember(list.clone());
        }
        list.unwrap_or_default().into_iter().chain(st.ble.iter().map(|(d, _)| d.clone())).collect()
    }

    /// `selfTest()`, for the support check: can a Windows scan run at all, and how many levels does
    /// Windows have. Blocks (at most 20 s).
    pub fn self_test(&self) -> Result<usize, String> {
        if !self.inner.source.supported() {
            return Ok(0);
        }
        let timeout = self.inner.timing.scan_timeout;
        self.inner
            .run_scan()
            .map(|list| list.len())
            .ok_or_else(|| format!("the Windows scan didn't finish in {} s", timeout.as_secs()))
    }

    /// `startWatching({ ble })`: keep the Windows scan fresh (every 10 s, the first one now) until
    /// [`stop_watching`](Self::stop_watching). `ble` sets the LE devices read every 5 minutes
    /// (the first read now): a list of MACs (poller.js passes the ones saved cards read
    /// directly; empty for none), `true` for every LE device without a Windows level, or
    /// [`BleWatch`]. The same list again leaves the timer running; a different one restarts it.
    /// Does nothing when not on Windows.
    pub fn start_watching(&self, ble: impl Into<BleWatch>) {
        let inner = &self.inner;
        if !inner.source.supported() {
            return;
        }
        let mut st = inner.lock();
        match ble.into().timer() {
            Some(wanted) => {
                let changed = st.ble_only != wanted;
                st.ble_only = wanted;
                if changed || !st.ble_timer.as_ref().is_some_and(Worker::alive) {
                    if let Some(old) = st.ble_timer.take() {
                        old.stop();
                    }
                    let only = st.ble_only.clone();
                    start_ble_run(inner, &mut st, only);
                    st.ble_timer = spawn_ble_timer(inner);
                }
            }
            None => {
                if let Some(old) = st.ble_timer.take() {
                    old.stop();
                }
            }
        }
        // One that is still there but gave nothing for too long hangs in Windows: replaced too.
        let silent = st.seen_at.max(st.watching_since).is_some_and(|at| at.elapsed() > inner.timing.scan_stale);
        if st.watcher.as_ref().is_some_and(Worker::alive) && !silent {
            return;
        }
        if let Some(ended) = st.watcher.take() {
            ended.stop();
        }
        st.watcher = spawn_watcher(inner);
        st.watching_since = Some(Instant::now());
    }

    /// `stopWatching()`: no more Windows scans or LE timer. An LE read already running still
    /// finishes and keeps what it reads.
    pub fn stop_watching(&self) {
        let mut st = self.inner.lock();
        if let Some(watcher) = st.watcher.take() {
            watcher.stop();
        }
        if let Some(timer) = st.ble_timer.take() {
            timer.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUSE_MAC: &str = "AABBCCDDEEFF";

    fn found(id: &str, capacity: u8) -> Found {
        Found { id: id.into(), name: "Mouse".into(), kind: "bluetooth".into(), capacity, connected: true, device_type: None, charging: None }
    }

    fn ids(list: &[Found]) -> Vec<&str> {
        list.iter().map(|d| d.id.as_str()).collect()
    }

    fn macs(list: &[&str]) -> Vec<String> {
        list.iter().map(|m| m.to_string()).collect()
    }

    // test/review-1221 'R18: an old Windows scan is not passed on as a reading'
    #[test]
    fn an_old_windows_scan_is_not_passed_on_as_a_reading() {
        let sys = SystemBatteries::with_source(Arc::new(Windows), Timing::default());
        let now = Instant::now();
        sys.inner.lock().remember(vec![found("bt:x", 80)]);
        assert_eq!(sys.inner.get_at("bt:x", now).unwrap().capacity, 80);
        assert!(sys.has_scanned());
        let later = now + SCAN_STALE + Duration::from_secs(1);
        assert!(sys.inner.get_at("bt:x", later).is_none());
        assert!(sys.inner.list_at(later).is_empty());
        assert!(!sys.inner.recent(&sys.inner.lock(), later), "the card waits and keeps its last level");
    }

    fn wait_until(what: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if what() {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// Stands in for Windows: scans give `windows`, LE reads give `ble` once `finish()` is called
    /// (at once when built `open`).
    struct Fake {
        supported: bool,
        windows: Mutex<Vec<Found>>,
        scan_delay: Duration,
        /// The thread each scan ran on: "system-batteries" (the watcher) or
        /// "system-batteries-scan" (a one-off scan).
        scans: Mutex<Vec<String>>,
        ble: Mutex<Vec<Found>>,
        /// What an LE read reports as read so far before it waits for `finish()`.
        ble_so_far: Mutex<Option<Vec<Found>>>,
        ble_calls: Mutex<Vec<Option<Vec<String>>>>,
        open: Mutex<bool>,
        gate: Condvar,
    }

    impl Fake {
        fn new(open: bool) -> Arc<Fake> {
            Arc::new(Fake {
                supported: true,
                windows: Mutex::new(Vec::new()),
                scan_delay: Duration::ZERO,
                scans: Mutex::new(Vec::new()),
                ble: Mutex::new(vec![found("ble:AABBCCDDEEFF", 70)]),
                ble_so_far: Mutex::new(None),
                ble_calls: Mutex::new(Vec::new()),
                open: Mutex::new(open),
                gate: Condvar::new(),
            })
        }

        fn finish(&self) {
            *self.open.lock().unwrap() = true;
            self.gate.notify_all();
        }

        fn ble_calls(&self) -> Vec<Option<Vec<String>>> {
            self.ble_calls.lock().unwrap().clone()
        }

        fn scans_on(&self, thread: &str) -> usize {
            self.scans.lock().unwrap().iter().filter(|t| *t == thread).count()
        }
    }

    impl Source for Fake {
        fn supported(&self) -> bool {
            self.supported
        }

        fn scan(&self) -> Vec<Found> {
            self.scans.lock().unwrap().push(thread::current().name().unwrap_or_default().to_string());
            thread::sleep(self.scan_delay);
            self.windows.lock().unwrap().clone()
        }

        fn read_ble(&self, only: Option<&[String]>, so_far: &dyn Fn(&[Found])) -> Vec<Found> {
            self.ble_calls.lock().unwrap().push(only.map(<[String]>::to_vec));
            if let Some(list) = self.ble_so_far.lock().unwrap().clone() {
                so_far(&list);
            }
            let mut open = self.open.lock().unwrap();
            while !*open {
                open = self.gate.wait(open).unwrap();
            }
            self.ble.lock().unwrap().clone()
        }
    }

    fn system(fake: &Arc<Fake>, timing: Timing) -> SystemBatteries {
        SystemBatteries::with_source(fake.clone(), timing)
    }

    // protocols.test.js: a Windows scan parses one device or many, and rejects nonsense
    #[test]
    fn a_windows_scan_parses_one_device_or_many_and_rejects_nonsense() {
        assert_eq!(parse_scan(r#"[{"id":"bt:1","name":"Mouse","capacity":90,"connected":true}]"#).unwrap().len(), 1);
        assert_eq!(parse_scan(r#"{"id":"bt:1","name":"Mouse","capacity":90}"#).unwrap().len(), 1);
        assert_eq!(parse_scan(r#"[{"id":"bt:1","capacity":250}]"#).unwrap().len(), 0);
        assert_eq!(parse_scan("not json"), None);
    }

    // test/tray-light 'a Bluetooth device keeps the type Windows gives it (#378)'
    #[test]
    fn a_bluetooth_device_keeps_the_type_windows_gives_it() {
        let list = parse_scan(r#"[{"id":"bt:BTHLE-DEV_F01C8A5CEAC2","name":"Rockfall 3 WL","kind":"bluetooth","capacity":80,"connected":true,"type":"keyboard"}]"#).unwrap();
        assert_eq!(list[0].device_type.as_deref(), Some("keyboard"));
        assert_eq!(crate::icons::device_icon_name(&list[0].name, "", None, list[0].device_type.as_deref()), "keyboard");
        assert_eq!(crate::icons::device_icon_name(&list[0].name, "", None, None), "plug", "the name alone says nothing");
        assert_eq!(serde_json::to_value(&list[0]).unwrap()["type"], "keyboard", "the helper's JSON key");
    }

    #[test]
    fn parse_scan_reads_the_helpers_fields() {
        let line = r#"[{"id":"bt:BTHLE\\Dev_d228599c0140\\8&1420c792&0&d228599c0140","name":"MX Master 4","kind":"bluetooth","capacity":95,"connected":false},{"id":"xinput:0","name":"Xbox controller 1","kind":"xinput","capacity":100,"connected":true}]"#;
        let list = parse_scan(line).unwrap();
        assert_eq!(list[0], Found {
            id: r"bt:BTHLE\Dev_d228599c0140\8&1420c792&0&d228599c0140".into(),
            name: "MX Master 4".into(),
            kind: "bluetooth".into(),
            capacity: 95,
            connected: false,
            device_type: None,
            charging: None,
        });
        assert_eq!(ids(&list), ["bt:BTHLE\\Dev_d228599c0140\\8&1420c792&0&d228599c0140", "xinput:0"]);
        // what the helper printed is what Found serializes to
        assert_eq!(serde_json::to_string(&list).unwrap(), line);
        // no connected field reads as not connected (JS: undefined)
        assert!(!parse_scan(r#"{"id":"bt:1","capacity":90}"#).unwrap()[0].connected);
        // the edges of the level, a missing or empty id, and things that aren't devices
        assert_eq!(ids(&parse_scan(r#"[{"id":"a","capacity":0},{"id":"b","capacity":100},{"id":"c","capacity":-1},{"id":"d","capacity":101}]"#).unwrap()), ["a", "b"]);
        assert_eq!(parse_scan(r#"[{"capacity":50},{"id":"","capacity":50},{"id":"x"},null,5,"bt:1"]"#), Some(vec![]));
        assert_eq!(parse_scan("[]"), Some(vec![]));
        assert_eq!(parse_scan("null"), Some(vec![])); // JSON, just no device
        assert_eq!(parse_scan(""), None);
    }

    #[test]
    fn system_ids() {
        assert!(SystemBatteries::is_system_id(r"bt:BTHENUM\DEV_D228599C0140"));
        assert!(is_system_id("ble:D228599C0140"));
        assert!(is_system_id("xinput:0"));
        assert!(!is_system_id("1:2:abc"));
        assert!(!is_system_id("BT:x")); // the JS pattern is case-sensitive
        assert!(!is_system_id("btx:1"));
        assert!(!is_system_id("xinput"));
        // dddee42: Misiom headsets through Misiom's audio driver
        assert!(is_system_id("audio:39a5:3ff1"));
        assert!(!is_system_id("audio"));
    }

    // review-fixes.test.js F1: a Bluetooth LE reading not refreshed for two rounds shows as not
    // connected
    #[test]
    fn an_le_reading_not_refreshed_for_two_rounds_shows_as_not_connected() {
        let sys = system(&Fake::new(true), Timing::default());
        let id = "ble:aabbccddeeff";
        let now = Instant::now();
        sys.inner.lock().ble.push((Found { capacity: 80, ..found(id, 0) }, now));
        assert!(sys.inner.get_at(id, now).unwrap().connected);
        assert!(sys.get(id).unwrap().connected);
        let later = now + Duration::from_millis(BLE_STALE_MS + 1);
        assert!(!sys.inner.get_at(id, later).unwrap().connected);
        assert_eq!(sys.inner.get_at(id, later).unwrap().capacity, 80);
        assert!(!sys.inner.list_at(later).iter().find(|d| d.id == id).unwrap().connected);
        // BLE_STALE_MS itself is not over the limit yet
        assert!(sys.inner.get_at(id, now + Duration::from_millis(BLE_STALE_MS)).unwrap().connected);
        assert_eq!(Timing::default().ble_stale(), Duration::from_millis(BLE_STALE_MS));
        assert_eq!(BLE_STALE_MS, 660_000);
    }

    // ble-reader.test.js: the LE reader asks only for the tracked devices, and a second start
    // joins the running one
    #[test]
    fn the_le_reader_asks_only_for_the_tracked_devices_and_a_second_start_joins_the_running_one() {
        let fake = Fake::new(false);
        let sys = system(&fake, Timing::default());
        sys.start_watching(macs(&[MOUSE_MAC]));
        assert!(wait_until(|| fake.ble_calls().len() == 1));
        assert_eq!(fake.ble_calls(), [Some(macs(&[MOUSE_MAC]))]);
        // Add device's scan while the timer's read is still running: no second reader.
        let scanning = {
            let sys = sys.clone();
            thread::spawn(move || sys.scan())
        };
        assert!(wait_until(|| fake.scans_on("system-batteries-scan") == 1)); // past its LE start
        thread::sleep(Duration::from_millis(50));
        assert_eq!(fake.ble_calls().len(), 1);
        fake.finish();
        let list = scanning.join().unwrap();
        assert_eq!(ids(&list), ["ble:AABBCCDDEEFF"]);
        assert_eq!(sys.get("ble:AABBCCDDEEFF").unwrap().capacity, 70);
        // The same devices again: the timer keeps going, nothing new starts.
        sys.start_watching(macs(&[MOUSE_MAC]));
        thread::sleep(Duration::from_millis(50));
        assert_eq!(fake.ble_calls().len(), 1);
        sys.stop_watching();
    }

    #[test]
    fn a_scan_lists_windows_then_le_and_remembers_the_windows_part() {
        let fake = Fake::new(true);
        *fake.windows.lock().unwrap() = vec![found("bt:1", 90), found("bt:2", 250), found("xinput:0", 35)];
        let sys = system(&fake, Timing::default());
        assert!(!sys.has_scanned());
        assert_eq!(sys.get("bt:1"), None);
        let list = sys.scan();
        assert_eq!(ids(&list), ["bt:1", "xinput:0", "ble:AABBCCDDEEFF"]); // over 100 is dropped
        assert!(sys.has_scanned());
        assert_eq!(sys.get("bt:1").unwrap().capacity, 90);
        assert_eq!(sys.get("bt:2"), None);
        assert_eq!(ids(&sys.list()), ["bt:1", "xinput:0", "ble:AABBCCDDEEFF"]);
        // every paired LE device Windows has no level for
        assert_eq!(fake.ble_calls(), [None]);
        // a scan doesn't start the background threads
        assert!(sys.inner.lock().watcher.is_none() && sys.inner.lock().ble_timer.is_none());
    }

    #[test]
    fn a_scan_waits_for_the_le_read_only_so_long() {
        let fake = Fake::new(false);
        *fake.windows.lock().unwrap() = vec![found("bt:1", 90)];
        let timing = Timing { ble_scan_wait: Duration::from_millis(100), ..Timing::default() };
        let sys = system(&fake, timing);
        let started = Instant::now();
        let list = sys.scan();
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(100) && took < Duration::from_secs(4), "{took:?}");
        assert_eq!(ids(&list), ["bt:1"]); // the LE level isn't in yet
        fake.finish();
        // it lands when the read ends, and the next look has it
        assert!(wait_until(|| sys.get("ble:AABBCCDDEEFF").is_some()));
        assert!(wait_until(|| sys.inner.lock().ble_run.is_none()));
        assert_eq!(ids(&sys.scan()), ["bt:1", "ble:AABBCCDDEEFF"]);
    }

    #[test]
    fn an_le_read_that_takes_too_long_counts_as_failed() {
        let fake = Fake::new(false);
        let timing = Timing { ble_timeout: Duration::from_millis(100), ..Timing::default() };
        let sys = system(&fake, timing);
        sys.start_watching(macs(&[MOUSE_MAC]));
        assert!(wait_until(|| fake.ble_calls().len() == 1));
        assert!(wait_until(|| sys.inner.lock().ble_run.is_none())); // given up
        fake.finish(); // its answer comes too late
        thread::sleep(Duration::from_millis(100));
        assert_eq!(sys.get("ble:AABBCCDDEEFF"), None);
        sys.stop_watching();
    }

    // more-drivers.test.js 'the Bluetooth LE reader keeps the last full list line, even from a run
    // stopped early (issue #329)' (upgrade-electron c6788cd)
    #[test]
    fn an_le_read_that_takes_too_long_keeps_what_it_read_so_far() {
        let fake = Fake::new(false);
        *fake.ble_so_far.lock().unwrap() = Some(vec![found("ble:AABBCCDDEEFF", 55), found("ble:112233445566", 40)]);
        let timing = Timing { ble_timeout: Duration::from_millis(100), ..Timing::default() };
        let sys = system(&fake, timing);
        sys.start_watching(macs(&[MOUSE_MAC]));
        assert!(wait_until(|| fake.ble_calls().len() == 1));
        assert!(wait_until(|| sys.inner.lock().ble_run.is_none())); // given up
        assert_eq!(sys.get("ble:AABBCCDDEEFF").map(|d| d.capacity), Some(55));
        assert_eq!(sys.get("ble:112233445566").map(|d| d.capacity), Some(40));
        fake.finish(); // the full answer comes too late
        thread::sleep(Duration::from_millis(100));
        assert_eq!(sys.get("ble:AABBCCDDEEFF").map(|d| d.capacity), Some(55));
        sys.stop_watching();
    }

    #[test]
    fn an_le_device_that_does_not_answer_keeps_its_last_level() {
        let fake = Fake::new(true);
        let sys = system(&fake, Timing::default());
        sys.scan();
        assert_eq!(sys.get("ble:AABBCCDDEEFF").unwrap().capacity, 70);
        *fake.ble.lock().unwrap() = vec![found("ble:112233445566", 40)]; // the mouse is asleep
        sys.scan();
        assert_eq!(sys.get("ble:AABBCCDDEEFF").unwrap().capacity, 70);
        assert_eq!(ids(&sys.list()), ["ble:AABBCCDDEEFF", "ble:112233445566"]);
        *fake.ble.lock().unwrap() = vec![found("ble:AABBCCDDEEFF", 65), found("ble:000000000000", 120)];
        sys.scan();
        assert_eq!(sys.get("ble:AABBCCDDEEFF").unwrap().capacity, 65);
        assert_eq!(sys.get("ble:000000000000"), None); // over 100
    }

    #[test]
    fn the_watcher_scans_every_few_seconds_until_stopped() {
        let fake = Fake::new(true);
        *fake.windows.lock().unwrap() = vec![found("bt:1", 90)];
        let timing = Timing { watch_every: Duration::from_millis(30), ..Timing::default() };
        let sys = system(&fake, timing);
        sys.start_watching(BleWatch::Off);
        assert!(wait_until(|| sys.has_scanned())); // the first scan comes at once
        assert_eq!(sys.get("bt:1").unwrap().capacity, 90);
        *fake.windows.lock().unwrap() = vec![found("bt:1", 80)];
        assert!(wait_until(|| sys.get("bt:1").unwrap().capacity == 80));
        // starting again while it runs doesn't start a second one
        sys.start_watching(BleWatch::Off);
        assert_eq!(sys.inner.lock().watcher.iter().count(), 1);
        sys.stop_watching();
        let scans = fake.scans_on("system-batteries");
        thread::sleep(Duration::from_millis(150));
        assert!(fake.scans_on("system-batteries") <= scans + 1); // one may have been under way
        assert!(fake.ble_calls().is_empty()); // no LE devices, no LE read
        // and again after a stop
        sys.start_watching(BleWatch::Off);
        assert!(wait_until(|| fake.scans_on("system-batteries") >= scans + 2));
        sys.stop_watching();
    }

    #[test]
    fn the_le_timer_restarts_only_when_its_list_changes() {
        let fake = Fake::new(true);
        let sys = system(&fake, Timing::default());
        let idle = || sys.inner.lock().ble_run.is_none();
        sys.start_watching(macs(&[MOUSE_MAC]));
        assert!(wait_until(|| fake.ble_calls().len() == 1 && idle()));
        sys.start_watching(macs(&[MOUSE_MAC]));
        thread::sleep(Duration::from_millis(50));
        assert_eq!(fake.ble_calls().len(), 1);
        sys.start_watching(macs(&["112233445566", MOUSE_MAC]));
        assert!(wait_until(|| fake.ble_calls().len() == 2 && idle()));
        assert_eq!(fake.ble_calls()[1], Some(macs(&["112233445566", MOUSE_MAC])));
        // no LE devices left: the timer stops
        sys.start_watching(Vec::<String>::new());
        assert!(sys.inner.lock().ble_timer.is_none());
        thread::sleep(Duration::from_millis(50));
        assert_eq!(fake.ble_calls().len(), 2);
        // every LE device (opts.ble === true)
        sys.start_watching(true);
        assert!(wait_until(|| fake.ble_calls().len() == 3 && idle()));
        assert_eq!(fake.ble_calls()[2], None);
        sys.stop_watching();
        assert!(sys.inner.lock().ble_timer.is_none() && sys.inner.lock().watcher.is_none());
    }

    #[test]
    fn the_le_timer_reads_again_every_round() {
        let fake = Fake::new(true);
        let timing = Timing { ble_every: Duration::from_millis(40), ..Timing::default() };
        let sys = system(&fake, timing);
        sys.start_watching(macs(&[MOUSE_MAC]));
        assert!(wait_until(|| fake.ble_calls().len() >= 3));
        assert!(fake.ble_calls().iter().all(|only| *only == Some(macs(&[MOUSE_MAC]))));
        sys.stop_watching();
        let reads = fake.ble_calls().len();
        thread::sleep(Duration::from_millis(200));
        assert!(fake.ble_calls().len() <= reads + 1);
    }

    #[test]
    fn dropping_the_last_handle_stops_the_threads() {
        let fake = Fake::new(true);
        let timing = Timing { watch_every: Duration::from_millis(20), ..Timing::default() };
        let sys = system(&fake, timing);
        let other = sys.clone();
        sys.start_watching(BleWatch::Off);
        assert!(wait_until(|| fake.scans_on("system-batteries") >= 2));
        drop(sys);
        assert!(other.has_scanned()); // a clone shares the state and keeps it running
        let scans = fake.scans_on("system-batteries");
        assert!(wait_until(|| fake.scans_on("system-batteries") >= scans + 2));
        drop(other);
        let scans = fake.scans_on("system-batteries");
        thread::sleep(Duration::from_millis(150));
        assert!(fake.scans_on("system-batteries") <= scans + 1);
    }

    #[test]
    fn a_repeated_id_keeps_its_first_place_and_last_value() {
        let fake = Fake::new(true);
        *fake.windows.lock().unwrap() = vec![found("bt:1", 50), found("bt:2", 60), found("bt:1", 70)];
        let sys = system(&fake, Timing::default());
        assert_eq!(ids(&sys.scan()), ["bt:1", "bt:2", "bt:1", "ble:AABBCCDDEEFF"]); // the scan as read
        let list = sys.list();
        assert_eq!(ids(&list), ["bt:1", "bt:2", "ble:AABBCCDDEEFF"]);
        assert_eq!(list[0].capacity, 70);
    }

    #[test]
    fn the_self_test_counts_what_windows_has() {
        let fake = Fake::new(true);
        *fake.windows.lock().unwrap() = vec![found("bt:1", 90), found("bt:2", 250)];
        let sys = system(&fake, Timing::default());
        assert_eq!(sys.self_test(), Ok(1));
        assert!(!sys.has_scanned()); // a check, not a scan
        let slow = Arc::new(Fake { scan_delay: Duration::from_millis(300), ..Arc::into_inner(Fake::new(true)).unwrap() });
        let sys = system(&slow, Timing { scan_timeout: Duration::from_millis(50), ..Timing::default() });
        assert!(sys.self_test().is_err());
        // a scan that took too long leaves the last one in place
        assert_eq!(ids(&sys.scan()), ["ble:AABBCCDDEEFF"]);
        assert!(!sys.has_scanned());
    }

    #[test]
    fn nothing_runs_where_windows_is_not() {
        let fake = Arc::new(Fake { supported: false, ..Arc::into_inner(Fake::new(true)).unwrap() });
        let sys = system(&fake, Timing::default());
        assert!(sys.scan().is_empty());
        sys.start_watching(true);
        assert!(sys.inner.lock().watcher.is_none() && sys.inner.lock().ble_timer.is_none());
        assert_eq!(sys.self_test(), Ok(0));
        assert!(fake.scans.lock().unwrap().is_empty() && fake.ble_calls().is_empty());
    }

    #[test]
    fn ble_watch_from_what_the_poller_passes() {
        assert_eq!(BleWatch::from(macs(&[MOUSE_MAC])).timer(), Some(Some(macs(&[MOUSE_MAC]))));
        assert_eq!(BleWatch::from(macs(&[MOUSE_MAC]).as_slice()), BleWatch::Only(macs(&[MOUSE_MAC])));
        assert_eq!(BleWatch::from(Vec::<String>::new()).timer(), None);
        assert_eq!(BleWatch::from(true).timer(), Some(None));
        assert_eq!(BleWatch::from(false).timer(), None);
        assert_eq!(BleWatch::default(), BleWatch::Off);
    }

    /// Runs the real Windows scan once (the device manager and XInput; nothing is sent to any
    /// device).
    #[cfg(windows)]
    #[test]
    fn the_real_self_test_runs() {
        assert!(SystemBatteries::new().self_test().is_ok());
    }
}
