//! More table entries: the mice added for 3.0, the port of src/main/hid/drivers/table-more.js
//! (upgrade-electron a0ac74d, 584ef59, 91ad1cf). Each one says where its bytes come from. None of them is confirmed on
//! hardware by us (unconfirmed.rs).

use super::devices2::{bytech_keyboard, sonix_info_steps};
use super::devices4::{atk_evision_power, atk_evision_start, finalmouse_report, g_wolves_new_step, g_wolves_old_step, pmo_reply};
use super::helpers::*;
use super::{re, Entry, Fields, Part, Partial, Rule, Step, Via};
use crate::drivers::zowie::percent_of;

/// JS `levelIn(level, null)`: a level whose charging state isn't known.
pub(super) fn level_only(level: u8) -> Option<Part> {
    (1..=100).contains(&level).then(|| Part::level(level))
}

/// JS `charging(reading)`: a level read on the cable is charging.
fn as_charging(part: Option<Part>) -> Option<Part> {
    match part {
        Some(Part::Fields(f)) if f.capacity.is_some_and(|c| c > 0) => Some(Fields { charging: Some(true), ..f }.into()),
        other => other,
    }
}

/// JS `onCable(step)`.
fn on_cable(step: Step) -> Step {
    let parse = step.parse;
    Step { parse: Box::new(move |f, p, r| as_charging(parse(f, p, r))), ..step }
}

/// JS `mouse(name, vendorId, productIds, channel, steps)`.
fn mouse(name: &str, vendor_id: u16, product_ids: &[u16], channel: Vec<Rule>, steps: Vec<Step>) -> Entry {
    Entry { channel: Some(channel), steps, ..Entry::new(name, "mouse", vendor_id, product_ids) }
}

/// JS `keyboard(name, vendorId, productIds, channel, steps)`.
fn keyboard(name: &str, vendor_id: u16, product_ids: &[u16], channel: Vec<Rule>, steps: Vec<Step>) -> Entry {
    Entry { kind: "keyboard", ..mouse(name, vendor_id, product_ids, channel, steps) }
}

/// JS `...cable(family)`: the entry of the mouse on its cable.
pub(super) fn cable(family: &str, entry: Entry) -> Entry {
    Entry { family: Some(family.into()), wired: true, ..entry }
}

/// JS `{ usagePage, usage }` as the only rule.
fn at(page: u16, usage: u16) -> Vec<Rule> {
    vec![Rule::page(page).usage(usage)]
}

/// Ninjutso Sora V2 and Sprime PM1 (NinjaForce; read on a Sora V2 by krisgfx9): feature report 5, 05 15 ..:
/// level at 9 (0 = 100), charging at 10, full at 11, 12 = online on a receiver, always 0 on a cable.
fn sora_v2(length: u8, wired: bool) -> Step {
    Step::feature(0x05, 32, move |f, _, _| {
        if f.len() < 13 || f[0] != 0x05 || f[1] != 0x15 || f[9] > 100 {
            return None;
        }
        if f[9..13] == [0; 4] {
            return None; // the question read back, or a sleeping mouse
        }
        if !wired && f[12] == 0 {
            return None;
        }
        Some(Part::new(if f[9] == 0 { 100 } else { f[9] }, f[10] != 0))
    })
    .with_request(pad(&[0x05, 0x15, 0x00, 0x00, 0x01, 0x00, 0x00, length], 32))
    .with_wait(60)
    .with_tries(4)
}

fn sora_v2_entry(name: &str, product_ids: &[u16], wired: bool) -> Entry {
    let title = if wired { format!("{name} (cable)") } else { name.to_string() };
    Entry {
        family: Some(name.into()),
        wired,
        fallback_steps: Some(vec![sora_v2(0x00, wired)]),
        ..mouse(&title, 0x1915, product_ids, at(0xffa0, 0x01), vec![sora_v2(0x04, wired)])
    }
}

/// Finalmouse Starlight X (XPANEL): the UltralightX's payloads with report 1 out and report 2 in.
fn slx() -> Step {
    Step::new(vec![0x01, 0x02, 0xe0, 0x00], |f, _, reading| finalmouse_report(f, reading, 0x02)).with_timeout(3000)
}

fn slx_entry(name: &str, product_ids: &[u16], wired: bool) -> Entry {
    Entry {
        family: Some("Finalmouse Starlight X".into()),
        wired,
        ..mouse(
            name,
            0x361d,
            product_ids,
            vec![Rule::page(0xff00).usage(0x01), Rule::page(0xff00)],
            vec![Step::no_reply(vec![0x01, 0x02, 0xb9, 0x00], 30), slx()],
        )
    }
}

/// Scyrox's 395a mice (S-center 2.0; ScyroxTray): 08 2E, the checksum at the end: level at 4, 5 = charging,
/// 6 = the mouse is connected, 62 = 0 when all is well. Pushes (0E, 20, 2A) are skipped.
fn scyrox() -> Step {
    let mut request = pad(&[0x08, 0x2e], 63);
    request.push(0x36);
    Step::new(request, |f, _, _| {
        if f.len() < 63 || f[0] != 0x08 || f[1] != 0x2e || f[62] != 0 {
            None
        } else if f[6] != 1 {
            (f[4] != 0).then_some(OFFLINE)
        } else {
            level_in(f[4], f[5] == 1)
        }
    })
}

/// AULA's mice (hub.aulacn.com, its HX SDK, 0B 81 = status): 17 charging, 18 level, 19 full.
fn aula_mice(name: &str, vendor_id: u16, product_ids: &[u16], wired: bool) -> Entry {
    let status = Step::new(pad(&[0x0b, 0x81], 8), |f, _, _| {
        if f.len() < 20 || f[0] != 0x0b || f[1] != 0x81 {
            None
        } else {
            level_in(f[18], f[17] == 1 && f[19] != 1)
        }
    });
    Entry { family: Some("AULA mice".into()), wired, ..mouse(name, vendor_id, product_ids, at(0xffa8, 0x02), vec![status]) }
}

/// G-Wolves models on the old protocol (mouse.fit env-models.json, IsNewProtocol 0): cable, receivers, name.
const G_WOLVES_OLD: [(u16, &[u16], &str); 16] = [
    (0x7904, &[0x7913], "HT-S2"),
    (0x7908, &[0x7917], "HT-S2 Pro"),
    (0x3708, &[0x3717], "Fenrir Max"),
    (0x5308, &[0x5317], "HTS Ultra"),
    (0x7704, &[0x7713], "HTR"),
    (0x7708, &[0x7717], "HTR Pro"),
    (0x5808, &[0x5817, 0x5807], "HSK Pro"),
    (0x5408, &[0x5417, 0x5407], "HTS Plus"),
    (0x5708, &[0x5717, 0x5707], "HTX"),
    (0x5908, &[0x5917, 0x5907], "HSK Plus"),
    (0x7204, &[0x7203], "HSK Lite"),
    (0x5804, &[0x5803], "HSK Pro ACE"),
    (0x5404, &[0x5403], "HTS Plus ACE"),
    (0x5704, &[0x5703], "HTX ACE"),
    (0x5904, &[0x5903], "HSK Plus ACE"),
    (0x001a, &[0x00aa], "HT-S ACE"),
];

fn g_wolves() -> impl Iterator<Item = Entry> {
    G_WOLVES_OLD.iter().flat_map(|&(cable_id, receivers, model)| {
        let page = || vec![Rule::page(0xffff)];
        [
            mouse(&format!("G-Wolves {model}"), 0x33e4, receivers, page(), vec![g_wolves_old_step(1)]),
            Entry { wired: true, ..mouse(&format!("G-Wolves {model} (cable)"), 0x33e4, &[cable_id], page(), vec![g_wolves_old_step(0)]) },
        ]
    })
}

/// Darmoshark's 8K generation: the receiver is asked straight (01), and 03 .. 00 is its answer for a sleeping
/// mouse.
fn darmoshark_v2() -> Step {
    Step::new(nordic_request(0x01, 0x1e), |f, p, r| {
        if f.len() >= 64 && f[0] == 0x01 && f[2] == 0x87 && f[3] == 0x03 && f[4] == 0 {
            Some(OFFLINE)
        } else {
            nordic_battery(f, p, r)
        }
    })
}

/// Waizowl TRIAINA 8K (owlnest.waizowl.com): the same frame with the level at 11 and 4 = awake.
fn triaina(kind: u8, last: u8) -> Step {
    Step::new(nordic_request(kind, last), |f, _, _| {
        if f.len() < 64 || (f[0] & 0x3f) != 0x01 || (f[3] != 1 && f[3] != 3) {
            None
        } else if f[4] != 1 {
            Some(OFFLINE)
        } else {
            level_only(f[11])
        }
    })
}

fn nordic() -> Vec<Rule> {
    at(0xff0a, 0x01)
}

/// HECATE G5M PRO Dual 8K (krisgfx9, on hardware): A1 02 .. holds 02 25 01 <level> 02 26 01 <state>; BC =
/// charging with no level given.
fn g5m_pro() -> Step {
    Step::new(pad(&[0xa0, 0x02], 64), |f, _, _| {
        if f.len() < 34 || f[0] != 0xa1 || f[1] != 0x02 || f[27] != 0x25 || f[31] != 0x26 {
            None
        } else if f[29] == 0xbc {
            Some(Part::empty())
        } else {
            level_in(f[29], (f[33] == 1 || f[33] == 3) && f[29] < 100)
        }
    })
}

/// Sony INZONE Mouse-A (HaloBattery; inzone-mac PROTOCOL.md): A0 03 = the link (DD off, CC there), A0 04 = four
/// steps, A0 09 = 1 while charging.
fn inzone_steps() -> Vec<Step> {
    let ask = |index: u8, parse: fn(u8) -> Option<Part>| {
        Step::new(pad(&[0x00, 0xa0, index], 65), move |f, _, _| {
            if f.len() < 5 || f[0] != 0xa0 || f[1] != index || f[3] == 0 {
                None
            } else {
                parse(f[4])
            }
        })
    };
    vec![
        ask(0x03, |v| match v {
            0xdd => Some(OFFLINE),
            0xcc => Some(Part::empty()),
            _ => None,
        })
        .with_timeout(600)
        .optional(),
        ask(0x04, |v| [15, 40, 65, 90].get(usize::from(v)).map(|&c| Part::level(c))),
        ask(0x09, |v| Some(Part::charging(v == 1))).optional(),
    ]
}

/// ROCCAT Kone Pro Air (OpenMouse, on hardware): 90 0A 04 .. <charging at 6> .. <level at 10>; 90 0A 03 =
/// asleep.
fn kone_pro() -> Step {
    Step::new(pad(&[0x00, 0x90, 0x0a], 65), |f, _, _| {
        if f.len() < 11 || f[0] != 0x90 || f[1] != 0x0a {
            return None;
        }
        match f[2] {
            0x03 => Some(OFFLINE),
            0x04 => level_in(f[10], f[6] == 1),
            _ => None,
        }
    })
}

/// AULA SC580SE (F's reader, on hardware): feature report 0C, level at 18, 19 = 1 charging, 2 full.
fn sc580se() -> Step {
    Step::feature(0x0c, 33, |f, _, _| {
        if f.len() < 22 || f[0] != 0x0c || f[2] != 0x20 || f[3] != 0 || f[6] == 0 || f[21] == 0 {
            None
        } else {
            level_in(f[18], f[19] == 1)
        }
    })
    .with_request(pad(&[0x0c, 0x01, 0x20, 0x00, 0x01], 33))
    .with_wait(40)
    .with_tries(3)
}

/// Pulsar ZywOo The Chosen X (bb.pulsar.gg): B4 = battery; A3 no mouse, A7 not ready, so it is asked again.
fn chosen_x() -> Step {
    Step::new(pad(&[0x00, 0xb4], 65), |f, _, _| match f.first() {
        Some(0xa3) => Some(OFFLINE),
        Some(0xb4) if f.len() >= 7 => level_in(f[1], f[6] == 1),
        _ => None,
    })
    .with_timeout(700)
}

/// Its collection has no usage. The JS rule says usage 0, which node-hid never gives, so the Electron app
/// doesn't find it.
fn chosen_x_channel() -> Vec<Rule> {
    vec![Rule::page(0x0001).no_usage()]
}

/// ZOWIE EC-CW (two projects, D0 0F 55 EC on hardware): <mV lo hi> <level> EC. Only A5 03 is ever sent: other
/// commands restart the receiver and unpair the mouse.
fn ec_cw(wired: bool) -> Step {
    Step::new(pad(&[0x00, 0xa5, 0x03], 65), move |f, _, _| {
        if f.len() < 4 || f[3] != 0xec {
            return None;
        }
        let mv = u32::from(u16::from_le_bytes([f[0], f[1]]));
        if mv == 0 {
            return Some(OFFLINE);
        }
        if !(2500..=4500).contains(&mv) || f[2] > 100 {
            return None;
        }
        let capacity = if f[2] == 0 { percent_of(mv) } else { f[2] };
        Some(Fields { capacity: Some(capacity), charging: wired.then_some(true), voltage_mv: Some(mv), ..Fields::default() }.into())
    })
}

/// JS `VENDOR_PAGES`: 00FF, then every page from FF00 up.
fn vendor_pages() -> Vec<Rule> {
    std::iter::once(0x00ff).chain(0xff00..=0xffff).map(Rule::page).collect()
}

/// Xiaomi Mi Mouse 4 Pro (krisgfx9, on hardware).
fn xiaomi() -> Step {
    Step::new(pad(&[0x00, 0x00, 0x16], 33), |f, _, _| {
        let o = if f.first() == Some(&0x16) {
            0
        } else if f.get(1) == Some(&0x16) {
            1
        } else {
            return None;
        };
        match f.get(o + 1..o + 4) {
            Some(&[0x02, 0x01, level]) => level_only(level),
            _ => None,
        }
    })
}

/// MCHOSE G3, the first one (an owner's capture and mchose_battery_tray): 09 0A 05 <level>, FF while
/// charging, about every 48 s; 09 0A 02 00 = asleep. There is nothing to ask.
fn mchose_g3() -> Step {
    Step::listen(|f, _, _| match f {
        [0x09, 0x0a, 0x02, 0, ..] => Some(OFFLINE),
        [0x09, 0x0a, 0x05, level, ..] => level_in(*level, false),
        _ => None,
    })
}

/// Rapoo's own web driver: the SE mice send report 8 with the level at 8.
fn rapoo_se() -> Step {
    Step::listen(|f, _, _| if f.len() < 19 || f[0] != 0x08 || f[18] & 0x80 == 0 { None } else { level_in(f[8], f[7] == 2) })
}

/// Rapoo's own web driver: the M510 Silent sends report BC with the level at 6.
fn rapoo_m510() -> Step {
    Step::listen(|f, _, _| {
        if f.len() < 7 || f[0] != 0xbc || f[1] == 0xff || (f[5] != 1 && f[5] != 2) {
            None
        } else {
            level_in(f[6], f[5] == 2)
        }
    })
}

fn rapoo_ultra_v2() -> Step {
    Step::new(pad(&[0x04, 0xb3, 0x00, 0xad, 0x06], 64), |f, _, _| {
        if f.len() < 10 || f[0] != 0x04 || f[3] != 0xad || f[7] != 0 {
            None
        } else {
            level_in(f[8], f[9] == 1)
        }
    })
}

/// VGN's "ry-mouse" mice on their cable (hub.vgnlab.com); their receivers are in gearhub.rs.
fn vgn_ry() -> Step {
    Step::feature(0x00, 65, |f, _, _| {
        if f.len() < 3 || (f[1] == 0x8a && f.get(8) == Some(&0x75)) {
            None
        } else {
            level_in(f[2], true)
        }
    })
    .with_request(pad(&[0x00, 0x8a, 0, 0, 0, 0, 0, 0, 0x75], 65))
    .with_wait(30)
    .with_tries(4)
}

/// Royal Kludge MG6 Pro (drive.rkgaming.com): mV at 4-5, level at 6-7, 10 = on the cable.
fn mg6() -> Step {
    Step::new(pad(&[0x00, 0x00, 0x01, 0x01, 0x02, 0x01], 65), |f, _, _| {
        if f.len() < 11 || (f[0] & 0x1f) != 1 || (f[1] & 0x0f) != 1 || f[2] != 2 || f[3] & 0x10 == 0 || f[7] != 0 {
            None
        } else {
            level_in(f[6], f[10] == 1)
        }
    })
}

/// IQUNIX Q101 (ez.iqunix.com): ATK's Holtek form: asked with a feature report, answered with an input
/// report. Only a receiver has the link byte.
fn q101(wired: bool) -> Step {
    Step::new(pad(&[0x00, 0x82], 9), move |f, _, _| {
        if f.len() < if wired { 9 } else { 10 } || f[0] != 0x82 {
            None
        } else if !wired && f[9] != 1 {
            Some(OFFLINE)
        } else {
            level_in(f[8] & 0x7f, f[8] >= 0x80)
        }
    })
    .with_via(Via::FeatureInput)
}

/// VAXEE's level (0B) in 5 % steps, on the cable always charging.
fn vaxee_level(wired: bool) -> Step {
    vaxee_step(0x0b, move |v| (1..=20).contains(&v).then(|| if wired { Part::new(v * 5, true) } else { Part::level(v * 5) }))
}

/// Up to six pages are asked twice each, and a whole read may take 12 s: a short wait for each.
const SONIX_WAIT_MS: u64 = 700;

/// AJAZZ's SONiX keyboards on their cable (ajazz.driveall.cn): the whole device info in one 48-byte packet, level
/// at 25, charging at 26 (MyFinder read the 8039 so); on 32-byte reports in two packets, as on the dongles.
fn sonix_cable() -> Step {
    Step::new(pad(&[0x00, 0xaa, 0x10, 0x30, 0, 0, 0, 0x01], 65), |f, _, _| {
        if f.len() < 27 || f[0] != 0x55 || f[1] != 0x10 || f[3] != 0 || f[4] != 0 {
            None
        } else {
            level_in(f[25], f[26] == 1 || f[26] == 2)
        }
    })
    .with_timeout(SONIX_WAIT_MS)
}

fn sonix_pages() -> Vec<Rule> {
    [0xff68, 0xff80, 0xff60, 0xff00, 0xff01, 0xff1b].into_iter().map(Rule::page).collect()
}

/// AJAZZ's mice on SONiX chips (the same driver): A0 = the mouse's info, 24 the mode, 25 the level, 26 charging.
/// It sends 55 FB 02 <charging> <level> by itself.
fn sonix_mouse(length: usize, data: u8, last: u8) -> Step {
    Step::new(pad(&[0x00, 0xaa, 0xa0, data, 0, 0, 0, last], length), |f, _, _| {
        if f.len() < 5 || f[0] != 0x55 {
            None
        } else if f[1] == 0xfb && f[2] == 0x02 {
            level_in(f[4], f[3] == 1)
        } else if f.len() < 27 || f[1] != 0xa0 {
            None
        } else {
            level_in(f[25], f[26] == 1)
        }
    })
    .with_timeout(SONIX_WAIT_MS)
}

fn sonix_mouse_entry(name: &str, product_ids: &[u16], wired: bool) -> Entry {
    Entry {
        family: Some("AJAZZ mouse (SONiX)".into()),
        wired,
        fallback_steps: Some(vec![sonix_mouse(33, 0x18, 0)]),
        fallback_on_refusal: true,
        ..mouse(name, 0x0c45, product_ids, sonix_pages(), vec![sonix_mouse(65, 0x38, 1)])
    }
}

/// ATK's "HFD" keyboards (ATK HUB): AA FD asks a receiver whether the keyboard is there.
fn hfd_link() -> Step {
    Step::new(pad(&[0x00, 0xaa, 0xfd], 33), |f, _, _| match f {
        [0xaa | 0x55, 0xfd, 1, ..] => Some(Part::empty()),
        [0xaa | 0x55, 0xfd, 2, ..] => Some(OFFLINE),
        _ => None,
    })
}

/// 02 96 24, the level of ATK's "HFD" keyboards.
fn hfd_level() -> Step {
    Step::new(pad(&[0x00, 0x02, 0x96, 0x24], 33), |f, _, _| match f {
        [0x02, 0x96, 0x24, level, charging, ..] => level_in(*level, *charging != 0),
        _ => None,
    })
}

/// VGN's mice on BY Tech's SDK (hub.vgnlab.com, vendor-bytech): the hello, then 08 02 = status, sums included.
/// 5 mode, 6 linked, 7 level with charging on top; bit 7 of byte 4 is an error, bit 4 of byte 3 another frame form.
fn bytech_mouse() -> Vec<Step> {
    vec![
        Step::new(vec![0x08, 0xfd, 0x00, 0xfa], |f, _, _| f.starts_with(&[0x08, 0xfd]).then(Part::empty)).with_timeout(400).optional(),
        Step::new(vec![0x08, 0x02, 0x00, 0x00, 0x00, 0xf5], |f, _, _| {
            if f.len() < 7 || f[0] != 0x08 || (f[1] != 0x29 && f[2] != 0) || f[3] & 0x10 != 0 {
                return None;
            }
            if f[1] == 0x29 && f[2] == 0x05 {
                return level_in(f[5] & 0x7f, f[5] >= 0x80);
            }
            if f[1] != 0x02 || f[4] & 0x80 != 0 || f.len() < 8 {
                return None;
            }
            if f[6] != 1 {
                return Some(OFFLINE);
            }
            level_in(f[7] & 0x7f, f[7] >= 0x80)
        }),
    ]
}

/// PMO's keyboards on their cable (krisgfx9, on a Wave 75): the dongle's frames, 64 bytes long. The charging byte
/// stayed 0 on a charging keyboard; on this cable it charges anyway.
fn pmo_cable() -> Vec<Step> {
    vec![
        Step::new(pad(&[0x00, 0xaa, 0x10, 0, 0, 0x38], 65), |f, _, _| pmo_reply(f, 0x10).then(Part::empty)),
        Step::new(pad(&[0x00, 0xaa, 0x30, 0, 0, 0x18], 65), |f, _, _| if pmo_reply(f, 0x30) { level_in(f[8], true) } else { None }),
        Step::no_reply(pad(&[0x00, 0xaa, 0x11, 0, 0, 0x38], 65), 30),
    ]
}

/// WOB Rainy75 V2 (three projects): BE BB 06 <level> <state> ED about every 5 seconds. They differ on state 1; 2 is
/// charging in all of them.
fn rainy_v2() -> Step {
    Step::listen(|f, _, _| match f {
        [0xbe, 0xbb, 0x06 | 0x00 | 0x0a | 0x0e, level, state, 0xed, ..] => level_in(*level, *state == 2),
        _ => None,
    })
    .with_timeout(6000)
}

/// Lofree Hyzen (Lofree's own web driver; f-hub and HaloBattery have the full frames): 01 starts, AA = is the
/// keyboard there, 1A = the level at 8, 02 ends, for a keyboard that is off too. No charging flag.
fn hyzen_steps(receiver: bool) -> Vec<Step> {
    let ask = |command: u8| pad(&[0x04, 0x00, 0x00, command], 32);
    let replies = |f: &[u8], command: u8| f.len() >= 9 && f[0] == 0x04 && f[3] == command;
    let mut steps = vec![Step::no_reply(ask(0x01), 30)];
    if receiver {
        steps.push(Step::new(ask(0xaa), move |f, _, _| {
            if !replies(f, 0xaa) {
                None
            } else {
                Some(if f[8] != 0 { Part::empty() } else { Fields::default().with_scratch("_off", 1).into() })
            }
        }));
    }
    let there = |reading: &Partial| reading.scratch_value("_off").is_none();
    let level = ask(0x1a);
    let level = move |reading: &Partial| there(reading).then(|| level.clone());
    steps.push(Step::skippable(level, move |f, _, _| {
        if !replies(f, 0x1a) {
            None
        } else if receiver {
            level_only(f[8])
        } else {
            level_in(f[8], true)
        }
    }));
    steps.push(Step::no_reply(ask(0x02), 30));
    if receiver {
        // off, said only once the conversation is ended
        steps.push(Step { off_if: Some("_off"), ..Step::skippable(|_| None, |_, _, _| None) });
    }
    steps
}

/// Attack Shark X3 Air and R1 PRO (the maker's web driver, "ch585"): report 3, <model> 40|41 <state> <level>, sent
/// by the mouse; 3 = charging. Nobody has shown yet that it comes without that page open.
fn ch585() -> Step {
    Step::listen(|f, _, _| match f {
        [0x03, 0x53 | 0x51, 0x40 | 0x41, state, level, ..] => level_in(*level, *state == 3),
        _ => None,
    })
}

/// AULA F68 on its cable (AULA's and MCHOSE's hubs send the same): 87 = read, level at 8, high nibble of 9 =
/// charging.
fn aula_f68() -> Step {
    Step::feature(0x06, 520, |f, _, _| if f.len() < 10 || f[0] != 0x06 { None } else { level_in(f[8], f[9] >> 4 == 1) })
        .with_request(pad(&[0x06, 0x87, 0x00, 0x00, 0x01, 0x00, 0x02], 520))
        .with_wait(50)
        .with_tries(4)
}

/// The keyboards on their cables and dongles, and the mice on newer chips (upgrade-electron 584ef59).
fn keyboards_and_new_chips() -> Vec<Entry> {
    let via = || at(0xff60, 0x61);
    let ff04 = || at(0xff04, 0x01);
    let ff1c = || at(0xff1c, 0x92);
    let mut v = vec![
        cable(
            "AULA keyboards (SONiX)",
            Entry {
                fallback_steps: Some(sonix_info_steps().into_iter().map(|step| step.with_timeout(SONIX_WAIT_MS)).collect()),
                fallback_on_refusal: true,
                many_models: true,
                ..keyboard(
                    "AJAZZ, AULA, Epomaker keyboards (SONiX) (cable)",
                    0x0c45,
                    &[
                        0x8009, 0x800a, 0x800d, 0x800f, 0x8029, 0x8033, 0x8039, 0x8043, 0x8044, 0x8045, 0x8046, 0x8049, 0x8050, 0x8051,
                        0x8052, 0x8053, 0x8054, 0x8070, 0x8099, 0x809b, 0x80a0, 0x80b0, 0x80b1, 0x80b2,
                    ],
                    sonix_pages(),
                    vec![sonix_cable()],
                )
            },
        ),
        sonix_mouse_entry("AJAZZ mouse (SONiX receiver)", &[0xfef8], false),
        sonix_mouse_entry("AJAZZ mouse (SONiX) (cable)", &[0xfb00, 0xfb01], true),
    ];
    // BY Tech keyboards read with the V98Pro V4's question (VGN HUB's and ATK HUB's lists).
    for (name, vendor_id, dongle, wired) in
        [("VGN V87Pro V2", 0x391d, 0x2a06, 0x2015), ("VGN V108Pro", 0x391d, 0x2a08, 0x2018), ("ATK V75X Ultra", 0x373b, 0x124b, 0x1247)]
    {
        v.push(keyboard(name, vendor_id, &[dongle], via(), vec![bytech_keyboard()]));
        v.push(cable(name, keyboard(&format!("{name} (cable)"), vendor_id, &[wired], via(), vec![bytech_keyboard()])));
    }
    for (name, receiver, wired) in [
        ("VGN Dragonfly F1 V2 SE+", 0x1a2e, 0x1033),
        ("VGN Dragonfly F1 V2 Pro+", 0x1a37, 0x103e),
        ("VGN Dragonfly 3 Plus", 0x1a4a, 0x1059),
        ("VGN Dragonfly M3 SE+", 0x1a44, 0x1053),
    ] {
        v.push(mouse(name, 0x391d, &[receiver], ff04(), bytech_mouse()));
        v.push(cable(name, mouse(&format!("{name} (cable)"), 0x391d, &[wired], ff04(), bytech_mouse())));
    }
    let x3_air = |name: &str, product_ids: &[u16]| Entry { channel: None, ..mouse(name, 0x1a86, product_ids, vec![], vec![ch585()]) };
    v.extend([
        cable(
            "ATK YOGO 75",
            keyboard(
                "ATK YOGO 75 (cable)",
                0x373b,
                &[0x119b, 0x119c],
                via(),
                vec![
                    Step::new(pad(&[0x00, 0xaa, 0x10, 0, 0, 0, 0x01], 33), atk_evision_start),
                    Step::new(pad(&[0x00, 0xaa, 0x30, 0, 0, 0, 0x02], 33), atk_evision_power),
                ],
            ),
        ),
        keyboard("ATK A87 PRO, A98, A98 Pro", 0x373b, &[0x111f, 0x114e, 0x1152], via(), vec![hfd_link(), hfd_level()]),
        cable(
            "ATK A87 PRO, A98, A98 Pro",
            keyboard("ATK A87 PRO, A98, A98 Pro (cable)", 0x373b, &[0x111e, 0x114d, 0x1151], via(), vec![hfd_level()]),
        ),
        cable(
            "PMO keyboard (2.4G receiver)",
            Entry { many_models: true, ..keyboard("PMO keyboard (cable)", 0x36b0, &[0x3009, 0x3004, 0x302b, 0x3012], via(), pmo_cable()) },
        ),
        keyboard("WOB Rainy75 V2", 0x36b0, &[0x3071], via(), vec![rainy_v2()]),
        cable("WOB Rainy75 V2", keyboard("WOB Rainy75 V2 (cable)", 0x36b0, &[0x3075], via(), vec![rainy_v2()])),
        keyboard("Lofree Hyzen", 0x388d, &[0x0025], ff1c(), hyzen_steps(true)),
        cable("Lofree Hyzen", keyboard("Lofree Hyzen (cable)", 0x388d, &[0x0024, 0x0029], ff1c(), hyzen_steps(false))),
        cable("AULA F68", keyboard("AULA F68 (cable)", 0x258a, &[0x019d], at(0xff00, 0x01), vec![aula_f68()])),
        x3_air("Attack Shark X3 Air, R1 PRO", &[0xfa60]),
        cable("Attack Shark X3 Air, R1 PRO", x3_air("Attack Shark X3 Air, R1 PRO (cable)", &[0xfab2, 0xfab1])),
    ]);
    v
}

pub(super) fn entries() -> Vec<Entry> {
    let ninjutso = |name: &str, product_ids: &[u16], family: &str| cable(family, mouse(name, 0x093a, product_ids, ninjutso_channels(), ninjutso_steps()));
    let e_s = || vec![Rule::page(0xff05), Rule::page(0xff00)];
    let odd: Vec<u16> = (0x03..=0x15).step_by(2).collect();
    let even: Vec<u16> = odd.iter().map(|id| id + 1).collect();
    let mut v = keyboards_and_new_chips();
    v.extend([
        sora_v2_entry("Ninjutso Sora V2", &[0xae1c, 0xae8c, 0xae8a], false),
        sora_v2_entry("Ninjutso Sora V2", &[0xae11, 0xae12, 0xae13, 0xae14, 0xae15, 0xae16], true),
        sora_v2_entry("Sprime PM1", &[0xac1c, 0xad8c], false),
        sora_v2_entry("Sprime PM1", &[0xac11, 0xac12, 0xac13], true),
        ninjutso("Ninjutso TEN (cable)", &[0xe020, 0xea01], "Ninjutso TEN"),
        ninjutso("Ninjutso Sora V3 (cable)", &[0xe021], "Ninjutso Sora V3"),
        slx_entry("Finalmouse Starlight X", &[0x0300, 0x0301], false),
        slx_entry("Finalmouse Starlight X (cable)", &[0x0310, 0x0311], true),
        Entry { family: Some("Scyrox".into()), ..mouse("Scyrox V12L, V12M, V6s, V8s, V10, LX", 0x395a, &even, at(0xff00, 0x02), vec![scyrox()]) },
        cable("Scyrox", mouse("Scyrox V12L, V12M, V6s, V8s, V10, LX (cable)", 0x395a, &odd, at(0xff00, 0x02), vec![scyrox()])),
        // Pulsar's eS dongle speaks VAXEE's frames (its vMouse page; HaloBattery #794 on a 5602).
        mouse(
            "Pulsar eS Xlite, eS X2",
            0x3710,
            &[0x5602],
            e_s(),
            vec![vaxee_level(false), vaxee_step(0x10, |v| Some(Part::charging(v == 1))).optional()],
        ),
        cable("Pulsar eS Xlite, eS X2", mouse("Pulsar eS Xlite, eS X2 (cable)", 0x3710, &[0x9604, 0x9605], e_s(), vec![vaxee_level(true)])),
        cable(
            "Pulsar Xlite V4, X3, Feinmann (Fusion2)",
            mouse(
                "Pulsar X2 V3 (cable)",
                0x3710,
                &[0x3402, 0x3406, 0x3404],
                vec![Rule::any().interface(3), Rule::page(0xffff).usage(0x01)],
                pulsar_fusion2_steps(),
            ),
        ),
        Entry {
            fallback_steps: Some(vec![chosen_x()]),
            ..mouse("Pulsar ZywOo The Chosen X", 0x3710, &[0x5405], chosen_x_channel(), vec![chosen_x()])
        },
        cable(
            "Pulsar ZywOo The Chosen X",
            Entry {
                fallback_steps: Some(vec![chosen_x()]),
                ..mouse("Pulsar ZywOo The Chosen X (cable)", 0x3710, &[0x7401, 0x7402], chosen_x_channel(), vec![chosen_x()])
            },
        ),
        // VAXEE's mice on their cable (mousepulse and OpenMouse read 1004 and 1010 there), and newer ids from
        // Pulsar's page.
        Entry {
            family: Some("VAXEE wireless".into()),
            ..mouse(
                "VAXEE wireless (8K)",
                0x3057,
                &[0x4000, 0x8000],
                vec![Rule::page(0xff05)],
                vec![vaxee_level(false), vaxee_step(0x10, |v| Some(Part::charging(v != 0))).optional()],
            )
        },
        cable(
            "VAXEE wireless",
            mouse(
                "VAXEE wireless (cable)",
                0x3057,
                &[
                    0x1003, 0x1004, 0x1005, 0x1006, 0x1007, 0x1008, 0x1009, 0x1010, 0x1011, 0x1012, 0x1013, 0x1014, 0x1015, 0x1016, 0x1017,
                ],
                vec![Rule::page(0xff05)],
                vec![vaxee_level(true)],
            ),
        ),
    ]);
    v.extend(g_wolves());
    v.extend([
        // Two sources saw the Fenrir answer two different frames, so the second is asked when the first gets no
        // answer.
        Entry {
            fallback_steps: Some(vec![g_wolves_new_step()]),
            ..mouse("G-Wolves Fenrir", 0x33e4, &[0x3517], vec![Rule::page(0xffff)], vec![g_wolves_old_step(1)])
        },
        cable(
            "G-Wolves Fenrir",
            Entry {
                fallback_steps: Some(vec![g_wolves_new_step()]),
                ..mouse("G-Wolves Fenrir (cable)", 0x33e4, &[0x3508], vec![Rule::page(0xffff)], vec![g_wolves_old_step(0)])
            },
        ),
        // Hitscan Hyperlight's 8K dongle takes G-Wolves' newer frame (89 % on hardware); its 1K receiver is in
        // kysona.rs.
        mouse(
            "Hitscan Hyperlight",
            0x3770,
            &[0x0300, 0x0136, 0x0194],
            vec![Rule::page(0xffff), Rule::page(0xff00)],
            vec![g_wolves_new_step()],
        ),
        // Darmoshark (darmoshark.cc product list; OpenMouse read 0801 and 0808).
        Entry {
            family: Some("Darmoshark".into()),
            fallback_steps: Some(vec![Step::new(nordic_request(0x41, 0xde), nordic_battery)]),
            ..mouse("Darmoshark 8K receiver", 0x1915, &[0x0801, 0x0805], nordic(), vec![darmoshark_v2()])
        },
        cable(
            "Darmoshark",
            mouse(
                "Darmoshark mice (cable)",
                0x1915,
                &[
                    0x0722, 0x072d, 0x0733, 0x0735, 0x0736, 0x0737, 0x0738, 0x073a, 0x073d, 0x073e, 0x073f, 0x0740, 0x0744, 0x0745, 0x0749,
                    0x0802, 0x0803, 0x0806, 0x0807, 0x0808, 0x0809, 0x080a, 0x0811, 0x0812, 0x0814, 0x0815, 0x0816, 0x0817, 0x0818, 0x0819,
                ],
                nordic(),
                vec![darmoshark_v2()],
            ),
        ),
        mouse("Waizowl TRIAINA 8K", 0x1915, &[0x3301], nordic(), vec![triaina(0x41, 0xde)]),
        cable(
            "Waizowl TRIAINA 8K",
            mouse("Waizowl TRIAINA 8K (cable)", 0x1915, &[0x3302], nordic(), vec![on_cable(triaina(0x01, 0x1e))]),
        ),
        mouse("Lemokey LM7 Air", 0x362d, &[0xd041], nordic(), vec![Step::new(nordic_request(0x01, 0x1e), nordic_battery)]),
        // Keychron's 4K mice (Keychron Launcher; krisgfx9 read d038): the same frame.
        mouse("Keychron 4K mouse", 0x3434, &[0xd038], nordic(), vec![Step::new(nordic_request(0x41, 0xde), nordic_battery)]),
        cable(
            "Keychron 4K mouse",
            mouse(
                "Keychron 4K mouse (cable)",
                0x3434,
                &[0xd03c, 0xd037, 0xd041, 0xd040, 0xd045, 0xd046, 0xd077, 0x2801], // d077 G3 Air, 2801 LM7 Air
                nordic(),
                vec![Step::new(nordic_request(0x01, 0x1e), nordic_battery)],
            ),
        ),
        aula_mice("AULA mice (AULA Receiver)", 0x38a6, &[0x28f9, 0x28fd, 0x28e9, 0x2ee4, 0x2ee8, 0x2f1a, 0x2f04], false),
        aula_mice("AULA V3 Ultra B", 0x384c, &[0x1258], false),
        aula_mice(
            "AULA mice (cable)",
            0x38a6,
            &[
                0x28f7, 0x28fb, 0x2f1e, 0x28ff, 0x28e7, 0x2ee0, 0x2ef4, 0x2ef6, 0x2efc, 0x2efe, 0x2ef2, 0x2eee, 0x28e8, 0x2f08, 0x2f20,
                0x2f0a, 0x2f0e, 0x2f14, 0x2f18, 0x2ef8, 0x2efa, 0x2f22, 0x2ee6, 0x2f0c, 0x2f10, 0x2ee2,
            ],
            true,
        ),
        aula_mice("AULA V3 Ultra B (cable)", 0x384c, &[0x2262], true),
        mouse("AULA SC580SE", 0x248d, &[0x5b5f], at(0xff00, 0x01), vec![sc580se()]),
        cable("AULA SC580SE", mouse("AULA SC580SE (cable)", 0x248d, &[0x5b5e], at(0xff00, 0x01), vec![sc580se()])),
        mouse("BenQ ZOWIE EC-CW", 0x04a5, &[0x8006], vendor_pages(), vec![ec_cw(false)]),
        cable("BenQ ZOWIE EC-CW", mouse("BenQ ZOWIE EC-CW (cable)", 0x04a5, &[0x8005], vendor_pages(), vec![ec_cw(true)])),
        mouse("HECATE G5M PRO Dual 8K", 0x35bb, &[0xd3f9], at(0xffa0, 0x02), vec![g5m_pro()]),
        cable("HECATE G5M PRO Dual 8K", mouse("HECATE G5M PRO Dual 8K (cable)", 0x35bb, &[0xd3f8], at(0xffa0, 0x02), vec![g5m_pro()])),
        mouse("Sony INZONE Mouse-A", 0x054c, &[0x0faf], at(0xff90, 0xff00), inzone_steps()),
        cable("Sony INZONE Mouse-A", mouse("Sony INZONE Mouse-A (cable)", 0x054c, &[0x0fae], at(0xff00, 0x01), inzone_steps())),
        mouse("ROCCAT Kone Pro Air", 0x1e7d, &[0x2c8e], vec![Rule::page(0xff00)], vec![kone_pro()]),
        cable("ROCCAT Kone Pro Air", mouse("ROCCAT Kone Pro Air (cable)", 0x1e7d, &[0x2c92], vec![Rule::page(0xff13)], vec![kone_pro()])),
        mouse("Xiaomi Mi Mouse 4 Pro", 0x2717, &[0x50fc], vec![Rule::page(0xff03)], vec![xiaomi()]),
        Entry {
            product: Some(re(r"(?i)^Wireless Mouse$")),
            ..mouse("MCHOSE G3", 0x258a, &[0x0138], at(0xff02, 0x02), vec![mchose_g3()])
        },
        mouse("Rapoo VT1 SE, VT7 SE", 0x24ae, &[0x1a11, 0x1a00], at(0xff00, 0x0f), vec![rapoo_se()]),
        cable(
            "Rapoo VT1 SE, VT7 SE",
            mouse("Rapoo VT1 SE, VT7 SE (cable)", 0x24ae, &[0x4a11, 0x4a00], at(0xff00, 0x0f), vec![rapoo_se()]),
        ),
        mouse("Rapoo M510 Silent", 0x24ae, &[0x18df], at(0xff00, 0x0e), vec![rapoo_m510()]),
        mouse("Rapoo VT2 ULTRA V2", 0x24ae, &[0x1472], at(0xff1c, 0x92), vec![rapoo_ultra_v2()]),
        cable("Rapoo VT2 ULTRA V2", mouse("Rapoo VT2 ULTRA V2 (cable)", 0x24ae, &[0x4672], at(0xff1c, 0x92), vec![rapoo_ultra_v2()])),
        mouse("VGN Dragonfly", 0x391d, &[0x1004, 0x1008, 0x1015, 0x1028, 0x102f, 0x1048], at(0xffff, 0x02), vec![vgn_ry()]),
        mouse("Royal Kludge MG6 Pro", 0x2e3c, &[0x00a6, 0x00e6], at(0xff00, 0x01), vec![mg6()]),
        cable("Royal Kludge MG6 Pro", mouse("Royal Kludge MG6 Pro (cable)", 0x2e3c, &[0x00a5, 0x00e5], at(0xfff2, 0x01), vec![mg6()])),
        mouse("IQUNIX Q101", 0x3869, &[0x7d68], at(0xff10, 0x01), vec![q101(false)]),
        cable("IQUNIX Q101", mouse("IQUNIX Q101 (cable)", 0x3869, &[0x6cbe], at(0xff10, 0x01), vec![q101(true)])),
    ]);
    v
}
