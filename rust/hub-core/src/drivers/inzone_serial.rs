//! SONY INZONE H9 / H7 (the first versions) over the dongle's USB serial port, 054C:0E53 (pull
//! request #461 by xunmo1, issue #475), ported from src/main/hid/drivers/inzone-serial.js
//! (upgrade-electron 0471b80, 0059efc).
//!
//! This dongle has no 0xFF04 command collection, so the HID read the INZONE driver does for the
//! Buds, the H5 and the H9 II never sees it. Its HID collections are consumer controls (0x000C),
//! two vendor pages that never carry a battery frame (0xFF00, and 0xFF03 with feature reports
//! 0xA0/0xA1) and 0xFF01 (8 in, 2 out). The control channel is the dongle's USB serial port
//! (MI_06, the stock usbser driver): 460800 8N1, DTR and RTS raised - the settings INZONE Hub's
//! own serial wrapper applies. It carries the same packets as the HID dongles, unframed:
//!
//! ```text
//! request  01 00 FC 08 96 C3 41 04 01 <TID lo> <TID hi> <sum>
//! reply    04 FF 0B 00 96 C3 14 04 10 <TID lo> <TID hi> <charger> <level> <sum>
//! ```
//!
//! 41 is to the headset (4) from the PC (1), 04 is the battery event, 01 is GET.
//!
//! The level byte is 0-100 on battery. While the headset charges the byte carries a +100 offset:
//! a full H9 answered 0x64 (100) on battery and 0xC8 (200) while charging, and 0x32 (50) on
//! battery at half charge. The charger byte reads 0x00 and 0x01 with those two.
//!
//! A serial port cannot be shared, so INZONE Hub holding it is reported rather than worked around.
//! The port itself is handled by win::serial (the JS ran serial-exchange.ps1 for it).

use super::Driver;
use crate::win::serial::{self, Exchange, Failure};
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x054c;
const PRODUCT: u16 = 0x0e53;
const BAUD: u32 = 460_800;
const TID: u16 = 0x0001;
const REPLY_PREFIX: [u8; 3] = [0x04, 0xff, 0x0b];
const REPLY_LENGTH: usize = 14;
const ATTEMPTS: usize = 2;
const OFF_SENTINEL: u8 = 0xff;
/// How long the port is given to answer.
const TIMEOUT_MS: u64 = 1500;

pub struct InzoneSerial;

fn low_byte(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b))
}

/// The 12-byte battery GET. The checksum covers everything after the four-byte header.
pub fn request(tid: u16) -> Vec<u8> {
    let [lo, hi] = tid.to_le_bytes();
    let mut body = vec![0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01, lo, hi];
    let sum = low_byte(&body[4..]);
    body.push(sum);
    body
}

/// The battery event's (status, level) in what the port returned. The reply can be preceded by a
/// notification fragment, so it is looked for rather than assumed at offset 0.
pub fn parse_frame(bytes: &[u8]) -> Option<(u8, u8)> {
    bytes.windows(REPLY_LENGTH).find_map(|p| {
        (p[..3] == REPLY_PREFIX && low_byte(&p[3..13]) == p[13]).then_some((p[11], p[12]))
    })
}

/// What a battery event says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Level(Reading),
    Off,
}

/// The reading for a battery event, `Off` when the headset is off, or None when the level is not
/// one this protocol uses.
pub fn to_reading(status: u8, level: u8) -> Option<Event> {
    if level == OFF_SENTINEL {
        return Some(Event::Off);
    }
    if level > 100 {
        let capacity = level - 100;
        return (capacity <= 100).then(|| Event::Level(Reading::new(capacity, true)));
    }
    Some(Event::Level(Reading::new(level, status != 0)))
}

/// The battery GET over the dongle's serial port: what came back for it.
fn exchange() -> Res<Vec<u8>> {
    let mut x = Exchange::new(VENDOR, PRODUCT, vec![request(TID)]);
    x.baud = BAUD;
    x.dtr = true;
    x.frame_length = request(TID).len();
    x.reply_prefix = REPLY_PREFIX.to_vec();
    x.reply_length = REPLY_LENGTH;
    x.timeout_ms = TIMEOUT_MS;
    let answers = serial::exchange(&x).map_err(|f| {
        match f {
            Failure::NoPort => "INZONE dongle is not connected",
            Failure::Busy => "serial port is busy - close INZONE Hub",
            Failure::Failed => "headset is not answering",
        }
        .to_string()
    })?;
    Ok(answers.into_iter().next().unwrap_or_default())
}

/// readBattery's attempts over `exchange`. No answer at all means the headset is off, as it does
/// for the other Sony headsets: the dongle stays plugged in and silent while the headset is away.
pub fn read_with(mut exchange: impl FnMut() -> Res<Vec<u8>>) -> Res<Reading> {
    for _ in 0..ATTEMPTS {
        let Some((status, level)) = parse_frame(&exchange()?) else { continue };
        return match to_reading(status, level) {
            None => Err("headset is not answering".into()), // a level this protocol doesn't use
            Some(Event::Off) => Err("headset is off".into()),
            Some(Event::Level(reading)) => Ok(reading),
        };
    }
    Err("headset is off".into())
}

impl Driver for InzoneSerial {
    fn id(&self) -> &'static str {
        "inzone-serial"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && d.product_id == PRODUCT
    }

    /// Read over a serial port, as atk-serial and kraken-serial (the JS ran a PowerShell script).
    fn slow(&self) -> bool {
        true
    }

    fn read_battery(&self, _hid: &mut Hid, _d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_with(exchange)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;

    /// The reply the dongle gave at 50% on battery (test/inzone-serial.test.js).
    const REPLY: [u8; 14] = [0x04, 0xff, 0x0b, 0x00, 0x96, 0xc3, 0x14, 0x04, 0x10, 0x01, 0x00, 0x00, 0x32, 0xb4];
    const CHARGING: [u8; 14] = [0x04, 0xff, 0x0b, 0x00, 0x96, 0xc3, 0x14, 0x04, 0x10, 0x01, 0x00, 0x01, 0xc8, 0x4b];

    fn lvl(capacity: u8, charging: bool) -> Option<Event> {
        Some(Event::Level(Reading::new(capacity, charging)))
    }

    #[test]
    fn the_battery_request_for_tid_1_matches_the_protocol_notes() {
        assert_eq!(request(TID), [0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01, 0x01, 0x00, 0xa0]);
    }

    #[test]
    fn the_captured_reply_reads_status_0_and_level_50() {
        assert_eq!(parse_frame(&REPLY), Some((0x00, 0x32)));
    }

    #[test]
    fn the_reply_is_found_even_after_a_notification_fragment() {
        assert_eq!(parse_frame(&[&[0x04, 0xff, 0x09][..], &REPLY].concat()), Some((0x00, 0x32)));
    }

    #[test]
    fn a_bad_checksum_is_not_mistaken_for_a_battery_reply() {
        let mut p = REPLY;
        p[13] = p[13].wrapping_add(1);
        assert_eq!(parse_frame(&p), None);
        assert_eq!(parse_frame(&REPLY[..13]), None, "a cut-off reply is not read");
    }

    #[test]
    fn the_level_is_0_to_100_on_battery_with_a_100_offset_while_charging() {
        assert_eq!(to_reading(0x00, 0x32), lvl(50, false));
        assert_eq!(to_reading(0x00, 0x64), lvl(100, false));
        assert_eq!(to_reading(0x00, 0x00), lvl(0, false));
        assert_eq!(to_reading(0x01, 0xc8), lvl(100, true));
        assert_eq!(to_reading(0x01, 0x96), lvl(50, true));
    }

    // and test/check-1212.test.js 'INZONE H9/H7 serial: a level outside the protocol is "not
    // answering", not a crash (#461)'
    #[test]
    fn ff_means_off_and_anything_beyond_the_two_ranges_is_no_reading() {
        assert_eq!(to_reading(0x00, 0xff), Some(Event::Off));
        assert_eq!(to_reading(0x01, 0xc9), None);
        assert_eq!(to_reading(0x01, 0xfe), None);
        let mut unusable = REPLY;
        unusable[12] = 0xc9;
        unusable[13] = low_byte(&unusable[3..13]);
        assert_eq!(read_with(|| Ok(unusable.to_vec())), Err("headset is not answering".to_string()));
    }

    #[test]
    fn matches_only_the_h9_h7_dongle() {
        assert!(InzoneSerial.matches(&test_device(0x054c, 0x0e53, "", &[])));
        assert!(!InzoneSerial.matches(&test_device(0x054c, 0x0ec2, "", &[])), "INZONE Buds");
        assert!(!InzoneSerial.matches(&test_device(0x054c, 0x0ce6, "", &[])), "DualSense");
        assert!(!InzoneSerial.matches(&test_device(0x046d, 0x0e53, "", &[])), "Logitech");
        assert!(InzoneSerial.slow());
    }

    #[test]
    fn the_driver_list_keeps_the_sony_products_apart() {
        let id = |d: &LogicalDevice| crate::drivers::detect(d).map(|x| x.id());
        assert_eq!(id(&test_device(0x054c, 0x0e53, "", &[])), Some("inzone-serial"));
        assert_eq!(id(&test_device(0x054c, 0x0ec2, "", &[(0xff04, 0x0001)])), Some("inzone"));
        assert_eq!(id(&test_device(0x054c, 0x0ce6, "", &[(0x0001, 0x0005)])), Some("playstation"));
    }

    #[test]
    fn reads_the_level_and_charging() {
        assert_eq!(read_with(|| Ok(REPLY.to_vec())), Ok(Reading::new(50, false)));
        assert_eq!(read_with(|| Ok(CHARGING.to_vec())), Ok(Reading::new(100, true)));
    }

    #[test]
    fn no_answer_twice_means_the_headset_is_off() {
        let mut calls = 0;
        assert_eq!(
            read_with(|| {
                calls += 1;
                Ok(vec![])
            }),
            Err("headset is off".to_string())
        );
        assert_eq!(calls, 2);
        // the second attempt's answer is used
        let mut answers = vec![REPLY.to_vec(), vec![]];
        assert_eq!(read_with(|| Ok(answers.pop().unwrap())), Ok(Reading::new(50, false)));
        let mut off = REPLY;
        off[12] = 0xff;
        off[13] = low_byte(&off[3..13]);
        assert_eq!(read_with(|| Ok(off.to_vec())), Err("headset is off".to_string()));
    }

    #[test]
    fn a_failed_exchange_is_passed_on() {
        assert_eq!(read_with(|| Err("serial port is busy - close INZONE Hub".into())), Err("serial port is busy - close INZONE Hub".to_string()));
    }

    // The dongle calls itself "INZONE H9 / INZONE H7", which has none of the words the icon rules
    // look for, so the icon comes from the driver id, as it does for MCHOSE and Audeze.
    #[test]
    fn the_headset_gets_the_headset_icon() {
        assert_eq!(crate::icons::icon_for("INZONE H9 / INZONE H7", "inzone-serial"), "headset");
        assert_eq!(crate::icons::icon_for("INZONE H9 / INZONE H7", ""), "plug");
    }
}
