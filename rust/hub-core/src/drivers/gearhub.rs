//! YICHIP/MicLink receivers (vendor 0x3151) with the 0xFFFF/0x0001 + 0xFFFF/0x0002 collections,
//! ported from src/main/hid/drivers/gearhub.js. Read as OpenMouse-Project's "GearHub-V5" driver
//! reads them (measured on receiver 3151:402D; AJAZZ AJ179 PRO, Lingbao M5 Pro, Attack Shark R2).
//! The receiver keeps both batteries, its keyboard's and its mouse's:
//!
//! ```text
//! send feature 00 F7 (65 bytes) on 0xFFFF/0x0002, then get feature report 0:
//! 00 <ready> <keyboard %> <mouse %> <keyboard link> <mouse link> .. <paired>   link 0 = connected
//! ```
//!
//! Issues #110, #156 (mice), #147, #205 (keyboards), #231 (AJ159 APEX, 3151:4026).

use super::exchange::sleep_ms;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x3151;
/// 0x08 after F7 is the checksum newer firmware wants (0xFF - 0xF7; MonsGeek's driver and
/// sharkfin, needed on the Attack Shark X820 Ultra receiver 3151:5006, HaloBattery #372); older
/// firmware ignores it.
pub const REQUEST: [u8; 65] = {
    let mut r = [0u8; 65];
    r[1] = 0xf7;
    r[8] = 0x08;
    r
};
/// Rongyuan dongles under other vendor ids, from MonsGeek's web app list (polled there with the
/// same F7, on 0xFFFF/0x0002; they may not show 0xFFFF/0x0001): MSI, Trust, VGN receivers and
/// keyboard dongles, and others. Vendor driver lists, not hardware-confirmed here.
const OTHER_DONGLES: &[&str] = &[
    "0db0:197e", "0db0:8e9a", "145f:0376", "145f:038d", "25aa:2008", "25aa:4008", "25aa:4018",
    "342d:e3e0", "342d:e3e1", "342d:e3e2", "342d:e3e6", "342d:e3e7", "342d:e3e8", "342d:e3f5", "342d:e3f6", "342d:e3f7", "342d:e3fb", "342d:e3fc", "342d:e3fd",
    "347a:a302", "347a:a305", "379a:1804", "379a:1807", "38a9:0002",
    "374a:a205", "374a:a217", "374a:a220", "374a:a223", "374a:a226", "374a:a229", "374a:a234", "374a:a237", "374a:a251", "374a:a263", "374a:a268", "374a:a311", "374a:a314", "374a:a319", "374a:a322", "374a:a329",
    "391d:1a04", "391d:1a08", "391d:1a0e", "391d:1a13", "391d:1a25", "391d:1a2b", "391d:1a41", "391d:1a4e", "391d:2a05", "391d:2a07", "391d:2a0f",
    // 3.0, from HATOR's, Akko's and MonsGeek's own lists (type "dongle", ffff:0002) and krisgfx9's; not confirmed:
    // HATOR Quasar 4 family, Stellar 2, Happyfine L1 and keyboards; Akko / MonsGeek V5; CHERRY MX 8.2; VALKYRIE VK 87
    // Max V2 (issue #597) and VK 99 Max V2; other brands (upgrade-electron a0ac74d)
    "379a:3334", "379a:3337", "379a:3346", "379a:3349", "379a:3358", "379a:3611", "379a:3627", "379a:3900", "379a:3903", "379a:1810", "379a:d001",
    "38ee:0000", "38ee:0002", "38ee:0004", "38ee:0039", "38ee:0052", "046a:012f", "374a:a272", "374a:a281", "374a:a355", "374a:a364",
    "391d:1a34", "145f:03b5", "145f:03b6", "14a5:c045", "39ab:7001", "39ab:9019",
];
/// Of those, the keyboards'.
const KEYBOARD_DONGLES: [&str; 9] = [
    "379a:3627", "379a:1810", "38ee:0000", "38ee:0002", "38ee:0004", "046a:012f", "374a:a272", "374a:a281", "374a:a364",
];
/// Feature report 0 is read into 65 bytes (the report id, then 64).
const REPLY_LENGTH: usize = 65;
const ATTEMPTS: usize = 5;
const SETTLE_MS: u64 = 15;
const RETRY_MS: u64 = 40;

pub struct Gearhub;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xffff && c.usage == 0x02)
}

fn has_layout(d: &LogicalDevice) -> bool {
    d.channels.iter().any(|c| c.usage_page == 0xffff && c.usage == 0x01) && channel_of(d).is_some()
}

/// Which of the receiver's two batteries a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mouse,
    Keyboard,
}

/// A keyboard by its id or its name (JS `/keyboard|kb\b/i` on the product string), else a mouse. The JS
/// pattern has no `u` flag, so case folding and the word boundary are ASCII-only, as here.
pub fn kind_of(d: &LogicalDevice) -> Kind {
    let name = d.product.to_ascii_lowercase();
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let kb = name.match_indices("kb").any(|(i, _)| !name[i + 2..].chars().next().is_some_and(word));
    if KEYBOARD_DONGLES.contains(&d.id_hex().as_str()) || name.contains("keyboard") || kb {
        Kind::Keyboard
    } else {
        Kind::Mouse
    }
}

/// An answer: a level (no charging state), or the paired device is not linked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Level(Reading),
    Offline,
}

/// Feature report 0 to the level of `kind`, or `None` while there is no answer yet. The receiver
/// also says what is paired (byte 7: 1 keyboard, 2 mouse, 3 both; MonsGeek's driver); with both,
/// the name decides. Some firmware echoes the request (00 F7 ...): no reading.
pub fn parse_reply(f: &[u8], kind: Kind) -> Option<Reply> {
    if f.len() < 6 || f[1] == 0xf7 || f[1..6].iter().all(|&b| b == 0) {
        return None;
    }
    let paired = match f.get(7) {
        Some(1) => Kind::Keyboard,
        Some(2) => Kind::Mouse,
        _ => kind,
    };
    let (level, link) = match paired {
        Kind::Keyboard => (f[2], f[4]),
        Kind::Mouse => (f[3], f[5]),
    };
    // The MonsGeek M5W's receiver (3151:4011) says 34 34 00 01 01 01 00 with its keyboard connected at 52 %
    // (krisgfx9's recorded frame): the ready byte repeats the level and nothing is named as paired.
    if paired == Kind::Keyboard && f.get(7) == Some(&0) && f[1] == f[2] && (1..=100).contains(&level) {
        return Some(Reply::Level(Reading::level(level)));
    }
    if link != 0 {
        return Some(Reply::Offline);
    }
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Reply::Level(Reading::level(level)))
}

impl Driver for Gearhub {
    fn id(&self) -> &'static str {
        "gearhub"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        if OTHER_DONGLES.contains(&d.id_hex().as_str()) {
            return channel_of(d).is_some();
        }
        d.vendor_id == VENDOR && has_layout(d)
    }

    /// Ask up to five times: send F7, wait 15 ms, read feature report 0; 40 ms between tries.
    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let ch = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        let path = ch.path.as_c_str();
        hid.acquire(path)?;
        for _ in 0..ATTEMPTS {
            hid.send_feature_report(path, &REQUEST)?;
            sleep_ms(SETTLE_MS);
            match parse_reply(&hid.get_feature_report(path, 0, REPLY_LENGTH)?, kind_of(d)) {
                Some(Reply::Offline) => {
                    return Err(format!("{} is off", if kind_of(d) == Kind::Keyboard { "keyboard" } else { "mouse" }));
                }
                Some(Reply::Level(r)) => return Ok(r),
                None => {}
            }
            sleep_ms(RETRY_MS);
        }
        Err("receiver is not answering".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;

    fn level(capacity: u8) -> Option<Reply> {
        Some(Reply::Level(Reading::level(capacity)))
    }

    // test/more-drivers.test.js on upgrade-electron.
    #[test]
    fn receivers_hold_the_mouse_and_keyboard_levels() {
        let layout = [(0xffff, 1), (0xffff, 2), (1, 2)];
        assert_eq!(detect(&test_device(0x3151, 0x4026, "", &layout)).map(|x| x.id()), Some("gearhub"));
        assert_ne!(detect(&test_device(0x3151, 0x1020, "", &[(0xffbc, 0x88)])).map(|x| x.id()), Some("gearhub"));
        assert_eq!(parse_reply(&[0, 1, 0, 0x2d, 1, 0, 1], Kind::Mouse), level(45));
        assert_eq!(parse_reply(&[0, 1, 80, 0x2d, 0, 0, 1], Kind::Keyboard), level(80));
        assert_eq!(parse_reply(&[0, 1, 80, 0x2d, 0, 1, 1], Kind::Mouse), Some(Reply::Offline));
        assert_eq!(parse_reply(&[0, 0, 0, 0, 0, 0, 0], Kind::Mouse), None);
        assert_eq!(REQUEST.len(), 65);
    }

    // test/webdrivers-2026-11-27.test.js on upgrade-electron.
    #[test]
    fn other_vendors_dongles_the_paired_kind_byte_and_the_request_checksum() {
        assert_eq!(REQUEST[8], 0x08);
        assert_eq!(REQUEST.len(), 65);
        assert!(Gearhub.matches(&test_device(0x342d, 0xe3e0, "", &[(0xffff, 0x02)])));
        assert!(!Gearhub.matches(&test_device(0x342d, 0xe411, "", &[(0xffff, 0x02)])));
        // byte 7 = 1: the keyboard is what's paired, whatever the name says
        assert_eq!(parse_reply(&[0, 1, 70, 40, 0, 1, 0, 1], Kind::Mouse), level(70));
        assert_eq!(parse_reply(&[0, 1, 70, 40, 1, 0, 0, 2], Kind::Keyboard), level(40));
        assert_eq!(parse_reply(&[0, 0xf7, 0, 0, 0, 0, 0, 0], Kind::Mouse), None);
        // Akko's own receivers stay on akko.rs
        let mut akko = test_device(0x38ee, 0x0024, "", &[(0xff1c, 0x92), (0xffff, 0x02)]);
        akko.channels[0].interface = 1;
        akko.channels[1].interface = 2;
        assert_eq!(detect(&akko).map(|x| x.id()), Some("akko"));
    }

    #[test]
    fn request_layout() {
        assert_eq!(REQUEST[..2], [0x00, 0xf7]);
        assert_eq!(REQUEST[8], 0xff - 0xf7);
        assert_eq!(REQUEST.iter().filter(|&&b| b != 0).count(), 2);
    }

    #[test]
    fn reply_edge_cases() {
        // no byte 7 (a short answer): the name decides
        assert_eq!(parse_reply(&[0, 1, 80, 45, 0, 0], Kind::Keyboard), level(80));
        assert_eq!(parse_reply(&[0, 1, 80, 45, 0, 0], Kind::Mouse), level(45));
        // byte 7 = 3 (both paired): the name decides too
        assert_eq!(parse_reply(&[0, 1, 80, 45, 0, 0, 0, 3], Kind::Keyboard), level(80));
        // byte 7 = 2: the mouse's level and link, even under a keyboard name; the keyboard's
        // link (byte 4) doesn't count then
        assert_eq!(parse_reply(&[0, 1, 80, 45, 1, 0, 0, 2], Kind::Keyboard), level(45));
        // linked but no level yet, or out of range: keep asking
        assert_eq!(parse_reply(&[0, 1, 80, 0, 0, 0], Kind::Mouse), None);
        assert_eq!(parse_reply(&[0, 1, 80, 101, 0, 0], Kind::Mouse), None);
        assert_eq!(parse_reply(&[0, 1, 80, 100, 0, 0], Kind::Mouse), level(100));
        // any non-zero byte in 1..5 makes it an answer; here only the mouse link (not linked)
        assert_eq!(parse_reply(&[0, 0, 0, 0, 0, 1], Kind::Mouse), Some(Reply::Offline));
        assert_eq!(parse_reply(&[0, 1, 80, 45, 0], Kind::Mouse), None); // too short
        assert_eq!(parse_reply(&[], Kind::Mouse), None);
    }

    #[test]
    fn keyboards_by_name() {
        let kind = |name: &str| kind_of(&test_device(0x3151, 0x4026, name, &[]));
        assert_eq!(kind("AJ159 APEX Keyboard"), Kind::Keyboard);
        assert_eq!(kind("2.4G KEYBOARD"), Kind::Keyboard);
        assert_eq!(kind("Rongyuan KB"), Kind::Keyboard);
        assert_eq!(kind("MKB 2.4G"), Kind::Keyboard); // no boundary is needed before "kb"
        assert_eq!(kind("kb-receiver"), Kind::Keyboard);
        assert_eq!(kind("KB2 dongle"), Kind::Mouse); // "kb" runs into a word character
        assert_eq!(kind("2.4G Wireless Receiver"), Kind::Mouse);
        assert_eq!(kind("Unknown device"), Kind::Mouse);
        assert_eq!(kind(""), Kind::Mouse);
        // ASCII word boundary, as JS without the u flag: a non-ASCII letter ends the word
        assert_eq!(kind("kbé"), Kind::Keyboard);
    }

    #[test]
    fn claims() {
        // 3151 needs both collections; the other dongles only the 0x0002 one
        assert!(!Gearhub.matches(&test_device(0x3151, 0x4026, "", &[(0xffff, 2)])));
        assert!(!Gearhub.matches(&test_device(0x3151, 0x4026, "", &[(0xffff, 1)])));
        assert!(Gearhub.matches(&test_device(0x3151, 0x5006, "", &[(0xffff, 1), (0xffff, 2)])));
        assert!(Gearhub.matches(&test_device(0x391d, 0x2a0f, "", &[(0xffff, 2)])));
        assert!(!Gearhub.matches(&test_device(0x391d, 0x2a0f, "", &[(0xffff, 1)])));
        assert!(!Gearhub.matches(&test_device(0x0db0, 0x197f, "", &[(0xffff, 1), (0xffff, 2)])));
    }
}
