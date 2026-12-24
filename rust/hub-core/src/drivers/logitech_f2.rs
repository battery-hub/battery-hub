//! Logitech G735 on its LIGHTSPEED dongle (046d:0ad8, issue #290), and the ASTRO A30 (9886:0062,
//! 0050 and 004f, issue #279), whose dongles send exactly the same frames (the scans show F2 reports
//! starting `f2 00 00 0c 1e 82 40` on 0xFF03/0x0001), so it is asked the same way; not yet confirmed
//! on an A30. Ported from src/main/hid/drivers/logitech-f2.js.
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
//!
//! An A30 also sends its battery by itself when it changes, for example when the charging cable goes
//! in or out. wattray (facuga7van, src/readers/centurion.rs) recorded it on a real 9886:0050:
//!
//! ```text
//! f2 00 00 0c 1e 82 40 00 00 f2 00 06 00 00 00 00 | 02 00  43 3c 02   byte 11 = 1 + the message's length
//! ```
//!
//! feature 2 (the battery), function 0, software id 0 (unasked), then the same `[level %] [level the G
//! app shows] [state]`: 67 %, charging. That program only listens; whether an A30 answers the question
//! isn't known, so for the ASTRO ids an event counts too. (upgrade-electron f381327)

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::Driver;
use super::tabled::HidPort;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

/// Vendor id -> the product ids read here.
const PRODUCTS: [(u16, &[u16]); 2] = [(0x046d, &[0x0ad8]), (ASTRO, &[0x0062, 0x0050, 0x004f])];
const ASTRO: u16 = 0x9886;
const REPORT: u8 = 0xf2;
/// Keeps the replies apart from G HUB's.
const SOFTWARE_ID: u8 = 0x0b;
const HEADER: [u8; 16] = [0xf2, 0x01, 0x05, 0x1e, 0xfa, 0x82, 0x40, 0xce, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00];
const BATTERY_FEATURE: [u8; 2] = [0x01, 0x04];
const REPLY_MS: u64 = 1000;
/// HID++ 2.0 error 5 to a getFeature: the headset doesn't know the feature. Any other error is the dongle
/// saying the headset is off (upgrade-electron 12ef53d).
const NO_SUCH_FEATURE: u8 = 0x05;
const NOT_ANSWERING: &str = "headset is not answering";
const READ_SLICE_MS: i32 = 100;
/// Byte 11 of a battery event: its 5 message bytes and 1.
const EVENT_LENGTH: u8 = 6;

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

/// The battery an A30 sends by itself, or `None`.
pub fn event_of(r: &[u8]) -> Option<Reading> {
    if r.len() < HEADER.len() + 5 || r[0] != REPORT || r[1] != 0x00 || r[9] != REPORT || r[10] != 0x00 {
        return None;
    }
    if r[11] != EVENT_LENGTH || r[16] != 0x02 || r[17] != 0x00 || r[19] > 100 {
        return None;
    }
    parse_battery(&r[18..21])
}

/// One call: write the request, read until its answer or 1 s passes (`Ok(None)`). `hear` sees every
/// frame, also the stale ones and those that aren't the answer.
fn call<P: HidPort + ?Sized>(hid: &mut P, path: &CStr, (index, function, params): (u8, u8, &[u8]), hear: &mut dyn FnMut(&[u8])) -> Res<Option<Reply>> {
    hid.read_queued(path)?.iter().for_each(|frame| hear(frame));
    hid.write(path, &request(index, function, params))?;
    let deadline = Instant::now() + Duration::from_millis(REPLY_MS);
    while Instant::now() < deadline {
        let frame = hid.read(path, READ_SLICE_MS)?;
        hear(&frame);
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
        None => return Err(NOT_ANSWERING.into()),
        Some(Reply::Data(data)) if data.first().is_some_and(|&i| i != 0) => data[0],
        Some(Reply::Error(code)) if code != NO_SUCH_FEATURE => return Err("headset is off".into()),
        Some(_) => return Err("headset has no battery feature".into()),
    };
    match call(index, 0, &[])? {
        Some(Reply::Data(data)) => parse_battery(&data).ok_or_else(|| "headset is off".to_string()),
        _ => Err("headset is off".into()),
    }
}

fn read<P: HidPort + ?Sized>(hid: &mut P, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    let path = channel.path.as_c_str();
    hid.acquire(path)?;
    let mut event = None; // the newest one since the last read
    let result = read_with(&mut |index, function, params| {
        call(hid, path, (index, function, params), &mut |frame| event = event_of(frame).or(event.take()))
    });
    match result {
        // One that answers questions doesn't need an older event.
        Err(e) if d.vendor_id == ASTRO && e == NOT_ANSWERING => event.ok_or_else(|| "waiting for the headset to send its level".into()),
        result => result,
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
        read(hid, d)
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
    fn asked(feature: Res<Option<Reply>>, battery: Res<Option<Reply>>) -> (Res<Reading>, Calls) {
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
        let (result, calls) = asked(data(&[0x07, 0x00]), data(&[87, 80, 0]));
        assert_eq!(result, Ok(Reading::new(87, false)));
        assert_eq!(calls, [(0, 0, vec![0x01, 0x04]), (0x07, 0, vec![])]);
        assert_eq!(asked(data(&[0x07, 0x00]), data(&[87, 80, 1])).0, Ok(Reading::new(87, true)));
    }

    #[test]
    fn what_each_failure_means() {
        let failed = |feature, battery| asked(feature, battery).0;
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

    // ---- test/check-1224.test.js: the A30's three dongles and its own battery message (#279) ----

    fn f2(hex: &str) -> Vec<u8> {
        let mut b: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        b.resize(271, 0);
        b
    }

    /// wattray's recording: 67 %, charging.
    const BATTERY: &str = "f200000c1e82400000f20006000000000200433c02";
    /// The three frames of the scan in #279 (9886:0050): none of them is the battery.
    const OTHERS: [&str; 3] =
        ["f200000c1e82400000f200080000000009000200000100", "f200000c1e82400000f20004000000000a000a", "f200000c1e82400000f200050000000007001f01"];

    fn a30(vendor: u16, product: u16) -> LogicalDevice {
        test_device(vendor, product, "ASTRO A30", &[(0x0c, 1), (0xff03, 3), (0xff03, 2), (0xff03, 1), (0xff00, 1)])
    }

    /// What the dongle has sent, and its answer to a write.
    struct Dongle<F>(std::collections::VecDeque<Vec<u8>>, F);

    impl<F: Fn(&[u8]) -> Option<Vec<u8>>> HidPort for Dongle<F> {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            std::thread::sleep(Duration::from_millis(1));
            Ok(self.0.pop_front().unwrap_or_default())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(self.0.drain(..).collect())
        }
        fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.0.extend((self.1)(bytes));
            Ok(bytes.len())
        }
        fn get_feature_report(&mut self, _path: &CStr, _report_id: u8, _length: usize) -> Res<Vec<u8>> {
            panic!("no feature reports here")
        }
        fn send_feature_report(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<()> {
            panic!("no feature reports here")
        }
    }

    fn read_a30(vendor: u16, frames: &[&str], answer: impl Fn(&[u8]) -> Option<Vec<u8>>) -> Res<Reading> {
        read(&mut Dongle(frames.iter().map(|f| f2(f)).collect(), answer), &a30(vendor, if vendor == ASTRO { 0x0050 } else { 0x0ad8 }))
    }

    #[test]
    fn all_three_a30_dongles_go_to_the_driver_not_confirmed_yet() {
        for product in [0x0062, 0x0050, 0x004f] {
            assert_eq!(crate::drivers::detect(&a30(ASTRO, product)).map(|d| d.id()), Some("logitech-f2"));
            assert!(crate::unconfirmed::IDS.contains(&format!("9886:{product:04x}").as_str()));
        }
    }

    #[test]
    fn only_the_battery_event_counts() {
        assert_eq!(event_of(&f2(BATTERY)), Some(Reading::new(67, true)));
        assert_eq!(event_of(&f2("f200000c1e82400000f20006000000000200505000")), Some(Reading::new(80, false)));
        for other in OTHERS {
            assert_eq!(event_of(&f2(other)), None);
        }
        assert_eq!(event_of(&f2("f200000c1e82400000f20006000000000210433c02")), None, "another function");
        assert_eq!(event_of(&f2("f200000c1e82400000f20006000000000200000000")), None, "zeros are not a level");
        assert_eq!(event_of(&f2("f200000c1e82400000f2000600000000020065c802")), None);
        assert_eq!(event_of(&[]), None);
    }

    #[test]
    fn a_silent_a30_shows_what_it_sent_and_waits_when_it_sent_nothing() {
        assert_eq!(read_a30(ASTRO, &[OTHERS[0], BATTERY, OTHERS[1]], |_| None), Ok(Reading::new(67, true)));
        assert_eq!(read_a30(ASTRO, &OTHERS, |_| None), Err("waiting for the headset to send its level".into()));
        assert_eq!(read_a30(0x046d, &[BATTERY], |_| None), Err("headset is not answering".into()), "the G735 as before");
    }

    #[test]
    fn an_answer_beats_an_event_and_one_that_says_it_is_off_is_off() {
        let answer = |hex: &str| Some(f2(&format!("f200000c1e82400000f2000600000000{hex}")));
        assert_eq!(read_a30(ASTRO, &[BATTERY], |b| answer(if b[16] == 0 { "000b0200" } else { "020b323200" })), Ok(Reading::new(50, false)));
        assert_eq!(read_a30(ASTRO, &[BATTERY], |_| answer("ff000b09")), Err("headset is off".into()));
    }
}
