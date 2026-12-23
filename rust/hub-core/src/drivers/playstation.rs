//! Sony DualSense and DualShock 4 controllers, ported from src/main/hid/drivers/playstation.js.
//! They send a stream of input reports with the battery inside. Offsets follow Linux's
//! hid-playstation.c.
//!
//! Over Bluetooth a controller starts with a short report that has no battery in it, which
//! Windows pads with zeros, so report 0x01 means nothing there. Reading the calibration feature
//! report (0x05) moves it to the full report (0x31 or 0x11), as Steam and DS4Windows do.

use std::time::{Duration, Instant};

use super::Driver;
use crate::identity::address;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

const SONY: u16 = 0x054c;
const DUALSENSE: [u16; 2] = [0x0ce6, 0x0df2]; // DualSense, DualSense Edge
const DUALSHOCK4: [u16; 3] = [0x05c4, 0x09cc, 0x0ba0]; // v1, v2, wireless adapter
const ADAPTER: u16 = 0x0ba0;
const LISTEN: Duration = Duration::from_millis(1500);
const LISTEN_SLICE_MS: i32 = 100;
const FULL_REPORT_ID: u8 = 0x05;
const FULL_REPORT_SIZE: usize = 41;
const BLUETOOTH_HID: &str = "00001124-0000-1000-8000-00805f9b34fb";

pub struct PlayStation;

fn channel(device: &LogicalDevice) -> Option<&crate::Channel> {
    device.channels.iter().find(|c| c.usage_page == 0x01 && c.usage == 0x05)
}

/// Each unit is 10%, and the value means "at least that much".
fn level(units: u8) -> u8 {
    (units * 10 + 5).min(100)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    Level(Reading),
    /// The wireless adapter has no controller.
    Off,
    /// A DualShock 4 copy on USB with an empty status byte (JS `{ noLevel: true }`).
    NoLevel,
}

pub fn parse_dualsense(frame: &[u8], bluetooth: bool) -> Option<Parsed> {
    if frame.first() != Some(&(if bluetooth { 0x31 } else { 0x01 })) {
        return None;
    }
    let status = *frame.get(if bluetooth { 54 } else { 53 })?;
    let units = status & 0x0f;
    match status >> 4 {
        0x0 => Some(Parsed::Level(Reading::new(level(units), false))),
        0x1 => Some(Parsed::Level(Reading::new(level(units), true))),
        0x2 => Some(Parsed::Level(Reading::new(100, true))),
        _ => None, // temperature or charging fault: no trustworthy level
    }
}

/// Sony's wireless adapter keeps sending mostly empty reports with no controller connected.
/// Linux tells by bit 2 of the second status byte, set while the adapter has no controller.
pub fn parse_dualshock4(frame: &[u8], bluetooth: bool, adapter: bool) -> Option<Parsed> {
    if frame.first() != Some(&(if bluetooth { 0x11 } else { 0x01 })) {
        return None;
    }
    if adapter && !bluetooth && frame.get(31).is_some_and(|b| b & 0x04 != 0) {
        return Some(Parsed::Off);
    }
    let status = *frame.get(if bluetooth { 32 } else { 30 })?;
    let units = status & 0x0f;
    let cable = status & 0x10 != 0;
    // A real one on USB is on its cable, so bit 4 is set. A copy on its own dongle leaves the byte at 0.
    if !bluetooth && !adapter && status == 0 {
        return Some(Parsed::NoLevel);
    }
    if !cable {
        return Some(Parsed::Level(Reading::new(level(units.min(10)), false)));
    }
    match units {
        0..=10 => Some(Parsed::Level(Reading::new(level(units), true))),
        11 => Some(Parsed::Level(Reading::new(100, true))),
        _ => None,
    }
}

impl Driver for PlayStation {
    fn id(&self) -> &'static str {
        "playstation"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == SONY
            && (DUALSENSE.contains(&d.product_id) || DUALSHOCK4.contains(&d.product_id))
            && channel(d).is_some()
    }

    fn needs_identify(&self) -> bool {
        true
    }

    /// The Bluetooth address, which over USB only the pairing report knows. It is stored backwards.
    fn identify(&self, hid: &mut Hid, d: &LogicalDevice) -> Res<Option<String>> {
        let ch = channel(d).ok_or_else(|| "no command channel".to_string())?;
        let (id, size) = if DUALSENSE.contains(&d.product_id) { (0x09, 20) } else { (0x12, 16) };
        let report = hid.get_feature_report(ch.path.as_c_str(), id, size)?;
        let hex: String = report.iter().skip(1).take(6).rev().map(|b| format!("{b:02x}")).collect();
        Ok(address(&hex))
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let ch = channel(d).ok_or_else(|| "no command channel".to_string())?;
        let path = ch.path.as_c_str();
        let bluetooth = ch.path_str().to_ascii_lowercase().contains(BLUETOOTH_HID);
        let dualsense = DUALSENSE.contains(&d.product_id);
        let adapter = d.product_id == ADAPTER;

        hid.acquire(path)?;
        hid.read_queued(path)?;
        let deadline = Instant::now() + LISTEN;
        let mut asked_for_full_report = false;
        while Instant::now() < deadline {
            let frame = hid.read(path, LISTEN_SLICE_MS)?;
            if frame.is_empty() {
                continue;
            }
            let parsed = if dualsense {
                parse_dualsense(&frame, bluetooth)
            } else {
                parse_dualshock4(&frame, bluetooth, adapter)
            };
            match parsed {
                Some(Parsed::Level(r)) => return Ok(r),
                Some(Parsed::Off) => return Err("device is off".into()),
                Some(Parsed::NoLevel) => return Err("controller gives no battery level over this connection".into()),
                None => {}
            }
            if bluetooth && frame[0] == 0x01 && !asked_for_full_report {
                asked_for_full_report = true;
                hid.get_feature_report(path, FULL_REPORT_ID, FULL_REPORT_SIZE)?;
            }
        }
        Err("device is off".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lvl(capacity: u8, charging: bool) -> Option<Parsed> {
        Some(Parsed::Level(Reading::new(capacity, charging)))
    }

    // Same vectors as test/protocols.test.js in the Electron app.
    #[test]
    fn dualsense_usb_and_bluetooth() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        usb[53] = 0x07;
        assert_eq!(parse_dualsense(&usb, false), lvl(75, false));
        usb[53] = 0x14;
        assert_eq!(parse_dualsense(&usb, false), lvl(45, true));
        usb[53] = 0x2a;
        assert_eq!(parse_dualsense(&usb, false), lvl(100, true));
        usb[53] = 0xa0;
        assert_eq!(parse_dualsense(&usb, false), None);
        let mut bt = vec![0u8; 78];
        bt[0] = 0x31;
        bt[54] = 0x09;
        assert_eq!(parse_dualsense(&bt, true), lvl(95, false));
    }

    #[test]
    fn short_bluetooth_report_is_not_an_empty_battery() {
        let mut short = vec![0u8; 78];
        short[0] = 0x01;
        assert_eq!(parse_dualsense(&short, true), None);
        assert_eq!(parse_dualshock4(&short, true, false), None);
    }

    #[test]
    fn dualshock4_usb_bluetooth_and_adapter() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        usb[30] = 0x05;
        assert_eq!(parse_dualshock4(&usb, false, false), lvl(55, false));
        usb[30] = 0x1b;
        assert_eq!(parse_dualshock4(&usb, false, false), lvl(100, true));
        let mut bt = vec![0u8; 78];
        bt[0] = 0x11;
        bt[32] = 0x12;
        assert_eq!(parse_dualshock4(&bt, true, false), lvl(25, true));

        let mut a = vec![0u8; 64];
        a[0] = 0x01;
        a[31] = 0x04;
        assert_eq!(parse_dualshock4(&a, false, true), Some(Parsed::Off));
        a[31] = 0x00;
        a[30] = 0x05;
        assert_eq!(parse_dualshock4(&a, false, true), lvl(55, false));
        a[31] = 0x04; // only the adapter is checked
        assert_eq!(parse_dualshock4(&a, false, false), lvl(55, false));
    }
}
