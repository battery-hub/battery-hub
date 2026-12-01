//! Sony PULSE 3D on its 2.4 GHz dongle (054c:0d5e, issue #295) and the Sony Gold / Platinum
//! wireless headsets on their licensed dongles (12ba:0035, 12ba:0050), which push the same report.
//! Port of src/main/hid/drivers/pulse3d.js (upgrade-electron).
//!
//! The dongle is never asked anything: it pushes an 8-byte status report B0 on 0xFF01/0x0020 when
//! something changes (power, a button, volume, the charger, a battery step about hourly):
//!
//!   B0 <volume> <balance> <level> <flags> .. 11 ..    level 0-100, or 0x80 while charging (no level)
//!                                                     flags bit 3 = headset connected
//!
//! From HeadsetControl (sony_pulse_3d.hpp) and hid-playstation-headset for the Gold/Platinum, as
//! Wireless-Device-Battery-Monitor documents them (sony_pulse3d.rs; the Gold's reports checked
//! there). Windows only keeps input reports for a handle that is open, and the session keeps this
//! one open between polls, so each poll reads what arrived since the last one. The level is
//! remembered, since a report can come an hour after the last; on each new handle, the current
//! report is asked for once with HidD_GetInputReport, which some dongles answer.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::sync::{LazyLock, Mutex, PoisonError};

use super::exchange::pad;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const SONY: u16 = 0x054c;
const SONY_PRODUCTS: [u16; 1] = [0x0d5e];
const LICENSED: u16 = 0x12ba;
const LICENSED_PRODUCTS: [u16; 2] = [0x0035, 0x0050];
const STATUS: u8 = 0xb0;
const CHARGING: u8 = 0x80;
const CONNECTED: u8 = 0x08;
const REPORT_SIZE: usize = 8;
const WAITING: &str = "waiting for headset update";

pub struct Pulse3d;

fn products(vendor_id: u16) -> &'static [u16] {
    match vendor_id {
        SONY => &SONY_PRODUCTS,
        LICENSED => &LICENSED_PRODUCTS,
        _ => &[],
    }
}

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff01 && c.usage == 0x20)
}

/// What the dongle said last (JS `{ capacity, charging, connected }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    /// `None` until a report with a level came (a charging report carries none).
    pub capacity: Option<u8>,
    pub charging: bool,
    pub connected: bool,
}

/// One status report merged into the last known state. A charging report carries no level.
/// Anything that isn't a status report (or no report at all) keeps the state.
pub fn remember(last: Option<State>, f: Option<&[u8]>) -> Option<State> {
    let Some(f) = f else { return last };
    if f.len() < REPORT_SIZE || f[0] != STATUS {
        return last;
    }
    let level = f[3];
    let connected = f[4] & CONNECTED != 0;
    if level == CHARGING {
        return Some(State { capacity: last.and_then(|s| s.capacity), charging: true, connected });
    }
    if level > 100 {
        return last;
    }
    Some(State { capacity: Some(level), charging: false, connected })
}

/// What a read needs from the HID side, behind a trait so the tests can script it as the JS tests
/// do (they replace session.js and the PowerShell call).
trait StatusIo {
    /// session.acquire: open the channel if needed, and say which handle it is. A new number
    /// means a new handle (JS compares the handle objects).
    fn acquire(&mut self, path: &CStr) -> Res<u64>;
    /// session.readQueued: everything that arrived since the last poll, oldest first.
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    /// get-input-report.ps1: input report 0xB0, or `None` when the dongle doesn't answer.
    fn ask_once(&mut self, path: &CStr) -> Option<Vec<u8>>;
}

/// The JS module-level state, per channel path.
#[derive(Default)]
struct Memory {
    states: HashMap<CString, State>,
    asked: HashSet<CString>,
    /// The handle the remembered state was read on.
    handles: HashMap<CString, u64>,
}

impl Memory {
    /// Reports that arrive while no handle is open are lost (after a failed read, or the dongle
    /// being unplugged), so a remembered "charging" can't be trusted across a new handle: the report
    /// that said the charger came off may be one of them, and a stuck "charging" also holds back
    /// low-battery alerts. The level is kept, and the dongle is asked once more.
    fn forget_on_new_handle(&mut self, path: &CStr, handle: u64) {
        if self.handles.get(path) == Some(&handle) {
            return;
        }
        if self.handles.contains_key(path) {
            if let Some(state) = self.states.get_mut(path) {
                state.charging = false;
            }
            self.asked.remove(path);
        }
        self.handles.insert(path.to_owned(), handle);
    }
}

fn read(memory: &mut Memory, io: &mut impl StatusIo, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no status channel".to_string())?;
    let path = channel.path.as_c_str();
    let handle = io.acquire(path)?;
    memory.forget_on_new_handle(path, handle);
    let mut state = memory.states.get(path).copied();
    for f in io.read_queued(path)? {
        state = remember(state, Some(&f));
    }
    if !memory.asked.contains(path) {
        memory.asked.insert(path.to_owned());
        state = remember(state, io.ask_once(path).as_deref()); // once per handle; no answer keeps the state
    }
    if let Some(s) = state {
        memory.states.insert(path.to_owned(), s);
    }
    let Some(state) = state else { return Err(WAITING.into()) };
    if !state.connected {
        return Err("headset is off".into());
    }
    match state.capacity {
        Some(capacity) if capacity >= 1 => Ok(Reading::new(capacity, state.charging)),
        _ => Err(WAITING.into()),
    }
}

/// Which handle the poller's `Hid` has open on each path, as far as this driver can tell. The JS
/// compares session handle objects; the Rust `Hid` doesn't show its handles, so a handle counts as
/// new after a call here found none open (acquire failed) or made the `Hid` close it (a failed
/// read). Only this driver uses the path. A handle closed some other way (`Hid::drop_handle` from
/// outside, or a new `Hid`) isn't seen.
#[derive(Default)]
struct HandleIds {
    last: u64,
    open: HashMap<CString, u64>,
}

impl HandleIds {
    fn id(&mut self, path: &CStr) -> u64 {
        if let Some(id) = self.open.get(path) {
            return *id;
        }
        self.last += 1;
        self.open.insert(path.to_owned(), self.last);
        self.last
    }

    fn lost(&mut self, path: &CStr) {
        self.open.remove(path);
    }
}

struct Live<'a> {
    hid: &'a mut Hid,
    ids: &'a mut HandleIds,
}

impl StatusIo for Live<'_> {
    fn acquire(&mut self, path: &CStr) -> Res<u64> {
        match self.hid.acquire(path) {
            Ok(()) => Ok(self.ids.id(path)),
            Err(e) => {
                self.ids.lost(path);
                Err(e)
            }
        }
    }

    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        self.hid.read_queued(path).map_err(|e| {
            self.ids.lost(path);
            e
        })
    }

    /// The PowerShell helper opened a handle of its own, so a dongle that refuses the request left
    /// the session handle, and the reports queued on it, alone. A short-lived `Hid` does the same
    /// here: a failed call on the poller's `Hid` would close the session handle. The helper printed
    /// its whole 8-byte buffer.
    fn ask_once(&mut self, path: &CStr) -> Option<Vec<u8>> {
        let mut own = Hid::new().ok()?;
        let report = own.get_input_report(path, STATUS, REPORT_SIZE).ok()?;
        Some(pad(&report, REPORT_SIZE))
    }
}

#[derive(Default)]
struct Shared {
    memory: Memory,
    ids: HandleIds,
}

static SHARED: LazyLock<Mutex<Shared>> = LazyLock::new(|| Mutex::new(Shared::default()));

impl Driver for Pulse3d {
    fn id(&self) -> &'static str {
        "pulse3d"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        products(d.vendor_id).contains(&d.product_id) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        let Shared { memory, ids } = &mut *shared;
        read(memory, &mut Live { hid, ids }, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use crate::drivers;

    fn status(level: u8, flags: u8) -> Vec<u8> {
        vec![0xb0, 0, 0, level, flags, 0, 0x11, 0]
    }

    #[test]
    fn pulse_3d_status_reports_charging_keeps_the_level_off_is_off() {
        let s = remember(None, Some(&[0xb0, 5, 0x64, 70, 0x08, 0, 0x11, 0]));
        assert_eq!(s, Some(State { capacity: Some(70), charging: false, connected: true }));
        let s = remember(s, Some(&[0xb0, 5, 0x64, 0x80, 0x08, 0, 0x11, 0]));
        assert_eq!(s, Some(State { capacity: Some(70), charging: true, connected: true }));
        assert!(!remember(s, Some(&[0xb0, 5, 0x64, 60, 0x00, 0, 0x11, 0])).unwrap().connected);
        assert_eq!(remember(s, Some(&[0xb1, 0, 0, 1, 8, 0, 0, 0])), s);
    }

    #[test]
    fn remember_keeps_the_state_for_anything_but_a_status_report() {
        let s = Some(State { capacity: Some(40), charging: false, connected: true });
        assert_eq!(remember(s, None), s, "no answer");
        assert_eq!(remember(s, Some(&[0xb0, 0, 0, 50, 8, 0, 0])), s, "short report");
        assert_eq!(remember(s, Some(&[])), s, "empty report");
        assert_eq!(remember(s, Some(&status(101, 8))), s, "a level above 100");
        // Charging before any level: no level to show yet.
        assert_eq!(remember(None, Some(&status(0x80, 8))), Some(State { capacity: None, charging: true, connected: true }));
        assert_eq!(remember(None, Some(&status(101, 8))), None);
    }

    #[test]
    fn every_new_device_goes_to_the_driver_meant_for_it() {
        let d = test_device(0x054c, 0x0d5e, "", &[(0x0c, 1), (0xff01, 0x20), (0xff00, 1), (0xff03, 0x20)]);
        assert_eq!(drivers::detect(&d).map(|x| x.id()), Some("pulse3d"));
        for (v, p) in [(0x12ba, 0x0035), (0x12ba, 0x0050)] {
            assert!(Pulse3d.matches(&test_device(v, p, "", &[(0xff01, 0x20)])));
        }
        assert!(!Pulse3d.matches(&test_device(0x054c, 0x0d5e, "", &[(0xff01, 0x01)])), "no status channel");
        assert!(!Pulse3d.matches(&test_device(0x12ba, 0x0d5e, "", &[(0xff01, 0x20)])));
    }

    /// The JS test's session and PowerShell stand-ins: queued frames, a handle id the test sets,
    /// and the answer to the one-time ask.
    struct Fake {
        frames: Vec<Vec<u8>>,
        handle: u64,
        answer: Option<Vec<u8>>,
        asks: usize,
        fail_read: bool,
    }

    impl StatusIo for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<u64> {
            Ok(self.handle)
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            if self.fail_read {
                return Err(crate::hid::ERR_READ.into());
            }
            Ok(std::mem::take(&mut self.frames))
        }
        fn ask_once(&mut self, _path: &CStr) -> Option<Vec<u8>> {
            self.asks += 1;
            self.answer.clone()
        }
    }

    fn fake() -> Fake {
        Fake { frames: Vec::new(), handle: 1, answer: None, asks: 0, fail_read: false }
    }

    fn headset() -> LogicalDevice {
        let mut d = test_device(0x054c, 0x0d5e, "", &[(0xff01, 0x20)]);
        d.channels[0].path = CString::new("p3d").unwrap();
        d
    }

    #[test]
    fn pulse_3d_a_remembered_charging_is_dropped_when_the_handle_is_reopened() {
        let mut memory = Memory::default();
        let mut io = fake();
        let d = headset();
        io.frames.push(status(60, 0x08));
        assert_eq!(read(&mut memory, &mut io, &d), Ok(Reading::new(60, false)));
        io.frames.push(status(0x80, 0x08));
        assert_eq!(read(&mut memory, &mut io, &d), Ok(Reading::new(60, true)));
        assert_eq!(read(&mut memory, &mut io, &d), Ok(Reading::new(60, true)), "same handle: still charging");
        io.handle = 2;
        assert_eq!(read(&mut memory, &mut io, &d), Ok(Reading::new(60, false)));
        assert_eq!(io.asks, 2, "asked once on each handle");
    }

    #[test]
    fn nothing_heard_yet_off_and_levels_still_unknown() {
        let d = headset();
        let mut memory = Memory::default();
        let mut io = fake();
        assert_eq!(read(&mut memory, &mut io, &d), Err(WAITING.to_string()));
        assert_eq!(io.asks, 1);
        assert_eq!(read(&mut memory, &mut io, &d), Err(WAITING.to_string()));
        assert_eq!(io.asks, 1, "only once per handle");
        io.frames.push(status(55, 0x00));
        assert_eq!(read(&mut memory, &mut io, &d), Err("headset is off".to_string()));
        // Charging from the start: no level yet.
        let mut memory = Memory::default();
        let mut io = fake();
        io.frames.push(status(0x80, 0x08));
        assert_eq!(read(&mut memory, &mut io, &d), Err(WAITING.to_string()));
        // A level of 0 is not one to show.
        io.frames.push(status(0, 0x08));
        assert_eq!(read(&mut memory, &mut io, &d), Err(WAITING.to_string()));
        assert_eq!(read(&mut memory, &mut Fake { frames: vec![], ..fake() }, &test_device(0x054c, 0x0d5e, "", &[])), Err("no status channel".to_string()));
    }

    #[test]
    fn the_answer_to_the_one_time_ask_counts_like_a_pushed_report() {
        let d = headset();
        let mut memory = Memory::default();
        let mut io = Fake { answer: Some(status(85, 0x08)), ..fake() };
        assert_eq!(read(&mut memory, &mut io, &d), Ok(Reading::new(85, false)));
        // Reports read before the ask come first; the answer is the latest word.
        let mut memory = Memory::default();
        let mut io = Fake { answer: Some(status(84, 0x08)), frames: vec![status(90, 0x08)], ..fake() };
        assert_eq!(read(&mut memory, &mut io, &d), Ok(Reading::new(84, false)));
        // The level stays remembered for later polls with no news.
        assert_eq!(read(&mut memory, &mut io, &d), Ok(Reading::new(84, false)));
    }

    #[test]
    fn a_failed_read_keeps_what_was_remembered() {
        let d = headset();
        let mut memory = Memory::default();
        let mut io = fake();
        io.frames.push(status(70, 0x08));
        assert_eq!(read(&mut memory, &mut io, &d), Ok(Reading::new(70, false)));
        io.fail_read = true;
        assert_eq!(read(&mut memory, &mut io, &d), Err(crate::hid::ERR_READ.to_string()));
        io.fail_read = false;
        assert_eq!(read(&mut memory, &mut io, &d), Ok(Reading::new(70, false)));
    }

    #[test]
    fn handle_ids_change_only_after_a_handle_was_lost() {
        let mut ids = HandleIds::default();
        let a = CString::new("a").unwrap();
        let b = CString::new("b").unwrap();
        let first = ids.id(&a);
        assert_eq!(ids.id(&a), first);
        assert_ne!(ids.id(&b), first);
        ids.lost(&a);
        let second = ids.id(&a);
        assert_ne!(second, first);
        assert_eq!(ids.id(&a), second);
    }
}
