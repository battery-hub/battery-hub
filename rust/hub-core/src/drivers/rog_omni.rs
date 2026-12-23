//! ASUS ROG OMNI RECEIVER (0b05:1ace), ported from src/main/hid/drivers/rog-omni.js: one 2.4 GHz
//! receiver a ROG mouse and a ROG keyboard can share (issues #86 and #424: an Azoth X and an Azoth
//! on it showed "not connected", because only the mouse was asked). G-Helper (seerge/g-helper:
//! PeripheralsProvider.cs, Keyboard/Models/Azoth.cs AzothOmni, AsusKeyboard.cs ReadBattery,
//! Mouse/AsusMouse.cs) asks each one through its own collection on interface 2 of the receiver,
//! all 64-byte reports:
//!
//! ```text
//! mi_02&col03  report 3, the mouse:     03 12 07  ->  03 12 07 .. .. <percent> .. .. .. .. <charging != 0>
//! mi_02&col02  report 2, the keyboard:  02 12 01  ->  02 12 01 .. .. .. <percent> .. .. <charging == 1>
//! ```
//!
//! A slot with nothing paired, or a device asleep, answers FF AA. Wireless Device Battery Monitor
//! (rog_omni.rs, its issue #428) reads both the same way and checked the levels against ASUS's own
//! software on a Harpe Ace Aim Lab Edition and an Azoth X. Armoury Crate itself is not read here.
//! The mouse is asked first (one card per receiver); the keyboard when no mouse answers with a
//! level. The SPEEDNOVA receiver (0b05:1ad0) takes the same two questions, the mouse's on ff01 and the
//! keyboard's on ff00: an Azoth 96 HE on it answered 02 12 01 .. 24 = 36 % and the mouse question FF AA
//! (HaloBattery #238; upgrade-electron ba2d6f5). Only these two read-only questions are sent. Not confirmed on hardware in Battery Hub yet.

use super::exchange::{exchange, pad};
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const ASUS: u16 = 0x0b05;
const OMNI: u16 = 0x1ace;
const SPEEDNOVA: u16 = 0x1ad0;
/// The ProArt KD300's shared receiver, the keyboard's question (ASUS Gear Link; upgrade-electron 45c0635).
/// Not confirmed.
const KD300: u16 = 0x1d54;
const RECEIVERS: [u16; 3] = [OMNI, SPEEDNOVA, KD300];

/// One device slot on the receiver: the collection Windows names for it, and its request.
struct Slot {
    /// rog-omni.js `path` (`/mi_02&col03/i`), lowercase.
    path: &'static str,
    /// Its usage page on the other receivers.
    page: u16,
    request: [u8; 3],
    parse: fn(&[u8]) -> Option<Answer>,
}

const MOUSE: Slot = Slot { path: "mi_02&col03", page: 0xff01, request: [0x03, 0x12, 0x07], parse: parse_mouse };
const KEYBOARD: Slot = Slot { path: "mi_02&col02", page: 0xff00, request: [0x02, 0x12, 0x01], parse: parse_keyboard };

/// A slot's answer: a level, or FF AA (nothing paired there, or asleep).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Level(Reading),
    Asleep,
}

/// Report 3, the mouse. Replies keep their report id at byte 0.
pub fn parse_mouse(f: &[u8]) -> Option<Answer> {
    if f.len() < 3 || f[0] != 0x03 {
        return None;
    }
    if f[1] == 0xff && f[2] == 0xaa {
        return Some(Answer::Asleep);
    }
    if f.len() < 11 || f[1] != 0x12 || f[2] != 0x07 {
        return None;
    }
    let charging = f[10] != 0;
    if f[5] > 100 || f[5] == 0 {
        return Some(Answer::Asleep);
    }
    Some(Answer::Level(Reading::new(f[5], charging)))
}

/// Report 2, the keyboard.
pub fn parse_keyboard(f: &[u8]) -> Option<Answer> {
    if f.len() < 3 || f[0] != 0x02 {
        return None;
    }
    if f[1] == 0xff && f[2] == 0xaa {
        return Some(Answer::Asleep);
    }
    if f.len() < 10 || f[1] != 0x12 || f[2] != 0x01 {
        return None;
    }
    if !(1..=100).contains(&f[6]) {
        return Some(Answer::Asleep);
    }
    Some(Answer::Level(Reading::new(f[6], f[9] == 1)))
}

fn vendor_channels(d: &LogicalDevice) -> impl Iterator<Item = &Channel> {
    d.channels.iter().filter(|c| c.usage_page >= 0xff00)
}

/// The collection for a slot: the one Windows names mi_02&colNN; failing that (a path without
/// it), every vendor collection, since Windows refuses a report id a collection doesn't have.
fn candidates<'a>(d: &'a LogicalDevice, slot: &Slot) -> Vec<&'a Channel> {
    let is_slot = |c: &&Channel| {
        if d.product_id != OMNI {
            c.usage_page == slot.page
        } else {
            c.path_str().to_ascii_lowercase().contains(slot.path)
        }
    };
    let named: Vec<&Channel> = vendor_channels(d).filter(is_slot).collect();
    if named.is_empty() {
        vendor_channels(d).collect()
    } else {
        named
    }
}

pub struct RogOmni;

impl Driver for RogOmni {
    fn id(&self) -> &'static str {
        "rog-omni"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == ASUS && RECEIVERS.contains(&d.product_id) && vendor_channels(d).next().is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_with(d, |channel, slot| exchange(hid, channel, &pad(&slot.request, 64), slot.parse, 1000))
    }
}

/// rog-omni.js `ask`: each candidate collection in turn until one answers; the last error if none.
fn ask(d: &LogicalDevice, slot: &Slot, send: &mut impl FnMut(&Channel, &Slot) -> Res<Answer>) -> Res<Answer> {
    let mut last_error = None;
    for channel in candidates(d, slot) {
        match send(channel, slot) {
            Ok(answer) => return Ok(answer),
            Err(e) => last_error = Some(e),
        }
    }
    Err(last_error.unwrap_or_else(|| "no command channel".to_string()))
}

/// rog-omni.js `readBattery`: the mouse, then the keyboard. FF AA from both slots: nothing awake on
/// the receiver, which the card shows as turned off. `send(channel, slot)` is one exchange.
fn read_with(d: &LogicalDevice, mut send: impl FnMut(&Channel, &Slot) -> Res<Answer>) -> Res<Reading> {
    let mut answered = false;
    for slot in [&MOUSE, &KEYBOARD] {
        // a slot that doesn't answer: try the other
        if let Ok(answer) = ask(d, slot, &mut send) {
            answered = true;
            if let Answer::Level(reading) = answer {
                return Ok(reading);
            }
        }
    }
    Err(if answered { "device is off" } else { "receiver is not answering" }.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cable::family_of;
    use crate::device::test_device;
    use std::ffi::CString;

    fn level(capacity: u8, charging: bool) -> Option<Answer> {
        Some(Answer::Level(Reading::new(capacity, charging)))
    }

    fn device(paths: &[(&str, u16)]) -> LogicalDevice {
        let mut d = test_device(ASUS, OMNI, "", &paths.iter().map(|&(_, page)| (page, 1)).collect::<Vec<_>>());
        for (c, &(path, _)) in d.channels.iter_mut().zip(paths) {
            c.path = CString::new(path).unwrap();
        }
        d
    }

    // test/protocols.test.js 'ASUS ROG OMNI receiver reads the mouse (report 3) and the keyboard (report 2), as G-Helper does'
    #[test]
    fn reads_the_mouse_and_the_keyboard_as_g_helper_does() {
        assert_eq!(parse_mouse(&[0x03, 0xff, 0xaa, 0, 0, 0, 0, 0, 0, 0, 0]), Some(Answer::Asleep));
        assert_eq!(parse_mouse(&[0x03, 0x12, 0x07, 0, 0, 40, 0, 0, 0, 0, 0]), level(40, false));
        assert_eq!(parse_mouse(&[0x03, 0x12, 0x07, 0, 0, 77, 0, 0, 0, 0, 1]), level(77, true));
        assert_eq!(parse_mouse(&[0x02, 0x12, 0x01, 0, 0, 0, 96, 0, 0, 0]), None);
        assert_eq!(parse_keyboard(&[0x02, 0x12, 0x01, 0, 0, 0, 96, 0, 0, 0]), level(96, false));
        assert_eq!(parse_keyboard(&[0x02, 0x12, 0x01, 0, 0, 0, 51, 0, 0, 1]), level(51, true));
        assert_eq!(parse_keyboard(&[0x02, 0x12, 0x01, 0, 0, 0, 0, 0, 0, 0]), Some(Answer::Asleep));
        assert!(RogOmni.matches(&device(&[(r"\\?\hid#vid_0b05&pid_1ace&mi_02&col02#x", 0xff02)])));
        assert!(!RogOmni.matches(&device(&[(r"\\?\hid#vid_0b05&pid_1ace&mi_00#x", 0x0001)])));
        let family = family_of(0x0b05, 0x1ace, "", Some("rog-omni")).unwrap();
        assert_eq!((family.key.as_str(), family.cable), ("family:ASUS ROG OMNI receiver", Some(false)));
    }

    #[test]
    fn edge_cases_of_the_replies() {
        // 0 % is no level, also while charging; above 100 is asleep
        assert_eq!(parse_mouse(&[0x03, 0x12, 0x07, 0, 0, 0, 0, 0, 0, 0, 1]), Some(Answer::Asleep));
        assert_eq!(parse_mouse(&[0x03, 0x12, 0x07, 0, 0, 101, 0, 0, 0, 0, 0]), Some(Answer::Asleep));
        assert_eq!(parse_mouse(&[0x03, 0x12, 0x07, 0, 0, 40, 0, 0, 0, 0]), None); // too short
        assert_eq!(parse_keyboard(&[0x02, 0xff, 0xaa]), Some(Answer::Asleep));
        assert_eq!(parse_keyboard(&[0x02, 0x12, 0x01, 0, 0, 0, 101, 0, 0, 0]), Some(Answer::Asleep));
        assert_eq!(parse_keyboard(&[0x03, 0x12, 0x07, 0, 0, 40, 0, 0, 0, 0, 0]), None);
        assert_eq!(parse_keyboard(&[0x02, 0x12]), None);
        assert!(!RogOmni.matches(&test_device(ASUS, 0x1acf, "", &[(0xff02, 1)])));
    }

    /// The paths each request went to, and the result.
    fn read_fake(d: &LogicalDevice, answer: impl Fn(&str, &[u8; 3]) -> Res<Vec<u8>>) -> (Res<Reading>, Vec<String>) {
        let mut asked = Vec::new();
        let result = read_with(d, |channel, slot| {
            let path = channel.path_str();
            asked.push(format!("{path} {:02x}", slot.request[0]));
            answer(&path, &slot.request).and_then(|f| (slot.parse)(&f).ok_or_else(|| "timeout waiting for battery response".to_string()))
        });
        (result, asked)
    }

    fn receiver() -> LogicalDevice {
        device(&[("mi_00", 0x0001), ("x&mi_02&col02", 0xff02), ("x&mi_02&col03", 0xff03), ("x&mi_02&col04", 0xff04)])
    }

    // test/states-1223-brands.test.js 'ROG SPEEDNOVA receiver 1ad0: a keyboard on it is read, a card saved by the table too'
    #[test]
    fn the_speednova_receiver_reads_a_keyboard_as_well_as_a_mouse() {
        let speednova = test_device(ASUS, SPEEDNOVA, "", &[(0xff01, 1), (0xff00, 1)]);
        assert_eq!(crate::drivers::detect(&speednova).map(|d| d.id()), Some("rog-omni"));
        let family = family_of(ASUS, SPEEDNOVA, "", Some("rog-omni")).unwrap();
        assert_eq!(family.key, "family:ASUS ROG Harpe II Ace");
        let read = |mouse: &[u8], keyboard: &[u8]| {
            read_fake(&speednova, |path, _| Ok(pad(if path == "p0" { mouse } else { keyboard }, 64)))
        };
        let azoth = [0x02, 0x12, 0x01, 0, 0, 0, 0x24, 0x02, 0x01, 0, 0x14, 0x24];
        let (result, asked) = read(&[0x03, 0xff, 0xaa], &azoth);
        assert_eq!(result, Ok(Reading::new(36, false)));
        assert_eq!(asked, ["p0 03", "p1 02"]);
        let harpe = [0x03, 0x12, 0x07, 0, 0, 0x35, 0x02, 0x14, 0xfd, 0x0e, 0];
        assert_eq!(read(&harpe, &[0x02, 0xff, 0xaa]).0, Ok(Reading::new(53, false)));
        assert_eq!(read(&[0x03, 0xff, 0xaa], &[0x02, 0xff, 0xaa]).0, Err("device is off".into()));
    }

    #[test]
    fn the_mouse_is_asked_first_on_its_own_collection() {
        let (result, asked) = read_fake(&receiver(), |_, _| Ok(vec![0x03, 0x12, 0x07, 0, 0, 40, 0, 0, 0, 0, 0]));
        assert_eq!(result, Ok(Reading::new(40, false)));
        assert_eq!(asked, ["x&mi_02&col03 03"]);
    }

    #[test]
    fn the_keyboard_when_the_mouse_slot_is_asleep() {
        let (result, asked) = read_fake(&receiver(), |_, request| {
            Ok(if request[0] == 0x03 { vec![0x03, 0xff, 0xaa] } else { vec![0x02, 0x12, 0x01, 0, 0, 0, 96, 0, 0, 0] })
        });
        assert_eq!(result, Ok(Reading::new(96, false)));
        assert_eq!(asked, ["x&mi_02&col03 03", "x&mi_02&col02 02"]);
    }

    #[test]
    fn both_asleep_is_off_and_silence_is_not_answering() {
        let (result, _) = read_fake(&receiver(), |_, request| Ok(vec![request[0], 0xff, 0xaa]));
        assert_eq!(result, Err("device is off".into()));
        let (result, asked) = read_fake(&receiver(), |_, _| Err("timeout waiting for battery response".into()));
        assert_eq!(result, Err("receiver is not answering".into()));
        assert_eq!(asked.len(), 2);
        // a mouse that answers asleep and a keyboard that doesn't answer: something is there, off
        let (result, _) = read_fake(&receiver(), |_, request| {
            if request[0] == 0x03 {
                Ok(vec![0x03, 0xff, 0xaa])
            } else {
                Err("timeout waiting for battery response".into())
            }
        });
        assert_eq!(result, Err("device is off".into()));
    }

    #[test]
    fn without_named_paths_every_vendor_collection_is_tried() {
        let d = device(&[("a", 0x0001), ("b", 0xff02), ("c", 0xff03)]);
        let (result, asked) = read_fake(&d, |path, request| {
            if path == "c" && request[0] == 0x03 {
                Ok(vec![0x03, 0x12, 0x07, 0, 0, 55, 0, 0, 0, 0, 0])
            } else {
                Err("Cannot write to hid device".into())
            }
        });
        assert_eq!(result, Ok(Reading::new(55, false)));
        assert_eq!(asked, ["b 03", "c 03"]);
        assert_eq!(candidates(&d, &KEYBOARD).len(), 2);
    }
}
