//! One Logitech Lightspeed receiver can hold several devices (a keyboard and a mouse); ported from
//! src/main/hid/drivers/lightspeed.js. The receiver is one USB device, so the catalog sees it once;
//! here it is split into one logical device per paired device, so each gets its own card. The
//! receiver itself answers for its pairings (HID++ 1.0 register 0xB5) even while the devices sleep.
//!
//! A child's id is the receiver's id plus the device's wireless PID, never the slot, so a device
//! that is paired again into another slot keeps its card.
//!
//! The JS ran each scan under a per-receiver lock (`serialize`, which hidpp.js shared), so a
//! listing and a battery read on the same receiver never threw away each other's replies. Here
//! everything runs one call at a time on the thread that owns the [`Hid`], so no lock is needed.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::{Channel, Hid, LogicalDevice, Receiver, Res};

const LOGITECH: u16 = 0x046d;
/// c548 is the Bolt receiver (issue #569: MX Keys S and MX Master 3S on one Bolt showed as one card).
/// Bolt keeps its pairings at other 0xB5 sub-addresses (Solaar, BoltReceiver): 0x50+slot `<sub> <kind in
/// the low nibble> <wpid lo> <wpid hi> <serial ..>`, and the name at 0x60+slot, asked with 01: `<sub> 01
/// <length> <ASCII...>`. Bolt is not confirmed on hardware yet. (upgrade-electron 778b37d)
pub const BOLT: u16 = 0xc548;
/// Receivers split into one card per paired device (the G913 TKL / G502 X receiver, #210; Bolt). c54d (PRO X
/// SUPERLIGHT 2, 2 DEX, 2c) and c545 (G915 TKL) hold two devices each (Solaar's receiver dumps).
pub const RECEIVER_PIDS: [u16; 4] = [0xc547, 0xc54d, 0xc545, BOLT];
/// Lightspeed receivers that hold one device (Linux's hid-logitech-dj lists c539 and c53f as its
/// gaming receivers). They aren't split: the receiver's card is that one device, so it can ask the
/// device which unit it is (see hidpp identify), and its cable card joins it (issue #243, G903).
/// c543: the G PRO 2 LIGHTSPEED's receiver (Linux hid-logitech-dj, #489; upgrade-electron 5b32f6e);
/// c541 the G915's, c53d the G613's (Solaar).
pub const SINGLE_RECEIVER_PIDS: [u16; 5] = [0xc539, 0xc53f, 0xc543, 0xc541, 0xc53d];

/// lightspeed.js `isSingleReceiver`.
pub fn is_single_receiver(device: &LogicalDevice) -> bool {
    device.vendor_id == LOGITECH && SINGLE_RECEIVER_PIDS.contains(&device.product_id)
}

/// The name for a device whose receiver gave none, by its pairing kind.
fn kind_name(kind: u8) -> Option<&'static str> {
    match kind {
        1 => Some("Logitech keyboard"),
        2 => Some("Logitech mouse"),
        _ => None,
    }
}

/// lightspeed.js `DEVICE_TYPES`: the icon type by pairing kind (a short name like "G913 TKL"
/// can't tell); nothing for other kinds.
fn device_type(kind: u8) -> Option<&'static str> {
    match kind {
        1 => Some("keyboard"),
        2 => Some("mouse"),
        _ => None,
    }
}

fn channel_of(device: &LogicalDevice, usage: u16) -> Option<&Channel> {
    device.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == usage)
}

/// A known Lightspeed receiver with both HID++ collections (short 0xFF00/0x01, long 0xFF00/0x02).
pub fn is_target(device: &LogicalDevice) -> bool {
    device.vendor_id == LOGITECH
        && RECEIVER_PIDS.contains(&device.product_id)
        && channel_of(device, 0x01).is_some()
        && channel_of(device, 0x02).is_some()
}

/// The c547 reports no USB serial number (Solaar shows HID_UNIQ empty), so the catalog puts two of
/// them under one id (issue #487: a G515 on its own receiver next to a PRO X's) and only the first
/// was asked. Windows names each collection ...&MI_02&Col01#8&<hash>&0&0000#{guid}; the collections
/// of one receiver's HID++ interface share 8&<hash>&0. Only a device holding more than one HID++
/// long channel is split this way, each part keeping only its own receiver's collections; one
/// receiver stays as it was. (upgrade-electron eb883fd)
static WINDOWS_COLLECTION: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)&col[0-9a-f]+#([^#]+)&[0-9a-f]{4}#").expect("valid pattern"));

fn interface_of(path: &CStr) -> String {
    let path = path.to_string_lossy();
    WINDOWS_COLLECTION.captures(&path).map(|m| m[1].to_lowercase()).unwrap_or_default()
}

/// JS `receiversOf(device)`: each receiver behind this catalog device, with its cache key (the
/// device id, or "<id>|<interface>" when split).
fn receivers_of(device: &LogicalDevice) -> Vec<(LogicalDevice, String)> {
    let whole = || vec![(device.clone(), device.id.clone())];
    let longs = device.channels.iter().filter(|c| c.usage_page == 0xff00 && c.usage == 0x02).count();
    if longs < 2 {
        return whole();
    }
    let mut groups: Vec<(String, Vec<Channel>)> = Vec::new(); // in the order first seen, as a JS Map
    for c in &device.channels {
        let k = interface_of(&c.path);
        match groups.iter_mut().find(|(g, _)| *g == k) {
            Some((_, list)) => list.push(c.clone()),
            None => groups.push((k, vec![c.clone()])),
        }
    }
    let parts: Vec<(LogicalDevice, String)> = groups
        .into_iter()
        .map(|(k, channels)| (LogicalDevice { channels, ..device.clone() }, format!("{}|{k}", device.id)))
        .filter(|(receiver, _)| is_target(receiver))
        .collect();
    if parts.is_empty() {
        whole()
    } else {
        parts
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pairing {
    pub wpid: u16,
    pub kind: u8,
}

/// Pairing info (0xB5 0x20+n): `<sub> <?> <?> <wpid hi> <wpid lo> <?> <?> <kind>`. `None` for an
/// empty slot (wireless PID 0). Missing bytes read as 0, as JS `undefined` does in `<<` and `|`.
pub fn parse_pairing(params: &[u8]) -> Option<Pairing> {
    let byte = |i: usize| params.get(i).copied().unwrap_or(0);
    let wpid = u16::from_be_bytes([byte(3), byte(4)]);
    if wpid == 0 {
        return None;
    }
    Some(Pairing { wpid, kind: byte(7) })
}

/// Device name (0xB5 0x40+n): `<sub> <length> <ASCII...>`. Each byte is one character, as JS
/// `String.fromCharCode` makes them.
pub fn parse_name(params: &[u8]) -> Option<String> {
    let length = usize::from(*params.get(1)?);
    if length == 0 || params.len() < 2 + length {
        return None;
    }
    Some(params[2..2 + length].iter().map(|&b| char::from(b)).collect())
}

/// Bolt pairing info (0xB5 0x50+n): `<sub> <kind in the low nibble> <wpid lo> <wpid hi> ..`.
pub fn parse_bolt_pairing(params: &[u8]) -> Option<Pairing> {
    if params.len() < 4 {
        return None;
    }
    let wpid = u16::from_le_bytes([params[2], params[3]]);
    (wpid != 0).then_some(Pairing { wpid, kind: params[1] & 0x0f })
}

/// Bolt device name (0xB5 0x60+n, asked with 01): `<sub> 01 <length> <ASCII...>`, at most 14
/// characters, trailing NULs dropped.
pub fn parse_bolt_name(params: &[u8]) -> Option<String> {
    let length = usize::from(params.get(2).copied().unwrap_or(0)).min(14);
    if length == 0 || params.len() < 3 + length {
        return None;
    }
    let name: String = params[3..3 + length].iter().map(|&b| char::from(b)).collect();
    let name = name.trim_end_matches('\0');
    (!name.is_empty()).then(|| name.to_string())
}

/// The registers of one kind of receiver: where its pairings and names sit (sub-address and first
/// parameter) and how to read them (lightspeed.js `UNIFYING_LAYOUT` / `BOLT_LAYOUT`).
struct Layout {
    pairing: fn(u8) -> (u8, u8),
    name: fn(u8) -> (u8, u8),
    parse_pairing: fn(&[u8]) -> Option<Pairing>,
    parse_name: fn(&[u8]) -> Option<String>,
}

const UNIFYING_LAYOUT: Layout =
    Layout { pairing: |slot| (PAIRING + slot - 1, 0), name: |slot| (NAME + slot - 1, 0), parse_pairing, parse_name };
const BOLT_LAYOUT: Layout = Layout {
    pairing: |slot| (0x50 + slot, 0),
    name: |slot| (0x60 + slot, 0x01),
    parse_pairing: parse_bolt_pairing,
    parse_name: parse_bolt_name,
};

fn layout_of(device: &LogicalDevice) -> &'static Layout {
    if device.product_id == BOLT {
        &BOLT_LAYOUT
    } else {
        &UNIFYING_LAYOUT
    }
}

/// A device found paired in a receiver slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub slot: u8,
    pub wpid: u16,
    /// 1 keyboard, 2 mouse; 0 when the receiver's answer stopped short of it (JS `undefined`).
    pub kind: u8,
    pub name: Option<String>,
}

/// The logical device for one paired device: the receiver's collections under its own id,
/// "<receiver id>:<wpid as 4 hex digits>", and the name the receiver gave it. Never `expanded`.
pub fn child_of(parent: &LogicalDevice, f: &Found) -> LogicalDevice {
    let product = match &f.name {
        Some(name) if !name.is_empty() => name.clone(),
        _ => kind_name(f.kind).unwrap_or("Logitech device").to_string(),
    };
    LogicalDevice {
        id: format!("{}:{:04x}", parent.id, f.wpid),
        product,
        receiver: Some(Receiver { slot: f.slot, wpid: f.wpid, kind: f.kind }),
        expanded: false,
        device_type: device_type(f.kind),
        ..parent.clone()
    }
}

const SLOTS: [u8; 6] = [1, 2, 3, 4, 5, 6];
const PAIRING: u8 = 0x20;
const NAME: u8 = 0x40;

struct Scan {
    answered: bool,
    devices: Vec<Found>,
    timed_out: Vec<u8>,
}

/// `ask(sub, p1)` -> params of register 0xB5 at that sub-address. `answered` says the receiver replied
/// for at least one slot. A slot that only timed out is listed in `timed_out`: it is most likely
/// empty, but a reply can also be lost (G HUB talks to the same receiver), so what it held before is
/// kept. Any other failure means the receiver could not be reached, and the whole scan counts as
/// unanswered.
fn scan_receiver(ask: &mut dyn FnMut(u8, u8) -> Res<Vec<u8>>, layout: &Layout) -> Scan {
    let mut answered = false;
    let mut devices = Vec::new();
    let mut timed_out = Vec::new();
    for slot in SLOTS {
        let (sub, p1) = (layout.pairing)(slot);
        let pairing = match ask(sub, p1) {
            Ok(params) => {
                answered = true;
                (layout.parse_pairing)(&params)
            }
            Err(e) => {
                if e.starts_with("register error") {
                    answered = true;
                } else if e.starts_with("timeout") {
                    timed_out.push(slot);
                } else {
                    return Scan { answered: false, devices: Vec::new(), timed_out: Vec::new() };
                }
                continue;
            }
        };
        let Some(pairing) = pairing else { continue };
        let (sub, p1) = (layout.name)(slot);
        let name = ask(sub, p1).ok().and_then(|params| (layout.parse_name)(&params));
        devices.push(Found { slot, wpid: pairing.wpid, kind: pairing.kind, name });
    }
    Scan { answered, devices, timed_out }
}

/// JS `cache`: receiver id (| interface when split) -> devices found on it, while it stays plugged in.
static CACHE: LazyLock<Mutex<HashMap<String, Vec<Found>>>> = LazyLock::new(Default::default);

/// How long a receiver that answered none of the questions isn't asked again: each one takes 0.4 s to
/// give up on, 2.4 s for its six places, at every new device list. A USB change or a manual Refresh
/// asks at once.
const SILENT_FOR: Duration = Duration::from_secs(10 * 60);

static SILENT: LazyLock<Mutex<Silent>> = LazyLock::new(Default::default);

/// Receivers (by their first collection's path) that said nothing the last time.
#[derive(Default, Clone)]
struct Silent {
    until: HashMap<CString, Instant>,
    /// Asked in this round, and whether anything came back.
    asked: HashMap<CString, bool>,
}

impl Silent {
    fn ask(&mut self, receiver: &LogicalDevice, fresh: bool, now: Instant, ask: impl FnOnce() -> Res<Vec<u8>>) -> Res<Vec<u8>> {
        let key = receiver.channels.first().map(|c| c.path.clone()).unwrap_or_default();
        if !fresh && self.until.get(&key).is_some_and(|until| now < *until) {
            return Err("timeout waiting for register reply".into());
        }
        let answer = ask();
        let heard = !matches!(&answer, Err(e) if e.starts_with("timeout"));
        *self.asked.entry(key).or_default() |= heard;
        answer
    }

    /// The round is over: who said nothing is left alone for a while.
    fn settle(&mut self, now: Instant) {
        for (key, heard) in self.asked.drain() {
            if heard {
                self.until.remove(&key);
            } else {
                self.until.insert(key, now + SILENT_FOR);
            }
        }
    }
}

// HID++ 1.0 long register read of 0xB5: sent as a short report, answered as a long one. The
// receiver's error answer is short, and Windows hands short and long reports to separate
// collections, so both are read.
const SHORT: u8 = 0x10;
const LONG: u8 = 0x11;
const RECEIVER_INDEX: u8 = 0xff;
const GET_LONG_REGISTER: u8 = 0x83;
const PAIRING_REGISTER: u8 = 0xb5;
const ERROR: u8 = 0x8f;
const REPLY_MS: u64 = 400;
const READ_SLICE_MS: i32 = 50;

/// The short report asking for register 0xB5 at `sub`, with the first parameter `p1` (Bolt names: 01).
pub fn request(sub: u8, p1: u8) -> [u8; 7] {
    [SHORT, RECEIVER_INDEX, GET_LONG_REGISTER, PAIRING_REGISTER, sub, p1, 0x00]
}

/// The params of the receiver's answer to this sub-address (from the sub byte on), `Ok(None)` for
/// any other frame, or "register error <code>" for its error answer.
pub fn reply_to(frame: &[u8], sub: u8) -> Res<Option<Vec<u8>>> {
    if frame.len() < 6 || frame[1] != RECEIVER_INDEX {
        return Ok(None);
    }
    if frame[0] == SHORT && frame[2] == ERROR && frame[3] == GET_LONG_REGISTER && frame[4] == PAIRING_REGISTER {
        return Err(format!("register error {}", frame[5]));
    }
    if frame[0] != LONG || frame[2] != GET_LONG_REGISTER || frame[3] != PAIRING_REGISTER || frame[4] != sub {
        return Ok(None);
    }
    Ok(Some(frame[4..].to_vec()))
}

/// JS `realAsk(parent)(sub, p1)`: write the request on the short collection, then read both
/// collections in turn, 50 ms each, until the answer comes or 400 ms pass.
fn real_ask(hid: &mut Hid, parent: &LogicalDevice, sub: u8, p1: u8) -> Res<Vec<u8>> {
    let (Some(short), Some(long)) = (channel_of(parent, 0x01), channel_of(parent, 0x02)) else {
        return Err("no command channel".into()); // is_target saw both
    };
    let ends = [short.path.as_c_str(), long.path.as_c_str()];
    for path in ends {
        hid.acquire(path)?;
    }
    for path in ends {
        hid.read_queued(path)?; // a late reply to an old request is stale
    }
    hid.write(ends[0], &request(sub, p1))?;
    let deadline = Instant::now() + Duration::from_millis(REPLY_MS);
    while Instant::now() < deadline {
        for path in ends {
            let frame = hid.read(path, READ_SLICE_MS)?;
            if frame.is_empty() {
                continue;
            }
            if let Some(params) = reply_to(&frame, sub)? {
                return Ok(params);
            }
        }
    }
    Err("timeout waiting for register reply".into())
}

/// lightspeed.js `expandReceivers(devices, { fresh })`: split each Lightspeed receiver into one
/// logical device per paired device (children get `receiver: Some(..)`, the parent `expanded`).
/// Called by the poller after `Hid::list()`. A receiver is asked for its pairings when it is new;
/// `fresh` asks every receiver again instead of using what it said last.
pub fn expand_receivers(hid: &mut Hid, devices: Vec<LogicalDevice>, fresh: bool) -> Vec<LogicalDevice> {
    // Not locked while the receivers are asked: one that never answers would keep it (reader.rs).
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let mut silent = SILENT.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let out = expand(&mut cache, devices, fresh, &mut |parent, sub, p1| silent.ask(parent, fresh, Instant::now(), || real_ask(hid, parent, sub, p1)));
    silent.settle(Instant::now());
    *CACHE.lock().unwrap_or_else(PoisonError::into_inner) = cache;
    *SILENT.lock().unwrap_or_else(PoisonError::into_inner) = silent;
    out
}

/// [`expand_receivers`] with what the receivers said last, asking none of them.
pub fn expand_known_receivers(devices: Vec<LogicalDevice>) -> Vec<LogicalDevice> {
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    expand(&mut cache, devices, false, &mut |_, _, _| Err("not asked".into()))
}

/// The register read: (receiver, sub-address, first parameter) -> the answer's params.
type AskFn<'a> = dyn FnMut(&LogicalDevice, u8, u8) -> Res<Vec<u8>> + 'a;

/// `expand_receivers` with the cache and the register read passed in (the JS `ask` option).
fn expand(
    cache: &mut HashMap<String, Vec<Found>>,
    devices: Vec<LogicalDevice>,
    fresh: bool,
    ask: &mut AskFn<'_>,
) -> Vec<LogicalDevice> {
    // unplugged receivers are forgotten
    let present: HashSet<String> =
        devices.iter().filter(|d| is_target(d)).flat_map(|d| receivers_of(d).into_iter().map(|(_, key)| key)).collect();
    cache.retain(|key, _| present.contains(key));
    let mut out = Vec::new();
    for device in devices {
        if !is_target(&device) {
            out.push(device);
            continue;
        }
        let mut children: Vec<LogicalDevice> = Vec::new();
        for (receiver, key) in receivers_of(&device) {
            if fresh || !cache.contains_key(&key) {
                // The JS caught a failed scan as unanswered; scan_receiver itself never fails.
                let scan = scan_receiver(&mut |sub, p1| ask(&receiver, sub, p1), layout_of(&receiver));
                if scan.answered {
                    let kept: Vec<Found> = cache
                        .get(&key)
                        .map(|before| {
                            before
                                .iter()
                                .filter(|d| scan.timed_out.contains(&d.slot) && !scan.devices.iter().any(|f| f.wpid == d.wpid))
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut found = scan.devices;
                    found.extend(kept);
                    found.sort_by_key(|f| f.slot);
                    if found.is_empty() {
                        cache.remove(&key);
                    } else {
                        cache.insert(key.clone(), found);
                    }
                }
            }
            for f in cache.get(&key).into_iter().flatten() {
                let child = child_of(&receiver, f); // receiver.id is the device's id: child ids don't change
                if !children.iter().any(|c| c.id == child.id) {
                    children.push(child); // the same model on two receivers: the first wins
                }
            }
        }
        if children.is_empty() {
            out.push(device);
        } else {
            out.push(LogicalDevice { expanded: true, ..device });
            out.extend(children);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    // Byte fixtures are what the G913 TKL / G502 X receiver (046d:c547) sent while investigating
    // #210 (test/lightspeed.test.js). Not ported from there: the identity.js checks (merges and the
    // receiver card's move, which arrive with the poller) and the `serialize` lock test (no lock here).
    use std::cell::RefCell;

    use super::*;
    use crate::device::test_device;

    fn hex(text: &str) -> Vec<u8> {
        text.split(' ').map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    fn named(sub: u8, name: &str) -> Vec<u8> {
        [&[sub, name.len() as u8][..], name.as_bytes()].concat()
    }

    #[test]
    fn pairing_info_gives_the_wireless_pid_and_kind() {
        assert_eq!(parse_pairing(&hex("20 07 08 40 8e 11 00 01 b3")), Some(Pairing { wpid: 0x408e, kind: 1 }));
        assert_eq!(parse_pairing(&hex("21 08 08 40 9f 11 00 02 b1")), Some(Pairing { wpid: 0x409f, kind: 2 }));
        assert_eq!(parse_pairing(&hex("22 00 00 00 00 00 00 00")), None);
        // Cut short: what is missing reads as 0.
        assert_eq!(parse_pairing(&hex("20 07 08 40 8e")), Some(Pairing { wpid: 0x408e, kind: 0 }));
        assert_eq!(parse_pairing(&hex("20 07 08 40")), Some(Pairing { wpid: 0x4000, kind: 0 }));
        assert_eq!(parse_pairing(&[]), None);
    }

    #[test]
    fn device_name_is_a_length_then_ascii() {
        assert_eq!(parse_name(&named(0x40, "G913 TKL")).as_deref(), Some("G913 TKL"));
        assert_eq!(parse_name(&[0x41, 0]), None);
        // what the receiver actually answered for slots 1 and 2 (after 11 ff 83 b5)
        assert_eq!(parse_name(&hex("40 08 47 39 31 33 20 54 4b 4c 00 00 00 00 00 00")).as_deref(), Some("G913 TKL"));
        assert_eq!(parse_name(&hex("41 09 47 35 30 32 20 58 20 4c 53 00 00 00 00 00")).as_deref(), Some("G502 X LS"));
        // a length past the end of the answer, or no length at all
        assert_eq!(parse_name(&hex("41 20 47 35 30")), None);
        assert_eq!(parse_name(&[0x41]), None);
        // bytes above 0x7f are Latin-1 characters, as String.fromCharCode makes them
        assert_eq!(parse_name(&[0x40, 2, 0x47, 0xe9]).as_deref(), Some("G\u{e9}"));
    }

    // test/lightspeed 'a child carries the device type from the pairing info'
    #[test]
    fn a_child_carries_the_device_type_from_the_pairing_info() {
        let parent = receiver();
        let child = |slot, wpid, kind, name: Option<&str>| child_of(&parent, &Found { slot, wpid, kind, name: name.map(String::from) });
        assert_eq!(child(1, 0x408e, 1, Some("G913 TKL")).device_type, Some("keyboard"));
        assert_eq!(child(2, 0x409f, 2, Some("G502 X LS")).device_type, Some("mouse"));
        assert_eq!(child(3, 0x4001, 4, None).device_type, None);
    }

    fn receiver() -> LogicalDevice {
        LogicalDevice {
            id: "1133:50503:ABC".into(),
            serial: "ABC".into(),
            manufacturer: "Logitech".into(),
            ..test_device(LOGITECH, 0xc547, "USB Receiver", &[(0xff00, 0x01), (0xff00, 0x02)])
        }
    }

    #[test]
    fn a_child_keeps_its_id_across_slots_and_takes_the_receivers_short_name() {
        let parent = LogicalDevice { channels: Vec::new(), ..receiver() };
        let found = |slot, wpid, kind, name: Option<&str>| Found { slot, wpid, kind, name: name.map(String::from) };
        let a = child_of(&parent, &found(1, 0x408e, 1, Some("G913 TKL")));
        let b = child_of(&parent, &found(2, 0x408e, 1, Some("G913 TKL")));
        assert_eq!(a.id, "1133:50503:ABC:408e");
        assert_eq!(a.id, b.id);
        assert_eq!(a.product, "G913 TKL");
        assert_eq!(a.receiver, Some(Receiver { slot: 1, wpid: 0x408e, kind: 1 }));
        assert!(!a.expanded);
        assert_eq!((a.vendor_id, a.product_id, a.serial.as_str()), (LOGITECH, 0xc547, "ABC"));
        assert_eq!(child_of(&parent, &found(2, 0x409f, 2, None)).product, "Logitech mouse");
        assert_eq!(child_of(&parent, &found(2, 0x409f, 1, None)).product, "Logitech keyboard");
        assert_eq!(child_of(&parent, &found(3, 0x40a0, 0, None)).product, "Logitech device");
        assert_eq!(child_of(&parent, &found(3, 0x00a0, 7, None)).id, "1133:50503:ABC:00a0");
        // an expanded parent's children are not expanded
        let expanded = LogicalDevice { expanded: true, ..parent };
        assert!(!child_of(&expanded, &found(1, 0x408e, 1, None)).expanded);
    }

    #[test]
    fn only_the_c547_and_bolt_c548_receivers_with_both_hidpp_collections_are_targets() {
        let ch = [(0xff00, 1), (0xff00, 2)];
        assert!(is_target(&test_device(LOGITECH, 0xc547, "", &ch)));
        assert!(is_target(&test_device(LOGITECH, 0xc548, "", &ch)));
        assert!(!is_target(&test_device(LOGITECH, 0xc52b, "", &ch)));
        assert!(!is_target(&test_device(LOGITECH, 0xc547, "", &ch[1..])));
        assert!(!is_target(&test_device(0x1234, 0xc547, "", &ch)));
    }

    // ---- expanding a receiver into its devices ----

    struct Paired {
        pairing: Vec<u8>,
        name: Vec<u8>,
    }

    fn keyboard() -> Paired {
        Paired { pairing: hex("20 07 08 40 8e 11 00 01 b3"), name: named(0x40, "G913 TKL") }
    }

    fn mouse() -> Paired {
        Paired { pairing: hex("21 08 08 40 9f 11 00 02 b1"), name: named(0x41, "G502 X LS") }
    }

    type Ask<'a> = Box<dyn FnMut(&LogicalDevice, u8, u8) -> Res<Vec<u8>> + 'a>;

    /// Answers per sub-address; anything not listed is an empty slot (the receiver's 0x8F error).
    fn answering<'a>(slots: &[Option<Paired>], calls: &'a RefCell<Vec<u8>>) -> Ask<'a> {
        let mut table: HashMap<u8, Vec<u8>> = HashMap::new();
        for (i, dev) in slots.iter().enumerate() {
            if let Some(dev) = dev {
                let i = i as u8;
                table.insert(0x20 + i, [&[0x20 + i][..], &dev.pairing[1..]].concat());
                table.insert(0x40 + i, [&[0x40 + i][..], &dev.name[1..]].concat());
            }
        }
        Box::new(move |_, sub, _| {
            calls.borrow_mut().push(sub);
            table.get(&sub).cloned().ok_or_else(|| "register error 9".to_string())
        })
    }

    fn failing<'a>(message: &'a str, calls: &'a RefCell<Vec<u8>>) -> Ask<'a> {
        Box::new(move |_, sub, _| {
            calls.borrow_mut().push(sub);
            Err(message.to_string())
        })
    }

    fn failing_at<'a>(mut answers: Ask<'a>, bad_sub: u8, message: &'a str) -> Ask<'a> {
        Box::new(move |d, sub, p1| if sub == bad_sub { Err(message.to_string()) } else { answers(d, sub, p1) })
    }

    fn ids(list: &[LogicalDevice]) -> Vec<&str> {
        list.iter().map(|d| d.id.as_str()).collect()
    }

    const ALL: [&str; 3] = ["1133:50503:ABC", "1133:50503:ABC:408e", "1133:50503:ABC:409f"];

    // test/lightspeed.test.js 'two c547 receivers without a serial (one id): each is asked for its
    // own devices (#487)'
    #[test]
    fn two_c547_receivers_without_a_serial_are_each_asked_for_their_own_devices() {
        let p = |hash: &str, col: u8, n: u8| {
            format!(r"\\?\HID#VID_046D&PID_C547&MI_02&Col0{col}#8&{hash}&0&000{n}#{{4d1e55b2-f16f-11cf-88cb-001111000030}}")
        };
        let ch = |path: String, usage| Channel { path: std::ffi::CString::new(path).unwrap(), usage_page: 0xff00, usage, interface: -1 };
        let both = LogicalDevice {
            id: "1133:50503:".into(),
            manufacturer: "Logitech".into(),
            channels: vec![ch(p("aaaa", 1, 0), 1), ch(p("aaaa", 2, 1), 2), ch(p("bbbb", 1, 0), 1), ch(p("bbbb", 2, 1), 2)],
            ..test_device(LOGITECH, 0xc547, "USB Receiver", &[])
        };
        let prox = Paired { pairing: hex("20 07 08 40 93 11 00 02 b1"), name: named(0x40, "PRO X") };
        let g515 = Paired { pairing: hex("20 07 08 40 b4 11 00 01 b1"), name: named(0x40, "G515 LS TKL") };
        let calls = RefCell::new(Vec::new());
        let (mut on_a, mut on_b) = (answering(&[Some(prox)], &calls), answering(&[Some(g515)], &calls));
        let asked = RefCell::new(0usize); // scans: each starts at slot 1's pairing
        let mut ask = |r: &LogicalDevice, sub: u8, p1: u8| {
            if sub == PAIRING {
                *asked.borrow_mut() += 1;
            }
            if r.channels[0].path.to_string_lossy().contains("aaaa") {
                on_a(r, sub, p1)
            } else {
                on_b(r, sub, p1)
            }
        };
        let mut cache = HashMap::new();
        let out = expand(&mut cache, vec![both.clone()], false, &mut ask);
        assert_eq!(ids(&out), ["1133:50503:", "1133:50503::4093", "1133:50503::40b4"]);
        assert_eq!(out[1..].iter().map(|d| d.product.as_str()).collect::<Vec<_>>(), ["PRO X", "G515 LS TKL"]);
        assert!(out[1].channels.iter().all(|c| c.path.to_string_lossy().contains("aaaa")));
        assert!(out[2].channels.iter().all(|c| c.path.to_string_lossy().contains("bbbb")));
        assert_eq!(*asked.borrow(), 2);
        // the G515's receiver unplugged: its card goes, the PRO X stays
        let one = LogicalDevice { channels: both.channels[..2].to_vec(), ..both.clone() };
        let again = expand(&mut cache, vec![one.clone()], false, &mut ask);
        assert_eq!(ids(&again), ["1133:50503:", "1133:50503::4093"]);
        assert_eq!(*asked.borrow(), 3); // one receiver alone is keyed by its id, as before: asked once more
        let third = expand(&mut cache, vec![one], false, &mut ask);
        assert_eq!(ids(&third), ["1133:50503:", "1133:50503::4093"]);
        assert_eq!(*asked.borrow(), 3);
        assert_eq!(interface_of(&std::ffi::CString::new(p("AbCd", 2, 1)).unwrap()), "8&abcd&0");
    }

    // test/lightspeed.test.js 'a mouse on a c54d receiver and on its own cable becomes one card (#619)': its unit id,
    // asked in its slot, is the one the cable gives. The wireless PID is made up.
    #[test]
    fn a_mouse_on_a_c54d_receiver_and_on_its_own_cable_becomes_one_card() {
        use crate::identity::{identity_of_card, plan_merges, plan_receiver_moves};
        let receiver = LogicalDevice { id: "1133:50509:365E39523036".into(), product_id: 0xc54d, serial: "365E39523036".into(), ..receiver() };
        let calls = RefCell::new(Vec::new());
        let superstrike = Paired { pairing: hex("20 07 08 40 b1 11 00 02 b3"), name: named(0x40, "PRO X2 SUPE") };
        let live = expand(&mut HashMap::new(), vec![receiver.clone()], false, &mut answering(&[Some(superstrike)], &calls));
        let child = "1133:50509:365E39523036:40b1";
        assert_eq!(ids(&live), [receiver.id.as_str(), child]);

        let card = |id: &str, product: &str, identity: Option<String>| {
            let mut c = crate::card::Card::new(id);
            c.driver_id = Some("hidpp".into());
            c.product = Some(product.into());
            c.identity = identity;
            c
        };
        let cable = "1133:49320:49A0F6C0";
        let cards = [card(&receiver.id, "USB Receiver", Some("mac:365e39523036".into())), card(cable, "PRO X2 SUPERSTRIKE", None)];
        let moves = plan_receiver_moves(&cards, &live);
        assert_eq!(moves.iter().map(|(from, to)| (from.as_str(), to.id.as_str())).collect::<Vec<_>>(), [(receiver.id.as_str(), child)]);

        assert_eq!(identity_of_card(&card(child, "PRO X2 SUPE", None)), None, "the receiver's serial doesn't stand for the mouse");
        let identity = crate::drivers::hidpp::identity_from_info(&hex("03 49 a0 f6 c0 00 06 40 b1 c0 a8 00 00 01"));
        assert!(identity.is_some());
        let plans = plan_merges(&[card(child, "PRO X2 SUPE", identity.clone()), card(cable, "PRO X2 SUPERSTRIKE", identity)]);
        assert_eq!(plans.len(), 1);
        let mut merged = plans[0].1.clone();
        merged.push(plans[0].0.clone());
        merged.sort();
        assert_eq!(merged, [cable, child]);
    }

    #[test]
    fn a_receiver_lists_one_child_per_paired_device_after_the_receiver_itself() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        let out = expand(&mut cache, vec![receiver()], false, &mut answering(&[Some(keyboard()), Some(mouse())], &calls));
        assert_eq!(ids(&out), ALL);
        assert!(out[0].expanded);
        assert_eq!(out[0], LogicalDevice { expanded: true, ..receiver() });
        assert_eq!(out[1..].iter().map(|d| d.receiver.unwrap().slot).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(out[1..].iter().map(|d| d.product.as_str()).collect::<Vec<_>>(), ["G913 TKL", "G502 X LS"]);
        assert!(!out[1].expanded);
        assert_eq!(out[1].channels, receiver().channels);
        // pairing and name for slots 1 and 2, then the pairings of the empty slots
        assert_eq!(*calls.borrow(), [0x20, 0x40, 0x21, 0x41, 0x22, 0x23, 0x24, 0x25]);
    }

    #[test]
    fn non_target_devices_are_never_asked() {
        let calls = RefCell::new(Vec::new());
        let unifying = LogicalDevice { id: "1133:50475:B".into(), product_id: 0xc52b, ..receiver() };
        let other = LogicalDevice { id: "4660:1:C".into(), vendor_id: 0x1234, ..receiver() };
        let devices = vec![unifying, other];
        let out = expand(&mut HashMap::new(), devices.clone(), false, &mut answering(&[Some(keyboard())], &calls));
        assert!(calls.borrow().is_empty());
        assert_eq!(out, devices);
    }

    // test/check-1219 'Bolt receiver c548 (#569): one card per paired device, Bolt pairing 0x50+slot and name
    // 0x60+slot with 01'
    #[test]
    fn bolt_receiver_splits_into_one_card_per_paired_device() {
        let bolt = LogicalDevice { id: "1133:50504:".into(), product_id: BOLT, ..receiver() };
        assert!(is_target(&bolt));
        let mut regs: HashMap<u8, Vec<u8>> = HashMap::new();
        regs.insert(0x51, vec![0x51, 0x01, 0x6b, 0xb3, 0x11, 0x22, 0x33, 0x44]); // keyboard, wpid b36b
        regs.insert(0x52, vec![0x52, 0x02, 0x82, 0xb0, 0x55, 0x66, 0x77, 0x88]); // mouse, wpid b082
        regs.insert(0x61, [&[0x61, 0x01, 0x0a][..], b"MX Keys S\0\0"].concat());
        regs.insert(0x62, [&[0x62, 0x01, 0x0e][..], b"MX Master 3S\0\0\0"].concat());
        let asked = RefCell::new(Vec::new());
        let mut ask = |_: &LogicalDevice, sub: u8, p1: u8| {
            asked.borrow_mut().push((sub, p1));
            regs.get(&sub).cloned().ok_or_else(|| "register error 2".to_string())
        };
        let out = expand(&mut HashMap::new(), vec![bolt], false, &mut ask);
        let kids: Vec<(String, String, u8, Option<&str>)> = out
            .iter()
            .filter_map(|d| d.receiver.map(|r| (d.id.clone(), d.product.clone(), r.slot, d.device_type)))
            .collect();
        assert_eq!(
            kids,
            [
                ("1133:50504::b36b".to_string(), "MX Keys S".to_string(), 1, Some("keyboard")),
                ("1133:50504::b082".to_string(), "MX Master 3S".to_string(), 2, Some("mouse"))
            ]
        );
        assert!(asked.borrow().contains(&(0x61, 0x01)));
        assert!(!asked.borrow().iter().any(|&(s, _)| (0x20..0x30).contains(&s)), "no Unifying sub-addresses on Bolt");
        assert_eq!(request(0x61, 0x01), [0x10, 0xff, 0x83, 0xb5, 0x61, 0x01, 0x00]);
        assert_eq!(parse_bolt_name(&[0x61, 0x01, 0x03, 0, 0, 0]), None, "only NULs");
    }

    #[test]
    fn a_receiver_with_nothing_paired_is_returned_as_it_is() {
        let calls = RefCell::new(Vec::new());
        let out = expand(&mut HashMap::new(), vec![receiver()], false, &mut answering(&[], &calls));
        assert_eq!(out, [receiver()]);
    }

    #[test]
    fn a_second_listing_does_not_ask_again_a_fresh_one_does() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        let mut ask = answering(&[Some(keyboard()), Some(mouse())], &calls);
        expand(&mut cache, vec![receiver()], false, &mut ask);
        let asked = calls.borrow().len();
        let again = expand(&mut cache, vec![receiver()], false, &mut ask);
        assert_eq!(calls.borrow().len(), asked);
        assert_eq!(again.len(), 3);
        expand(&mut cache, vec![receiver()], true, &mut ask);
        assert!(calls.borrow().len() > asked);
    }

    #[test]
    fn slots_swapped_on_a_fresh_listing_keep_the_same_child_ids() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        let first = expand(&mut cache, vec![receiver()], false, &mut answering(&[Some(keyboard()), Some(mouse())], &calls));
        let swapped = expand(&mut cache, vec![receiver()], true, &mut answering(&[Some(mouse()), Some(keyboard())], &calls));
        let sorted = |list: &[LogicalDevice]| {
            let mut v: Vec<String> = list.iter().map(|d| d.id.clone()).collect();
            v.sort();
            v
        };
        assert_eq!(sorted(&swapped), sorted(&first));
        let slot_of = |id: &str| swapped.iter().find(|d| d.id == id).unwrap().receiver.unwrap().slot;
        assert_eq!(slot_of("1133:50503:ABC:408e"), 2);
        assert_eq!(slot_of("1133:50503:ABC:409f"), 1);
    }

    #[test]
    fn no_answer_keeps_the_previous_children() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        expand(&mut cache, vec![receiver()], false, &mut answering(&[Some(keyboard()), Some(mouse())], &calls));
        let out = expand(&mut cache, vec![receiver()], true, &mut failing("timeout waiting for register reply", &calls));
        assert_eq!(ids(&out), ALL);
    }

    #[test]
    fn an_io_failure_keeps_the_previous_children() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        assert_eq!(expand(&mut cache, vec![receiver()], false, &mut failing("could not write", &calls)), [receiver()]);
        expand(&mut cache, vec![receiver()], true, &mut answering(&[Some(keyboard())], &calls));
        let out = expand(&mut cache, vec![receiver()], true, &mut failing("could not write", &calls));
        assert_eq!(ids(&out), ["1133:50503:ABC", "1133:50503:ABC:408e"]);
    }

    #[test]
    fn unpairing_everything_drops_the_children() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        expand(&mut cache, vec![receiver()], false, &mut answering(&[Some(keyboard()), Some(mouse())], &calls));
        assert_eq!(expand(&mut cache, vec![receiver()], true, &mut answering(&[], &calls)), [receiver()]);
        assert!(cache.is_empty());
        // nothing cached, so the next listing asks again even when it isn't fresh
        assert_eq!(expand(&mut cache, vec![receiver()], false, &mut answering(&[Some(keyboard())], &calls)).len(), 2);
    }

    #[test]
    fn an_unplugged_receiver_is_forgotten() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        let mut ask = answering(&[Some(keyboard())], &calls);
        expand(&mut cache, vec![receiver()], false, &mut ask);
        expand(&mut cache, Vec::new(), false, &mut ask);
        let asked = calls.borrow().len();
        expand(&mut cache, vec![receiver()], false, &mut ask);
        assert!(calls.borrow().len() > asked);
    }

    #[test]
    fn other_devices_keep_their_place_around_a_receiver() {
        let calls = RefCell::new(Vec::new());
        let before = test_device(0x3554, 0xf58a, "VXE NordicMouse 1K Dongle", &[(0xff02, 2)]);
        let after = test_device(0x054c, 0x0ce6, "DualSense Wireless Controller", &[(1, 5)]);
        let out = expand(
            &mut HashMap::new(),
            vec![before.clone(), receiver(), after.clone()],
            false,
            &mut answering(&[Some(keyboard())], &calls),
        );
        assert_eq!(ids(&out), ["13652:62858:", "1133:50503:ABC", "1133:50503:ABC:408e", "1356:3302:"]);
        assert_eq!((&out[0], &out[3]), (&before, &after));
    }

    // ---- the register exchange itself ----

    #[test]
    fn register_requests_and_replies_match_what_the_receiver_sent() {
        let pad20 = |b: &[u8]| crate::drivers::exchange::pad(b, 20);
        assert_eq!(request(0x20, 0), [0x10, 0xff, 0x83, 0xb5, 0x20, 0x00, 0x00]);
        let reply = pad20(&[0x11, 0xff, 0x83, 0xb5, 0x20, 0x07, 0x08, 0x40, 0x8e]);
        assert_eq!(reply_to(&reply, 0x20).unwrap().unwrap()[0], 0x20);
        assert_eq!(parse_pairing(&reply_to(&reply, 0x20).unwrap().unwrap()).unwrap().wpid, 0x408e);
        assert_eq!(reply_to(&reply, 0x21), Ok(None));
        assert_eq!(reply_to(&[0x10, 0xff, 0x8f, 0x83, 0xb5, 0x09, 0x00], 0x20), Err("register error 9".to_string()));
        assert_eq!(reply_to(&pad20(&[0x11, 0x01, 0x83, 0xb5, 0x20]), 0x20), Ok(None)); // a device's own report
        assert_eq!(reply_to(&[0x10, 0x01, 0x8f, 0x83, 0xb5, 0x09, 0x00], 0x20), Ok(None));
        // too short to be anyone's answer
        assert_eq!(reply_to(&[0x10, 0xff, 0x8f, 0x83, 0xb5], 0x20), Ok(None));
        assert_eq!(reply_to(&[], 0x20), Ok(None));
    }

    // ---- from the final review ----

    #[test]
    fn an_io_failure_partway_through_keeps_the_previous_children() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        expand(&mut cache, vec![receiver()], false, &mut answering(&[Some(keyboard()), Some(mouse())], &calls));
        let mut ask = failing_at(answering(&[Some(keyboard()), Some(mouse())], &calls), 0x21, "could not write");
        let out = expand(&mut cache, vec![receiver()], true, &mut ask);
        assert_eq!(ids(&out), ALL);
    }

    #[test]
    fn a_slot_that_only_timed_out_keeps_the_device_it_had() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        expand(&mut cache, vec![receiver()], false, &mut answering(&[Some(keyboard()), Some(mouse())], &calls));
        let mut ask = failing_at(answering(&[Some(keyboard()), Some(mouse())], &calls), 0x21, "timeout waiting for register reply");
        let out = expand(&mut cache, vec![receiver()], true, &mut ask);
        assert_eq!(ids(&out), ALL);
        assert_eq!(out[2].receiver.unwrap().slot, 2);
    }

    #[test]
    fn a_device_found_in_a_new_slot_is_not_also_kept_in_the_old_one_that_timed_out() {
        let calls = RefCell::new(Vec::new());
        let mut cache = HashMap::new();
        expand(&mut cache, vec![receiver()], false, &mut answering(&[Some(keyboard()), Some(mouse())], &calls));
        let moved = answering(&[Some(keyboard()), None, Some(mouse())], &calls);
        let out = expand(&mut cache, vec![receiver()], true, &mut failing_at(moved, 0x21, "timeout waiting for register reply"));
        assert_eq!(ids(&out), ALL);
        assert_eq!(out[2].receiver.unwrap().slot, 3);
    }

    #[test]
    fn a_name_that_fails_still_lists_the_device() {
        let calls = RefCell::new(Vec::new());
        let mut ask = failing_at(answering(&[Some(keyboard())], &calls), 0x40, "timeout waiting for register reply");
        let out = expand(&mut HashMap::new(), vec![receiver()], false, &mut ask);
        assert_eq!(ids(&out), ["1133:50503:ABC", "1133:50503:ABC:408e"]);
        assert_eq!(out[1].product, "Logitech keyboard");
    }
}
