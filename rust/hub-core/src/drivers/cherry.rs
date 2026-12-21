//! CHERRY wireless keyboards on the EVision 0xFF1C/0x0092 collection, ported from
//! src/main/hid/drivers/cherry.js. Verified there on the CHERRY XTRFY K63W Pro, on its UWB dongle
//! (046A:0144, PR #255) and on its USB cable (046A:0142, PR #564). It uses the same 64-byte report 4
//! framing as Akko/Telink (akko.rs), with the 16-bit little-endian sum of bytes 3..63 at bytes 1..2.
//! The dongle is asked for the link state with command 0xAA; both read the battery with command
//! 0x9A, falling back to 0x1A for models that use the older command:
//!
//! ```text
//! online check:  04 AA 00 AA 00 ...      -> 04 .. .. AA .. .. .. 00 FF   (0xFF at byte 8 = online)
//! battery query: 04 A0 00 9A 06 00 ...   -> 04 .. .. 9A .. .. .. 00 <percent> <charging>
//! ```
//!
//! Byte 7 of an answer is the status code (0x00 = ok, 0xFF/0xFE = unsupported or error). On its
//! cable the keyboard refuses 0xAA with status 0xFF and answers 0x9A directly.
//! CHERRY UWB keyboards share the collection with Akko/Telink and the older CHERRY 0x1A devices,
//! so drivers/mod.rs checks this driver before akko.

use super::exchange::exchange;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const CHERRY: u16 = 0x046a;
/// CHERRY XTRFY K63W Pro on its USB cable.
const WIRED: u16 = 0x0142;
/// CHERRY XTRFY K63W Pro: its cable and its UWB dongle.
const PRODUCTS: [u16; 2] = [WIRED, 0x0144];
const OFF: &str = "keyboard is off";
const NOT_ANSWERING: &str = "keyboard is not answering";
const ONLINE_TIMEOUT_MS: u64 = 1500;
const BATTERY_TIMEOUT_MS: u64 = 2000;

/// `head` zero-filled to 64 bytes (exchange.js `pad(head, 64)`).
const fn request(head: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    let mut i = 0;
    while i < head.len() {
        out[i] = head[i];
        i += 1;
    }
    out
}

pub const ONLINE_REQUEST: [u8; 64] = request(&[0x04, 0xaa, 0x00, 0xaa]);
pub const BATTERY_9A_REQUEST: [u8; 64] = request(&[0x04, 0xa0, 0x00, 0x9a, 0x06]);
pub const BATTERY_1A_REQUEST: [u8; 64] = request(&[0x04, 0x20, 0x00, 0x1a, 0x06]);

pub struct Cherry;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff1c && c.usage == 0x92)
}

/// What the online check says (JS `{ online }` or `{ unsupported }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// Status 00 and 0xFF at byte 8.
    Online,
    Off,
    /// Status 0xFF or 0xFE: the check isn't supported, which says nothing about the link.
    Unsupported,
}

/// The answer to the online check, or `None` for any other frame.
pub fn parse_online(f: &[u8]) -> Option<Link> {
    if f.len() < 9 || f[0] != 0x04 || f[3] != 0xaa {
        return None;
    }
    Some(match (f[7], f[8]) {
        (0xff | 0xfe, _) => Link::Unsupported,
        (0x00, 0xff) => Link::Online,
        _ => Link::Off,
    })
}

/// What a battery answer says (JS `{ capacity, charging }`, `{ unsupported }` or `{ offline }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Battery {
    Level(Reading),
    /// Status 0xFF or 0xFE: this command isn't supported (or failed).
    Unsupported,
    /// Any other non-zero status, or a level of 0 or above 100.
    Offline,
}

/// The answer to battery command `cmd` (0x9A or 0x1A), or `None` for any other frame.
pub fn parse_battery(f: &[u8], cmd: u8) -> Option<Battery> {
    if f.len() < 10 || f[0] != 0x04 || f[3] != cmd {
        return None;
    }
    if f[7] == 0xff || f[7] == 0xfe {
        return Some(Battery::Unsupported);
    }
    if f[7] != 0x00 || f[8] == 0 || f[8] > 100 {
        return Some(Battery::Offline);
    }
    Some(Battery::Level(Reading::new(f[8], f[9] == 1)))
}

/// Only a clear "not linked" answer to the online check ends the read. A failed check (no answer,
/// a refused write, ...) or an unsupported one is ignored and the battery is asked anyway, as the
/// JS does.
fn link_gate(check: Res<Link>) -> Res<()> {
    match check {
        Ok(Link::Off) => Err(OFF.into()),
        Ok(Link::Online | Link::Unsupported) | Err(_) => Ok(()),
    }
}

/// A battery exchange that got no answer in time is "keyboard is not answering"; other errors
/// (a refused write, a receiver that went away) pass through unchanged.
fn not_answering(e: String) -> String {
    if e.starts_with("timeout") {
        NOT_ANSWERING.into()
    } else {
        e
    }
}

/// The final battery answer: a level, or the keyboard is off (also when neither command is
/// supported).
fn conclude(battery: Battery) -> Res<Reading> {
    match battery {
        Battery::Level(r) => Ok(r),
        Battery::Unsupported | Battery::Offline => Err(OFF.into()),
    }
}

impl Driver for Cherry {
    fn id(&self) -> &'static str {
        "cherry"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == CHERRY && PRODUCTS.contains(&d.product_id) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let ch = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        if d.product_id != WIRED {
            link_gate(exchange(hid, ch, &ONLINE_REQUEST, parse_online, ONLINE_TIMEOUT_MS))?;
        }
        let mut battery =
            exchange(hid, ch, &BATTERY_9A_REQUEST, |f| parse_battery(f, 0x9a), BATTERY_TIMEOUT_MS).map_err(not_answering)?;
        if battery == Battery::Unsupported {
            battery = exchange(hid, ch, &BATTERY_1A_REQUEST, |f| parse_battery(f, 0x1a), BATTERY_TIMEOUT_MS)
                .map_err(not_answering)?;
        }
        conclude(battery)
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

    fn level(capacity: u8, charging: bool) -> Option<Battery> {
        Some(Battery::Level(Reading::new(capacity, charging)))
    }

    // test/more-drivers.test.js on upgrade-electron.
    #[test]
    fn evision_keyboards_check_the_link_with_aa_and_read_the_battery_with_9a() {
        assert_eq!(detected(0x046a, 0x0144, &[(1, 6), (0xff1c, 0x92)]), Some("cherry"));
        assert_eq!(detected(0x046a, 0x0142, &[(1, 6), (0xff1c, 0x92)]), Some("cherry"));
        assert_eq!(detected(0x046a, 0x00ea, &[(1, 6), (0xff1c, 0x92)]), Some("akko"));
        assert_eq!(detected(0x38ee, 0x0024, &[(1, 2), (0xff1c, 0x92)]), Some("akko"));
        assert_eq!(ONLINE_REQUEST.len(), 64);
        assert_eq!(ONLINE_REQUEST[..4], [0x04, 0xaa, 0x00, 0xaa]);
        assert_eq!(BATTERY_9A_REQUEST.len(), 64);
        assert_eq!(BATTERY_9A_REQUEST[..5], [0x04, 0xa0, 0x00, 0x9a, 0x06]);
        assert_eq!(parse_online(&[0x04, 0xaa, 0x00, 0xaa, 0, 0, 0, 0x00, 0xff]), Some(Link::Online));
        assert_eq!(parse_online(&[0x04, 0xaa, 0x00, 0xaa, 0, 0, 0, 0x00, 0x00]), Some(Link::Off));
        assert_eq!(parse_online(&[0x04, 0xaa, 0x00, 0xaa, 0, 0, 0, 0xff, 0x00]), Some(Link::Unsupported));
        assert_eq!(parse_online(&[0x04, 0xaa, 0x00, 0xaa, 0, 0, 0, 0xfe, 0xff]), Some(Link::Unsupported));
        assert_eq!(parse_online(&[0x04, 0xaa, 0x00, 0x9a, 0, 0, 0, 0x00, 0xff]), None);
        assert_eq!(parse_battery(&[0x04, 0xa0, 0x00, 0x9a, 0x06, 0, 0, 0x00, 0x31, 0x00], 0x9a), level(49, false));
        assert_eq!(parse_battery(&[0x04, 0xa0, 0x00, 0x9a, 0x06, 0, 0, 0x00, 70, 0x01], 0x9a), level(70, true));
        assert_eq!(parse_battery(&[0x04, 0xa0, 0x00, 0x9a, 0x06, 0, 0, 0xff, 0x00, 0x00], 0x9a), Some(Battery::Unsupported));
        assert_eq!(parse_battery(&[0x04, 0xa0, 0x00, 0x9a, 0x06, 0, 0, 0x00, 0x00, 0x00], 0x9a), Some(Battery::Offline));
        assert_eq!(parse_battery(&[0x04, 0xa0, 0x00, 0x1a, 0x06, 0, 0, 0x00, 49, 0x00], 0x9a), None);
    }

    #[test]
    fn requests_carry_the_sum_of_bytes_3_to_63_at_bytes_1_and_2() {
        for r in [ONLINE_REQUEST, BATTERY_9A_REQUEST, BATTERY_1A_REQUEST] {
            let sum: u16 = r[3..].iter().map(|&b| b as u16).sum();
            assert_eq!(r[1..3], sum.to_le_bytes());
            assert_eq!(r[0], 0x04);
        }
        assert_eq!(BATTERY_1A_REQUEST[..5], [0x04, 0x20, 0x00, 0x1a, 0x06]);
    }

    #[test]
    fn battery_answers_edge_cases() {
        let mut f = [0x04, 0xa0, 0x00, 0x1a, 0x06, 0, 0, 0x00, 77, 0x00];
        assert_eq!(parse_battery(&f, 0x1a), level(77, false));
        f[9] = 2; // only 1 means charging
        assert_eq!(parse_battery(&f, 0x1a), level(77, false));
        f[7] = 0xfe;
        assert_eq!(parse_battery(&f, 0x1a), Some(Battery::Unsupported));
        f[7] = 0x01; // any other status
        assert_eq!(parse_battery(&f, 0x1a), Some(Battery::Offline));
        f[7] = 0x00;
        f[8] = 101; // out of range is "off" here, not "keep waiting"
        assert_eq!(parse_battery(&f, 0x1a), Some(Battery::Offline));
        f[8] = 100;
        assert_eq!(parse_battery(&f, 0x1a), level(100, false));
        assert_eq!(parse_battery(&f[..9], 0x1a), None); // too short
        assert_eq!(parse_battery(&[], 0x1a), None);
        assert_eq!(parse_online(&[0x04, 0xaa, 0x00, 0xaa, 0, 0, 0, 0x00]), None); // too short
        assert_eq!(parse_online(&[0x05, 0xaa, 0x00, 0xaa, 0, 0, 0, 0x00, 0xff]), None);
        assert_eq!(parse_online(&[0x04, 0xaa, 0x00, 0xaa, 0, 0, 0, 0x01, 0xff]), Some(Link::Off)); // status not ok
    }

    #[test]
    fn read_decisions_follow_the_js() {
        // the online check: only "not linked" stops the read
        assert_eq!(link_gate(Ok(Link::Off)), Err(OFF.to_string()));
        assert_eq!(link_gate(Ok(Link::Online)), Ok(()));
        assert_eq!(link_gate(Ok(Link::Unsupported)), Ok(()));
        assert_eq!(link_gate(Err("timeout waiting for battery response".into())), Ok(()));
        assert_eq!(link_gate(Err("Cannot write to hid device".into())), Ok(()));
        // the battery exchanges: no answer is "not answering", other errors stay
        assert_eq!(not_answering("timeout waiting for battery response".into()), NOT_ANSWERING);
        assert_eq!(not_answering("Cannot write to hid device".into()), "Cannot write to hid device");
        assert_eq!(not_answering("could not read data from device".into()), "could not read data from device");
        assert_eq!(conclude(Battery::Level(Reading::new(50, true))), Ok(Reading::new(50, true)));
        assert_eq!(conclude(Battery::Unsupported), Err(OFF.to_string()));
        assert_eq!(conclude(Battery::Offline), Err(OFF.to_string()));
    }

    #[test]
    fn claims_only_the_k63w_pro_with_its_collection() {
        let ff1c = [(0xff1c, 0x92)];
        assert!(Cherry.matches(&test_device(0x046a, 0x0144, "", &ff1c)));
        assert!(Cherry.matches(&test_device(0x046a, WIRED, "", &ff1c)));
        assert!(!Cherry.matches(&test_device(0x046a, 0x0144, "", &[(0xff1c, 0x91)])));
        assert!(!Cherry.matches(&test_device(0x046a, 0x00ea, "", &ff1c)));
        assert!(!Cherry.matches(&test_device(0x38ee, 0x0144, "", &ff1c)));
    }
}
