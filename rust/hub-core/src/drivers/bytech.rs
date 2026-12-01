//! BY Tech mice (vendor 0x372E; PIAO 372e:1014 in issue #201, EWEADN S9 372e:1026 in issue #140),
//! ported from src/main/hid/drivers/bytech.js. Read as OpenMouse-Project's "bytech" driver reads
//! them (IPI Float 88, PIAO): feature report 3, 64 bytes, on 0xFF00/0x0001; byte 1 is the sum of
//! the payload after it:
//!
//! ```text
//! 03 22 50 00 02 4F 81 ...      basic info
//! 03 .. .. .. 02 .. <level>     level 0-100, or 0xE4 when full
//! ```

use super::exchange::sleep_ms;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x372e;
pub const REQUEST: [u8; 64] = {
    let mut r = [0u8; 64];
    r[0] = 0x03;
    r[1] = 0x22;
    r[2] = 0x50;
    r[3] = 0x00;
    r[4] = 0x02;
    r[5] = 0x4f;
    r[6] = 0x81;
    r
};
const REPORT_ID: u8 = 3;
const REPLY_LENGTH: usize = 64;
const ATTEMPTS: usize = 5;
const WAIT_MS: u64 = 40;

pub struct Bytech;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01)
}

/// Feature report 3 to a reading (level only, no charging state), or `None` while it has none.
pub fn parse_reply(f: &[u8]) -> Option<Reading> {
    if f.len() < 7 || f[0] != 0x03 || f[4] != 0x02 {
        return None;
    }
    if f[6] == 0xe4 {
        return Some(Reading::level(100));
    }
    if !(1..=100).contains(&f[6]) {
        return None;
    }
    Some(Reading::level(f[6]))
}

impl Driver for Bytech {
    fn id(&self) -> &'static str {
        "bytech"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && channel_of(d).is_some() && d.channels.iter().any(|c| c.usage_page == 0xff06)
    }

    /// Send the request once, then read feature report 3 up to five times, 40 ms apart.
    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let ch = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        let path = ch.path.as_c_str();
        hid.acquire(path)?;
        hid.send_feature_report(path, &REQUEST)?;
        for _ in 0..ATTEMPTS {
            sleep_ms(WAIT_MS);
            if let Some(r) = parse_reply(&hid.get_feature_report(path, REPORT_ID, REPLY_LENGTH)?) {
                return Ok(r);
            }
        }
        Err("mouse is not answering".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;

    // test/more-drivers.test.js on upgrade-electron.
    #[test]
    fn by_tech_mice_answer_basic_info_in_feature_report_3() {
        let d = test_device(0x372e, 0x1014, "", &[(0xff00, 1), (0xff06, 1)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("bytech"));
        assert_eq!(REQUEST[1] as u32, (0x50 + 0x02 + 0x4f + 0x81) & 0xff);
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 64]), Some(Reading::level(64)));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 0xe4]), Some(Reading::level(100)));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x0a, 0, 64]), None);
    }

    #[test]
    fn request_and_reply_edge_cases() {
        assert_eq!(REQUEST.len(), 64);
        assert_eq!(REQUEST[..7], [0x03, 0x22, 0x50, 0x00, 0x02, 0x4f, 0x81]);
        assert!(REQUEST[7..].iter().all(|&b| b == 0));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 0]), None);
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 100]), Some(Reading::level(100)));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 101]), None);
        assert_eq!(parse_reply(&[0x02, 0, 0, 0, 0x02, 0, 64]), None);
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0]), None); // too short
        assert_eq!(parse_reply(&[]), None);
    }

    #[test]
    fn claims_need_both_collections() {
        assert!(!Bytech.matches(&test_device(0x372e, 0x1014, "", &[(0xff00, 1)])));
        assert!(!Bytech.matches(&test_device(0x372e, 0x1014, "", &[(0xff00, 2), (0xff06, 1)])));
        assert!(Bytech.matches(&test_device(0x372e, 0x1026, "", &[(0xff06, 7), (0xff00, 1)])));
        assert!(!Bytech.matches(&test_device(0x372f, 0x1014, "", &[(0xff00, 1), (0xff06, 1)])));
    }
}
