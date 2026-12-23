//! Game controllers whose battery SDL (libsdl-org/SDL, src/joystick/hidapi) and Linux read over
//! HID, ported from src/main/hid/drivers/controllers.js. None of these switches a controller's
//! mode: either the battery is already in the reports it sends, or a read-only info request asks
//! for it.
//!
//! ```text
//! Flydigi Vader 4/5 Pro, Apex 4/5/6 (issues #25, #125)  SDL_hidapi_flydigi.c, padctl vader5.toml
//! 8BitDo Ultimate 2 Wireless / BT, Ultimate 3             SDL_hidapi_8bitdo.c (powerstate block, by 8BitDo)
//! 8BitDo Ultimate 2 on its dongle (X-input)               8bitdo-ultimate2-linux (battery request)
//! Steam Controller (2015 receiver)                        Linux hid-steam.c steam_do_battery_event
//! Steam Controller (2026)                                 SDL_hidapi_steam_triton.c, hid-steam.c ibex
//! NVIDIA SHIELD controller                                SDL_hidapi_shield.c
//! Amazon Luna over Bluetooth                              SDL_hidapi_luna.c
//! SInput pads (Hand Held Legend ProGCC and others)        SDL_hidapi_sinput.c
//! GameSir Cyclone 2                                       GameSir Connect 1.17.7 (GameSir's own app)
//! GameSir G7 Pro 8K                                       agnostos-t/gamesir-battery-tray, checked against GameSir Connect
//! ```

use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::exchange::{js_round, READ_SLICE_MS};
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

pub struct Controllers;

/// What a controller's frame says (JS: a reading, or `{ offline: true }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Reading(Reading),
    /// The Steam Controller's receiver says the controller went away.
    Offline,
}

/// JS `has(d, page, usage)`: the first collection on `page` with `usage` (any usage for `None`,
/// JS `undefined`).
fn has(d: &LogicalDevice, page: u16, usage: Option<u16>) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == page && usage.is_none_or(|u| c.usage == u))
}

// ---- Listening ----

/// The HID calls `listen` makes (session.js acquire, readQueued, read, write), so its logic can
/// be tested without hardware.
pub(super) trait Port {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize>;
}

impl Port for Hid {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        Hid::acquire(self, path)
    }
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        Hid::read_queued(self, path)
    }
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Hid::read(self, path, timeout_ms)
    }
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        Hid::write(self, path, bytes)
    }
}

/// JS listen's default `repoke`.
const REPOKE_MS: u64 = 700;
/// How long each of a puck's four slots is read in turn.
const PUCK_SLICE_MS: i32 = 25;

/// The request part of JS listen's options (`request`, `repoke`): `next` builds the report sent
/// at each poke (a fixed report, or a function of the poke), sent again every `repoke_ms`.
struct Ask<'a> {
    next: &'a mut dyn FnMut() -> Vec<u8>,
    repoke_ms: u64,
}

/// JS `listen(channel, parse, { ms, request, repoke })`: reads frames for up to `ms`, asking with
/// the request (if any) every `repoke_ms`, until `parse` accepts one; `Ok(None)` when none did.
/// Without a request, the newest queued frame `parse` accepts is the answer straight away; with
/// one, queued frames are stale and only drained.
fn listen<P: Port, T>(
    port: &mut P,
    channel: &Channel,
    parse: impl Fn(&[u8]) -> Option<T>,
    ms: u64,
    mut ask: Option<Ask<'_>>,
) -> Res<Option<T>> {
    let path = channel.path.as_c_str();
    port.acquire(path)?;
    let queued = port.read_queued(path)?;
    if ask.is_none() {
        if let Some(found) = latest(&queued, &parse) {
            return Ok(Some(found));
        }
    }
    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut next = Instant::now();
    while Instant::now() < deadline {
        if let Some(ask) = ask.as_mut() {
            if Instant::now() >= next {
                let report = (ask.next)();
                port.write(path, &report)?;
                next = Instant::now() + Duration::from_millis(ask.repoke_ms);
            }
        }
        let frame = port.read(path, READ_SLICE_MS)?;
        if let Some(found) = parse(&frame) {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// The newest of `frames` that `parse` accepts (JS `frames.map(parse).filter(Boolean)`, last).
fn latest<T>(frames: &[Vec<u8>], parse: &impl Fn(&[u8]) -> Option<T>) -> Option<T> {
    frames.iter().filter_map(|f| parse(f)).last()
}

// ---- Flydigi ----

/// Flydigi: GET_INFO (5a a5 01 02 03) on 0xFFA0/0x0001. Never ACQUIRE or SET_STATUS: those take
/// the pad from Flydigi's Space Station. Reply r[11]: high nibble 0 battery, 1 charging, 2 full;
/// low nibble the level, x10 on the Apex 6, x20 on the others.
const FLYDIGI: u16 = 0x37d7;
/// 2414, 2601: Direwolf 4 (ferloom flydigi.rs), not confirmed.
const FLYDIGI_PIDS: [u16; 5] = [0x2401, 0x2501, 0x2502, 0x2414, 0x2601];

/// GET_INFO in padctl's form, then SDL's; the Apex 4/5 (2501) numbers its reports (id 3).
pub fn flydigi_request(product_id: u16) -> [[u8; 6]; 2] {
    let id = if product_id == 0x2501 { 0x03 } else { 0x00 };
    [[id, 0x5a, 0xa5, 0x01, 0x02, 0x03], [id, 0x5a, 0xa5, 0x01, 0x02, 0x00]]
}

/// The GET_INFO reply, with or without a report id before it.
pub fn parse_flydigi(f: &[u8], product_id: u16) -> Option<Reading> {
    let r = if f.get(1) == Some(&0x5a) && f.get(2) == Some(&0xa5) { &f[1..] } else { f };
    if r.len() < 12 || r[0] != 0x5a || r[1] != 0xa5 || r[2] != 0x01 {
        return None;
    }
    let status = r[11] >> 4;
    if status > 2 {
        return None;
    }
    if status == 2 {
        return Some(Reading::new(100, false));
    }
    let level = u16::from(r[11] & 0x0f) * if product_id == 0x2502 { 10 } else { 20 };
    (1..=100).contains(&level).then(|| Reading::new(level as u8, status == 1))
}

// ---- Flydigi Controller Charging Dock 2 Pro ----

/// The Flydigi Controller Charging Dock 2 Pro (37d7:6001, issue #373), as Flydigi Space Station
/// 4.2.3.1 reads it (Flydigi.ChargerSdk ChargerProtocol, ChargerRepository.OnRawDataReceived; read
/// 2026-12-10): the dock sends 5A A5 EF frames by itself on 0xFFA0/0x0001; byte 7 = 1 while a
/// controller sits on it, byte 8 = that controller's level in bars, 1-5, and 6 while it charges
/// (Space Station then shows only a charging icon). Nothing is sent to it. Not confirmed on hardware.
const FLYDIGI_DOCK: u16 = 0x6001;

/// What one dock frame says (JS `parseFlydigiDock`: `{ offline }`, `{ capacity, charging: false }`,
/// `{ charging: true }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockFrame {
    /// No controller on the dock.
    Empty,
    /// The controller's level, from its bars.
    Level(u8),
    /// It charges; the dock gives no level then.
    Charging,
}

/// JS `parseFlydigiDock(f)`: a 5A A5 EF frame, with a report id 0 kept in front or not.
pub fn parse_flydigi_dock(f: &[u8]) -> Option<DockFrame> {
    let r = if f.first() != Some(&0x5a) && f.get(1) == Some(&0x5a) { &f[1..] } else { f };
    if r.len() < 9 || r[0] != 0x5a || r[1] != 0xa5 || r[2] != 0xef {
        return None;
    }
    if r[7] != 1 {
        return Some(DockFrame::Empty);
    }
    if (1..=5).contains(&r[8]) {
        return Some(DockFrame::Level(r[8] * 20));
    }
    (r[8] == 6).then_some(DockFrame::Charging)
}

/// JS `dockLevels`: device id -> the last level, shown while the controller charges.
static DOCK_LEVELS: LazyLock<Mutex<HashMap<String, u8>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The dock's read in JS `plan`: a level is remembered; while the controller charges the last
/// one is shown as charging.
fn read_flydigi_dock<P: Port>(port: &mut P, d: &LogicalDevice, channel: &Channel) -> Res<Option<Answer>> {
    let frame = listen(port, channel, parse_flydigi_dock, 3000, None)?;
    let mut levels = DOCK_LEVELS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(match frame {
        None => None,
        Some(DockFrame::Empty) => Some(Answer::Offline),
        Some(DockFrame::Level(capacity)) => {
            levels.insert(d.id.clone(), capacity);
            Some(Answer::Reading(Reading::new(capacity, false)))
        }
        Some(DockFrame::Charging) => match levels.get(&d.id) {
            Some(&capacity) => Some(Answer::Reading(Reading::new(capacity, true))),
            None => return Err("waiting for the controller level (it is charging on the dock)".into()),
        },
    })
}

// ---- 8BitDo ----

/// 8BitDo in D-input mode: f[14] bit 7 charging, bits 0-6 percent (100 = full), on firmware that
/// sends 34-byte reports, as SDL's 8BitDo driver reads it (SDL_hidapi_8bitdo.c, contributed by
/// 8BitDo): the Ultimate 2 Wireless 6012 and BT 6011, and the Ultimate 3 202f. The Pro 2/3 and
/// SN30/SF30 Pro need a mode switch first, so they're left out. The Ultimate 2C isn't read (issue
/// #309): 8BitDo's SDL code gives its ids (301b, 301c, 301d) no battery, and 8BitDo's own
/// Ultimate Software V2 (1.38, read 2026-12-01) never reads a 2C's battery either (310a is the 2C
/// in X-input mode; the app only reads its version).
const EIGHTBITDO: u16 = 0x2dc8;
/// 2067 is the Ultimate 3C+ over Bluetooth (SDL), 6009 the Pro 3 over Bluetooth (HaloBattery PR 178, 20 %),
/// 202e a second Ultimate 3 id, also the Retro 87 keyboard's: only a gamepad collection makes it a controller.
const EIGHTBITDO_PIDS: [u16; 6] = [0x6012, 0x6011, 0x202f, 0x2067, 0x6009, 0x202e];
/// Ultimate 3C+ on its receiver 2069 (HaloBattery #553 and #683, two owners): 81 85 C0 on FFA0/0001 answers
/// 02 <04|05> .. .. C0 with the percent at 21. No charging state. 207d is the receiver with the pad off.
const ULTIMATE_3C: u16 = 0x2069;
/// Retro 87 keyboard, receiver 202e and cable 2028 (krisgfx9, 96-100 % on hardware): 81 04 0A -> 02 04 03 0A ..
/// with the percent at 10; 02 04 C0 means there is none. No charging state.
const RETRO_87: [u16; 2] = [0x202e, 0x2028];

pub fn parse_ultimate_3c(f: &[u8]) -> Option<Answer> {
    if f.len() < 22 || f[0] != 0x02 || (f[1] != 0x04 && f[1] != 0x05) || f[4] != 0xc0 || !(1..=100).contains(&f[21]) {
        return None;
    }
    Some(Answer::Reading(Reading::level(f[21])))
}

pub fn parse_retro_87(f: &[u8]) -> Option<Answer> {
    if f.len() < 3 || f[0] != 0x02 || f[1] != 0x04 {
        return None;
    }
    if f[2] == 0xc0 {
        return Some(Answer::Offline);
    }
    (f.len() >= 11 && f[3] == 0x0a && (1..=100).contains(&f[10])).then(|| Answer::Reading(Reading::level(f[10])))
}

/// BEITONG Zeus 2 / T9 receiver and its relatives (myfinder betop_t9.py; vigil-watt, from BEITONG's client):
/// the pad's own stream, report 04 on FF00/0002, level [0, 50, 80, 100, 100] by the low 3 bits of byte 1. Byte 23
/// is 50 (10 with no level) when the pad is off. A level while charging is too high, and nothing says for sure
/// that it charges. (upgrade-electron 45c0635)
const BEITONG_ZEUS: [u16; 11] = [0x5073, 0x5074, 0x5076, 0x5077, 0x500b, 0x502c, 0x502f, 0x5104, 0x5105, 0x5106, 0x5107];

pub fn parse_zeus(f: &[u8]) -> Option<Answer> {
    if f.len() < 24 || f[0] != 0x04 {
        return None;
    }
    if f[23] == 0x50 || (f[1] == 0 && f[23] == 0x10) {
        return Some(Answer::Offline);
    }
    let level = match f[1] & 0x07 {
        1 => 50,
        2 => 80,
        3 | 4 => 100,
        _ => return None,
    };
    Some(Answer::Reading(Reading::level(level)))
}

/// Lenovo Legion Go and Go 2 controllers (ferloom legion_go.rs): report 04 with 74 at byte 2 on FFA0/0003, left
/// level and state at 5 and 6, right at 7 and 8; state 1 on battery, 3 and 4 charging. The lower side is shown.
/// (upgrade-electron 45c0635)
pub fn parse_legion_go(f: &[u8]) -> Option<Answer> {
    if f.len() < 9 || f[0] != 0x04 || f[2] != 0x74 {
        return None;
    }
    [(f[5], f[6]), (f[7], f[8])]
        .into_iter()
        .filter(|(level, state)| (1..=100).contains(level) && [1, 3, 4].contains(state))
        .min_by_key(|&(level, _)| level)
        .map(|(level, state)| Answer::Reading(Reading::new(level, state != 1)))
}

/// 2dc8:310b is 8BitDo's shared X-input id. On 0xFF7A/0x0001, 81 04 00 01 asks what is behind
/// it: the reply 02 04 .. .. .. 01 names it in bytes 22-23 (little-endian): 6013 an Ultimate 2 on
/// its 2.4G dongle, 6012 one on its cable, 6009 a Pro 3, 600F an Ultimate BT2... Only for 6013
/// does 8BitDo's software (Ultimate Software V2, HIDManage.readGamePadNewVersion) go on to send
/// 81 04 21 01 00 00 06; the reply 02 04 .. .. 21 01 carries the battery at byte 18 (bit 7
/// charging, bits 0-6 percent), as 8bitdo-ultimate2-linux and wireless-battery read it (8BitDo's
/// app reads only the version and colour from it).
const EIGHTBITDO_CONFIG: [u16; 1] = [0x310b];
const DEVICE_TYPE_REQUEST: [u8; 4] = [0x81, 0x04, 0x00, 0x01];
const ULTIMATE2_ON_DONGLE: u16 = 0x6013;
const ULTIMATE2_REQUEST: [u8; 7] = [0x81, 0x04, 0x21, 0x01, 0x00, 0x00, 0x06];

/// The device type behind 310b, from the answer to 81 04 00 01 (never the battery answer).
pub fn parse_device_type(f: &[u8]) -> Option<u16> {
    if f.len() < 24 || f[0] != 0x02 || f[1] != 0x04 || f[4] == 0x21 || f[5] != 0x01 {
        return None;
    }
    Some(u16::from(f[22]) | (u16::from(f[23]) << 8))
}

/// The answer to 81 04 21 01 00 00 06: byte 18 bit 7 charging, bits 0-6 percent.
pub fn parse_ultimate2(f: &[u8]) -> Option<Reading> {
    if f.len() < 19 || f[0] != 0x02 || f[1] != 0x04 || f[4] != 0x21 || f[5] != 0x01 {
        return None;
    }
    let level = f[18] & 0x7f;
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Reading::new(level, level < 100 && f[18] & 0x80 != 0))
}

/// The pad's input report (D-input mode): byte 14 bit 7 charging, bits 0-6 percent.
pub fn parse_8bitdo(f: &[u8]) -> Option<Reading> {
    if f.len() < 15 || ![0x01, 0x03, 0x04].contains(&f[0]) {
        return None;
    }
    let level = f[14] & 0x7f;
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Reading::new(level, level < 100 && f[14] & 0x80 != 0))
}

// ---- Steam Controllers ----

/// Steam Controller (2015) on its receiver: status message 01 00 04 .. with the percent at f[14];
/// 01 00 03 .. 01 means the controller went away. It doesn't say whether it charges.
pub fn parse_steam_2015(f: &[u8]) -> Option<Answer> {
    if f.len() < 15 || f[0] != 0x01 || f[1] != 0x00 {
        return None;
    }
    if f[2] == 0x03 && f[4] == 0x01 {
        return Some(Answer::Offline);
    }
    if f[2] != 0x04 || !(1..=100).contains(&f[14]) {
        return None;
    }
    Some(Answer::Reading(Reading::level(f[14])))
}

/// Steam Controller (2026): input report 0x43, f[1] 1 discharging / 2 charging / 4 done, f[2]
/// percent.
pub fn parse_steam_2026(f: &[u8]) -> Option<Reading> {
    if f.len() < 3 || f[0] != 0x43 || !(1..=100).contains(&f[2]) {
        return None;
    }
    if ![1, 2, 4].contains(&f[1]) {
        return None;
    }
    Some(Reading::new(f[2], f[1] == 2))
}

/// The Steam Controller (2026)'s puck (1304, 1305) has one FF00:0001 collection for each of its four
/// controllers, on interfaces 2-5.
const PUCKS: [u16; 2] = [0x1304, 0x1305];

fn puck_slots(d: &LogicalDevice) -> Vec<&Channel> {
    let mut slots: Vec<&Channel> = d.channels.iter().filter(|c| c.usage_page == 0xff00 && c.usage == 0x01).collect();
    slots.sort_by_key(|c| c.interface);
    slots
}

/// JS `readPuck`: a slot without a controller is silent, so all are listened to together; one that can't
/// be opened or read is left out.
fn read_puck<P: Port>(port: &mut P, slots: &[&Channel]) -> Option<Reading> {
    let mut live = Vec::new();
    for slot in slots {
        let path = slot.path.as_c_str();
        if port.acquire(path).is_err() {
            continue;
        }
        let Ok(queued) = port.read_queued(path) else { continue };
        if let Some(reading) = latest(&queued, &parse_steam_2026) {
            return Some(reading);
        }
        live.push(path);
    }
    let deadline = Instant::now() + Duration::from_millis(3000);
    let mut turn = 0;
    while !live.is_empty() && Instant::now() < deadline {
        turn %= live.len();
        match port.read(live[turn], PUCK_SLICE_MS) {
            Ok(frame) => {
                if let Some(reading) = parse_steam_2026(&frame) {
                    return Some(reading);
                }
                turn += 1;
            }
            Err(_) => {
                live.remove(turn);
            }
        }
    }
    None
}

// ---- NVIDIA SHIELD ----

/// The command sequence number, shared by every SHIELD controller (the JS module-level
/// `shieldSeq`). It wraps 255 -> 0 like the JS `(shieldSeq + 1) & 0xff`.
static SHIELD_SEQ: AtomicU8 = AtomicU8::new(0);

/// NVIDIA SHIELD: output report 4, the command (7 battery, 3A charger), then the sequence number; SDL sends the
/// same 3 bytes zero-padded to 33, and hidapi pads this write to the report's length. The answer
/// is report 3, level 0-5 at f[5] (SDL's payload[2]).
///
/// The Electron listen() spread this function's flat array into three single-number writes,
/// which node-hid rejects ("unexpected data to send, expecting an array or buffer"), so that
/// app never got a SHIELD reading; here the three bytes go out as the one report they are meant
/// to be.
fn shield_request(command: u8) -> Vec<u8> {
    let seq = SHIELD_SEQ.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    vec![0x04, command, seq]
}

/// The answer to the battery command: level 0-5, 20 % each (SDL maps level 0 to 0 %); the 2017 pad
/// (7214) has the percentage at byte 14. It doesn't say whether it charges.
pub fn parse_shield(f: &[u8], product_id: u16) -> Option<Reading> {
    if f.len() < 6 || f[0] != 0x03 || f[1] != 0x07 {
        return None;
    }
    if let Some(&percent) = f.get(14).filter(|p| product_id == 0x7214 && (1..=100).contains(*p)) {
        return Some(Reading::level(percent));
    }
    (f[5] <= 5).then(|| Reading::level(f[5] * 20))
}

/// The answer to command 3A (charger): byte 3 is 1 while the charger is connected (Linux
/// hid-nvidia-shield.c, SDL).
pub fn parse_shield_charger(f: &[u8]) -> Option<bool> {
    (f.len() >= 6 && f[0] == 0x03 && f[1] == 0x3a).then(|| f[3] != 0)
}

/// JS `readShield`: the level, then the charger; charging stays unknown when that isn't answered.
fn read_shield<P: Port>(port: &mut P, channel: &Channel, product_id: u16) -> Res<Option<Reading>> {
    let battery = Ask { next: &mut || shield_request(0x07), repoke_ms: REPOKE_MS };
    let Some(reading) = listen(port, channel, |f| parse_shield(f, product_id), 1500, Some(battery))? else { return Ok(None) };
    let charger = Ask { next: &mut || shield_request(0x3a), repoke_ms: REPOKE_MS };
    let charging = listen(port, channel, parse_shield_charger, 700, Some(charger))?;
    Ok(Some(Reading { charging: charging.or(reading.charging), ..reading }))
}

// ---- Amazon Luna ----

/// Amazon Luna over Bluetooth: report 4, f[1] 0-255. It doesn't say whether it charges.
pub fn parse_luna(f: &[u8]) -> Option<Reading> {
    if f.len() < 2 || f[0] != 0x04 || f[1] == 0 {
        return None;
    }
    Some(Reading::level(js_round((f64::from(f[1]) / 255.0) * 100.0) as u8))
}

// ---- SInput ----

/// SInput: report 1, f[1] plug state (2 charging, 3 charged, 4 on battery), f[2] percent. Status
/// 3 is "charged", which SDL shows as 100 whatever byte 2 says.
pub fn parse_sinput(f: &[u8]) -> Option<Reading> {
    if f.len() < 3 || f[0] != 0x01 || ![2, 3, 4].contains(&f[1]) {
        return None;
    }
    if f[1] == 3 {
        return Some(Reading::new(100, false));
    }
    if !(1..=100).contains(&f[2]) {
        return None;
    }
    Some(Reading::new(f[2], f[1] == 2))
}

const SINPUT: [(u16, u16); 6] =
    [(0x2e8a, 0x10c6), (0x2e8a, 0x10df), (0x2e8a, 0x10dd), (0x2e8a, 0x10e0), (0x2e8a, 0x10e5), (0x38d2, 0x1014)];

// ---- GameSir Cyclone 2 ----

/// GameSir Cyclone 2 (#495) and G7 Pro 8K (#512), as GameSir Connect 1.17.7 reads them (read again
/// 2026-12-15): it opens the 0xFFF0 collection, writes the heartbeat 0F F2 00 (report 0x0F) at once
/// and every second after, and reads input report 0x12: byte 35 the charge state (charging only
/// when 1), byte 36 the percent. Without the heartbeat the channel is silent (vdemonchy/
/// cyclone2-linux, danielcadev/openpad-hub, broroeror/gamesir-linux-tools). Cyclone 2: 101d / 1053
/// cable, 102a / 100b receiver (100b names itself "Xbox 360 Controller for Windows"). 0575 is the
/// receiver with no pad behind it (pad off, asleep or charging on its dock, or in its macro mode):
/// all-zero 0x12 frames, no answers. A wired pad has two 0xFFF0 channels, one empty, so each is
/// tried. Not confirmed on hardware. (upgrade-electron 509dcb6, 25adfe5)
const GAMESIR: u16 = 0x3537;
const GAMESIR_C2: [u16; 5] = [0x0575, 0x101d, 0x102a, 0x1053, 0x100b];
const GAMESIR_HEARTBEAT: [u8; 3] = [0x0f, 0xf2, 0x00];

pub fn parse_gamesir_c2(f: &[u8]) -> Option<Reading> {
    if f.len() < 37 || f[0] != 0x12 || !(1..=100).contains(&f[36]) {
        return None;
    }
    Some(Reading::new(f[36], f[35] == 1))
}

/// An empty receiver's frame: sticks (bytes 1-4, about 128 at rest on a live pad) and level all zero.
fn is_empty_gamesir(f: &[u8]) -> bool {
    f.len() >= 37 && f[0] == 0x12 && f[1..=4].iter().all(|&b| b == 0) && f[36] == 0
}

/// Every 0xFFF0 channel, with the heartbeat, FFF0:0040 first (the one 2.1.1 used for the G7); only
/// empty frames everywhere means no pad behind it. A channel Windows refuses the heartbeat on is
/// skipped; the error only stands when it was the only channel. (upgrade-electron 7750c13)
fn read_gamesir<P: Port>(port: &mut P, d: &LogicalDevice, parse: fn(&[u8]) -> Option<Reading>, heartbeats: &[[u8; 3]]) -> Res<Option<Answer>> {
    let empty = std::cell::Cell::new(false);
    let mut refused = None;
    let mut channels: Vec<&Channel> = d.channels.iter().filter(|c| c.usage_page == 0xfff0).collect();
    channels.sort_by_key(|c| c.usage != 0x40); // stable: 0040 first, the rest in their order
    for c in &channels {
        for request in heartbeats {
            let seen = |f: &[u8]| {
                if is_empty_gamesir(f) {
                    empty.set(true);
                }
                parse(f)
            };
            let ask = Ask { next: &mut || request.to_vec(), repoke_ms: 700 };
            match listen(port, c, seen, 2000, Some(ask)) {
                Ok(Some(reading)) => return Ok(Some(Answer::Reading(reading))),
                Ok(None) => {}
                Err(e) => {
                    refused = Some(e);
                    break;
                }
            }
        }
    }
    if empty.get() {
        return Ok(Some(Answer::Offline));
    }
    match refused {
        Some(e) if channels.len() == 1 => Err(e),
        _ => Ok(None),
    }
}

/// 0575 is also what an idle G7 Pro 8K receiver shows (ferloom, myfinder): take it only when it
/// names a Cyclone. (upgrade-electron 22badc5)
fn is_cyclone2(d: &LogicalDevice) -> bool {
    GAMESIR_C2.contains(&d.product_id) && (d.product_id != 0x0575 || d.product.to_lowercase().contains("cyclone"))
}

// ---- GameSir G7 Pro 8K ----

/// GameSir G7 Pro 8K (#512): read like the Cyclone 2 above; bit 0 of byte 35 charging. The ids are
/// GameSir Connect 1.17.7's "G7 Pro 8K" model (cable / receiver pairs per edition); 10b8 from SDL
/// usb_ids.h. Also agnostos-t/gamesir-battery-tray, broroeror/gamesir-linux-tools. Its Xbox side
/// (XInput) always says FULL, which is why the old "Xbox controller" card showed 100. Not confirmed
/// on hardware. (upgrade-electron 22badc5, 25adfe5)
const GAMESIR_G7: [u16; 32] = [
    0x10b7, 0x10b9, 0x10cd, 0x10ce, 0x10c5, 0x10c6, 0x10fd, 0x10fe, 0x10c7, 0x10c8, 0x10c9, 0x10ca, 0x10cb, 0x10cc,
    0x1032, 0x1033, 0x1034, 0x1035, 0x1036, 0x1037, 0x0913, 0x0914, 0x0929, 0x092a, 0x0927, 0x0928, 0x10fb, 0x10fc,
    0x10b8, 0x6701,
    0x108e, 0x109f, // K2 8K, cable and receiver: the same heartbeat and report in GameSir's app (two readings of it)
];
/// 6701 is the (non-8K) G7 Pro's 2.4G dongle in PC mode (issue #560): the same FFF0:0040, report 0F out and
/// 0x12 back (s0ng1v/Octans prototable.h). GameSir Connect asks the non-8K G7 Pro editions with 0F 0B
/// (HaloBattery, from Connect 1.11.9's proxyG7ProCE; ferloom gamesir.rs), so that goes first, then the 8K's
/// 0F F2. Windows' own reading for it is a fixed 10 %. Not confirmed on hardware. (upgrade-electron 87aa25c)
fn gamesir_heartbeats(product_id: u16) -> &'static [[u8; 3]] {
    match product_id {
        0x6701 => &[[0x0f, 0x0b, 0x00], [0x0f, 0xf2, 0x00]],
        _ => &[GAMESIR_HEARTBEAT],
    }
}

pub fn parse_gamesir_g7(f: &[u8]) -> Option<Reading> {
    if f.len() < 37 || f[0] != 0x12 || !(1..=100).contains(&f[36]) {
        return None;
    }
    Some(Reading::new(f[36], f[35] & 1 == 1))
}

// ---- Which controller, and how to read it ----

#[derive(Debug, Clone, Copy)]
enum Kind<'a> {
    Flydigi,
    FlydigiDock,
    /// The pad's own reports (6012, 6011, 202f), else what is behind 310b on its 0xFF7A
    /// collection. The two id lists don't overlap, so only one of them is set.
    EightBitDo { pad: Option<&'a Channel>, config: Option<&'a Channel> },
    /// One request, asked again while it stays unanswered.
    Asked { request: &'static [u8], parse: fn(&[u8]) -> Option<Answer> },
    /// The pad sends its level by itself.
    Stream { parse: fn(&[u8]) -> Option<Answer> },
    Steam2015,
    Steam2026,
    Puck,
    Shield,
    Luna,
    GameSirC2,
    GameSirG7,
    SInput,
}

/// JS `plan(d)`'s `{ channel, read }`: the collection the battery comes on, and how to read it.
#[derive(Debug, Clone, Copy)]
struct Plan<'a> {
    channel: &'a Channel,
    kind: Kind<'a>,
}

fn plan_on<'a>(channel: Option<&'a Channel>, kind: Kind<'a>) -> Option<Plan<'a>> {
    channel.map(|channel| Plan { channel, kind })
}

/// Which controller this is, and how to read it, or `None`.
fn plan(d: &LogicalDevice) -> Option<Plan<'_>> {
    let pad = has(d, 0x01, Some(0x05)).or_else(|| has(d, 0x01, Some(0x04)));
    let (vendor, product) = (d.vendor_id, d.product_id);
    if vendor == FLYDIGI && FLYDIGI_PIDS.contains(&product) {
        return plan_on(has(d, 0xffa0, Some(0x01)), Kind::Flydigi);
    }
    if vendor == FLYDIGI && product == FLYDIGI_DOCK {
        return plan_on(has(d, 0xffa0, Some(0x01)), Kind::FlydigiDock);
    }
    if vendor == EIGHTBITDO && product == ULTIMATE_3C {
        return plan_on(has(d, 0xffa0, Some(0x01)), Kind::Asked { request: &[0x81, 0x85, 0xc0], parse: parse_ultimate_3c });
    }
    if vendor == EIGHTBITDO && pad.is_none() && RETRO_87.contains(&product) {
        return plan_on(has(d, 0xffa0, Some(0x01)), Kind::Asked { request: &[0x81, 0x04, 0x0a], parse: parse_retro_87 });
    }
    if vendor == 0x20bc && BEITONG_ZEUS.contains(&product) {
        return plan_on(has(d, 0xff00, Some(0x02)), Kind::Stream { parse: parse_zeus });
    }
    if vendor == 0x17ef && (0x61eb..=0x61ee).contains(&product) {
        return plan_on(has(d, 0xffa0, Some(0x03)), Kind::Stream { parse: parse_legion_go });
    }
    if vendor == EIGHTBITDO && (EIGHTBITDO_PIDS.contains(&product) || EIGHTBITDO_CONFIG.contains(&product)) {
        let config = if EIGHTBITDO_CONFIG.contains(&product) { has(d, 0xff7a, Some(0x01)) } else { None };
        let use_pad = if EIGHTBITDO_PIDS.contains(&product) { pad } else { None };
        let channel = use_pad.or(config)?;
        return Some(Plan { channel, kind: Kind::EightBitDo { pad: use_pad, config } });
    }
    if vendor == 0x28de && product == 0x1142 {
        return plan_on(has(d, 0xff00, None), Kind::Steam2015);
    }
    if vendor == 0x28de && PUCKS.contains(&product) {
        if let Some(first) = puck_slots(d).first() {
            return Some(Plan { channel: first, kind: Kind::Puck });
        }
    }
    if vendor == 0x28de && (0x1302..=0x1305).contains(&product) {
        return plan_on(d.channels.iter().find(|c| c.usage_page >= 0xff00).or(pad), Kind::Steam2026);
    }
    if vendor == 0x0955 && (product == 0x7210 || product == 0x7214) {
        return plan_on(pad.or(d.channels.first()), Kind::Shield);
    }
    if vendor == 0x0171 && product == 0x0419 {
        return plan_on(pad, Kind::Luna);
    }
    if vendor == GAMESIR && is_cyclone2(d) {
        return plan_on(has(d, 0xfff0, None), Kind::GameSirC2);
    }
    if vendor == GAMESIR && GAMESIR_G7.contains(&product) {
        return plan_on(has(d, 0xfff0, None), Kind::GameSirG7);
    }
    if SINPUT.contains(&(vendor, product)) {
        return plan_on(pad, Kind::SInput);
    }
    None
}

/// 310b: ask what is behind it, and the battery only when it is an Ultimate 2 on its dongle.
fn read_ultimate2<P: Port>(port: &mut P, channel: &Channel) -> Res<Option<Reading>> {
    let behind = listen(
        port,
        channel,
        parse_device_type,
        1500,
        Some(Ask { next: &mut || DEVICE_TYPE_REQUEST.to_vec(), repoke_ms: 500 }),
    )?;
    if behind != Some(ULTIMATE2_ON_DONGLE) {
        return Ok(None);
    }
    listen(port, channel, parse_ultimate2, 1500, Some(Ask { next: &mut || ULTIMATE2_REQUEST.to_vec(), repoke_ms: 500 }))
}

/// JS `p.read(p.channel)`.
fn read<P: Port>(port: &mut P, d: &LogicalDevice, p: &Plan<'_>) -> Res<Option<Answer>> {
    let c = p.channel;
    let reading = match p.kind {
        Kind::Flydigi => {
            let requests = flydigi_request(d.product_id);
            let mut turn = 0usize;
            let mut next = || {
                let request = requests[turn % 2].to_vec();
                turn += 1;
                request
            };
            let ask = Ask { next: &mut next, repoke_ms: 500 };
            listen(port, c, |f| parse_flydigi(f, d.product_id), 1500, Some(ask))?
        }
        Kind::FlydigiDock => return read_flydigi_dock(port, d, c),
        Kind::EightBitDo { pad, config } => {
            let mut reading = None;
            if let Some(pad) = pad {
                reading = listen(port, pad, parse_8bitdo, 1500, None)?;
            }
            if reading.is_none() {
                if let Some(config) = config {
                    reading = read_ultimate2(port, config)?;
                }
            }
            reading
        }
        Kind::Asked { request, parse } => {
            let ask = Ask { next: &mut || request.to_vec(), repoke_ms: 500 };
            return listen(port, c, parse, 1500, Some(ask));
        }
        Kind::Stream { parse } => return listen(port, c, parse, 3000, None),
        Kind::Steam2015 => return listen(port, c, parse_steam_2015, 3000, None),
        Kind::Steam2026 => listen(port, c, parse_steam_2026, 3000, None)?,
        Kind::Puck => read_puck(port, &puck_slots(d)),
        Kind::Shield => read_shield(port, c, d.product_id)?,
        Kind::Luna => listen(port, c, parse_luna, 2000, None)?,
        Kind::GameSirC2 => return read_gamesir(port, d, parse_gamesir_c2, gamesir_heartbeats(d.product_id)),
        Kind::GameSirG7 => return read_gamesir(port, d, parse_gamesir_g7, gamesir_heartbeats(d.product_id)),
        Kind::SInput => listen(port, c, parse_sinput, 1500, None)?,
    };
    Ok(reading.map(Answer::Reading))
}

/// JS `readBattery(d)`.
pub(super) fn read_controller<P: Port>(port: &mut P, d: &LogicalDevice) -> Res<Reading> {
    let p = plan(d).ok_or_else(|| "no controller channel".to_string())?;
    match read(port, d, &p)? {
        None => Err("controller is not answering".into()),
        Some(Answer::Offline) => Err("controller is off".into()),
        Some(Answer::Reading(r)) => Ok(r),
    }
}

impl Driver for Controllers {
    fn id(&self) -> &'static str {
        "controllers"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        plan(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_controller(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;

    fn device(vendor_id: u16, product_id: u16, channels: &[(u16, u16)]) -> LogicalDevice {
        test_device(vendor_id, product_id, "Controller", channels)
    }

    fn detected(d: &LogicalDevice) -> Option<&'static str> {
        detect(d).map(|x| x.id())
    }

    fn lvl(capacity: u8, charging: bool) -> Option<Reading> {
        Some(Reading::new(capacity, charging))
    }

    // ---- test/controllers.test.js ----

    #[test]
    fn controllers_are_claimed_only_with_the_collection_their_battery_comes_on() {
        assert_eq!(detected(&device(0x37d7, 0x2401, &[(1, 5), (0xffa0, 1)])), Some("controllers"));
        assert_eq!(detected(&device(0x37d7, 0x2401, &[(1, 5)])), None);
        assert_eq!(detected(&device(0x2dc8, 0x6012, &[(1, 5)])), Some("controllers"));
        assert_eq!(detected(&device(0x2dc8, 0x6003, &[(1, 5)])), None); // Pro 2 needs a mode switch
        assert_eq!(detected(&device(0x28de, 0x1142, &[(0xff00, 1)])), Some("controllers"));
        assert_eq!(detected(&device(0x2e8a, 0x10df, &[(1, 5)])), Some("controllers"));
    }

    /// The Flydigi GET_INFO reply, after an optional report id.
    fn flydigi_reply(power: u8, id: &[u8]) -> Vec<u8> {
        let mut f = id.to_vec();
        f.extend_from_slice(&[0x5a, 0xa5, 0x01, 0, 0, 130, 1, 0, 0, 0, 0, power, 0, 0, 0, 0, 0]);
        f
    }

    #[test]
    fn flydigi_get_info_level_x20_x10_on_the_apex_6_charging_and_full() {
        assert_eq!(flydigi_request(0x2401)[0], [0x00, 0x5a, 0xa5, 0x01, 0x02, 0x03]);
        assert_eq!(flydigi_request(0x2501)[0][0], 0x03);
        assert_eq!(parse_flydigi(&flydigi_reply(0x04, &[]), 0x2401), lvl(80, false));
        assert_eq!(parse_flydigi(&flydigi_reply(0x13, &[0x03]), 0x2501), lvl(60, true));
        assert_eq!(parse_flydigi(&flydigi_reply(0x07, &[]), 0x2502), lvl(70, false));
        assert_eq!(parse_flydigi(&flydigi_reply(0x25, &[]), 0x2401), lvl(100, false));
        assert_eq!(parse_flydigi(&flydigi_reply(0x34, &[]), 0x2401), None);
        assert_eq!(parse_flydigi(&[0x5a, 0xa5, 0xef, 0, 0, 0, 0, 0, 0, 0, 0, 0x04], 0x2401), None);
    }

    #[test]
    fn eightbitdo_steam_controllers_shield_luna_and_sinput_read_what_their_reports_carry() {
        let mut eight = vec![0u8; 34];
        eight[0] = 0x03;
        eight[14] = 0x80 | 64;
        assert_eq!(parse_8bitdo(&eight), lvl(64, true));
        let mut steam = vec![0u8; 64];
        steam[0] = 1;
        steam[2] = 4;
        steam[14] = 72;
        assert_eq!(parse_steam_2015(&steam), Some(Answer::Reading(Reading::level(72))));
        let mut gone = vec![0u8; 64];
        gone[0] = 1;
        gone[2] = 3;
        gone[4] = 1;
        assert_eq!(parse_steam_2015(&gone), Some(Answer::Offline));
        assert_eq!(parse_steam_2026(&[0x43, 2, 55, 0, 0]), lvl(55, true));
        assert_eq!(parse_steam_2026(&[0x43, 3, 55]), None);
        assert_eq!(parse_shield(&[0x03, 0x07, 1, 0, 0, 4], 0x7210), Some(Reading::level(80)));
        assert_eq!(parse_luna(&[0x04, 255]), Some(Reading::level(100)));
        assert_eq!(parse_sinput(&[0x01, 4, 90]), lvl(90, false));
        assert_eq!(parse_sinput(&[0x01, 1, 90]), None);
    }

    // ---- test/review-fixes.test.js (F7) ----

    #[test]
    fn sinput_charged_is_full_and_shield_level_0_is_empty() {
        assert_eq!(parse_sinput(&[0x01, 3, 0]), lvl(100, false));
        assert_eq!(parse_shield(&[0x03, 0x07, 1, 0, 0, 0], 0x7210), Some(Reading::level(0)));
    }

    // ---- test/recheck-1201.test.js ----

    #[test]
    fn eightbitdo_the_ultimate_2c_ids_are_not_read_the_ultimate_2_and_3_are() {
        for product_id in [0x310a, 0x301a, 0x301b] {
            assert!(!Controllers.matches(&device(0x2dc8, product_id, &[(0xff7a, 1), (1, 5)])));
        }
        for product_id in [0x6012, 0x6011, 0x202f] {
            assert!(Controllers.matches(&device(0x2dc8, product_id, &[(1, 5)])));
        }
        assert!(Controllers.matches(&device(0x2dc8, 0x310b, &[(0xff7a, 1)])));
    }

    // ---- test/scan-1130.test.js ----

    #[test]
    fn eightbitdo_the_ultimate_2c_is_not_read_and_310b_asks_what_is_behind_it_first() {
        let pad = device(0x2dc8, 0x310a, &[(1, 5), (0xff7a, 1)]);
        assert_ne!(detected(&pad), Some("controllers"), "8BitDo's own code reads no battery from a 2C");
        let kind = |lo: u8, hi: u8| {
            let mut f = vec![0u8; 24];
            f[0] = 0x02;
            f[1] = 0x04;
            f[5] = 0x01;
            f[22] = lo;
            f[23] = hi;
            f
        };
        assert_eq!(parse_device_type(&kind(0x13, 0x60)), Some(0x6013));
        assert_eq!(parse_device_type(&kind(0x09, 0x60)), Some(0x6009));
        let mut reply = vec![0x02, 0x04, 0x04, 0x00, 0x21, 0x01];
        reply.extend_from_slice(&[0; 12]);
        reply.push(0x80 | 64);
        reply.extend_from_slice(&[0; 5]);
        assert_eq!(parse_device_type(&reply), None, "the battery reply is not a type reply");
        assert_eq!(parse_ultimate2(&reply), lvl(64, true));
        assert_eq!(parse_ultimate2(&[0x81, 0x04, 0x21, 0x01, 0, 0, 0x06]), None);
        let xinput = device(0x2dc8, 0x310b, &[(0xff7a, 1)]);
        assert_eq!(detected(&xinput), Some("controllers"));
    }

    // ---- Beyond the JS tests ----

    #[test]
    fn each_controller_reads_the_collection_its_battery_comes_on() {
        let channel = |d: &LogicalDevice| plan(d).map(|p| p.channel.path_str());
        // Flydigi: only 0xFFA0/0x0001.
        assert_eq!(channel(&device(0x37d7, 0x2501, &[(1, 5), (0xffa0, 2), (0xffa0, 1)])), Some("p2".into()));
        assert_eq!(channel(&device(0x37d7, 0x2502, &[(0xffa0, 2)])), None);
        assert_eq!(channel(&device(0x37d7, 0x2402, &[(0xffa0, 1)])), None);
        // A gamepad before a joystick, whatever the order.
        assert_eq!(channel(&device(0x2dc8, 0x6011, &[(1, 4), (1, 5)])), Some("p1".into()));
        assert_eq!(channel(&device(0x2dc8, 0x202f, &[(1, 4)])), Some("p0".into()));
        assert_eq!(channel(&device(0x2dc8, 0x6012, &[(0xff7a, 1)])), None);
        assert_eq!(channel(&device(0x2dc8, 0x310b, &[(1, 5), (0xff7a, 2)])), None);
        // Steam 2015: the first vendor collection, any usage.
        assert_eq!(channel(&device(0x28de, 0x1142, &[(1, 2), (0xff00, 7), (0xff00, 1)])), Some("p1".into()));
        assert_eq!(channel(&device(0x28de, 0x1142, &[(1, 5)])), None);
        // Steam 2026: the first collection on a vendor page, else the pad.
        assert_eq!(channel(&device(0x28de, 0x1303, &[(1, 5), (0xffff, 1)])), Some("p1".into()));
        assert_eq!(channel(&device(0x28de, 0x1305, &[(1, 6), (1, 4)])), Some("p1".into()));
        assert_eq!(channel(&device(0x28de, 0x1306, &[(1, 5)])), None);
        assert_eq!(channel(&device(0x28de, 0x1302, &[(0x0c, 1)])), None);
        // SHIELD: the pad, else the first collection; none at all is no SHIELD.
        assert_eq!(channel(&device(0x0955, 0x7214, &[(0xff00, 1), (1, 5)])), Some("p1".into()));
        assert_eq!(channel(&device(0x0955, 0x7210, &[(0xff00, 3), (0x0c, 1)])), Some("p0".into()));
        assert_eq!(channel(&device(0x0955, 0x7210, &[])), None);
        // Luna and SInput: the pad only.
        assert_eq!(channel(&device(0x0171, 0x0419, &[(1, 5)])), Some("p0".into()));
        assert_eq!(channel(&device(0x0171, 0x0419, &[(0xff00, 1)])), None);
        assert_eq!(channel(&device(0x38d2, 0x1014, &[(1, 4)])), Some("p0".into()));
        assert_eq!(channel(&device(0x2e8a, 0x10c7, &[(1, 5)])), None);
    }

    #[test]
    fn frames_too_short_are_never_readings() {
        for len in 0..40 {
            let ones = vec![0x01u8; len];
            let f = &ones[..];
            assert_eq!(parse_device_type(f), None);
            assert_eq!(parse_ultimate2(f), None);
            assert_eq!(parse_shield(f, 0x7210), None);
            assert_eq!(parse_luna(f), None);
            assert_eq!(parse_steam_2026(f), None);
            assert_eq!(parse_steam_2015(f), None);
            for product_id in FLYDIGI_PIDS {
                assert_eq!(parse_flydigi(f, product_id), None);
            }
        }
        assert_eq!(parse_8bitdo(&[0x01; 14]), None);
        assert_eq!(parse_sinput(&[0x01, 3]), None);
        assert_eq!(parse_flydigi(&flydigi_reply(0x04, &[])[..11], 0x2401), None);
    }

    #[test]
    fn levels_out_of_range_and_unknown_states_are_not_readings() {
        // Flydigi: level 0 and a level over 100 (x20 on 6 and above).
        assert_eq!(parse_flydigi(&flydigi_reply(0x00, &[]), 0x2401), None);
        assert_eq!(parse_flydigi(&flydigi_reply(0x06, &[]), 0x2401), None);
        assert_eq!(parse_flydigi(&flydigi_reply(0x1a, &[]), 0x2502), lvl(100, true)); // 10 x10
        assert_eq!(parse_flydigi(&flydigi_reply(0x1b, &[]), 0x2502), None);
        // 8BitDo: 100 is full, so not charging; 0 and over 100 are no level.
        let mut eight = vec![0u8; 34];
        eight[0] = 0x01;
        eight[14] = 0x80 | 100;
        assert_eq!(parse_8bitdo(&eight), lvl(100, false));
        eight[14] = 0x80;
        assert_eq!(parse_8bitdo(&eight), None);
        eight[14] = 101;
        assert_eq!(parse_8bitdo(&eight), None);
        eight[0] = 0x02;
        eight[14] = 50;
        assert_eq!(parse_8bitdo(&eight), None);
        // Steam 2015: the "went away" message wins over any level in the frame.
        let mut steam = vec![0u8; 64];
        steam[0] = 1;
        steam[2] = 4;
        steam[14] = 101;
        assert_eq!(parse_steam_2015(&steam), None);
        steam[2] = 3;
        steam[4] = 1;
        steam[14] = 50;
        assert_eq!(parse_steam_2015(&steam), Some(Answer::Offline));
        steam[1] = 1;
        assert_eq!(parse_steam_2015(&steam), None);
        // Steam 2026: done is not charging.
        assert_eq!(parse_steam_2026(&[0x43, 4, 100]), lvl(100, false));
        assert_eq!(parse_steam_2026(&[0x43, 1, 0]), None);
        // SHIELD: only levels 0-5 of the battery command.
        assert_eq!(parse_shield(&[0x03, 0x07, 9, 0, 0, 5], 0x7210), Some(Reading::level(100)));
        assert_eq!(parse_shield(&[0x03, 0x07, 9, 0, 0, 6], 0x7210), None);
        assert_eq!(parse_shield(&[0x03, 0x3a, 9, 0, 0, 1], 0x7210), None);
        // Luna: rounded like JS Math.round; 0 means no level.
        assert_eq!(parse_luna(&[0x04, 128]), Some(Reading::level(50)));
        assert_eq!(parse_luna(&[0x04, 1]), Some(Reading::level(0)));
        assert_eq!(parse_luna(&[0x04, 0]), None);
        assert_eq!(parse_luna(&[0x05, 200]), None);
        // SInput: charging, and a level of 0 while not "charged".
        assert_eq!(parse_sinput(&[0x01, 2, 40]), lvl(40, true));
        assert_eq!(parse_sinput(&[0x01, 4, 0]), None);
        assert_eq!(parse_sinput(&[0x02, 4, 40]), None);
    }

    // test/check-1212.test.js 'GameSir Cyclone 2: GameSir Connect's report 0x12, byte 36 level, byte
    // 35 charging (#495)'
    #[test]
    fn gamesir_cyclone_2_report_0x12_byte_36_level_byte_35_charging() {
        let d = test_device(0x3537, 0x0575, "GameSir-Cyclone 2", &[(0xfff0, 0x40)]);
        assert_eq!(detected(&d), Some("controllers"));
        for product in [0x101d, 0x102a, 0x1053, 0x100b] {
            assert_eq!(detected(&device(0x3537, product, &[(0xfff0, 0x40)])), Some("controllers"), "{product:04x}");
        }
        assert_eq!(detected(&device(0x3537, 0x0575, &[(1, 5)])), None, "no 0xFFF0 collection");
        assert_eq!(detected(&device(0x3537, 0x1000, &[(0xfff0, 0x40)])), None, "another GameSir id");
        let mut f = vec![0u8; 64];
        f[0] = 0x12;
        f[36] = 30;
        assert_eq!(parse_gamesir_c2(&f), lvl(30, false));
        f[35] = 1;
        assert_eq!(parse_gamesir_c2(&f), lvl(30, true));
        f[36] = 101;
        assert_eq!(parse_gamesir_c2(&f), None);
        f[36] = 0;
        assert_eq!(parse_gamesir_c2(&f), None);
        f[36] = 30;
        assert_eq!(parse_gamesir_c2(&f[..36]), None, "short");
        f[0] = 0x11;
        assert_eq!(parse_gamesir_c2(&f), None, "another report");
        assert!(crate::unconfirmed::IDS.contains(&"3537:0575"));
    }

    fn g7_status(f35: u8, f36: u8) -> Vec<u8> {
        let mut f = vec![0u8; 64];
        f[0] = 0x12;
        f[35] = f35;
        f[36] = f36;
        f
    }

    // test/check-1212.test.js 'GameSir G7 Pro 8K: one 0F F2 00 heartbeat write, report 0x12 byte 36
    // level, byte 35 bit 0 charging (#512)'
    #[test]
    fn gamesir_g7_pro_8k_one_heartbeat_write_report_0x12_byte_36_level_byte_35_bit_0_charging() {
        let ch = [(0xfff0, 0x40)];
        let g7 = test_device(0x3537, 0x10c6, "GameSir-G7 Pro 8K", &ch);
        assert_eq!(detected(&g7), Some("controllers"));
        // 0575 is a Cyclone 2 only when it says so (an idle G7 receiver uses the same id)
        assert_eq!(detected(&test_device(0x3537, 0x0575, "GameSir Receiver", &ch)), None);
        assert_eq!(detected(&device(0x3537, 0x10c6, &[(0xfff0, 0x41)])), Some("controllers"), "any 0xFFF0 usage (25adfe5)");
        assert_eq!(parse_gamesir_g7(&g7_status(0x03, 66)), lvl(66, true));
        assert_eq!(parse_gamesir_g7(&g7_status(0x02, 66)), lvl(66, false));
        assert_eq!(parse_gamesir_g7(&g7_status(0x02, 0)), None);
        assert_eq!(parse_gamesir_g7(&g7_status(0x02, 101)), None);
        let mut fake = Fake::new(|req| (req == [0x0f, 0xf2, 0x00]).then(|| g7_status(0x02, 66)));
        assert_eq!(read_controller(&mut fake, &g7), Ok(Reading::new(66, false)));
        assert_eq!(fake.writes, vec![vec![0x0f, 0xf2, 0x00]]);
        for id in ["1033", "1035", "10c5", "10c6", "10b8"] {
            assert!(crate::unconfirmed::IDS.contains(&format!("3537:{id}").as_str()), "{id}");
        }
    }

    /// Answers by channel: `live` on the channels named in it, an all-zero 0x12 frame elsewhere.
    struct ByPath {
        live: Vec<&'static str>,
        writes: Vec<(String, Vec<u8>)>,
    }

    impl ByPath {
        fn new(live: Vec<&'static str>) -> Self {
            ByPath { live, writes: Vec::new() }
        }
    }

    /// Like ByPath, but Windows refuses every write on the channels in `refuse`.
    struct Refusing {
        inner: ByPath,
        refuse: Vec<&'static str>,
    }

    impl Port for Refusing {
        fn acquire(&mut self, path: &CStr) -> Res<()> {
            self.inner.acquire(path)
        }
        fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
            self.inner.read_queued(path)
        }
        fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            self.inner.read(path, timeout_ms)
        }
        fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.inner.write(path, bytes)?;
            if self.refuse.contains(&path.to_str().unwrap()) {
                return Err("Cannot write to hid device".into());
            }
            Ok(bytes.len())
        }
    }

    impl Port for ByPath {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(Vec::new())
        }
        fn read(&mut self, path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            let mut f = vec![0u8; 64];
            f[0] = 0x12;
            if self.live.contains(&path.to_str().unwrap()) {
                f[1..=4].fill(0x80);
                f[35] = 1;
                f[36] = 57;
            } else {
                f[63] = 0xcc;
            }
            std::thread::sleep(Duration::from_millis(5));
            Ok(f)
        }
        fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.writes.push((path.to_str().unwrap().to_string(), bytes.to_vec()));
            Ok(bytes.len())
        }
    }

    // test/check-1212.test.js 'GameSir heartbeat on every FFF0 channel: Cyclone 2 on 100b, empty 0575
    // receiver is off, more G7 ids (#495, #512)'
    #[test]
    fn gamesir_heartbeat_on_every_fff0_channel_empty_0575_is_off_more_g7_ids() {
        // 100b: the receiver that names itself "Xbox 360 Controller for Windows", one empty channel then the live one
        let c2 = test_device(0x3537, 0x100b, "Xbox 360 Controller for Windows", &[(0xfff0, 0x01), (0xfff0, 0x40)]);
        assert_eq!(detected(&c2), Some("controllers"));
        let mut port = ByPath::new(vec!["p1"]);
        assert_eq!(read_controller(&mut port, &c2), Ok(Reading::new(57, true)));
        // FFF0:0040 is tried first (2026-12-19 review), so the live channel answers before the empty one is asked
        assert_eq!(port.writes[0].0, "p1");
        let first = |p: &str| port.writes.iter().find(|(w, _)| w == p).map(|(_, b)| b.clone());
        assert_eq!(first("p1"), Some(vec![0x0f, 0xf2, 0x00]));
        // 0575 with only all-zero frames (the #495 scan): no pad behind the receiver
        let receiver = test_device(0x3537, 0x0575, "GameSir-Cyclone 2", &[(0xfff0, 0x40)]);
        let mut port = ByPath::new(Vec::new());
        assert_eq!(read_controller(&mut port, &receiver), Err("controller is off".to_string()));
        // G7 Pro 8K: GameSir Connect's wider id list, any FFF0 usage
        for pid in [0x1032u16, 0x1034, 0x10c8, 0x0913] {
            assert_eq!(detected(&test_device(0x3537, pid, "GameSir-G7 Pro 8K", &[(0xfff0, 0x01)])), Some("controllers"), "{pid:04x}");
            assert!(crate::unconfirmed::IDS.contains(&format!("3537:{pid:04x}").as_str()), "{pid:04x}");
        }
    }

    // test/check-1219 'GameSir: a FFF0 channel that refuses the heartbeat is skipped, FFF0:0040 asked first (review 12-19)'
    #[test]
    fn gamesir_skips_a_channel_that_refuses_the_heartbeat() {
        let g7 = test_device(0x3537, 0x10c6, "GameSir-G7 Pro 8K", &[(0xfff0, 0x01), (0xfff0, 0x40)]);
        let mut port = Refusing { inner: ByPath::new(vec!["p0", "p1"]), refuse: vec!["p0"] };
        assert_eq!(read_controller(&mut port, &g7), Ok(Reading::new(57, true)));
        assert_eq!(port.inner.writes[0].0, "p1", "FFF0:0040 first");
        let refuses_first = test_device(0x3537, 0x10c6, "GameSir-G7 Pro 8K", &[(0xfff0, 0x01), (0xfff0, 0x02)]);
        let mut port = Refusing { inner: ByPath::new(vec!["p0", "p1"]), refuse: vec!["p0"] };
        assert_eq!(read_controller(&mut port, &refuses_first), Ok(Reading::new(57, true)));
        let order: Vec<&str> = port.inner.writes.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(order[..2], ["p0", "p1"]);
        // the only channel refuses: the error stands
        let lone = test_device(0x3537, 0x10c6, "GameSir-G7 Pro 8K", &[(0xfff0, 0x40)]);
        let mut port = Refusing { inner: ByPath::new(vec!["p0"]), refuse: vec!["p0"] };
        assert_eq!(read_controller(&mut port, &lone), Err("Cannot write to hid device".to_string()));
    }

    /// A dongle that only answers once it has heard the 8K heartbeat (0F F2).
    struct WantsF2 {
        writes: Vec<Vec<u8>>,
    }

    impl Port for WantsF2 {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(Vec::new())
        }
        fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            std::thread::sleep(Duration::from_millis(5));
            if !self.writes.iter().any(|w| w[1] == 0xf2) {
                return Ok(Vec::new());
            }
            let mut f = vec![0u8; 64];
            f[0] = 0x12;
            f[1..=4].fill(0x80);
            f[36] = 88;
            Ok(f)
        }
        fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.writes.push(bytes.to_vec());
            Ok(bytes.len())
        }
    }

    // test/check-1219 'GameSir G7 Pro dongle 3537:6701 (#560): 0F 0B first, then 0F F2, report 0x12 byte 36'
    #[test]
    fn gamesir_g7_pro_dongle_6701_asks_0f_0b_then_0f_f2() {
        let g7 = test_device(0x3537, 0x6701, "GameSir-G7 Pro", &[(0x0001, 5), (0xfff0, 0x40)]);
        assert_eq!(detected(&g7), Some("controllers"));
        let mut port = WantsF2 { writes: Vec::new() };
        assert_eq!(read_controller(&mut port, &g7), Ok(Reading::new(88, false)));
        assert_eq!(port.writes[0], [0x0f, 0x0b, 0x00]);
        assert!(port.writes.iter().any(|w| w[1] == 0xf2), "falls back to the 8K heartbeat");
        assert!(crate::unconfirmed::IDS.contains(&"3537:6701"));
        assert_eq!(gamesir_heartbeats(0x10c6), &[GAMESIR_HEARTBEAT]);
    }

    #[test]
    fn the_shield_is_asked_for_command_7_with_a_new_sequence_number_each_time() {
        let a = shield_request(0x07);
        let b = shield_request(0x07);
        assert_eq!(a.len(), 3);
        assert_eq!(a[..2], [0x04, 0x07]);
        assert_eq!(b[..2], [0x04, 0x07]);
        // Counts up; another test may ask in between, so only "changed" is certain here.
        assert_ne!(a[2], b[2]);
    }

    // ---- The listening logic, against a scripted device ----

    /// A device that answers writes with `respond`, and streams `pending` frames otherwise.
    struct Fake {
        queued: Vec<Vec<u8>>,
        pending: VecDeque<Vec<u8>>,
        respond: fn(&[u8]) -> Option<Vec<u8>>,
        writes: Vec<Vec<u8>>,
        reads: usize,
    }

    impl Fake {
        fn new(respond: fn(&[u8]) -> Option<Vec<u8>>) -> Self {
            Fake { queued: Vec::new(), pending: VecDeque::new(), respond, writes: Vec::new(), reads: 0 }
        }
    }

    impl Port for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(std::mem::take(&mut self.queued))
        }
        fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            self.reads += 1;
            match self.pending.pop_front() {
                Some(frame) => Ok(frame),
                None => {
                    std::thread::sleep(Duration::from_millis(timeout_ms as u64));
                    Ok(Vec::new())
                }
            }
        }
        fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.writes.push(bytes.to_vec());
            if let Some(frame) = (self.respond)(bytes) {
                self.pending.push_back(frame);
            }
            Ok(bytes.len())
        }
    }

    fn silent(_: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn steam_status(f2: u8, f4: u8, percent: u8) -> Vec<u8> {
        let mut f = vec![0u8; 64];
        f[0] = 0x01;
        f[2] = f2;
        f[4] = f4;
        f[14] = percent;
        f
    }

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    // test/research-1210.test.js 'Flydigi Charging Dock 2 Pro 37d7:6001: 5A A5 EF frames, docked flag
    // and bars (#373)'
    #[test]
    fn flydigi_charging_dock_frames_docked_flag_and_bars() {
        let owner = hex("5a a5 ef 08 01 00 39 00 01 00 32 00 00");
        assert_eq!(parse_flydigi_dock(&owner), Some(DockFrame::Empty)); // the owner's scan: no controller on the dock
        assert_eq!(parse_flydigi_dock(&hex("5a a5 ef 08 01 00 39 01 04 00 32")), Some(DockFrame::Level(80)));
        assert_eq!(parse_flydigi_dock(&hex("00 5a a5 ef 08 01 00 39 01 06 00 32")), Some(DockFrame::Charging));
        assert_eq!(parse_flydigi_dock(&hex("5a a5 01 08 01 00 39 01 04")), None);
        assert_eq!(parse_flydigi_dock(&hex("5a a5 ef 08 01 00 39 01 00")), None, "no bars");
        assert_eq!(parse_flydigi_dock(&hex("5a a5 ef 08 01 00 39 01 07")), None);
        assert_eq!(parse_flydigi_dock(&hex("5a a5 ef 08 01 00 39 01")), None, "too short");
        assert_eq!(parse_flydigi_dock(&hex("5a a5 ef 08 01 00 39 01 01")), Some(DockFrame::Level(20)));
        assert_eq!(parse_flydigi_dock(&hex("5a a5 ef 08 01 00 39 01 05")), Some(DockFrame::Level(100)));
        let dock = device(0x37d7, 0x6001, &[(0xffa0, 1)]);
        assert_eq!(detected(&dock), Some("controllers"));
        assert_eq!(detected(&device(0x37d7, 0x6001, &[(1, 5)])), None);
    }

    #[test]
    fn the_dock_shows_the_last_level_while_the_controller_charges() {
        let mut dock = device(0x37d7, 0x6001, &[(0xffa0, 1)]);
        dock.id = "dock-research-1210".into();
        let mut fake = Fake::new(silent);
        fake.queued = vec![hex("5a a5 ef 08 01 00 39 01 03 00 32")];
        assert_eq!(read_controller(&mut fake, &dock), Ok(Reading::new(60, false)));
        let mut fake = Fake::new(silent);
        fake.pending = vec![hex("00 5a a5 ef 08 01 00 39 01 06 00 32")].into();
        assert_eq!(read_controller(&mut fake, &dock), Ok(Reading::new(60, true)));
        assert!(fake.writes.is_empty(), "nothing is sent to the dock");
        let mut fake = Fake::new(silent);
        fake.queued = vec![hex("5a a5 ef 08 01 00 39 00 06 00 32")];
        assert_eq!(read_controller(&mut fake, &dock), Err("controller is off".into()));
        // charging before any level was seen
        let mut fresh = dock.clone();
        fresh.id = "dock-research-1210-fresh".into();
        let mut fake = Fake::new(silent);
        fake.queued = vec![hex("5a a5 ef 08 01 00 39 01 06 00 32")];
        assert_eq!(read_controller(&mut fake, &fresh), Err("waiting for the controller level (it is charging on the dock)".into()));
        // diagnostics.js ASLEEP /^(not connected|waiting\b)/: the card waits, it isn't a failed read
        assert!(crate::diagnostics::is_expected_failure("waiting for the controller level (it is charging on the dock)", false));
    }

    #[test]
    fn without_a_request_the_newest_queued_answer_counts_even_the_controller_going_away() {
        let steam = device(0x28de, 0x1142, &[(0xff00, 1)]);
        let mut fake = Fake::new(silent);
        fake.queued = vec![steam_status(4, 0, 60), steam_status(3, 1, 0), vec![0x02; 64]];
        assert_eq!(read_controller(&mut fake, &steam), Err("controller is off".into()));
        assert_eq!(fake.reads, 0);
        let mut fake = Fake::new(silent);
        fake.queued = vec![steam_status(3, 1, 0), steam_status(4, 0, 60), steam_status(4, 0, 0)];
        assert_eq!(read_controller(&mut fake, &steam), Ok(Reading::level(60)));
        assert!(fake.writes.is_empty());
    }

    #[test]
    fn without_a_request_the_stream_is_read_until_an_answer_comes() {
        let pad = device(0x2dc8, 0x6012, &[(1, 5)]);
        let mut fake = Fake::new(silent);
        let mut report = vec![0u8; 34];
        report[0] = 0x03;
        report[14] = 57;
        fake.pending = VecDeque::from(vec![vec![0x03; 10], report]);
        assert_eq!(read_controller(&mut fake, &pad), Ok(Reading::new(57, false)));
        assert_eq!(fake.reads, 2);
        assert!(fake.writes.is_empty(), "the pad is only listened to");

        let steam = device(0x28de, 0x1142, &[(0xff00, 1)]);
        let mut fake = Fake::new(silent);
        fake.pending = VecDeque::from(vec![steam_status(3, 1, 0)]);
        assert_eq!(read_controller(&mut fake, &steam), Err("controller is off".into()));
    }

    #[test]
    fn with_a_request_queued_answers_are_stale_and_the_shield_is_asked_in_one_report() {
        fn answer(request: &[u8]) -> Option<Vec<u8>> {
            (request.len() == 3 && request[..2] == [0x04, 0x07]).then(|| vec![0x03, 0x07, request[2], 0, 0, 2])
        }
        let shield = device(0x0955, 0x7214, &[(1, 5)]);
        let mut fake = Fake::new(answer);
        fake.queued = vec![vec![0x03, 0x07, 1, 0, 0, 5]];
        assert_eq!(read_controller(&mut fake, &shield), Ok(Reading::level(40)));
        assert_eq!(fake.writes[0][..2], [0x04, 0x07]);
        assert!(fake.writes[1..].iter().all(|w| w[..2] == [0x04, 0x3a]), "then the charger, which stays unknown here");
    }

    // test/states-1223-brands.test.js 'NVIDIA SHIELD: the percentage at byte 14, charging from command 3A'
    #[test]
    fn the_shield_gives_its_percentage_and_says_when_it_charges() {
        fn answer(request: &[u8]) -> Option<Vec<u8>> {
            let mut f = vec![0u8; 33];
            match request[1] {
                0x07 => {
                    f[..5].copy_from_slice(&[0x03, 0x07, 0x01, 0xb8, 0x0b]);
                    f[14] = 12;
                }
                _ => f[..6].copy_from_slice(&[0x03, 0x3a, 0x01, 0x01, 0x02, 0x02]),
            }
            Some(f)
        }
        let battery = answer(&[0x04, 0x07, 1]).unwrap();
        assert_eq!(parse_shield(&battery, 0x7214), Some(Reading::level(12)));
        assert_eq!(parse_shield(&[0x03, 0x07, 0x01, 0, 0, 3], 0x7210), Some(Reading::level(60)));
        assert_eq!(parse_shield_charger(&[0x03, 0x3a, 0x01, 0x01, 0x02, 0x02]), Some(true));
        assert_eq!(parse_shield_charger(&[0x03, 0x3a, 0x01, 0x00, 0x00, 0x01]), Some(false));
        assert_eq!(parse_shield_charger(&battery), None);
        assert_eq!(read_controller(&mut Fake::new(answer), &device(0x0955, 0x7214, &[(1, 5)])), Ok(Reading::new(12, true)));
    }

    /// A puck: only the collection `live` ever sends anything, and `broken` can't be read.
    struct Puck {
        live: &'static str,
        broken: &'static str,
    }

    impl Port for Puck {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(Vec::new())
        }
        fn read(&mut self, path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            let path = path.to_str().unwrap();
            if path == self.broken {
                return Err("could not read from HID device".into());
            }
            Ok(if path == self.live { vec![0x43, 0x01, 0x5f] } else { Vec::new() })
        }
        fn write(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<usize> {
            panic!("the puck is only listened to")
        }
    }

    // test/states-1223-brands.test.js 'Steam Controller 2026 puck: found on whichever of its four slots the controller is'
    #[test]
    fn the_steam_puck_is_heard_on_all_four_slots() {
        let puck = device(0x28de, 0x1304, &[(0xff00, 2), (0xff00, 1), (0xff00, 1), (0xff00, 1), (0xff00, 1)]);
        assert_eq!(detected(&puck), Some("controllers"));
        for live in ["p1", "p2", "p3", "p4"] {
            let mut port = Puck { live, broken: if live == "p1" { "p2" } else { "p1" } };
            assert_eq!(read_controller(&mut port, &puck), Ok(Reading::new(95, false)), "{live}");
        }
        // not the contacts collection, and in the order of the interfaces
        let mut numbered = puck.clone();
        for (c, interface) in numbered.channels.iter_mut().zip([6, 4, 3, 5, 2]) {
            c.interface = interface;
        }
        let order: Vec<i32> = puck_slots(&numbered).iter().map(|c| c.interface).collect();
        assert_eq!(order, [2, 3, 4, 5]);
    }

    #[test]
    fn eightbitdo_310b_asks_for_the_battery_only_for_an_ultimate_2_on_its_dongle() {
        fn behind(kind: u16) -> Vec<u8> {
            let mut f = vec![0u8; 64];
            f[..6].copy_from_slice(&[0x02, 0x04, 0x00, 0x00, 0x00, 0x01]);
            f[22] = kind as u8;
            f[23] = (kind >> 8) as u8;
            f
        }
        fn battery() -> Vec<u8> {
            let mut f = vec![0u8; 64];
            f[..6].copy_from_slice(&[0x02, 0x04, 0x00, 0x00, 0x21, 0x01]);
            f[18] = 0x80 | 35;
            f
        }
        fn ultimate2(request: &[u8]) -> Option<Vec<u8>> {
            match request {
                [0x81, 0x04, 0x00, 0x01] => Some(behind(0x6013)),
                [0x81, 0x04, 0x21, 0x01, 0x00, 0x00, 0x06] => Some(battery()),
                _ => None,
            }
        }
        fn pro3(request: &[u8]) -> Option<Vec<u8>> {
            match request {
                [0x81, 0x04, 0x00, 0x01] => Some(behind(0x6009)),
                [0x81, 0x04, 0x21, 0x01, 0x00, 0x00, 0x06] => Some(battery()),
                _ => None,
            }
        }
        let xinput = device(0x2dc8, 0x310b, &[(1, 5), (0xff7a, 1)]);
        let mut fake = Fake::new(ultimate2);
        assert_eq!(read_controller(&mut fake, &xinput), Ok(Reading::new(35, true)));
        assert_eq!(fake.writes, vec![DEVICE_TYPE_REQUEST.to_vec(), ULTIMATE2_REQUEST.to_vec()]);

        let mut fake = Fake::new(pro3);
        assert_eq!(read_controller(&mut fake, &xinput), Err("controller is not answering".into()));
        assert_eq!(fake.writes, vec![DEVICE_TYPE_REQUEST.to_vec()], "a Pro 3 is never sent the battery request");
    }

    #[test]
    fn flydigi_alternates_padctls_request_and_sdls_until_the_time_is_up() {
        let flydigi = device(0x37d7, 0x2501, &[(1, 5), (0xffa0, 1)]);
        let mut fake = Fake::new(silent);
        fake.queued = vec![flydigi_reply(0x04, &[0x03])]; // stale: it answered an older request
        let started = Instant::now();
        assert_eq!(read_controller(&mut fake, &flydigi), Err("controller is not answering".into()));
        assert!(started.elapsed() >= Duration::from_millis(1500));
        let [padctl, sdl] = flydigi_request(0x2501);
        // Asked at 0, 500 and 1000 ms (fewer only if this machine stalls).
        assert!((2..=3).contains(&fake.writes.len()), "{:?}", fake.writes);
        for (i, w) in fake.writes.iter().enumerate() {
            assert_eq!(w[..], if i % 2 == 0 { padctl } else { sdl });
        }
    }

    #[test]
    fn other_makers_gamepads_are_left_to_their_own_drivers() {
        // The DualSense on this PC's USB (one gamepad collection, interface 3) is PlayStation's.
        let dualsense = device(0x054c, 0x0ce6, &[(1, 5)]);
        assert!(!Controllers.matches(&dualsense));
        assert!(!super::super::nintendo::Nintendo.matches(&dualsense));
        assert_eq!(detected(&dualsense), Some("playstation"));
        // A Switch Pro Controller is Nintendo's, not this driver's.
        let pro = device(0x057e, 0x2009, &[(1, 5)]);
        assert!(!Controllers.matches(&pro));
        assert_eq!(detected(&pro), Some("nintendo"));
    }

    #[test]
    fn a_device_that_is_not_a_controller_has_no_channel() {
        let mut fake = Fake::new(silent);
        assert_eq!(
            read_controller(&mut fake, &device(0x046d, 0xc548, &[(1, 5)])),
            Err("no controller channel".into())
        );
    }
}
