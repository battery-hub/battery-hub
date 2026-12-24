//! More table entries: the headsets, earbuds and microphones added for 3.0, and the Inphic mice: the port
//! of src/main/hid/drivers/table-audio.js (upgrade-electron 5bc36cd). Each one says where its bytes come
//! from. None of them is confirmed on hardware by us (unconfirmed.rs).

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};

use super::devices3::maono_battery;
use super::helpers::*;
use super::table_more::{cable, level_only};
use super::{re, Entry, Fields, Part, Partial, Rule, Step, Via};
use crate::drivers::exchange::from_voltage;

/// JS `headset(name, vendorId, productIds, channel, steps)`.
fn headset(name: &str, vendor_id: u16, product_ids: &[u16], channel: Vec<Rule>, steps: Vec<Step>) -> Entry {
    Entry { channel: Some(channel), steps, ..Entry::new(name, "headset", vendor_id, product_ids) }
}

/// JS `{ ...headset(..), kind: 'mouse' }`.
fn as_mouse(entry: Entry) -> Entry {
    Entry { kind: "mouse", ..entry }
}

/// JS `{ usagePage, usage }` as the only rule.
fn at(page: u16, usage: u16) -> Vec<Rule> {
    vec![Rule::page(page).usage(usage)]
}

/// JS `feature(reportId, length, parse)`: a feature report read once, straight away.
fn feature(report_id: u8, length: usize, parse: fn(&[u8]) -> Option<Part>) -> Step {
    Step::feature(report_id, length, move |f, _, _| parse(f)).with_wait(0).with_tries(1)
}

/// JS `{}` or OFFLINE.
fn linked(on: bool) -> Option<Part> {
    Some(if on { Part::empty() } else { OFFLINE })
}

/// Two earbuds or two transmitters: the lower of the ones that are there; off when none is.
fn lowest(levels: [u8; 2], charging: Option<bool>) -> Option<Part> {
    let there = levels.into_iter().filter(|v| (1..=100).contains(v)).min();
    Some(there.map_or(OFFLINE, |capacity| Fields { charging, ..Fields::level(capacity) }.into()))
}

/// The JBL models that have sent a level over 6, so theirs is a percentage (JS `sendsPercent`).
static SENDS_PERCENT: LazyLock<Mutex<HashSet<u16>>> = LazyLock::new(Default::default);

/// JBL "HIDV3" (Quantum 520 to 950; WDBM jbl.cpp from QuantumENGINE 2.9.4, jblq650d.py and
/// MyJBxHeadsetControl on a 650): feature report 88 asks for a key, input report 86 answers <key at 11>
/// <size at 13> <value at 15>.
fn jbl_ask(key: u8, parse: fn(u8, u16) -> Option<Part>) -> Step {
    Step::new(vec![0x88, 0x00, 0xdd, 0x01, 0x00, 0x01, 0x00, 0x02, 0x00, key, 0x00], move |f, id, _| {
        if f.len() < 16 || f[0] != 0x86 || f[2] != 0xdd || f[3] != 0x01 || f[10] & 0x80 != 0 || f[11] != key || f[12] != 0 || f[13] | f[14] == 0 {
            None
        } else {
            parse(f[15], id)
        }
    })
    .with_via(Via::FeatureInput)
}

/// Key 35 = the link (bit 7), asked first because the dongle answers the battery from memory while the headset
/// is off.
fn jbl_link() -> Step {
    jbl_ask(0x35, |v, _| linked(v & 0x80 != 0))
}

/// Key 0D = bit 7 charging, and the level: percent in JBL's own code, bars 0-6 in the 650 projects. So up to 6
/// it counts as bars, unless this model has already sent more than 6.
fn jbl_level() -> Step {
    jbl_ask(0x0d, |v, id| {
        let level = v & 0x7f;
        if level > 100 {
            return None;
        }
        let mut percent = SENDS_PERCENT.lock().unwrap_or_else(PoisonError::into_inner);
        if level > 6 {
            percent.insert(id);
        }
        let capacity = if percent.contains(&id) { level } else { ((f64::from(level) * 100.0 / 6.0).round() as u8).max(5) };
        level_in(capacity, v & 0x80 != 0)
    })
}

fn jbl(model: &str, receiver: u16, wired: u16) -> [Entry; 2] {
    let name = format!("JBL Quantum {model} Wireless");
    let page = || vec![Rule::page(0xff12)];
    [
        headset(&name, 0x0ecb, &[receiver], page(), vec![jbl_link(), jbl_level()]),
        cable(&name, headset(&format!("{name} (cable)"), 0x0ecb, &[wired], page(), vec![jbl_level()])),
    ]
}

/// The 810 / 910 reports (JBL's own HIDV1).
fn jbl_v1() -> Vec<Step> {
    vec![
        feature(0x68, 2, |f| if f.len() < 2 || f[0] != 0x68 { None } else { linked(f[1] == 1) }),
        feature(0x49, 2, |f| if f.len() < 2 || f[0] != 0x49 { None } else { level_only(f[1]) }),
    ]
}

const DOCKED: &str = "_docked";

/// Astro A50 Gen 3 (WDBM astro.cpp; 0015 on hardware): the Gen 4's link and battery questions, and when the
/// base refuses the battery one (status 1), 72 01 01: <02 04 at 15> then the level, bit 7 charging. 72 means
/// something else on a Gen 4, so it is only sent after that refusal. Some bases have no report id: the same
/// frames behind a 00 (`lead`).
fn astro3(lead: &'static [u8]) -> Vec<Step> {
    let ask = move |bytes: &[u8]| pad(&[lead, bytes].concat(), 64 + lead.len());
    let ours = |f: &[u8]| f.len() >= 4 && f[0] == 0x02;
    vec![
        Step::new(ask(&[0x02, 0x54]), move |f, _, _| {
            if !ours(f) || f[1] != 0x02 {
                None
            } else if f[3] & 0x03 == 0 {
                Some(OFFLINE)
            } else {
                Some(Fields::default().with_scratch(DOCKED, i64::from(f[3] & 0x01)).into())
            }
        }),
        Step::new(ask(&[0x02, 0x7c]), move |f, _, _| {
            if !ours(f) {
                None
            } else if f[1] == 0x01 {
                Some(Part::empty())
            } else if f[1] != 0x02 || f[3] & 0x7f <= 3 {
                None
            } else {
                level_in(f[3] & 0x7f, f[3] & 0x80 != 0)
            }
        }),
        Step::skippable(
            move |reading| reading.capacity.is_none_or(|c| c == 0).then(|| ask(&[0x02, 0x72, 0x01, 0x01])),
            move |f, _, reading| {
                if !ours(f) || f.len() < 18 || f[1] != 0x02 || (f[2] & 0x3f) < 16 || f[15] != 0x02 || f[16] != 0x04 {
                    return None;
                }
                let level = f[17] & 0x7f;
                let docked = reading.scratch_value(DOCKED).is_some_and(|v| v != 0);
                level_in(level, f[17] & 0x80 != 0 || (docked && level < 100))
            },
        ),
    ]
}

/// Poly BT700 (HeadsetControl plantronics_bt700.hpp, PR #650 on Windows 11 with a Voyager Focus 2): the
/// BT600's messages without its first step, each write 504 bytes long.
fn bt700_steps() -> Vec<Step> {
    let poly = |bytes: [u8; 7]| pad(&[&[0x07, 0x01, 0x01, 0x10], &bytes[..]].concat(), 504);
    vec![
        Step::no_reply(poly([0x07, 0x00, 0x00, 0x00, 0x01, 0x01, 0x02]), 150),
        Step::no_reply(poly([0x07, 0x20, 0x00, 0x00, 0x01, 0x01, 0x02]), 150),
        Step::new(poly([0x06, 0x20, 0x00, 0x00, 0x02, 0x0a, 0x1a]), |f, _, _| {
            if f.len() < 14 || f[1..4] != [0x01, 0x01, 0x10] || f[5] != 0x02 || f[8..11] != [0x03, 0x0a, 0x1a] || f[12] < 2 || f[11] >= f[12] {
                return None;
            }
            Some(Part::new((f64::from(f[11]) / f64::from(f[12] - 1) * 100.0).round() as u8, f[13] != 0))
        }),
    ]
}

/// EPOS H3PRO Hybrid (HeadsetControl epos_h3pro_hybrid.hpp, eposctl): the BTD 800's datagram, headset = target
/// 5 on the dongle and 1 on the cable. The level moves in steps of 20 %.
fn epos(target: u8, from: u8) -> Step {
    let head = [0x01, 0xeb, 0xfe, 0x01, 0x00, 0x04, 0x00, target, 0x00, 0x04, 0x00, epos_crc(&EPOS_BATTERY_BODY), 0x00];
    Step::new(pad(&[&head[..], &EPOS_BATTERY_BODY].concat(), 64), move |f, _, _| {
        if f.len() < 19 || f[0] != 0x01 || f[1] != 0xeb || f[2] != 0xfe {
            return None;
        }
        let length = usize::from(u16::from_le_bytes([f[9], f[10]]));
        if length < 4 || 13 + length > f.len() || f[13] != 0x12 || f[15] != 0x03 {
            return None;
        }
        if f[5] == 0x05 && f[6] == 0x30 {
            return Some(OFFLINE);
        }
        if length < 6 || f[7] != from || epos_crc(&f[13..13 + length]) != f[11] {
            return None;
        }
        level_only(f[17])
    })
}

/// Turtle Beach Kone XP Air and the ROCCAT it comes from (konexp PROTOCOL-XP-AIR.md, WDBM, on hardware):
/// feature report 6, <target> <command> 07; byte 3 = 08 ready, 00 busy.
fn xp_air(target: u8, command: u8, op: u8, parse: impl Fn(&[u8]) -> Option<Part> + Send + Sync + 'static) -> Step {
    Step::feature(0x06, 30, move |f, _, _| if f.len() < 14 || f[0] != 0x06 || f[2] != command || f[3] != 0x08 { None } else { parse(f) })
        .with_request(pad(&[0x06, target, command, op], 30))
        .with_wait(90)
        .with_tries(8)
}

fn xp_air_level(target: u8) -> Step {
    xp_air(target, 0x44, 0x07, move |f| if f[6] > 1 { None } else { level_in(f[7], target == 0 || f[6] == 0) })
}

/// The dongle answers nothing before the link check (04, 05).
fn xp_air_steps() -> Vec<Step> {
    vec![xp_air(0, 0x00, 0x04, |_| Some(Part::empty())), xp_air(0, 0x00, 0x05, |f| linked(f[13] == 1)), xp_air_level(1)]
}

/// ROCCAT Syn Max Air (WDBM roccat.cpp, on hardware): millivolts and a charging byte.
#[rustfmt::skip]
const SYN_CURVE: [(f64, f64); 20] = [
    (4080.0, 100.0), (4040.0, 97.0), (4000.0, 92.0), (3960.0, 86.0), (3920.0, 78.0), (3900.0, 74.0), (3880.0, 70.0), (3840.0, 66.0),
    (3820.0, 63.0), (3800.0, 60.0), (3780.0, 53.0), (3760.0, 45.0), (3740.0, 34.0), (3720.0, 26.0), (3700.0, 20.0), (3680.0, 15.0),
    (3660.0, 11.0), (3640.0, 7.0), (3600.0, 3.0), (3500.0, 0.0),
];

fn syn_max() -> Step {
    Step::new(pad(&[0x00, 0x8a, 0x07, 0x06, 0x01], 65), |f, _, _| {
        if f.len() < 11 || f[..4] != [0x8a, 0x83, 0x06, 0x02] {
            return None;
        }
        let mv = u32::from(u16::from_le_bytes([f[6], f[7]]));
        if !(2500..=4500).contains(&mv) {
            return None;
        }
        Some(Fields::new(from_voltage(f64::from(mv), &SYN_CURVE).max(1), f[10] == 1).with_voltage(mv).into())
    })
}

/// Sony PULSE Explore on the PlayStation Link adapter (WDBM playstation_link.cpp, against Sony's app): 82 =
/// linked, A0 = the name, B0 byte 55 = both earbuds, 0-15 each. The PULSE Elite shares the adapter and isn't
/// understood yet.
fn pulse_steps() -> Vec<Step> {
    vec![
        feature(0x82, 64, |f| if f.first() != Some(&0x82) { None } else { linked(f.get(1) != Some(&0)) }),
        feature(0xa0, 64, |f| {
            if f.first() != Some(&0xa0) {
                None
            } else if f[1..].starts_with(b"PULSE Explore") {
                Some(Part::empty())
            } else {
                Some(Part::fail("headset gives no battery level over this adapter yet"))
            }
        }),
        feature(0xb0, 64, |f| {
            let nibble = |n: u8| ((u16::from(n) * 100 + 7) / 15) as u8;
            if f.len() < 56 || f[0] != 0xb0 { None } else { lowest([nibble(f[55] & 0x0f), nibble(f[55] >> 4)], None) }
        }),
    ]
}

/// HATOR's headsets (hator.io, its headset page): CD out, CE back. The link answer has one byte more in some
/// firmware.
fn hator_steps() -> Vec<Step> {
    vec![
        Step::new(pad(&[0xcd, 0x07, 0xaa, 0x5a, 0xcc, 0x80, 0x51, 0x01, 0x02], 64), |f, _, _| {
            if f.len() < 11 || f[0] != 0xce || f[2] != 0xaa || f[3] != 0xcc {
                None
            } else if f[8] == 0x02 && f[9] <= 1 {
                linked(f[9] == 1)
            } else if f[1] == 0x09 && f[6] == 0 && f[9] == 0x02 && f[10] <= 1 {
                linked(f[10] == 1)
            } else {
                None
            }
        }),
        Step::new(pad(&[0xcd, 0xee, 0x80, 0x00, 0x06, 0x00, 0xff, 0x01, 0x02, 0xfe, 0x07, 0xaa], 64), |f, _, _| {
            if f.len() < 11 || f[0] != 0xce || f[1] != 0xea || f[6] != 0xff || f[9] != 0x07 {
                None
            } else {
                level_in(f[10] & 0x7f, f[10] & 0x80 != 0)
            }
        })
        .with_timeout(3000),
    ]
}

/// Akko Verge S9 Ultra (HaloBattery #505, its owner's captures): the last two bytes are a CRC over the frame.
fn verge(command: u8, crc: [u8; 2], parse: fn(&[u8]) -> Option<Part>) -> Step {
    let mut request = pad(&[0x02, command, 0x01], 62);
    request.extend(crc);
    Step::new(request, move |f, _, _| if f.len() < 5 || f[..3] != [0x02, command, 0x01] { None } else { parse(f) })
}

fn verge_steps() -> Vec<Step> {
    vec![
        verge(0x10, [0x4b, 0x43], |f| linked(f[4] == 1)),
        verge(0x12, [0x71, 0x12], |f| if f[3] != 0 { None } else { level_only(f[4]) }),
    ]
}

/// C-Media's 55 65 message under other names.
fn cmedia(last: u8, parse: fn(&[u8], u16, &Partial) -> Option<Part>) -> Step {
    Step::new(pad(&[0x55, 0x65, last], 64), parse)
}

/// IQUNIX: FE = not connected, FF = no answer yet.
fn iqunix(f: &[u8], product_id: u16, reading: &Partial) -> Option<Part> {
    match f {
        [0x55, 0x65, 0xfe, ..] => Some(OFFLINE),
        [_, _, level, ..] if *level > 100 => None,
        _ => mchose_status(f, product_id, reading),
    }
}

fn aula_a9(f: &[u8], product_id: u16, reading: &Partial) -> Option<Part> {
    match mchose_status(f, product_id, reading)? {
        Part::Fields(r) if f[3] == 4 => Some(Fields { charging: Some(true), ..r }.into()),
        other => Some(other),
    }
}

/// The Dark Project HS5 V2 echoes the 01 and puts the level after it (28 % on hardware).
fn dark_project(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    match f {
        [0x55, 0x65, 0x01, level, ..] => level_only(*level),
        _ => None,
    }
}

/// HECATE GX03 Ultra and GX05 Master earbuds (Octans, MyFinder): which buds are there, then a level for each.
fn buds_step() -> Step {
    Step::new(vec![0xd0, 0x35, 0xbb, 0x01, 0x00], |f, _, _| {
        if f.len() < 8 || f[..3] != [0xd0, 0x35, 0xbb] || f[3] < 4 {
            return None;
        }
        let buds = [if f[5] & 1 != 0 { f[6] } else { 0 }, if f[5] & 2 != 0 { f[7] } else { 0 }];
        lowest(buds.map(|b| b & 0x7f), Some(buds.iter().any(|b| b & 0x80 != 0)))
    })
}

/// Edifier Halo Space (a capture in Octans' tests): the level comes XORed with A5, the last byte is a sum.
fn halo_space() -> Step {
    Step::new(pad(&[0x2e, 0xaa, 0xec, 0xd0, 0x00, 0x00, 0x66], 64), |f, _, _| {
        if f.len() < 8 || f[..4] != [0x2f, 0xbb, 0xec, 0xd0] || f[1..7].iter().fold(0u8, |a, b| a.wrapping_add(*b)) != f[7] {
            None
        } else {
            level_only(f[6] ^ 0xa5)
        }
    })
}

/// iKF V11 Pro and relatives (iKF Hub's own code; 90 % on hardware in WDBM). A "taken" notice comes first.
fn ikf() -> Step {
    Step::new(pad(&[0x02, 0x55, 0x80, 0x00, 0x06, 0x00, 0xff, 0x01, 0x02, 0xfa, 0x0c, 0xaa], 64), |f, _, _| {
        if f.len() < 14 || f[0] != 0x03 || f[1] != 0x55 || f[2] & 0x80 == 0 || f[6] != 0xff || f[9] != 0x0c || f.get(9 + usize::from(f[8])) != Some(&0xaa) {
            None
        } else {
            level_only(f[10])
        }
    })
    .with_timeout(2500)
}

/// VGN Siren V2 (VGN's VHUB, through three projects): ten steps.
fn siren() -> Step {
    Step::new(pad(&[0x02, 0x0b, 0x01], 65), |f, _, _| {
        if f.len() < 5 || f.len() >= 64 || f[..3] != [0x02, 0x0b, 0x01] {
            return None;
        }
        match f[4] {
            0xff => level_only(10),
            step @ 0..=9 => level_only((step + 1) * 10),
            _ => None,
        }
    })
}

/// The Fractal Design Scape on its cable.
fn scape_cable() -> Step {
    Step::new(vec![0x02, 0xf1, 0x21], |f, _, _| {
        if f.len() < 24 || f[..4] != [0x02, 0xf1, 0x21, 0x00] { None } else { level_in(f[15], f[23] == 1) }
    })
}

// Wireless microphones. Two transmitters show as one card with the lower level. None of them says "charging".

/// Which transmitters are there at 7 and 8, their levels at 9 and 10.
fn lark_levels(f: &[u8]) -> Option<Part> {
    lowest([if f[7] != 0 { f[9] } else { 0 }, if f[8] != 0 { f[10] } else { 0 }], None)
}

fn lark_a1() -> Step {
    Step::feature(0x05, 64, |f, _, _| {
        if f.len() < 11 || f[0] != 0x05 || f[2..5] != [0xbb, 0xdd, 0x1f] { None } else { lark_levels(f) }
    })
    .with_request(pad(&[0x05, 0x03, 0xaa, 0xdd, 0x1f, 0x00, 0x00, 0xef], 64))
    .with_wait(30)
    .with_tries(5)
}

fn lark_m2() -> Step {
    Step::new(pad(&[0x55, 0xaa, 0xdd, 0x10, 0x40, 0x00, 0x00, 0x27], 64), |f, _, _| {
        if f.len() < 11 || f[..5] != [0x55, 0xbb, 0xdd, 0x10, 0x80] { None } else { lark_levels(f) }
    })
}

const FIRST: &str = "_first";

/// JS `bothTransmitters`: the first one's level is kept for the second step, which gives the lower one.
fn both_transmitters(request: fn(u8) -> Vec<u8>, level: fn(&[u8], u8) -> Option<u8>, a: u8, b: u8) -> Vec<Step> {
    vec![
        Step::new(request(a), move |f, _, _| Some(Fields::default().with_scratch(FIRST, i64::from(level(f, a)?)).into())),
        Step::new(request(b), move |f, _, reading| lowest([level(f, b)?, reading.scratch_value(FIRST).unwrap_or(0) as u8], None)),
    ]
}

/// RODE Wireless GO II (micdock PROTOCOL.md, open-rode): 0B and 0C = the two transmitters; status 41 ok, 4E
/// not linked.
fn rode_go() -> Vec<Step> {
    let level = |f: &[u8], which: u8| {
        if f.len() < 26 || f[0] != 0x0a || f[1] != which {
            return None;
        }
        match f[2] {
            0x41 => Some(f[25]),
            0x4e => Some(0),
            _ => None,
        }
    };
    both_transmitters(|which| pad(&[0x09, which, 0x01], 37), level, 0x0b, 0x0c)
}

/// RODE Wireless Micro (riteRoad): byte 3 = 0 when that transmitter isn't connected.
fn rode_micro() -> Vec<Step> {
    let level = |f: &[u8], which: u8| {
        if f.len() < 13 || f[0] != 0x02 || f[1] != 0x55 || f[12] != which {
            return None;
        }
        Some(if f[3] != 0 { f[10] } else { 0 })
    };
    both_transmitters(|which| pad(&[0x01, 0x55, which], 2017), level, 0x01, 0x02)
}

fn maono() -> Step {
    Step::new(pad(&[0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe], 64), maono_battery)
}

/// Inphic mice on the HS6219 receiver (inphic-mouse-linux-config, an X9 PRO): the receiver answers for the
/// mouse.
fn inphic() -> Step {
    Step::new(pad(&[0x0e, 0x20], 16), |f, _, _| {
        if f.len() < 10 || f[0] != 0x0e || f[1] != 0x20 {
            None
        } else if f[9] & 0x80 == 0 {
            Some(OFFLINE)
        } else {
            level_in(f[8] & 0x7f, f[8] & 0x80 != 0)
        }
    })
    .with_timeout(600)
}

/// A HECATE G2 or G4 MAX: the G5 Max's entry under its own family.
fn hecate_max(name: &str, family: &str, product_ids: &[u16], report: u8, wired: bool) -> Entry {
    Entry { family: Some(family.into()), wired, ..hecate(name, product_ids, report, "(?i)mi_03&col02", "(?i)mi_03&col03") }
}

pub(super) fn entries() -> Vec<Entry> {
    let gn = || at(0xff00, 0x01);
    let epos_page = || at(0xffff, 0x01);
    let ff90 = || at(0xff90, 0x01);
    let xp_page = || at(0xff03, 0xff00);
    let mut v: Vec<Entry> = [
        ("520", 0x218d, 0x218e),
        ("520X", 0x21a7, 0x21a9),
        ("650", 0x2125, 0x2126),
        ("650X", 0x213b, 0x213d),
        ("850", 0x219a, 0x219b),
        ("950", 0x2127, 0x2128),
        ("950X", 0x213e, 0x2140),
    ]
    .into_iter()
    .flat_map(|(model, receiver, wired)| jbl(model, receiver, wired))
    .collect();
    v.extend([
        // 610 and 910P were read by their owners, the 800 too.
        headset("JBL Quantum 610, 800, 910P Wireless", 0x0ecb, &[0x205c, 0x203e, 0x20a2], vec![Rule::page(0xff13), Rule::page(0xff00).usage(0x01)], jbl_v1()),
        headset("JBL Quantum 360 Wireless", 0x0ecb, &[0x2115], vec![Rule::page(0x0001).no_usage()], jbl_v1()),
        Entry {
            fallback_steps: Some(astro3(&[0x00])),
            fallback_on_refusal: true,
            ..headset(
                "Astro A50 Gen 3",
                0x9886,
                &[0x0015, 0x0014, 0x0018, 0x001d, 0x0026],
                vec![Rule::page(0xff32).usage(0x74), Rule::page(0xff32)],
                astro3(&[]),
            )
        },
        headset("Poly BT700 (Voyager headsets)", 0x047f, &[0x02e6], at(0xffa2, 0x03), bt700_steps()),
        headset("EPOS H3PRO Hybrid", 0x1395, &[0x0303], epos_page(), vec![epos(5, 4)]),
        cable("EPOS H3PRO Hybrid", headset("EPOS H3PRO Hybrid (cable)", 0x1395, &[0x0101], epos_page(), vec![epos(1, 0)])),
        // Jabra (jabridge, HARDWARE_TESTING.md): 245e, 2465 and 1142 were read on hardware; an Engage base is address 1.
        headset("Jabra Link 370", 0x0b0e, &[0x245e, 0x245d, 0x24ae], gn(), vec![jabra_step(0x04)]),
        headset("Jabra Evolve 75", 0x0b0e, &[0x2465, 0x2466, 0x2467, 0x246c, 0x246d, 0x246e], vec![Rule::page(0xff00)], vec![jabra_step(0x08)]),
        headset("Jabra Evolve 65", 0x0b0e, &[0x030b, 0x030c, 0x0311, 0x030d, 0x030e, 0x0310], vec![Rule::page(0xff00)], vec![jabra_step(0x08)]),
        headset(
            "Jabra Engage 75",
            0x0b0e,
            &[0x1142, 0x1110, 0x1112, 0x1113, 0x111d, 0x111e, 0x111f, 0x1120, 0x1140, 0x1141, 0x114a, 0x114b, 0x114c, 0x114d],
            gn(),
            vec![jabra_step(0x01)],
        ),
        headset(
            "Jabra Engage 65",
            0x0b0e,
            &[0x1118, 0x111a, 0x111b, 0x1121, 0x1122, 0x1123, 0x1124, 0x1146, 0x1147, 0x1148, 0x114e, 0x114f, 0x1150, 0x1151],
            gn(),
            vec![jabra_step(0x01)],
        ),
        headset("Jabra Engage 45 SE", 0x0b0e, &[0x1126], gn(), vec![jabra_step(0x01)]),
        as_mouse(headset("ROCCAT Kone XP Air", 0x1e7d, &[0x2cb6], xp_page(), xp_air_steps())),
        as_mouse(cable("ROCCAT Kone XP Air", headset("ROCCAT Kone XP Air (cable)", 0x1e7d, &[0x2cb2], xp_page(), vec![xp_air_level(0)]))),
        as_mouse(headset("Turtle Beach Kone XP Air", 0x10f5, &[0x5017], xp_page(), xp_air_steps())),
        headset("ROCCAT Syn Max Air", 0x1e7d, &[0x3a3f], gn(), vec![syn_max()]),
        headset("Sony PULSE Explore", 0x054c, &[0x0ecc], at(0xff01, 0x20), pulse_steps()),
        headset(
            "HATOR Hypergang 3 EVO, Hyperpunk 3 EVO, Phoenix 3",
            0x379a,
            &[0x6008, 0x6608, 0x6611, 0x6308, 0x6311],
            at(0xff05, 0x01),
            hator_steps(),
        ),
        headset("Akko Verge S9 Ultra", 0x36eb, &[0x1087], vec![Rule::any().interface(3)], verge_steps()),
        headset("ATK Neptune N9 V2", 0x373b, &[0x1262, 0x12d4, 0x12d6], ff90(), vec![cmedia(0x01, mchose_status)]),
        cable(
            "ATK Neptune N9 V2",
            headset("ATK Neptune N9 V2 (cable)", 0x373b, &[0x1261, 0x12d3, 0x12d5], ff90(), vec![cmedia(0x01, mchose_status)]),
        ),
        headset("IQUNIX ITX Pro", 0x3869, &[0x771a], ff90(), vec![cmedia(0x01, iqunix)]),
        cable("IQUNIX ITX Pro", headset("IQUNIX ITX Pro (cable)", 0x3869, &[0x60ea], ff90(), vec![cmedia(0x01, iqunix)])),
        // GamePower ULTIMA (#613): GamePower's own ULTIMA software v11 (C-Media XearONE, read 2026-12-24) writes 55 65 01
        // to the collection with report 55 and takes 55 65 <level> <state> back, 1A = no level. The dongle's only such
        // channel is FF02/2.
        headset("GamePower ULTIMA", 0x0600, &[0x036c], at(0xff02, 0x02), vec![cmedia(0x01, mchose_status)]),
        headset("AULA A9", 0x38a6, &[0x001d], ff90(), vec![cmedia(0x00, aula_a9)]),
        // Only by its name: other headsets on this Actions dongle id stay silent (issue #131).
        Entry {
            product: Some(re("(?i)DP-HS-1015")),
            ..headset("Dark Project HS5 V2", 0x10d6, &[0xb011], ff90(), vec![cmedia(0x01, dark_project)])
        },
        hecate_max("HECATE G2 MAX", "HECATE G2 MAX", &[0xa239], 0xd0, false),
        hecate_max("HECATE G2 MAX (cable)", "HECATE G2 MAX", &[0xa238], 0xe0, true),
        hecate_max("HECATE G4 MAX", "HECATE G4 MAX", &[0xa22d, 0xa22c], 0xd0, false),
        headset(
            "HECATE GX03 Ultra, GX05 Master",
            0x35bb,
            &[0xa217, 0xa221],
            vec![Rule::path("(?i)mi_04&col03"), Rule::page(0xff02).usage(0x02)],
            vec![buds_step()],
        ),
        headset("Edifier Halo Space", 0x2d99, &[0xe049], at(0xff14, 0x01), vec![halo_space()]),
        headset("iKF V11 Pro, V11 Turbo, Yingci Pro", 0x38b1, &[0x3411, 0x3418, 0x3419, 0x341a], gn(), vec![ikf()]),
        headset("VGN Siren V2", 0x391d, &[0x0003, 0x0006, 0x0010], at(0x008c, 0x01), vec![siren()]),
        cable("Fractal Design Scape", headset("Fractal Design Scape (cable)", 0x36bc, &[0x2001], gn(), vec![scape_cable()])),
        headset("Maono PD200W, DGM20W", 0x352f, &[0x040e, 0x041a], vec![Rule::page(0x000c).usage(0x01).interface(3)], vec![maono()]),
        cable(
            "Maono PD100W",
            headset("Maono PD100W (cable)", 0x352f, &[0x0417], vec![Rule::path("(?i)mi_03&col0[2-9]").interface(3)], vec![maono()]),
        ),
        headset("Hollyland Lark A1", 0x3547, &[0x0407], vec![Rule::path("(?i)col04")], vec![lark_a1()]),
        headset("Hollyland Lark M2", 0x3547, &[0x0007, 0x0008], ff90(), vec![lark_m2()]),
        Entry { steps: rode_go(), ..Entry::new("RODE Wireless GO II", "headset", 0x19f7, &[0x002a]) },
        headset("RODE Wireless Micro", 0x19f7, &[0x006a], vec![Rule::path("(?i)mi_00"), Rule::any().interface(0)], rode_micro()),
        as_mouse(headset("Inphic mice", 0x32c2, &[0x0027], at(0xff0f, 0x01), vec![inphic()])),
    ]);
    v
}
