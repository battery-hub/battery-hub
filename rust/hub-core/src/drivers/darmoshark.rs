//! Darmoshark mice (M3 248a:ff12, issue #162) and their receivers, ported from
//! src/main/hid/drivers/darmoshark.js. Read as darmoshark-battery (muriloscolari, Telink branch),
//! darmoshark-m3-configurator and SwarlexBattery read them: feature report 0x51, 21 bytes, on the
//! 0x008C/0x0001 collection.
//!
//! ```text
//! 51 06            read battery; reply 51 06 <1 = ok> ... byte 11 = percent (0 = no reading yet)
//! 51 03            receivers want this first, and echo it back
//! ```
//!
//! Only these product ids: vendor 0x248A has other Telink receivers that speak something else.

use super::exchange::sleep_ms;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x248a;
const PRODUCTS: [u16; 5] = [0xff10, 0xff12, 0xff18, 0xff30, 0xff31];
const RECEIVERS: [u16; 2] = [0xff30, 0xff31];
const REPORT_ID: u8 = 0x51;
const LENGTH: usize = 21;
const READ_BATTERY: u8 = 0x06;
const WAKE_RECEIVER: u8 = 0x03;
const ATTEMPTS: usize = 3;
const WAIT_MS: u64 = 80;

pub struct Darmoshark;

/// 51 <command>, zero-filled to 21 bytes.
pub fn frame(command: u8) -> [u8; LENGTH] {
    let mut f = [0u8; LENGTH];
    f[0] = REPORT_ID;
    f[1] = command;
    f
}

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0x008c && c.usage == 0x01)
}

/// The answer to 51 06: the level (no charging state), or `None` until there is one.
pub fn parse_reply(f: &[u8]) -> Option<Reading> {
    if f.len() < 12 || f[0] != 0x51 || f[1] != 0x06 || f[2] != 1 {
        return None;
    }
    (1..=100).contains(&f[11]).then(|| Reading::level(f[11]))
}

/// Send `command` as feature report 0x51, wait 80 ms, and read feature report 0x51 back.
fn ask(hid: &mut Hid, ch: &Channel, command: u8) -> Res<Vec<u8>> {
    let path = ch.path.as_c_str();
    hid.send_feature_report(path, &frame(command))?;
    sleep_ms(WAIT_MS);
    hid.get_feature_report(path, REPORT_ID, LENGTH)
}

impl Driver for Darmoshark {
    fn id(&self) -> &'static str {
        "darmoshark"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && PRODUCTS.contains(&d.product_id) && channel_of(d).is_some()
    }

    /// A receiver gets 51 03 first (its echo is ignored); then 51 06 up to three times.
    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let ch = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        hid.acquire(ch.path.as_c_str())?;
        if RECEIVERS.contains(&d.product_id) {
            ask(hid, ch, WAKE_RECEIVER)?;
        }
        for _ in 0..ATTEMPTS {
            if let Some(r) = parse_reply(&ask(hid, ch, READ_BATTERY)?) {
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

    // test/more-drivers.test.js on upgrade-electron (the Darmoshark lines).
    #[test]
    fn darmoshark_answers_feature_report_51() {
        let m3 = test_device(0x248a, 0xff12, "", &[(0x008c, 1), (1, 2)]);
        assert_eq!(detect(&m3).map(|x| x.id()), Some("darmoshark"));
        let other = test_device(0x248a, 0x5c2e, "", &[(0x008c, 1)]);
        assert_ne!(detect(&other).map(|x| x.id()), Some("darmoshark"));
        let mut reply = vec![0x51, 0x06, 1, 0, 0, 0, 0, 0, 0, 0, 0, 67];
        reply.extend([0u8; 9]);
        assert_eq!(parse_reply(&reply), Some(Reading::level(67)));
        let mut not_ok = vec![0x51, 0x06, 0];
        not_ok.extend([0u8; 18]);
        assert_eq!(parse_reply(&not_ok), None);
    }

    #[test]
    fn frames_and_edge_cases() {
        let f = frame(0x06);
        assert_eq!(f.len(), 21);
        assert_eq!(f[..2], [0x51, 0x06]);
        assert!(f[2..].iter().all(|&b| b == 0));
        assert_eq!(frame(0x03)[..2], [0x51, 0x03]);
        let mut reply = [0u8; 21];
        reply[..3].copy_from_slice(&[0x51, 0x06, 1]);
        assert_eq!(parse_reply(&reply), None); // 0 = no reading yet
        reply[11] = 100;
        assert_eq!(parse_reply(&reply), Some(Reading::level(100)));
        reply[11] = 101;
        assert_eq!(parse_reply(&reply), None);
        reply[11] = 50;
        assert_eq!(parse_reply(&reply[..11]), None); // too short
        reply[1] = 0x03; // the receiver's echo of 51 03
        assert_eq!(parse_reply(&reply), None);
        assert_eq!(parse_reply(&[]), None);
    }

    #[test]
    fn claims_only_the_listed_products_with_the_008c_collection() {
        for p in PRODUCTS {
            assert!(Darmoshark.matches(&test_device(0x248a, p, "", &[(0x008c, 1)])));
        }
        assert!(!Darmoshark.matches(&test_device(0x248a, 0xff12, "", &[(0x008c, 2)])));
        assert!(!Darmoshark.matches(&test_device(0x248b, 0xff12, "", &[(0x008c, 1)])));
    }
}
