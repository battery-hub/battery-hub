//! ATK N9 PRO headset (dongle 373b:11cb, cable 11ca; issue #289) and the first ATK N9 Ultra
//! (dongle 1204, cable 1203), ported from src/main/hid/drivers/atk-serial.js (upgrade-electron).
//!
//! They aren't read over HID: the dongle also shows up as a USB serial port (9600 baud, 8N1), and
//! ATK HUB talks to it there with 64-byte frames:
//!
//! ```text
//! request  02 <cmd> <sub> 00 ...        reply  <lead> <cmd> <sub> <d0> <d1> ...
//! 00 04    link: d1 = 1 while the headset is connected to the dongle
//! 00 03    battery: d1 bits 0-6 = level %, bit 7 = charging
//! ```
//!
//! From myfinder-device-battery (wushuai0802, engine/upstream-protocols.md, read off ATK HUB's
//! "n9-pro" model) as Wireless-Device-Battery-Monitor documents it (atk_serial.rs). Only these two
//! reads are sent. While ATK HUB holds the port, the headset can't be read.
//!
//! The port itself is handled by win::serial (the JS ran serial-exchange.ps1 for it).

use super::Driver;
use crate::win::serial::{self, Exchange, Failure};
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x373b;
const PRODUCTS: [u16; 4] = [0x11cb, 0x11ca, 0x1204, 0x1203];
const LINK: [u8; 2] = [0x00, 0x04];
const BATTERY: [u8; 2] = [0x00, 0x03];
/// Every request starts with this lead byte.
const LEAD: u8 = 0x02;
const FRAME: usize = 64;

pub struct AtkSerial;

/// The data bytes (`d0` on) of the frame answering `[cmd, sub]` in what the port returned, or
/// `None`. Frames are counted in 64s from the start; a cut-off last frame isn't read.
pub fn find_reply(bytes: &[u8], [cmd, sub]: [u8; 2]) -> Option<&[u8]> {
    bytes.chunks_exact(FRAME).find(|f| f[1] == cmd && f[2] == sub).map(|f| &f[3..])
}

/// The battery answer's data: `d1` = level in bits 0-6 (1-100 counts), charging in bit 7.
pub fn parse_battery(data: Option<&[u8]>) -> Option<Reading> {
    let d1 = *data?.get(1)?;
    let level = d1 & 0x7f;
    (1..=100).contains(&level).then(|| Reading::new(level, d1 & 0x80 != 0))
}

/// Both reads in one go over the dongle's serial port, one answer per request.
fn exchange(d: &LogicalDevice, requests: &[[u8; 2]]) -> Res<Vec<Vec<u8>>> {
    let requests = requests.iter().map(|r| vec![LEAD, r[0], r[1]]).collect();
    serial::exchange(&Exchange::new(d.vendor_id, d.product_id, requests)).map_err(|f| {
        match f {
            Failure::NoPort => "no serial port for the headset",
            Failure::Busy => "serial port is busy (is ATK HUB open?)",
            Failure::Failed => "headset is not answering",
        }
        .to_string()
    })
}

impl Driver for AtkSerial {
    fn id(&self) -> &'static str {
        "atk-serial"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && PRODUCTS.contains(&d.product_id)
    }

    /// hid-client.js SLOW_DRIVERS (the drivers that fell back to a PowerShell script).
    fn slow(&self) -> bool {
        true
    }

    fn read_battery(&self, _hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let answers = exchange(d, &[LINK, BATTERY])?;
        let answer = |i: usize| answers.get(i).map(Vec::as_slice).unwrap_or(&[]);
        if let Some(link) = find_reply(answer(0), LINK) {
            if link.get(1) != Some(&1) {
                return Err("headset is off".into());
            }
        }
        parse_battery(find_reply(answer(1), BATTERY)).ok_or_else(|| "headset is not answering".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;

    fn frame(cmd: u8, sub: u8, d1: u8) -> Vec<u8> {
        let mut f = vec![0u8; 64];
        f[0] = 0x02;
        f[1] = cmd;
        f[2] = sub;
        f[4] = d1;
        f
    }

    // test/scan-1129.test.js 'ATK N9 PRO: serial frames'
    #[test]
    fn serial_frames() {
        let stream = [frame(0x11, 0x01, 9), frame(0x00, 0x03, 0x80 | 80)].concat();
        assert_eq!(parse_battery(find_reply(&stream, [0x00, 0x03])), Some(Reading::new(80, true)));
        assert_eq!(find_reply(&stream, [0x00, 0x04]), None);
    }

    #[test]
    fn battery_levels_and_link() {
        assert_eq!(parse_battery(find_reply(&frame(0x00, 0x03, 55), BATTERY)), Some(Reading::new(55, false)));
        assert_eq!(parse_battery(find_reply(&frame(0x00, 0x03, 100), BATTERY)), Some(Reading::new(100, false)));
        assert_eq!(parse_battery(find_reply(&frame(0x00, 0x03, 0x80 | 100), BATTERY)), Some(Reading::new(100, true)));
        assert_eq!(parse_battery(find_reply(&frame(0x00, 0x03, 0), BATTERY)), None);
        assert_eq!(parse_battery(find_reply(&frame(0x00, 0x03, 0x80), BATTERY)), None);
        assert_eq!(parse_battery(find_reply(&frame(0x00, 0x03, 101), BATTERY)), None);
        assert_eq!(parse_battery(None), None);
        assert_eq!(parse_battery(Some(&[0x00])), None);
        // the data starts at d0: d1 is the link state
        let link = frame(0x00, 0x04, 1);
        assert_eq!(find_reply(&link, LINK).map(|d| (d.len(), d[1])), Some((61, 1)));
        // a cut-off frame isn't read; the lead byte isn't checked
        assert_eq!(find_reply(&link[..63], LINK), None);
        let mut other_lead = frame(0x00, 0x03, 42);
        other_lead[0] = 0x5a;
        assert_eq!(parse_battery(find_reply(&other_lead, BATTERY)), Some(Reading::new(42, false)));
        assert_eq!(find_reply(&[], LINK), None);
    }

    // test/scan-1129.test.js 'every new device goes to the driver meant for it'
    #[test]
    fn claims_the_n9_dongles_and_cables() {
        let d = test_device(0x373b, 0x11cb, "", &[(0x0c, 1), (0xff02, 2)]);
        assert_eq!(crate::drivers::detect(&d).map(|x| x.id()), Some("atk-serial"));
        for pid in [0x11cb, 0x11ca, 0x1204, 0x1203] {
            assert!(AtkSerial.matches(&test_device(0x373b, pid, "", &[])));
        }
        assert!(!AtkSerial.matches(&test_device(0x373b, 0x1085, "", &[(0xff02, 2)])));
        assert!(!AtkSerial.matches(&test_device(0x3554, 0x11cb, "", &[])));
        assert!(AtkSerial.slow());
    }
}
