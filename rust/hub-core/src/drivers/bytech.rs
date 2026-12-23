//! BY Tech mice (vendor 0x372E; PIAO 372e:1014 in issue #201, EWEADN S9 372e:1026 in issue #140),
//! ported from src/main/hid/drivers/bytech.js. Read as OpenMouse-Project's "bytech" driver reads
//! them (IPI Float 88, PIAO): feature report 3, 64 bytes, on 0xFF00/0x0001; byte 1 is the sum of
//! the payload after it:
//!
//! ```text
//! 03 22 50 00 02 4F 81 ...      basic info
//! 03 .. .. .. 02 .. <level>     bits 0-6 the level, bit 7 charging (0xE4 = charging at 100, i.e. full)
//! ```
//!
//! MCHOSE's own G7 MAX driver (www.mchose.com.cn/g7max, protocol "ms_pix_v2", read 2026-12-14,
//! issue #511) asks the same, for the G7 Max on its receiver 41e4:1001 (and 1003, cable 1204, as
//! MCHOSE's M HUB lists them): it reads after 20 ms, then up to 3 more times 300 ms apart, and
//! takes bit 7 of the level as charging. (upgrade-electron cb69ce4) Confirmed by its owner on 1001.

use super::exchange::sleep_ms;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x372e;
const MCHOSE_PIX: u16 = 0x41e4;
const MCHOSE_PIDS: [u16; 3] = [0x1001, 0x1003, 0x1204];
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
/// The waits before each read of the reply.
const WAITS_MS: [u64; 8] = [20, 40, 40, 40, 40, 300, 300, 300];

pub struct Bytech;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01)
}

/// Feature report 3 to a reading, or `None` while it has none. Bit 7 is charging, but not at 100.
pub fn parse_reply(f: &[u8]) -> Option<Reading> {
    if f.len() < 7 || f[0] != 0x03 || f[4] != 0x02 {
        return None;
    }
    if f[2] == 0x50 && f[5] == 0x4f {
        return None; // our own request read back
    }
    let level = f[6] & 0x7f;
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Reading::new(level, f[6] & 0x80 != 0 && level < 100))
}

impl Driver for Bytech {
    fn id(&self) -> &'static str {
        "bytech"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        if d.vendor_id == MCHOSE_PIX {
            return MCHOSE_PIDS.contains(&d.product_id) && channel_of(d).is_some();
        }
        d.vendor_id == VENDOR && channel_of(d).is_some() && d.channels.iter().any(|c| c.usage_page == 0xff06)
    }

    /// Send the request once, then read feature report 3 up to eight times (`WAITS_MS`).
    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let ch = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        let path = ch.path.as_c_str();
        hid.acquire(path)?;
        hid.send_feature_report(path, &REQUEST)?;
        for wait in WAITS_MS {
            sleep_ms(wait);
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
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 64]), Some(Reading::new(64, false)));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 0xe4]), Some(Reading::new(100, false)));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x0a, 0, 64]), None);
    }

    #[test]
    fn request_and_reply_edge_cases() {
        assert_eq!(REQUEST.len(), 64);
        assert_eq!(REQUEST[..7], [0x03, 0x22, 0x50, 0x00, 0x02, 0x4f, 0x81]);
        assert!(REQUEST[7..].iter().all(|&b| b == 0));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 0]), None);
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 100]), Some(Reading::new(100, false)));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 101]), None);
        assert_eq!(parse_reply(&[0x02, 0, 0, 0, 0x02, 0, 64]), None);
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0]), None); // too short
        assert_eq!(parse_reply(&[]), None);
    }

    // test/check-1212.test.js 'MCHOSE G7 Max on 41e4:1001: MCHOSE's ms_pix_v2 basic info, bits 0-6
    // level, bit 7 charging (#511)'
    #[test]
    fn mchose_g7_max_on_41e4_1001_bits_0_6_level_bit_7_charging() {
        let chans = [(0x0c, 1), (0xff00, 0x01), (0xff06, 0x01)];
        let g7 = test_device(0x41e4, 0x1001, "MCHOSE G7 Max", &chans);
        assert_eq!(detect(&g7).map(|x| x.id()), Some("bytech"));
        assert!(!Bytech.matches(&test_device(0x41e4, 0x1101, "", &chans)));
        assert!(Bytech.matches(&test_device(0x41e4, 0x1204, "", &[(0xff00, 1)])), "no 0xFF06 needed on 41e4");
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 40]), Some(Reading::new(40, false)));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 0x80 | 40]), Some(Reading::new(40, true)));
        assert_eq!(parse_reply(&[0x03, 0, 0, 0, 0x02, 0, 0x80]), None);
        assert!(!crate::unconfirmed::IDS.contains(&"41e4:1001"), "its owner sees the level, 2026-12-21");
        for id in ["41e4:1003", "41e4:1204"] {
            assert!(crate::unconfirmed::IDS.contains(&id), "{id}");
        }
    }

    #[test]
    fn claims_need_both_collections() {
        assert!(!Bytech.matches(&test_device(0x372e, 0x1014, "", &[(0xff00, 1)])));
        assert!(!Bytech.matches(&test_device(0x372e, 0x1014, "", &[(0xff00, 2), (0xff06, 1)])));
        assert!(Bytech.matches(&test_device(0x372e, 0x1026, "", &[(0xff06, 7), (0xff00, 1)])));
        assert!(!Bytech.matches(&test_device(0x372f, 0x1014, "", &[(0xff00, 1), (0xff06, 1)])));
    }
}
