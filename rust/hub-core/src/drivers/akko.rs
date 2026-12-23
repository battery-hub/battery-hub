//! Akko 8K receivers, Telink mice and Wobkey keyboards (38ee:0024, 38ee:000f; issues #226, #9) and
//! other mice on the same platform with the 0xFF1C/0x0092 collection (Telink 320f:226f in issue
//! #193 sends the same frames), ported from src/main/hid/drivers/akko.js. Read from Akko's own web
//! driver (driver.akkogear.com), which asks every 5 seconds:
//!
//! ```text
//! output report 4: 04 00 00 1A 06 00 00 00 ...  (64 bytes)
//! input report 4:  04 .. .. 1A .. .. .. .. <percent> <charging>
//! ```
//!
//! A level of 0 over the receiver means the mouse is off. Any device with that collection is
//! claimed, whatever its vendor; CHERRY's EVision dongles that speak 0xAA/0x9A on it are taken
//! earlier by cherry.rs.

use super::exchange::{exchange, sleep_ms};
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

/// Eight bytes: hidapi pads a write to the report's real length, and one longer than it fails.
pub const REQUEST: [u8; 8] = [0x04, 0x00, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00];
/// Wobkey's driver for the Telink mice on the same collection (issues #11, #65, #134, #193) fills
/// in bytes 1-2 as the 16-bit sum of the command bytes; Akko's leaves them 0. Telink firmware may
/// want it.
pub const REQUEST_SUMMED: [u8; 8] = [0x04, 0x20, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00];
/// The form a Telink 320f:226f receiver answered while another program polled it in #193's scan:
/// length 2, the sum filled in (04 1C 00 1A 02 -> 04 1c 00 1a 02 00 00 00 5d, level 93). For
/// Telink's own 320f receivers, tried after the two above (issue #11). Byte 7 of a reply is the
/// EVision status: FF or FE means this form was refused (as in cherry.rs and the HUAWEI entry), so
/// the next form is tried. (upgrade-electron c6788cd)
pub const REQUEST_SHORT: [u8; 8] = [0x04, 0x1c, 0x00, 0x1a, 0x02, 0x00, 0x00, 0x00];
const TELINK: u16 = 0x320f;
const CHERRY: u16 = 0x046a;
/// CHERRY MX 3.0S Wireless (046a:00ea dongle, 00e3 cable) asks the same register with 03 .. 55
/// and the sum filled in (HaloBattery cherry.py, from B1Chat/BatteryWatch, on the dongle).
pub const REQUEST_CHERRY: [u8; 8] = [0x04, 0x72, 0x00, 0x1a, 0x03, 0x00, 0x00, 0x55];
/// Lenovo Legion M410 (17ef:6198 receiver, 6197 cable): the same register with other lengths
/// (HaloBattery lenovo_m410.json, 83 % on hardware; upgrade-electron 45c0635).
const LENOVO: u16 = 0x17ef;
const LENOVO_M410: [u16; 2] = [0x6198, 0x6197];
const LENOVO_RECEIVER: [u8; 8] = [0x04, 0x32, 0x00, 0x1a, 0x18, 0x00, 0x00, 0x00];
const LENOVO_CABLE: [u8; 8] = [0x04, 0x52, 0x00, 0x1a, 0x38, 0x00, 0x00, 0x00];
const TIMEOUT_MS: u64 = 2000;
/// A keyboard read asks up to this many times in one burst (see `is_keyboard`).
pub const BURST: usize = 12;
/// How long each try of a burst waits for the answer.
const BURST_STEP_MS: u64 = 150;
/// The wait before the second burst: the silent stretch of the keyboard's cycle.
const GAP_MS: u64 = 2600;

/// Read by the table instead: Rapoo's VT2 ULTRA V2 and Lofree's Hyzen have their own commands on this collection.
const NOT_AKKO: [u16; 2] = [0x24ae, 0x388d];
/// Havit MS966WB (320f:2261, cable 222e): the summed form with 02 at byte 32, on the full 64-byte report
/// (havit-ms966wb-battery-monitor); FE or FF at byte 3 or 7 of the answer = asleep. (upgrade-electron 584ef59)
const HAVIT: [u16; 2] = [0x2261, 0x222e];
pub const REQUEST_HAVIT: [u8; 64] = {
    let mut r = [0u8; 64];
    (r[0], r[1], r[3], r[4], r[32]) = (0x04, 0x20, 0x1a, 0x06, 0x02);
    r
};

pub struct Akko;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff1c && c.usage == 0x92)
}

/// A battery answer: a level, the mouse is off, or this form of the request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Level(Reading),
    /// A level of 0: the receiver has no mouse.
    Offline,
    /// EVision status FF or FE at byte 7: the device doesn't take this form (issue #11).
    Refused,
}

/// Input report 4 with command 0x1A: `[7]` status (FF/FE refused), `[8]` percent, `[9]` 1 while
/// charging. `None` for any other frame, and for a byte 8 above 100, which isn't a level (keep
/// waiting).
pub fn parse_reply(f: &[u8]) -> Option<Reply> {
    if f.len() < 10 || f[0] != 0x04 || f[3] != 0x1a {
        return None;
    }
    if f[7] == 0xff || f[7] == 0xfe {
        return Some(Reply::Refused);
    }
    if f[8] > 100 {
        return None;
    }
    if f[8] == 0 {
        return Some(Reply::Offline);
    }
    Some(Reply::Level(Reading::new(f[8], f[9] == 1)))
}

/// akko.js `parseHavit`.
fn parse_havit(f: &[u8]) -> Option<Reply> {
    if f.len() >= 10 && f[0] == 0x04 && [f[3], f[7]].iter().any(|&b| b == 0xfe || b == 0xff) {
        return Some(Reply::Offline);
    }
    parse_reply(f)
}

/// The parser of the answer to `request`.
pub(super) fn parser(request: &[u8]) -> fn(&[u8]) -> Option<Reply> {
    if request == REQUEST_HAVIT {
        parse_havit
    } else {
        parse_reply
    }
}

/// akko.js `isKeyboard` (`/keyboard|kbd/i` on the product): keyboards on this collection, e.g. the
/// Wobkey Rainy75 on its 320f:5088 dongle ("Wireless Gaming Keyboard", issues #65, #363, #407). It
/// answers the plain request with the frame below, values tracking its battery, but only in narrow
/// windows: an owner timed them on real hardware with the keyboard idle (#407): each window is
/// ~0.2 s wide, they come ~1.2 s apart, about 3 in a row, then ~2.7 s of silence (a ~5.2 s cycle).
/// One request per read misses ~90 % of the time, and a 60 s poll can stay locked on the silent
/// part forever. So a keyboard read asks in short bursts: up to 12 times ~150 ms apart (covers one
/// 1.2 s period), and if all miss, waits out the silent stretch and tries one more burst (two
/// bursts cover a whole cycle). It stops at the first answer. Only the plain request (the summed
/// variant isn't needed), and its silence says "keyboard", not "mouse".
pub fn is_keyboard(d: &LogicalDevice) -> bool {
    let p = d.product.to_lowercase();
    p.contains("keyboard") || p.contains("kbd")
}

fn is_timeout(e: &str) -> bool {
    e.starts_with("timeout")
}

/// The forms a mouse is asked with, in turn: CHERRY's own and the summed one for its vendor id;
/// the Lenovo M410's two lengths; Akko's, the summed one and the short one for Telink's 320f receivers; Akko's and the summed one
/// for everyone else.
fn forms(d: &LogicalDevice) -> &'static [&'static [u8; 8]] {
    if d.vendor_id == CHERRY {
        &[&REQUEST_CHERRY, &REQUEST_SUMMED]
    } else if d.vendor_id == LENOVO && LENOVO_M410.contains(&d.product_id) {
        &[&LENOVO_RECEIVER, &LENOVO_CABLE]
    } else if d.vendor_id == TELINK {
        &[&REQUEST, &REQUEST_SUMMED, &REQUEST_SHORT]
    } else {
        &[&REQUEST, &REQUEST_SUMMED]
    }
}

impl Driver for Akko {
    fn id(&self) -> &'static str {
        "akko"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        !NOT_AKKO.contains(&d.vendor_id) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let ch = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
        read_with(d, GAP_MS, |request, timeout_ms| exchange(hid, ch, request, parser(request), timeout_ms))
    }
}

/// akko.js `keyboardBursts`: two bursts of `BURST` times `request`, `gap_ms` apart, stopping at the
/// first answer. Only a timeout moves on to the next try; any other error ends the read.
fn keyboard_bursts(gap_ms: u64, request: &[u8], ask: &mut impl FnMut(&[u8], u64) -> Res<Reply>) -> Res<Reply> {
    for round in 0..2 {
        if round > 0 {
            sleep_ms(gap_ms);
        }
        for _ in 0..BURST {
            match ask(request, BURST_STEP_MS) {
                Err(e) if is_timeout(&e) => {}
                Ok(Reply::Refused) => {}
                other => return other,
            }
        }
    }
    Err(super::exchange::TIMEOUT.to_string())
}

/// akko.js `mouseRead`: each form in turn until one gives a level. A timeout or a refusal moves on.
/// A 0 ("off") ends it, as before, except on Telink's 320f receivers, where the next form may still
/// give the level (issue #11). Any other error ends the read as it is.
fn mouse_read(d: &LogicalDevice, ask: &mut impl FnMut(&[u8], u64) -> Res<Reply>) -> Res<Reply> {
    let mut off = false;
    if d.vendor_id == TELINK && HAVIT.contains(&d.product_id) {
        match ask(&REQUEST_HAVIT, TIMEOUT_MS) {
            Err(e) if is_timeout(&e) => {}
            Err(e) => return Err(e),
            Ok(Reply::Level(r)) => return Ok(Reply::Level(r)),
            Ok(_) => off = true, // another maker's mouse on this receiver may still answer the forms below (issue #11)
        }
    }
    for request in forms(d) {
        match ask(*request, TIMEOUT_MS) {
            Err(e) if is_timeout(&e) => {}
            Err(e) => return Err(e),
            Ok(Reply::Level(r)) => return Ok(Reply::Level(r)),
            Ok(Reply::Offline) => {
                off = true;
                if d.vendor_id != TELINK {
                    break;
                }
            }
            Ok(Reply::Refused) => {}
        }
    }
    if off {
        Ok(Reply::Offline)
    } else {
        Err(super::exchange::TIMEOUT.to_string())
    }
}

/// A keyboard asks in bursts (`keyboard_bursts`); a mouse asks each of its forms (`mouse_read`).
/// `ask(request, timeout_ms)` is one exchange; `gap_ms` the wait between bursts.
pub(super) fn read_with(d: &LogicalDevice, gap_ms: u64, mut ask: impl FnMut(&[u8], u64) -> Res<Reply>) -> Res<Reading> {
    let kind = if is_keyboard(d) { "keyboard" } else { "mouse" };
    // CHERRY's keyboards (MX-LP 2.1 01b7 / 01b2, PIXIU 75 01e4) take only CHERRY's own form (krisgfx9, on hardware)
    let bursts = if d.vendor_id == CHERRY { &REQUEST_CHERRY } else { &REQUEST };
    let reply = if kind == "keyboard" { keyboard_bursts(gap_ms, bursts, &mut ask) } else { mouse_read(d, &mut ask) };
    match reply {
        Ok(Reply::Level(r)) => Ok(r),
        Ok(Reply::Offline) => Err(format!("{kind} is off")),
        Ok(Reply::Refused) => Err(format!("{kind} is not answering")),
        Err(e) if is_timeout(&e) => Err(format!("{kind} is not answering")),
        Err(e) => Err(e),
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

    /// `detected` for JS test devices whose channels carry interface numbers.
    fn detected_on(vendor_id: u16, product_id: u16, channels: &[(u16, u16, i32)]) -> Option<&'static str> {
        let pairs: Vec<(u16, u16)> = channels.iter().map(|&(page, usage, _)| (page, usage)).collect();
        let mut d = test_device(vendor_id, product_id, "", &pairs);
        for (c, &(_, _, interface)) in d.channels.iter_mut().zip(channels) {
            c.interface = interface;
        }
        detect(&d).map(|x| x.id())
    }

    fn level(capacity: u8, charging: bool) -> Option<Reply> {
        Some(Reply::Level(Reading::new(capacity, charging)))
    }

    // test/protocols.test.js on upgrade-electron.
    /// akko.js with exchange() replaced (test/check-1203): `answer(request)` gives a frame, or
    /// silence; the requests sent are kept. The gap between keyboard bursts is 0 (`timing.gapMs = 0`).
    fn read_fake(d: &LogicalDevice, mut answer: impl FnMut(&[u8]) -> Option<Vec<u8>>) -> (Res<Reading>, Vec<Vec<u8>>) {
        let mut sent = Vec::new();
        let result = read_with(d, 0, |request, _timeout_ms| {
            sent.push(request.to_vec());
            answer(request).and_then(|f| parser(request)(&f)).ok_or_else(|| "timeout waiting for battery response".to_string())
        });
        (result, sent)
    }

    fn rainy() -> LogicalDevice {
        test_device(0x320f, 0x5088, "Wireless Gaming Keyboard", &[(0xff1c, 0x92)])
    }

    // test/check-1203 'Rainy75 (#65, #363, #407): a silent keyboard is "keyboard is not answering" after two bursts of the plain request'
    #[test]
    fn rainy75_silent_is_keyboard_not_answering_after_two_bursts() {
        let (result, sent) = read_fake(&rainy(), |_| None);
        assert_eq!(result, Err("keyboard is not answering".into()));
        assert_eq!(sent.len(), 2 * BURST, "two bursts of 12, then give up until the next poll");
        for r in &sent {
            assert_eq!(r[..5], [0x04, 0x00, 0x00, 0x1a, 0x06]);
        }
    }

    // test/check-1203 'Rainy75 (#407): the burst stops at the first answer (the owner's 86 % frame, 5th try of the 2nd burst)'
    #[test]
    fn rainy75_burst_stops_at_the_first_answer() {
        let frame = vec![0x04, 0x00, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00, 0x56, 0x00];
        let mut n = 0;
        let (result, sent) = read_fake(&rainy(), |_| {
            n += 1;
            Some(if n == 17 { frame.clone() } else { Vec::new() })
        });
        assert_eq!(result, Ok(Reading::new(86, false)));
        assert_eq!(sent.len(), 17);
    }

    #[test]
    fn a_keyboard_burst_ends_on_another_error() {
        let mut sent = 0;
        let result = read_with(&rainy(), 0, |_, timeout_ms| {
            sent += 1;
            assert_eq!(timeout_ms, BURST_STEP_MS);
            Err("Cannot write to hid device".to_string())
        });
        assert_eq!((result, sent), (Err("Cannot write to hid device".into()), 1));
    }

    // test/check-1203 'Rainy75: the frame an owner captured while typing is read (65 %)'
    #[test]
    fn rainy75_frame_captured_while_typing_is_read() {
        let frame = vec![0x04, 0x00, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00, 0x41, 0x00];
        assert_eq!(read_fake(&rainy(), |_| Some(frame.clone())).0, Ok(Reading::new(65, false)));
    }

    // test/check-1203 'Telink mice on the same collection still try the summed request and say "mouse"'
    #[test]
    fn telink_mice_still_try_the_summed_request() {
        let mouse = test_device(0x320f, 0x226f, "Telink 2.4G Wireless Receiver", &[(0xff1c, 0x92)]);
        let (result, sent) = read_fake(&mouse, |_| None);
        assert_eq!(result, Err("mouse is not answering".into()));
        assert_eq!(sent.len(), 3, "then 04 1C 00 1A 02 (issue #11)");
        assert_eq!(sent[1][..5], [0x04, 0x20, 0x00, 0x1a, 0x06]);
        assert_eq!(sent[2][..5], [0x04, 0x1c, 0x00, 0x1a, 0x02]);
        let off = vec![0x04, 0x00, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(read_fake(&rainy(), |_| Some(off.clone())).0, Err("keyboard is off".into()));
        assert!(is_keyboard(&test_device(1, 2, "USB KBD", &[])));
    }

    #[test]
    fn receivers_with_the_ff1c_collection_ask_with_report_4_command_1a() {
        assert_eq!(detected(0x38ee, 0x0024, &[(1, 2), (0xff1c, 0x92), (0xff01, 1)]), Some("akko"));
        assert_eq!(REQUEST[..6], [0x04, 0x00, 0x00, 0x1a, 0x06, 0x00]);
        assert_eq!(REQUEST.len(), 8);
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0x5d, 0]), level(93, false));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 60, 1]), level(60, true));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0, 0]), Some(Reply::Offline));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1b, 0x02, 0, 0, 0, 50, 0]), None);
    }

    // test/more-drivers.test.js 'Telink 320f mice: a refused or "off" answer tries the next form, up
    // to 04 1C 00 1A 02 (issue #11)' (upgrade-electron c6788cd)
    #[test]
    fn telink_320f_mice_a_refused_or_off_answer_tries_the_next_form() {
        assert_eq!(REQUEST_SHORT[..5], [0x04, 0x1c, 0x00, 0x1a, 0x02]);
        assert_eq!(parse_reply(&[0x04, 0x00, 0x00, 0x1a, 0x06, 0, 0, 0xff, 0x00, 0x00]), Some(Reply::Refused));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0x5d, 0x00]), level(93, false));
        let telink = |req: &[u8]| {
            Some(match req[1] {
                0x1c => vec![0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0x5d, 0],
                0x00 => vec![0x04, 0x00, 0x00, 0x1a, 0x06, 0, 0, 0xff, 0, 0],
                _ => vec![0x04, 0x20, 0x00, 0x1a, 0x06, 0, 0, 0, 0, 0],
            })
        };
        let mouse = |vendor_id| test_device(vendor_id, 0x2261, "Wireless Gaming Mouse", &[(0xff1c, 0x92)]);
        let (result, sent) = read_fake(&mouse(0x320f), telink);
        assert_eq!(result, Ok(Reading::new(93, false)));
        assert_eq!(sent.len(), 4, "the 2261 is asked the Havit MS966WB form first");
        // Akko's own receivers: a 0 still ends it
        let (result, sent) = read_fake(&mouse(0x38ee), |_| Some(vec![0x04, 0x00, 0x00, 0x1a, 0x06, 0, 0, 0, 0, 0]));
        assert_eq!(result, Err("mouse is off".into()));
        assert_eq!(sent.len(), 1);
        // a refused first form on another vendor moves on to the summed one
        let (result, sent) = read_fake(&mouse(0x38ee), telink);
        assert_eq!(result, Err("mouse is off".into()));
        assert_eq!(sent.len(), 2);
    }

    // test/keyboards-2026-11-27.test.js on upgrade-electron.
    #[test]
    fn the_cherry_request() {
        assert_eq!(REQUEST_CHERRY[..8], [0x04, 0x72, 0x00, 0x1a, 0x03, 0x00, 0x00, 0x55]);
        assert_eq!(REQUEST_CHERRY[1], 0x1a + 0x03 + 0x55);
        assert_eq!(detected_on(0x046a, 0x00ea, &[(0xff1c, 0x92, 0)]), Some("akko"));
    }

    // test/more-drivers.test.js on upgrade-electron (the akko line of the Darmoshark test).
    #[test]
    fn telink_mice_get_a_summed_retry() {
        assert_eq!(REQUEST_SUMMED[..5], [0x04, 0x20, 0x00, 0x1a, 0x06]);
    }

    // test/review-fixes.test.js (F7) on upgrade-electron.
    #[test]
    fn an_out_of_range_byte_is_not_a_level() {
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0xc8, 0]), None);
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0, 0]), Some(Reply::Offline));
    }

    // test/webdrivers-2026-11-27.test.js on upgrade-electron: Akko's own receivers stay here.
    #[test]
    fn akko_receivers_stay_on_akko_next_to_a_gearhub_collection() {
        assert_eq!(detected_on(0x38ee, 0x0024, &[(0xff1c, 0x92, 1), (0xffff, 0x02, 2)]), Some("akko"));
    }

    #[test]
    fn requests_and_edge_cases() {
        // the summed and CHERRY requests carry the sum of bytes 3.. at bytes 1-2; Akko's doesn't
        for r in [REQUEST_SUMMED, REQUEST_CHERRY] {
            let sum: u16 = r[3..].iter().map(|&b| b as u16).sum();
            assert_eq!(r[1..3], sum.to_le_bytes());
        }
        assert_eq!(REQUEST[1..3], [0, 0]);
        assert_eq!(forms(&test_device(0x046a, 0x00ea, "", &[(0xff1c, 0x92)])), [&REQUEST_CHERRY, &REQUEST_SUMMED]);
        assert_eq!(forms(&test_device(0x38ee, 0x0024, "", &[(0xff1c, 0x92)])), [&REQUEST, &REQUEST_SUMMED]);
        assert_eq!(parse_reply(&[0x04, 0x00, 0x00, 0x1a, 0x06, 0, 0, 0xfe, 50, 0]), Some(Reply::Refused));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 100, 2]), level(100, false));
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 101, 0]), None);
        assert_eq!(parse_reply(&[0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 50]), None); // too short
        assert_eq!(parse_reply(&[]), None);
        assert!(is_timeout("timeout waiting for battery response"));
        assert!(!is_timeout("Cannot write to hid device"));
        // any vendor with the collection; nothing without it
        assert!(Akko.matches(&test_device(0x320f, 0x226f, "", &[(0xff1c, 0x92)])));
        assert!(!Akko.matches(&test_device(0x38ee, 0x0024, "", &[(0xff1c, 0x93), (0xff1d, 0x92)])));
    }
}
