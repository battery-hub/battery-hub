//! Nintendo Switch Pro Controllers and the many clones that copy them (057e:2009; issue #232:
//! YUYIU), plus Joy-Cons, over Bluetooth. Ported from src/main/hid/drivers/nintendo.js.
//! Sources: dekuNukem/Nintendo_Switch_Reverse_Engineering (bluetooth_hid_notes.md,
//! bluetooth_hid_subcommands_notes.md) and Linux's hid-nintendo.c (joycon_parse_battery_status).
//!
//! In its default mode the controller sends simple report 0x3F, which has no battery. Every answer
//! to a subcommand (report 0x21) and every full report (0x30) does, in byte 2: bits 7-5 are the
//! level, 0 (critical) to 4 (full), and bit 4 is set while charging. So the controller is asked
//! for its device info (subcommand 0x02), which changes nothing on it, through output report 0x01:
//!
//! ```text
//! 01 <counter> 00 01 40 40 00 01 40 40 02     (the 8 bytes after the counter are "no rumble")
//! ```
//!
//! Only five steps, so the level reads 100, 75, 50, 25 or 10.

use std::sync::atomic::{AtomicU8, Ordering};

use super::exchange::{exchange, pad};
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

/// (vendor, product). Pro Controller, Joy-Con (L), Joy-Con (R); and pads Linux's hid-nintendo.c and SDL read
/// the same way, not confirmed on hardware: Nintendo's SNES, N64 and Mega Drive pads, two PDP Afterglow /
/// REALMz, HORI's Wireless Pad. (upgrade-electron 5bc36cd)
const PRODUCTS: [(u16, u16); 9] = [
    (0x057e, 0x2009),
    (0x057e, 0x2006),
    (0x057e, 0x2007),
    (0x057e, 0x2017),
    (0x057e, 0x2019),
    (0x057e, 0x201e),
    (0x0e6f, 0x018c),
    (0x0e6f, 0x0186),
    (0x0f0d, 0x00f6),
];
const LEVELS: [u8; 5] = [10, 25, 50, 75, 100];
const DEVICE_INFO: u8 = 0x02;
/// Only the bytes that matter: hidapi pads a short write to the report's real length, while a
/// write longer than it fails, and clones don't all declare the same length.
const LENGTH: usize = 11;
const TIMEOUT_MS: u64 = 2000;
const NOT_ANSWERING: &str = "controller is not answering";

pub struct Nintendo;

/// The gamepad (or joystick) collection: the first on the Generic Desktop page with usage 5 or 4.
fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0x01 && (c.usage == 0x05 || c.usage == 0x04))
}

/// Requests made so far, shared by every controller (the JS module-level `counter`). The byte
/// wraps at 256, a multiple of 16, so the packet counter it gives runs 1, 2, ... 15, 0, 1, ... as
/// the JS `counter = (counter + 1) & 0x0f` does.
static COUNTER: AtomicU8 = AtomicU8::new(0);

/// The packet counter (0-15) for the request after `previous` requests.
fn counter_after(previous: u8) -> u8 {
    previous.wrapping_add(1) & 0x0f
}

fn request_with(counter: u8) -> Vec<u8> {
    pad(&[0x01, counter, 0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40, DEVICE_INFO], LENGTH)
}

/// The device-info request with the next packet counter (JS `request()`).
pub fn request() -> Vec<u8> {
    request_with(counter_after(COUNTER.fetch_add(1, Ordering::Relaxed)))
}

/// A reading from report 0x21 or 0x30, or `None` for any other report.
pub fn parse_report(f: &[u8]) -> Option<Reading> {
    if f.len() < 3 || (f[0] != 0x21 && f[0] != 0x30) {
        return None;
    }
    let level = f[2] >> 5;
    if level > 4 {
        return None;
    }
    Some(Reading::new(LEVELS[level as usize], f[2] & 0x10 != 0))
}

/// JS `if (/^timeout/.test(e.message)) throw new Error('controller is not answering')`.
fn not_answering(e: String) -> String {
    if e.starts_with("timeout") {
        NOT_ANSWERING.to_string()
    } else {
        e
    }
}

impl Driver for Nintendo {
    fn id(&self) -> &'static str {
        "nintendo"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        PRODUCTS.contains(&(d.vendor_id, d.product_id)) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let channel = channel_of(d).ok_or_else(|| "no gamepad channel".to_string())?;
        let request = request();
        exchange(hid, channel, &request, parse_report, TIMEOUT_MS).map_err(not_answering)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use crate::drivers::exchange::TIMEOUT;

    // Same vectors as test/nintendo.test.js in the Electron app.
    #[test]
    fn a_switch_pro_controller_or_clone_on_bluetooth_is_claimed_by_its_gamepad_collection() {
        let pad = |product_id| test_device(0x057e, product_id, "Pro Controller", &[(1, 5)]);
        assert!(Nintendo.matches(&pad(0x2009)));
        assert!(Nintendo.matches(&pad(0x2006)));
        assert!(!Nintendo.matches(&pad(0x0306)));
        assert!(!Nintendo.matches(&test_device(0x057e, 0x2009, "Pro Controller", &[])));
    }

    #[test]
    fn the_battery_comes_from_byte_2_of_reports_0x21_and_0x30() {
        assert_eq!(parse_report(&[0x21, 0x05, 0x90]), Some(Reading::new(100, true)));
        assert_eq!(parse_report(&[0x30, 0x05, 0x60]), Some(Reading::new(75, false)));
        assert_eq!(parse_report(&[0x21, 0x05, 0x20]), Some(Reading::new(25, false)));
        assert_eq!(parse_report(&[0x3f, 0x00, 0x80]), None);
    }

    #[test]
    fn the_request_asks_for_device_info_with_no_rumble_short_enough_for_any_clone() {
        let r = request();
        assert_eq!(r.len(), 11);
        assert_eq!(r[2..11], [0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40, 0x02]);
        assert_eq!(r[0], 0x01);
        // The counter is the only part that changes: the next request carries the next value.
        assert!(r[1] <= 0x0f);
        assert_eq!(request()[1], (r[1] + 1) & 0x0f);
    }

    #[test]
    fn the_counter_runs_0_to_15_and_wraps() {
        assert_eq!(counter_after(0), 1);
        assert_eq!(counter_after(14), 15);
        assert_eq!(counter_after(15), 0);
        // The JS counter after n requests is n % 16, also once the stored byte has wrapped.
        let mut previous = 0u8;
        for n in 1..=600u32 {
            assert_eq!(u32::from(counter_after(previous)), n % 16);
            previous = previous.wrapping_add(1);
        }
        assert_eq!(request_with(15)[1], 15);
    }

    #[test]
    fn joysticks_and_joy_cons_are_claimed_and_other_pages_are_not() {
        assert!(Nintendo.matches(&test_device(0x057e, 0x2007, "Joy-Con (R)", &[(1, 4)])));
        // The first gamepad or joystick collection, whichever comes first.
        let d = test_device(0x057e, 0x2009, "Pro Controller", &[(0xff00, 1), (1, 4), (1, 5)]);
        assert_eq!(channel_of(&d).unwrap().path_str(), "p1");
        assert!(!Nintendo.matches(&test_device(0x057e, 0x2009, "Pro Controller", &[(1, 2), (0xff00, 5)])));
        assert!(!Nintendo.matches(&test_device(0x054c, 0x2009, "Pro Controller", &[(1, 5)])));
    }

    #[test]
    fn levels_above_full_and_short_frames_are_not_readings() {
        for byte in [0xa0, 0xc0, 0xe0, 0xf0] {
            assert_eq!(parse_report(&[0x21, 0x00, byte]), None);
        }
        assert_eq!(parse_report(&[0x30, 0x00, 0x00]), Some(Reading::new(10, false))); // critical
        assert_eq!(parse_report(&[0x30, 0x00, 0x50]), Some(Reading::new(50, true)));
        assert_eq!(parse_report(&[0x21, 0x05]), None);
        assert_eq!(parse_report(&[]), None);
    }

    #[test]
    fn a_timeout_means_the_controller_is_not_answering() {
        assert_eq!(not_answering(TIMEOUT.to_string()), NOT_ANSWERING);
        assert_eq!(not_answering("Cannot write to hid device".into()), "Cannot write to hid device");
        assert_eq!(not_answering("could not read data from device".into()), "could not read data from device");
    }
}
