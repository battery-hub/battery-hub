//! MCHOSE mice on RealTek receivers: A7 V2 Ultra, A5 Ultra, K7 Ultra, A7 Ultra (issues #54, #68,
//! #77, #80, #130, #142, #161). Port of src/main/hid/drivers/mchose-mouse.js (upgrade-electron
//! branch).
//!
//! Read from MCHOSE's own web driver (M HUB, mchose.com.cn), which picks these by their 0xFF01 or
//! 0xFF0B collection and talks to them in feature reports whose bytes after the report id are all
//! inverted (xor 0xff):
//!
//! ```text
//! request  report 0x11: 06 00 ... (20 bytes)               "read device" (11 06)
//! reply    report 0x11: <~06> then, inverted: vid(2) pid(2) firmware(4) mode/link, battery, charge
//! ```
//!
//! So after the report id and the echoed command, byte 9 of the inverted data is the level and
//! byte 10 the charge state (1 charging, 2 full). A level of 0 is the receiver answering without
//! its mouse, which M HUB shows as "disconnected".

use std::ffi::CStr;

use super::exchange::{sleep_ms, TIMEOUT};
use super::kysona::HidIo;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const MCHOSE: u16 = 0x3837;
/// The A7 Ultra's other vendor id, which M HUB matches on its own.
const MCHOSE_ALT: u16 = 0x5253;
/// Product ids M HUB lists with these collections next to the reported ones. 0x100a: A7 V2 Pro
/// (#234). 0x1009 (A7X Ultra receiver), the A5 V2 Ultra on 41e4:1101 / 1102 and the G3 Ultra on
/// Realtek's 0bda:4762 are in M HUB's list for this read too.
///
/// The same mice on their cable (M HUB ryMouseFilters; upgrade-electron a0ac74d): AX5 V2, A7X Ultra, L7 Pro+, L7
/// Ultra+, A7 V2 Pro, Ultra, Ultra+, Pro+, A7 Ultra (RE); 401b is in M HUB's list with no model name.
const PRODUCT_IDS: [u16; 17] = [
    0x1001, 0x4150, 0x4022, 0x100a, 0x100b, 0x100c, 0x1009, 0x4010, 0x4011, 0x4015, 0x4016, 0x4018, 0x4019, 0x4021, 0x4023, 0x4110,
    0x401b,
];
const OTHER_IDS: [&str; 3] = ["41e4:1101", "41e4:1102", "0bda:4762"];
const PAGES: [u16; 2] = [0xff01, 0xff0b];
const REPORT_ID: u8 = 0x11;
const READ_DEVICE: u8 = 0x06;
const DATA_LENGTH: usize = 20;
const ANSWER_ATTEMPTS: usize = 6;
const ANSWER_WAIT_MS: u64 = 30;

pub struct MchoseMouse;

fn channels_of(d: &LogicalDevice) -> impl Iterator<Item = &Channel> {
    d.channels.iter().filter(|c| PAGES.contains(&c.usage_page))
}

/// mchose-mouse.js `matches`.
fn matches(d: &LogicalDevice) -> bool {
    let known = (d.vendor_id == MCHOSE && PRODUCT_IDS.contains(&d.product_id))
        || d.vendor_id == MCHOSE_ALT
        || OTHER_IDS.contains(&d.id_hex().as_str());
    known && channels_of(d).next().is_some()
}

/// The "read device" request: report 0x11, then 06 and 19 zeros, each inverted: 11 F9 FF .. FF
/// (21 bytes).
pub fn request() -> [u8; DATA_LENGTH + 1] {
    let mut r = [0xff; DATA_LENGTH + 1]; // inverted zeros
    r[0] = REPORT_ID;
    r[1] = READ_DEVICE ^ 0xff;
    r
}

/// What the reply to "read device" says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Reading(Reading),
    /// Level 0: the receiver answered without its mouse.
    Offline,
}

/// A reading from the raw feature report (report id first), `None` if it isn't the answer to 11 06.
pub fn parse_reply(raw: &[u8]) -> Option<Reply> {
    if raw.len() < 13 || raw[0] != REPORT_ID || raw[1] ^ 0xff != READ_DEVICE {
        return None;
    }
    let data = |i: usize| raw[2 + i] ^ 0xff;
    let level = data(9);
    if level == 0 {
        return Some(Reply::Offline);
    }
    if level > 100 {
        return None;
    }
    Some(Reply::Reading(Reading::new(level, data(10) == 1)))
}

fn read_from(io: &mut impl HidIo, channel: &Channel) -> Res<Reading> {
    let path: &CStr = channel.path.as_c_str();
    io.acquire(path)?;
    io.send_feature_report(path, &request())?;
    for _ in 0..ANSWER_ATTEMPTS {
        sleep_ms(ANSWER_WAIT_MS);
        match parse_reply(&io.get_feature_report(path, REPORT_ID, DATA_LENGTH + 1)?) {
            Some(Reply::Offline) => return Err("mouse is off".into()),
            Some(Reply::Reading(reading)) => return Ok(reading),
            None => {}
        }
    }
    Err(TIMEOUT.into())
}

/// mchose-mouse.js `readBattery`: each 0xFF01 / 0xFF0B collection in turn.
pub(super) fn read_battery(io: &mut impl HidIo, d: &LogicalDevice) -> Res<Reading> {
    let mut last_error = "no command channel".to_string();
    for channel in channels_of(d) {
        match read_from(io, channel) {
            Ok(reading) => return Ok(reading),
            Err(e) => {
                // the receiver answered: no other collection will do better
                let off = e.ends_with("is off");
                last_error = e;
                if off {
                    break;
                }
            }
        }
    }
    Err(last_error)
}

impl Driver for MchoseMouse {
    fn id(&self) -> &'static str {
        "mchose-mouse"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        matches(d)
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_battery(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;
    use crate::drivers::kysona::fake::Fake;

    fn device(vendor_id: u16, product_id: u16, channels: &[(u16, u16, &str)]) -> LogicalDevice {
        let pages: Vec<(u16, u16)> = channels.iter().map(|(p, u, _)| (*p, *u)).collect();
        let mut d = test_device(vendor_id, product_id, "test", &pages);
        for (c, (_, _, path)) in d.channels.iter_mut().zip(channels) {
            c.path = CString::new(*path).unwrap();
        }
        d
    }

    /// The reply to 11 06 for this level and charge state, inverted as the mouse sends it.
    fn raw_reply(level: u8, charge: u8) -> Vec<u8> {
        // vid 3837, pid 100b, firmware, link byte, level, charge
        let mut data = vec![0x37, 0x38, 0x0b, 0x10, 1, 2, 3, 4, 0x30, level, charge];
        data.resize(DATA_LENGTH - 1, 0);
        let mut raw = vec![0x11, 0x06 ^ 0xff];
        raw.extend(data.iter().map(|b| b ^ 0xff));
        raw
    }

    #[test]
    fn the_read_device_request_is_inverted_and_the_level_comes_back_inverted() {
        let req = request();
        assert_eq!(req[0], 0x11);
        assert_eq!(req[1], 0x06 ^ 0xff);
        assert!(req[2..].iter().all(|b| *b == 0xff));
        assert_eq!(req.len(), 21);
        let data = [0x37, 0x38, 0x0b, 0x10, 1, 2, 3, 4, 0x30, 62, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut raw = vec![0x11, 0x06 ^ 0xff];
        raw.extend(data.iter().map(|b| b ^ 0xff));
        assert_eq!(parse_reply(&raw), Some(Reply::Reading(Reading::new(62, true))));
        raw[2 + 9] = 0xff; // level 0, inverted
        assert_eq!(parse_reply(&raw), Some(Reply::Offline));
        let mut other = vec![0x11, 0x04 ^ 0xff];
        other.extend(data);
        assert_eq!(parse_reply(&other), None); // another command's answer
    }

    #[test]
    fn replies_that_are_not_a_level() {
        assert_eq!(parse_reply(&raw_reply(100, 2)), Some(Reply::Reading(Reading::new(100, false)))); // 2 = full
        assert_eq!(parse_reply(&raw_reply(101, 0)), None);
        assert_eq!(parse_reply(&raw_reply(50, 1)[..13]), Some(Reply::Reading(Reading::new(50, true))));
        assert_eq!(parse_reply(&raw_reply(50, 1)[..12]), None, "too short for the charge byte");
        assert_eq!(parse_reply(&[]), None);
        let mut wrong_id = raw_reply(50, 1);
        wrong_id[0] = 0x12;
        assert_eq!(parse_reply(&wrong_id), None);
        assert_eq!(parse_reply(&not_ready()), None);
        // As in the JS: our own request read back has the answer's header and decodes to level 0.
        assert_eq!(parse_reply(&request()), Some(Reply::Offline));
    }

    /// A feature report with nothing in it yet.
    fn not_ready() -> Vec<u8> {
        let mut f = vec![0u8; DATA_LENGTH + 1];
        f[0] = REPORT_ID;
        f
    }

    #[test]
    fn which_devices_are_claimed() {
        let ch = [(1, 2, "a"), (0xff0b, 0x104, "b"), (0xff01, 1, "c")];
        assert_eq!(detect(&device(0x3837, 0x100b, &ch)).map(|x| x.id()), Some("mchose-mouse"));
        assert_eq!(detect(&device(0x5253, 0x1021, &ch)).map(|x| x.id()), Some("mchose-mouse"));
        assert!(!matches(&device(0x3837, 0x3033, &ch)));
        // the A7 V2 Pro receiver (#234) is read like the A7 V2 Ultra
        let a7 = [(1, 2, "a"), (1, 6, "b"), (0xff0b, 0x104, "c"), (0xff01, 1, "d"), (0x0c, 1, "e")];
        assert_eq!(detect(&device(0x3837, 0x100a, &a7)).map(|x| x.id()), Some("mchose-mouse"));
        // the A5 Ultra, whatever its name says
        let mut realtek = device(0x3837, 0x4150, &[(1, 2, "a"), (0xff01, 0x10, "b")]);
        realtek.product = "MCHOSE A5 Ultra".into();
        assert_eq!(detect(&realtek).map(|x| x.id()), Some("mchose-mouse"));
        // ids from M HUB's list under other vendor ids
        assert!(matches(&device(0x0bda, 0x4762, &[(0xff01, 1, "a")])));
        assert!(matches(&device(0x41e4, 0x1101, &[(0xff01, 1, "a")])));
        assert!(!matches(&device(0x41e4, 0x1103, &[(0xff01, 1, "a")])));
        // MCHOSE's 0x4D mice (3837:101d) are the table's
        assert!(!matches(&device(0x3837, 0x101d, &[(0xff01, 1, "a")])));
        // a known id without either collection
        assert!(!matches(&device(0x3837, 0x100b, &[(1, 2, "a"), (0xff02, 1, "b")])));
        assert_eq!(MchoseMouse.id(), "mchose-mouse");
        assert!(!MchoseMouse.slow());
        assert!(!MchoseMouse.has_wired_identity());
    }

    #[test]
    fn reads_the_level_once_the_answer_is_ready() {
        let mut fake = Fake::default();
        let d = device(0x3837, 0x100b, &[(1, 2, "m-mouse"), (0xff0b, 0x104, "m-ff0b"), (0xff01, 1, "m-ff01")]);
        // nothing twice, then the answer
        fake.dev("m-ff0b").features = vec![Some(not_ready()), Some(not_ready()), Some(raw_reply(77, 0))].into();
        assert_eq!(read_battery(&mut fake, &d), Ok(Reading::new(77, false)));
        assert_eq!(fake.dev("m-ff0b").features_sent, vec![request().to_vec()]);
        assert!(fake.dev("m-ff01").features_sent.is_empty(), "the first collection answered");
        assert!(fake.dev("m-mouse").features_sent.is_empty());
    }

    #[test]
    fn a_receiver_without_its_mouse_stops_the_read() {
        let mut fake = Fake::default();
        let d = device(0x3837, 0x100b, &[(0xff0b, 0x104, "m-off-ff0b"), (0xff01, 1, "m-off-ff01")]);
        fake.dev("m-off-ff0b").features = vec![Some(raw_reply(0, 0))].into();
        assert_eq!(read_battery(&mut fake, &d), Err("mouse is off".to_string()));
        assert!(fake.dev("m-off-ff01").features_sent.is_empty(), "no other collection will do better");
    }

    #[test]
    fn a_collection_that_never_answers_passes_to_the_next() {
        let mut fake = Fake::default();
        let silent = || vec![Some(not_ready()); ANSWER_ATTEMPTS].into();
        let d = device(0x5253, 0x1021, &[(0xff0b, 0x104, "m-next-ff0b"), (0xff01, 1, "m-next-ff01")]);
        fake.dev("m-next-ff0b").features = silent();
        fake.dev("m-next-ff01").features = vec![Some(raw_reply(41, 1))].into();
        assert_eq!(read_battery(&mut fake, &d), Ok(Reading::new(41, true)));
        assert_eq!(fake.dev("m-next-ff0b").features_sent.len(), 1, "asked once, read six times");
        assert!(fake.dev("m-next-ff0b").features.is_empty());

        // when none answers, the last error is the one reported
        let d = device(0x5253, 0x1021, &[(0xff0b, 0x104, "m-none-ff0b"), (0xff01, 1, "m-none-ff01")]);
        fake.dev("m-none-ff0b").features = silent();
        fake.dev("m-none-ff01").feature_error = Some("could not get feature report from device".into());
        assert_eq!(read_battery(&mut fake, &d), Err("could not get feature report from device".to_string()));
        let d = device(0x5253, 0x1021, &[(0xff01, 1, "m-none-2")]);
        fake.dev("m-none-2").features = silent();
        assert_eq!(read_battery(&mut fake, &d), Err(TIMEOUT.to_string()));
        assert_eq!(read_battery(&mut fake, &device(0x5253, 0x1021, &[(1, 2, "m-x")])), Err("no command channel".to_string()));
    }
}
