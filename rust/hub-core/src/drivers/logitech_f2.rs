//! Logitech G735 on its LIGHTSPEED dongle (046d:0ad8, issue #290), and the ASTRO A30 (9886:0062,
//! issue #279), whose dongle sends exactly the same frames (both scans show F2 reports starting
//! `f2 00 00 0c 1e 82 40` on 0xFF03/0x0001), so it is asked the same way; not yet confirmed on an
//! A30. Ported from src/main/hid/drivers/logitech-f2.js.
//!
//! The dongle has no classic HID++ collection. The headset is reached through report F2 on
//! 0xFF03/0x0001 (271 bytes each way), which wraps HID++ 2.0 messages after a 16-byte header:
//!
//! ```text
//! request  F2 01 05 1E FA 82 40 CE 00 00 00 20 00 00 00 00 | index  fn<<4|sw  params...
//! reply    F2 00 .. (16 bytes)                              | index  fn<<4|sw  data...
//! error    F2 00 .. (16 bytes)                              | FF  index  fn<<4|sw  code
//! ```
//!
//! The root feature (index 0) getFeature(0x0104, the battery feature) gives the battery's index;
//! its function 0 answers `[level %] [next level] [state]`, state 1 or 2 = charging. Only these two
//! reads are sent. Facts from TaskbarVitals (symNistaken, src/drivers/logitech_g735.cpp, from a
//! USB capture of G HUB, checked on the headset) and Wireless-Device-Battery-Monitor
//! (logitech_g735.rs); code our own.

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

/// Vendor id -> the product ids read here.
const PRODUCTS: [(u16, &[u16]); 2] = [(0x046d, &[0x0ad8]), (0x9886, &[0x0062])];
const REPORT: u8 = 0xf2;
/// Keeps the replies apart from G HUB's.
const SOFTWARE_ID: u8 = 0x0b;
const HEADER: [u8; 16] = [0xf2, 0x01, 0x05, 0x1e, 0xfa, 0x82, 0x40, 0xce, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00];
const BATTERY_FEATURE: [u8; 2] = [0x01, 0x04];
const REPLY_MS: u64 = 1000;
/// HID++ 2.0 error 5 to a getFeature: the headset doesn't know the feature. Any other error is the dongle
/// saying the headset is off (upgrade-electron 12ef53d).
const NO_SUCH_FEATURE: u8 = 0x05;
const READ_SLICE_MS: i32 = 100;

pub struct LogitechF2;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff03 && c.usage == 0x01)
}

/// The header, then the wrapped HID++ message. Shorter than the report: hidapi pads it to the
/// collection's own length.
pub fn request(index: u8, function: u8, params: &[u8]) -> Vec<u8> {
    let mut bytes = HEADER.to_vec();
    bytes.extend_from_slice(&[index, (function << 4) | SOFTWARE_ID]);
    bytes.extend_from_slice(params);
    bytes
}

/// What came back for one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The answer's data, after the index and function bytes.
    Data(Vec<u8>),
    /// The call was answered with this HID++ error code.
    Error(u8),
}

/// The answer to `(index, function)`, its error, or `None` for any other frame (our own request
/// read back starts F2 01 and is never an answer).
pub fn reply_to(r: &[u8], index: u8, function: u8) -> Option<Reply> {
    if r.len() < HEADER.len() + 4 || r[0] != REPORT || r[1] != 0x00 {
        return None;
    }
    let m = &r[HEADER.len()..];
    let fn_sw = (function << 4) | SOFTWARE_ID;
    if m[0] == index && m[1] == fn_sw {
        return Some(Reply::Data(m[2..].to_vec()));
    }
    if m[0] == 0xff && m[1] == index && m[2] == fn_sw {
        return Some(Reply::Error(m[3]));
    }
    None
}

/// `[level %] [next level] [state]`; a level outside 1-100 is no reading.
pub fn parse_battery(data: &[u8]) -> Option<Reading> {
    let level = *data.first()?;
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Reading::new(level, matches!(data.get(2), Some(1 | 2))))
}

/// One call: drop stale reports, write the request, read until its answer or 1 s passes
/// (`Ok(None)`).
fn call(hid: &mut Hid, path: &CStr, index: u8, function: u8, params: &[u8]) -> Res<Option<Reply>> {
    hid.read_queued(path)?;
    hid.write(path, &request(index, function, params))?;
    let deadline = Instant::now() + Duration::from_millis(REPLY_MS);
    while Instant::now() < deadline {
        let frame = hid.read(path, READ_SLICE_MS)?;
        if let Some(reply) = reply_to(&frame, index, function) {
            return Ok(Some(reply));
        }
    }
    Ok(None)
}

/// `call(index, function, params)`: one call's reply, `None` when none came in time.
type Call<'a> = &'a mut dyn FnMut(u8, u8, &[u8]) -> Res<Option<Reply>>;

/// The battery feature's index, then its level. Tests stand in for the headset through `call`.
fn read_with(call: Call<'_>) -> Res<Reading> {
    let index = match call(0x00, 0, &BATTERY_FEATURE)? {
        None => return Err("headset is not answering".into()),
        Some(Reply::Data(data)) if data.first().is_some_and(|&i| i != 0) => data[0],
        Some(Reply::Error(code)) if code != NO_SUCH_FEATURE => return Err("headset is off".into()),
        Some(_) => return Err("headset has no battery feature".into()),
    };
    match call(index, 0, &[])? {
        Some(Reply::Data(data)) => parse_battery(&data).ok_or_else(|| "headset is off".to_string()),
        _ => Err("headset is off".into()),
    }
}

impl Driver for LogitechF2 {
    fn id(&self) -> &'static str {
        "logitech-f2"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        PRODUCTS.iter().any(|(vendor, products)| *vendor == d.vendor_id && products.contains(&d.product_id))
            && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        let path = channel.path.as_c_str();
        hid.acquire(path)?;
        read_with(&mut |index, function, params| call(hid, path, index, function, params))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;

    // ---- test/scan-1129.test.js ----

    #[test]
    fn the_g735_and_a30_dongles_go_to_this_driver() {
        let g735 = test_device(0x046d, 0x0ad8, "", &[(0x0c, 1), (0xff03, 3), (0xff03, 2), (0xff03, 1), (0xff00, 1)]);
        let a30 = test_device(0x9886, 0x0062, "", &[(0xff03, 1), (0xff00, 1), (0x0c, 1)]);
        assert_eq!(crate::drivers::detect(&g735).map(|d| d.id()), Some("logitech-f2"));
        assert_eq!(crate::drivers::detect(&a30).map(|d| d.id()), Some("logitech-f2"));
        assert!(LogitechF2.matches(&g735));
        assert_eq!(channel_of(&g735).map(|c| c.path_str()), Some("p3".to_string()));
        // the F2 collection is needed, and only these two products
        assert!(!LogitechF2.matches(&test_device(0x046d, 0x0ad8, "", &[(0x0c, 1), (0xff03, 2), (0xff00, 1)])));
        assert!(!LogitechF2.matches(&test_device(0x046d, 0x0062, "", &[(0xff03, 1)])));
        assert!(!LogitechF2.matches(&test_device(0x9886, 0x0ad8, "", &[(0xff03, 1)])));
    }

    #[test]
    fn the_f2_frames_and_the_battery_answer() {
        assert_eq!(request(0, 0, &[0x01, 0x04])[16..], [0x00, 0x0b, 0x01, 0x04]);
        let mut r = vec![0u8; 271];
        r[0] = 0xf2;
        r[16..21].copy_from_slice(&[0x02, 0x0b, 41, 40, 0x01]);
        let Some(Reply::Data(data)) = reply_to(&r, 2, 0) else { panic!("no answer") };
        assert_eq!(parse_battery(&data), Some(Reading::new(41, true)));
        assert_eq!(reply_to(&r, 3, 0), None);
        r[16..19].copy_from_slice(&[0xff, 0x02, 0x0b]);
        assert_eq!(reply_to(&r, 2, 0), Some(Reply::Error(40)));
        // A frame from the G735 scan (#290) answers index 10 function 1 only, and our own request
        // read back (F2 01 ...) is never an answer.
        let mut seen = vec![0xf2, 0, 0, 0x0c, 0x1e, 0x82, 0x40, 0, 0, 0xf2, 0, 0x13, 0, 0, 0, 0, 0x10, 0x1b, 0xb0, 0x65];
        seen.resize(271, 0);
        assert_eq!(reply_to(&seen, 0x10, 0), None);
        assert_eq!(reply_to(&seen, 0x10, 1), Some(Reply::Data([vec![0xb0, 0x65], vec![0; 251]].concat())));
        let mut own = request(2, 0, &[]);
        own.resize(271, 0);
        assert_eq!(reply_to(&own, 2, 0), None);
    }

    #[test]
    fn short_frames_and_odd_levels() {
        assert_eq!(request(2, 0, &[]).len(), 18);
        assert_eq!(reply_to(&[], 2, 0), None);
        let mut r = vec![0u8; 19];
        r[0] = 0xf2;
        r[16] = 0x02;
        r[17] = 0x0b;
        assert_eq!(reply_to(&r, 2, 0), None); // 19 bytes: one short of index, function and two data bytes
        r.push(55);
        assert_eq!(reply_to(&r, 2, 0), Some(Reply::Data(vec![0, 55])));
        assert_eq!(parse_battery(&[]), None);
        assert_eq!(parse_battery(&[0, 0, 1]), None);
        assert_eq!(parse_battery(&[101, 0, 0]), None);
        assert_eq!(parse_battery(&[100]), Some(Reading::new(100, false)));
        assert_eq!(parse_battery(&[64, 0, 2]), Some(Reading::new(64, true)));
        assert_eq!(parse_battery(&[64, 0, 3]), Some(Reading::new(64, false)));
    }

    // ---- the two reads and what each failure means ----

    fn data(bytes: &[u8]) -> Res<Option<Reply>> {
        Ok(Some(Reply::Data(bytes.to_vec())))
    }

    /// (index, function, params) of each call sent.
    type Calls = Vec<(u8, u8, Vec<u8>)>;

    /// Answers the getFeature call with `feature` and the battery call with `battery`, and logs the calls.
    fn read(feature: Res<Option<Reply>>, battery: Res<Option<Reply>>) -> (Res<Reading>, Calls) {
        let mut calls = Vec::new();
        let (mut feature, mut battery) = (Some(feature), Some(battery));
        let result = read_with(&mut |index, function, params| {
            calls.push((index, function, params.to_vec()));
            if index == 0 { feature.take().unwrap() } else { battery.take().unwrap() }
        });
        (result, calls)
    }

    #[test]
    fn the_battery_index_then_the_level() {
        let (result, calls) = read(data(&[0x07, 0x00]), data(&[87, 80, 0]));
        assert_eq!(result, Ok(Reading::new(87, false)));
        assert_eq!(calls, [(0, 0, vec![0x01, 0x04]), (0x07, 0, vec![])]);
        assert_eq!(read(data(&[0x07, 0x00]), data(&[87, 80, 1])).0, Ok(Reading::new(87, true)));
    }

    #[test]
    fn what_each_failure_means() {
        let failed = |feature, battery| read(feature, battery).0;
        assert_eq!(failed(Ok(None), data(&[50])), Err("headset is not answering".into()));
        assert_eq!(failed(Ok(Some(Reply::Error(5))), data(&[50])), Err("headset has no battery feature".into()));
        assert_eq!(failed(Ok(Some(Reply::Error(4))), data(&[50])), Err("headset is off".into()));
        assert_eq!(failed(data(&[0x00, 0x00]), data(&[50])), Err("headset has no battery feature".into()));
        assert_eq!(failed(data(&[0x07, 0x00]), Ok(None)), Err("headset is off".into()));
        assert_eq!(failed(data(&[0x07, 0x00]), Ok(Some(Reply::Error(5)))), Err("headset is off".into()));
        assert_eq!(failed(data(&[0x07, 0x00]), data(&[0, 0, 0])), Err("headset is off".into()));
        // A failing channel reaches the poller as it is.
        assert_eq!(failed(Err("Cannot write to hid device".into()), data(&[50])), Err("Cannot write to hid device".into()));
        assert_eq!(failed(data(&[0x07, 0x00]), Err("could not read data from device".into())), Err("could not read data from device".into()));
    }
}
