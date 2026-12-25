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
//! A cable frame is the "waiting" error below (JS throws "charging on its cable" since ba2d6f5): as the dongle card's cable member
//! that makes the poller show the last level as charging (poller `commit_plugged_in`), and
//! "waiting" counts as the device's normal life, not a failure.
//!
//! Lunacy Another One (PixArt 093a:522c, issue #611; upgrade-electron ea694f7): the same push. Its owner's Set up
//! profile reads report 9 on FF05:0001, byte 1, as 0-100 and showed the right level (39 %). With 80 added it is
//! charging: OpenMouse followed an Incott mouse on this PixArt receiver through a whole charge (09 5F = 95 %,
//! 09 E1 = 97 % charging), and three more projects read it so. Lunacy publishes no program for it. Byte 2 is
//! <DPI stage 0-5><polling 0-6>. Read the same way (upgrade-electron 00ad686):
//! - Incott mice on their 8K receiver, 093a:522c "incott 8K wireless mouse" and "incott 029 pro 8K wireless mouse"
//!   (OpenMouse captures/incott-8k-wireless). Older Incott firmware sends <charging 0/1> <level> instead, so a
//!   byte 1 of 0 or 1 is never a level. On the cable no push has been seen from them, so 622c isn't taken.
//! - AULA SC900 Pro "SC900PRO": 09 4D 30 on 522c = the 77 % Bluetooth showed, 09 C8 36 = 72 % charging on its cable
//!   093a:622c (its owner, MertBak/battray issue 47).
//!
//! Others share the id with other commands, so only these names are taken, and nothing is written. The cable lists
//! the collection twice, one of them dead, so both are heard. The mouse sends only while it is used. None of this
//! is confirmed on hardware here.

use std::collections::HashSet;
use std::ffi::CString;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;

use super::tabled::HidPort;
use super::{listen, Driver};
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x248a;
pub const RECEIVER: u16 = 0x5b4a;
pub const CABLE: u16 = 0x5b49;
const PIXART: u16 = 0x093a;
const PIXART_8K: u16 = 0x522c;
const PIXART_CABLE: u16 = 0x622c;
/// JS `PIXART_MICE`: the product names taken on the receiver, and on the cable.
static ON_8K: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(lunacy another one(?-u:\b)|incott(?-u:\b).*8k wireless mouse$|sc900 ?pro$)").unwrap());
static ON_PIXART_CABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^sc900 ?pro$").unwrap());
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

fn is_pixart(d: &LogicalDevice) -> bool {
    d.vendor_id == PIXART
        && match d.product_id {
            PIXART_8K => ON_8K.is_match(&d.product),
            PIXART_CABLE => ON_PIXART_CABLE.is_match(&d.product),
            _ => false,
        }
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

/// JS `parsePixart(f)`: byte 1 the level, with 80 added while it charges.
pub fn parse_pixart(f: &[u8]) -> Option<Reading> {
    let &[0x09, state, second, ..] = f else { return None };
    let (level, charging) = (state & 0x7f, state >= 0x80);
    if !(2..=100).contains(&level) {
        return None; // 0 and 1: the older layout's charging flag
    }
    if charging && (second >> 4 > 5 || second & 0x0f > 6) {
        return None; // a command's echo is 09 8x too
    }
    Some(Reading::new(level, charging))
}

fn reading_of(push: Push) -> Res<Reading> {
    match push {
        Push::Level(level) => Ok(Reading::new(level, false)),
        Push::Charging => Err(ON_CABLE.into()),
    }
}

/// A PixArt mouse is only listened to, on each of its FF05 collections.
fn read_pixart<P: HidPort + ?Sized>(io: &mut P, d: &LogicalDevice) -> Res<Reading> {
    let channels = d.channels.iter().filter(|c| c.usage_page == 0xff05 && c.usage == 0x01);
    let mut heard = listen::open(io, channels.map(|c| c.path.as_c_str()))?;
    if let Some(reading) = listen::queued(io, &mut heard, parse_pixart)? {
        return Ok(reading);
    }
    let deadline = Instant::now() + Duration::from_millis(LISTEN_MS);
    while Instant::now() < deadline {
        if let Some(reading) = listen::next(io, &mut heard, parse_pixart, 100)? {
            return Ok(reading);
        }
    }
    Err(NOTHING.into())
}

/// The last valid frame already queued; else 09 81 01 once per collection (a refusal is ignored),
/// then listen up to 2.5 s.
fn read_with<P: HidPort + ?Sized>(io: &mut P, d: &LogicalDevice, greeted: &Mutex<HashSet<CString>>) -> Res<Reading> {
    let ch = channel_of(d).ok_or_else(|| "no battery channel".to_string())?;
    if is_pixart(d) {
        return read_pixart(io, d);
    }
    let path = ch.path.as_c_str();
    let parse = |f: &[u8]| parse_push(f, d.product_id).map(reading_of);
    io.acquire(path)?;
    if let Some(reading) = io.read_queued(path)?.iter().rev().find_map(|f| parse(f)) {
        return reading;
    }
    let first = greeted.lock().map(|mut g| g.insert(ch.path.clone())).unwrap_or(false);
    if first {
        let _ = io.send_feature_report(path, &HELLO); // the push comes anyway
    }
    let deadline = Instant::now() + Duration::from_millis(LISTEN_MS);
    while Instant::now() < deadline {
        if let Some(reading) = parse(&io.read(path, 100)?) {
            return reading;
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
        let aether = d.vendor_id == VENDOR && (d.product_id == RECEIVER || d.product_id == CABLE);
        (aether || is_pixart(d)) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_with(hid, d, &GREETED)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::ffi::CStr;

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

    impl HidPort for Fake {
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
        fn write(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<usize> {
            panic!("nothing is written")
        }
        fn get_feature_report(&mut self, _path: &CStr, _report_id: u8, _length: usize) -> Res<Vec<u8>> {
            panic!("no feature report is read")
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

    // test/check-1223 'Lunacy Another One 093a:522c (#611): report 9 on FF05, byte 1 the level, only listened to'
    #[test]
    fn lunacy_another_one_is_read_by_name_and_only_listened_to() {
        let named = |product: &str| test_device(PIXART, PIXART_8K, product, &[(0xff05, 1)]);
        let push = |level, second| vec![0x09, level, second, 8, 0, 0x1f, 0x1f, 1];
        let d = named("Lunacy Another One");
        assert_eq!(detect(&d).map(|x| x.id()), Some("cosmic-byte"));
        let greeted = Mutex::new(HashSet::new());
        let mut io = Fake { queued: vec![push(39, 0x10)], ..Fake::default() };
        assert_eq!(read_with(&mut io, &d, &greeted), Ok(Reading::new(39, false)), "its owner saw 39 %");
        let mut io = Fake { frames: VecDeque::from([vec![], push(39, 0x10)]), ..Fake::default() };
        assert_eq!(read_with(&mut io, &d, &greeted), Ok(Reading::new(39, false)));
        assert!(io.features.is_empty() && greeted.lock().unwrap().is_empty(), "nothing is written to it");
        assert_eq!(parse_pixart(&push(0xe1, 0x10)), Some(Reading::new(97, true)), "OpenMouse's charge cycle");
        for f in [push(0, 0x10), push(0x80, 0x10), push(101, 0x10), push(0xe5, 0x10), push(0x89, 0xff), vec![0x09], vec![0x05, 39, 0x10]] {
            assert_eq!(parse_pixart(&f), None, "{f:02x?}");
        }
        // Incott, AULA SC900 and others share the id and may use another layout
        for name in ["Incott 8K Receiver", "LB-M9PRO", "", "Lunacy Another Ones"] {
            assert!(detect(&named(name)).is_none(), "{name}");
        }
        assert!(CosmicByte.matches(&named("LUNACY Another One 8K")));
        assert!(crate::unconfirmed::IDS.contains(&"093a:522c"));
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

    /// Each collection's waiting frames; nothing may be written to them.
    struct Collections(Vec<Vec<Vec<u8>>>);

    impl HidPort for Collections {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            Ok(vec![])
        }
        fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
            let i: usize = path.to_str().unwrap()[1..].parse().unwrap();
            Ok(std::mem::take(&mut self.0[i]))
        }
        fn write(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<usize> {
            panic!("nothing is written")
        }
        fn get_feature_report(&mut self, _path: &CStr, _report_id: u8, _length: usize) -> Res<Vec<u8>> {
            panic!("no feature report is read")
        }
        fn send_feature_report(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<()> {
            panic!("nothing is written")
        }
    }

    // test/check-1225 'Incott 8K receiver and AULA SC900 Pro: only by name, only listened to, both FF05 collections heard'
    #[test]
    fn incott_8k_receiver_and_aula_sc900_pro_only_by_name_both_collections_heard() {
        let on = |id, name: &str| test_device(PIXART, id, name, &[(0xff05, 1), (0xff05, 1)]);
        for (id, name, frame, reading) in [
            (PIXART_8K, "incott 8K wireless mouse", [0x09, 0x5f, 0x10, 0x04], Reading::new(95, false)),
            (PIXART_8K, "incott 029 pro 8K wireless mouse", [0x09, 0xe1, 0x10, 0x04], Reading::new(97, true)),
            (PIXART_8K, "SC900PRO", [0x09, 0x4d, 0x30, 0], Reading::new(77, false)),
            (PIXART_CABLE, "SC900PRO", [0x09, 0xc8, 0x36, 0], Reading::new(72, true)),
        ] {
            let d = on(id, name);
            assert_eq!(detect(&d).map(|x| x.id()), Some("cosmic-byte"), "{name}");
            assert_eq!(read_with(&mut Collections(vec![vec![], vec![frame.to_vec()]]), &d, &Mutex::default()), Ok(reading), "{name}");
            assert!(crate::unconfirmed::IDS.contains(&format!("093a:{id:04x}").as_str()));
        }
        assert_eq!(parse_pixart(&[0x09, 0x01, 0x55]), None, "Incott's older layout: charging, then the level");
        assert_eq!(parse_pixart(&[0x09, 0x81, 0x01]), None, "a command's echo");
        for (id, name) in [(PIXART_8K, "Wireless Gaming Mouse"), (PIXART_8K, "LB-M9PRO"), (PIXART_CABLE, "incott Esports G23 Pro mouse")] {
            assert!(detect(&on(id, name)).is_none(), "{name}");
        }
        let fam = |p| crate::cable::family_of(PIXART, p, "SC900PRO", Some("cosmic-byte")).unwrap();
        assert_eq!((fam(PIXART_8K).cable, fam(PIXART_CABLE).cable), (Some(false), Some(true)));
        assert_eq!(fam(PIXART_8K).key, fam(PIXART_CABLE).key);
    }
}
