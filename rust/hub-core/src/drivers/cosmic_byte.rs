//! Cosmic Byte Aether on its 2.4G dongle (248a:5b4a, issue #579) and on its cable (248a:5b49), as
//! Cosmic Byte's own Orbit web configurator reads it (orbit.thecosmicbyte.com, portal 4.20.0,
//! AetherDriver.js 1.6.0 and cb-devices.js; read 2026-12-21). Ported from
//! src/main/hid/drivers/cosmic-byte.js (upgrade-electron a06eff3).
//!
//! ```text
//! the mouse sends input report 9 on the 0xFF05 collection on its own:
//!   09 <level %> <(DPI stage << 4) | polling> <debounce> .. <DPI / 50> ..
//! ```
//!
//! Orbit takes a frame as the mouse's state only when byte 1 is 100 or less (its command echoes are
//! 09 8x). The reporter's scan had 09 38 10 08 00 1f 1f 01 with the mouse at 56 % (0x38). There is
//! no charging bit: on its cable the firmware always says 100, so Orbit shows "Charging" there, and
//! so does this driver (no level). Orbit sends feature report 9, 09 81 01, once after it opens the
//! mouse; it is sent here once too, in case the mouse waits for it. Not confirmed on hardware.
//!
//! JS returns `{ charging: true }` with no level for a cable frame. A Rust reading always has a
//! level, so the cable frame is the "waiting" error below instead: as the dongle card's cable member
//! that makes the poller show the last level as charging (poller `commit_plugged_in`), and
//! "waiting" counts as the device's normal life, not a failure.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x248a;
pub const RECEIVER: u16 = 0x5b4a;
pub const CABLE: u16 = 0x5b49;
const LISTEN_MS: u64 = 2500;
const HELLO: [u8; 9] = [0x09, 0x81, 0x01, 0, 0, 0, 0, 0, 0];
/// The error for a frame from the mouse on its cable: it charges, and gives no level there.
pub const ON_CABLE: &str = "waiting for the mouse level (it is charging on its cable)";
const NOTHING: &str = "waiting for the mouse to send its level";

/// Collection paths Orbit's 09 81 01 went to.
static GREETED: LazyLock<Mutex<HashSet<CString>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff05 && c.usage == 0x01)
}

/// What one input report 9 says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Push {
    /// The level, on the dongle (not charging).
    Level(u8),
    /// On its cable: charging, no level.
    Charging,
}

/// JS `parsePush(f, productId)`: a frame with byte 1 a level of 1-100, or `None` (a command echo,
/// another report, a 0).
pub fn parse_push(f: &[u8], product_id: u16) -> Option<Push> {
    if f.len() < 2 || f[0] != 0x09 || !(1..=100).contains(&f[1]) {
        return None;
    }
    Some(if product_id == CABLE { Push::Charging } else { Push::Level(f[1]) })
}

fn reading_of(push: Push) -> Res<Reading> {
    match push {
        Push::Level(level) => Ok(Reading::new(level, false)),
        Push::Charging => Err(ON_CABLE.into()),
    }
}

/// What a read needs from the HID session (a fake in the tests).
trait Io {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
}

impl Io for Hid {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        Hid::acquire(self, path)
    }
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        Hid::read_queued(self, path)
    }
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        Hid::send_feature_report(self, path, bytes)
    }
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Hid::read(self, path, timeout_ms)
    }
}

/// The last valid frame already queued; else 09 81 01 once per collection (a refusal is ignored),
/// then listen up to 2.5 s.
fn read_with(io: &mut impl Io, d: &LogicalDevice, greeted: &Mutex<HashSet<CString>>) -> Res<Reading> {
    let ch = channel_of(d).ok_or_else(|| "no battery channel".to_string())?;
    let path = ch.path.as_c_str();
    io.acquire(path)?;
    if let Some(push) = io.read_queued(path)?.iter().rev().find_map(|f| parse_push(f, d.product_id)) {
        return reading_of(push);
    }
    let first = greeted.lock().map(|mut g| g.insert(ch.path.clone())).unwrap_or(false);
    if first {
        let _ = io.send_feature_report(path, &HELLO); // the push comes anyway
    }
    let deadline = Instant::now() + Duration::from_millis(LISTEN_MS);
    while Instant::now() < deadline {
        if let Some(push) = parse_push(&io.read(path, 100)?, d.product_id) {
            return reading_of(push);
        }
    }
    Err(NOTHING.into())
}

pub struct CosmicByte;

impl Driver for CosmicByte {
    fn id(&self) -> &'static str {
        "cosmic-byte"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && (d.product_id == RECEIVER || d.product_id == CABLE) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_with(hid, d, &GREETED)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;

    #[derive(Default)]
    struct Fake {
        queued: Vec<Vec<u8>>,
        frames: VecDeque<Vec<u8>>,
        features: Vec<Vec<u8>>,
        refuse_feature: bool,
        reads: usize,
    }

    impl Io for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(std::mem::take(&mut self.queued))
        }
        fn send_feature_report(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
            self.features.push(bytes.to_vec());
            if self.refuse_feature { Err("could not send a feature report".into()) } else { Ok(()) }
        }
        fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            self.reads += 1;
            Ok(self.frames.pop_front().unwrap_or_default())
        }
    }

    /// The reporter's channels.
    fn aether(product_id: u16) -> LogicalDevice {
        test_device(VENDOR, product_id, "", &[(0x01, 2), (0xff05, 1), (0x0c, 1), (0x01, 0x80), (0x01, 6)])
    }

    fn frame(level: u8) -> Vec<u8> {
        let mut f = vec![0x09, level, 0x10, 0x08, 0x00, 0x1f, 0x1f, 0x01];
        f.resize(32, 0);
        f
    }

    // test/check-1221 'Cosmic Byte Aether 248a:5b4a (#579): input report 9 on FF05, byte 1 the level (Orbit AetherDriver 1.6.0)'
    #[test]
    fn aether_input_report_9_on_ff05_byte_1_the_level() {
        assert_eq!(detect(&aether(RECEIVER)).map(|x| x.id()), Some("cosmic-byte"));
        assert_eq!(detect(&aether(CABLE)).map(|x| x.id()), Some("cosmic-byte"));
        assert_ne!(detect(&aether(0x5c2e)).map(|x| x.id()), Some("cosmic-byte"));
        assert!(!CosmicByte.matches(&test_device(VENDOR, RECEIVER, "", &[(0x01, 2), (0xff05, 2)])), "needs FF05:0001");
        // the reporter's frame at 56 %
        assert_eq!(parse_push(&frame(0x38), RECEIVER), Some(Push::Level(56)));
        assert_eq!(parse_push(&[0x09, 0x64, 0x10], CABLE), Some(Push::Charging), "the cable always says 100");
        assert_eq!(parse_push(&[0x09, 0x86, 0x01], RECEIVER), None, "a command echo");
        assert_eq!(parse_push(&[0x09, 0x00, 0x10], RECEIVER), None);
        assert_eq!(parse_push(&[0x05, 0x38], RECEIVER), None);
        assert_eq!(parse_push(&[0x09], RECEIVER), None);
        let fam = |p| crate::cable::family_of(VENDOR, p, "", Some("cosmic-byte")).unwrap();
        assert_eq!(fam(RECEIVER).cable, Some(false));
        assert_eq!(fam(CABLE).cable, Some(true));
        assert_eq!(fam(RECEIVER).key, fam(CABLE).key);
        assert!(crate::unconfirmed::IDS.contains(&"248a:5b4a"));
        assert!(crate::unconfirmed::IDS.contains(&"248a:5b49"));
        assert_eq!(crate::icons::icon_for("2.4G Wireless Device", "cosmic-byte"), "mouse");
    }

    #[test]
    fn the_last_queued_frame_wins_and_nothing_is_sent() {
        let greeted = Mutex::new(HashSet::new());
        let mut io = Fake { queued: vec![frame(60), vec![0x09, 0x86, 0x01], frame(58)], ..Fake::default() };
        assert_eq!(read_with(&mut io, &aether(RECEIVER), &greeted), Ok(Reading::new(58, false)));
        assert!(io.features.is_empty());
        assert_eq!(io.reads, 0);
    }

    #[test]
    fn hello_goes_once_per_collection_even_when_refused_then_it_listens() {
        let greeted = Mutex::new(HashSet::new());
        let mut io = Fake { refuse_feature: true, frames: VecDeque::from([vec![], vec![0x09, 0x81, 0x01], frame(0x38)]), ..Fake::default() };
        assert_eq!(read_with(&mut io, &aether(RECEIVER), &greeted), Ok(Reading::new(56, false)));
        assert_eq!(io.features, vec![HELLO.to_vec()]);
        let mut io = Fake { frames: VecDeque::from([frame(55)]), ..Fake::default() };
        assert_eq!(read_with(&mut io, &aether(RECEIVER), &greeted), Ok(Reading::new(55, false)));
        assert!(io.features.is_empty(), "not again on the same collection");
    }

    #[test]
    fn on_the_cable_it_is_charging_with_no_level_and_silence_is_waiting() {
        let greeted = Mutex::new(HashSet::new());
        let mut io = Fake { queued: vec![vec![0x09, 100, 0x10]], ..Fake::default() };
        let err = read_with(&mut io, &aether(CABLE), &greeted).unwrap_err();
        assert_eq!(err, ON_CABLE);
        assert!(crate::diagnostics::is_expected_failure(&err, false));
        let mut io = Fake::default();
        let err = read_with(&mut io, &aether(RECEIVER), &greeted).unwrap_err();
        assert_eq!(err, "waiting for the mouse to send its level");
        assert!(crate::diagnostics::is_expected_failure(&err, false));
    }
}
