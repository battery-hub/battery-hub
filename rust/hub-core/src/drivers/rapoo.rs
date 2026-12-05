//! Rapoo's second-generation VT mice (24ae:1413, 24ae:1417; issues #51, #197), ported from
//! src/main/hid/drivers/rapoo.js. Read as rapoo-tray (Iris-0109, checked on hardware), FerrisPulse
//! and pedro3z0/rapoo-software-linux read them. The mouse sends input report 7 on 0xFF00/0x0002 by
//! itself every few seconds while it moves:
//!
//! ```text
//! 07 <link: 0x2_ dongle, 0x1_ cable> <dpi stage> <dpi x: 2 bytes> <dpi y: 2 bytes> <flags> <percent> ...
//! ```
//!
//! The flags are byte 7 (charging is bit 1) and the percent byte 8. To make it send one now,
//! "unlock" 06 A5 A3 (33 bytes) is written on 0xFF00/0x000E. Feature report 0x2B is never read:
//! on Rapoo it drops the link until a replug.

use std::time::{Duration, Instant};

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x24ae;
/// 14a9 (VT9 Pro V2) and 4613 (the VT7 on its cable) push the same report 7 (HaloBattery
/// rapoo.py, #193 and #235 on a VT7). 14a1 is the VT0 Air MAX's dongle and 46a1 the mouse on its
/// cable (issue #388): Rapoo's own web driver (hub.rapoo.cn, driver "VT_nrf54L") reads its report 7
/// the same way, percent at f[8], and pedro3z0/rapoo-software-linux saw it every ~3 s on a 14a1.
/// Not confirmed on hardware.
const PRODUCTS: [u16; 6] = [0x1413, 0x1417, 0x14a1, 0x14a9, 0x4613, 0x46a1];
pub const UNLOCK: [u8; 33] = {
    let mut u = [0u8; 33];
    u[0] = 0x06;
    u[1] = 0xa5;
    u[2] = 0xa3;
    u
};
const TIMEOUT: Duration = Duration::from_millis(4000);
/// The VT3 MAX (1417, issue #285) sends report 7 only every 6-10 s while idle, as
/// Wireless-Device-Battery-Monitor measured on one (rapoo.rs, issue #424 there), so it is heard
/// longer.
const SLOW_PUSHERS: [u16; 1] = [0x1417];
const SLOW_TIMEOUT: Duration = Duration::from_millis(10500);
const REPOKE: Duration = Duration::from_millis(1000);
const READ_SLICE_MS: i32 = 100;

pub struct Rapoo;

fn status_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x02)
}

fn command_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x0e)
}

/// Report 7 to a reading, or `None` for any other frame. The level reads 0 or 1 for a moment
/// after plugging in, so only 2-100 counts.
pub fn parse_status(f: &[u8]) -> Option<Reading> {
    if f.len() < 9 || f[0] != 0x07 {
        return None;
    }
    let link = f[1] & 0xf0;
    if link != 0x10 && link != 0x20 {
        return None;
    }
    if f[8] < 2 || f[8] > 100 {
        return None;
    }
    Some(Reading::new(f[8], f[7] & 0x02 != 0))
}

/// The newest usable report among those that queued up since the last poll.
fn newest(frames: &[Vec<u8>]) -> Option<Reading> {
    frames.iter().rev().find_map(|f| parse_status(f))
}

fn listen_for(product_id: u16) -> Duration {
    if SLOW_PUSHERS.contains(&product_id) {
        SLOW_TIMEOUT
    } else {
        TIMEOUT
    }
}

impl Driver for Rapoo {
    fn id(&self) -> &'static str {
        "rapoo"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && PRODUCTS.contains(&d.product_id) && status_channel(d).is_some()
    }

    /// hid-client.js SLOW_DRIVERS: the VT3 MAX is listened to for up to 10.5 s.
    fn slow(&self) -> bool {
        true
    }

    /// The mouse also reports on its own, so the newest report waiting is a reading too. Otherwise
    /// listen, writing the unlock on the command collection (when there is one) every second.
    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let status = status_channel(d).ok_or_else(|| "no status channel".to_string())?;
        let status_path = status.path.as_c_str();
        hid.acquire(status_path)?;
        if let Some(r) = newest(&hid.read_queued(status_path)?) {
            return Ok(r);
        }
        let command = command_channel(d);
        if let Some(c) = command {
            hid.acquire(c.path.as_c_str())?;
        }
        let deadline = Instant::now() + listen_for(d.product_id);
        let mut next_poke = Instant::now();
        while Instant::now() < deadline {
            if let Some(c) = command {
                if Instant::now() >= next_poke {
                    hid.write(c.path.as_c_str(), &UNLOCK)?;
                    next_poke = Instant::now() + REPOKE;
                }
            }
            if let Some(r) = parse_status(&hid.read(status_path, READ_SLICE_MS)?) {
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

    // test/more-drivers.test.js on upgrade-electron.
    #[test]
    fn vt_mice_report_their_level_in_input_report_7() {
        let d = test_device(0x24ae, 0x1413, "", &[(0xff00, 0x0e), (0xff00, 0x02)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("rapoo"));
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0x20, 0x03, 0x20, 0x03, 0x02, 77]), Some(Reading::new(77, true)));
        assert_eq!(parse_status(&[0x07, 0x11, 1, 0x20, 0x03, 0x20, 0x03, 0x00, 55]), Some(Reading::new(55, false)));
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0, 1]), None);
        assert_eq!(parse_status(&[0x07, 0x31, 1, 0, 0, 0, 0, 0, 50]), None);
        assert_eq!(UNLOCK.len(), 33);
    }

    // test/mice-2026-11-27.test.js on upgrade-electron.
    #[test]
    fn vt9_pro_v2_and_the_vt7_cable() {
        assert!(Rapoo.matches(&test_device(0x24ae, 0x14a9, "", &[(0xff00, 0x02)])));
        assert!(Rapoo.matches(&test_device(0x24ae, 0x4613, "", &[(0xff00, 0x02)])));
    }

    // test/check-1205.test.js on upgrade-electron.
    #[test]
    fn vt0_air_max_dongle_14a1_and_cable_46a1_are_read_like_the_other_vt_mice() {
        // The collections from the owner's scan (issue #388).
        let channels = [(1, 6), (0x0c, 1), (0xff00, 0x12), (0xff00, 2), (0xff00, 1), (1, 0x80), (0xff00, 0x0e), (0xff00, 0x0f), (0xff00, 0x10), (1, 2), (0xff00, 0x11)];
        assert_eq!(crate::drivers::detect(&test_device(0x24ae, 0x14a1, "", &channels)).map(|d| d.id()), Some("rapoo"));
        assert_eq!(crate::drivers::detect(&test_device(0x24ae, 0x46a1, "", &channels)).map(|d| d.id()), Some("rapoo"));
        assert_eq!(parse_status(&[0x07, 0x20, 1, 0x20, 0x03, 0x20, 0x03, 0x00, 64]), Some(Reading::new(64, false)));
    }

    // test/scan-1129.test.js on upgrade-electron.
    #[test]
    fn vt3_max_report_7_as_captured_at_76_percent() {
        let f = [0x07, 0x20, 0x00, 0x20, 0x03, 0x20, 0x03, 0x00, 0x4c, 0x00, 0x03, 0x01, 0x01, 0x17, 0x46, 0, 0, 0x01, 0xb8];
        assert_eq!(parse_status(&f), Some(Reading::new(76, false)));
    }

    #[test]
    fn status_edge_cases() {
        assert_eq!(UNLOCK[..3], [0x06, 0xa5, 0xa3]);
        assert!(UNLOCK[3..].iter().all(|&b| b == 0));
        // only bit 1 of the flags is charging
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0xfd, 60]), Some(Reading::new(60, false)));
        assert_eq!(parse_status(&[0x07, 0x2f, 1, 0, 0, 0, 0, 0x02, 2]), Some(Reading::new(2, true)));
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0, 100]), Some(Reading::new(100, false)));
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0, 101]), None);
        assert_eq!(parse_status(&[0x07, 0x01, 1, 0, 0, 0, 0, 0, 50]), None); // no link
        assert_eq!(parse_status(&[0x06, 0x21, 1, 0, 0, 0, 0, 0, 50]), None);
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0]), None); // too short
        assert_eq!(parse_status(&[]), None); // a read that timed out
    }

    #[test]
    fn the_newest_queued_report_wins() {
        let a = vec![0x07, 0x21, 1, 0, 0, 0, 0, 0, 50];
        let b = vec![0x07, 0x21, 1, 0, 0, 0, 0, 0x02, 49];
        let junk = vec![0x07, 0x21, 1, 0, 0, 0, 0, 0, 1];
        assert_eq!(newest(&[a.clone(), b.clone(), junk.clone()]), Some(Reading::new(49, true)));
        assert_eq!(newest(&[b, a]), Some(Reading::new(50, false)));
        assert_eq!(newest(&[junk]), None);
        assert_eq!(newest(&[]), None);
    }

    #[test]
    fn claims_and_timeouts() {
        assert!(!Rapoo.matches(&test_device(0x24ae, 0x1413, "", &[(0xff00, 0x0e)])));
        assert!(!Rapoo.matches(&test_device(0x24ae, 0x1999, "", &[(0xff00, 0x02)])));
        assert!(!Rapoo.matches(&test_device(0x24af, 0x1413, "", &[(0xff00, 0x02)])));
        assert_eq!(listen_for(0x1417), Duration::from_millis(10500));
        assert_eq!(listen_for(0x1413), Duration::from_millis(4000));
        assert!(Rapoo.slow());
    }
}
