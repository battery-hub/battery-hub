//! Akko 8K receivers, Telink mice and Wobkey keyboards (38ee:0024, 38ee:000f; issues #226, #9) and
//! other mice on the same platform with the 0xFF1C/0x0092 collection (Telink 320f:226f in issue
//! #193 sends the same frames), ported from src/main/hid/drivers/akko.js. Read from Akko's own web
//! driver (driver.akkogear.com), which asks every 5 seconds:
//!
//! ```text
//! output report 4: 04 00 00 1A 06 00 00 00 ...  (64 bytes)
//! input report 4:  04 .. .. 1A .. .. .. .. <percent> <charging>
//! ```
//!
//! A level of 0 over the receiver means the mouse is off. Any device with that collection is
//! claimed, whatever its vendor; CHERRY's EVision dongles that speak 0xAA/0x9A on it are taken
//! earlier by cherry.rs.

use super::exchange::exchange;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

/// Eight bytes: hidapi pads a write to the report's real length, and one longer than it fails.
pub const REQUEST: [u8; 8] = [0x04, 0x00, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00];
/// Wobkey's driver for the Telink mice on the same collection (issues #11, #65, #134, #193) fills
/// in bytes 1-2 as the 16-bit sum of the command bytes; Akko's leaves them 0. Telink firmware may
/// want it.
pub const REQUEST_SUMMED: [u8; 8] = [0x04, 0x20, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00];
const CHERRY: u16 = 0x046a;
/// CHERRY MX 3.0S Wireless (046a:00ea dongle, 00e3 cable) asks the same register with 03 .. 55
/// and the sum filled in (HaloBattery cherry.py, from B1Chat/BatteryWatch, on the dongle).
pub const REQUEST_CHERRY: [u8; 8] = [0x04, 0x72, 0x00, 0x1a, 0x03, 0x00, 0x00, 0x55];
const TIMEOUT_MS: u64 = 2000;
const NOT_ANSWERING: &str = "mouse is not answering";

pub struct Akko;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff1c && c.usage == 0x92)
}

/// A battery answer: a level, or the mouse is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Level(Reading),
    /// A level of 0: the receiver has no mouse.
    Offline,
}

/// Input report 4 with command 0x1A: `[8]` percent, `[9]` 1 while charging. `None` for any other
/// frame, and for a byte 8 above 100, which isn't a level (keep waiting).
pub fn parse_reply(f: &[u8]) -> Option<Reply> {
    if f.len() < 10 || f[0] != 0x04 || f[3] != 0x1a {
        return None;
    }
    if f[8] > 100 {
        return None;
    }
    if f[8] == 0 {
        return Some(Reply::Offline);
    }
    Some(Reply::Level(Reading::new(f[8], f[9] == 1)))
}

fn is_timeout(e: &str) -> bool {
    e.starts_with("timeout")
}

/// The first request: CHERRY's own for its vendor id, Akko's for everyone else.
fn first_request(d: &LogicalDevice) -> &'static [u8; 8] {
    if d.vendor_id == CHERRY {
        &REQUEST_CHERRY
    } else {
        &REQUEST
    }
}

impl Driver for Akko {
    fn id(&self) -> &'static str {
        "akko"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        channel_of(d).is_some()
    }

    /// The first request, and the summed one if the first got no answer in time. Only a timeout
    /// leads to the retry; any other error ends the read as it is.
    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let ch = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        let reply = match exchange(hid, ch, first_request(d), parse_reply, TIMEOUT_MS) {
            Err(e) if is_timeout(&e) => exchange(hid, ch, &REQUEST_SUMMED, parse_reply, TIMEOUT_MS),
            other => other,
        };
        match reply {
            Ok(Reply::Level(r)) => Ok(r),
            Ok(Reply::Offline) => Err("mouse is off".into()),
            Err(e) if is_timeout(&e) => Err(NOT_ANSWERING.into()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;

    fn detected(vendor_id: u16, product_id: u16, channels: &[(u16, u16)]) -> Option<&'static str> {
        detect(&test_device(vendor_id, product_id, "", channels)).map(|d| d.id())
    }

    /// `detected` for JS test devices whose channels carry interface numbers.
    fn detected_on(vendor_id: u16, product_id: u16, channels: &[(u16, u16, i32)]) -> Option<&'static str> {
        let pairs: Vec<(u16, u16)> = channels.iter().map(|&(page, usage, _)| (page, usage)).collect();
        let mut d = test_device(vendor_id, product_id, "", &pairs);
        for (c, &(_, _, interface)) in d.channels.iter_mut().zip(channels) {
            c.interface = interface;
        }
        detect(&d).map(|x| x.id())
    }

    fn level(capacity: u8, charging: bool) -> Option<Reply> {
        Some(Reply::Level(Reading::new(capacity, charging)))
    }

    // test/protocols.test.js on upgrade-electron.
    #[test]
    fn receivers_with_the_ff1c_collection_ask_with_report_4_command_1a() {
        assert_eq!(detected(0x38ee, 0x0024, &[(1, 2), (0xff1c, 0x92), (0xff01, 1)]), Some("akko"));
        assert_eq!(REQUEST[..6], [0x04, 0x00, 0x00, 0x1a, 0x06, 0x00]);
        assert_eq!(REQUEST.len(), 8);
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0x5d, 0]), level(93, false));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 60, 1]), level(60, true));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0, 0]), Some(Reply::Offline));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1b, 0x02, 0, 0, 0, 50, 0]), None);
    }

    // test/keyboards-2026-11-27.test.js on upgrade-electron.
    #[test]
    fn the_cherry_request() {
        assert_eq!(REQUEST_CHERRY[..8], [0x04, 0x72, 0x00, 0x1a, 0x03, 0x00, 0x00, 0x55]);
        assert_eq!(REQUEST_CHERRY[1], 0x1a + 0x03 + 0x55);
        assert_eq!(detected_on(0x046a, 0x00ea, &[(0xff1c, 0x92, 0)]), Some("akko"));
    }

    // test/more-drivers.test.js on upgrade-electron (the akko line of the Darmoshark test).
    #[test]
    fn telink_mice_get_a_summed_retry() {
        assert_eq!(REQUEST_SUMMED[..5], [0x04, 0x20, 0x00, 0x1a, 0x06]);
    }

    // test/review-fixes.test.js (F7) on upgrade-electron.
    #[test]
    fn an_out_of_range_byte_is_not_a_level() {
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0xc8, 0]), None);
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0, 0]), Some(Reply::Offline));
    }

    // test/webdrivers-2026-11-27.test.js on upgrade-electron: Akko's own receivers stay here.
    #[test]
    fn akko_receivers_stay_on_akko_next_to_a_gearhub_collection() {
        assert_eq!(detected_on(0x38ee, 0x0024, &[(0xff1c, 0x92, 1), (0xffff, 0x02, 2)]), Some("akko"));
    }

    #[test]
    fn requests_and_edge_cases() {
        // the summed and CHERRY requests carry the sum of bytes 3.. at bytes 1-2; Akko's doesn't
        for r in [REQUEST_SUMMED, REQUEST_CHERRY] {
            let sum: u16 = r[3..].iter().map(|&b| b as u16).sum();
            assert_eq!(r[1..3], sum.to_le_bytes());
        }
        assert_eq!(REQUEST[1..3], [0, 0]);
        assert_eq!(first_request(&test_device(0x046a, 0x00ea, "", &[(0xff1c, 0x92)])), &REQUEST_CHERRY);
        assert_eq!(first_request(&test_device(0x38ee, 0x0024, "", &[(0xff1c, 0x92)])), &REQUEST);
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 100, 2]), level(100, false));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 101, 0]), None);
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 50]), None); // too short
        assert_eq!(parse_reply(&[]), None);
        assert!(is_timeout("timeout waiting for battery response"));
        assert!(!is_timeout("Cannot write to hid device"));
        // any vendor with the collection; nothing without it
        assert!(Akko.matches(&test_device(0x320f, 0x226f, "", &[(0xff1c, 0x92)])));
        assert!(!Akko.matches(&test_device(0x38ee, 0x0024, "", &[(0xff1c, 0x93), (0xff1d, 0x92)])));
    }
}
