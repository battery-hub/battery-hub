//! VXE / Kysona-family wireless mice (shared Compx OEM firmware), ported from
//! src/main/hid/drivers/kysona.js. Source: Linux's drivers/hid/hid-kysona.c and hid-pulsar.c.
//!
//! Request: output report 0x08, sub-command 0x04, fixed trailing checksum 0x49 (17 bytes).
//! The answer arrives as an input report on the same 0xFF02 collection:
//!   [6] capacity percent, [7] charging flag, [8..10] voltage in mV, big-endian.
//! The receiver also answers whether it has the mouse at all (sub-command 0x03, checksum 0x4a):
//!   [6] = 1 while connected, 0 when not, which includes a mouse napping about 10 s after its last
//!   move. VXE's own app (V HUB) treats that as sleeping and keeps the last level, so it is
//!   "mouse is asleep" here too (as on the Electron branch upgrade-electron).
//!
//! This first Rust slice claims only VXE's own vendor id (0x3554) and reads the input-report way.
//! Still to port from the JS: the other brands on this chip (ATK, VGN, Pulsar, G-Wolves, Redragon
//! and friends), the feature-report-only receivers and the split 0xFF01 answer channel.

use std::time::{Duration, Instant};

use super::Driver;
use crate::device::{Kind, LogicalDevice};
use crate::hid::Hid;
use crate::{ReadError, Reading};

const VXE: u16 = 0x3554;
/// Under VXE's vendor id but another protocol: the Compx keyboard receiver (compx.js) and the
/// Lofree / Zebronics receivers that table.js describes.
const NOT_THIS_PROTOCOL: [u16; 3] = [0xfa09, 0xfa0a, 0xfc0a];
const USAGE_PAGE_COMMAND: u16 = 0xff02;
const FRAME_LENGTH: usize = 17;
const BATTERY_REQUEST: [u8; FRAME_LENGTH] = [0x08, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x49];
const STATUS_REQUEST: [u8; FRAME_LENGTH] = [0x08, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x4a];
/// "Not connected" this many times in a row; one can catch the switch moving.
const OFF_ANSWERS: u32 = 2;
const ASLEEP: &str = "mouse is asleep";
const RESPONSE_TIMEOUT: Duration = Duration::from_millis(4000);
/// This firmware often ignores a single request; poke until it answers.
const REPOKE: Duration = Duration::from_millis(500);
const READ_SLICE_MS: i32 = 100;

pub struct Kysona;

/// One raw frame to a reading, or `None` if it isn't a usable battery frame.
/// At 100 the mouse is full: it keeps saying "charging" on its cable, so that reads as done.
pub fn parse_frame(arr: &[u8]) -> Option<Reading> {
    if arr.len() < 8 || arr[1] != 0x04 {
        return None;
    }
    match arr[0] {
        0x08 => {
            let capacity = arr[6];
            // the firmware sometimes sends a zeroed "not ready yet" frame; wait for a real one
            if !(1..=100).contains(&capacity) {
                return None;
            }
            let hi = *arr.get(8).unwrap_or(&0) as u16;
            let lo = *arr.get(9).unwrap_or(&0) as u16;
            // charging only when byte 7 is 1, as ATK/VXE's own hub reads it
            Some(Reading { capacity, charging: Some(capacity < 100 && arr[7] == 1), voltage_mv: Some((hi << 8) | lo) })
        }
        // Report 0x09 is the same answer from receivers that send it on another collection.
        0x09 => {
            let mut capacity = arr[6] & 0x7f;
            if (arr[5] == 0x01 || arr[4] == 0x0a) && capacity <= 10 {
                capacity *= 10;
            }
            if !(1..=100).contains(&capacity) {
                return None;
            }
            Some(Reading { capacity, charging: Some(capacity < 100 && (arr[7] != 0 || arr[6] & 0x80 != 0)), voltage_mv: None })
        }
        _ => None,
    }
}

/// The receiver's answer to the status request: `Some(true)` while it has the mouse,
/// `Some(false)` when it doesn't, `None` for any other frame. Checksum checked as Linux does.
pub fn parse_status(arr: &[u8]) -> Option<bool> {
    if arr.len() < FRAME_LENGTH || (arr[0] != 0x08 && arr[0] != 0x09) || arr[1] != 0x03 || arr[6] > 1 {
        return None;
    }
    let sum = arr[..FRAME_LENGTH - 1].iter().fold(0u8, |s, b| s.wrapping_add(*b));
    if 0x55u8.wrapping_sub(sum) != arr[FRAME_LENGTH - 1] {
        return None;
    }
    Some(arr[6] == 1)
}

fn command_channel(d: &LogicalDevice) -> Option<&crate::Channel> {
    d.find_channel(USAGE_PAGE_COMMAND, None)
}

impl Driver for Kysona {
    fn id(&self) -> &'static str {
        "kysona"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VXE && !NOT_THIS_PROTOCOL.contains(&d.product_id) && command_channel(d).is_some()
    }

    fn kind(&self, _: &LogicalDevice) -> Kind {
        Kind::Mouse
    }

    /// Ask whether the receiver has the mouse, and for the battery only while it says yes. A
    /// battery request makes the receiver try to reach the mouse, and while it tries, its status
    /// answer can say "connected" for a mouse that is asleep, so the status question goes on until
    /// the battery answers. A receiver that never answers it gets the battery request anyway.
    fn read(&self, hid: &mut Hid, d: &LogicalDevice) -> Result<Reading, ReadError> {
        let ch = command_channel(d).ok_or_else(|| ReadError::Failed("no command channel".into()))?;
        let path = ch.path.as_c_str();
        hid.drain(path)?;

        let deadline = Instant::now() + RESPONSE_TIMEOUT;
        let mut next_poke = Instant::now();
        let mut pokes = 0u32;
        let mut connected: Option<bool> = None;
        let mut off_in_a_row = 0u32;
        while Instant::now() < deadline {
            if Instant::now() >= next_poke {
                hid.write(path, &STATUS_REQUEST)?;
                if connected == Some(true) || (connected.is_none() && pokes > 0) {
                    hid.write(path, &BATTERY_REQUEST)?;
                }
                pokes += 1;
                next_poke = Instant::now() + REPOKE;
            }
            let frame = hid.read(path, READ_SLICE_MS)?;
            if let Some(r) = parse_frame(&frame) {
                return Ok(r);
            }
            match parse_status(&frame) {
                Some(true) => {
                    if connected != Some(true) {
                        next_poke = Instant::now(); // ask for the battery straight away
                    }
                    connected = Some(true);
                    off_in_a_row = 0;
                }
                Some(false) => {
                    connected = Some(false);
                    off_in_a_row += 1;
                    if off_in_a_row >= OFF_ANSWERS {
                        return Err(ReadError::Off(ASLEEP.into()));
                    }
                }
                None => {}
            }
        }
        Err(ReadError::Off("timeout waiting for battery response".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(connected: bool) -> Vec<u8> {
        let mut f = vec![0u8; FRAME_LENGTH];
        f[0] = 0x08;
        f[1] = 0x03;
        f[6] = connected as u8;
        let sum = f[..FRAME_LENGTH - 1].iter().fold(0u8, |s, b| s.wrapping_add(*b));
        f[FRAME_LENGTH - 1] = 0x55u8.wrapping_sub(sum);
        f
    }

    #[test]
    fn battery_frame() {
        // 50 %, not charging, 3892 mV: what the user's VXE NordicMouse 1K dongle reported.
        let f = [0x08, 0x04, 0, 0, 0, 0, 50, 0, 0x0f, 0x34, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_frame(&f), Some(Reading { capacity: 50, charging: Some(false), voltage_mv: Some(3892) }));
        let mut charging = f;
        charging[7] = 1;
        assert_eq!(parse_frame(&charging).unwrap().charging, Some(true));
        charging[7] = 2;
        assert_eq!(parse_frame(&charging).unwrap().charging, Some(false));
        let mut full = f;
        full[6] = 100;
        full[7] = 1;
        assert_eq!(parse_frame(&full).unwrap().charging, Some(false)); // full on its cable is done
        let mut zero = f;
        zero[6] = 0;
        assert_eq!(parse_frame(&zero), None); // "not ready yet"
        assert_eq!(parse_frame(&BATTERY_REQUEST), None);
    }

    #[test]
    fn report_9_in_tenths() {
        let f = [0x09, 0x04, 0, 0, 0, 0x01, 0x87, 0, 0];
        assert_eq!(parse_frame(&f), Some(Reading { capacity: 70, charging: Some(true), voltage_mv: None }));
    }

    #[test]
    fn status_answers() {
        assert_eq!(parse_status(&status(true)), Some(true));
        assert_eq!(parse_status(&status(false)), Some(false));
        let mut bad = status(true);
        bad[16] ^= 1;
        assert_eq!(parse_status(&bad), None);
        // The requests carry the same checksum the answers do.
        assert_eq!(status(false), STATUS_REQUEST.to_vec());
    }
}
