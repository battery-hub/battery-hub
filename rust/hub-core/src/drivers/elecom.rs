//! ELECOM BlueLED Mouse over Bluetooth (056e:00e5), ported from src/main/hid/drivers/elecom.js.
//! It names itself "Broadcom Bluetooth Wireless Mouse" and doesn't give Windows its battery, but
//! its consumer-control collection carries the standard HID Battery Strength usage (Generic Device
//! Controls page 0x06, usage 0x20):
//!
//! ```text
//! 03 <percent> <Bluetooth address, 6 bytes>       input report 3, 8 bytes
//! ```
//!
//! The mouse never sends that report by itself, so a calibration scan sees nothing; it answers
//! HidD_GetInputReport. The Electron app asked through get-input-report.ps1 (node-hid doesn't
//! expose that call) and gave the script 6 s; here it is `Hid::get_input_report`, which makes the
//! same call on a handle of its own like the script, with the same report id, length and time.
//! Checked on real hardware against the level shown by a direct read.

use std::time::Duration;

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x056e;
const PRODUCTS: [u16; 1] = [0x00e5];
const REPORT_ID: u8 = 0x03;
const REPORT_SIZE: usize = 8;
/// The consumer-control collection, where the battery usage lives.
const BATTERY_USAGE_PAGE: u16 = 0x0c;
const BATTERY_USAGE: u16 = 0x01;
const NOT_ANSWERING: &str = "mouse is not answering";
/// The Electron app stopped get-input-report.ps1 after this long (SCRIPT_TIMEOUT_MS).
const SCRIPT_TIMEOUT: Duration = Duration::from_millis(6000);

pub struct Elecom;

pub fn battery_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == BATTERY_USAGE_PAGE && c.usage == BATTERY_USAGE)
}

/// Input report 3 to a level (the mouse doesn't say whether it charges). 0 is what comes back
/// before the mouse has answered, not an empty battery.
pub fn parse_report(report: &[u8]) -> Option<Reading> {
    if report.len() < 2 || report[0] != REPORT_ID || report[1] == 0 || report[1] > 100 {
        return None;
    }
    Some(Reading::level(report[1]))
}

impl Driver for Elecom {
    fn id(&self) -> &'static str {
        "elecom"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && PRODUCTS.contains(&d.product_id) && battery_channel(d).is_some()
    }

    /// Any failure of the request (the collection won't open, HidD_GetInputReport fails or runs
    /// past the 6 s) is "mouse is not answering", as every failure of the PowerShell script was in
    /// the JS.
    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let ch = battery_channel(d).ok_or_else(|| "battery collection not present on this device".to_string())?;
        let report = hid
            .get_input_report(ch.path.as_c_str(), REPORT_ID, REPORT_SIZE, SCRIPT_TIMEOUT)
            .map_err(|_| NOT_ANSWERING.to_string())?;
        parse_report(&report).ok_or_else(|| NOT_ANSWERING.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;

    /// What the ELECOM BlueLED Mouse (056e:00e5, Bluetooth) enumerates as on Windows.
    fn blue_led() -> LogicalDevice {
        test_device(0x056e, 0x00e5, "Broadcom Bluetooth Wireless Mouse", &[(0x01, 0x02), (0x0c, 0x01), (0xff31, 0x01)])
    }

    // test/elecom.test.js on upgrade-electron.
    #[test]
    fn reads_battery_strength_from_byte_1_of_input_report_3() {
        // A real BlueLED Mouse at 92%; the rest is its Bluetooth address (replaced here).
        assert_eq!(parse_report(&[0x03, 0x5c, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66]), Some(Reading::level(92)));
        assert_eq!(parse_report(&[0x03, 100, 0, 0, 0, 0, 0, 0]), Some(Reading::level(100)));
    }

    #[test]
    fn ignores_other_reports_empty_and_out_of_range_levels() {
        assert_eq!(parse_report(&[0x02, 0x5c, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(parse_report(&[0x03]), None);
        assert_eq!(parse_report(&[]), None);
        assert_eq!(parse_report(&[0x03, 0xc8, 0, 0, 0, 0, 0, 0]), None);
        // An all-zero report is what the OS hands back when the mouse hasn't answered.
        assert_eq!(parse_report(&[0x03, 0, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn asks_the_consumer_control_collection_where_the_battery_usage_lives() {
        let d = blue_led();
        assert_eq!(battery_channel(&d), Some(&d.channels[1]));
        let mut without = blue_led();
        without.channels.truncate(1);
        assert_eq!(battery_channel(&without), None);
    }

    #[test]
    fn claims_only_the_blueled_mouse() {
        assert_eq!(detect(&blue_led()).map(|x| x.id()), Some("elecom"));
        let mut other = blue_led();
        other.product_id = 0x00e6;
        assert!(!Elecom.matches(&other));
        let mut logitech = blue_led();
        logitech.vendor_id = 0x046d;
        assert!(!Elecom.matches(&logitech));
        let mut without = blue_led();
        without.channels.truncate(1);
        assert!(!Elecom.matches(&without));
    }

    #[test]
    fn the_level_has_no_charging_state() {
        assert_eq!(parse_report(&[0x03, 1]).map(|r| r.charging), Some(None));
        // another usage on the consumer page is not the battery collection
        let d = test_device(0x056e, 0x00e5, "", &[(0x0c, 0x02)]);
        assert!(!Elecom.matches(&d));
    }
}
