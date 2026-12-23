//! Mice on YJX-chip receivers (issues #85, #112, #157), ported from src/main/hid/drivers/yjx.js.
//! Read the way MCHOSE's "gmouse" web driver (mchose.com.cn/gmouse, getBatteryInfo) reads its
//! G-series mice on the same platform. MCHOSE's M HUB lists one of these receivers, a8a5:2255, by
//! name. The driver opens the collection 0xFF01/0x0010 and writes an unnumbered 64-byte report:
//!
//! ```text
//! 55 30 a5 0b 2e 01 01 01 00 ...      read battery
//! reply aa 30 .. .. .. .. .. .. <level> <charging>
//! ```
//!
//! VGN's YJX mice and receivers (its web driver lists them on 0xFF01/0x0010, type "yongjiaxin"):
//! the Dragonfly Y2 and F1 V2 families, cable and receiver, and the Dragonfly3 SE under MCHOSE's
//! 3837:4042. VGN's own driver asks `55 30 00 ...`, tried when the MCHOSE form gets no answer.
//!
//! The receiver keeps returning its last battery reading after the mouse switches off, so a G3 A
//! is first asked whether its mouse is online (`55 ed`).
//!
//! NACODEX receivers (a8a4/a8a5:2167 and their siblings; issues #296, #298, #299, #225) number this
//! collection's reports 0xF0, so Windows refuses the unnumbered request with "Cannot write".
//! NACODEX's own web driver (nacodex.yjx2012.com, getBatteryInfo) sends `F0 30 01` in 64 bytes and
//! reads the level and the charge flag from the 30 answer at the same places. A collection that took
//! this form is asked this way from then on. Not confirmed on hardware.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::sync::{LazyLock, Mutex};

use regex::Regex;

use super::exchange::exchange;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

pub struct Yjx;

/// The YJX receivers' own vendor ids.
const VENDORS: [u16; 4] = [0xa8a4, 0xa8a5, 0xa8a6, 0x249a];
/// Vendor ids that make a "G3 A" product an MCHOSE one without the name saying so.
const MCHOSE_VENDORS: [u16; 3] = [0x3837, 0xa8a4, 0xa8a5];
const VGN: u16 = 0x391d;
/// VGN's YJX ids: the Dragonfly Y2 and F1 V2 families, cable and receiver.
const VGN_YJX: [u16; 12] = [0x1001, 0x1a01, 0x1003, 0x1a03, 0x100a, 0x1a09, 0x100b, 0x1a0a, 0x1017, 0x1a14, 0x1019, 0x1a16];
/// VGN's Dragonfly3 SE, under MCHOSE's vendor id. MCHOSE's own M HUB lists 3837:4042 as the G3 V2
/// Pro on its cable (read 2026-12-09); the read is the same 55 30, and on a cable MCHOSE's gmouse
/// skips the 55 ED online check, as this path does.
const VGN_ON_MCHOSE: (u16, u16) = (0x3837, 0x4042);
/// MCHOSE G3 V2 / G3 V2 Pro (issue #443): receiver 3837:4245, cable 418c. Its FF01/0x0010 collection
/// is the gmouse one (vigil-watt read 89 % on a real G3 V2 receiver; MCHOSE-Monitor, WDBM
/// mchose_g3.rs and MyFinder mchose_g3v2.py send the same 55 30 and 55 ED). M HUB itself was not
/// reachable to re-read.
const MCHOSE: u16 = 0x3837;
/// A7e / A7e Pro: receiver 1008, cables 4012 and 4013 (gmouse asks 55 ED on the receiver only). Not
/// confirmed. (upgrade-electron a0ac74d)
const MCHOSE_G3V2: [u16; 3] = [0x4245, 0x418c, 0x1008];
const MCHOSE_A7E_CABLES: [u16; 2] = [0x4012, 0x4013];
const PAGE: u16 = 0xff01;
const USAGE: u16 = 0x10;
/// Report id 0 and the 64-byte report.
const FRAME: usize = 65;
/// exchange.js's default timeout.
const EXCHANGE_TIMEOUT_MS: u64 = 1500;
const OFF: &str = "mouse is off";

const fn padded<const N: usize>(head: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    let mut i = 0;
    while i < head.len() {
        out[i] = head[i];
        i += 1;
    }
    out
}

/// gmouse's battery request, after report id 0.
pub const REQUEST: [u8; FRAME] = padded(&[0x00, 0x55, 0x30, 0xa5, 0x0b, 0x2e, 0x01, 0x01, 0x01]);
/// VGN's form of it.
pub const VGN_REQUEST: [u8; FRAME] = padded(&[0x00, 0x55, 0x30]);
/// "Is the mouse online?", asked of a G3 A first.
pub const STATUS_REQUEST: [u8; FRAME] = padded(&[0x00, 0x55, 0xed]);
/// NACODEX's form: report F0, command 30 01, 64 bytes in all.
pub const F0_REQUEST: [u8; 64] = padded(&[0xf0, 0x30, 0x01]);

/// Collections (by path) that took the F0 form and are asked that way from then on.
static F0_PATHS: LazyLock<Mutex<HashSet<CString>>> = LazyLock::new(Default::default);

fn takes_f0(path: &CStr) -> bool {
    F0_PATHS.lock().unwrap_or_else(|e| e.into_inner()).contains(path)
}

fn remember_f0(path: &CStr) {
    F0_PATHS.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_owned());
}

/// JS `\s`, which differs from the regex crate's Unicode `\s` in U+FEFF (JS only) and U+0085 (Rust
/// only).
const JS_SPACE: &str = r"[\t\n\x0B\x0C\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]";
/// JS `/mchose|迈从/i`. Without the u flag JS folds case on ASCII only.
static MCHOSE_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i-u:mchose)|迈从").unwrap());
/// JS `/\bg3\s*a\b/i`, whose `\b` sees ASCII word characters only.
static G3A_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i-u:\bg3){JS_SPACE}*(?i-u:a\b)")).unwrap());

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == PAGE && c.usage == USAGE)
}

/// G3 A revisions share Gmouse, but can have different receiver product ids, so they are known by
/// the model in the name, on an MCHOSE vendor id or with MCHOSE (迈从) in the names.
fn is_g3a(d: &LogicalDevice) -> bool {
    let mchose = MCHOSE_VENDORS.contains(&d.vendor_id) || MCHOSE_NAME.is_match(&format!("{} {}", d.manufacturer, d.product));
    mchose && G3A_NAME.is_match(&d.product)
}

/// yjx.js `isG3v2`: an MCHOSE G3 V2 by its ids, asked like a G3 A.
fn is_g3v2(d: &LogicalDevice) -> bool {
    d.vendor_id == MCHOSE && MCHOSE_G3V2.contains(&d.product_id)
}

fn is_vgn_yjx(d: &LogicalDevice) -> bool {
    (d.vendor_id == VGN && VGN_YJX.contains(&d.product_id)) || (d.vendor_id, d.product_id) == VGN_ON_MCHOSE
}

/// The answer to the online question: `Some(true)` online, `Some(false)` off, `None` for any other
/// frame.
pub fn parse_status(f: &[u8]) -> Option<bool> {
    if f.len() < 9 || f[0] != 0xaa || f[1] != 0xed || (f[8] != 1 && f[8] != 2) {
        return None;
    }
    Some(f[8] == 2)
}

/// What a battery answer says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Level(Reading),
    /// Level 0 or above 100 (JS `{ offline: true }`).
    Offline,
}

/// `aa 30 .. <level> <charging>` (or `f0 30 ..`, NACODEX's numbered report): a reading, `Offline` for a level of 0 or above 100, or `None` for
/// any other frame. Only a charging byte of 1 means charging.
pub fn parse_reply(f: &[u8]) -> Option<Reply> {
    if f.len() < 10 || (f[0] != 0xaa && f[0] != 0xf0) || f[1] != 0x30 {
        return None;
    }
    if f[8] == 0 || f[8] > 100 {
        return Some(Reply::Offline);
    }
    Some(Reply::Level(Reading::new(f[8], f[9] == 1)))
}

/// The request without its trailing zeros. Other receivers take a shorter output report on this
/// collection, and Windows refuses a longer one with "Cannot write" too. A shorter one is padded to
/// the collection's own length by hidapi.
pub fn trimmed(request: &[u8]) -> Vec<u8> {
    let end = request.iter().rposition(|b| *b != 0).map_or(request.len(), |i| i + 1);
    request[..end].to_vec()
}

/// exchange.js `exchange(channel, request, accept)` with its default timeout, behind a trait so
/// the tests can play the receiver, as the JS test stubs `exchange.exchange`.
trait Link {
    fn exchange<T>(&mut self, request: &[u8], accept: fn(&[u8]) -> Option<T>) -> Res<T>;
}

struct HidLink<'a> {
    hid: &'a mut Hid,
    channel: &'a Channel,
}

impl Link for HidLink<'_> {
    fn exchange<T>(&mut self, request: &[u8], accept: fn(&[u8]) -> Option<T>) -> Res<T> {
        exchange(self.hid, self.channel, request, accept, EXCHANGE_TIMEOUT_MS)
    }
}

fn refused(e: &str) -> bool {
    e.to_ascii_lowercase().contains("cannot write")
}

/// Ask for the battery. A refused write is sent again as NACODEX's F0 report (remembered for the
/// collection once it is taken), and only if that is refused too, in its short form.
fn ask(link: &mut impl Link, request: &[u8], path: &CStr) -> Res<Reply> {
    if takes_f0(path) {
        return link.exchange(&F0_REQUEST, parse_reply);
    }
    match link.exchange(request, parse_reply) {
        Err(e) if refused(&e) => match link.exchange(&F0_REQUEST, parse_reply) {
            Ok(reply) => {
                remember_f0(path);
                Ok(reply)
            }
            Err(f0) if refused(&f0) => link.exchange(&trimmed(request), parse_reply),
            Err(f0) => {
                remember_f0(path);
                Err(f0)
            }
        },
        other => other,
    }
}

/// readBattery after the channel check: silence becomes "mouse is not answering", an offline answer
/// "mouse is off".
fn read(link: &mut impl Link, d: &LogicalDevice) -> Res<Reading> {
    let reply = ask_battery(link, d).map_err(|e| if e.starts_with("timeout") { "mouse is not answering".to_string() } else { e })?;
    match reply {
        Reply::Offline => Err(OFF.into()),
        Reply::Level(reading) => Ok(reading),
    }
}

/// The JS `try` block of readBattery: the G3 A's online question, then the battery request (VGN's
/// form too for VGN's mice when the first gets no answer).
fn ask_battery(link: &mut impl Link, d: &LogicalDevice) -> Res<Reply> {
    if is_g3a(d) || is_g3v2(d) {
        // Receivers that only answer the battery command can still provide a reading.
        let online = match link.exchange(&STATUS_REQUEST, parse_status) {
            Ok(online) => Some(online),
            Err(e) if e.starts_with("timeout") => None,
            Err(e) => return Err(e),
        };
        if online == Some(false) {
            return Err(OFF.into());
        }
    }
    let path = channel_of(d).map_or(c"", |c| c.path.as_c_str());
    match ask(link, &REQUEST, path) {
        Err(e) if e.starts_with("timeout") && is_vgn_yjx(d) => ask(link, &VGN_REQUEST, path),
        other => other,
    }
}

impl Driver for Yjx {
    fn id(&self) -> &'static str {
        "yjx"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        let a7e_cable = d.vendor_id == MCHOSE && MCHOSE_A7E_CABLES.contains(&d.product_id);
        (VENDORS.contains(&d.vendor_id) || is_g3a(d) || is_g3v2(d) || is_vgn_yjx(d) || a7e_cable) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        read(&mut HidLink { hid, channel }, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;
    use crate::drivers::exchange::TIMEOUT;
    use crate::drivers::exchange::pad;
    use crate::hid::ERR_WRITE;

    fn level(capacity: u8, charging: bool) -> Option<Reply> {
        Some(Reply::Level(Reading::new(capacity, charging)))
    }

    #[test]
    fn yjx_receivers_answer_the_gmouse_battery_request_on_0xff01_0x0010() {
        assert_eq!(REQUEST[..9], [0x00, 0x55, 0x30, 0xa5, 0x0b, 0x2e, 0x01, 0x01, 0x01]);
        assert_eq!(REQUEST.len(), 65);
        assert!(REQUEST[9..].iter().all(|b| *b == 0));
        assert_eq!(parse_reply(&[0xaa, 0x30, 0, 0, 0, 0, 0, 0, 70, 1]), level(70, true));
        assert_eq!(parse_reply(&[0xaa, 0xfa, 0, 0, 0, 0, 0, 0, 70, 1]), None);
        let a8a5 = test_device(0xa8a5, 0x2255, "", &[(1, 2), (0xffa5, 0x88), (0xff01, 0x10)]);
        assert_eq!(detect(&a8a5).map(|d| d.id()), Some("yjx"));
        let a249a = test_device(0x249a, 0x5c2f, "", &[(1, 2), (0xff01, 0x10)]);
        assert_eq!(detect(&a249a).map(|d| d.id()), Some("yjx"));
    }

    #[test]
    fn battery_answers() {
        assert_eq!(parse_reply(&[0xaa, 0x30, 0, 0, 0, 0, 0, 0, 100, 0]), level(100, false));
        assert_eq!(parse_reply(&[0xaa, 0x30, 0, 0, 0, 0, 0, 0, 50, 2]), level(50, false)); // only 1 is charging
        assert_eq!(parse_reply(&[0xaa, 0x30, 0, 0, 0, 0, 0, 0, 0, 0]), Some(Reply::Offline));
        assert_eq!(parse_reply(&[0xaa, 0x30, 0, 0, 0, 0, 0, 0, 101, 0]), Some(Reply::Offline));
        assert_eq!(parse_reply(&[0xaa, 0x30, 0, 0, 0, 0, 0, 0, 70]), None); // too short
        assert_eq!(parse_reply(&[0x55, 0x30, 0, 0, 0, 0, 0, 0, 70, 1]), None);
        assert_eq!(parse_reply(&[]), None);
    }

    fn g3a(fields: impl FnOnce(&mut LogicalDevice)) -> LogicalDevice {
        let mut d = test_device(0x3837, 0x9999, "MCHOSE G3 A", &[(1, 2), (0xff01, 0x10)]);
        fields(&mut d);
        d
    }

    #[test]
    fn g3_a_revisions_use_gmouse_by_branded_model_name_on_the_vendor_channel() {
        let yes: [(&str, fn(&mut LogicalDevice)); 5] = [
            ("G3A", |d| d.product = "G3A".into()),
            ("g3 a Mouse", |d| d.product = "g3 a Mouse".into()),
            ("MCHOSE / G3A Mouse", |d| {
                d.vendor_id = 0x9999;
                d.manufacturer = "MCHOSE".into();
                d.product = "G3A Mouse".into();
            }),
            ("mchose g3a", |d| {
                d.vendor_id = 0x9999;
                d.product = "mchose g3a".into();
            }),
            ("迈从 / G3 A", |d| {
                d.vendor_id = 0x9999;
                d.manufacturer = "迈从".into();
                d.product = "G3 A".into();
            }),
        ];
        for (name, fields) in yes {
            assert_eq!(detect(&g3a(fields)).map(|d| d.id()), Some("yjx"), "{name}");
        }
        let no: [(&str, fn(&mut LogicalDevice)); 6] = [
            ("OtherBrand", |d| {
                d.vendor_id = 0x9999;
                d.product = "OtherBrand G3A".into();
                d.manufacturer = "OtherBrand".into();
            }),
            ("G3 Ultra", |d| d.product = "MCHOSE G3 Ultra".into()),
            ("G3AB", |d| d.product = "MCHOSE G3AB".into()),
            ("no name", |d| d.product = String::new()),
            ("no vendor channel", |d| d.channels.truncate(1)),
            ("usage 1", |d| {
                d.channels.truncate(1);
                d.channels[0].usage_page = 0xff01;
                d.channels[0].usage = 1;
            }),
        ];
        for (name, fields) in no {
            assert!(!Yjx.matches(&g3a(fields)), "{name}");
        }
        // MCHOSE's Realtek mice are mchose-mouse's (protocols.test.js), never this driver's.
        let realtek = g3a(|d| {
            d.product_id = 0x4150;
            d.product = "MCHOSE A5 Ultra".into();
        });
        assert!(!Yjx.matches(&realtek));
    }

    #[test]
    fn the_g3_a_name_follows_js_regex_rules() {
        assert!(G3A_NAME.is_match("G3\u{feff}A")); // JS \s has U+FEFF
        assert!(!G3A_NAME.is_match("G3\u{85}A")); // and not U+0085
        assert!(G3A_NAME.is_match("迈从G3A")); // \b is ASCII-only: 从 is no word character
        assert!(!G3A_NAME.is_match("G3A_2"));
        assert!(G3A_NAME.is_match("G3  a-2"));
        assert!(!MCHOSE_NAME.is_match("MCHOſE")); // no Unicode case folding (ſ is s in Unicode)
        assert!(MCHOSE_NAME.is_match("by McHose"));
    }

    #[test]
    fn vgn_yjx_mice_and_web_driver_ids() {
        // protocols.test.js
        assert_eq!(detect(&test_device(0x391d, 0x1a01, "", &[(0xff01, 0x10)])).map(|d| d.id()), Some("yjx"));
        // webdrivers-2026-11-27.test.js
        let ff01 = |vendor, product, usage| {
            let mut d = test_device(vendor, product, "", &[(0xff01, usage)]);
            d.channels[0].interface = 1;
            d
        };
        assert!(Yjx.matches(&ff01(0x391d, 0x1a09, 0x10)));
        assert!(Yjx.matches(&ff01(0x3837, 0x4042, 0x10)));
        assert!(!Yjx.matches(&ff01(0x3837, 0x4042, 0x01)));
        assert!(!Yjx.matches(&ff01(0x391d, 0x9999, 0x10)));
        assert!(!Yjx.matches(&ff01(0x3837, 0x4043, 0x10)));
        // VGN's Dragonfly 3 on the Compx layout is kysona's, never this driver's.
        assert!(!Yjx.matches(&test_device(0x391d, 0x101d, "", &[(1, 2), (0xff02, 2), (0xff04, 2)])));
    }

    #[test]
    fn a_refused_request_is_sent_again_in_its_short_form() {
        // scan-1129.test.js (NACODEX, issues #296 #298 #299)
        assert_eq!(trimmed(&REQUEST), [0x00, 0x55, 0x30, 0xa5, 0x0b, 0x2e, 0x01, 0x01, 0x01]);
        assert!(Yjx.matches(&test_device(0xa8a5, 0x2167, "", &[(0xff01, 0x10)])));
        assert_eq!(trimmed(&VGN_REQUEST), [0x00, 0x55, 0x30]);
        assert_eq!(trimmed(&[0, 0, 0]), [0, 0, 0]); // JS: nothing non-zero keeps it whole
        assert_eq!(trimmed(&[]), Vec::<u8>::new());
    }

    #[test]
    fn status_answers() {
        assert_eq!(parse_status(&[0xaa, 0xed, 0, 0, 0, 0, 0, 0, 2]), Some(true));
        assert_eq!(parse_status(&[0xaa, 0xed, 0, 0, 0, 0, 0, 0, 1]), Some(false));
        assert_eq!(parse_status(&[0xaa, 0xed]), None);
        assert_eq!(parse_status(&[0xaa, 0x30, 0, 0, 0, 0, 0, 0, 2]), None);
        assert_eq!(parse_status(&[0xaa, 0xed, 0, 0, 0, 0, 0, 0, 255]), None);
    }

    /// Plays the receiver at the exchange level, like the JS test's stub of `exchange.exchange`:
    /// records the command byte (`request[2]`), answers the status question per `online`
    /// (`None` = it times out), and the battery request per `battery`.
    struct Fake {
        online: Option<bool>,
        battery: fn(&[u8]) -> Res<Vec<u8>>,
        commands: Vec<u8>,
        requests: Vec<Vec<u8>>,
    }

    impl Fake {
        fn new(online: Option<bool>) -> Self {
            Fake { online, battery: |_| Ok(vec![0xaa, 0x30, 0, 0, 0, 0, 0, 0, 68, 0]), commands: Vec::new(), requests: Vec::new() }
        }
    }

    impl Link for Fake {
        fn exchange<T>(&mut self, request: &[u8], accept: fn(&[u8]) -> Option<T>) -> Res<T> {
            self.commands.push(request[2]);
            self.requests.push(request.to_vec());
            let frame = if request[2] == 0xed {
                match self.online {
                    None => return Err(TIMEOUT.into()),
                    Some(online) => vec![0xaa, 0xed, 0, 0, 0, 0, 0, 0, if online { 2 } else { 1 }],
                }
            } else {
                (self.battery)(request)?
            };
            accept(&frame).ok_or_else(|| TIMEOUT.to_string())
        }
    }

    #[test]
    fn g3_a_checks_online_status_before_accepting_a_receiver_battery_cached_while_off() {
        let device = {
            let mut d = test_device(0x3837, 0x9999, "G3 A", &[(0xff01, 0x10)]);
            d.channels[0].path = c"g3a".into();
            d
        };
        let mut fake = Fake::new(Some(false));
        assert_eq!(read(&mut fake, &device), Err("mouse is off".to_string()));
        assert_eq!(fake.commands, [0xed]);
        assert_eq!(fake.requests[0], STATUS_REQUEST);

        let mut fake = Fake::new(Some(true));
        assert_eq!(read(&mut fake, &device), Ok(Reading::new(68, false)));
        assert_eq!(fake.commands, [0xed, 0x30]);
        assert_eq!(fake.requests[1], REQUEST);

        let legacy = {
            let mut d = device.clone();
            d.vendor_id = 0xa8a5;
            d.product_id = 0x2255;
            d
        };
        let mut fake = Fake::new(None);
        assert_eq!(read(&mut fake, &legacy), Ok(Reading::new(68, false)));
        assert_eq!(fake.commands, [0xed, 0x30]);

        let receiver = {
            let mut d = legacy.clone();
            d.product = "Wireless Receiver".into();
            d
        };
        let mut fake = Fake::new(None);
        assert_eq!(read(&mut fake, &receiver), Ok(Reading::new(68, false)));
        assert_eq!(fake.commands, [0x30]);
    }

    // test/check-1209.test.js 'MCHOSE G3 V2 Pro 3837:4245 (#443): yjx gmouse read on FF01/0x0010'
    #[test]
    fn mchose_g3_v2_receiver_and_cable_are_read_like_a_g3_a() {
        // the reporter's channels
        let channels = [(0x0001, 0x06), (0x0001, 0x02), (0xff01, 0x10), (0x000c, 0x01), (0x0001, 0x80), (0xffa5, 0x88), (0xff05, 0x02), (0xff06, 0x02)];
        for pid in [0x4245, 0x418c] {
            let mut d = test_device(0x3837, pid, "YJX-CHIP MCHOSE G3 V2 Pro", &channels);
            d.manufacturer = "YJX-CHIP".into();
            assert_eq!(crate::drivers::detect(&d).map(|x| x.id()), Some("yjx"), "{pid:04x}");
            assert!(is_g3v2(&d) && !is_g3a(&d));
            // asked whether the mouse is online first, then the battery, as gmouse does
            let mut fake = Fake::new(Some(true));
            assert_eq!(read(&mut fake, &d), Ok(Reading::new(68, false)));
            assert_eq!(fake.commands, [0xed, 0x30]);
        }
        assert!(!is_g3v2(&test_device(0x3837, 0x4042, "", &[(0xff01, 0x10)])), "4042 stays the VGN path, no online check");
        let frame = |level: u8, charging: u8| pad(&[0xaa, 0x30, 0, 0, 0, 0, 0, 0, level, charging], 64);
        assert_eq!(parse_reply(&frame(80, 0)), Some(Reply::Level(Reading::new(80, false))));
        assert_eq!(parse_reply(&frame(89, 1)), Some(Reply::Level(Reading::new(89, true))));
    }

    /// A receiver whose collection has its own path, since the F0 form is remembered by path.
    fn receiver(vendor_id: u16, product_id: u16, path: &str) -> LogicalDevice {
        let mut d = test_device(vendor_id, product_id, "Wireless Receiver", &[(0xff01, 0x10)]);
        d.channels[0].path = CString::new(path).unwrap();
        d
    }

    #[test]
    fn a_write_windows_refuses_is_retried_as_f0_then_short() {
        // F0 refused too: the short form answers, and F0 is not remembered.
        let mut fake = Fake::new(None);
        fake.battery = |req| if req.len() > 9 { Err(ERR_WRITE.into()) } else { Ok(vec![0xaa, 0x30, 0, 0, 0, 0, 0, 0, 55, 1]) };
        let short = receiver(0xa8a5, 0x2167, "short");
        assert_eq!(read(&mut fake, &short), Ok(Reading::new(55, true)));
        assert_eq!(fake.requests, [REQUEST.to_vec(), F0_REQUEST.to_vec(), trimmed(&REQUEST)]);
        let mut fake = Fake::new(None);
        fake.battery = |req| if req.len() > 9 { Err(ERR_WRITE.into()) } else { Ok(vec![0xaa, 0x30, 0, 0, 0, 0, 0, 0, 55, 1]) };
        assert_eq!(read(&mut fake, &short), Ok(Reading::new(55, true)));
        assert_eq!(fake.requests.len(), 3, "the F0 form is not remembered when it was refused");

        // Refused every way: the write error is what's reported.
        let mut fake = Fake::new(None);
        fake.battery = |_| Err(ERR_WRITE.into());
        assert_eq!(read(&mut fake, &receiver(0xa8a5, 0x2167, "refused")), Err(ERR_WRITE.to_string()));
        assert_eq!(fake.requests.len(), 3);
    }

    #[test]
    fn nacodex_a_refused_unnumbered_request_is_sent_again_as_report_f0_30_01() {
        // check-1205.test.js (issue #299): NACODEX's own driver asks F0 30 01 in 64 bytes.
        assert_eq!(F0_REQUEST.len(), 64);
        assert_eq!(F0_REQUEST[..4], [0xf0, 0x30, 0x01, 0x00]);
        assert!(F0_REQUEST[3..].iter().all(|b| *b == 0));
        let refuse_unnumbered = |req: &[u8]| if req[0] != 0xf0 { Err(ERR_WRITE.into()) } else { Ok(vec![0xf0, 0x30, 0, 0, 0, 0, 0, 0, 57, 0]) };
        let nacodex = {
            let mut d = receiver(0xa8a5, 0x2167, "nx");
            d.product = "NACODEX 2.4G".into();
            d
        };
        let mut fake = Fake::new(None);
        fake.battery = refuse_unnumbered;
        assert_eq!(read(&mut fake, &nacodex), Ok(Reading::new(57, false)));
        assert_eq!(fake.requests, [REQUEST.to_vec(), F0_REQUEST.to_vec()]);
        let mut fake = Fake::new(None);
        fake.battery = refuse_unnumbered;
        assert_eq!(read(&mut fake, &nacodex), Ok(Reading::new(57, false)));
        assert_eq!(fake.requests, [F0_REQUEST.to_vec()], "the F0 form is remembered for that collection");
        assert_eq!(parse_reply(&[0xf0, 0x30, 0, 0, 0, 0, 0, 0, 90, 1]), level(90, true));
        assert_eq!(parse_reply(&[0xf0, 0xfa, 0, 0, 0, 0, 0, 0, 90, 1]), None);

        // F0 not refused but silent: still remembered (as the JS does), and the error passes on.
        let mut fake = Fake::new(None);
        fake.battery = |req| if req[0] != 0xf0 { Err(ERR_WRITE.into()) } else { Err(TIMEOUT.into()) };
        let silent = receiver(0xa8a5, 0x2167, "nx-silent");
        assert_eq!(read(&mut fake, &silent), Err("mouse is not answering".to_string()));
        assert_eq!(fake.requests.len(), 2);
        assert!(takes_f0(&CString::new("nx-silent").unwrap()));
    }

    #[test]
    fn vgn_mice_get_vgn_s_request_when_gmouse_s_gets_no_answer() {
        let mut fake = Fake::new(None);
        fake.battery = |req| if req[3] == 0xa5 { Err(TIMEOUT.into()) } else { Ok(vec![0xaa, 0x30, 0, 0, 0, 0, 0, 0, 81, 0]) };
        assert_eq!(read(&mut fake, &receiver(0x391d, 0x1a01, "vgn")), Ok(Reading::new(81, false)));
        assert_eq!(fake.requests, [REQUEST.to_vec(), VGN_REQUEST.to_vec()]);

        // Others don't, and silence means the mouse is not answering.
        let mut fake = Fake::new(None);
        fake.battery = |req| if req[3] == 0xa5 { Err(TIMEOUT.into()) } else { Ok(vec![0xaa, 0x30, 0, 0, 0, 0, 0, 0, 81, 0]) };
        assert_eq!(read(&mut fake, &receiver(0xa8a5, 0x2255, "a8a5")), Err("mouse is not answering".to_string()));
        assert_eq!(fake.requests.len(), 1);

        // A VGN mouse that answers neither form.
        let mut fake = Fake::new(None);
        fake.battery = |_| Err(TIMEOUT.into());
        assert_eq!(read(&mut fake, &receiver(0x391d, 0x1a01, "vgn")), Err("mouse is not answering".to_string()));
        assert_eq!(fake.requests.len(), 2);
    }

    #[test]
    fn an_offline_answer_or_a_failed_status_question() {
        let mut fake = Fake::new(None);
        fake.battery = |_| Ok(vec![0xaa, 0x30, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(read(&mut fake, &receiver(0xa8a5, 0x2255, "a8a5")), Err("mouse is off".to_string()));

        // The status question has no short-form retry: its refusal is the error.
        struct Refusing;
        impl Link for Refusing {
            fn exchange<T>(&mut self, _request: &[u8], _accept: fn(&[u8]) -> Option<T>) -> Res<T> {
                Err(ERR_WRITE.into())
            }
        }
        let g3a = test_device(0x3837, 0x9999, "G3 A", &[(0xff01, 0x10)]);
        assert_eq!(read(&mut Refusing, &g3a), Err(ERR_WRITE.to_string()));
    }
}
