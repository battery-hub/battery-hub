//! Mice on the receiver chip with a 0xFFA0 collection next to 0xFFFF ones, which answer the
//! battery in feature report 0. Ported from src/main/hid/drivers/sinowealth.js. Two independent
//! sources read it the same way:
//! - mxw (github.com/korkje/mxw, src/report/battery.rs), reverse engineered from Glorious Core v1
//!   for the Glorious Model O, O-, D and D- Wireless (issue #45)
//! - LAMZU's own web driver (lamzu.net, getBatPer), for the LAMZU Maya X and others (issue #146)
//!
//! ```text
//! send feature report 0: 00 | 00 00 02 02 00 83 00 ... (64 bytes after the report id)
//! get  feature report 0: 1 status, 4 = 02, 6 = 0x83 echoed, 7 = charging, 8 = percent
//! status: a1 ready, a4 asleep (mxw), anything else not ready yet
//! ```
//!
//! MCHOSE's A5 2.4G (issue #115): MCHOSE's own driver for the A5 Pro and A5 Pro Max (DriverCore,
//! its "legacy client", read 2026-12-01) lists 2023:f013 as their 1K dongle (f015 the 4K one) and
//! reads it the same way: feature report 0 on the interface-2 collection with 65-byte feature
//! reports, the answer taken 30 ms later; byte 7 = 1 charging, byte 8 the percent. It doesn't look
//! at the status byte.
//!
//! WLmouse (0x36A7) and the Attack Shark R5 Ultra (373e:0047) show only the 0xFFFF collection, with
//! the same exchange: HaloBattery checked a Beast X Max (00 a1 00 02 02 00 83 01 60 = 96 %,
//! charging) and an R5 Ultra (91 %); WLmouse's web hub reads all its mice this way, LAMZU's byte
//! for byte.

use std::ffi::CStr;

use super::exchange::{sleep_ms, TIMEOUT};
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

pub struct Sinowealth;

/// Glorious's vendor id. Used by the cable identities (cable.js).
pub const GLORIOUS: u16 = 0x258a;
/// Each Glorious model's ids as `[wired, wireless]`: the cable id first, which cable.js relies on.
pub static GLORIOUS_MODELS: &[&[u16]] = &[&[0x2011, 0x2022], &[0x2013, 0x2024], &[0x2012, 0x2023], &[0x2014, 0x2025]];

/// Read when they show the 0xFFA0 + 0xFFFF layout: LAMZU (0x373E), LAMZU's second vendor id
/// 0x37B0 (TACHI, INCA, Maya, PARO, THORN, Atlantis OG and Mini; read the same way in LAMZU's web
/// driver, lamzu.net/Config/env-models.json) and the MCHOSE A5 2.4G (0x2023).
const LAYOUT_VENDORS: [u16; 3] = [0x373e, 0x37b0, 0x2023];
/// WLmouse. It also answers "ready" as A2 (HaloBattery wlmouse.py: "a1|a2 00 02 02 00 83"), which
/// counts for its vendor id only.
const WLMOUSE: u16 = 0x36a7;
const MCHOSE: u16 = 0x2023;
/// Vendors whose mice show only the 0xFFFF collection.
const FFFF_ONLY_VENDORS: [u16; 1] = [WLMOUSE];
/// Products that show only the 0xFFFF collection: the Attack Shark R5 Ultra.
const FFFF_ONLY_PRODUCTS: [(u16, u16); 1] = [(0x373e, 0x0047)];
const PAGE_FEATURE: u16 = 0xffff;
const PAGE_LAYOUT: u16 = 0xffa0;
/// The report id and 64 bytes, both ways.
const LENGTH: usize = 65;
const ANSWER_ATTEMPTS: u32 = 6;
const ANSWER_WAIT_MS: u64 = 50;
const OFF: &str = "mouse is off";

/// A wired Glorious model: the mouse on its cable, which charges while it is below 100.
fn is_wired(d: &LogicalDevice) -> bool {
    d.vendor_id == GLORIOUS && GLORIOUS_MODELS.iter().any(|pair| pair.first() == Some(&d.product_id))
}

fn is_glorious(d: &LogicalDevice) -> bool {
    d.vendor_id == GLORIOUS && GLORIOUS_MODELS.iter().any(|pair| pair.contains(&d.product_id))
}

fn has_layout(d: &LogicalDevice) -> bool {
    d.channels.iter().any(|c| c.usage_page == PAGE_LAYOUT) && d.channels.iter().any(|c| c.usage_page == PAGE_FEATURE)
}

fn ffff_only_product(d: &LogicalDevice) -> bool {
    FFFF_ONLY_PRODUCTS.contains(&(d.vendor_id, d.product_id))
}

fn ffff_only(d: &LogicalDevice) -> bool {
    FFFF_ONLY_VENDORS.contains(&d.vendor_id) || ffff_only_product(d)
}

/// The collections to ask, in order. The 64-byte feature report lives on a 0xFFFF collection (mxw
/// opens interface 2, so a Glorious mouse's interface-2 collection counts too, and interface 2 goes
/// first). For the R5 Ultra the other vendor collections follow, usage 1 first, as
/// attack-shark-r6-cli's open_device does: an R5 Ultra (issue #265) refused the request on both its
/// 0xFFFF collections and also has 0xFFA0/0x0001. Both sorts are stable, like JS `Array.sort`.
pub fn channels_of(d: &LogicalDevice) -> Vec<&Channel> {
    let glorious = is_glorious(d);
    let mut main: Vec<&Channel> =
        d.channels.iter().filter(|c| c.usage_page == PAGE_FEATURE || (glorious && c.interface == 2)).collect();
    main.sort_by_key(|c| c.interface != 2);
    if !ffff_only_product(d) {
        return main;
    }
    let mut others: Vec<&Channel> = d
        .channels
        .iter()
        .filter(|c| c.usage_page >= 0xff00 && !main.iter().any(|m| std::ptr::eq(*m, *c)))
        .collect();
    others.sort_by_key(|c| c.usage != 1);
    main.extend(others);
    main
}

/// Feature report 0 asking for the battery: `00 | 00 00 02 02 00 83 00 ...`, 65 bytes.
pub fn request() -> Vec<u8> {
    let mut r = vec![0u8; LENGTH];
    r[3] = 0x02;
    r[4] = 0x02;
    r[6] = 0x83;
    r
}

/// What a feature report 0 answer says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Level(Reading),
    /// Status A4: the mouse is asleep (JS `{ offline: true }`).
    Offline,
}

/// A reading, `Offline` for a sleeping mouse, or `None` when the answer isn't ready (JS
/// `parseReply(raw, wired, vendorId)`; a JS `vendorId` of undefined is any id that is neither
/// WLmouse's nor MCHOSE's). MCHOSE's driver takes the answer whatever its status byte says, so a
/// level is enough there.
pub fn parse_reply(raw: &[u8], wired: bool, vendor_id: u16) -> Option<Reply> {
    if raw.len() < 9 || raw[6] != 0x83 {
        return None;
    }
    if raw[1] == 0xa4 {
        return Some(Reply::Offline);
    }
    let level = raw[8];
    let mchose = vendor_id == MCHOSE && (1..=100).contains(&level);
    if raw[1] != 0xa1 && !(raw[1] == 0xa2 && vendor_id == WLMOUSE) && !mchose {
        return None;
    }
    Some(Reply::Level(Reading::new(level.clamp(1, 100), raw[7] == 1 || (wired && level < 100))))
}

/// The session.js calls a read makes, so the tests can play the receiver.
trait Io {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()>;
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>>;
}

impl Io for Hid {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        Hid::acquire(self, path)
    }
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        Hid::send_feature_report(self, path, bytes)
    }
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        Hid::get_feature_report(self, path, report_id, length)
    }
}

/// Send the request on one collection, then take feature report 0 up to 6 times, 50 ms apart.
fn read_from(io: &mut impl Io, channel: &Channel, wired: bool, vendor_id: u16) -> Res<Reading> {
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    io.send_feature_report(path, &request())?;
    for _ in 0..ANSWER_ATTEMPTS {
        sleep_ms(ANSWER_WAIT_MS);
        match parse_reply(&io.get_feature_report(path, 0x00, LENGTH)?, wired, vendor_id) {
            Some(Reply::Offline) => return Err(OFF.into()),
            Some(Reply::Level(reading)) => return Ok(reading),
            None => {}
        }
    }
    Err(TIMEOUT.into())
}

/// Each collection in turn until one answers; a sleeping mouse ends the search. The last error is
/// the one reported.
fn read(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let mut last_error = "no command channel".to_string();
    for channel in channels_of(d) {
        match read_from(io, channel, is_wired(d), d.vendor_id) {
            Ok(reading) => return Ok(reading),
            Err(e) => {
                let off = e.ends_with("is off");
                last_error = e;
                if off {
                    break;
                }
            }
        }
    }
    Err(last_error)
}

impl Driver for Sinowealth {
    fn id(&self) -> &'static str {
        "sinowealth"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        if is_glorious(d) {
            return !channels_of(d).is_empty();
        }
        if ffff_only(d) {
            return d.channels.iter().any(|c| c.usage_page == PAGE_FEATURE);
        }
        LAYOUT_VENDORS.contains(&d.vendor_id) && has_layout(d)
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;
    use crate::hid::ERR_SEND_FEATURE;

    /// A device whose channels are (usage page, usage, interface); usage 0 is JS undefined.
    fn dev(vendor_id: u16, product_id: u16, channels: &[(u16, u16, i32)]) -> LogicalDevice {
        let pairs: Vec<(u16, u16)> = channels.iter().map(|(p, u, _)| (*p, *u)).collect();
        let mut d = test_device(vendor_id, product_id, "test", &pairs);
        for (c, (_, _, iface)) in d.channels.iter_mut().zip(channels) {
            c.interface = *iface;
        }
        d
    }

    fn pages(channels: &[&Channel]) -> Vec<u16> {
        channels.iter().map(|c| c.usage_page).collect()
    }

    fn level(capacity: u8, charging: bool) -> Option<Reply> {
        Some(Reply::Level(Reading::new(capacity, charging)))
    }

    /// protocols.test.js: a 65-byte reply with the status at [1], 0x83 at [6], the level at [8].
    fn reply(status: u8, pct: u8) -> Vec<u8> {
        let mut r = vec![0u8; 65];
        r[1] = status;
        r[6] = 0x83;
        r[8] = pct;
        r
    }

    #[test]
    fn glorious_and_lamzu_answer_in_feature_report_0_and_know_when_the_mouse_sleeps() {
        let req = request();
        assert_eq!(req.len(), 65);
        assert_eq!([req[0], req[3], req[4], req[6]], [0, 2, 2, 0x83]);
        assert_eq!(req.iter().filter(|b| **b != 0).count(), 3);
        assert_eq!(parse_reply(&reply(0xa1, 57), false, 0), level(57, false));
        assert_eq!(parse_reply(&reply(0xa1, 80), true, 0), level(80, true));
        let mut charging = reply(0xa1, 66);
        charging[7] = 1;
        assert_eq!(parse_reply(&charging, false, 0), level(66, true));
        assert_eq!(parse_reply(&reply(0xa4, 0), false, 0), Some(Reply::Offline));
        assert_eq!(parse_reply(&reply(0xa0, 0), false, 0), None);

        let device = dev(0x258a, 0x2023, &[(0xffa0, 1, 1), (0xffff, 1, 2)]);
        assert_eq!(detect(&device).map(|d| d.id()), Some("sinowealth"));
        let layout = [(1, 2, -1), (0xffa0, 1, -1), (0xffff, 1, -1), (0xffff, 0, -1)];
        assert_eq!(detect(&dev(0x373e, 0x001e, &layout)).map(|d| d.id()), Some("sinowealth")); // LAMZU Maya X 8K
        assert_eq!(detect(&dev(0x2023, 0xf013, &layout)).map(|d| d.id()), Some("sinowealth")); // MCHOSE A5 2.4G
        assert_ne!(detect(&dev(0x373e, 0x001e, &layout[..1])).map(|d| d.id()), Some("sinowealth"));
        assert!(!Sinowealth.matches(&dev(0x373e, 0x001e, &layout[..1])));
    }

    #[test]
    fn wlmouse_and_the_attack_shark_r5_ultra_use_0xffff_alone() {
        // mice-2026-11-27.test.js
        assert!(Sinowealth.matches(&dev(0x36a7, 0xa880, &[(0xffff, 0, 2)])));
        assert!(Sinowealth.matches(&dev(0x373e, 0x0047, &[(0xffff, 0, 2)])));
        assert!(!Sinowealth.matches(&dev(0x373e, 0x0048, &[(0xffff, 0, 2)])));
        assert!(!Sinowealth.matches(&dev(0x36a7, 0xa880, &[(0x01, 2, 0)])));
        // HaloBattery wlmouse.py: "00 a1 00 02 02 00 83 01 60" = 96 %, charging; WLmouse also answers
        // ready as A2.
        let reply = |status: u8| [0x00, status, 0x00, 0x02, 0x02, 0x00, 0x83, 0x01, 0x60];
        assert_eq!(parse_reply(&reply(0xa1), false, 0x36a7), level(96, true));
        assert_eq!(parse_reply(&reply(0xa2), false, 0x36a7), level(96, true));
        assert_eq!(parse_reply(&reply(0xa2), false, 0x373e), None); // A2 counts for WLmouse only
    }

    #[test]
    fn the_r5_ultra_is_also_asked_on_its_0xffa0_collection_after_0xffff() {
        // scan-1128.test.js (issue #265)
        let r5 = dev(0x373e, 0x0047, &[(0x0c, 1, -1), (1, 2, -1), (0xffff, 0, -1), (0xffa0, 1, -1), (1, 6, -1), (0xffff, 1, -1)]);
        assert!(Sinowealth.matches(&r5));
        assert_eq!(pages(&channels_of(&r5)), [0xffff, 0xffff, 0xffa0]);
        let lamzu = dev(0x373e, 0x0040, &[(0xffa0, 1, -1), (0xffff, 1, -1)]);
        assert!(Sinowealth.matches(&lamzu));
        assert_eq!(pages(&channels_of(&lamzu)), [0xffff]); // unchanged for the others
    }

    #[test]
    fn the_mchose_a5_dongle_counts_whatever_its_status_byte() {
        // recheck-1201.test.js: as MCHOSE's driver reads it
        let reply = |status: u8, charging: u8, level: u8| [0x00, status, 0x00, 0x02, 0x02, 0x00, 0x83, charging, level];
        assert_eq!(parse_reply(&reply(0x00, 1, 62), false, 0x2023), level(62, true));
        assert_eq!(parse_reply(&reply(0x00, 0, 0), false, 0x2023), None, "no level, not ready");
        assert_eq!(parse_reply(&reply(0xa4, 0, 62), false, 0x2023), Some(Reply::Offline));
        assert_eq!(parse_reply(&reply(0x00, 0, 62), false, 0x373e), None, "LAMZU still needs a1");
    }

    #[test]
    fn levels_are_clamped_and_short_answers_are_not_ready() {
        assert_eq!(parse_reply(&reply(0xa1, 0), false, 0), level(1, false));
        assert_eq!(parse_reply(&reply(0xa1, 200), false, 0), level(100, false));
        assert_eq!(parse_reply(&reply(0xa1, 100), true, 0), level(100, false)); // full on its cable
        assert_eq!(parse_reply(&reply(0x00, 101), false, 0x2023), None); // MCHOSE: 1-100 only
        assert_eq!(parse_reply(&reply(0xa1, 50)[..8], false, 0), None);
        assert_eq!(parse_reply(&[], false, 0), None);
        let mut no_echo = reply(0xa4, 50);
        no_echo[6] = 0x82;
        assert_eq!(parse_reply(&no_echo, false, 0), None);
    }

    #[test]
    fn glorious_pairs_put_the_cable_id_first() {
        // cable.test.js: 258a:2011 is the cable, and 258a:2022 is the same model.
        assert_eq!(GLORIOUS, 0x258a);
        let pairs: Vec<Vec<u16>> = GLORIOUS_MODELS.iter().map(|pair| pair.to_vec()).collect();
        assert_eq!(pairs, [[0x2011, 0x2022], [0x2013, 0x2024], [0x2012, 0x2023], [0x2014, 0x2025]]);
        let index = |pid: u16| GLORIOUS_MODELS.iter().position(|pair| pair.contains(&pid));
        assert_eq!(index(0x2011), Some(0));
        assert_eq!(index(0x2022), index(0x2011));
        assert_eq!(GLORIOUS_MODELS[0][0], 0x2011);
        assert!(is_wired(&dev(0x258a, 0x2011, &[])));
        assert!(!is_wired(&dev(0x258a, 0x2022, &[])));
        assert!(!is_wired(&dev(0x258b, 0x2011, &[])));
    }

    #[test]
    fn a_glorious_mouse_is_asked_on_interface_2_first() {
        let d = dev(0x258a, 0x2022, &[(0xffff, 1, 1), (0xff00, 1, 2), (0xffa0, 1, 1), (0xffff, 2, 2)]);
        let order: Vec<String> = channels_of(&d).iter().map(|c| c.path_str()).collect();
        assert_eq!(order, ["p1", "p3", "p0"]);
        assert!(Sinowealth.matches(&d));
        // No 0xFFFF collection and nothing on interface 2: nothing to ask.
        assert!(!Sinowealth.matches(&dev(0x258a, 0x2022, &[(0xffa0, 1, 1), (1, 2, 0)])));
        // Not a Glorious id: interface 2 alone doesn't count.
        let lamzu = dev(0x373e, 0x0040, &[(0xffa0, 1, 2), (0xff00, 1, 2), (0xffff, 1, 1)]);
        assert_eq!(pages(&channels_of(&lamzu)), [0xffff]);
    }

    /// Plays a receiver: each path answers feature report 0 from its list (the last answer
    /// repeats, none means "not ready"), or refuses the request.
    #[derive(Default)]
    struct Fake {
        answers: HashMap<String, Vec<Vec<u8>>>,
        refuse: Vec<String>,
        sent: Vec<(String, Vec<u8>)>,
        asked: Vec<(String, u8, usize)>,
    }

    fn key(path: &CStr) -> String {
        path.to_string_lossy().into_owned()
    }

    impl Io for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
            self.sent.push((key(path), bytes.to_vec()));
            if self.refuse.contains(&key(path)) {
                return Err(ERR_SEND_FEATURE.into());
            }
            Ok(())
        }
        fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
            self.asked.push((key(path), report_id, length));
            let answers = self.answers.entry(key(path)).or_default();
            Ok(match answers.len() {
                0 => vec![0u8; length],
                1 => answers[0].clone(),
                _ => answers.remove(0),
            })
        }
    }

    fn asked_on(fake: &Fake, path: &str) -> usize {
        fake.asked.iter().filter(|(p, _, _)| p == path).count()
    }

    #[test]
    fn read_sends_the_request_and_takes_feature_report_0_until_ready() {
        let d = dev(0x258a, 0x2022, &[(0xffa0, 1, 1), (0xffff, 1, 2)]);
        let mut fake = Fake::default();
        fake.answers.insert("p1".into(), vec![reply(0xa0, 0), reply(0xa1, 57)]);
        assert_eq!(read(&mut fake, &d), Ok(Reading::new(57, false)));
        assert_eq!(fake.sent, [("p1".to_string(), request())]);
        assert_eq!(fake.asked, [("p1".to_string(), 0x00, 65), ("p1".to_string(), 0x00, 65)]);
    }

    #[test]
    fn a_wired_glorious_mouse_below_100_is_charging() {
        let d = dev(0x258a, 0x2011, &[(0xffff, 1, 2)]);
        let mut fake = Fake::default();
        fake.answers.insert("p0".into(), vec![reply(0xa1, 80)]);
        assert_eq!(read(&mut fake, &d), Ok(Reading::new(80, true)));
    }

    #[test]
    fn a_refused_collection_moves_on_to_the_next() {
        // An R5 Ultra that refuses on both 0xFFFF collections and answers on 0xFFA0 (issue #265).
        let r5 = dev(0x373e, 0x0047, &[(0xffff, 0, -1), (0xffa0, 1, -1), (0xffff, 1, -1)]);
        let mut fake = Fake { refuse: vec!["p0".into(), "p2".into()], ..Default::default() };
        fake.answers.insert("p1".into(), vec![reply(0xa1, 91)]);
        assert_eq!(read(&mut fake, &r5), Ok(Reading::new(91, false)));
        let tried: Vec<&str> = fake.sent.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(tried, ["p0", "p2", "p1"]);
    }

    #[test]
    fn a_sleeping_mouse_ends_the_search() {
        let d = dev(0x373e, 0x001e, &[(0xffa0, 1, -1), (0xffff, 1, -1), (0xffff, 0, -1)]);
        let mut fake = Fake::default();
        fake.answers.insert("p1".into(), vec![reply(0xa4, 0)]);
        fake.answers.insert("p2".into(), vec![reply(0xa1, 50)]);
        assert_eq!(read(&mut fake, &d), Err("mouse is off".to_string()));
        assert_eq!(asked_on(&fake, "p2"), 0);
    }

    #[test]
    fn the_last_error_is_the_one_reported() {
        let d = dev(0x373e, 0x001e, &[(0xffa0, 1, -1), (0xffff, 1, -1), (0xffff, 0, -1)]);
        // Never ready: six tries on each collection, then a timeout.
        let mut fake = Fake::default();
        assert_eq!(read(&mut fake, &d), Err(TIMEOUT.to_string()));
        assert_eq!((asked_on(&fake, "p1"), asked_on(&fake, "p2")), (6, 6));
        // A timeout, then a refusal: the refusal.
        let mut fake = Fake { refuse: vec!["p2".into()], ..Default::default() };
        assert_eq!(read(&mut fake, &d), Err(ERR_SEND_FEATURE.to_string()));
        // A refusal, then a timeout: the timeout.
        let mut fake = Fake { refuse: vec!["p1".into()], ..Default::default() };
        assert_eq!(read(&mut fake, &d), Err(TIMEOUT.to_string()));
        // Nothing to ask.
        assert_eq!(read(&mut Fake::default(), &dev(0x373e, 0x001e, &[(1, 2, 0)])), Err("no command channel".to_string()));
    }

    // TEMPORARY differential check against the JS (removed before commit).
    #[test]
    #[ignore]
    fn tmp_js_differential() {
        use crate::drivers::{atk_holtek, bitmouse, yjx};
        use serde_json::Value;
        use std::ffi::CString;

        fn bytes(v: &Value) -> Vec<u8> {
            v.as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect()
        }
        fn device_from(v: &Value) -> LogicalDevice {
            let num = |v: &Value, k: &str, absent: i64| v.get(k).and_then(|x| x.as_i64()).unwrap_or(absent);
            let text = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string).unwrap_or_else(|| "undefined".into());
            let channels = v
                .get("channels")
                .and_then(|c| c.as_array())
                .map(|a| {
                    a.iter()
                        .enumerate()
                        .map(|(i, c)| Channel {
                            path: CString::new(format!("p{i}")).unwrap(),
                            usage_page: num(c, "usagePage", 0) as u16,
                            usage: num(c, "usage", 0) as u16,
                            interface: num(c, "interface", -1) as i32,
                        })
                        .collect()
                })
                .unwrap_or_default();
            LogicalDevice {
                id: String::new(),
                vendor_id: num(v, "vendorId", 0) as u16,
                product_id: num(v, "productId", 0) as u16,
                product: text("product"),
                manufacturer: text("manufacturer"),
                serial: String::new(),
                channels,
                receiver: None,
                expanded: false,
                saved_as: None,
            }
        }
        fn reading(out: &Value) -> String {
            if out.is_null() {
                "null".into()
            } else if out.get("offline").is_some() {
                "offline".into()
            } else {
                format!("{}/{}", out["capacity"], out["charging"])
            }
        }
        fn show<R: std::fmt::Debug>(r: Option<R>, level: impl Fn(&R) -> Option<Reading>) -> String {
            match r {
                None => "null".into(),
                Some(x) => match level(&x) {
                    None => "offline".into(),
                    Some(rd) => format!("{}/{}", rd.capacity, rd.charging.unwrap()),
                },
            }
        }

        let path = std::env::var("SINO_YJX_VECTORS").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut checked = 0usize;

        assert_eq!(request(), bytes(&v["sinoRequest"]));
        for c in v["sinoReply"].as_array().unwrap() {
            let got = parse_reply(&bytes(&c["raw"]), c["wired"].as_bool().unwrap(), c["vendorId"].as_u64().unwrap() as u16);
            let got = show(got, |r| if let Reply::Level(x) = r { Some(*x) } else { None });
            assert_eq!(got, reading(&c["out"]), "sino {c}");
            checked += 1;
        }
        for c in v["bmRequest"].as_array().unwrap() {
            assert_eq!(bitmouse::request(c["cmd"].as_u64().unwrap() as u8), bytes(&c["out"]), "bm request {c}");
            checked += 1;
        }
        for c in v["bmReply"].as_array().unwrap() {
            let got = bitmouse::parse_reply(&bytes(&c["f"]), c["command"].as_u64().unwrap() as u8);
            assert_eq!(got.map(u64::from), c["out"].as_u64(), "bm reply {c}");
            assert_eq!(got.is_none(), c["out"].is_null(), "bm reply {c}");
            checked += 1;
        }
        for c in v["yjxReply"].as_array().unwrap() {
            let got = show(yjx::parse_reply(&bytes(&c["f"])), |r| if let yjx::Reply::Level(x) = r { Some(*x) } else { None });
            assert_eq!(got, reading(&c["out"]), "yjx {c}");
            checked += 1;
        }
        for c in v["yjxStatus"].as_array().unwrap() {
            assert_eq!(yjx::parse_status(&bytes(&c["f"])), c["out"].as_bool(), "yjx status {c}");
            checked += 1;
        }
        for c in v["yjxTrimmed"].as_array().unwrap() {
            assert_eq!(yjx::trimmed(&bytes(&c["f"])), bytes(&c["out"]), "trimmed {c}");
            checked += 1;
        }
        for c in v["atkReply"].as_array().unwrap() {
            let got = show(atk_holtek::parse_reply(&bytes(&c["f"])), |r| if let atk_holtek::Reply::Level(x) = r { Some(*x) } else { None });
            assert_eq!(got, reading(&c["out"]), "atk {c}");
            checked += 1;
        }
        let mut claimed = [0usize; 4];
        for c in v["devices"].as_array().unwrap() {
            let d = device_from(&c["device"]);
            let got = [
                Sinowealth.matches(&d),
                bitmouse::Bitmouse.matches(&d),
                yjx::Yjx.matches(&d),
                atk_holtek::AtkHoltek.matches(&d),
            ];
            let want = [&c["sinowealth"], &c["bitmouse"], &c["yjx"], &c["atkHoltek"]].map(|x| x.as_bool().unwrap());
            assert_eq!(got, want, "matches {}", c["device"]);
            for (n, g) in claimed.iter_mut().zip(got) {
                *n += g as usize;
            }
            let order: Vec<u64> = channels_of(&d)
                .iter()
                .map(|ch| d.channels.iter().position(|x| std::ptr::eq(x, *ch)).unwrap() as u64)
                .collect();
            let want_order: Vec<u64> = c["channelsOf"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
            assert_eq!(order, want_order, "channelsOf {}", c["device"]);
            checked += 1;
        }
        let detect_path = std::env::var("SINO_YJX_DETECT").unwrap();
        let mut fixtures = 0usize;
        for line in std::fs::read_to_string(detect_path).unwrap().lines() {
            let c: Value = serde_json::from_str(line).unwrap();
            let d = device_from(&c["device"]);
            let got = [
                Sinowealth.matches(&d),
                bitmouse::Bitmouse.matches(&d),
                yjx::Yjx.matches(&d),
                atk_holtek::AtkHoltek.matches(&d),
            ];
            let mine = &c["mine"];
            let want = [&mine["sinowealth"], &mine["bitmouse"], &mine["yjx"], &mine["atk-holtek"]].map(|x| x.as_bool().unwrap());
            assert_eq!(got, want, "JS test fixture {}", c["device"]);
            fixtures += 1;
        }
        println!("TMPDIFF checked {checked} vectors, claimed {claimed:?}, {fixtures} JS test fixtures");
    }
}
