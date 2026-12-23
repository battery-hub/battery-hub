//! Darmoshark mice (M3 248a:ff12, issue #162) and their receivers, ported from
//! src/main/hid/drivers/darmoshark.js. Read as darmoshark-battery (muriloscolari, Telink branch),
//! darmoshark-m3-configurator and SwarlexBattery read them: feature report 0x51, 21 bytes, on the
//! 0x008C/0x0001 collection.
//!
//! ```text
//! 51 06            read battery; reply 51 06 <1 = ok> ... byte 11 = percent (0 = no reading yet)
//!                  byte 12 = 1 charging, 2 full (BatteryTray, HaloBattery; captured on a Machenike L7)
//! 51 03            receivers want this first, and echo it back
//! ```
//!
//! The feature buffer keeps the last answer and a sleeping mouse gives none, so an answer counts only
//! after the buffer has shown another command's (ayasaki-exs/darmoshark-battery PROTOCOL.md). Byte 10
//! bit 3 = the mouse is linked to the receiver; a firmware that leaves the byte at 0 is read without it.
//! (upgrade-electron ba2d6f5)
//!
//! Only these product ids: vendor 0x248A has other Telink receivers that speak something else.

use super::exchange::sleep_ms;
use super::tabled::HidPort;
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
const ECHO_READS: usize = 8;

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

/// What the answer to 51 06 says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Level(Reading),
    /// The receiver has no mouse linked (JS `{ offline: true }`).
    Offline,
}

/// The answer to 51 06, or `None` until there is a level.
pub fn parse_reply(f: &[u8], on_receiver: bool) -> Option<Reply> {
    if f.len() < 12 || f[0] != 0x51 || f[1] != 0x06 || f[2] != 1 {
        return None;
    }
    if on_receiver && f[10] != 0 && f[10] & 0x08 == 0 {
        return Some(Reply::Offline);
    }
    if !(1..=100).contains(&f[11]) {
        return None;
    }
    let charging = match f.get(12) {
        Some(1) => Some(true),
        Some(2) => Some(false),
        _ => None,
    };
    Some(Reply::Level(Reading { charging, ..Reading::level(f[11]) }))
}

/// Send `command` as feature report 0x51, then read feature report 0x51 every 80 ms until it shows this
/// command's answer; empty when it never does.
fn ask<P: HidPort + ?Sized>(hid: &mut P, ch: &Channel, command: u8) -> Res<Vec<u8>> {
    let path = ch.path.as_c_str();
    hid.send_feature_report(path, &frame(command))?;
    for _ in 0..ECHO_READS {
        sleep_ms(WAIT_MS);
        let f = hid.get_feature_report(path, REPORT_ID, LENGTH)?;
        if f.starts_with(&[REPORT_ID, command]) {
            return Ok(f);
        }
    }
    Ok(Vec::new())
}

/// A receiver gets 51 03 first, which also clears the last 51 06 answer; then 51 06 up to three times.
fn read<P: HidPort + ?Sized>(hid: &mut P, d: &LogicalDevice) -> Res<Reading> {
    let ch = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    hid.acquire(ch.path.as_c_str())?;
    let on_receiver = RECEIVERS.contains(&d.product_id);
    if on_receiver {
        ask(hid, ch, WAKE_RECEIVER)?;
    }
    for _ in 0..ATTEMPTS {
        match parse_reply(&ask(hid, ch, READ_BATTERY)?, on_receiver) {
            Some(Reply::Offline) => return Err("mouse is off".into()),
            Some(Reply::Level(reading)) => return Ok(reading),
            None => {}
        }
    }
    Err("mouse is not answering".into())
}

impl Driver for Darmoshark {
    fn id(&self) -> &'static str {
        "darmoshark"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && PRODUCTS.contains(&d.product_id) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read(hid, d)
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
        assert_eq!(parse_reply(&reply, false), Some(Reply::Level(Reading::level(67))));
        let mut not_ok = vec![0x51, 0x06, 0];
        not_ok.extend([0u8; 18]);
        assert_eq!(parse_reply(&not_ok, false), None);
    }

    #[test]
    fn only_a_fresh_answer_of_a_linked_mouse_counts() {
        // test/states-1223-brands.test.js 'Darmoshark: the receiver keeps an old answer, so the mouse must
        // be linked and the answer fresh'
        let answer = |ten: u8, level: u8, state: u8| {
            let mut f = vec![0x51, 0x06, 0x01, 0x00, 0x8a, 0x24, 0x4e, 0xff, 0x05, 0x01, ten, level, state];
            f.resize(LENGTH, 0);
            f
        };
        assert_eq!(parse_reply(&answer(0x01, 0x40, 1), true), Some(Reply::Offline));
        assert_eq!(parse_reply(&answer(0x09, 0x40, 0), true), Some(Reply::Level(Reading::level(64))));
        assert_eq!(parse_reply(&answer(0x00, 0x40, 0), true), Some(Reply::Level(Reading::level(64))), "a firmware without the byte");
        assert_eq!(parse_reply(&answer(0x00, 0x4a, 1), false), Some(Reply::Level(Reading::new(74, true))));
        assert_eq!(parse_reply(&answer(0x00, 0x4a, 2), false), Some(Reply::Level(Reading::new(74, false))));

        /// The receiver's feature buffer; `awake` = the mouse answers 51 06.
        struct Buffer {
            last: Vec<u8>,
            awake: bool,
        }
        impl HidPort for Buffer {
            fn acquire(&mut self, _: &std::ffi::CStr) -> Res<()> {
                Ok(())
            }
            fn read(&mut self, _: &std::ffi::CStr, _: i32) -> Res<Vec<u8>> {
                Ok(Vec::new())
            }
            fn read_queued(&mut self, _: &std::ffi::CStr) -> Res<Vec<Vec<u8>>> {
                Ok(Vec::new())
            }
            fn write(&mut self, _: &std::ffi::CStr, bytes: &[u8]) -> Res<usize> {
                Ok(bytes.len())
            }
            fn get_feature_report(&mut self, _: &std::ffi::CStr, _: u8, _: usize) -> Res<Vec<u8>> {
                Ok(self.last.clone())
            }
            fn send_feature_report(&mut self, _: &std::ffi::CStr, bytes: &[u8]) -> Res<()> {
                match bytes[1] {
                    0x03 => self.last = vec![0x51, 0x03, 0x01],
                    _ if self.awake => self.last = [&[0x51, 0x06, 0x01][..], &[0; 7], &[0x09, 81, 1], &[0; 8]].concat(),
                    _ => {}
                }
                Ok(())
            }
        }
        let receiver = test_device(0x248a, 0xff30, "", &[(0x008c, 1)]);
        let old = answer(0x09, 0x40, 0);
        assert_eq!(read(&mut Buffer { last: old.clone(), awake: false }, &receiver), Err("mouse is not answering".into()));
        assert_eq!(read(&mut Buffer { last: old, awake: true }, &receiver), Ok(Reading::new(81, true)));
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
        assert_eq!(parse_reply(&reply, false), None); // 0 = no reading yet
        reply[11] = 100;
        assert_eq!(parse_reply(&reply, false), Some(Reply::Level(Reading::level(100))));
        reply[11] = 101;
        assert_eq!(parse_reply(&reply, false), None);
        reply[11] = 50;
        assert_eq!(parse_reply(&reply[..11], false), None); // too short
        reply[1] = 0x03; // the receiver's echo of 51 03
        assert_eq!(parse_reply(&reply, false), None);
        assert_eq!(parse_reply(&[], false), None);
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
