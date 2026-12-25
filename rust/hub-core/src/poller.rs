//! The poller: reads every saved card on a timer and keeps the store up to date. Port of
//! src/main/poller.js. The devices are talked to on the [`Reader`]'s thread, one call at a time, and
//! the poller waits only so long for each (hid-client.js's limits).
//!
//! It runs on its own thread as a small actor: the app sends [`Command`]s (poll now, restart, a
//! USB change, headset events, or a job that needs the HID devices to itself, like a calibration
//! scan), and the poller calls back with each updated card.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use regex::Regex;
use std::sync::LazyLock;

use crate::cable;
use crate::card::{Card, Link};
use crate::diagnostics::is_expected_failure;
use crate::drivers::{self, Driver};
use crate::history::{is_false_zero, push_history, without_false_zeros};
use crate::system::usb_watch;
use crate::identity::{self, identity_of, identity_of_card, identity_of_live, plan_merges, plan_receiver_moves, plan_serial_moves, routes_of};
use crate::notifier::now_ms;
use crate::reader::Reader;
use crate::store::Store;
use crate::{log, Hid, LogicalDevice, Profile, Reading, Res};

/// Mice and keyboards nap shortly after the last touch, and the receiver then answers as it does
/// for a switched-off one (measured on a VXE R1 Pro: naps ~10 s after the mouse stops, and from
/// ~30 s gives the same answers as when off). One that answered within this long is taken to be
/// napping and keeps its normal look; after it, it really is asleep or off. Headsets don't nap.
pub const NAP_MS: i64 = 2 * 60 * 1000;
/// While a device naps it is looked at this often, so any moment of use is seen.
pub const NAP_RECHECK: Duration = Duration::from_secs(15);
/// Enumerating every HID device is slow and was crash-prone in node-hid, so the list is cached
/// and refreshed every 5 minutes or when a read fails.
pub const LIVE_TTL: Duration = Duration::from_secs(5 * 60);
/// A device that keeps coming and going is read at most this often for it.
pub const USB_POLL_GAP: Duration = Duration::from_secs(5);

/// hid-client.js: how long one read may take, and one by a driver that listens for a device's own
/// reports or samples several times ([`Driver::slow`]).
const READ_LIMIT: Duration = Duration::from_secs(12);
const SLOW_READ_LIMIT: Duration = Duration::from_secs(20);
const IDENTIFY_LIMIT: Duration = Duration::from_secs(4);
/// hid-client.js `enumerate`: a PC with many USB devices or a slow receiver takes several seconds.
const LIST_LIMIT: Duration = Duration::from_secs(20);
/// hid-client.js `capture`: more than the 30 s scan and its setup.
const JOB_LIMIT: Duration = Duration::from_secs(45);
/// poller.js UNKNOWN_GAP_MS: a first reading this long after the last history point says the device may
/// have been off meanwhile.
const UNKNOWN_GAP_MS: i64 = 30 * 60 * 1000;
/// A device that doesn't answer is waited for in vain on every poll, and the other cards wait with
/// it. One that took this long not to answer is asked again only after [`REST_FACTOR`] times as
/// long, [`REST_MAX`] at most (under the usual minute between polls, so only shorter intervals skip
/// it). A Refresh or a USB change asks at once.
const REST_FROM: Duration = Duration::from_secs(1);
const REST_FACTOR: u32 = 10;
const REST_MAX: Duration = Duration::from_secs(50);

/// How long to leave a device alone after `took` without an answer.
fn rest_after(took: Duration) -> Option<Duration> {
    (took >= REST_FROM).then(|| (took * REST_FACTOR).min(REST_MAX))
}

const TREND_WINDOW_MS: i64 = 30 * 60 * 1000;
const TREND_GAP_MS: i64 = 20 * 60 * 1000;
const TREND_MAX_STEP: i64 = 5;
const TREND_MIN_RISE: i64 = 2;

static STALE_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)cannot open|could not read|could not (get|send) feature report").unwrap());
static TURNED_OFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bis off$").unwrap());
static NOT_ANSWERING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bis not answering$").unwrap());
static HEADSET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^headset\b").unwrap());
static TIMED_OUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)timeout|timed out").unwrap());
static BLE_ROUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^ble:([0-9A-F]{12})$").unwrap());

fn is_away_message(message: &str) -> bool {
    TURNED_OFF.is_match(message) || NOT_ANSWERING.is_match(message)
}

/// poller.js `isAway`: the device's receiver or dongle says it isn't there, and that should show.
pub fn is_away(message: &str, last_reading_at: Option<f64>, now: i64) -> bool {
    let read = last_reading_at.filter(|t| *t != 0.0);
    if !TURNED_OFF.is_match(message) && !(NOT_ANSWERING.is_match(message) && read.is_some()) {
        return false;
    }
    if HEADSET.is_match(message) {
        return true;
    }
    match read {
        None => true,
        Some(at) => now as f64 - at >= NAP_MS as f64,
    }
}

/// poller.js `isNapping`: the receiver says it isn't there, but it answered recently enough.
pub fn is_napping(message: &str, last_reading_at: Option<f64>, now: i64) -> bool {
    let read = last_reading_at.filter(|t| *t != 0.0);
    is_away_message(message) && !is_away(message, last_reading_at, now) && read.is_some_and(|at| (now as f64 - at) < NAP_MS as f64)
}

/// poller.js `stillAway`: a device shown as away stays that way until it answers.
fn still_away(card: &Card, message: &str) -> bool {
    card.is_offline() && is_away_message(card.last_error.as_deref().unwrap_or("")) && TIMED_OUT.is_match(message)
}

/// What the Windows battery sources (system-batteries.js) report for one device.
#[derive(Debug, Clone, PartialEq)]
pub struct WinDevice {
    /// "bt:<pnp id>", "ble:<MAC>" or "xinput:<n>".
    pub id: String,
    pub name: String,
    /// "bluetooth" or "xinput".
    pub kind: String,
    pub capacity: Option<u8>,
    pub connected: bool,
    /// "keyboard" or "mouse": what Windows made of a Bluetooth device (issue #378).
    pub device_type: Option<String>,
    /// Whether it charges, when the reader says (Apple and XP-Pen over Bluetooth LE).
    pub charging: Option<bool>,
}

/// The Windows battery watcher the poller reads Windows routes from (system-batteries.js API).
pub trait WindowsSource: Send + Sync {
    fn has_scanned(&self) -> bool;
    /// One scan now (blocking).
    fn scan(&self);
    fn list(&self) -> Vec<WinDevice>;
    fn get(&self, id: &str) -> Option<WinDevice>;
    fn start_watching(&self, ble_macs: Vec<String>);
    fn stop_watching(&self);
}

/// What the MCHOSE V9 Turbo+ listener reports (monitor.js events).
#[derive(Debug, Clone, PartialEq)]
pub enum HeadsetMsg {
    Reading { capacity: u8, charging: Option<bool> },
    /// "connected", "disconnected", "off", "cable", "uncabled", ...
    Status(String),
}

/// Starts and stops the event-driven listeners (monitor.js). Events come back to the poller as
/// [`Command::Headset`] through the sender it is given.
pub trait HeadsetSource: Send {
    fn is_active(&self, id: &str) -> bool;
    fn start(&mut self, id: &str, events: Sender<Command>);
    fn stop_all(&mut self);
}

/// No Windows batteries (tests, or before the watcher exists).
pub struct NoWindows;
impl WindowsSource for NoWindows {
    fn has_scanned(&self) -> bool {
        true
    }
    fn scan(&self) {}
    fn list(&self) -> Vec<WinDevice> {
        Vec::new()
    }
    fn get(&self, _id: &str) -> Option<WinDevice> {
        None
    }
    fn start_watching(&self, _ble_macs: Vec<String>) {}
    fn stop_watching(&self) {}
}

/// No listeners.
pub struct NoHeadsets;
impl HeadsetSource for NoHeadsets {
    fn is_active(&self, _id: &str) -> bool {
        false
    }
    fn start(&mut self, _id: &str, _events: Sender<Command>) {}
    fn stop_all(&mut self) {}
}

/// poller.js `PENDING_RETRY_MS` / `PENDING_RETRIES` (issue #468).
const PENDING_RETRY: Duration = Duration::from_millis(3000);
const PENDING_RETRIES: u32 = 10;

pub type UpdateFn = Box<dyn Fn(&Card) + Send>;
pub type CardsChangedFn = Box<dyn Fn(Option<&str>) + Send>;
pub type HidJob = Box<dyn FnOnce(&mut Hid, &[LogicalDevice]) + Send>;

pub enum Command {
    /// pollOnce. `force` (a manual Refresh) re-scans USB and Windows; `only` limits it to some
    /// cards (the nap re-check). `reply` gets every card updated by this poll.
    Poll { force: bool, only: Option<Vec<String>>, reply: Option<Sender<Vec<Card>>> },
    /// poller.restart: stop the timers and listeners, poll now, and keep polling at the interval
    /// in the store.
    Restart,
    /// Stop polling (the app is quitting).
    Stop,
    /// A HID device came or went (usb-watch).
    UsbChanged,
    /// An event from a headset listener for card `id`.
    Headset { id: String, msg: HeadsetMsg },
    /// Run something that needs the HID devices to itself (a calibration scan, the Add device
    /// list). It gets the HID handle and a fresh device list (fresh = receivers asked again; without
    /// one it is dropped unrun, so its caller sees that the devices couldn't be listed).
    /// `started`, if given, hears when the poller thread takes it up (before the device list), so
    /// a caller can time the work itself apart from the wait behind a poll.
    WithHid { fresh: bool, started: Option<Sender<()>>, job: HidJob },
}

/// The poller thread's handle.
pub struct PollerHandle {
    pub tx: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl PollerHandle {
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    pub fn stop(mut self) {
        let _ = self.tx.send(Command::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Start the poller thread. It polls straight away and then every `pollIntervalSec`.
pub fn spawn(
    store: Arc<Mutex<Store>>,
    windows: Arc<dyn WindowsSource>,
    headsets: Box<dyn HeadsetSource>,
    on_update: UpdateFn,
    on_cards_changed: CardsChangedFn,
) -> PollerHandle {
    let (tx, rx) = mpsc::channel();
    let self_tx = tx.clone();
    let thread = std::thread::Builder::new()
        .name("poller".into())
        .spawn(move || {
            let mut p = Poller::new(store, windows, headsets, on_update, on_cards_changed, self_tx);
            p.run(rx);
        })
        .expect("poller thread");
    PollerHandle { tx, thread: Some(thread) }
}

#[derive(Debug, Clone, Default)]
struct Attempt {
    /// "ok", "no-candidates", "stale", "error", "pending"
    status: &'static str,
    reading: Option<Reading>,
    error: Option<String>,
    /// The reading came over Bluetooth (see Card::bluetooth).
    bluetooth: bool,
    /// What Windows last remembered for a device it can't reach now, and whether that entry is a
    /// Bluetooth one.
    remembered: Option<(u8, bool)>,
}

impl Attempt {
    fn of(status: &'static str) -> Self {
        Attempt { status, ..Default::default() }
    }
    /// JS `{ ...result, ...attempt }`.
    fn merged(self, newer: Attempt) -> Attempt {
        Attempt {
            status: newer.status,
            reading: newer.reading.or(self.reading),
            bluetooth: if newer.reading.is_some() { newer.bluetooth } else { self.bluetooth },
            error: newer.error.or(self.error),
            remembered: newer.remembered.or(self.remembered),
        }
    }
}

pub struct Poller {
    reader: Reader,
    store: Arc<Mutex<Store>>,
    windows: Arc<dyn WindowsSource>,
    headsets: Box<dyn HeadsetSource>,
    on_update: UpdateFn,
    on_cards_changed: CardsChangedFn,
    self_tx: Sender<Command>,

    running: bool,
    next_poll: Option<Instant>,
    interval: Duration,
    nap: Option<(Instant, Vec<String>)>,
    usb_timer: Option<Instant>,
    last_usb_poll: Option<Instant>,

    /// id -> recent (capacity, at) readings, oldest first, for guessing "charging".
    trend: HashMap<String, Vec<(i64, i64)>>,
    live_cache: Option<(Vec<LogicalDevice>, Instant)>,
    /// The list before that one: what is shown as connected when Windows doesn't give a new one.
    last_live: Vec<LogicalDevice>,
    want_fresh: bool,
    /// [`usb_watch::changes`] just before `live_cache` was asked for.
    listed_at_change: Option<u64>,
    /// "<device id>|<first path>" -> the identity it reported (None = refused).
    identities: HashMap<String, Option<String>>,
    identify_failed_at: HashMap<String, Instant>,
    /// Card id -> when a device that took long not to answer is asked again ([`rest_after`]).
    resting: HashMap<String, Instant>,
    /// Whether Windows gave the last device list it was asked for.
    usb_listed: bool,
    /// Cards read since the app started, and cards that were off or gone and are back without a
    /// reading yet (a headset says it is on before it says its level): their next history point says so.
    read_this_run: HashSet<String>,
    was_away: HashSet<String>,
    /// Headsets on their USB cable (the MCHOSE V9 Turbo+ says so).
    headset_on_cable: HashSet<String>,
    /// The cards updated by the poll in progress, for its reply.
    collected: Option<Vec<Card>>,
    /// poller.js `sawPending` / `pendingLeft` / `pendingTimer`: a poll that skipped a card waiting
    /// for Windows' first scan, the re-polls left this start, and when the next one is due.
    saw_pending: bool,
    pending_left: u32,
    pending_retry: Option<Instant>,
}

impl Poller {
    pub fn new(
        store: Arc<Mutex<Store>>,
        windows: Arc<dyn WindowsSource>,
        headsets: Box<dyn HeadsetSource>,
        on_update: UpdateFn,
        on_cards_changed: CardsChangedFn,
        self_tx: Sender<Command>,
    ) -> Self {
        Poller {
            reader: Reader::default(),
            store,
            windows,
            headsets,
            on_update,
            on_cards_changed,
            self_tx,
            running: false,
            next_poll: None,
            interval: Duration::from_secs(60),
            nap: None,
            usb_timer: None,
            last_usb_poll: None,
            trend: HashMap::new(),
            live_cache: None,
            last_live: Vec::new(),
            want_fresh: false,
            listed_at_change: None,
            identities: HashMap::new(),
            identify_failed_at: HashMap::new(),
            resting: HashMap::new(),
            usb_listed: true,
            read_this_run: HashSet::new(),
            was_away: HashSet::new(),
            headset_on_cable: HashSet::new(),
            collected: None,
            saw_pending: false,
            pending_left: 0,
            pending_retry: None,
        }
    }

    fn cards(&self) -> Vec<Card> {
        self.store.lock().unwrap().devices()
    }

    fn card(&self, id: &str) -> Option<Card> {
        self.store.lock().unwrap().get(id)
    }

    /// Changes a card that is still there; `None` when the user removed it while it was read.
    fn update(&mut self, id: &str, patch: impl FnOnce(&mut Card)) -> Option<Card> {
        let mut was = None;
        let card = self.store.lock().unwrap().update(id, |c| {
            was = c.online;
            patch(c);
        });
        if was == Some(false) && card.as_ref().is_some_and(|c| c.online == Some(true)) {
            self.was_away.insert(id.to_string());
        }
        card
    }

    fn update_and_emit(&mut self, id: &str, patch: impl FnOnce(&mut Card)) {
        if let Some(card) = self.update(id, patch) {
            self.emit(&card);
        }
    }

    /// poller.js `isTracked`: a read can take seconds, and the user may remove or hide a device
    /// meanwhile; a late result must not bring it back.
    fn is_tracked(&self, id: &str) -> bool {
        self.card(id).is_some_and(|c| !c.hidden)
    }

    pub fn run(&mut self, rx: Receiver<Command>) {
        self.start();
        loop {
            let now = Instant::now();
            let due = [self.next_poll, self.nap.as_ref().map(|n| n.0), self.usb_timer, self.pending_retry].into_iter().flatten().min();
            let cmd = match due {
                Some(at) if at <= now => None,
                Some(at) => match rx.recv_timeout(at - now) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => break,
                },
            };
            match cmd {
                Some(Command::Stop) => {
                    self.stop();
                    break;
                }
                Some(c) => self.handle(c),
                None => self.fire_timers(),
            }
        }
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Poll { force, only, reply } => {
                let updated = self.poll_once(force, only.as_deref());
                if let Some(r) = reply {
                    let _ = r.send(updated);
                }
            }
            Command::Restart => self.start(),
            Command::Stop => self.stop(),
            Command::UsbChanged => self.on_usb_change(),
            Command::Headset { id, msg } => match msg {
                HeadsetMsg::Reading { capacity, charging } => self.on_headset_reading(&id, Reading { capacity, charging, voltage_mv: None, parts: None, model: None }),
                HeadsetMsg::Status(state) => self.on_headset_status(&id, &state),
            },
            Command::WithHid { fresh, started, job } => {
                if let Some(started) = started {
                    let _ = started.send(());
                }
                if fresh {
                    self.invalidate_live_cache();
                }
                let live = self.live_devices(fresh);
                if fresh && self.live_cache.is_none() {
                    return; // the devices couldn't be listed: `live` is what was there before
                }
                if let Err(e) = self.reader.run("job", JOB_LIMIT, move |hid| job(hid, &live)) {
                    log::error(&format!("poller: job: {e}"));
                }
            }
        }
    }

    fn fire_timers(&mut self) {
        let now = Instant::now();
        if self.usb_timer.is_some_and(|t| t <= now) {
            self.usb_timer = None;
            self.on_usb_change();
        }
        if let Some((at, ids)) = self.nap.clone() {
            if at <= now {
                self.nap = None;
                self.poll_once(false, Some(&ids));
            }
        }
        if self.pending_retry.is_some_and(|t| t <= Instant::now()) {
            self.pending_retry = None;
            if self.running {
                self.timed_poll();
            }
        }
        if let Some(at) = self.next_poll {
            if at <= Instant::now() {
                self.timed_poll();
                // setInterval: a tick that falls inside a running poll is skipped.
                let mut next = at + self.interval;
                while next <= Instant::now() {
                    next += self.interval;
                }
                self.next_poll = Some(next);
            }
        }
    }

    /// poller.js `start`: poll now, then every pollIntervalSec (at least 10 s).
    fn start(&mut self) {
        self.stop();
        let secs = self.store.lock().unwrap().poll_interval_sec().max(10.0);
        self.interval = Duration::from_secs_f64(secs);
        self.running = true;
        self.pending_left = PENDING_RETRIES;
        self.timed_poll();
        self.next_poll = Some(Instant::now() + self.interval);
    }

    /// poller.js `safePoll`: the start's poll and the interval's. A card read through Windows waits
    /// for Windows' first device scan, which a start's first poll usually beats; then it would wait
    /// a whole poll interval for its first reading (issue #468). So while a poll finds such a card
    /// waiting, it is read again a few seconds later, a bounded number of times per start.
    fn timed_poll(&mut self) {
        self.saw_pending = false;
        self.poll_once(false, None);
        if self.saw_pending && self.running && self.pending_left > 0 && self.pending_retry.is_none() {
            self.pending_left -= 1;
            self.pending_retry = Some(Instant::now() + PENDING_RETRY);
        }
    }

    /// poller.js `stop`.
    fn stop(&mut self) {
        self.running = false;
        self.next_poll = None;
        self.pending_retry = None;
        self.pending_left = 0;
        self.usb_timer = None;
        self.nap = None;
        self.headsets.stop_all();
    }

    /// poller.js `onUsbChange`: scan USB again and read the cards now, so a device switching to
    /// its charging cable shows in seconds. Commands arrive between polls, so a change during a
    /// poll is handled right after it, as the JS does with `usbChanged`.
    fn on_usb_change(&mut self) {
        self.list_again();
        if !self.running {
            return;
        }
        if let Some(last) = self.last_usb_poll {
            let ready = last + USB_POLL_GAP;
            if ready > Instant::now() {
                if self.usb_timer.is_none() {
                    self.usb_timer = Some(ready);
                }
                return;
            }
        }
        self.last_usb_poll = Some(Instant::now());
        self.poll_once(false, None);
    }

    /// The device list is out of date, and so is what is known about who doesn't answer.
    fn list_again(&mut self) {
        if let Some((list, _)) = self.live_cache.take() {
            self.last_live = list;
        }
        self.resting.clear();
        self.reader.release_holds();
    }

    fn invalidate_live_cache(&mut self) {
        self.list_again();
        self.want_fresh = true;
        self.identify_failed_at.clear();
    }

    /// poller.js `getLiveDevices` (with hid-worker's enumerate: list, then split receivers).
    fn live_devices(&mut self, force: bool) -> Vec<LogicalDevice> {
        if !force {
            if let Some((list, at)) = &self.live_cache {
                if at.elapsed() < LIVE_TTL {
                    return list.clone();
                }
            }
        }
        let fresh = std::mem::take(&mut self.want_fresh);
        self.listed_at_change = usb_watch::changes();
        let listed = self.reader.run("list", LIST_LIMIT, |hid| hid.list()).and_then(|l| l);
        self.take_list(listed, fresh)
    }

    /// Whether a new list could show a device the last one doesn't. A saved device that is unplugged
    /// made Windows list every USB device again at every poll.
    fn list_may_differ(&self) -> bool {
        self.live_cache.is_none() || may_differ(self.listed_at_change, usb_watch::changes())
    }

    /// The new device list with its receivers split. One failed listing says nothing about the
    /// devices: the last list stands, and the next poll asks again.
    fn take_list(&mut self, listed: Res<Vec<LogicalDevice>>, fresh: bool) -> Vec<LogicalDevice> {
        self.usb_listed = listed.is_ok();
        let list = match listed {
            Ok(l) => l,
            Err(e) => {
                log::error(&format!("poller: {e}"));
                if let Some((list, _)) = self.live_cache.take() {
                    self.last_live = list;
                }
                self.want_fresh |= fresh;
                return self.last_live.clone();
            }
        };
        let ask = list.clone();
        let list = self
            .reader
            .run("receivers", LIST_LIMIT, move |hid| drivers::lightspeed::expand_receivers(hid, ask, fresh))
            .unwrap_or_else(|_| drivers::lightspeed::expand_known_receivers(list));
        self.live_cache = Some((list.clone(), Instant::now()));
        list
    }

    /// One battery read on the reader's thread, within hid-client.js `readBattery`'s limits.
    fn read_device(&mut self, driver: &'static dyn Driver, device: &LogicalDevice, profile: Option<&Profile>) -> Res<Reading> {
        let limit = if driver.slow() { SLOW_READ_LIMIT } else { READ_LIMIT };
        let (target, profile) = (device.clone(), profile.cloned());
        self.reader.run(&device.id, limit, move |hid| driver.read_battery(hid, &target, profile.as_ref())).and_then(|r| r)
    }

    /// poller.js `inferCharging`: a battery that climbs by at least two points within the window,
    /// and hasn't gone down since, is being charged. A rise across a long silence or a big jump
    /// is a battery recovering after rest, not charging. Coarse levels (multiples of 5) move by a
    /// whole step at a time, so such a step isn't a jump.
    fn infer_charging(&mut self, id: &str, capacity: u8, now: i64) -> bool {
        let cap = capacity as i64;
        let mut history = self.trend.remove(id).unwrap_or_default();
        if let Some(&(prev_c, prev_at)) = history.last() {
            let step = (cap - prev_c).abs();
            let coarse = cap % 5 == 0 && prev_c % 5 == 0;
            // A drop starts over too: with the rise from before it still counted, a level that went
            // up and down on its own (50, 52, 55, 60, 59, 59) read as charging.
            if cap < prev_c || now - prev_at > TREND_GAP_MS || (step > TREND_MAX_STEP && !coarse) {
                history.clear();
            }
        }
        history.retain(|&(_, at)| now - at <= TREND_WINDOW_MS);
        history.push((cap, now));
        let result = cap - history[0].0 >= TREND_MIN_RISE;
        self.trend.insert(id.to_string(), history);
        result
    }

    /// poller.js `clearGuessedCharging`: a guessed "charging" can't outlive the readings it came
    /// from.
    fn clear_guessed_charging(&mut self, id: &str) {
        self.trend.remove(id);
        if let Some(card) = self.card(id) {
            if let Some(mut r) = card.last_reading {
                if r.charging == Some(true) {
                    r.charging = Some(false);
                    self.update(id, |c| c.last_reading = Some(r));
                }
            }
        }
    }

    /// The end of poller.js `pollAllDevices` for a read that failed. True for a device that may only be napping.
    fn commit_failure(&mut self, id: &str, message: &str, now: i64) -> bool {
        let Some(current) = self.card(id) else { return false };
        if is_away(message, current.last_reading_at, now) {
            // Its receiver or dongle is there but the device isn't: off, or asleep a long while.
            self.trend.remove(id);
            self.update_and_emit(id, |c| {
                c.last_error = Some(message.to_string());
                c.online = Some(false);
                c.failed_reads = 0;
            });
        } else if still_away(&current, message) {
            self.emit(&current);
        } else {
            // A "charging" saved before the app started: the cable may be long gone, and only a reading can tell.
            if !self.read_this_run.contains(id) {
                self.clear_guessed_charging(id);
            }
            let expected = is_expected_failure(message, current.last_reading_at.is_some_and(|t| t != 0.0));
            let failed = if expected { 0 } else { current.failed_reads + 1 };
            // A device whose receiver gives no level at all: an old reading (the 1EA7 link
            // flag read as a percent before 2.1.0) would only mislead.
            let forget = gives_no_level(message) && current.last_reading.is_some();
            if forget {
                self.trend.remove(id);
            }
            self.update_and_emit(id, |c| {
                c.last_error = Some(message.to_string());
                c.online = Some(true);
                c.failed_reads = failed;
                if forget {
                    c.last_reading = None;
                    c.last_reading_at = None;
                }
            });
            return is_napping(message, current.last_reading_at, now);
        }
        false
    }

    /// poller.js `offInsteadOfZero`: a 0 % straight after a clearly higher level is a receiver answering
    /// for a device that is asleep or off (history.rs): the read then counts as "is off". A card left on
    /// such a 0 % by an older version gets its last real level back.
    fn off_instead_of_zero(&mut self, id: &str, reading: &Reading) -> Option<String> {
        if reading.capacity != 0 {
            return None;
        }
        let card = self.card(id)?;
        let history = without_false_zeros(&card.history);
        let saved = card.last_reading.map(|r| (r.capacity as i64, card.last_reading_at));
        let last = history.last().map(|p| (p.c, Some(p.t as f64))).or(saved);
        let (level, at) = last.filter(|&(c, _)| is_false_zero(Some(c), 0, reading.charging == Some(true)))?;
        if saved.is_some_and(|(c, _)| c == 0) {
            self.update(id, |c| {
                c.history = history;
                c.last_reading = c.last_reading.map(|r| Reading { capacity: level.clamp(0, 100) as u8, charging: Some(false), ..r });
                c.last_reading_at = at;
            });
        }
        let kind = card.device_type.filter(|t| !t.is_empty());
        Some(format!("{} is off", kind.as_deref().unwrap_or("device")))
    }

    /// poller.js `commitReading`: persist a fresh reading and send it out.
    /// `bluetooth`: the reading came over Bluetooth (the route it was read on, never a guess).
    fn commit_reading(&mut self, id: &str, reading: Reading, notify: bool, bluetooth: bool) {
        if !self.is_tracked(id) {
            return;
        }
        let now = now_ms();
        let charging = match reading.charging {
            Some(c) => c,
            None => self.infer_charging(id, reading.capacity, now),
        };
        let Some(before) = self.card(id) else { return };
        // Off or gone since the last point. While Battery Hub itself wasn't running nobody knows, so a
        // long gap before the first reading of a run counts the same.
        let first = self.read_this_run.insert(id.to_string());
        let gap = before.history.last().is_some_and(|last| now - last.t > UNKNOWN_GAP_MS);
        let away = before.online == Some(false) || self.was_away.contains(id) || first && gap;
        let history = push_history(&before.history, reading.capacity, charging, now, away);
        let card = self.update(id, |c| {
            c.last_reading = Some(Reading { charging: Some(charging), ..reading });
            c.last_reading_at = Some(now as f64);
            c.bluetooth = bluetooth;
            c.last_error = None;
            c.failed_reads = 0;
            c.online = Some(true);
            c.history = history;
        });
        self.was_away.remove(id);
        if let Some(card) = card.filter(|_| notify) {
            self.emit(&card);
        }
    }

    /// poller.js `commitPluggedIn`: on its cable with no level to be had: the last level, charging.
    fn commit_plugged_in(&mut self, id: &str) {
        if !self.is_tracked(id) {
            return;
        }
        self.trend.remove(id);
        self.update_and_emit(id, |c| {
            match c.last_reading {
                Some(mut last) => {
                    last.charging = Some(last.capacity < 100);
                    c.last_reading = Some(last);
                    c.last_error = None;
                }
                None => c.last_error = Some("charging on its cable".into()),
            }
            c.bluetooth = false; // on its USB cable
            c.online = Some(true);
            c.failed_reads = 0;
        });
    }

    /// poller.js `onHeadsetStatus`.
    fn on_headset_status(&mut self, id: &str, state: &str) {
        if !self.is_tracked(id) {
            return;
        }
        if state == "cable" {
            self.headset_on_cable.insert(id.to_string());
        }
        if state == "uncabled" {
            self.headset_on_cable.remove(id);
        }
        if self.headset_on_cable.contains(id) {
            self.commit_plugged_in(id);
            return;
        }
        // This headset never says it is charging; the guess starts over whenever it comes and goes.
        if matches!(state, "connected" | "disconnected" | "off" | "uncabled") {
            self.clear_guessed_charging(id);
        }
        let was_not_connected = self.card(id).and_then(|c| c.last_error).as_deref() == Some("not connected");
        self.update_and_emit(id, |c| match state {
            "connected" => {
                c.online = Some(true);
                if was_not_connected {
                    c.last_error = None;
                }
            }
            "disconnected" => {
                c.online = Some(false);
                c.last_error = Some("not connected".into());
            }
            "off" => {
                c.online = Some(false);
                c.last_error = Some("headset is off".into());
            }
            _ => c.online = Some(true),
        });
    }

    /// poller.js `onHeadsetReading`: a level from a headset on its cable is charging unless full.
    fn on_headset_reading(&mut self, id: &str, reading: Reading) {
        let on_cable = self.headset_on_cable.contains(id);
        if !on_cable && self.off_instead_of_zero(id, &reading).is_some() {
            return; // its own off message says the rest
        }
        let reading = if on_cable { Reading { charging: Some(reading.capacity < 100), ..reading } } else { reading };
        self.commit_reading(id, reading, true, false); // its USB dongle
    }

    /// poller.js `readOnCable`: the device on its charging cable, under its own wired id: read there.
    /// A known cable id is taken as it answers (charging unless it says otherwise or is full); an id
    /// that may be the receiver's is only taken when it says it is charging.
    /// The reading comes with whether the member that gave it is reached over Bluetooth.
    fn read_on_cable(&mut self, card: &Card, members: &[(LogicalDevice, Option<&'static str>, cable::Family)]) -> (Option<(Reading, bool)>, bool) {
        for (device, driver_id, family) in members {
            let Some(driver_id) = driver_id else { continue };
            let mut target = device.clone();
            target.saved_as = Some(card.id.clone());
            let driver = drivers::by_id(driver_id);
            let Ok(reading) = self.read_device(driver, &target, None) else { continue };
            if family.cable == Some(true) {
                let charging = reading.charging.unwrap_or(reading.capacity < 100);
                return (Some((Reading { charging: Some(charging), ..reading }, device.is_bluetooth())), false);
            }
            if reading.charging == Some(true) {
                return (Some((reading, device.is_bluetooth())), false);
            }
        }
        (None, members.iter().any(|(_, _, f)| f.plugged_in()))
    }

    /// poller.js `attemptRead`: the saved id plus any live sibling the same driver recognises (the
    /// mouse's wired charging identity), each read until one answers.
    fn attempt_read(&mut self, card_id: &str, driver: &'static dyn Driver, profile: Option<&Profile>, live: &[LogicalDevice]) -> Attempt {
        let exact = live.iter().find(|d| d.id == card_id).cloned();
        // A sibling is from the same maker and isn't another card's device.
        let vendor_id = exact.as_ref().map(|d| d.vendor_id as i64).unwrap_or_else(|| card_id.split(':').next().and_then(|v| v.parse().ok()).unwrap_or(-1));
        let claimed: HashSet<String> =
            self.cards().iter().filter(|c| c.id != card_id).flat_map(|c| routes_of(c).into_iter().map(|r| r.id)).collect();
        let mut candidates: Vec<LogicalDevice> = exact.clone().into_iter().collect();
        if driver.has_wired_identity() {
            for d in live {
                if d.id != card_id && d.vendor_id as i64 == vendor_id && !claimed.contains(&d.id) && driver.matches(d) {
                    let mut sibling = d.clone();
                    sibling.saved_as = Some(card_id.to_string());
                    candidates.push(sibling);
                }
            }
        }
        if candidates.is_empty() {
            return Attempt::of("no-candidates");
        }
        let mut last_error = String::new();
        for candidate in &candidates {
            match self.read_device(driver, candidate, profile) {
                // The device that answered (it may be a sibling, not the card's own id).
                Ok(reading) => return Attempt { status: "ok", reading: Some(reading), bluetooth: candidate.is_bluetooth(), ..Default::default() },
                Err(e) => last_error = e,
            }
            // A card made with Set up keeps its own profile. When that read fails and Battery Hub has
            // since learned to read the device itself, its own reader gets a turn (issue #413: a Rapoo
            // MT760PRO card from Set up kept timing out after the built-in reader for it came out).
            let built_in = if driver.id() == "generic" { drivers::detect(candidate).filter(|d| d.id() != "generic") } else { None };
            if let Some(built_in) = built_in {
                match self.read_device(built_in, candidate, None) {
                    Ok(reading) => return Attempt { status: "ok", reading: Some(reading), bluetooth: candidate.is_bluetooth(), ..Default::default() },
                    Err(e) => last_error = e,
                }
            }
        }
        // Couldn't reach the device at the path we cached: unplugged, or moved to another port.
        let status = if STALE_PATH.is_match(&last_error) { "stale" } else { "error" };
        Attempt { status, error: Some(last_error), ..Default::default() }
    }

    /// poller.js `identityOfLive`.
    fn identity_of_live_device(&mut self, device: &LogicalDevice, driver: &'static dyn Driver) -> Option<String> {
        let known = identity_of_live(device);
        if known.is_some() || !driver.needs_identify() {
            return known;
        }
        let key = format!("{}|{}", device.id, device.channels.first().map(|c| c.path_str()).unwrap_or_default());
        if let Some(v) = self.identities.get(&key) {
            return v.clone();
        }
        if self.identify_failed_at.get(&key).is_some_and(|at| at.elapsed() < LIVE_TTL) {
            return None;
        }
        let target = device.clone();
        match self.reader.run(&device.id, IDENTIFY_LIMIT, move |hid| driver.identify(hid, &target)).and_then(|r| r) {
            Ok(v) => {
                self.identities.insert(key.clone(), v);
                self.identify_failed_at.remove(&key);
            }
            Err(e) => {
                // A device that refused has answered: asking again gets the same answer. Except
                // HID++ 2.0 error 8 (busy), which waits like a timeout.
                if e.starts_with("device refused") && !e.ends_with("(error 8)") {
                    self.identities.insert(key.clone(), None);
                } else {
                    self.identify_failed_at.insert(key.clone(), Instant::now());
                }
            }
        }
        self.identities.get(&key).cloned().flatten()
    }

    /// poller.js `liveRoutes`: everything connected right now that can be read, as routes.
    fn live_routes(&mut self, live: &[LogicalDevice]) -> Vec<(Link, Option<String>)> {
        let mut routes = Vec::new();
        for device in live {
            if let Some(driver) = drivers::detect(device) {
                let identity = self.identity_of_live_device(device, driver);
                routes.push((Link { id: device.id.clone(), driver_id: Some(driver.id().to_string()), profile: None }, identity));
            }
        }
        for found in self.windows.list() {
            let identity = identity_of(None, &found.id, None);
            routes.push((Link { id: found.id.clone(), driver_id: Some("system".into()), profile: None }, identity));
        }
        routes
    }

    /// poller.js `reconcile`: one card per physical device. Joins cards that turn out to be the
    /// same device, and attaches a new connection (plugging in the cable) to its card.
    fn reconcile(&mut self, live: &[LogicalDevice]) {
        let mut changed = false;
        let moves: Vec<(String, LogicalDevice)> = plan_receiver_moves(&self.cards(), live).into_iter().map(|(id, d)| (id, d.clone())).collect();
        for (from, to) in moves {
            // The receiver's serial says nothing about which device this is, so its identity stays behind.
            self.store.lock().unwrap().move_device(&from, &to.id, |c| {
                c.product = Some(to.product.clone());
                c.identity = None;
                c.bluetooth = false; // now read through its USB receiver
            });
            self.trend.remove(&from);
            (self.on_cards_changed)(Some(&from));
            changed = true;
        }
        // A card whose device came back under another serial follows it (issue #424; identity.rs).
        let moves: Vec<(String, String)> = plan_serial_moves(&self.cards(), live).into_iter().map(|(id, d)| (id, d.id.clone())).collect();
        for (from, to) in moves {
            self.store.lock().unwrap().move_device(&from, &to, |_| {});
            self.trend.remove(&from);
            (self.on_cards_changed)(Some(&from));
            changed = true;
        }
        let routes = self.live_routes(live);
        for (route, identity) in &routes {
            if let Some(identity) = identity {
                if self.card(&route.id).is_some() {
                    let identity = identity.clone();
                    self.update(&route.id, |c| c.identity = Some(identity));
                }
            }
        }
        for (keep, drops) in plan_merges(&self.cards()) {
            for drop in drops {
                self.store.lock().unwrap().merge(&keep, &drop);
                self.trend.remove(&drop);
                (self.on_cards_changed)(Some(&drop));
                changed = true;
            }
        }
        let mut claimed: HashSet<String> = self.cards().iter().flat_map(|c| routes_of(c).into_iter().map(|r| r.id)).collect();
        for (route, identity) in routes {
            let Some(identity) = identity else { continue };
            if claimed.contains(&route.id) {
                continue;
            }
            let same = |c: &Card| identity_of_card(c).as_deref() == Some(identity.as_str()) && identity::same_maker(&c.id, &route.id);
            let Some(card) = self.cards().into_iter().find(same) else { continue };
            let link = route.clone();
            self.update(&card.id, |c| c.links.push(link));
            claimed.insert(route.id);
            changed = true;
        }
        if changed {
            (self.on_cards_changed)(None);
        }
    }

    /// poller.js `readWindowsRoute`.
    fn read_windows_route(&self, id: &str) -> Attempt {
        if !self.windows.has_scanned() {
            return Attempt::of("pending");
        }
        match self.windows.get(id) {
            Some(found) if found.connected => match found.capacity {
                // eef765b: a reader that knows whether it charges passes that on.
                Some(capacity) => {
                    let reading = match found.charging {
                        Some(charging) => Reading::new(capacity, charging),
                        None => Reading::level(capacity),
                    };
                    Attempt { status: "ok", reading: Some(reading), bluetooth: found.kind == "bluetooth", ..Default::default() }
                }
                None => Attempt { status: "no-candidates", ..Default::default() },
            },
            // "bluetooth" covers the Windows Bluetooth scan (bt:) and the LE reader (ble:); xinput
            // can be the Xbox Wireless adapter, so it is not taken as Bluetooth.
            found => Attempt { status: "no-candidates", remembered: found.and_then(|f| f.capacity.map(|c| (c, f.kind == "bluetooth"))), ..Default::default() },
        }
    }

    /// poller.js `pollOnce`. Returns the cards it updated.
    pub fn poll_once(&mut self, force: bool, only: Option<&[String]>) -> Vec<Card> {
        let mut system_scan: Option<JoinHandle<()>> = None;
        if force {
            self.invalidate_live_cache(); // manual Refresh always re-scans USB
            // The Windows and Bluetooth scan can take seconds; device reads don't need it, so it
            // runs alongside them and only the cards read through Windows wait for it.
            let windows = self.windows.clone();
            system_scan = std::thread::Builder::new().name("windows-scan".into()).spawn(move || windows.scan()).ok();
        }
        self.collected = Some(Vec::new());
        self.poll_all_devices(only, &mut system_scan);
        if let Some(t) = system_scan.take() {
            let _ = t.join();
        }
        self.collected.take().unwrap_or_default()
    }

    /// Send an updated card out (and remember it for the poll's reply).
    fn emit(&mut self, card: &Card) {
        (self.on_update)(card);
        if let Some(list) = &mut self.collected {
            list.push(card.clone());
        }
    }

    fn poll_all_devices(&mut self, only: Option<&[String]>, system_scan: &mut Option<JoinHandle<()>>) {
        let mut live = self.live_devices(false);
        if self.usb_listed {
            self.reconcile(&live);
        }
        name_unknown_cards(&mut self.store.lock().unwrap(), &live);
        let saved = self.cards();
        let system_ids = |c: &Card| routes_of(c).iter().any(|r| identity::is_windows_route(&r.id));
        let uses_windows = saved.iter().any(|c| !c.hidden && system_ids(c));
        // The Bluetooth LE devices saved cards read directly: only those are asked on the reader's timer.
        let mut ble_macs: Vec<String> = saved
            .iter()
            .filter(|c| !c.hidden)
            .flat_map(|c| routes_of(c).into_iter().filter_map(|r| BLE_ROUTE.captures(&r.id).map(|m| m[1].to_uppercase())))
            .collect();
        ble_macs.sort();
        ble_macs.dedup();
        if uses_windows {
            self.windows.start_watching(ble_macs);
        } else {
            self.windows.stop_watching();
        }
        let mut rescanned = false; // at most one fresh USB scan per poll
        let with_drivers = |list: &[LogicalDevice]| -> Vec<(LogicalDevice, Option<&'static str>)> {
            list.iter().map(|d| (d.clone(), drivers::detect(d).map(|x| x.id()))).collect()
        };
        let mut live_drivers = with_drivers(&live);
        let mut napping = Vec::new();

        // Healthy cards first.
        let away = |c: &Card| c.is_offline() || c.last_error.as_deref().is_some_and(|e| !e.is_empty());
        let mut order: Vec<&Card> = saved.iter().collect();
        order.sort_by_key(|c| away(c));
        let order: Vec<String> = order.into_iter().map(|c| c.id.clone()).collect();

        for id in order {
            if only.is_some_and(|o| !o.contains(&id)) {
                continue;
            }
            if !self.is_tracked(&id) {
                continue;
            }
            let Some(mut cfg) = self.card(&id) else { continue };
            let routes = routes_of(&cfg);
            if only.is_none() && self.resting.get(&id).is_some_and(|until| Instant::now() < *until) {
                continue; // it keeps what it shows
            }

            // Event-driven devices (headset): a long-lived listener owns the connection and pushes
            // readings itself; make sure it runs and show the last known state.
            let own_driver = cfg.driver_id.as_deref().map(drivers::by_id);
            if routes.len() == 1 && own_driver.is_some_and(|d| d.event_driven()) {
                if !self.headsets.is_active(&id) {
                    self.clear_guessed_charging(&id); // a "charging" saved before start is only an old guess
                    self.headset_on_cable.remove(&id); // a new listener says "cable" again if it still is
                    self.headsets.start(&id, self.self_tx.clone());
                }
                let dev = self.card(&id).unwrap_or(cfg.clone());
                if dev.last_reading.is_none() && dev.last_error.is_none() {
                    self.update_and_emit(&id, |c| {
                        c.online = Some(true);
                        c.last_error = Some("waiting for headset update".into());
                    });
                } else {
                    self.emit(&dev);
                }
                continue;
            }

            // On its charging cable the device shows up under its own wired id, and its receiver may
            // say it is off or repeat an old level: the cable is read first, and it shows charging.
            let cards_now = self.cards();
            let members: Vec<(LogicalDevice, Option<&'static str>, cable::Family)> = cable::cable_members(&cfg, &cards_now, &live_drivers)
                .into_iter()
                .map(|m| (m.device.clone(), m.driver_id, m.family))
                .collect();
            let mut plugged_in = false;
            let asked_at = Instant::now();
            if !members.is_empty() {
                let (reading, plugged) = self.read_on_cable(&cfg, &members);
                if let Some((r, bluetooth)) = reading {
                    self.commit_reading(&id, r, true, bluetooth);
                    continue;
                }
                plugged_in = plugged;
            }

            // Try each connection, best first, until one answers.
            let mut result: Option<Attempt> = None;
            // Windows not listing USB devices says nothing about where this one is.
            let mut unknown = false;
            for route in &routes {
                let attempt = if identity::is_windows_route(&route.id) {
                    if let Some(t) = system_scan.take() {
                        let _ = t.join();
                    }
                    let attempt = self.read_windows_route(&route.id);
                    // A card added before Windows' device type was read gets it now (issue #378); a
                    // type the owner picked by hand (customIcon) still wins in the icon.
                    let found_type = self.windows.get(&route.id).and_then(|f| f.device_type);
                    if let Some(t) = found_type.filter(|_| attempt.status == "ok" && cfg.device_type.as_deref().is_none_or(str::is_empty)) {
                        self.update(&id, |c| c.device_type = Some(t.clone()));
                        cfg.device_type = Some(t);
                    }
                    attempt
                } else {
                    let driver = drivers::by_id(route.driver_id.as_deref().unwrap_or("generic"));
                    let mut a = self.attempt_read(&route.id, driver, route.profile.as_ref(), &live);
                    // Only re-scan when the device is missing from the cache or its cached path no
                    // longer works; a read error means it's there but didn't answer (asleep).
                    if (a.status == "stale" || a.status == "no-candidates" && self.list_may_differ()) && !rescanned {
                        live = self.live_devices(true);
                        live_drivers = with_drivers(&live);
                        rescanned = true;
                        a = self.attempt_read(&route.id, driver, route.profile.as_ref(), &live);
                    }
                    if !self.usb_listed && matches!(a.status, "stale" | "no-candidates") {
                        unknown = true;
                        continue;
                    }
                    // A card the table reader reads gets the type its entry knows (issue #499: a
                    // keyboard on a "2.4G" dongle showed the plug icon); a type already set, or an
                    // icon picked by hand, still wins.
                    if a.status == "ok" && route.driver_id.as_deref() == Some("tabled") && cfg.device_type.as_deref().is_none_or(str::is_empty) {
                        let kind = live.iter().find(|d| d.id == route.id).and_then(drivers::table::icon_kind);
                        if let Some(kind) = kind {
                            self.update(&id, |c| c.device_type = Some(kind.to_string()));
                            cfg.device_type = Some(kind.to_string());
                        }
                    }
                    a
                };
                if attempt.status == "ok" {
                    result = Some(attempt);
                    break;
                }
                // "Found it but it didn't answer" says more than "isn't there".
                result = match result {
                    None => Some(attempt),
                    Some(r) if r.status == "no-candidates" => Some(r.merged(attempt)),
                    keep => keep,
                };
            }
            let Some(mut result) = result else { continue };
            if unknown && !matches!(result.status, "ok" | "pending") {
                continue; // it keeps what it shows
            }

            if result.status == "pending" {
                self.saw_pending = true;
                continue; // the first Windows scan is still running
            }
            if plugged_in {
                // On its cable: charging unless full, whatever its receiver says.
                match result.reading.filter(|_| result.status == "ok") {
                    Some(r) => {
                        let charging = r.charging == Some(true) || r.capacity < 100;
                        self.commit_reading(&id, Reading { charging: Some(charging), ..r }, true, result.bluetooth);
                    }
                    None => self.commit_plugged_in(&id),
                }
                continue;
            }
            if let Some(off) = result.reading.filter(|_| result.status == "ok").and_then(|r| self.off_instead_of_zero(&id, &r)) {
                result = Attempt { error: Some(off), ..Attempt::of("error") };
            }
            let now = now_ms();
            // One that answered a moment ago may only be napping: it is looked at often. One that
            // Windows can also read is, for when it comes back over Bluetooth.
            let recent = self.card(&id).and_then(|c| c.last_reading_at).is_some_and(|at| (now as f64 - at) < NAP_MS as f64);
            self.resting.remove(&id);
            if result.status == "error" && !recent && !routes.iter().any(|r| identity::is_windows_route(&r.id)) {
                if let Some(rest) = rest_after(asked_at.elapsed()) {
                    self.resting.insert(id.clone(), asked_at + rest);
                }
            }
            if result.status == "ok" {
                if let Some(r) = result.reading {
                    self.commit_reading(&id, r, true, result.bluetooth);
                }
            } else if !self.is_tracked(&id) {
                self.trend.remove(&id);
            } else if result.status == "no-candidates" {
                self.trend.remove(&id);
                // Windows remembers the last level of a sleeping device: better than an empty card.
                if let Some((remembered, bluetooth)) = result.remembered {
                    if self.card(&id).is_some_and(|c| c.last_reading.is_none()) {
                        self.commit_reading(&id, Reading::new(remembered, false), false, bluetooth);
                    }
                }
                self.update_and_emit(&id, |c| {
                    c.last_error = Some("not connected".into());
                    c.online = Some(false);
                });
            } else {
                let message = result.error.clone().unwrap_or_default();
                if self.commit_failure(&id, &message, now) {
                    napping.push(id.clone());
                }
            }
        }
        // poller.js scheduleNapCheck: only while the regular polling runs.
        if self.running && !napping.is_empty() {
            self.nap = Some((Instant::now() + NAP_RECHECK, napping));
        }
    }
}

/// poller.js: a card saved as "Unknown device" takes the name the device list now gives it (Razer
/// ids, #336). Only cards that exist; nothing is emitted (the next reading shows it).
fn name_unknown_cards(store: &mut Store, live: &[LogicalDevice]) {
    for d in live {
        let unknown = store.get(&d.id).is_some_and(|c| c.product.as_deref() == Some("Unknown device"));
        if unknown && d.product != "Unknown device" {
            store.upsert(&d.id, |c| c.product = Some(d.product.clone()));
        }
    }
}

/// Between two of Windows' change counts; without them ([`usb_watch::changes`] is `None`) nobody knows.
fn may_differ(listed: Option<u64>, now: Option<u64>) -> bool {
    listed.is_none() || listed != now
}

/// poller.js `/ no battery level /`: the device answers but its receiver passes no level on.
fn gives_no_level(message: &str) -> bool {
    message.contains(" no battery level ")
}

/// poller.js `isClaimed(device)`: a connected device that already belongs to a card, so Add
/// device can leave it out. `driver_id` is the driver Add device suggests for it.
pub fn is_claimed(
    cards: &[Card],
    id: &str,
    vendor_id: Option<u16>,
    product_id: Option<u16>,
    product: &str,
    serial: Option<&str>,
    driver_id: Option<&str>,
) -> bool {
    if cards.iter().any(|c| routes_of(c).iter().any(|r| r.id == id)) {
        return true;
    }
    if let (Some(v), Some(p)) = (vendor_id, product_id) {
        if cable::belongs_to_card(v, p, product, driver_id, cards) {
            return true;
        }
    }
    let identity = identity_of(None, id, serial);
    identity.is_some_and(|i| cards.iter().any(|c| identity_of_card(c).as_deref() == Some(i.as_str()) && identity::same_maker(&c.id, id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unplugged_card_asks_for_a_new_list_only_after_a_change() {
        assert!(!may_differ(Some(3), Some(3)));
        assert!(may_differ(Some(3), Some(4)));
        assert!(may_differ(None, None) && may_differ(None, Some(1)) && may_differ(Some(1), None));
    }

    #[test]
    fn away_and_napping_like_poller_js() {
        let now = 10 * 60_000;
        assert!(is_away("mouse is off", None, now));
        assert!(!is_away("mouse is not answering", None, now)); // never answered: may not speak it
        assert!(is_away("mouse is not answering", Some(1.0), now));
        assert!(!is_away("mouse is off", Some((now - 30_000) as f64), now)); // napping
        assert!(is_away("headset is off", Some((now - 30_000) as f64), now)); // headsets don't nap
        assert!(is_napping("mouse is off", Some((now - 30_000) as f64), now));
        assert!(!is_napping("mouse is asleep", Some((now - 30_000) as f64), now));
        assert!(!is_away("timeout waiting for battery response", Some(1.0), now));
    }

    // poller.js pollAllDevices (#336, #447): saved "Unknown device" cards take the new name; a
    // receiver that gives no level is told by its message
    #[test]
    fn unknown_device_cards_take_the_name_the_device_list_gives() {
        let mut store = Store::in_memory(serde_json::json!({ "uiV2": true, "devices": {
            "5426:164:": { "product": "Unknown device" },
            "5426:165:": { "product": "My dock" },
            "1:2:": { "product": "Unknown device" }
        }}));
        let live = |id: &str, product: &str| LogicalDevice { id: id.into(), ..crate::device::test_device(0x1532, 0x00a4, product, &[]) };
        let devices = [live("5426:164:", "Razer Mouse Dock Pro"), live("5426:165:", "Razer Mouse Dock Pro"), live("1:2:", "Unknown device"), live("9:9:", "Razer X")];
        name_unknown_cards(&mut store, &devices);
        let product = |id: &str| store.get(id).and_then(|c| c.product);
        assert_eq!(product("5426:164:").as_deref(), Some("Razer Mouse Dock Pro"));
        assert_eq!(product("5426:165:").as_deref(), Some("My dock")); // a name of its own stays
        assert_eq!(product("1:2:").as_deref(), Some("Unknown device"));
        assert!(store.get("9:9:").is_none()); // no card is made
        assert!(gives_no_level("mouse gives no battery level over this receiver"));
        assert!(gives_no_level("keyboard gives no battery level over its 2.4 GHz dongle"));
        assert!(!gives_no_level("mouse is not answering"));
    }

    #[test]
    fn charging_is_guessed_from_a_steady_climb() {
        let (tx, _rx) = mpsc::channel();
        let store = Arc::new(Mutex::new(Store::in_memory(serde_json::json!({"uiV2": true}))));
        let mut p = Poller::new(store, Arc::new(NoWindows), Box::new(NoHeadsets), Box::new(|_| {}), Box::new(|_| {}), tx);
        let m = 60_000;
        assert!(!p.infer_charging("a", 50, 0));
        assert!(!p.infer_charging("a", 51, m)); // one point is noise
        assert!(p.infer_charging("a", 52, 2 * m));
        assert!(!p.infer_charging("a", 51, 3 * m)); // went down since
        assert!(!p.infer_charging("a", 60, 4 * m)); // a jump starts over
        assert!(!p.infer_charging("b", 40, 0));
        assert!(p.infer_charging("b", 45, m)); // coarse 5-point steps are not jumps
        assert!(!p.infer_charging("b", 47, m + TREND_GAP_MS + 1)); // a long silence starts over
        // a level that climbs and drops again isn't charging, and a real climb after it is
        let mut wander = |levels: &[u8]| levels.iter().enumerate().map(|(i, c)| p.infer_charging("c", *c, i as i64 * m)).collect::<Vec<_>>();
        assert_eq!(wander(&[50, 52, 55, 60, 59, 59])[4..], [false, false]);
        assert_eq!(wander(&[59, 60, 61]), [false, false, true]);
    }

    #[test]
    fn a_failed_listing_keeps_the_devices_that_were_there() {
        let (tx, _rx) = mpsc::channel();
        let store = Arc::new(Mutex::new(Store::in_memory(serde_json::json!({"uiV2": true}))));
        let mut p = Poller::new(store, Arc::new(NoWindows), Box::new(NoHeadsets), Box::new(|_| {}), Box::new(|_| {}), tx);
        let mouse = LogicalDevice { id: "1:2:".into(), ..crate::device::test_device(1, 2, "Mouse", &[]) };
        p.live_cache = Some((vec![mouse], Instant::now()));
        p.resting.insert("1:2:".into(), Instant::now() + REST_MAX);
        p.list_again();
        assert!(p.live_cache.is_none() && p.resting.is_empty());
        for _ in 0..2 {
            let list = p.take_list(Err("could not list HID devices".into()), true);
            assert_eq!(list.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["1:2:"]);
            assert!(p.live_cache.is_none(), "asked again on the next poll");
            assert!(std::mem::take(&mut p.want_fresh), "and still a fresh one");
        }
    }

    /// A poller over these cards, without devices of its own.
    fn poller_with(cards: serde_json::Value, windows: Arc<dyn WindowsSource>) -> Poller {
        let (tx, _rx) = mpsc::channel();
        let store = Arc::new(Mutex::new(Store::in_memory(serde_json::json!({ "uiV2": true, "devices": cards }))));
        Poller::new(store, windows, Box::new(NoHeadsets), Box::new(|_| {}), Box::new(|_| {}), tx)
    }

    #[test]
    fn history_says_when_the_device_was_off_since_the_last_point() {
        let (min, now) = (60_000, now_ms());
        let card = |id: &str, ago: i64| serde_json::json!({ "id": id, "online": true, "lastReadingAt": now - ago, "history": [{ "t": now - ago, "c": 90, "ch": 0 }] });
        let mut p = poller_with(serde_json::json!({ "a": card("a", 40 * min), "b": card("b", 25 * min), "new": { "id": "new", "online": false } }), Arc::new(NoWindows));
        let read = |p: &mut Poller, id: &str, level: u8| {
            p.commit_reading(id, Reading::new(level, false), true, false);
            p.card(id).unwrap().history.iter().map(|h| h.off).collect::<Vec<_>>()
        };
        assert_eq!(read(&mut p, "new", 80), [0], "never the first point");
        assert_eq!(read(&mut p, "a", 80), [0, 1], "nobody knows about the time before this start");
        assert_eq!(read(&mut p, "b", 80), [0, 0], "too short a gap");
        // The headset says it is on before it says its level.
        p.on_headset_status("b", "off");
        p.on_headset_status("b", "connected");
        assert_eq!(p.card("b").unwrap().online, Some(true));
        assert_eq!(read(&mut p, "b", 70), [0, 0, 1]);
        assert_eq!(read(&mut p, "b", 60), [0, 0, 1, 0], "only once");
        // Back on its cable, which gives no level.
        p.on_headset_status("b", "off");
        p.on_headset_status("b", "cable");
        p.on_headset_status("b", "uncabled");
        assert_eq!(read(&mut p, "b", 50), [0, 0, 1, 0, 1]);
    }

    #[test]
    fn a_zero_from_the_receiver_of_a_sleeping_headset_keeps_the_last_level() {
        let t = now_ms() - 60_000;
        let card = |id: &str, kind: &str, c: i64, history: serde_json::Value| {
            serde_json::json!({ "id": id, "online": true, "deviceType": kind, "lastReading": { "capacity": c, "charging": false }, "lastReadingAt": t + 5, "history": history })
        };
        let point = serde_json::json!({ "t": t, "c": 73, "ch": 0 });
        let mut p = poller_with(
            serde_json::json!({
                "on": card("on", "headset", 73, serde_json::json!([point])),
                "old": card("old", "", 0, serde_json::json!([point, { "t": t + 5, "c": 0, "ch": 0 }])),
                "low": card("low", "mouse", 4, serde_json::json!([{ "t": t, "c": 4, "ch": 0 }])),
            }),
            Arc::new(NoWindows),
        );
        let zero = Reading::level(0);
        assert_eq!(p.off_instead_of_zero("on", &zero).as_deref(), Some("headset is off"));
        assert_eq!(p.card("on").unwrap().last_reading.unwrap().capacity, 73);
        p.on_headset_reading("on", zero);
        assert_eq!(p.card("on").unwrap().last_reading.unwrap().capacity, 73);
        // a card an older version left on the false 0 %
        assert_eq!(p.off_instead_of_zero("old", &zero).as_deref(), Some("device is off"));
        let old = p.card("old").unwrap();
        assert_eq!((old.last_reading.unwrap().capacity, old.last_reading_at, old.history.len()), (73, Some(t as f64), 1));
        // a battery that really ran down keeps its 0 %, and so does one on its charger
        assert_eq!(p.off_instead_of_zero("low", &zero), None);
        assert_eq!(p.off_instead_of_zero("on", &Reading::new(0, true)), None);
        assert_eq!(p.off_instead_of_zero("gone", &zero), None);
    }

    #[test]
    fn without_a_usb_list_windows_cards_are_read_and_usb_cards_keep_what_they_show() {
        let pad = WinDevice { id: "bt:A".into(), name: "Pad".into(), kind: "bluetooth".into(), capacity: Some(60), connected: true, device_type: None, charging: None };
        let mouse = serde_json::json!({ "id": "1:2:", "driverId": "hidpp", "online": true, "lastReading": { "capacity": 50, "charging": false }, "lastReadingAt": 5 });
        let mut p = poller_with(serde_json::json!({ "1:2:": mouse, "bt:A": { "id": "bt:A" } }), Arc::new(SomeWindows(vec![pad])));
        p.reader.hold_for_test("list");
        let before = p.card("1:2:").unwrap();
        p.poll_all_devices(None, &mut None);
        assert!(!p.usb_listed);
        assert_eq!(p.card("1:2:").unwrap(), before);
        assert_eq!(p.card("bt:A").unwrap().last_reading.unwrap().capacity, 60);
    }

    #[test]
    fn a_device_that_takes_long_not_to_answer_is_asked_less_often() {
        let s = Duration::from_secs;
        assert_eq!(rest_after(Duration::from_millis(300)), None);
        assert_eq!(rest_after(s(2)), Some(s(20)));
        assert_eq!(rest_after(s(12)), Some(REST_MAX));
    }

    struct SomeWindows(Vec<WinDevice>);
    impl WindowsSource for SomeWindows {
        fn has_scanned(&self) -> bool {
            true
        }
        fn scan(&self) {}
        fn list(&self) -> Vec<WinDevice> {
            self.0.clone()
        }
        fn get(&self, id: &str) -> Option<WinDevice> {
            self.0.iter().find(|d| d.id == id).cloned()
        }
        fn start_watching(&self, _ble_macs: Vec<String>) {}
        fn stop_watching(&self) {}
    }

    #[test]
    fn a_reading_says_whether_it_came_over_bluetooth() {
        let entry = |id: &str, kind: &str, connected: bool| WinDevice {
            id: id.into(),
            name: "Pad".into(),
            kind: kind.into(),
            capacity: Some(60),
            connected,
            device_type: None,
            charging: (kind == "xinput").then_some(false),
        };
        let windows = SomeWindows(vec![entry("bt:A", "bluetooth", true), entry("ble:B", "bluetooth", false), entry("xinput:0", "xinput", true)]);
        let store = Arc::new(Mutex::new(Store::in_memory(serde_json::json!({"uiV2": true}))));
        let (tx, _rx) = mpsc::channel();
        let mut p = Poller::new(store.clone(), Arc::new(windows), Box::new(NoHeadsets), Box::new(|_| {}), Box::new(|_| {}), tx);

        let bt = p.read_windows_route("bt:A");
        assert_eq!(bt.status, "ok");
        assert!(bt.bluetooth);
        // xinput may be the Xbox Wireless adapter: not taken as Bluetooth.
        let pad = p.read_windows_route("xinput:0");
        assert_eq!(pad.status, "ok");
        assert!(!pad.bluetooth);
        // eef765b: a reader that says whether it charges passes it on; one that doesn't, doesn't
        assert_eq!(pad.reading.unwrap().charging, Some(false));
        assert_eq!(bt.reading.unwrap().charging, None);
        // A sleeping LE device: what Windows remembers, and that it is a Bluetooth entry.
        assert_eq!(p.read_windows_route("ble:B").remembered, Some((60, true)));
        // An earlier "not here" doesn't lend its route to a later reading, nor the other way.
        let merged = Attempt::of("no-candidates").merged(p.read_windows_route("bt:A"));
        assert!(merged.bluetooth);

        // Saved on the card with its reading, and cleared by a reading over another route.
        store.lock().unwrap().upsert("bt:A", |_| {});
        p.commit_reading("bt:A", Reading::level(60), false, true);
        assert!(p.card("bt:A").unwrap().bluetooth);
        assert_eq!(p.card("bt:A").unwrap().to_value()["bluetooth"], true);
        p.commit_reading("bt:A", Reading::level(59), false, false);
        assert!(!p.card("bt:A").unwrap().bluetooth);
        assert!(p.card("bt:A").unwrap().to_value().get("bluetooth").is_none());
        // On its cable (no new level): not Bluetooth.
        p.commit_reading("bt:A", Reading::level(58), false, true);
        p.commit_plugged_in("bt:A");
        assert!(!p.card("bt:A").unwrap().bluetooth);
    }

    // test/poller.test.js: 'a "charging" from before the app started is dropped when the device does not answer,
    // one from this run stays' (upgrade-electron 4931753)
    #[test]
    fn a_charging_saved_before_the_start_is_dropped_when_the_device_does_not_answer() {
        let now = now_ms();
        let saved = serde_json::json!({ "1:2:": { "product": "Headset", "lastReading": { "capacity": 67, "charging": true }, "lastReadingAt": now - 60_000 } });
        let mut p = poller_with(saved, Arc::new(NoWindows));
        let shown = |p: &Poller| p.card("1:2:").and_then(|c| c.last_reading);
        let silent = "waiting for the headset to send its level";
        p.commit_failure("1:2:", silent, now);
        assert_eq!(shown(&p), Some(Reading::new(67, false)));
        p.commit_reading("1:2:", Reading::new(67, true), true, false);
        p.commit_failure("1:2:", silent, now);
        assert_eq!(shown(&p), Some(Reading::new(67, true)));
    }
}
