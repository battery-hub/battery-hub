//! Logitech HID++ 2.0 battery reading for mice and keyboards, through a receiver (Bolt, Unifying,
//! Lightspeed) or directly; ported from src/main/hid/drivers/hidpp.js. Feature numbers and
//! meanings follow Linux's hid-logitech-hidpp.c.
//!
//! Long report: `0x11 <device> <feature index> <function << 4 | software id> <params...>`.
//! Windows splits short and long reports into separate collections, so everything here is long,
//! except the HID++ 1.0 battery registers of older devices, read on the short collection.
//!
//! The JS ran every read and identify through lightspeed.js `serialize(channel path)`, so a
//! receiver listing and a battery read never threw away each other's replies. Here everything runs
//! one call at a time on the thread that owns the [`Hid`], so no lock is needed.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use super::exchange::{exchange, from_voltage, pad};
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const LOGITECH: u16 = 0x046d;
const LONG: u8 = 0x11;
const LONG_LENGTH: usize = 20;
const SOFTWARE_ID: u8 = 0x0b;
/// identify asks with its own software ID. A getFeature reply doesn't say which feature it
/// answers, so a late reply to one kind of call must not be taken for the other's (a reply to
/// identify's 0x0003 lookup, read as the battery's feature index, gave the firmware info as 1 %).
const IDENTIFY_ID: u8 = 0x0c;
const ROOT_INDEX: u8 = 0x00;
/// HID++ 2.0 error: the device itself refused the call.
const ERROR_INDEX: u8 = 0xff;
/// HID++ 1.0 error: usually the receiver answering for a device it can't reach.
const OLD_ERROR_INDEX: u8 = 0x8f;
/// HID++ 1.0 error codes for a device the receiver can't reach: Linux reads resource error (0x04)
/// and unknown device (0x08) as "might not be connected", and Solaar adds a failed connection
/// request (0x09).
const UNREACHABLE: [u8; 3] = [0x04, 0x08, 0x09];
/// The device index of a device on its own cable or on Bluetooth, not behind a receiver.
const DIRECT: u8 = 0xff;
const RECEIVER_SLOTS: [u8; 6] = [1, 2, 3, 4, 5, 6];
const REPLY_MS: u64 = 400;

const DEVICE_INFO: u16 = 0x0003;
const UNIFIED_BATTERY: u16 = 0x1004;
const BATTERY_STATUS: u16 = 0x1000;
const BATTERY_VOLTAGE: u16 = 0x1001;
/// 0x1004 level flags, for devices that report no percent: full, good, low, critical.
const UNIFIED_LEVELS: [(u8, u8); 4] = [(8, 100), (4, 50), (2, 20), (1, 5)];
const CELL_CURVE: [(f64, f64); 11] = [
    (4190.0, 100.0),
    (4060.0, 90.0),
    (3980.0, 80.0),
    (3920.0, 70.0),
    (3870.0, 60.0),
    (3830.0, 50.0),
    (3790.0, 40.0),
    (3760.0, 30.0),
    (3730.0, 20.0),
    (3690.0, 10.0),
    (3500.0, 0.0),
];

pub struct Hidpp;

/// A battery feature: its number, the function that reads it, and how to read its answer.
#[derive(Debug, Clone, Copy)]
struct Feature {
    feature: u16,
    function: u8,
    parse: fn(&[u8]) -> Reading,
}

/// Looked up in this order in each slot.
const FEATURES: [Feature; 3] = [
    Feature { feature: UNIFIED_BATTERY, function: 1, parse: parse_unified },
    Feature { feature: BATTERY_STATUS, function: 0, parse: parse_status },
    Feature { feature: BATTERY_VOLTAGE, function: 0, parse: parse_voltage },
];

/// Where a device's battery answers: its device index (receiver slot, or DIRECT), the feature's
/// index on it, and which feature that is. A HID++ 1.0 device has `register` instead: the battery
/// register read on the short collection (`entry.parse` reads its answer).
#[derive(Debug, Clone, Copy)]
struct Route {
    device: u8,
    index: u8,
    entry: Feature,
    register: Option<u8>,
}

// HID++ 1.0 devices (older Unifying mice and keyboards) have no feature table: the battery sits in
// a register, read with a short report 10 <device> 81 <register> 00 00 00 on the short collection
// (ff00:0001), where Windows also delivers the answer and the receiver's 8F errors. Registers and
// meanings as in Solaar's hidpp10.py (parse_battery_status) and Linux's hid-logitech-hidpp.c:
// 0x0D: <percent> <unused> <status: high nibble 3 discharging, 5 charging, 9 full>
// 0x07: <level: 7 full, 5 good, 3 low, 1 critical> <charging flags: 0x21 charging, 0x22 full>
// (upgrade-electron 8dec3be, issue #529).
const SHORT: u8 = 0x10;
const SHORT_LENGTH: usize = 7;
const READ_SHORT_REGISTER: u8 = 0x81;
const OLD_LEVELS: [(u8, u8); 7] = [(7, 90), (6, 50), (5, 50), (4, 20), (3, 20), (2, 5), (1, 5)];
/// Charging, fast, slow (Linux hidpp10_battery_status_map_status).
const OLD_CHARGING: [u8; 3] = [0x21, 0x24, 0x25];
/// Full, topping up; 0x23 is a charging error.
const OLD_FULL: [u8; 2] = [0x22, 0x26];
/// HID++ 1.0 error: this device has no such register.
const INVALID_ADDRESS: u8 = 0x02;

/// Register 0x0D: `<percent> <unused> <status>`.
pub fn parse_charge(p: &[u8]) -> Reading {
    let status = p.get(2).copied().unwrap_or(0) & 0xf0;
    let full = status == 0x90;
    Reading::new(if full { 100 } else { p.first().copied().unwrap_or(0) }, status == 0x50 || full)
}

/// Register 0x07: `<level> <charging flags>`.
pub fn parse_level(p: &[u8]) -> Reading {
    let flags = p.get(1).copied().unwrap_or(0);
    let full = OLD_FULL.contains(&flags);
    let level = p.first().copied().unwrap_or(0);
    let capacity = if full { 100 } else { OLD_LEVELS.iter().find(|(l, _)| *l == level).map_or(0, |&(_, c)| c) };
    Reading::new(capacity, OLD_CHARGING.contains(&flags) || full)
}

/// The registers asked, in order (`feature` and `function` are unused for them).
const REGISTERS: [(u8, Feature); 2] = [
    (0x0d, Feature { feature: 0, function: 0, parse: parse_charge }),
    (0x07, Feature { feature: 0, function: 0, parse: parse_level }),
];

fn short_channel_of(d: &LogicalDevice) -> Option<&Channel> {
    on(d, 0xff00, 0x01)
}

/// The three param bytes of the answer to this register read (`Ok(None)` for any other frame), or
/// the error answer to it.
pub fn register_reply(frame: &[u8], device: u8, register: u8) -> Res<Option<Vec<u8>>> {
    if frame.len() < 7 || frame[0] != SHORT || frame[1] != device {
        return Ok(None);
    }
    if frame[2] == OLD_ERROR_INDEX && frame[3] == READ_SHORT_REGISTER && frame[4] == register {
        if UNREACHABLE.contains(&frame[5]) {
            return Err("device is off".into());
        }
        if frame[5] == INVALID_ADDRESS {
            return Err("device refused the request (no such register)".into());
        }
        return Err(format!("device refused the request (error {})", frame[5]));
    }
    if frame[2] != READ_SHORT_REGISTER || frame[3] != register {
        return Ok(None);
    }
    Ok(Some(frame[4..7].to_vec()))
}

fn read_register(link: &mut dyn Link, device: u8, register: u8) -> Res<Vec<u8>> {
    let req = pad(&[SHORT, device, READ_SHORT_REGISTER, register], SHORT_LENGTH);
    link.exchange_short(&req, &mut |f| register_reply(f, device, register).transpose())?
}

/// A HID++ 1.0 route in one of the slots that gave no HID++ 2.0 answer, or the strongest failure
/// seen.
fn find_old_route(link: &mut dyn Link, slots: &[u8]) -> Res<Result<Route, Option<String>>> {
    let mut failure: Option<String> = None;
    for &device in slots {
        for (register, entry) in REGISTERS {
            match read_register(link, device, register) {
                Ok(_) => return Ok(Ok(Route { device, index: 0, entry, register: Some(register) })),
                Err(e) => {
                    if !is_outcome(&e) {
                        return Err(e);
                    }
                    if e.contains("no such register") {
                        continue; // the other register may be there
                    }
                    if failure.as_deref().is_none_or(|f| weight(&e) > weight(f)) {
                        failure = Some(e);
                    }
                    break;
                }
            }
        }
    }
    Ok(Err(failure))
}

/// JS `routes`: channel path (plus the wireless PID for a device on a receiver) -> its route.
static ROUTES: LazyLock<Mutex<HashMap<String, Route>>> = LazyLock::new(Default::default);

/// JS `lastLevels`: route key -> the last level; many devices report 0 (unknown) while they charge.
static LAST_LEVELS: LazyLock<Mutex<HashMap<String, u8>>> = LazyLock::new(Default::default);

fn on(d: &LogicalDevice, usage_page: u16, usage: u16) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == usage_page && c.usage == usage)
}

/// The long HID++ collection. ff43:0302 is the long collection on the newest Lightspeed receiver,
/// 046d:c54f (issue #113): its HidP caps give 0x0301 7 bytes and 0x0302 20, as
/// SuperLightBattery's issue #3 lists them.
fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    on(d, 0xff00, 0x02).or_else(|| on(d, 0xff43, 0x0202)).or_else(|| on(d, 0xff43, 0x0302))
}

/// JS `/receiver/i.test(product)`: an ASCII pattern under /i matches ASCII letters in either case
/// and nothing else.
fn is_receiver(d: &LogicalDevice) -> bool {
    d.product.to_ascii_lowercase().contains("receiver")
}

/// `0x11 <device> <index> <function << 4 | sw> <params...>`, zero-filled to 20 bytes.
pub fn request(device: u8, index: u8, function: u8, params: &[u8], sw: u8) -> Vec<u8> {
    let mut bytes = vec![LONG, device, index, (function << 4) | sw];
    bytes.extend_from_slice(params);
    pad(&bytes, LONG_LENGTH)
}

/// The params of a reply to exactly this call (`Ok(None)` for any other frame), or the error the
/// call was answered with. As in Linux's hidpp_match_error, an error belongs to this call only when
/// it repeats the call's feature index and function: other software such as G HUB talks to the
/// same device, and its errors arrive here too.
pub fn reply_to(frame: &[u8], device: u8, index: u8, function: u8, sw: u8) -> Res<Option<Vec<u8>>> {
    if frame.len() < 6 || frame[1] != device {
        return Ok(None);
    }
    let fn_sw = (function << 4) | sw;
    if frame[2] == ERROR_INDEX || frame[2] == OLD_ERROR_INDEX {
        if frame[3] != index || frame[4] != fn_sw {
            return Ok(None);
        }
        if frame[2] == OLD_ERROR_INDEX && UNREACHABLE.contains(&frame[5]) {
            return Err("device is off".into());
        }
        return Err(format!("device refused the request (error {})", frame[5]));
    }
    if frame[2] != index || frame[3] != fn_sw {
        return Ok(None);
    }
    Ok(Some(frame[4..].to_vec()))
}

/// What a reply to one call holds: its params, or the error the receiver or the device answered
/// with (JS: replyTo throws inside exchange's accept, which ends the exchange with that error).
type Answer = Res<Vec<u8>>;

/// exchange's `accept`: what it makes of a frame, `None` while the frame isn't the call's answer.
type Accept<'a> = &'a mut dyn FnMut(&[u8]) -> Option<Answer>;

/// One request/reply step on the HID++ channel (exchange.js `exchange`): send `request`, then give
/// every frame to `accept` until it takes one. The battery read and identify run over this, so the
/// tests can stand a simulated device in for the receiver, as the JS tests swap out `exchange`.
trait Link {
    fn exchange(&mut self, request: &[u8], accept: Accept<'_>) -> Res<Answer>;
    /// The same on the short collection (HID++ 1.0 registers).
    fn exchange_short(&mut self, request: &[u8], accept: Accept<'_>) -> Res<Answer>;
}

struct HidLink<'a> {
    hid: &'a mut Hid,
    channel: &'a Channel,
    short: Option<&'a Channel>,
}

impl Link for HidLink<'_> {
    fn exchange(&mut self, request: &[u8], accept: Accept<'_>) -> Res<Answer> {
        exchange(self.hid, self.channel, request, accept, REPLY_MS)
    }
    fn exchange_short(&mut self, request: &[u8], accept: Accept<'_>) -> Res<Answer> {
        let short = self.short.ok_or_else(|| "no short channel".to_string())?;
        exchange(self.hid, short, request, accept, REPLY_MS)
    }
}

/// One call and its reply's params. A timeout is exchange's "timeout waiting for battery response".
fn call(link: &mut dyn Link, device: u8, index: u8, function: u8, params: &[u8], sw: u8) -> Res<Vec<u8>> {
    let req = request(device, index, function, params, sw);
    link.exchange(&req, &mut |f| reply_to(f, device, index, function, sw).transpose())?
}

/// The root feature's getFeature: the feature's index on the device, 0 when it doesn't have it.
fn feature_index(link: &mut dyn Link, device: u8, feature: u16, sw: u8) -> Res<u8> {
    let [hi, lo] = feature.to_be_bytes();
    let params = call(link, device, ROOT_INDEX, 0, &[hi, lo], sw)?;
    Ok(params.first().copied().unwrap_or(0))
}

/// 0x1004: `<percent> <level flags> <charging> <external power>`. Some devices only report levels.
pub fn parse_unified(p: &[u8]) -> Reading {
    let mut capacity = p.first().copied().unwrap_or(0);
    if capacity == 0 {
        let flags = p.get(1).copied().unwrap_or(0);
        capacity = UNIFIED_LEVELS.iter().find(|(bit, _)| flags & bit != 0).map_or(0, |&(_, level)| level);
    }
    let state = p.get(2).copied();
    let full = state == Some(3);
    Reading::new(if full { 100 } else { capacity }, matches!(state, Some(1 | 2)) || full)
}

/// 0x1000: `<percent> <next level> <status>`. Devices report 0 % while charging.
pub fn parse_status(p: &[u8]) -> Reading {
    let state = p.get(2).copied();
    let full = state == Some(3);
    let capacity = if full { 100 } else { p.first().copied().unwrap_or(0) };
    Reading::new(capacity, matches!(state, Some(1 | 2 | 4)) || full)
}

/// 0x1001: `<millivolts, big endian> <flags>`.
pub fn parse_voltage(p: &[u8]) -> Reading {
    let byte = |i: usize| u32::from(p.get(i).copied().unwrap_or(0));
    let voltage_mv = (byte(0) << 8) | byte(1);
    let flags = byte(2);
    let charging = flags & 0x80 != 0 && (flags & 0x07) < 2;
    let capacity = if charging && flags & 0x07 == 1 { 100 } else { from_voltage(f64::from(voltage_mv), &CELL_CURVE) };
    Reading::new(capacity, charging).with_voltage(voltage_mv)
}

/// The device indexes to look in. A device split off its receiver (see lightspeed.rs) lives in one
/// known slot.
fn slots_of(d: &LogicalDevice) -> Vec<u8> {
    if let Some(r) = d.receiver {
        return vec![r.slot];
    }
    if is_receiver(d) {
        RECEIVER_SLOTS.to_vec()
    } else {
        [DIRECT].into_iter().chain(RECEIVER_SLOTS).collect()
    }
}

/// How a call ended when it didn't succeed. Anything else means the channel itself failed, for
/// example because the receiver was unplugged.
fn is_outcome(e: &str) -> bool {
    e.starts_with("timeout waiting") || e.starts_with("device is off") || e.starts_with("device refused")
}

/// A refusal shows a working device, the receiver saying it can't reach one comes next, and
/// silence says least: it may be an empty slot as much as a device that is off.
fn weight(e: &str) -> u8 {
    if e.starts_with("device refused") {
        3
    } else if e.ends_with("is off") {
        2
    } else {
        1
    }
}

/// The first slot, in order, with a battery feature, trying 0x1004, 0x1000 and 0x1001 in each.
/// A slot whose lookup fails is left at once; when none has one, the most telling failure is
/// reported (refused > off > silence, and silence reads as "device is not answering").
fn find_route(link: &mut dyn Link, d: &LogicalDevice) -> Res<Route> {
    let mut failure: Option<String> = None;
    // Slots with no HID++ 2.0 answer: on Windows a HID++ 1.0 device's error comes on the short
    // collection, so they are asked for the HID++ 1.0 battery registers there.
    let mut silent = Vec::new();
    for device in slots_of(d) {
        for entry in FEATURES {
            match feature_index(link, device, entry.feature, SOFTWARE_ID) {
                Ok(0) => {}
                Ok(index) => return Ok(Route { device, index, entry, register: None }),
                Err(e) => {
                    if !is_outcome(&e) {
                        return Err(e);
                    }
                    if weight(&e) == 1 && device != DIRECT {
                        silent.push(device);
                    }
                    if failure.as_deref().is_none_or(|f| weight(&e) > weight(f)) {
                        failure = Some(e);
                    }
                    break; // nothing usable in this slot: try the next one
                }
            }
        }
    }
    if short_channel_of(d).is_some() && !silent.is_empty() {
        match find_old_route(link, &silent)? {
            Ok(route) => return Ok(route),
            Err(Some(old)) if failure.as_deref().is_none_or(|f| weight(&old) > weight(f)) => failure = Some(old),
            Err(_) => {}
        }
    }
    match failure {
        None => Err("no battery feature found".into()),
        Some(f) if weight(&f) == 1 => Err("device is not answering".into()),
        Some(f) => Err(f),
    }
}

fn read_route(link: &mut dyn Link, route: &Route, levels: &mut HashMap<String, u8>, key: &str) -> Res<Reading> {
    let params = match route.register {
        Some(register) => read_register(link, route.device, register)?,
        None => call(link, route.device, route.index, route.entry.function, &[], SOFTWARE_ID)?,
    };
    let reading = (route.entry.parse)(&params);
    if reading.capacity != 0 {
        levels.insert(key.to_string(), reading.capacity);
        return Ok(reading);
    }
    match levels.get(key) {
        Some(&capacity) if reading.charging == Some(true) => Ok(Reading { capacity, ..reading }),
        _ => Err("waiting for device to report".into()),
    }
}

/// JS `readOn`: read over the known route, else find one. `path` is the channel's path, the
/// route's key with the wireless PID of a receiver child.
fn read_on(
    link: &mut dyn Link,
    routes: &mut HashMap<String, Route>,
    levels: &mut HashMap<String, u8>,
    path: &str,
    d: &LogicalDevice,
) -> Res<Reading> {
    let key = match d.receiver {
        Some(r) => format!("{path}|{}", r.wpid),
        None => path.to_string(),
    };
    let mut known = routes.get(&key).copied();
    if let (Some(k), Some(r)) = (known, d.receiver) {
        if k.device != r.slot {
            routes.remove(&key); // paired again into another slot: that slot may hold another device now
            known = None;
        }
    }
    if let Some(k) = known {
        match read_route(link, &k, levels, &key) {
            Ok(reading) => return Ok(reading),
            Err(e) => {
                routes.remove(&key); // a device can move slot or wake with other firmware
                if !is_outcome(&e) {
                    return Err(e);
                }
                // Look again straight away, so a device that went off shows as off on this read.
            }
        }
    }
    let route = find_route(link, d)?;
    routes.insert(key.clone(), route);
    read_route(link, &route, levels, &key).inspect_err(|_| {
        routes.remove(&key);
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 0x0003 getDeviceInfo: `<entities> <unit ID x4> <transport x2> <model ID x6> <extended model>`.
/// The model ID lists the device's PID on each transport, so it reads the same on the cable and on
/// the receiver; the unit ID tells two of one model apart. No usable unit ID means no proof:
/// "logi:<model hex>:<unit hex>", or `None`.
pub fn identity_from_info(p: &[u8]) -> Option<String> {
    if p.len() < 13 {
        return None; // a cut-off reply would make the same short key for any device
    }
    let unit = &p[1..5];
    if unit.iter().all(|&b| b == 0x00) || unit.iter().all(|&b| b == 0xff) {
        return None;
    }
    Some(format!("logi:{}:{}", hex(&p[7..13]), hex(unit)))
}

/// JS `identifySlots`: where to ask which unit this is. A device split off its receiver lives in
/// its slot; a receiver that holds one device (c539, c53f) asks its slots like a battery read does,
/// so the identity is the one of the device whose battery the card shows. Any other receiver card
/// isn't split per device (see lightspeed.rs) and says nothing about which of its devices it means.
fn identify_slots(d: &LogicalDevice) -> Vec<u8> {
    if let Some(r) = d.receiver {
        return vec![r.slot];
    }
    if !is_receiver(d) {
        return vec![DIRECT];
    }
    if crate::drivers::lightspeed::is_single_receiver(d) {
        RECEIVER_SLOTS.to_vec()
    } else {
        Vec::new()
    }
}

/// JS `identify` after the channel lookup: which physical unit this is, so its cable and its
/// receiver (or receiver slot) share one card. The first slot that answers is the device; a slot
/// that is silent, off or refuses is skipped, remembering the strongest of those (as findRoute
/// weighs them), and when none answers that failure is the error, so the poller asks again later.
fn identify_via(link: &mut dyn Link, d: &LogicalDevice) -> Res<Option<String>> {
    let slots = identify_slots(d);
    if slots.is_empty() {
        return Ok(None);
    }
    let mut failure: Option<String> = None;
    for device in slots {
        let index = match feature_index(link, device, DEVICE_INFO, IDENTIFY_ID) {
            Ok(index) => index,
            Err(e) if is_outcome(&e) => {
                if failure.as_ref().is_none_or(|f| weight(&e) > weight(f)) {
                    failure = Some(e);
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        if index == 0 {
            return Ok(None);
        }
        return Ok(identity_from_info(&call(link, device, index, 0, &[], IDENTIFY_ID)?));
    }
    Err(failure.unwrap_or_else(|| "timeout waiting for battery response".into()))
}

impl Driver for Hidpp {
    fn id(&self) -> &'static str {
        "hidpp"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == LOGITECH && channel_of(d).is_some()
    }

    fn needs_identify(&self) -> bool {
        true
    }

    /// Which physical unit this is, so its cable and its receiver slot share one card.
    fn identify(&self, hid: &mut Hid, d: &LogicalDevice) -> Res<Option<String>> {
        let Some(channel) = channel_of(d) else { return Ok(None) };
        identify_via(&mut HidLink { hid, channel, short: None }, d)
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        let mut routes = ROUTES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut levels = LAST_LEVELS.lock().unwrap_or_else(PoisonError::into_inner);
        read_on(&mut HidLink { hid, channel, short: short_channel_of(d) }, &mut routes, &mut levels, &channel.path_str(), d)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;
    use crate::device::test_device;
    use crate::Receiver;

    const SILENT: &str = "timeout waiting for battery response";

    /// A simulated device on the channel: gets each request and exchange's `accept`, as the fakes
    /// the JS tests put in place of exchange.js `exchange` do.
    trait Sim: FnMut(&[u8], Accept<'_>) -> Res<Answer> {}

    impl<F: FnMut(&[u8], Accept<'_>) -> Res<Answer>> Sim for F {}

    struct Fake<F>(F);

    impl<F: Sim> Link for Fake<F> {
        fn exchange(&mut self, request: &[u8], accept: Accept<'_>) -> Res<Answer> {
            (self.0)(request, accept)
        }
        /// The simulation tells the two apart by the report id (10 short, 11 long).
        fn exchange_short(&mut self, request: &[u8], accept: Accept<'_>) -> Res<Answer> {
            (self.0)(request, accept)
        }
    }

    fn fake<F: FnMut(&[u8], Accept<'_>) -> Res<Answer>>(f: F) -> Fake<F> {
        Fake(f)
    }

    /// One frame on the wire: what `accept` takes from it, or, when it isn't the call's answer,
    /// silence until exchange's deadline.
    fn deliver(accept: Accept<'_>, frame: &[u8]) -> Res<Answer> {
        accept(frame).ok_or_else(|| SILENT.to_string())
    }

    fn long(head: &[u8], params: &[u8]) -> Vec<u8> {
        pad(&[head, params].concat(), 20)
    }

    fn feature_asked(request: &[u8]) -> u16 {
        u16::from_be_bytes([request[4], request[5]])
    }

    fn logitech(product: &str, product_id: u16, receiver: Option<Receiver>) -> LogicalDevice {
        LogicalDevice { receiver, ..test_device(LOGITECH, product_id, product, &[(0xff00, 0x02)]) }
    }

    fn slot(slot: u8, wpid: u16, kind: u8) -> Option<Receiver> {
        Some(Receiver { slot, wpid, kind })
    }

    // ---- frames (test/protocols.test.js) ----

    #[test]
    fn requests_are_long_reports_for_the_right_device_and_function() {
        assert_eq!(request(1, 0x00, 0, &[0x10, 0x04], SOFTWARE_ID)[..6], [0x11, 1, 0x00, 0x0b, 0x10, 0x04]);
        assert_eq!(request(1, 6, 1, &[], SOFTWARE_ID).len(), 20);
        assert_eq!(request(2, 0, 0, &[0x00, 0x03], IDENTIFY_ID)[..6], [0x11, 2, 0x00, 0x0c, 0x00, 0x03]);
    }

    #[test]
    fn replies_are_matched_to_the_call_and_errors_are_told_apart() {
        let reply = long(&[0x11, 1, 6, 0x1b], &[80, 8, 0, 0]);
        assert_eq!(reply_to(&reply, 1, 6, 1, SOFTWARE_ID).unwrap().unwrap()[0], 80);
        assert_eq!(reply_to(&reply, 2, 6, 1, SOFTWARE_ID), Ok(None));
        assert_eq!(reply_to(&reply, 1, 7, 1, SOFTWARE_ID), Ok(None));
        // The receiver can't reach the device (Linux: resource error, unknown device; Solaar: connect failed)
        for code in [0x04, 0x08, 0x09] {
            let frame = pad(&[0x10, 1, 0x8f, 6, 0x1b, code], 20);
            assert_eq!(reply_to(&frame, 1, 6, 1, SOFTWARE_ID), Err("device is off".to_string()));
        }
        // The device itself answered with an error, so it is on
        let refused = pad(&[0x11, 1, 0xff, 6, 0x1b, 5], 20);
        assert_eq!(reply_to(&refused, 1, 6, 1, SOFTWARE_ID), Err("device refused the request (error 5)".to_string()));
        let old_refusal = pad(&[0x10, 1, 0x8f, 6, 0x1b, 0x01], 20);
        assert_eq!(reply_to(&old_refusal, 1, 6, 1, SOFTWARE_ID), Err("device refused the request (error 1)".to_string()));
        // Errors for someone else's request (another feature, or G HUB's function and software id)
        assert_eq!(reply_to(&pad(&[0x11, 1, 0xff, 9, 0x1b, 5], 20), 1, 6, 1, SOFTWARE_ID), Ok(None));
        assert_eq!(reply_to(&pad(&[0x11, 1, 0xff, 6, 0x1a, 5], 20), 1, 6, 1, SOFTWARE_ID), Ok(None));
        assert_eq!(reply_to(&pad(&[0x10, 1, 0x8f, 6, 0x13, 0x09], 20), 1, 6, 1, SOFTWARE_ID), Ok(None));
    }

    #[test]
    fn short_and_empty_frames_are_nobodys_answer() {
        assert_eq!(reply_to(&[], 1, 6, 1, SOFTWARE_ID), Ok(None));
        assert_eq!(reply_to(&[0x11, 1, 0xff, 6, 0x1b], 1, 6, 1, SOFTWARE_ID), Ok(None));
        // Six bytes are enough: the params can stop anywhere.
        assert_eq!(reply_to(&[0x11, 1, 6, 0x1b, 80, 8], 1, 6, 1, SOFTWARE_ID), Ok(Some(vec![80, 8])));
        // A reply to identify's software id is not the battery's, and the other way round.
        let identify_reply = long(&[0x11, 2, 0, 0x0c], &[0x02]);
        assert_eq!(reply_to(&identify_reply, 2, 0, 0, SOFTWARE_ID), Ok(None));
        let mut params = vec![0u8; 16];
        params[0] = 0x02;
        assert_eq!(reply_to(&identify_reply, 2, 0, 0, IDENTIFY_ID), Ok(Some(params)));
    }

    #[test]
    fn battery_features_decode_percent_levels_and_voltage() {
        assert_eq!(parse_unified(&[73, 4, 0, 0]), Reading::new(73, false));
        assert_eq!(parse_unified(&[0, 2, 1, 1]), Reading::new(20, true));
        assert_eq!(parse_unified(&[0, 8, 3, 1]), Reading::new(100, true));
        assert_eq!(parse_status(&[50, 30, 0]), Reading::new(50, false));
        assert_eq!(parse_status(&[0, 0, 1]).charging, Some(true));
        assert_eq!(parse_voltage(&[0x0f, 0x00, 0x00]).capacity, 53);
        assert_eq!(parse_voltage(&[0x10, 0x00, 0x80]).charging, Some(true));
    }

    #[test]
    fn battery_features_edge_cases() {
        // 0x1004: the highest level flag wins, no flag is 0, "slow charging" (2) charges.
        assert_eq!(parse_unified(&[0, 0x0f, 0, 0]), Reading::new(100, false));
        assert_eq!(parse_unified(&[0, 0x01, 2, 0]), Reading::new(5, true));
        assert_eq!(parse_unified(&[0, 0, 0, 0]).capacity, 0);
        assert_eq!(parse_unified(&[0, 0]), Reading::new(0, false)); // cut off: no state byte
        // 0x1000: 4 (charging below optimal speed) charges, 3 is full, 5 and up are faults.
        assert_eq!(parse_status(&[40, 0, 4]), Reading::new(40, true));
        assert_eq!(parse_status(&[40, 0, 3]), Reading::new(100, true));
        assert_eq!(parse_status(&[40, 0, 6]), Reading::new(40, false));
        // 0x1001: 4141 mV (the G913 TKL during #210), charging flags, full on the cable.
        assert_eq!(parse_voltage(&[0x10, 0x2d, 0x00]), Reading::new(96, false).with_voltage(4141));
        assert_eq!(parse_voltage(&[0x10, 0x2d, 0x81]), Reading::new(100, true).with_voltage(4141));
        assert_eq!(parse_voltage(&[0x10, 0x2d, 0x80]), Reading::new(96, true).with_voltage(4141));
        assert_eq!(parse_voltage(&[0x10, 0x2d, 0x82]), Reading::new(96, false).with_voltage(4141));
        assert_eq!(parse_voltage(&[0x0d, 0x00, 0x00]), Reading::new(0, false).with_voltage(3328));
        // Cut off after the first byte: JS `p[1]` and `p[2]` are undefined, which `|` and `&` read as 0.
        assert_eq!(parse_voltage(&[0x10]), Reading::new(93, false).with_voltage(4096));
    }

    // ---- which devices (test/protocols.test.js, scan-1129.test.js) ----

    #[test]
    fn claims_logitech_devices_on_their_long_hidpp_collection() {
        let receiver = |pid, channels: &[(u16, u16)]| test_device(LOGITECH, pid, "USB Receiver", channels);
        let c548 = receiver(0xc548, &[(0xff00, 2)]);
        let c54f = receiver(0xc54f, &[(1, 6), (0xff43, 0x0301), (1, 2), (0xff43, 0x0302), (0x0c, 1)]);
        assert!(Hidpp.matches(&c548));
        assert!(Hidpp.matches(&c54f));
        assert_eq!(channel_of(&c54f).map(|c| c.usage), Some(0x0302));
        assert_eq!(crate::drivers::detect(&c548).map(|d| d.id()), Some("hidpp"));
        assert_eq!(crate::drivers::detect(&c54f).map(|d| d.id()), Some("hidpp"));
        // Bluetooth (MX Master 4, 046d:b042) carries HID++ on ff43:0202.
        let mx = test_device(LOGITECH, 0xb042, "MX Master 4", &[(1, 2), (0xff43, 0x0202), (0x0c, 1)]);
        assert!(Hidpp.matches(&mx));
        // 0xFF00/0x02 comes first when there are several.
        let both = test_device(LOGITECH, 0x0ab5, "G733", &[(0xff43, 0x0202), (0xff00, 2)]);
        assert_eq!(channel_of(&both).map(|c| (c.usage_page, c.usage)), Some((0xff00, 2)));
        // No long collection, or not Logitech.
        assert!(!Hidpp.matches(&receiver(0xc548, &[(0xff00, 1), (0xff43, 0x0301)])));
        assert!(!Hidpp.matches(&test_device(0x1234, 0x5678, "Unknown", &[(0xff00, 2)])));
        assert!(Hidpp.needs_identify());
        assert!(!Hidpp.has_wired_identity());
    }

    #[test]
    fn slots_to_look_in() {
        let cable = logitech("G913 TKL LIGHTSPEED Wireless RGB Mechanical Gaming Keyboard", 0xc343, None);
        assert_eq!(slots_of(&cable), [0xff, 1, 2, 3, 4, 5, 6]);
        assert_eq!(slots_of(&logitech("USB Receiver", 0xc548, None)), [1, 2, 3, 4, 5, 6]);
        assert_eq!(slots_of(&logitech("Unifying RECEIVER", 0xc52b, None)), [1, 2, 3, 4, 5, 6]);
        assert_eq!(slots_of(&logitech("G502 X LS", 0xc547, slot(2, 0x409f, 2))), [2]);
    }

    // ---- reading over a receiver (test/protocols.test.js) ----

    #[test]
    fn a_device_that_stops_answering_reads_as_off_on_the_same_poll_an_unplugged_one_does_not() {
        let receiver = logitech("USB Receiver", 0xc548, None);
        let on = Cell::new(true);
        // Slot 1 holds a mouse with Unified Battery at index 6, then it goes quiet.
        let mut link = fake(|request, accept| {
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            if !on.get() || device != 1 {
                return Err(SILENT.into());
            }
            if index == 0 {
                let at = if feature_asked(request) == 0x1004 { 6 } else { 0 };
                return deliver(accept, &long(&[0x11, 1, 0, fn_sw], &[at]));
            }
            deliver(accept, &long(&[0x11, 1, 6, fn_sw], &[64, 4, 0, 0]))
        });
        let mut routes = HashMap::new();
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "r", &receiver).map(|r| r.capacity), Ok(64));
        on.set(false);
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "r", &receiver), Err("device is not answering".to_string()));
        assert!(routes.is_empty());

        // Unplugged: the channel itself fails, which must reach the poller as it is.
        let mut unplugged = fake(|_, _| Err("could not read data from device".to_string()));
        let mut fresh = HashMap::new();
        assert_eq!(read_on(&mut unplugged, &mut fresh, &mut HashMap::new(), "r", &receiver), Err("could not read data from device".to_string()));
    }

    /// The G913 TKL (slot 1, 0x1001 at index 7) and G502 X (slot 2, 0x1004 at index 6) on one
    /// receiver, with the readings recorded while investigating #210: 0x102d = 4141 mV, 0x51 = 81 %.
    fn two_device_receiver<'a>(
        calls: &'a RefCell<Vec<(u8, u8)>>,
        asleep: &'a [u8],
    ) -> Fake<impl Sim + 'a> {
        fake(move |request, accept| {
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            calls.borrow_mut().push((device, index));
            let ((feature, at), reading): ((u16, u8), &[u8]) = match device {
                1 => ((0x1001, 7), &[0x10, 0x2d, 0x00]),
                2 => ((0x1004, 6), &[0x51, 0x08, 0x00, 0x00]),
                _ => return Err(SILENT.into()),
            };
            if asleep.contains(&device) {
                return Err(SILENT.into());
            }
            if index == 0 {
                let found = if feature_asked(request) == feature { at } else { 0 };
                return deliver(accept, &long(&[0x11, device, 0, fn_sw], &[found]));
            }
            deliver(accept, &long(&[0x11, device, index, fn_sw], reading))
        })
    }

    #[test]
    fn each_child_of_a_receiver_reads_its_own_slot() {
        let calls = RefCell::new(Vec::new());
        let mut link = two_device_receiver(&calls, &[]);
        let mut routes = HashMap::new();
        let mouse = logitech("G502 X LS", 0xc547, slot(2, 0x409f, 2));
        let keyboard = logitech("G913 TKL", 0xc547, slot(1, 0x408e, 1));
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "r", &mouse).map(|r| r.capacity), Ok(81));
        assert!(!calls.borrow().iter().any(|&(device, _)| device == 1));
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "r", &keyboard).map(|r| r.voltage_mv), Ok(Some(4141)));
        calls.borrow_mut().clear();
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "r", &mouse).map(|r| r.capacity), Ok(81));
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "r", &keyboard).map(|r| r.voltage_mv), Ok(Some(4141)));
        // Known routes: one call each, straight to the battery feature.
        assert_eq!(*calls.borrow(), [(2, 6), (1, 7)]);
        assert_eq!(routes.len(), 2);
        assert!(routes.contains_key("r|16543") && routes.contains_key("r|16526"));
    }

    #[test]
    fn a_child_whose_slot_moved_looks_for_its_battery_again() {
        let calls = RefCell::new(Vec::new());
        let mut link = two_device_receiver(&calls, &[]);
        let mut routes = HashMap::new();
        read_on(&mut link, &mut routes, &mut HashMap::new(), "r", &logitech("G502 X LS", 0xc547, slot(2, 0x408e, 2))).unwrap();
        calls.borrow_mut().clear();
        read_on(&mut link, &mut routes, &mut HashMap::new(), "r", &logitech("G502 X LS", 0xc547, slot(1, 0x408e, 2))).unwrap();
        assert!(calls.borrow().contains(&(1, 0)));
        assert_eq!(routes["r|16526"].device, 1);
    }

    #[test]
    fn the_receiver_itself_still_reads_its_first_device() {
        let calls = RefCell::new(Vec::new());
        let mut link = two_device_receiver(&calls, &[]);
        let receiver = logitech("USB Receiver", 0xc547, None);
        let reading = read_on(&mut link, &mut HashMap::new(), &mut HashMap::new(), "r", &receiver);
        assert_eq!(reading.map(|r| r.voltage_mv), Ok(Some(4141)));
        // 0x1004 and 0x1000 are looked for first, in slot 1 only.
        assert_eq!(*calls.borrow(), [(1, 0), (1, 0), (1, 0), (1, 7)]);
    }

    #[test]
    fn a_child_that_is_asleep_reads_as_not_answering() {
        let calls = RefCell::new(Vec::new());
        let mut link = two_device_receiver(&calls, &[2]);
        let mouse = logitech("G502 X LS", 0xc547, slot(2, 0x409f, 2));
        assert_eq!(read_on(&mut link, &mut HashMap::new(), &mut HashMap::new(), "r", &mouse), Err("device is not answering".to_string()));
        assert_eq!(*calls.borrow(), [(2, 0)]); // its own slot only, and once
    }

    /// A receiver where each slot answers the getFeature lookup in its own way.
    fn slots_answering<'a>(
        answers: &'a [(u8, Vec<u8>)],
    ) -> Fake<impl Sim + 'a> {
        fake(move |request, accept| match answers.iter().find(|(device, _)| *device == request[1]) {
            Some((_, frame)) => deliver(accept, frame),
            None => Err(SILENT.into()),
        })
    }

    #[test]
    fn a_refusal_outranks_off_and_off_outranks_silence() {
        let receiver = logitech("USB Receiver", 0xc548, None);
        let off = |device: u8| (device, pad(&[0x10, device, 0x8f, 0x00, 0x0b, 0x09], 20));
        let refused = |device: u8| (device, pad(&[0x11, device, 0xff, 0x00, 0x0b, 0x05], 20));
        // slot 1 silent, slot 2 off, slot 4 refused: the refusal is what is said.
        let answers = [off(2), refused(4)];
        let mut link = slots_answering(&answers);
        assert_eq!(read_on(&mut link, &mut HashMap::new(), &mut HashMap::new(), "r", &receiver), Err("device refused the request (error 5)".into()));
        // the order of the slots doesn't matter
        let answers = [refused(1), off(2)];
        let mut link = slots_answering(&answers);
        assert_eq!(read_on(&mut link, &mut HashMap::new(), &mut HashMap::new(), "r", &receiver), Err("device refused the request (error 5)".into()));
        // off beats silence
        let answers = [off(5)];
        let mut link = slots_answering(&answers);
        assert_eq!(read_on(&mut link, &mut HashMap::new(), &mut HashMap::new(), "r", &receiver), Err("device is off".into()));
        // every slot answers that it has no battery feature
        let none: Vec<(u8, Vec<u8>)> = (1..=6).map(|d| (d, long(&[0x11, d, 0, 0x0b], &[0]))).collect();
        let mut link = slots_answering(&none);
        assert_eq!(read_on(&mut link, &mut HashMap::new(), &mut HashMap::new(), "r", &receiver), Err("no battery feature found".into()));
    }

    #[test]
    fn a_device_on_its_cable_is_asked_directly_first() {
        let calls = RefCell::new(Vec::new());
        let mut link = fake(|request, accept| {
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            calls.borrow_mut().push((device, index));
            if device != DIRECT {
                return Err(SILENT.into());
            }
            if index == 0 {
                let at = if feature_asked(request) == 0x1000 { 4 } else { 0 };
                return deliver(accept, &long(&[0x11, device, 0, fn_sw], &[at]));
            }
            deliver(accept, &long(&[0x11, device, index, fn_sw], &[55, 40, 0]))
        });
        let cable = logitech("G913 TKL LIGHTSPEED Wireless RGB Mechanical Gaming Keyboard", 0xc343, None);
        let mut routes = HashMap::new();
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "k", &cable), Ok(Reading::new(55, false)));
        assert_eq!(*calls.borrow(), [(0xff, 0), (0xff, 0), (0xff, 4)]);
        assert_eq!(routes["k"].entry.feature, BATTERY_STATUS);
    }

    #[test]
    fn a_zero_level_is_not_a_reading_and_drops_the_route() {
        let level = Cell::new(0u8);
        let mut link = fake(|request, accept| {
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            if index == 0 {
                let at = if feature_asked(request) == 0x1004 { 6 } else { 0 };
                return deliver(accept, &long(&[0x11, device, 0, fn_sw], &[at]));
            }
            deliver(accept, &long(&[0x11, device, index, fn_sw], &[level.get(), 0, 0, 0]))
        });
        let mouse = logitech("G502 X LS", 0xc547, slot(2, 0x409f, 2));
        let mut routes = HashMap::new();
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "m", &mouse), Err("waiting for device to report".into()));
        assert!(routes.is_empty());
        level.set(42);
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "m", &mouse), Ok(Reading::new(42, false)));
        // A known route that answers 0 is dropped too, and the error is not looked past.
        level.set(0);
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "m", &mouse), Err("waiting for device to report".into()));
        assert!(routes.is_empty());
    }

    #[test]
    fn a_zero_while_charging_keeps_the_last_level() {
        // test/states-1223-brands.test.js 'Logitech 0x1000: 0 while charging keeps the last level'
        let status = Cell::new([90u8, 50, 0]);
        let mut link = fake(|request, accept| {
            if request[1] != 1 {
                return Err(SILENT.to_string());
            }
            let head = [0x11, 1, request[2], request[3]];
            if request[2] == 0 {
                return deliver(accept, &long(&head, &[if feature_asked(request) == BATTERY_STATUS { 8 } else { 0 }]));
            }
            deliver(accept, &long(&head, &status.get()))
        });
        let (mut routes, mut levels) = (HashMap::new(), HashMap::new());
        let receiver = logitech("USB Receiver", 0xc52b, None);
        assert_eq!(read_on(&mut link, &mut routes, &mut levels, "l", &receiver), Ok(Reading::new(90, false)));
        status.set([0, 0, 1]);
        assert_eq!(read_on(&mut link, &mut routes, &mut levels, "l", &receiver), Ok(Reading::new(90, true)));
        status.set([0, 0, 0]);
        assert_eq!(read_on(&mut link, &mut routes, &mut levels, "l", &receiver), Err("waiting for device to report".into()));
        status.set([0, 0, 1]);
        assert!(read_on(&mut link, &mut routes, &mut HashMap::new(), "l", &receiver).is_err(), "no level known yet");
    }

    #[test]
    fn a_channel_failure_on_a_known_route_reaches_the_poller() {
        let broken = Cell::new(false);
        let mut link = fake(|request, accept| {
            if broken.get() {
                return Err("Cannot write to hid device".into());
            }
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            if index == 0 {
                return deliver(accept, &long(&[0x11, device, 0, fn_sw], &[6]));
            }
            deliver(accept, &long(&[0x11, device, index, fn_sw], &[70, 0, 0, 0]))
        });
        let mouse = logitech("G502 X LS", 0xc547, slot(2, 0x409f, 2));
        let mut routes = HashMap::new();
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "m", &mouse), Ok(Reading::new(70, false)));
        broken.set(true);
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "m", &mouse), Err("Cannot write to hid device".into()));
        assert!(routes.is_empty());
    }

    // ---- identify (test/hidpp-identify.test.js) ----
    // The replies are what the G913 TKL sent on 2026-11-28, on its cable (c343, index 0xff) and
    // through the c547 receiver (slot 1): the same except for the device index byte. Its unit ID is
    // replaced here with a made-up one (12345678).

    const G913: &str = "logi:b35f408ec343:12345678";
    const G913_INFO: [u8; 16] = [0x05, 0x12, 0x34, 0x56, 0x78, 0x00, 0x0e, 0xb3, 0x5f, 0x40, 0x8e, 0xc3, 0x43, 0x04, 0x00, 0x00];

    fn cable() -> LogicalDevice {
        logitech("G913 TKL LIGHTSPEED Wireless RGB Mechanical Gaming Keyboard", 0xc343, None)
    }

    fn child() -> LogicalDevice {
        logitech("G913 TKL", 0xc547, slot(1, 0x408e, 1))
    }

    /// A keyboard with 0x0003 at feature index `info_index` that answers getDeviceInfo with `info`.
    fn keyboard<'a>(
        calls: &'a RefCell<Vec<(u8, u8)>>,
        info: &'a [u8],
        info_index: u8,
        silent: bool,
    ) -> Fake<impl Sim + 'a> {
        fake(move |request, accept| {
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            calls.borrow_mut().push((device, index));
            if silent {
                return Err(SILENT.into());
            }
            if index == 0 {
                let at = if feature_asked(request) == 0x0003 { info_index } else { 0 };
                return deliver(accept, &long(&[0x11, device, 0x00, fn_sw], &[at]));
            }
            if index == info_index && fn_sw >> 4 == 0 {
                return deliver(accept, &long(&[0x11, device, index, fn_sw], info));
            }
            Err(SILENT.into())
        })
    }

    #[test]
    fn identify_gives_the_g913_the_same_identity_on_its_cable_and_through_the_receiver() {
        let calls = RefCell::new(Vec::new());
        let mut link = keyboard(&calls, &G913_INFO, 0x02, false);
        assert_eq!(identify_via(&mut link, &cable()), Ok(Some(G913.into())));
        assert_eq!(identify_via(&mut link, &child()), Ok(Some(G913.into())));
        assert_eq!(calls.borrow().iter().map(|c| c.0).collect::<Vec<_>>(), [0xff, 0xff, 1, 1]);
    }

    #[test]
    fn identify_tells_two_units_of_one_model_apart() {
        let mut other = G913_INFO;
        other[4] = 0x79; // unit ID 12345679
        let calls = RefCell::new(Vec::new());
        let id = identify_via(&mut keyboard(&calls, &other, 0x02, false), &cable()).unwrap();
        assert_eq!(id.as_deref(), Some("logi:b35f408ec343:12345679"));
        assert_ne!(id.as_deref(), Some(G913));
    }

    #[test]
    fn identify_without_a_usable_unit_id_gives_none() {
        for unit in [[0u8; 4], [0xff; 4]] {
            let mut info = G913_INFO;
            info[1..5].copy_from_slice(&unit);
            let calls = RefCell::new(Vec::new());
            assert_eq!(identify_via(&mut keyboard(&calls, &info, 0x02, false), &cable()), Ok(None));
        }
    }

    #[test]
    fn identify_with_a_reply_too_short_for_the_unit_and_model_ids_gives_none() {
        // replyTo accepts any frame of 6 bytes or more, so the params can stop anywhere.
        let mut link = fake(|request, accept| {
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            if index == 0 {
                return deliver(accept, &long(&[0x11, device, 0x00, fn_sw], &[0x02]));
            }
            deliver(accept, &[0x11, device, index, fn_sw, 0x05, 0x01])
        });
        assert_eq!(identify_via(&mut link, &cable()), Ok(None));
        assert_eq!(identity_from_info(&G913_INFO[..12]), None); // modelId cut short
        assert_eq!(identity_from_info(&G913_INFO[..13]).as_deref(), Some(G913)); // 13 bytes are enough
    }

    #[test]
    fn identify_without_the_0003_feature_gives_none() {
        let calls = RefCell::new(Vec::new());
        assert_eq!(identify_via(&mut keyboard(&calls, &G913_INFO, 0, false), &cable()), Ok(None));
        assert_eq!(calls.borrow().iter().map(|c| c.1).collect::<Vec<_>>(), [0]); // getDeviceInfo is never sent
    }

    #[test]
    fn identify_on_a_silent_device_fails() {
        let calls = RefCell::new(Vec::new());
        let result = identify_via(&mut keyboard(&calls, &G913_INFO, 0x02, true), &child());
        assert!(result.unwrap_err().starts_with("timeout waiting"));
    }

    // test/hidpp-identify 'identify: a receiver card is never asked': a Unifying receiver holds
    // several devices and isn't split per device.
    #[test]
    fn identify_never_asks_a_receiver_card() {
        let calls = RefCell::new(Vec::new());
        let receiver_card = logitech("USB Receiver", 0xc52b, None);
        assert_eq!(identify_via(&mut keyboard(&calls, &G913_INFO, 0x02, false), &receiver_card), Ok(None));
        assert!(calls.borrow().is_empty());
    }

    // test/hidpp-identify 'the c547 receiver itself is never asked (its devices are split into
    // their own cards)'
    #[test]
    fn identify_never_asks_the_c547_receiver_itself() {
        let calls = RefCell::new(Vec::new());
        let receiver = logitech("USB Receiver", 0xc547, None);
        assert_eq!(identify_via(&mut keyboard(&calls, &G913_INFO, 0x02, false), &receiver), Ok(None));
        assert!(calls.borrow().is_empty());
    }

    /// The single-device Lightspeed receiver of issue #243 (G903): its card is the one mouse on it.
    fn single_receiver(product_id: u16) -> LogicalDevice {
        logitech("USB Receiver", product_id, None)
    }

    // test/hidpp-identify 'a single-device Lightspeed receiver (c539) gives the same identity as
    // the cable'
    #[test]
    fn identify_single_receiver_gives_the_cables_identity() {
        let calls = RefCell::new(Vec::new());
        let mut link = keyboard(&calls, &G913_INFO, 0x02, false);
        assert_eq!(identify_via(&mut link, &cable()), Ok(Some(G913.into())));
        assert_eq!(identify_via(&mut link, &single_receiver(0xc539)), Ok(Some(G913.into())));
        let devices: Vec<u8> = calls.borrow().iter().map(|c| c.0).collect();
        assert_eq!(devices, [0xff, 0xff, 1, 1], "the receiver asks slot 1");
    }

    // test/hidpp-identify 'a single-device receiver takes the first slot that answers'
    #[test]
    fn identify_single_receiver_takes_the_first_slot_that_answers() {
        let calls = RefCell::new(Vec::new());
        let inner_calls = RefCell::new(Vec::new());
        let mut inner = keyboard(&inner_calls, &G913_INFO, 0x02, false);
        let mut link = fake(|request, accept| {
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            calls.borrow_mut().push(device);
            if device == 1 {
                // receiver: unknown device
                return deliver(accept, &[0x10, device, 0x8f, index, fn_sw, 0x08, 0x00]);
            }
            inner.exchange(request, accept)
        });
        assert_eq!(identify_via(&mut link, &single_receiver(0xc53f)), Ok(Some(G913.into())));
        assert_eq!(*calls.borrow(), [1, 2, 2]);
    }

    // test/hidpp-identify 'a single-device receiver with its device off throws, so it is asked again
    // later'
    #[test]
    fn identify_single_receiver_with_its_device_off_fails() {
        let mut link = fake(|request, accept| {
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            deliver(accept, &[0x10, device, 0x8f, index, fn_sw, 0x09, 0x00])
        });
        let e = identify_via(&mut link, &single_receiver(0xc539)).unwrap_err();
        assert!(e.starts_with("device is off"), "{e}");
    }

    // test/hidpp-identify 'a single-device receiver whose device is silent throws'
    #[test]
    fn identify_single_receiver_whose_device_is_silent_fails() {
        let calls = RefCell::new(Vec::new());
        let e = identify_via(&mut keyboard(&calls, &G913_INFO, 0x02, true), &single_receiver(0xc539)).unwrap_err();
        assert!(e.starts_with("timeout waiting"), "{e}");
        assert_eq!(calls.borrow().iter().map(|c| c.0).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6], "every slot is asked");
    }

    // A failure that isn't how a call ended (the receiver unplugged) stops at once.
    #[test]
    fn identify_single_receiver_stops_on_a_channel_failure() {
        let calls = RefCell::new(0);
        let mut link = fake(|_, _| {
            *calls.borrow_mut() += 1;
            Err("could not read data from device".to_string())
        });
        assert_eq!(identify_via(&mut link, &single_receiver(0xc539)), Err("could not read data from device".into()));
        assert_eq!(*calls.borrow(), 1);
    }

    #[test]
    fn identity_from_info_reads_the_unit_id_at_1_to_4_and_the_model_id_at_7_to_12() {
        assert_eq!(identity_from_info(&G913_INFO).as_deref(), Some(G913));
        assert_eq!(identity_from_info(&[0x05, 0, 0, 0, 0, 0x00, 0x0e, 0xb3, 0x5f, 0x40, 0x8e, 0xc3, 0x43]), None);
        assert_eq!(identity_from_info(&[]), None);
    }

    // A mouse on receiver slot 2 laid out like the G502 X (0x0003 at index 02, 0x1004 at index 06).
    // The first request after `late_after` gets that request's late reply delivered before its own,
    // the way a reply that missed its 400 ms arrives during the next exchange on the channel.
    const MOUSE_INFO: [u8; 16] = [0x05, 0xaa, 0xbb, 0xcc, 0xdd, 0x00, 0x0e, 0x40, 0x9f, 0xc0, 0x98, 0x00, 0x00, 0x04, 0x00, 0x00];
    /// getFwInfo(0): type 1 (bootloader) "BL1".
    const MOUSE_FW: [u8; 8] = [0x01, 0x42, 0x4c, 0x31, 0x48, 0x00, 0x00, 0x14];
    /// 0x1004 getStatus: 78 %, good, discharging.
    const MOUSE_BATTERY: [u8; 4] = [78, 0x04, 0x00, 0x00];

    fn mouse() -> LogicalDevice {
        logitech("G502 X LS", 0xc547, slot(2, 0x409f, 2))
    }

    fn slow_mouse<'a>(
        mut late_after: impl FnMut(&[u8]) -> bool + 'a,
    ) -> Fake<impl Sim + 'a> {
        let mut late: Option<Vec<u8>> = None;
        fake(move |request, accept| {
            let (device, index, fn_sw) = (request[1], request[2], request[3]);
            let reply = |params: &[u8]| long(&[0x11, device, index, fn_sw], params);
            let own = match index {
                0 => Some(reply(&[match feature_asked(request) {
                    0x0003 => 0x02,
                    0x1004 => 0x06,
                    _ => 0x00,
                }])),
                0x02 => Some(reply(if fn_sw >> 4 == 0 { &MOUSE_INFO[..] } else { &MOUSE_FW[..] })),
                0x06 => Some(reply(if fn_sw >> 4 == 1 { &MOUSE_BATTERY[..] } else { &[0x0f, 0x03][..] })),
                _ => None,
            };
            if let Some(stale) = late.take() {
                if let Some(taken) = accept(&stale) {
                    return Ok(taken);
                }
            }
            if late_after(request) {
                late = own;
                return Err(SILENT.into());
            }
            match own {
                Some(own) => deliver(accept, &own),
                None => Err(SILENT.into()),
            }
        })
    }

    fn is_get_feature(request: &[u8], feature: u16) -> bool {
        request[2] == 0 && feature_asked(request) == feature
    }

    #[test]
    fn identifys_late_get_feature_reply_is_not_taken_as_the_battery_feature_index() {
        let mut once = true;
        let mut link = slow_mouse(|r| is_get_feature(r, 0x0003) && std::mem::replace(&mut once, false));
        assert!(identify_via(&mut link, &mouse()).unwrap_err().starts_with("timeout waiting"));
        assert_eq!(read_on(&mut link, &mut HashMap::new(), &mut HashMap::new(), "m", &mouse()), Ok(Reading::new(78, false)));
    }

    #[test]
    fn a_late_battery_get_feature_reply_is_not_taken_as_the_0003_index() {
        let mut once = true;
        let mut link = slow_mouse(|r| is_get_feature(r, 0x1004) && std::mem::replace(&mut once, false));
        assert!(read_on(&mut link, &mut HashMap::new(), &mut HashMap::new(), "m", &mouse()).is_err());
        assert_eq!(identify_via(&mut link, &mouse()).as_ref().map(|i| i.as_deref()), Ok(Some("logi:409fc0980000:aabbccdd")));
    }

    // ---- HID++ 1.0 battery registers (test/hidpp10.test.js, issue #529) ----

    /// A Unifying receiver whose devices give no HID++ 2.0 answer on the long collection; on the
    /// short one `slots` holds each slot's registers (any other slot is empty).
    fn hidpp10_receiver(slots: HashMap<u8, HashMap<u8, [u8; 3]>>, calls: Rc<RefCell<Vec<Vec<u8>>>>) -> impl FnMut(&[u8], Accept<'_>) -> Res<Answer> {
        move |request, accept| {
            calls.borrow_mut().push(request.to_vec());
            if request[0] == LONG {
                return Err(SILENT.to_string());
            }
            let (device, sub, register) = (request[1], request[2], request[3]);
            let frame = match slots.get(&device) {
                None => pad(&[0x10, device, 0x8f, sub, register, 0x08], 7), // unknown device
                Some(regs) => match regs.get(&register) {
                    None => pad(&[0x10, device, 0x8f, sub, register, 0x02], 7), // no such register
                    Some(p) => [&[0x10, device, sub, register][..], p].concat(),
                },
            };
            deliver(accept, &frame)
        }
    }

    fn unifying() -> LogicalDevice {
        test_device(LOGITECH, 0xc52b, "USB Receiver", &[(0xff00, 0x01), (0xff00, 0x02)])
    }

    #[test]
    fn hidpp10_register_0d_percent_and_the_status_nibble() {
        assert_eq!(parse_charge(&[50, 0, 0x30]), Reading::new(50, false));
        assert_eq!(parse_charge(&[70, 0, 0x50]), Reading::new(70, true));
        assert_eq!(parse_charge(&[95, 0, 0x90]), Reading::new(100, true));
    }

    #[test]
    fn hidpp10_register_07_level_steps_and_the_charging_flags() {
        assert_eq!(parse_level(&[5, 0x00, 0]), Reading::new(50, false));
        assert_eq!(parse_level(&[7, 0x00, 0]), Reading::new(90, false));
        assert_eq!(parse_level(&[3, 0x21, 0]), Reading::new(20, true));
        assert_eq!(parse_level(&[7, 0x22, 0]), Reading::new(100, true));
        // as Linux maps them
        assert_eq!(parse_level(&[6, 0x00, 0]), Reading::new(50, false));
        assert_eq!(parse_level(&[4, 0x00, 0]), Reading::new(20, false));
        assert_eq!(parse_level(&[2, 0x00, 0]), Reading::new(5, false));
        assert_eq!(parse_level(&[5, 0x24, 0]), Reading::new(50, true));
        assert_eq!(parse_level(&[5, 0x23, 0]), Reading::new(50, false));
        assert_eq!(parse_level(&[5, 0x26, 0]), Reading::new(100, true));
        assert_eq!(parse_level(&[0, 0x00, 0]), Reading::new(0, false));
    }

    #[test]
    fn a_hidpp10_device_on_a_unifying_receiver_is_read_through_register_0d_on_the_short_collection() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let mut link = fake(hidpp10_receiver(HashMap::from([(2, HashMap::from([(0x0d, [50, 0, 0x30])]))]), calls.clone()));
        let mut routes = HashMap::new();
        let d = unifying();
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "l", &d), Ok(Reading::new(50, false)));
        assert_eq!(calls.borrow().last().unwrap(), &vec![0x10, 2, 0x81, 0x0d, 0, 0, 0]);
        // the route is kept: the next read asks the register straight away
        calls.borrow_mut().clear();
        assert_eq!(read_on(&mut link, &mut routes, &mut HashMap::new(), "l", &d), Ok(Reading::new(50, false)));
        assert_eq!(calls.borrow().len(), 1);
    }

    #[test]
    fn a_device_without_register_0d_is_read_through_07_an_empty_receiver_is_off() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let mut link = fake(hidpp10_receiver(HashMap::from([(1, HashMap::from([(0x07, [5, 0x00, 0])]))]), calls.clone()));
        assert_eq!(read_on(&mut link, &mut HashMap::new(), &mut HashMap::new(), "l", &unifying()), Ok(Reading::new(50, false)));
        let mut empty = fake(hidpp10_receiver(HashMap::new(), calls));
        assert_eq!(read_on(&mut empty, &mut HashMap::new(), &mut HashMap::new(), "l", &unifying()), Err("device is off".into()));
    }

    #[test]
    fn an_error_answer_to_another_register_read_is_not_taken_for_this_one() {
        assert_eq!(register_reply(&[0x10, 2, 0x8f, 0x81, 0x07, 0x02, 0], 2, 0x0d), Ok(None));
        assert_eq!(register_reply(&[0x10, 3, 0x81, 0x0d, 50, 0, 0x30], 2, 0x0d), Ok(None));
        assert_eq!(register_reply(&[0x10, 2, 0x8f, 0x81, 0x0d, 0x09, 0], 2, 0x0d), Err("device is off".into()));
        assert_eq!(register_reply(&[0x10, 2, 0x81, 0x0d, 50, 0, 0x30], 2, 0x0d), Ok(Some(vec![50, 0, 0x30])));
    }
}
