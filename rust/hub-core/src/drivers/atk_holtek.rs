//! ATK mouse receivers on the Holtek platform (issue #168, "ATK 8K Nano Dongle" 373b:1178), ported
//! from src/main/hid/drivers/atk-holtek.js. Read the way ATK's own web driver (v3-hub.atkgear.com,
//! the HOLTEK mouse controller) reads them. It lists three receivers on collection 0xFF10/0x0001:
//! 1K dongle 0x10f0, 8K dongle 0x10f1 and 8K Nano dongle 0x1178.
//!
//! ```text
//! feature report 0 (unnumbered), 8 bytes: 82 00 00 00 00 00 00 00    82 = get config data
//! input reply: 82 <rate> <dpi stage> <mode> <brightness> <speed> <color> <reserved>
//!              <battery: level | 0x80 while charging> <link status>
//! ```

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

pub struct AtkHoltek;

const ATK: u16 = 0x373b;
/// 100f / 1010: FGG MADLIONS MAD G's "MAG 1K DONGLE-PAW" (issue #492). FGG's own FGG HUB (hub.f.gg,
/// read 2026-12-13) lists them as "MAD G Dongle" on ff10:0001 and reads them with this 0x82 request:
/// battery byte 8 (0x80 charging), link byte 9. Not confirmed on hardware. (upgrade-electron 5b32f6e)
const PRODUCTS: [u16; 5] = [0x10f0, 0x10f1, 0x1178, 0x100f, 0x1010];
/// ATK X1, U2 Pro and A9 Pro (Holtek) on their cable, from ATK HUB 3.2.37, which looks at the link byte on
/// dongles only; and FGG's MADLIONS MAD G / MAD G Pro on theirs (FGG HUB). Not confirmed on hardware.
/// (upgrade-electron a0ac74d, 584ef59)
const CABLES: [u16; 5] = [0x10d8, 0x10ec, 0x112d, 0x100d, 0x10c6];
const PAGE: u16 = 0xff10;
const GET_CONFIG: u8 = 0x82;
const REPLY_MS: u64 = 1500;
const READ_SLICE_MS: i32 = 100;

/// Feature report 0 (report id 0, then 8 bytes): get config data.
pub const REQUEST: [u8; 9] = [0x00, GET_CONFIG, 0, 0, 0, 0, 0, 0, 0];

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == PAGE && c.usage == 1)
}

/// What a get-config answer says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Level(Reading),
    /// The mouse isn't there (JS `{ offline: true }`).
    Offline,
}

/// A reading, `Offline` when the mouse isn't there, or `None` for any other frame.
pub fn parse_reply(f: &[u8], on_cable: bool) -> Option<Reply> {
    if f.len() < 9 || f[0] != GET_CONFIG {
        return None;
    }
    // byte 9: link status; ATK's hub counts the mouse offline when it is 0
    if !on_cable && f.len() >= 10 && f[9] == 0 {
        return Some(Reply::Offline);
    }
    let level = f[8] & 0x7f;
    if level == 0 || level > 100 {
        return (!on_cable).then_some(Reply::Offline);
    }
    Some(Reply::Level(Reading::new(level, f[8] >= 0x80)))
}

/// The session.js calls a read makes, so the tests can play the receiver.
pub(super) trait Io {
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

/// Drop stale reports, send get-config as a feature report, and wait up to 1.5 s for the input
/// report that answers it.
pub(super) fn read(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    io.read_queued(path)?;
    io.send_feature_report(path, &REQUEST)?;
    let deadline = Instant::now() + Duration::from_millis(REPLY_MS);
    while Instant::now() < deadline {
        match parse_reply(&io.read(path, READ_SLICE_MS)?, CABLES.contains(&d.product_id)) {
            Some(Reply::Offline) => return Err("mouse is off".into()),
            Some(Reply::Level(reading)) => return Ok(reading),
            None => {}
        }
    }
    Err("mouse is not answering".into())
}

impl Driver for AtkHoltek {
    fn id(&self) -> &'static str {
        "atkHoltek"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == ATK && (PRODUCTS.contains(&d.product_id) || CABLES.contains(&d.product_id)) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;
    use crate::drivers::exchange::sleep_ms;
    use crate::hid::ERR_SEND_FEATURE;

    fn level(capacity: u8, charging: bool) -> Option<Reply> {
        Some(Reply::Level(Reading::new(capacity, charging)))
    }

    #[test]
    fn atk_holtek_receivers_answer_get_config_82_with_level_and_charging_at_byte_8() {
        assert_eq!(REQUEST, [0x00, 0x82, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0, 83, 1], false), level(83, false));
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0, 0x80 | 50, 1], false), level(50, true));
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0, 0, 0], false), Some(Reply::Offline));
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0, 83, 0], false), Some(Reply::Offline), "link status 0: the mouse is not linked");
        assert_eq!(parse_reply(&[0x07, 0xa1, 1, 0, 3, 2, 0, 0x1f, 0, 0x65], false), None);
        let nano = test_device(0x373b, 0x1178, "", &[(0xff10, 1), (1, 2), (1, 6), (0xff00, 1), (0x0c, 1), (0xff11, 1)]);
        assert_eq!(detect(&nano).map(|d| d.id()), Some("atkHoltek"));
    }

    #[test]
    fn edge_frames() {
        // Without the link status byte, the level decides.
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0, 83], false), level(83, false));
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0, 0x80], false), Some(Reply::Offline)); // charging, level 0
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0, 0x80 | 100, 1], false), level(100, true));
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0, 101, 1], false), Some(Reply::Offline));
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0, 0xff, 1], false), Some(Reply::Offline)); // 0x7f = 127
        assert_eq!(parse_reply(&[0x82, 3, 1, 0, 0, 0, 0, 0], false), None);
        assert_eq!(parse_reply(&[], false), None);
    }

    #[test]
    fn only_the_three_listed_receivers_on_their_vendor_collection() {
        for pid in [0x10f0, 0x10f1, 0x1178] {
            assert!(AtkHoltek.matches(&test_device(0x373b, pid, "", &[(1, 2), (0xff10, 1)])));
        }
        assert!(!AtkHoltek.matches(&test_device(0x373b, 0x1179, "", &[(0xff10, 1)])));
        assert!(!AtkHoltek.matches(&test_device(0x373c, 0x1178, "", &[(0xff10, 1)])));
        assert!(!AtkHoltek.matches(&test_device(0x373b, 0x1178, "", &[(0xff10, 2), (0xff11, 1)])));
    }

    /// Plays a receiver: after the feature report it queues `answer`; a read with nothing queued
    /// waits out its timeout and returns nothing, as hidapi does.
    struct Fake {
        answer: Vec<Vec<u8>>,
        queue: VecDeque<Vec<u8>>,
        sent: Vec<Vec<u8>>,
        drained: usize,
        refuse: bool,
    }

    impl Fake {
        fn new(answer: Vec<Vec<u8>>) -> Self {
            Fake { answer, queue: VecDeque::new(), sent: Vec::new(), drained: 0, refuse: false }
        }
    }

    impl Io for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            self.drained += self.queue.len();
            Ok(self.queue.drain(..).collect())
        }
        fn send_feature_report(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
            if self.refuse {
                return Err(ERR_SEND_FEATURE.into());
            }
            self.sent.push(bytes.to_vec());
            self.queue.extend(self.answer.iter().cloned());
            Ok(())
        }
        fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            Ok(self.queue.pop_front().unwrap_or_else(|| {
                sleep_ms(timeout_ms as u64);
                Vec::new()
            }))
        }
    }

    fn nano() -> LogicalDevice {
        test_device(0x373b, 0x1178, "", &[(1, 2), (0xff10, 1)])
    }

    #[test]
    fn read_sends_get_config_and_takes_the_answer() {
        let mut fake = Fake::new(vec![vec![0x01, 0, 0, 0], vec![0x82, 3, 1, 0, 0, 0, 0, 0, 0x80 | 64, 1]]);
        fake.queue.push_back(vec![0x82, 3, 1, 0, 0, 0, 0, 0, 12, 1]); // stale, from before this read
        assert_eq!(read(&mut fake, &nano()), Ok(Reading::new(64, true)));
        assert_eq!(fake.sent, [REQUEST.to_vec()]);
        assert_eq!(fake.drained, 1);
    }

    #[test]
    fn an_offline_answer_is_off_and_silence_is_not_answering() {
        let mut fake = Fake::new(vec![vec![0x82, 3, 1, 0, 0, 0, 0, 0, 83, 0]]);
        assert_eq!(read(&mut fake, &nano()), Err("mouse is off".to_string()));
        let mut fake = Fake::new(Vec::new());
        assert_eq!(read(&mut fake, &nano()), Err("mouse is not answering".to_string()));
    }

    #[test]
    fn other_errors_pass_through() {
        let mut fake = Fake::new(Vec::new());
        fake.refuse = true;
        assert_eq!(read(&mut fake, &nano()), Err(ERR_SEND_FEATURE.to_string()));
        let no_channel = test_device(0x373b, 0x1178, "", &[(1, 2)]);
        assert_eq!(read(&mut fake, &no_channel), Err("no command channel".to_string()));
    }
}
