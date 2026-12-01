//! Bloody (A4Tech, vendor 0x1956) wireless mice such as the R73 Pro (issue #172), ported from
//! src/main/hid/drivers/bloody.js. Read as the merged Bloody driver of mouse_tray reads them
//! (checked on an SG5 Pro, same layout as the R73's dump). Two feature reports go out on
//! 0xFF02/0x0001 and the answer arrives as input report 6 on 0xFF01/0x0001:
//!
//! ```text
//! 80 00 00 00 00 00 00 7F, then 80 FF 00 00 00 00 00 80      (unnumbered, 8 bytes)
//! 06 56 <percent> <cable>           percent FF = no radio link to the mouse
//! ```

use std::time::{Duration, Instant};

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x1956;
/// Report id 0 (unnumbered), then the 8 bytes.
pub const REQUESTS: [[u8; 9]; 2] = [
    [0x00, 0x80, 0, 0, 0, 0, 0, 0, 0x7f],
    [0x00, 0x80, 0xff, 0, 0, 0, 0, 0, 0x80],
];
const TIMEOUT: Duration = Duration::from_millis(3000);
const REPOKE: Duration = Duration::from_millis(700);
const READ_SLICE_MS: i32 = 100;

pub struct Bloody;

fn command_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff02 && c.usage == 0x01)
}

fn status_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff01 && c.usage == 0x01)
}

/// An answer: a level, or no radio link to the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Level(Reading),
    Offline,
}

/// Input report 6 (06 56 ...) to an answer, or `None` for any other frame. On the cable at 100 it
/// is full, not charging (mouse_tray bloody.py).
pub fn parse_status(f: &[u8]) -> Option<Reply> {
    if f.len() < 4 || f[0] != 0x06 || f[1] != 0x56 {
        return None;
    }
    if f[2] == 0xff {
        return Some(Reply::Offline);
    }
    if !(1..=100).contains(&f[2]) {
        return None;
    }
    Some(Reply::Level(Reading::new(f[2], f[3] == 1 && f[2] < 100)))
}

impl Driver for Bloody {
    fn id(&self) -> &'static str {
        "bloody"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && command_channel(d).is_some() && status_channel(d).is_some()
    }

    /// Both collections are opened first (Windows keeps input reports only for an open handle),
    /// then the two requests go out every 700 ms while the answer is awaited for up to 3 s.
    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let (Some(command), Some(status)) = (command_channel(d), status_channel(d)) else {
            return Err("no command channel".into());
        };
        let command_path = command.path.as_c_str();
        let status_path = status.path.as_c_str();
        hid.acquire(command_path)?;
        hid.acquire(status_path)?;
        hid.read_queued(status_path)?;
        let deadline = Instant::now() + TIMEOUT;
        let mut next_poke = Instant::now();
        while Instant::now() < deadline {
            if Instant::now() >= next_poke {
                for r in &REQUESTS {
                    hid.send_feature_report(command_path, r)?;
                }
                next_poke = Instant::now() + REPOKE;
            }
            match parse_status(&hid.read(status_path, READ_SLICE_MS)?) {
                Some(Reply::Offline) => return Err("mouse is off".into()),
                Some(Reply::Level(r)) => return Ok(r),
                None => {}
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

    fn level(capacity: u8, charging: bool) -> Option<Reply> {
        Some(Reply::Level(Reading::new(capacity, charging)))
    }

    // test/more-drivers.test.js on upgrade-electron.
    #[test]
    fn wireless_mice_answer_with_report_6_on_ff01() {
        let d = test_device(0x1956, 0x3031, "", &[(0xff02, 1), (0xff01, 1), (0xff00, 1)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("bloody"));
        assert_eq!(parse_status(&[0x06, 0x56, 81, 0]), level(81, false));
        assert_eq!(parse_status(&[0x06, 0x56, 81, 1]), level(81, true));
        assert_eq!(parse_status(&[0x06, 0x56, 0xff, 0]), Some(Reply::Offline));
        assert_eq!(parse_status(&[0x06, 0x57, 81, 0]), None);
    }

    // test/review-fixes.test.js (F7) on upgrade-electron.
    #[test]
    fn full_on_the_cable_is_not_charging() {
        assert_eq!(parse_status(&[0x06, 0x56, 100, 1]), level(100, false));
        assert_eq!(parse_status(&[0x06, 0x56, 80, 1]), level(80, true));
    }

    #[test]
    fn requests_and_edge_cases() {
        assert_eq!(REQUESTS[0], [0x00, 0x80, 0, 0, 0, 0, 0, 0, 0x7f]);
        assert_eq!(REQUESTS[1], [0x00, 0x80, 0xff, 0, 0, 0, 0, 0, 0x80]);
        assert_eq!(parse_status(&[0x06, 0x56, 0, 0]), None);
        assert_eq!(parse_status(&[0x06, 0x56, 101, 0]), None);
        assert_eq!(parse_status(&[0x06, 0x56, 81, 2]), level(81, false)); // only 1 is the cable
        assert_eq!(parse_status(&[0x06, 0x56, 81]), None); // too short
        assert_eq!(parse_status(&[]), None); // a read that timed out
    }

    #[test]
    fn claims_need_both_collections() {
        assert!(!Bloody.matches(&test_device(0x1956, 0x3031, "", &[(0xff02, 1)])));
        assert!(!Bloody.matches(&test_device(0x1956, 0x3031, "", &[(0xff01, 1)])));
        assert!(!Bloody.matches(&test_device(0x1956, 0x3031, "", &[(0xff02, 2), (0xff01, 1)])));
        assert!(!Bloody.matches(&test_device(0x1957, 0x3031, "", &[(0xff02, 1), (0xff01, 1)])));
    }
}
