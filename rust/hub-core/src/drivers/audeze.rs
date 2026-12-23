//! Audeze Maxwell and Maxwell 2, Skullcandy's PLYR / Crusher PLYR 720, and the Turtle Beach
//! Stealth 500P dongle. Port of
//! src/main/hid/drivers/audeze.js (upgrade-electron). Protocol recovered by HeadsetControl from
//! Audeze's own app.
//!
//! Reports are 62 bytes: <report id> <fragment length> <route> <fragment...>. Fragments form a
//! stream of messages: 05 <type> <length lo> <length hi> <body...>. Asking for the battery gets
//! an acknowledgement, then a result: 05 5D 05 00 D6 0C 00 00 <percent>.
//!
//! Replies only arrive through HidD_GetInputReport. The Electron app did the exchange in a
//! PowerShell script (src/main/hid/input-report.ps1) and gave it 6 s; here it is the same calls,
//! on a handle of its own like the script's (hid.rs `OwnHandle`), with the script's lengths,
//! timing and time limit: write the 62-byte request, then for 2.5 s ask for input report 7 every
//! 50 ms, keeping each report whose fragment length (byte 1) is not 0.

use std::cmp::Reverse;
use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::exchange::{pad, sleep_ms};
use super::Driver;
use crate::hid::{OwnFailure, OwnHandle};
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

/// Maxwell and Maxwell 2, PC and Xbox; 4b1e is the Xbox Maxwell on USB-C and 4ba9 the Maxwell 2
/// ANC dongle (HeadsetControl PRs #642, #644, both checked on hardware).
const AUDEZE: u16 = 0x3329;
const AUDEZE_PRODUCTS: [u16; 6] = [0x4b19, 0x4b18, 0x4b29, 0x4b28, 0x4b1e, 0x4ba9];
/// The Xbox Maxwell on its own USB-C cable, where it always charges.
const XBOX_ON_ITS_CABLE: u16 = 0x4b1e;
/// Skullcandy's PLYR (34f0:3210) and Crusher PLYR 720 (34f0:5310) speak the same Airoha RACE
/// framing (HaloBattery skullcandy.py, capture of 70 % = Skull-HQ; patalbansishashank/Headroom on
/// the author's PLYR 720).
const SKULLCANDY: u16 = 0x34f0;
const SKULLCANDY_PRODUCTS: [u16; 2] = [0x3210, 0x5310];
/// The Turtle Beach Stealth 500P dongle (10f5:2280, issue #510) too: GhouI's tb-battery reader
/// sends these bytes on its FF13 collection and reads 05 5D 05 00 D6 0C 00 00 <percent> back from
/// input report 7; the reporter's scan has that collection and caught nothing, as a pulled reply
/// would. Swarm II itself wasn't read; its owner confirmed the level on 2.1.1. (upgrade-electron
/// cd2bc8a, ac4d166)
/// The Stealth 600 Gen 3 transmitters (issue #542): Swarm II's own device list (Device_Json 0.0.0.37)
/// puts 223c (600X Gen 3, white Xbox), 2232 (black Xbox), 2275 (purple Xbox), 224c and 225a (PC)
/// and 2238, 2242 (PlayStation) on one plugin, STEALTH_600. Jcbeleno/tb-stealth600 (tb600.py, from
/// Swarm II's STEALTH_600.dll) reads the 224c with exactly this request and takes the level only
/// when the status byte is 0. They are the same kind of Airoha dongle (AB1565_ULL2_DONGLE in Turtle
/// Beach's own firmware files, per AryanRogye/stealth600x-tx-recovery), RACE on output report 6,
/// replies on input report 7, as here. Not confirmed on hardware yet. (upgrade-electron cd9b495,
/// c414d8a)
const TURTLE_BEACH: u16 = 0x10f5;
const TURTLE_BEACH_PRODUCTS: [u16; 8] = [0x2280, 0x223c, 0x2232, 0x2275, 0x224c, 0x225a, 0x2238, 0x2242];

/// The Alienware Pro Wireless Headset a529: the same question, 58 % on hardware in two projects (xeno-control,
/// maxwin). The AW920H a515 has its own ([`parse_aw920`]). (upgrade-electron 45c0635)
const ALIENWARE: u16 = 0x413c;
const AW920H: u16 = 0xa515;
const ALIENWARE_PRODUCTS: [u16; 2] = [0xa529, AW920H];

const REPORT_OUT: u8 = 0x06;
const REPORT_SIZE: usize = 62;
const ROUTE_HEADSET: u8 = 0x80;
const FRAGMENT_OFFSET: usize = 3;
const MARKER: u8 = 0x05;
const TYPE_RESPONSE: u8 = 0x5b;
const TYPE_RESULT: u8 = 0x5d;
const CMD: [u8; 2] = [0xd6, 0x0c];
/// input-report.ps1 was run with input report id 7 and its default listen time.
const INPUT_REPORT_ID: u8 = 7;
const LISTEN: Duration = Duration::from_millis(2500);
/// The script's pause before each HidD_GetInputReport.
const ASK_EVERY_MS: u64 = 50;
/// The Electron app stopped input-report.ps1 after this long (SCRIPT_TIMEOUT_MS).
const SCRIPT_TIMEOUT: Duration = Duration::from_millis(6000);
/// What the Electron app reported for any failure of the script (open, write or its timeout).
const COULD_NOT_READ: &str = "could not read device";

/// The collection HeadsetControl uses.
const COMMAND_PAGE: u16 = 0xff13;
const COMMAND_USAGE: u16 = 0x01;

pub struct Audeze;

fn products(vendor_id: u16) -> &'static [u16] {
    match vendor_id {
        AUDEZE => &AUDEZE_PRODUCTS,
        SKULLCANDY => &SKULLCANDY_PRODUCTS,
        TURTLE_BEACH => &TURTLE_BEACH_PRODUCTS,
        ALIENWARE => &ALIENWARE_PRODUCTS,
        _ => &[],
    }
}

/// The command collection first, then any other vendor collection in case a model differs, then
/// the rest (JS sort is stable, so ties keep Windows' order).
fn preference(c: &Channel) -> u8 {
    if c.usage_page == COMMAND_PAGE && c.usage == COMMAND_USAGE {
        2
    } else {
        u8::from(c.usage_page >= 0xff00)
    }
}

/// The collections to try, best first.
pub fn candidates(d: &LogicalDevice) -> Vec<&Channel> {
    let mut channels: Vec<&Channel> = d.channels.iter().collect();
    channels.sort_by_key(|c| Reverse(preference(c)));
    channels
}

/// The battery request: report 0x06, fragment length, route to the headset, then the message
/// 05 5A 03 00 D6 0C 00; 62 bytes.
pub fn build_request() -> Vec<u8> {
    let body = [CMD[0], CMD[1], 0x00];
    let mut message = vec![MARKER, 0x5a, body.len() as u8, 0x00];
    message.extend_from_slice(&body);
    let mut report = vec![REPORT_OUT, message.len() as u8, ROUTE_HEADSET];
    report.extend_from_slice(&message);
    pad(&report, REPORT_SIZE)
}

fn is_aw920(d: &LogicalDevice) -> bool {
    d.vendor_id == ALIENWARE && d.product_id == AW920H
}

/// Alienware AW920H (krisgfx9 alienware.cpp, HaloBattery; on hardware): 06 C0 0A, answered in input report 7
/// by 07 C0 0A 09 00 <1 charging in 7> .. level at 6 (at 11 when byte 8 is 1), 13 = XOR of bytes 3-12.
pub fn parse_aw920(reports: &[Vec<u8>]) -> Option<Reading> {
    reports.iter().find_map(|f| {
        if f.len() < 14 || f[1] != 0xc0 || f[2] != 0x0a || f[13] != f[3..13].iter().fold(0, |x, b| x ^ b) {
            return None;
        }
        let level = if f[8] == 1 { f[11] } else { f[6] };
        (1..=100).contains(&level).then(|| Reading::new(level, f[7] == 1))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parsed {
    /// The battery result (charging unknown).
    Level(Reading),
    /// The headset refused the request, or has no level to give yet (JS `{ off: true }`).
    Off,
}

/// Walks the reports' message stream for the battery result.
pub fn parse_reports(reports: &[Vec<u8>]) -> Option<Parsed> {
    let mut stream: Vec<u8> = Vec::new();
    for report in reports {
        let length = report.get(1).copied().unwrap_or(0) as usize;
        if length > 0 {
            let fragment = report.get(FRAGMENT_OFFSET..).unwrap_or(&[]);
            stream.extend_from_slice(&fragment[..length.min(fragment.len())]);
        }
    }
    let mut i = 0;
    while i + 4 <= stream.len() {
        if stream[i] != MARKER {
            i += 1;
            continue;
        }
        let kind = stream[i + 1];
        let size = stream[i + 2] as usize | ((stream[i + 3] as usize) << 8);
        let body = &stream[i + 4..(i + 4 + size).min(stream.len())];
        if body.first() == Some(&CMD[0]) && body.get(1) == Some(&CMD[1]) {
            // The level only with status byte 0, as tb600.py takes it (upgrade-electron c414d8a).
            if kind == TYPE_RESULT && body.len() >= 5 && body[2] == 0x00 {
                // 0 % just after the headset comes on is "not measured yet" (HaloBattery, WDBM), and over
                // 100 is no level (upgrade-electron 12ef53d).
                return Some(if (1..=100).contains(&body[4]) { Parsed::Level(Reading::level(body[4])) } else { Parsed::Off });
            }
            // JS `body[2] !== 0x00` is also true when the body stops after the command.
            if kind == TYPE_RESPONSE && body.get(2) != Some(&0x00) {
                return Some(Parsed::Off);
            }
        }
        i += 4 + size;
    }
    None
}

/// input-report.ps1: one request out, the input reports that came back. Behind a trait so the
/// tests can script it.
trait InputExchange {
    fn exchange(&mut self, path: &CStr, request: &[u8]) -> Res<Vec<Vec<u8>>>;
}

/// The script's report buffer is always 62 bytes (zeros past what the device filled in), and a
/// report counts when its fragment length is not 0.
fn kept(report: &[u8]) -> Option<Vec<u8>> {
    let report = pad(report, REPORT_SIZE);
    (report[1] > 0).then_some(report)
}

/// The script itself, on a handle of its own: the app's handles on the headset are left alone.
struct Live;

impl InputExchange for Live {
    fn exchange(&mut self, path: &CStr, request: &[u8]) -> Res<Vec<Vec<u8>>> {
        // The script copies the request into a 62-byte buffer and writes all of it.
        let mut out = vec![0u8; REPORT_SIZE];
        let n = request.len().min(REPORT_SIZE);
        out[..n].copy_from_slice(&request[..n]);
        // The collection can't be opened, doesn't take the request, or the time runs out.
        let mut own = OwnHandle::open(path, SCRIPT_TIMEOUT).map_err(|_| COULD_NOT_READ.to_string())?;
        own.write(&out).map_err(|_| COULD_NOT_READ.to_string())?;
        let stop_at = Instant::now() + LISTEN;
        let mut reports = Vec::new();
        while Instant::now() < stop_at {
            sleep_ms(ASK_EVERY_MS);
            match own.get_input_report(INPUT_REPORT_ID, REPORT_SIZE) {
                Ok(report) => reports.extend(kept(&report)),
                // Past its time the script was killed, and what it had printed was dropped.
                Err(OwnFailure::TimedOut) => return Err(COULD_NOT_READ.into()),
                // A failed ask is skipped, as the script does.
                Err(_) => {}
            }
        }
        Ok(reports)
    }
}

fn read(x: &mut impl InputExchange, d: &LogicalDevice) -> Res<Reading> {
    let mut last_error = "no command channel".to_string();
    let request = if is_aw920(d) { pad(&[REPORT_OUT, 0xc0, 0x0a], REPORT_SIZE) } else { build_request() };
    for channel in candidates(d) {
        let reports = match x.exchange(channel.path.as_c_str(), &request) {
            Ok(reports) => reports,
            Err(e) => {
                last_error = e; // this collection doesn't take the request
                continue;
            }
        };
        let parsed = if is_aw920(d) { parse_aw920(&reports).map(Parsed::Level) } else { parse_reports(&reports) };
        return match parsed {
            Some(Parsed::Level(reading)) if d.product_id == XBOX_ON_ITS_CABLE => Ok(Reading { charging: Some(true), ..reading }),
            Some(Parsed::Level(reading)) => Ok(reading),
            // Only the command collection takes the request, and the headset does not answer there
            // while it is switched off (HeadsetControl reads the silence the same way).
            _ => Err("headset is off".into()),
        };
    }
    Err(last_error)
}

impl Driver for Audeze {
    fn id(&self) -> &'static str {
        "audeze"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        products(d.vendor_id).contains(&d.product_id)
    }

    fn read_battery(&self, _hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read(&mut Live, d)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;
    use crate::device::test_device;
    use crate::drivers;

    fn device(vendor_id: u16, product_id: u16, channels: &[(&str, u16, u16)]) -> LogicalDevice {
        let mut d = test_device(vendor_id, product_id, "Audeze Maxwell", &[]);
        d.channels = channels
            .iter()
            .map(|(path, page, usage)| Channel { path: CString::new(*path).unwrap(), usage_page: *page, usage: *usage, interface: 3 })
            .collect();
        d
    }

    #[test]
    fn audeze_request_matches_the_documented_bytes() {
        let report = build_request();
        assert_eq!(report.len(), 62);
        assert_eq!(report[..10], [0x06, 7, 0x80, 0x05, 0x5a, 3, 0, 0xd6, 0x0c, 0x00]);
        assert!(report[10..].iter().all(|b| *b == 0));
    }

    #[test]
    fn audeze_finds_the_battery_in_the_message_stream_even_split_across_reports() {
        let ack = [0x07, 7, 0x80, 0x05, 0x5b, 3, 0, 0xd6, 0x0c, 0x00];
        let result = pad(&[0x07, 9, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 87], 62);
        assert_eq!(parse_reports(&[pad(&ack, 62), result]), Some(Parsed::Level(Reading::level(87))));
        assert_eq!(parse_reports(&[pad(&[0x07, 7, 0x80, 0x05, 0x5b, 3, 0, 0xd6, 0x0c, 0x05], 62)]), Some(Parsed::Off));
        assert_eq!(parse_reports(&[pad(&ack, 62)]), None);
        assert_eq!(parse_reports(&[pad(&[0x07, 0, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 87], 62)]), None);
        let split = [pad(&[0x07, 5, 0x80, 0x05, 0x5d, 5, 0, 0xd6], 62), pad(&[0x07, 4, 0x80, 0x0c, 0, 0, 42], 62)];
        assert_eq!(parse_reports(&split), Some(Parsed::Level(Reading::level(42))));
    }

    #[test]
    fn audeze_parse_edge_cases() {
        // Over 100 is no level (upgrade-electron 12ef53d).
        let high = pad(&[0x07, 9, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 120], 62);
        assert_eq!(parse_reports(&[high]), Some(Parsed::Off));
        // A result too short to hold the level is not one.
        let short = pad(&[0x07, 8, 0x80, 0x05, 0x5d, 4, 0, 0xd6, 0x0c, 0, 0], 62);
        assert_eq!(parse_reports(&[short]), None);
        // A response that stops right after the command reads as a refusal (JS undefined !== 0).
        let cut = pad(&[0x07, 6, 0x80, 0x05, 0x5b, 2, 0, 0xd6, 0x0c], 62);
        assert_eq!(parse_reports(&[cut]), Some(Parsed::Off));
        // Another command's result is skipped, and the stream goes on after it.
        let other = [0x05, 0x5d, 5, 0, 0xd7, 0x0c, 0, 0, 50, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 33];
        let mut report = vec![0x07, other.len() as u8, 0x80];
        report.extend_from_slice(&other);
        assert_eq!(parse_reports(&[pad(&report, 62)]), Some(Parsed::Level(Reading::level(33))));
        // Fragment lengths past the end of a report, and reports too short to have one.
        assert_eq!(parse_reports(&[vec![0x07, 200, 0x80, 0x05, 0x5d]]), None);
        assert_eq!(parse_reports(&[vec![], vec![0x07], vec![0x07, 3]]), None);
        assert_eq!(parse_reports(&[]), None);
    }

    #[test]
    fn devices_are_routed_to_the_audeze_driver() {
        let maxwell = device(0x3329, 0x4b19, &[("c", 0xff13, 1)]);
        assert_eq!(drivers::detect(&maxwell).map(|d| d.id()), Some("audeze"));
    }

    #[test]
    fn audeze_maxwell_variants_and_skullcandy_plyr_use_the_audeze_driver() {
        for (v, p) in [(0x3329, 0x4b1e), (0x3329, 0x4ba9), (0x34f0, 0x3210), (0x34f0, 0x5310)] {
            assert!(Audeze.matches(&device(v, p, &[])), "{v:04x}:{p:04x}");
        }
        assert!(!Audeze.matches(&device(0x34f0, 0x4b19, &[])));
        assert!(!Audeze.matches(&device(0x3329, 0x3210, &[])));
    }

    // test/check-1212.test.js 'Turtle Beach Stealth 500P dongle 10f5:2280 is read like the Maxwell
    // (Airoha D6 0C on FF13) (#510)'
    #[test]
    fn turtle_beach_stealth_500p_dongle_is_read_like_the_maxwell() {
        let d = device(0x10f5, 0x2280, &[("c", 0x0c, 1), ("v", 0xff13, 1)]);
        assert_eq!(drivers::detect(&d).map(|d| d.id()), Some("audeze"));
        assert_ne!(drivers::detect(&device(0x10f5, 0x5004, &[("c", 0x0c, 1), ("v", 0xff13, 1)])).map(|d| d.id()), Some("audeze"));
        assert!(!crate::unconfirmed::IDS.contains(&"10f5:2280"), "confirmed by its owner (#510)");
    }

    // test/check-1212.test.js 'Turtle Beach Stealth 600X Gen 3 transmitter 10f5:223c / 2232 is read
    // like the 500P (Airoha D6 0C on FF13) (#542)'
    #[test]
    fn turtle_beach_stealth_600_gen_3_transmitters_are_read_like_the_500p() {
        // The reporter's channels: 000c:0001, ff13:0001.
        let d = device(0x10f5, 0x223c, &[("c", 0x0c, 1), ("v", 0xff13, 1)]);
        assert_eq!(drivers::detect(&d).map(|d| d.id()), Some("audeze"));
        for p in [0x2232, 0x2275, 0x224c, 0x225a, 0x2238, 0x2242] {
            assert_eq!(drivers::detect(&device(0x10f5, p, &[("c", 0x0c, 1), ("v", 0xff13, 1)])).map(|d| d.id()), Some("audeze"), "{p:04x}");
        }
        // tb600.py takes the level only when the status byte is 0.
        let reply = |status: u8| vec![0x07, 9, 0x80, 0x05, 0x5d, 0x05, 0x00, 0xd6, 0x0c, status, 0x00, 61];
        assert_eq!(parse_reports(&[reply(0)]), Some(Parsed::Level(Reading::level(61))));
        assert_eq!(parse_reports(&[reply(2)]), None);
        assert_eq!(candidates(&d)[0].path.to_str().unwrap(), "v");
        let report = build_request();
        assert_eq!((report.len(), &report[..10]), (62, &[0x06, 0x07, 0x80, 0x05, 0x5a, 0x03, 0x00, 0xd6, 0x0c, 0x00][..]));
        for id in ["10f5:223c", "10f5:2232", "10f5:2275", "10f5:224c", "10f5:225a", "10f5:2238", "10f5:2242"] {
            assert!(crate::unconfirmed::IDS.contains(&id), "{id}");
        }
    }

    #[test]
    fn audeze_talks_on_the_collection_headsetcontrol_uses_first() {
        let d = device(0x3329, 0x4b19, &[("consumer", 0x0c, 1), ("other", 0xff00, 1), ("command", 0xff13, 1)]);
        let order: Vec<String> = candidates(&d).iter().map(|c| c.path_str()).collect();
        assert_eq!(order, ["command", "other", "consumer"]);
        // Ties keep their order.
        let d = device(0x3329, 0x4b19, &[("a", 0x0c, 1), ("v1", 0xff00, 1), ("b", 0x01, 2), ("v2", 0xff13, 2)]);
        let order: Vec<String> = candidates(&d).iter().map(|c| c.path_str()).collect();
        assert_eq!(order, ["v1", "v2", "a", "b"]);
    }

    #[test]
    fn a_report_counts_when_its_fragment_length_is_not_zero() {
        assert_eq!(kept(&[0x07, 0, 0x80]), None);
        assert_eq!(kept(&[0x07]), None);
        let r = kept(&[0x07, 3, 0x80, 1, 2, 3]).unwrap();
        assert_eq!(r.len(), 62);
        assert_eq!(r[..6], [0x07, 3, 0x80, 1, 2, 3]);
    }

    /// Each call returns the next scripted result; the paths are recorded.
    struct Script {
        results: Vec<Res<Vec<Vec<u8>>>>,
        paths: Vec<String>,
        requests: Vec<Vec<u8>>,
    }

    impl InputExchange for Script {
        fn exchange(&mut self, path: &CStr, request: &[u8]) -> Res<Vec<Vec<u8>>> {
            self.paths.push(path.to_string_lossy().into_owned());
            self.requests.push(request.to_vec());
            if self.results.is_empty() {
                return Ok(Vec::new());
            }
            self.results.remove(0)
        }
    }

    fn script(results: Vec<Res<Vec<Vec<u8>>>>) -> Script {
        Script { results, paths: Vec::new(), requests: Vec::new() }
    }

    fn battery(level: u8) -> Vec<Vec<u8>> {
        vec![
            pad(&[0x07, 7, 0x80, 0x05, 0x5b, 3, 0, 0xd6, 0x0c, 0x00], 62),
            pad(&[0x07, 9, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, level], 62),
        ]
    }

    fn maxwell() -> LogicalDevice {
        device(0x3329, 0x4b19, &[("consumer", 0x0c, 1), ("command", 0xff13, 1), ("other", 0xff00, 1)])
    }

    #[test]
    fn reads_the_battery_on_the_command_collection_with_charging_unknown() {
        let mut s = script(vec![Ok(battery(64))]);
        assert_eq!(read(&mut s, &maxwell()), Ok(Reading::level(64)));
        assert_eq!(s.paths, ["command"]);
        assert_eq!(s.requests[0], build_request());
    }

    #[test]
    fn a_collection_that_refuses_the_request_hands_over_to_the_next() {
        let mut s = script(vec![Err(COULD_NOT_READ.into()), Ok(battery(30))]);
        assert_eq!(read(&mut s, &maxwell()), Ok(Reading::level(30)));
        assert_eq!(s.paths, ["command", "other"]);
    }

    #[test]
    fn silence_where_the_request_was_taken_is_the_headset_being_off() {
        let mut s = script(vec![Ok(Vec::new())]);
        assert_eq!(read(&mut s, &maxwell()), Err("headset is off".to_string()));
        assert_eq!(s.paths, ["command"], "the other collections are not tried");
        let refused = vec![pad(&[0x07, 7, 0x80, 0x05, 0x5b, 3, 0, 0xd6, 0x0c, 0x05], 62)];
        let mut s = script(vec![Ok(refused)]);
        assert_eq!(read(&mut s, &maxwell()), Err("headset is off".to_string()));
    }

    #[test]
    fn when_every_collection_refuses_the_last_error_is_reported() {
        let mut s = script(vec![Err(COULD_NOT_READ.into()), Err(COULD_NOT_READ.into()), Err(COULD_NOT_READ.into())]);
        assert_eq!(read(&mut s, &maxwell()), Err(COULD_NOT_READ.to_string()));
        assert_eq!(s.paths.len(), 3);
        let mut s = script(vec![]);
        assert_eq!(read(&mut s, &device(0x3329, 0x4b19, &[])), Err("no command channel".to_string()));
    }
}
