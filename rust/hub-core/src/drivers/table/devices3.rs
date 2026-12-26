//! table.js `DEVICES`, the run from the HECATE G5 Max entries to the Lenovo Wireless VoIP Headset
//! (upgrade-electron lines 1092-1397), in table.js order.

use super::helpers::*;
use super::devices4::{m690_step, redragon_power};
use super::{re, Entry, Fields, Part, Partial, Rule, Step, Via};

/// Asks a HyperX Cloud Core dongle if the headset is on: byte 11 of the answer is 1 on, 3 off (FF 0C 05
/// .. 03 0E on 0951:170B). Optional, as some dongles only hand back FF 01 00 here.
fn hyperx_core_link() -> Step {
    avnera_step(
        &[0xff, 0x07, 0x00, 0xfd, 0x04, 0x00, 0x00, 0x02, 0x82, 0x03, 0x05, 0x29, 0x0f, 0x00, 0x00, 0x03, 0x68, 0x10],
        |f, _, _| {
            if f.len() < 13 || f[0] != 0xff || f[1] != 0x0c || f[2] != 0x05 {
                return None;
            }
            match f[11] {
                1 => Some(Part::empty()),
                3 => Some(OFFLINE),
                _ => None,
            }
        },
        20,
        10,
    )
    .optional()
}

/// NGENUITY's own curves for the Cloud Stinger Core, in 10 % steps: on battery, and while charging.
const STINGER_CORE_CURVES: [[(f64, f64); 11]; 2] = [
    [
        (4121.0, 100.0),
        (4042.0, 90.0),
        (3954.0, 80.0),
        (3905.0, 70.0),
        (3838.0, 60.0),
        (3785.0, 50.0),
        (3763.0, 40.0),
        (3738.0, 30.0),
        (3700.0, 20.0),
        (3651.0, 10.0),
        (3517.0, 0.0),
    ],
    [
        (4130.0, 100.0),
        (4090.0, 90.0),
        (4050.0, 80.0),
        (4000.0, 70.0),
        (3967.0, 60.0),
        (3946.0, 50.0),
        (3930.0, 40.0),
        (3916.0, 30.0),
        (3871.0, 20.0),
        (3831.0, 10.0),
        (3400.0, 0.0),
    ],
];

/// The HyperX Cloud Core (Avnera) battery request: millivolts at 11-12, 05 at 9 while charging. With
/// `stinger`, on the Cloud Stinger Core's own curves, where 06 at 9 is full.
fn hyperx_core_step(stinger: bool) -> Step {
    avnera_step(
        &[0xff, 0x07, 0x00, 0xfd, 0x04, 0x0c, 0xf1, 0x02, 0x01, 0x04, 0xf0, 0x0c],
        move |f, _, _| {
            if f.len() < 13 || f[0] != 0xff || f[1] != 0x12 || f[3] != 0xfe {
                return None;
            }
            let mv = u32::from(f[11]) | (u32::from(f[12]) << 8);
            if !(MV_MIN..=MV_MAX).contains(&mv) {
                return (mv == 0).then_some(OFFLINE);
            }
            let charging = f[9] == 0x05;
            let level = match stinger {
                true if f[9] == 0x06 => 100,
                true => from_voltage(f64::from(mv), &STINGER_CORE_CURVES[usize::from(charging)]),
                false => from_voltage(f64::from(mv), &CLOUD_FLIGHT_CURVE),
            };
            Some(Fields::new(level, charging).with_voltage(mv).into())
        },
        20,
        8,
    )
}

/// Razer's AudioValkyrie headsets (BlackShark V3 family): class 0x21 forwarded by the dongle (byte
/// 9 = 0x80; 0x00 asks the headset on its own cable), reply 02 02 60 00 00 00 05 00 00 80 21 <01 reply |
/// 02 push> 01 <level>; 0xff = the radio link isn't up.
fn blackshark_v3_battery(domain: u8) -> Step {
    Step::new(razer_headset_request(0x21, domain), move |f, _, _| {
        if f.len() < 14
            || f[0] != 0x02
            || f[1] != 0x02
            || f[2] != 0x60
            || (f[9] != domain && f[9] != 0x80)
            || f[10] != 0x21
            || (f[11] != 0x01 && f[11] != 0x02)
            || f[12] != 0x01
        {
            return None;
        }
        Some(if f[13] == 0 || f[13] > 100 { OFFLINE } else { Part::level(f[13]) })
    })
}

/// The charging step of ASUS's CC 12 headsets: CC 12 08 has the state at byte 5 (`charging` reads it).
/// FF AA or FF there is the headset not saying, which leaves charging unknown.
fn rog_headset_charging(charging: fn(u8) -> bool) -> Step {
    Step::new(pad(&[0xcc, 0x12, 0x08], 64), move |f, _, _| {
        if f.len() < 6 || f[0] != 0xcc {
            None
        } else if f[1] == 0xff && f[2] == 0xaa {
            Some(Part::empty())
        } else if f[1] != 0x12 || f[2] != 0x08 {
            None
        } else if f[5] == 0xff {
            Some(Part::empty())
        } else {
            Some(Part::charging(charging(f[5])))
        }
    })
    .optional()
}

/// table.js `gskyBattery`: GSKY wireless keyboard modules (Red Square Alumix TKL, Dark Project ONIONITE
/// 87): the answer to 05 01 01 0a 07 8b is 05 a1 01 0a <..> 8b <..> <..> <level>, after report id 7
/// when asked that way.
fn gsky_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let o = if f.first() == Some(&0x05) {
        0
    } else if f.get(1) == Some(&0x05) {
        1
    } else {
        return None;
    };
    if f.len() < o + 9 || f[o + 1] != 0xa1 || f[o + 2] != 0x01 || f[o + 3] != 0x0a || f[o + 5] != 0x8b {
        return None;
    }
    let level = f[o + 8];
    (1..=100).contains(&level).then(|| Part::level(level))
}

/// table.js `maonoBattery`: Maono Link's C4 answers, C4 <length lo hi> 00 <03|04> then 4-byte
/// entries <id lo hi> <value lo hi>; id 0x0042 the level (anything outside 1-100 is off), 0x0049
/// charging (1) once there is a level. Merged as the JS spreads them: once off, it stays off.
pub(super) fn maono_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let i = if f.first() == Some(&0xc4) {
        0
    } else if matches!(f.first(), Some(&0x4b) | Some(&0x00)) && f.get(1) == Some(&0xc4) {
        1
    } else {
        return None;
    };
    if f.len() < i + 9 {
        return None;
    }
    let length = usize::from(f[i + 1]) | (usize::from(f[i + 2]) << 8);
    if length < 11 || f[i + 3] != 0x00 || (f[i + 4] != 0x03 && f[i + 4] != 0x04) {
        return None;
    }
    let end = f.len().min(i + length);
    let mut reading: Option<Part> = None;
    let mut k = i + 5;
    while k + 3 < end {
        let id = u16::from(f[k]) | (u16::from(f[k + 1]) << 8);
        if id == 0x0042 {
            reading = Some(match reading {
                Some(Part::Offline) => Part::Offline,
                _ if !(1..=100).contains(&f[k + 2]) => Part::Offline,
                Some(Part::Fields(mut fields)) => {
                    fields.capacity = Some(f[k + 2]);
                    Part::Fields(fields)
                }
                _ => Part::level(f[k + 2]),
            });
        }
        if id == 0x0049 {
            if let Some(Part::Fields(fields)) = &mut reading {
                fields.charging = Some(f[k + 2] == 1);
            }
        }
        k += 4;
    }
    reading
}

/// The Yealink BT51's notification 0x000A on channel 7 (see its entry).
/// table.js `GENESIS_STEPS` / `genesisZircon`: Genesis' own Zircon 660 Pro software (v1.0, its
/// WillGetBatteryThread): answer 05 24 FA 48, bytes 4-5 the battery raw (little-endian, x990/240 =
/// mV), byte 6 charging; 4-6 all zero is "MOUSE OFF". The level is its 10 % table, the steps the app
/// shows. (upgrade-electron 00483c3)
const GENESIS_STEPS: [(u32, u8); 9] = [(4200, 100), (4100, 90), (4000, 80), (3900, 70), (3800, 60), (3700, 50), (3500, 40), (3400, 30), (3200, 20)];

/// table.js `smxBonobo`: SMX (Silver Monkey X) Bonobo V2 RGB, as its web driver
/// (bonoborgb.silvermonkey.com, DeviceControlService, read 2026-12-18) reads the answer to
/// 05 24 FA 48: <id> <sum> FA 48 <raw lo> <raw hi>, level 100 x (raw - 750) / 235 (about 3.09 to
/// 4.06 V). The frame has no charging flag.
fn smx_bonobo(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 6 || f[2] != 0xfa || f[3] != 0x48 {
        return None;
    }
    let raw = (i32::from(f[5]) << 8) | i32::from(f[4]);
    if raw == 0 {
        return None;
    }
    Some(Part::level((f64::from(100 * (raw - 750)) / 235.0).round().clamp(0.0, 100.0) as u8))
}

fn genesis_zircon(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 7 || f[3] != 0x48 {
        return None;
    }
    if f[4] == 0 && f[5] == 0 && f[6] == 0 {
        return Some(OFFLINE);
    }
    let mv = (u32::from(f[5]) << 8 | u32::from(f[4])) * 990 / 240;
    let capacity = GENESIS_STEPS.iter().find(|(v, _)| mv >= *v).map_or(10, |(_, c)| *c);
    Some(Part::new(capacity, f[6] != 0))
}

/// table.js `melgeekBattery`: MelGeek Hive's 256 protocol: 10 60 answers and F0 B0 pushes, after
/// the report id when there is one. Byte 9 the link (8 USB), byte 10 the level (1-100); in the long
/// form (length byte over 19) bytes 15-16 the current, above 0 while charging. (upgrade-electron 519c66b)
fn melgeek_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let o = [1, 0].into_iter().find(|&i| f.len() > i + 1 && ((f[i] == 0x10 && f[i + 1] == 0x60) || (f[i] == 0xf0 && f[i + 1] == 0xb0)))?;
    if f.len() < o + 11 {
        return None;
    }
    let level = f[o + 10];
    if !(1..=100).contains(&level) {
        return None;
    }
    let long = f[o + 2] > 19 && f.len() >= o + 17;
    let current = if long { u16::from(f[o + 15]) | u16::from(f[o + 16]) << 8 } else { 0 };
    Some(Part::new(level, f[o + 9] == 8 || (current > 0 && current < 0x8000)))
}

fn yealink_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 15
        || f[0] != 0xc8
        || f[1] >> 3 != 7
        || f[1] & 1 == 0
        || f[1] & 4 != 0
        || (u16::from(f[2]) | (u16::from(f[3]) << 8)) & 0x3ff < 16
        || f[4] != 0x0a
        || f[5] != 0x00
        || f[8] != 0x02
        || !(1..=100).contains(&f[13])
    {
        return None;
    }
    Some(Part::new(f[13], f[14] == 1))
}

/// Keychron's 8K receiver and the mice on its platform (`...[...].map(...)` in table.js): Keychron
/// Ultra-Link 8K, also sold under Keychron's SKN brand (issue #164), and VGN's "vgn-kc2" mice, which
/// read the same b3 06 (its web driver; vendor driver decoded): cables and receivers.
const ULTRA_LINK: &[(u16, &str, &[u16])] = &[
    (
        0x3434,
        "Keychron Ultra-Link 8K",
        &[
            0xd028, 0xd029, 0xd05a, // d029: Link-KM Type C
            // the 8K mice on their cable: M6, M5, M3, M3 Mini, M2, M4, M1, M2 Mini, M7 (krisgfx9 read d064 and d060)
            0xd064, 0xd060, 0xd062, 0xd048, 0xd049, 0xd050, 0xd051, 0xd052, 0xd053, 0xd054, 0xd055, 0xd056, 0xd06d,
        ],
    ),
    (0x362d, "SKN Ultra-Link 8K", &[0xd028]),
    (0x362d, "Lemokey G1", &[0xd033]), // on its cable (csutcliff's keychron-battery-dkms; upgrade-electron 584ef59)
    // Keychron's Wireless Link-KM 362d:d107 (Type A, issue #342) / d108 (Type C): the Launcher always uses
    // this 8K mouse protocol when 0xFFC1/0x0001 is there (read 2026-12-13). Not confirmed on hardware.
    // (upgrade-electron b3f42d5)
    (0x362d, "Keychron Link-KM", &[0xd107, 0xd108]),
    // More mice of Keychron's Launcher (main.832c81200faf1239.js, read 2026-12-25): createByMouse takes this
    // "8k" question for every mouse with 0xFFC1/0x0001 unless its own data (static/device/<id>/json/v3.json)
    // names another protocol; these have none. G3, G5, M5 SE, M6 SE, M7, M8, M3 V2, LM7 and the HE mice; Lemokey
    // G2, G4, LM7; SKN's YingLongL and ZHUQUE, JamesDonkey RSR7 Ultra+ (d047). Not confirmed on hardware.
    // These are the mice on their cable, so one is never taken for another's; Keychron's join the card of
    // Keychron's receiver, 362d's pairing isn't known. (upgrade-electron 00ad686, 4fd998d)
    (
        0x3434,
        "Keychron 8K mouse",
        &[
            0xd06e, 0xd06f, 0xd073, 0xd067, 0xd068, 0xd069, 0xd075, 0xd076, 0xd06b, 0xd06c, 0xd074, 0xd083, 0xd0a3, 0xd080,
            0xd087, 0xd086, 0xd09d, 0xd094, 0xd092, 0xd08c, 0xd07a, 0xd08b, 0xd08d, 0xd091,
        ],
    ),
    (
        0x362d,
        "Lemokey 8K mouse",
        &[0xd034, 0xd035, 0xd036, 0xd037, 0xd044, 0xd043, 0xd03f, 0xd040, 0xd048, 0xd049, 0xd050],
    ),
    (0x362d, "SKN 8K mouse", &[0xd02e, 0xd045, 0xd046, 0xd047]),
    (
        0x391d,
        "VGN (Keychron platform)",
        &[
            0x103c, 0x103d, 0x1045, 0x1023, 0x1024, 0x1042, 0x1043, 0x1025, 0x1026, 0x1a35, 0x1a36, 0x1a3e, 0x1a20, 0x1a21,
            0x1a3b, 0x1a3c, 0x1a22, 0x1a23,
        ],
    ),
];

/// table.js `keychronMouse`: Keychron's B3 06. From the Linux keychron-battery-dkms module and HaloBattery issue
/// #373, checked there on a real M6 8K: output report b3 06 on 0xFFC1, the reply b4 06 ... holds
/// level | 0x80 (charging) at byte 20. Windows refuses it as a feature report. Keyboards behind the
/// receiver may not answer.
///
/// Keychron Launcher also takes the receiver's pushed status, b6 e2 <mode> <linked> <charging>
/// <level> (its "monitor-base" frame; #164's scan: b6 e2 01 01 00 55 = 85 %, the owner's level).
pub(super) fn keychron_mouse() -> Step {
    Step::new(pad(&[0xb3, 0x06], 64), |f, _, _| {
        if f.len() >= 6 && f[0] == 0xb6 && f[1] == 0xe2 {
            return if f[3] != 1 { None } else { level_in(f[5], f[4] != 0) };
        }
        if f.len() < 21 || f[0] != 0xb4 || f[1] != 0x06 {
            return None;
        }
        Some(level_in(f[20] & 0x7f, f[20] >= 0x80).unwrap_or(OFFLINE))
    })
}

/// One entry of [`ULTRA_LINK`].
fn ultra_link(vendor_id: u16, name: &str, product_ids: &[u16]) -> Entry {
    let on_cable = name.ends_with(" 8K mouse");
    Entry {
        wired: on_cable,
        family: (on_cable && vendor_id == 0x3434).then(|| "Keychron Ultra-Link 8K".to_string()),
        // the JD Jingzao JZM5 behind d107 answers on 008C (JZM5-Battery, measured; issue #342)
        channel: Some(if product_ids.contains(&0xd107) {
            vec![Rule::page(0xffc1).usage(0x01), Rule::page(0x008c).usage(0x01)]
        } else {
            vec![Rule::page(0xffc1).usage(0x01)]
        }),
        steps: vec![keychron_mouse()],
        ..Entry::new(name, "mouse", vendor_id, product_ids)
    }
}

/// EWEADN's getPoorNum reply (after an optional report id 6): 1F 00 .. data, level at data byte 7
/// and the state at 8 (1 charging, 2 full).
fn eweadn_level(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let o = if f.first() == Some(&0x06) && f.get(1) == Some(&0x1f) {
        1
    } else if f.first() == Some(&0x1f) {
        0
    } else {
        return None;
    };
    if f.get(o + 1) != Some(&0x00) || f.len() < o + 10 {
        return None;
    }
    let (level, state) = (f[o + 7], f[o + 8]);
    if state == 2 {
        return Some(Part::new(100, false));
    }
    (1..=100).contains(&level).then(|| Part::new(level, state == 1))
}

/// I-CHIP's readBattery reply (after an optional report id 6): 1F .. with the result byte 55 (ok) at
/// 6, then <percent> <charging>. Full counts as not charging.
fn ichip_level(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let o = if f.first() == Some(&0x06) && f.get(1) == Some(&0x1f) {
        1
    } else if f.first() == Some(&0x1f) {
        0
    } else {
        return None;
    };
    if f.len() < o + 9 || f[o + 6] != 0x55 {
        return None;
    }
    let level = f[o + 7];
    (1..=100).contains(&level).then(|| Part::new(level, f[o + 8] != 0 && level < 100))
}

/// The AJ159's class 05 info block (level at byte 13; an empty block is a sleeping mouse, no
/// answer) or its pushed 06 fa 03 .. 03 <level> <charge> (charging believed on the cable only).
fn aj159_level(f: &[u8], wired: bool) -> Option<Part> {
    if f.len() >= 8 && f[0] == 0x06 && f[1] == 0xfa && f[2] == 0x03 && f[5] == 0x03 {
        return (1..=100).contains(&f[6]).then(|| Part::new(f[6], wired && f[7] == 1));
    }
    if f.len() < 14 || f[0] != 0x06 || f[1] != 0x05 {
        return None;
    }
    if f[7] == 0 && f[8] == 0 {
        return None; // an empty block: the mouse sleeps, so it is "not answering"
    }
    (1..=100).contains(&f[13]).then(|| Part::level(f[13]))
}

pub(super) fn entries() -> Vec<Entry> {
    let mut v = vec![
        // HECATE G5 Max headset (issue #310), as HECATE's own app reads it (HECATE 1.2.0,
        // Connecter_G5Max and its device files 005_g5max, 024_g5maxdock, 030_g5max_v2; read
        // 2026-12-01): D0 35 BB 01 00 on the receiver, E0 35 BB 01 00 on the cable (also
        // Wireless-Device-Battery-Monitor #386, captured from the app and checked on the headset). A
        // receiver that was just plugged in stays silent until it gets ED 01 on its LED collection;
        // the app sends that when the headset appears, then asks 200 ms later. Here it is sent only
        // when nothing answers, at most every 5 minutes (sent on every poll it made the audio
        // crackle, #929). The receiver a00b; the dock edition's base a228 and the G5 MAX v2's
        // receiver a23f (not yet confirmed).
        hecate("HECATE G5 Max", &[0xa00b], 0xd0, "(?i)mi_03&col03", "(?i)mi_03&col04"),
        hecate("HECATE G5 Max (dock base)", &[0xa228], 0xd0, "(?i)mi_04&col03", "(?i)mi_04&col04"),
        hecate("HECATE G5 MAX v2", &[0xa23f], 0xd0, "(?i)mi_04&col03", "(?i)mi_04&col04"),
        // On the cable: the G5 Max a211, the dock edition's headset a229 and the G5 MAX v2 a23e.
        Entry { wired: true, ..hecate("HECATE G5 Max (cable)", &[0xa211, 0xa229, 0xa23e], 0xe0, "(?i)mi_03&col02", "(?i)mi_03&col03") },
        // HECATE G3 Max (issue #453): Edifier's HECATE 1.2.0 and 5.1.3 drive the g3max and g3maxdock
        // device files with the G5 Max code (Connecter_G5Max), on these collections: the dock base a22b
        // and the receiver a226 (asked on col03, woken on col04); on the cable a22a and a225 (col02 /
        // col03). Read 2026-12-10. Not confirmed on hardware.
        hecate_g3_max("HECATE G3 Max", &[0xa22b, 0xa226], 0xd0, "(?i)mi_03&col03", "(?i)mi_03&col04"),
        Entry { wired: true, ..hecate_g3_max("HECATE G3 Max (cable)", &[0xa22a, 0xa225], 0xe0, "(?i)mi_03&col02", "(?i)mi_03&col03") },
        // ATK NearLink mice and dongles (issue #129), as ATK's own hub reads them (hub.atk.pro
        // 3.2.34, EVISION controller, class qr extends Aee; read 2026-12-01): every id on collection
        // 0xFFB2/1; <request code lo hi> 1a = power info; the reply starts with the same request
        // code, data from byte 7 holds the level (capped at 100), then charging. The report id is 4
        // unless the hub's list marks the id as a dongle or NearLink link (init: isWireless ->
        // reportId 5): 108c, the 8K NearLink dongle, gets 5; the X1 NearLink 108b, A9 Ultimate
        // NearLink 11b5 and F1 NearLink 1156 (listed as wired8K) and the other 8K dongle 1179
        // (listed with no link type) get 4. Each falls back to the other id when Windows refuses
        // the report or nothing answers. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xffb2), Rule::page(0xffb1)]),
            steps: vec![evision_power(0x05)],
            fallback_steps: Some(vec![evision_power(0x04)]),
            fallback_on_refusal: true,
            ..Entry::new("ATK X1 NearLink", "mouse", 0x373b, &[0x108c])
        },
        Entry {
            channel: Some(vec![Rule::page(0xffb2), Rule::page(0xffb1)]),
            steps: vec![evision_power(0x04)],
            fallback_steps: Some(vec![evision_power(0x05)]),
            fallback_on_refusal: true,
            ..Entry::new("ATK X1 NearLink", "mouse", 0x373b, &[0x108b, 0x1179, 0x11b5, 0x1156])
        },
        // EWEADN's 2.4 GHz receiver 056d:c077 for the DK87, DK68, DK75 and T75 keyboards (issue #350),
        // as EWEADN's own web hub reads it (hub.eweadn.cn/zhwx/web, read 2026-12-03): command
        // getPoorNum 1F as output report 6 of 32 bytes, framed <cmd> <offset lo hi> <length - 7>
        // <16-bit sum lo hi> 00: 1F 00 00 19 38 00 00. The reply starts 1F 00; data byte 7 is the
        // level, 8 the state (0 on battery, 1 charging, 2 full), 9 = 1 a low-battery warning. The hub
        // opens the interface holding 0xFF87 and 0xFF88 without saying which carries report 6, so both
        // are tried. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff87), Rule::page(0xff88)]),
            steps: vec![Step::new(pad(&[0x06, 0x1f, 0x00, 0x00, 0x19, 0x38, 0x00, 0x00], 33), eweadn_level)],
            ..Entry::new("EWEADN DK87 / DK68 / DK75 / T75 (2.4 GHz receiver)", "keyboard", 0x056d, &[0xc077])
        },
        // Icefall PRO G375 on I-CHIP's 379a:0921 (issue #297), read as I-CHIP's own SDK
        // (@ichipcn/hid-sdk 1.0.11, readBattery) reads it: the same report 6 framing as EWEADN's
        // above, command 1F, read 2 bytes: 1F 00 00 02 <16-bit sum 21 00> 00, on 0xFF87/0x0020. The
        // answer's data is <percent> <charging>, after the result byte 55 (ok). The owner's scan
        // already holds it: 06 1f 00 00 0a e3 00 55 64 01 at 100 %. Full counts as not charging, as
        // elsewhere. Not confirmed on hardware below 100 % yet.
        Entry {
            channel: Some(vec![Rule::page(0xff87).usage(0x20)]),
            steps: vec![Step::new(pad(&[0x06, 0x1f, 0x00, 0x00, 0x02, 0x21, 0x00, 0x00], 64), ichip_level)],
            ..Entry::new("Icefall PRO G375 (I-CHIP)", "keyboard", 0x379a, &[0x0921])
        },
    ];
    // AJAZZ NearLink mice: the AJ159 NL P (dongle 6425, cable 6d25) and AJ159 NL (dongle 6426, cable
    // 6d26, issue #345). Ids from AJAZZ's own driver config; frames from alfaisaldev's AJ159 NL P
    // reader, measured on the mouse against AJAZZ's app. Output report 6 on 0xFFB2: 06 <class>
    // <length> 00 00 <type> <value>. Class 05 is the read-only info block the app reads at start: the
    // reply's value starts at byte 6, with the product id at bytes 7-8 (zero while the mouse sleeps)
    // and the level at 13. The mouse also pushes 06 fa 03 00 00 03 <level> <charge> every ~30 s
    // (#345's scan: 32 = 50 %); charge 1 means charging, but only the mouse's cable says it truly.
    // Other classes change settings: never sent. The AJ179 NL P (dongle 642e, cable 6d2e, issue #62)
    // is listed in the same AJAZZ driver config on the same interface, with only its pictures and
    // buttons different, so it is read the same way. Not confirmed on hardware.
    for (product_ids, wired) in [(&[0x6425u16, 0x6426, 0x642e][..], false), (&[0x6d25, 0x6d26, 0x6d2e][..], true)] {
        v.push(Entry {
            family: Some("AJAZZ AJ159 NearLink".into()),
            wired,
            channel: Some(vec![Rule::page(0xffb2)]),
            steps: vec![Step::new(pad(&[0x06, 0x05, 0x01, 0x00, 0x00, 0x00], 64), move |f, _, _| aj159_level(f, wired))],
            ..Entry::new(if wired { "AJAZZ AJ159 NearLink (cable)" } else { "AJAZZ AJ159 NearLink" }, "mouse", 0x7768, product_ids)
        });
    }
    v.extend(ULTRA_LINK.iter().map(|&(vendor_id, name, product_ids)| ultra_link(vendor_id, name, product_ids)));
    v.extend([
        // Razer BlackShark V3 and V3 Pro, cable and dongle (issue #21). openrazer PR 2794 (from
        // Synapse captures), secbird (checked on a V3 Pro, both PIDs) and Joule (checked on a V3)
        // agree: output report 2 on 0xFF14, 64 bytes, XOR of bytes 0-61 in byte 62:
        //   02 00 60 00 00 00 04 00 00 80 21 00 00 ... <xor>    class 0x21 = battery
        //   reply 02 02 60 00 00 00 05 00 00 80 21 01 01 <level> (01 = reply, 02 = the headset's own push)
        // 0xff means the radio link isn't up. Asking every ~2 s is reported to drop the link; our
        // poll is a minute by default and never under 10 s.
        // The Xbox editions (dongles 0a55 V3 Pro and 0a58 V3, cables 0a4e and 0a51) and the V3 Pro for
        // PlayStation (101b, cable 101c) are the same class, AudioValkyrie on interface 5, in Razer's own
        // bundles; nobody has confirmed those on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![blackshark_v3_battery(0x80), razer_charging(0x80)],
            ..Entry::new("Razer BlackShark V3", "headset", 0x1532, &[0x0577, 0x057a, 0x0a55, 0x0a58, 0x101b])
        },
        Entry {
            wired: true,
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![blackshark_v3_battery(0x80), razer_charging(0x80)],
            fallback_steps: Some(vec![blackshark_v3_battery(0x00), razer_charging(0x00)]),
            ..Entry::new("Razer BlackShark V3 (cable)", "headset", 0x1532, &[0x0576, 0x0579])
        },
        // Razer's own frame builder puts 00 at byte 9 on a cable.
        Entry {
            family: Some("Razer BlackShark V3".into()),
            wired: true,
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![blackshark_v3_battery(0x00), razer_charging(0x00)],
            ..Entry::new("Razer BlackShark V3 for consoles (cable)", "headset", 0x1532, &[0x0a4e, 0x0a51, 0x101c])
        },
        Entry {
            wired: true,
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![blackshark_v3_battery(0x00), razer_charging(0x00)],
            ..Entry::new("Razer BlackShark V3 for PlayStation (cable)", "headset", 0x1532, &[0x101f])
        },
        // Razer BlackShark V3 for PlayStation, "BlackShark V3 PS HID" 1532:101E (issue #516). Synapse 4's
        // own module for 101E registers rzDeviceType AudioValkyrie, the BlackShark V3's class, with 101E
        // as its own dongle (OpenSynapse's audit of the Synapse bundles; RazerValkyrieHeadsetProtocol:
        // 21 00 00 with byte 9 = 0x80, reply 21 01 01 <level>). The owner's scan caught Synapse's own EQ
        // read in the same framing on FF14 report 2 (02 02 60 .. 0f 00 00 80 15 01 0b .., XOR in byte
        // 62). 101F is its cable (above). Not confirmed on hardware.
        // (upgrade-electron 1089422)
        Entry {
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![blackshark_v3_battery(0x80), razer_charging(0x80)],
            ..Entry::new("Razer BlackShark V3 for PlayStation", "headset", 0x1532, &[0x101e])
        },
        // The X9's protocol behind a C-Media dongle (HeadsetControl mchose_v9_pro, issue #43).
        // 291d:385d is C-Media's generic dongle id, also on the GamePro Skadi (#318) and the Secret Gear
        // SX2 Ultra (#488), which don't answer this; MCHOSE's M HUB itself takes only the "V9 PRO", "G9 PRO"
        // and "S9 PRO" names (upgrade-electron 509dcb6; the S9 PRO, issue #583: M HUB main-CFtD5eBZ.js,
        // read 2026-12-21, same BLK profile, upgrade-electron e9dba95).
        // Headset firmware 0024 / dongle 0012 answers 55 65 <level> 00 on battery: an owner's probe on real
        // hardware (#43) got 55 65 28 00 at 40 %, as M HUB showed. So state 0 counts as on battery here.
        // (upgrade-electron 778b37d)
        Entry {
            product: Some(re(r"(?i)\b[VGS]9\s*PRO\b")),
            channel: Some(vec![Rule::page(0xff90)]),
            steps: vec![Step::new(pad(&[0x55, 0x65, 0x01], 64), |f, p, r| {
                mchose_status(f, p, r).or_else(|| {
                    (f.len() >= 4 && f[0] == 0x55 && f[1] == 0x65 && f[3] == 0 && (1..=100).contains(&f[2])).then(|| Part::new(f[2], false))
                })
            })],
            ..Entry::new("MCHOSE V9 PRO", "headset", 0x291d, &[0x385d])
        },
        // ENDORFY Viro Wireless on its 2.4G receiver 3738:00ee (issue #401), as ENDORFY's own Viro
        // Studio 1.0.0.4 reads it (C-Media's CmHidra SDK; read 2026-12-10): it writes 55 65 01 (64 bytes)
        // to the collection with report 0x55 ("Set Battery HID") and takes 55 65 <level> <state> back,
        // state 3 = charging, 0x1A = no level yet. The same C-Media message as the MCHOSE V9 PRO. Viro
        // Studio's own driver files name 0072 (the black Viro Wireless, issue #474) and 00F0 as the same
        // device (read 2026-12-12; upgrade-electron a35445b). Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff13).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x55, 0x65, 0x01], 64), mchose_status)],
            ..Entry::new("ENDORFY Viro Wireless", "headset", 0x3738, &[0x00ee, 0x0072, 0x00f0])
        },
        Entry {
            channel: Some(vec![LOGITECH_CHANNEL]),
            steps: vec![hidpp_voltage_step([0x08, 0x0a], &G633_CURVE)],
            ..Entry::new("Logitech G633, G933", "headset", LOGITECH, &[0x0a5c, 0x0a89, 0x0a5b, 0x0a87])
        },
    ]);
    // The G733, one entry per model with its own G HUB curve (G733_CURVES, #402).
    v.extend(G733_CURVES.iter().map(|(product_id, points)| Entry {
        channel: Some(vec![LOGITECH_CHANNEL]),
        steps: vec![hidpp_voltage_step([0x08, 0x0a], points)],
        ..Entry::new("Logitech G733", "headset", LOGITECH, &[*product_id])
    }));
    v.extend([
        Entry {
            channel: Some(vec![Rule { interface: Some(3), ..LOGITECH_CHANNEL }]),
            steps: vec![hidpp_voltage_step([0x07, 0x01], &G533_CURVE)],
            ..Entry::new("Logitech G533", "headset", LOGITECH, &[0x0a66])
        },
        // HeadsetControl writes to the media-key collection, which Windows refused on one PC
        // (issue #143, "Cannot write to hid device"); the HID++ long collection comes first.
        Entry {
            channel: Some(vec![LOGITECH_CHANNEL, Rule::page(0x0c).usage(0x01).interface(3)]),
            steps: vec![hidpp_voltage_step([0x05, 0x0d], &G535_CURVE)],
            ..Entry::new("Logitech G535", "headset", LOGITECH, &[0x0ac4])
        },
        Entry {
            channel: Some(vec![LOGITECH_CHANNEL]),
            steps: vec![hidpp_voltage_step([0x06, 0x0d], &GPRO_CURVE)],
            ..Entry::new("Logitech G PRO", "headset", LOGITECH, &[0x0aa7, 0x0aaa, 0x0afb, 0x0afc])
        },
        // The PRO X Wireless (0aba) with its own G HUB curve (#550), out of the G PRO entry.
        Entry {
            channel: Some(vec![LOGITECH_CHANNEL]),
            steps: vec![hidpp_voltage_step([0x06, 0x0d], &PRO_X_WIRELESS_CURVE)],
            ..Entry::new("Logitech PRO X Wireless", "headset", LOGITECH, &[0x0aba])
        },
        // FIFINE HT6 (HeadsetControl fifine_ht6.hpp, PR #628 on hardware): the MCHOSE X9 protocol.
        Entry {
            channel: Some(vec![Rule::page(0xff90).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x55, 0x65, 0x01, 0x00], 64), mchose_status)],
            ..Entry::new("FIFINE HT6", "headset", 0x3142, &[0x00c3])
        },
        // Corsair HS80 RGB Wireless (0a69) and Virtuoso RGB Wireless XT (0a62) on their cable answer
        // for themselves (target 0x08): HaloBattery for the HS80, HeadsetControl
        // corsair_virtuoso_xt resolveTarget. 0a41, 0a43: the first Virtuoso RGB (upgrade-electron 45c0635).
        Entry {
            family: Some("Corsair HS80 RGB, Virtuoso XT".to_string()),
            wired: true,
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![bragi_step(&[], BRAGI_RECEIVER, 0x0f, bragi_battery)],
            ..Entry::new("Corsair HS80 RGB, Virtuoso XT (cable)", "headset", 0x1b1c, &[0x0a69, 0x0a62, 0x0a41, 0x0a43])
        },
        // Corsair SABRE v3 PRO (issue #249), Slipstream V2: 00 <endpoint> 01 01 02 0F, 513 bytes to
        // the receiver (endpoint 1), 65 on the cable (endpoint 0); reply <endpoint> .. 01 02 <status>
        // <lo> <hi>, tenths. HaloBattery corsair.py sabre_v3 (#543: 01 00 01 02 00 ac 03 = 94 %).
        Entry {
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![
                Step::new(pad(&[0x00, 0x01, 0x01, 0x01, 0x02, 0x0f], 513), slipstream_v2(0x01, bragi_battery)),
                Step::new(pad(&[0x00, 0x01, 0x01, 0x01, 0x02, 0x10], 513), slipstream_v2(0x01, bragi_charge)).with_timeout(600).optional(),
            ],
            ..Entry::new("Corsair SABRE v3 PRO", "mouse", 0x1b1c, &[0x2b42])
        },
        Entry {
            wired: true,
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![
                Step::new(pad(&[0x00, 0x00, 0x01, 0x01, 0x02, 0x0f], 65), slipstream_v2(0x00, bragi_battery)),
                Step::new(pad(&[0x00, 0x00, 0x01, 0x01, 0x02, 0x10], 65), slipstream_v2(0x00, bragi_charge)).with_timeout(600).optional(),
            ],
            // The others are the PureVector editions in Corsair's own web hub. Not confirmed on hardware.
            // (upgrade-electron 45c0635)
            ..Entry::new("Corsair SABRE v3 PRO (cable)", "mouse", 0x1b1c, &[0x2b43, 0x2b3f, 0x2b44, 0x2b40, 0x2b45, 0x2b41])
        },
        Entry {
            family: Some("Razer BlackShark V2 HyperSpeed, Kraken V4".into()),
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![razer_media_tek(0x80), razer_charging(0x80)],
            ..Entry::new("Razer BlackShark V2 HyperSpeed, Kraken V4 (dongle)", "headset", 0x1532, &[0x0565, 0x056c])
        },
        // On the cable; the V2 HyperSpeed's dongle goes quiet while it is plugged in. 0567 is the
        // Kraken V4 Pro headset on its cable (Sebax95's detector, the same frame Synapse sends); its
        // dock is left out.
        Entry {
            family: Some("Razer BlackShark V2 HyperSpeed, Kraken V4".into()),
            wired: true,
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![razer_media_tek(0x00), razer_charging(0x00)],
            ..Entry::new("Razer BlackShark V2 HyperSpeed, Kraken V4, Kraken V4 Pro (cable)", "headset", 0x1532, &[0x056e, 0x056b, 0x0567])
        },
        // EPOS BTD 800 Bluetooth dongle (1395:0382, issue #324) with an EPOS headset behind it: the
        // battery request EPOS Gaming Suite sends (kind 4 to node 4, group 12 command 03). The
        // owner's scan caught the answer EPOS's own app got, 01 EB FE 01 00 01 00 04 00 06 00 F8 00
        // 12 00 03 00 64 00 = 100 % (CRC checked), so the layout is confirmed on this dongle; our
        // own request is not confirmed yet.
        Entry {
            channel: Some(vec![Rule::page(0xffff).usage(0x01)]),
            steps: vec![Step::new(epos_request(), epos_battery)],
            ..Entry::new("EPOS BTD 800", "headset", 0x1395, &[0x0382])
        },
        // Checked on a real dongle: class 0x21 answers 02 02 60 .. 80 80 21 01 01 5f = 95%, and class
        // 0x2a answers 00 in byte 13 off the cable and 01 on it (a sweep of 0x00-0x3f, only 0x2a moved).
        Entry {
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![
                razer_media_tek(0x80),
                // 0x2a says "on the cable"; shown as charging even at 100%, as Logitech's full state is.
                Step::new(razer_headset_request(0x2a, 0x80), |f, _, _| {
                    (f.len() >= 14 && f[0] == 0x02 && f[10] == 0x2a && f[12] == 0x01 && f[13] <= 1).then(|| Part::charging(f[13] == 1))
                }),
            ],
            ..Entry::new("Razer Barracuda X Chroma", "headset", 0x1532, &[0x0574])
        },
        // Razer BlackShark V2 Pro (2020) and Nari: the Avnera exchange (HaloBattery
        // blackshark2020.py with real frames; Modzeleczek/RazerNariBatteryLevel). Reply FF 0F 05 FE
        // ...: byte 11 power state (09 charging, 06 charge complete), 12-13 millivolts big-endian, 0
        // when off. 0536 is the Barracuda X (2021) dongle (openrazer #1753 #2380;
        // nightdevx/barracuda-x-battery): the same Avnera collections (FF00 with the 64-byte feature
        // report, FFC0 sending report 64 link status 01 / 03, as DiabloFox/Razer-Audio-PC decoded
        // from Synapse) as in its owner's scan (issue #326). Not confirmed on hardware for 0536.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![avnera_step(
                &[0xff, 0x0a, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x02, 0x05],
                |f, product_id, _| {
                    if f.len() < 14 || f[0] != 0xff || f[1] != 0x0f || f[3] != 0xfe {
                        return None;
                    }
                    let mv = (u32::from(f[12]) << 8) | u32::from(f[13]);
                    if mv == 0 {
                        return Some(OFFLINE);
                    }
                    let nari = product_id == 0x051c; // it says so in byte 9: 05 charging, 06 full
                    if f[11] == 0x06 || (nari && f[9] == 0x06) {
                        return Some(Fields::new(100, false).with_voltage(mv).into());
                    }
                    let charging = f[11] == 0x09 || (nari && f[9] == 0x05);
                    Some(Fields::new(from_voltage(f64::from(mv), &LI_ION), charging).with_voltage(mv).into())
                },
                100,
                5,
            )],
            ..Entry::new("Razer BlackShark V2 Pro (2020), Nari, Barracuda X (2021)", "headset", 0x1532, &[0x0528, 0x051c, 0x0536])
        },
        // Razer Nari Essential dongle 1532:051e (issue #412; headset 051f). Synapse's device bundles register
        // 051A, 051C and 051E as the same AudioAvneraDevice (A1mAssist/OpenSynapse, RazerAvnera65Protocol.cs,
        // from Synapse 4's module): the Nari's request, reply FF 0F 05 FE 12 04 1F 08 05. Synapse shows byte 14
        // (in steps 100/80/50/30/10; TaskbarVitals and ferloom razer_nari.rs read it too), not the millivolts,
        // so that is the level here; millivolts are the fallback. Owner's scan has the Nari's collections.
        // Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![avnera_step(
                &[0xff, 0x0a, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x02, 0x05],
                |f, _, _| {
                    if f.len() < 15 || f[0] != 0xff || f[1] != 0x0f || f[3] != 0xfe {
                        return None;
                    }
                    let mv = (u32::from(f[12]) << 8) | u32::from(f[13]);
                    if mv == 0 {
                        return Some(OFFLINE);
                    }
                    if f[11] == 0x06 || f[9] == 0x06 {
                        return Some(Fields::new(100, false).with_voltage(mv).into());
                    }
                    let level = if (1..=100).contains(&f[14]) { f[14] } else { from_voltage(f64::from(mv), &LI_ION) };
                    Some(Fields::new(level, f[11] == 0x09 || f[9] == 0x05).with_voltage(mv).into())
                },
                100,
                5,
            )],
            // 051a is the Nari Ultimate, in the same Synapse class. Not confirmed on hardware.
            ..Entry::new("Razer Nari Essential, Nari Ultimate", "headset", 0x1532, &[0x051e, 0x051a])
        },
        // Razer BlackShark V3 X HyperSpeed, dongle and cable (HaloBattery blackshark_v3x.py, #280 on
        // hardware; everyoneexe/blackshark-linux PROTOCOL.md): feature report 7 on 0xFF82 only, XOR
        // of bytes 3-60 in byte 62. Command 0x80 is the level, 0x84 charging; byte 1 = 0x01 means
        // busy.
        Entry {
            channel: Some(vec![Rule::page(0xff82).usage(0x01)]),
            steps: black_shark_v3x_steps(),
            ..Entry::new("Razer BlackShark V3 X HyperSpeed", "headset", 0x1532, &[0x057d, 0x057c])
        },
    ]);
    // The same class in Razer's own bundles (rzDevice25ValkyrieT3): the V3 X for Xbox (dongle 0a5b, cable 0a54)
    // and for PlayStation (1021, 1022), and the Barracuda V2 X (05b2, 05b3). Not confirmed on hardware.
    // (upgrade-electron 4304fbe)
    for (name, dongle, cable) in [
        ("Razer BlackShark V3 X HyperSpeed for Xbox", 0x0a5b, 0x0a54),
        ("Razer BlackShark V3 X HyperSpeed for PlayStation", 0x1021, 0x1022),
        ("Razer Barracuda V2 X", 0x05b2, 0x05b3),
    ] {
        let entry = |name: &str, id: u16, wired: bool| Entry {
            wired,
            channel: Some(vec![Rule::page(0xff82).usage(0x01)]),
            steps: black_shark_v3x_steps(),
            ..Entry::new(name, "headset", 0x1532, &[id])
        };
        v.extend([entry(name, dongle, false), entry(&format!("{name} (cable)"), cable, true)]);
    }
    v.extend([
        // Razer Barracuda V2 Pro, from Razer's class for it (rzDevice40HeadsetAiroha): output report 2 on
        // interface 3, answered as input report 2 with 02 at byte 1. 00 87 wakes it (through the dongle with E0
        // as transaction id: 0 = no headset), 07 80 is the level, 07 84 charging. Not confirmed on hardware.
        // (upgrade-electron 4304fbe)
        Entry {
            channel: Some(vec![
                Rule::page(0xff14).interface(3),
                Rule::page(0xff00).interface(3),
                Rule::page(0xff82).interface(3),
            ]),
            steps: razer_airoha_steps(),
            ..Entry::new("Razer Barracuda V2 Pro", "headset", 0x1532, &[0x0592])
        },
        Entry {
            wired: true,
            channel: Some(vec![
                Rule::page(0xff14).interface(3),
                Rule::page(0xff00).interface(3),
                Rule::page(0xff82).interface(3),
            ]),
            steps: razer_airoha_steps(),
            ..Entry::new("Razer Barracuda V2 Pro (cable)", "headset", 0x1532, &[0x0593])
        },
        // Razer Hammerhead V3 X HyperSpeed earbuds on their dongle (HaloBattery read 0a64 on hardware, 94/94 %):
        // feature report 2, the link first (byte 10: bit 0 left, bit 1 right), then both levels, FF = none. The
        // card shows the lower linked bud; there is no charging flag. The other ids are the same class
        // (rzDevice40) in Razer's bundles: V3 HyperSpeed 0a61 (issue #361), for Xbox 0a68, PlayStation 0a6c,
        // Kuromi 0a81.
        Entry {
            channel: Some(vec![Rule::page(0xff82).usage(0x01)]),
            steps: vec![
                razer_feature40(
                    &[0x01, 0x18, 0x9a, 0x01],
                    |f, _| match (f[9], f[10] & 0x03) {
                        (0x01, 0) => Some(OFFLINE),
                        (0x01, buds) => Some(Fields::default().with_scratch("_buds", i64::from(buds)).into()),
                        _ => None,
                    },
                    0x02,
                ),
                razer_feature40(
                    &[0x00, 0x07, 0x80],
                    |f, reading| {
                        let buds = reading.scratch_value("_buds").unwrap_or(0);
                        [(1, f[9]), (2, f[10])]
                            .into_iter()
                            .filter(|&(bud, level)| buds & bud != 0 && (1..=100).contains(&level))
                            .map(|(_, level)| level)
                            .min()
                            .map(Part::level)
                    },
                    0x03,
                ),
            ],
            ..Entry::new("Razer Hammerhead V3 HyperSpeed", "headset", 0x1532, &[0x0a64, 0x0a61, 0x0a68, 0x0a6c, 0x0a81])
        },
        // Kraken V4 Pro on its OLED hub: the Kraken V4's frame, on interface 4 and FF00 (an owner checked level
        // and charging against Synapse, openrazer #2965). The hub also pushes link frames (20) every few seconds.
        Entry {
            family: Some("Razer BlackShark V2 HyperSpeed, Kraken V4".into()),
            channel: Some(vec![Rule::page(0xff00).usage(0x01).interface(4)]),
            steps: vec![razer_media_tek(0x80), razer_charging(0x80)],
            ..Entry::new("Razer Kraken V4 Pro (hub)", "headset", 0x1532, &[0x0568])
        },
        // Kraken Kitty V3 Pro: the Kraken V4 family's class in Razer's bundles (AudioBastetT1, interface 5);
        // openrazer PR #2882 sends the same frame. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![razer_media_tek(0x80), razer_charging(0x80)],
            ..Entry::new("Razer Kraken Kitty V3 Pro", "headset", 0x1532, &[0x0588])
        },
        Entry {
            wired: true,
            channel: Some(vec![Rule::page(0xff14).usage(0x01)]),
            steps: vec![razer_media_tek(0x00), razer_charging(0x00)],
            ..Entry::new("Razer Kraken Kitty V3 Pro (cable)", "headset", 0x1532, &[0x0587])
        },
        // ASUS ROG Strix Go 2.4 (HaloBattery asus.py, frames from its #190 reporter): the Avnera
        // exchange, millivolts at 11-12, byte 9 0x0A charging, in Armoury Crate's steps.
        Entry {
            steps: vec![avnera_step(&STRIX_GO_REQUEST, strix_go, 35, 3)],
            ..Entry::new("ASUS ROG Strix Go 2.4", "headset", 0x0b05, &[0x18d6])
        },
        // ASUS ROG Delta II (issue #325), Delta II KJP and Pelta, as G-Helper reads
        // them (seerge/g-helper, AsusHeadset.ReadBattery, Models/DeltaII.cs, Pelta.cs): report CC on the FF00 collection (64 bytes). CC 12 07 answers CC 12 07
        // .. .. <sleep timer> <percent>; CC 12 08 answers <charging 0/1> in byte 5. An answer FF AA
        // (in bytes 1-2 or 5-6) means the headset is off; the receiver also sends events of its own,
        // which are skipped. Measured the same on a Delta II by two projects
        // (erictsai168168/delta2-battery, measureer/ROGDeltaTray, both MIT). Pelta only from G-Helper.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![
                Step::new(pad(&[0xcc, 0x12, 0x07], 64), |f, _, _| {
                    if f.len() < 9 || f[0] != 0xcc {
                        return None;
                    }
                    if (f[1] == 0xff && f[2] == 0xaa) || (f[1] == 0x12 && f[2] == 0x07 && f[5] == 0xff && f[6] == 0xaa) {
                        return Some(OFFLINE);
                    }
                    if f[1] != 0x12 || f[2] != 0x07 || f[6] > 100 {
                        return None;
                    }
                    Some(Part::level(f[6]))
                }),
                rog_headset_charging(|state| state == 1),
            ],
            // 1e1b, 1e1d Pelta v2 and its cable, 1b82 the Pelta's cable, 1e6b Delta II PBZ: ASUS's own Gear Link
            // tables. Not confirmed on hardware. (upgrade-electron 45c0635)
            ..Entry::new("ASUS ROG Delta II, Pelta", "headset", 0x0b05, &[0x1afa, 0x1d41, 0x1b84, 0x1e1b, 0x1e1d, 0x1b82, 0x1e6b])
        },
        // ASUS ROG Cetra SpeedNova earbuds 0b05:1ad3 (G-Helper Models/CetraSpeedNova.cs): CC 12 07 has
        // left, right, case at bytes 6-8; CC 12 08 the charging bits, 1 left, 2 right. The card shows the
        // lower earbud.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![
                Step::new(pad(&[0xcc, 0x12, 0x07], 64), |f, _, _| {
                    if f.len() < 9 || f[0] != 0xcc {
                        return None;
                    }
                    if f[1] == 0xff && f[2] == 0xaa {
                        return Some(OFFLINE);
                    }
                    if f[1] != 0x12 || f[2] != 0x07 {
                        return None;
                    }
                    if f[5] == 0xff && f[6] == 0xaa {
                        return Some(OFFLINE);
                    }
                    let lower = f[6..8].iter().copied().filter(|v| (1..=100).contains(v)).min();
                    Some(lower.map_or(OFFLINE, Part::level))
                }),
                rog_headset_charging(|bits| bits & 0x03 != 0),
            ],
            ..Entry::new("ASUS ROG Cetra SpeedNova", "headset", 0x0b05, &[0x1ad3])
        },
        // ASUS ROG CETRA OPEN WIRELESS 0b05:1cac (issue #479; upgrade-electron a35445b), as ASUS's own Gear
        // Link web driver reads it (gearlink.asus.com/view/7340, page 1.00.23, read 2026-12-12): report CC
        // on the FF00 collection, <get 12> <key> 00 00, answered with the same four bytes and the values
        // from byte 5. Key 0x12 is the battery: left, right, case (above 100 = not there); key 0x11 the
        // charging state: 1 left, 2 right, 3 both. FF AA is the firmware's error. The same framing Gear
        // Link uses for the Delta II above (key 7). The card shows the lower earbud. Not confirmed on
        // hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![
                Step::new(pad(&[0xcc, 0x12, 0x12, 0x00, 0x00], 64), |f, _, _| cetra_open_level(f)),
                Step::new(pad(&[0xcc, 0x12, 0x11, 0x00, 0x00], 64), |f, _, _| {
                    if f.len() < 6 || f[0] != 0xcc || f[1] != 0x12 || f[2] != 0x11 {
                        return None;
                    }
                    Some(Part::charging(f[5] & 0x03 != 0))
                }),
            ],
            // 1d18 is the Cetra True Wireless II OLED, the same keys in its own Gear Link page.
            ..Entry::new("ASUS ROG Cetra Open Wireless", "headset", 0x0b05, &[0x1cac, 0x1d18])
        },
        // ROG Delta II X: not the Delta II's key 7 but the Cetra Open's 12 (level at 5) and 11 (Gear Link's table for
        // it, view/7653). Not confirmed on hardware. (upgrade-electron 45c0635)
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![
                Step::new(pad(&[0xcc, 0x12, 0x12, 0x00, 0x00], 64), |f, _, _| {
                    if f.len() < 6 || f[0] != 0xcc {
                        return None;
                    }
                    if f[1] == 0xff && f[2] == 0xaa {
                        return Some(OFFLINE);
                    }
                    (f[1] == 0x12 && f[2] == 0x12 && (1..=100).contains(&f[5])).then(|| Part::level(f[5]))
                }),
                Step::new(pad(&[0xcc, 0x12, 0x11, 0x00, 0x00], 64), |f, _, _| {
                    (f.len() >= 6 && f[..3] == [0xcc, 0x12, 0x11]).then(|| Part::charging(f[5] == 1))
                })
                .with_timeout(800)
                .optional(),
            ],
            ..Entry::new("ASUS ROG Delta II X", "headset", 0x0b05, &[0x1de5])
        },
        // On its cable the Strix Go is charging whatever byte 9 says.
        Entry {
            wired: true,
            steps: vec![avnera_step(
                &STRIX_GO_REQUEST,
                |f, p, r| match strix_go(f, p, r) {
                    Some(Part::Fields(mut fields)) => {
                        fields.charging = Some(true);
                        Some(fields.into())
                    }
                    other => other,
                },
                35,
                3,
            )],
            ..Entry::new("ASUS ROG Strix Go 2.4 (cable)", "headset", 0x0b05, &[0x18d7])
        },
        // ASUS TUF Gaming H3 Wireless (HaloBattery asus.py, its maintainer's headset: 3904 mV = 75 %
        // in Armoury Crate): FF 12 05 FE ... byte 9 0x05 charging / 0x03 battery / 0x0A no
        // information yet. The level is the Li-ion curve rounded up to quarters.
        Entry {
            steps: vec![avnera_step(
                &[0xff, 0x07, 0x00, 0xfd, 0x04, 0x0c, 0xf1, 0x02, 0x01],
                |f, _, _| {
                    if f.len() < 13 || f[0] != 0xff || f[1] != 0x12 || f[3] != 0xfe || f[9] == 0x0a {
                        return None;
                    }
                    let mv = u32::from(f[11]) | (u32::from(f[12]) << 8);
                    if !(MV_MIN..=MV_MAX).contains(&mv) {
                        return (mv == 0).then_some(OFFLINE);
                    }
                    // Math.min(100, Math.ceil(fromVoltage(mv, LI_ION) / 25) * 25)
                    let quarters = u32::from(from_voltage(f64::from(mv), &LI_ION)).div_ceil(25) * 25;
                    Some(Fields::new(quarters.min(100) as u8, f[9] == 0x05).with_voltage(mv).into())
                },
                50,
                4,
            )],
            ..Entry::new("ASUS TUF Gaming H3 Wireless", "headset", 0x0b05, &[0x1963])
        },
        // HyperX Cloud Core Wireless (HyperHeadset issue #59, the owner's Windows logs; HaloBattery
        // hyperx_cloud_core.py): only millivolts, so the level is the Cloud Flight's curve. The
        // answer lives about 30 ms, so it is read often.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![hyperx_core_link(), hyperx_core_step(false)],
            ..Entry::new("HyperX Cloud Core Wireless", "headset", KINGSTON, &[0x173f, 0x1740])
        },
        // HyperX Cloud Stinger Core Wireless (issue #526): the Cloud Core's request and answer, as
        // HyperBatteryMonitor reads it on the PC dongle 0951:170b, the PlayStation dongle 03f0:0a93 (its
        // PR #6, checked by an owner) and the DTS one 03f0:0a8e (PR #16). The newer dongles can hand back
        // an old answer first, so it is asked a few times. Not confirmed on hardware here.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![hyperx_core_link(), hyperx_core_step(true)],
            // 1713: PlayStation, not confirmed
            ..Entry::new("HyperX Cloud Stinger Core Wireless", "headset", KINGSTON, &[0x170b, 0x1713])
        },
        Entry {
            family: Some("HyperX Cloud Stinger Core Wireless".into()),
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![hyperx_core_link(), hyperx_core_step(true)],
            // 0b93: PlayStation, not confirmed
            ..Entry::new("HyperX Cloud Stinger Core Wireless (HP)", "headset", HP, &[0x0a93, 0x0a8e, 0x0b93])
        },
        // HyperX Cloud Alpha 2 Wireless (HeadsetControl hyperx_cloud_alpha_2_wireless.hpp, PR #590
        // on Windows 11; HaloBattery): 52 01 asks if the headset is on (53 01 <on>), 50 02 for the
        // battery (51 02 <level> <charging>).
        Entry {
            channel: Some(vec![Rule::page(0xff13).usage(0xff00)]),
            steps: hyperx_alpha2_steps(),
            ..Entry::new("HyperX Cloud Alpha 2 Wireless", "headset", HP, &[0x08be])
        },
        // SteelSeries Arctis Nova Pro Omni (HeadsetControl PR #584, Windows) and Nova Elite
        // (HaloBattery #138: 31 % = GG): 01 B0 as report 1; level at 6, status at 15 (01 off, 02
        // charging, 08 on). The Elite reports 0 % when the headset is off. Byte 14 is the link: 1 off on
        // both; on the Omni 2 is searching and 4 paired but off (8 = connected).
        Entry {
            channel: Some(vec![Rule::page(0xffc0).usage(0x01).interface(3)]),
            steps: vec![Step::new(pad(&[0x01, 0xb0], 64), |f, product_id, _| {
                if f.len() < 16 || f[0] != 0x01 || f[1] != 0xb0 {
                    return None;
                }
                if f[14] == 0x01 || (product_id == 0x2290 && (f[14] == 0x02 || f[14] == 0x04)) {
                    return Some(OFFLINE);
                }
                if f[6] > 100 {
                    return None;
                }
                if f[15] == 0x01 || f[6] == 0 {
                    return Some(OFFLINE);
                }
                Some(Part::new(f[6], f[15] == 0x02))
            })],
            // 2270 is the Sage & Gold Elite, 2246 the Elite's station on its rear USB ports: owners run both on the
            // Elite's profile (Arctis-Sound-Manager #101, #110); the level wasn't checked there.
            ..Entry::new("SteelSeries Arctis Nova Pro Omni, Nova Elite", "headset", STEELSERIES, &[0x2290, 0x2244, 0x2270, 0x2246])
        },
        // SteelSeries Arctis GameBuds (HeadsetControl steelseries_arctis_gamebuds.hpp;
        // Arctis-Sound-Manager, confirmed by a USB capture): 00 B0 -> B0 .. .. <left state> <right
        // state> <left %> <right %>, state 2 docked, 3 out of the case. The card shows the lower bud
        // out of the case (HeadsetControl counts only those); both docked reads as off.
        Entry {
            channel: Some(vec![NOVA_CHANNEL]),
            steps: vec![Step::new(STATUS_REQUEST.to_vec(), |f, _, _| {
                if f.len() < 7 || f[0] != 0xb0 {
                    return None;
                }
                let lowest = [(f[3], f[5]), (f[4], f[6])]
                    .into_iter()
                    .filter(|&(state, level)| state == 3 && (1..=100).contains(&level))
                    .map(|(_, level)| level)
                    .min();
                Some(match lowest {
                    Some(level) => Part::new(level, false),
                    None => OFFLINE,
                })
            })],
            // 2317 is the GameBuds X for Xbox (Arctis-Sound-Manager #202, its owner: B0 01 01 03 03 0C 56 0A).
            ..Entry::new("SteelSeries Arctis GameBuds", "headset", STEELSERIES, &[0x230a, 0x2317])
        },
        // Logitech G325 LIGHTSPEED (HeadsetControl #581, the owner's capture against G HUB;
        // HaloBattery #232): 50 23 0B 00 03 1A 00 03 00 07 0A, then 50 23 0B 00 03 10 00 06 00 07 0A
        // <raw> <G HUB %> <state>. Newer firmware can keep the battery at another index than 7, so it is looked up
        // first (HeadsetControl centurion.hpp); the fixed question is the fallback.
        Entry {
            channel: Some(vec![LOGITECH_CENTURION]),
            steps: centurion_steps(12), // its level is the second byte, checked against G HUB
            fallback_steps: Some(vec![centurion_fixed_step()]),
            ..Entry::new("Logitech G325", "headset", LOGITECH, &[0x0b21])
        },
        // Logitech G522 LIGHTSPEED 046d:0b18 (issue #436, confirmed there), HeadsetControl's G522 and Centurion
        // code (PR #501, tested on a G522 against G HUB captures).
        Entry {
            channel: Some(vec![LOGITECH_CENTURION]),
            steps: centurion_steps(11),
            ..Entry::new("Logitech G522", "headset", LOGITECH, &[0x0b18])
        },
        // On its cable: ferloom's test holds an owner's replies, 50 23 06 00 00 0B 05 00 03 (battery at 5) and
        // 50 23 06 00 05 0B 43 46 02 = 67 %, charging. Not confirmed on hardware here.
        Entry {
            family: Some("Logitech G522".into()),
            wired: true,
            channel: Some(vec![LOGITECH_CENTURION]),
            steps: centurion_cable_steps(),
            ..Entry::new("Logitech G522 (cable)", "headset", LOGITECH, &[0x0b19])
        },
        // HeadsetControl logitech_gpro_x3_lightspeed.hpp (PR #618); a real reply, 50 23 0B 00 03 10 00 06 00 05
        // 0A 5C 5A 00 = 92 %, is in HaloBattery PR #752. Not confirmed on hardware here.
        Entry {
            channel: Some(vec![LOGITECH_CENTURION]),
            steps: centurion_steps(11),
            ..Entry::new("Logitech G PRO X 3", "headset", LOGITECH, &[0x0b45])
        },
        // ASTRO A20 X: its transmitter 0b35 has the collection on interface 5 and the same bridge, the headset on
        // its cable 0b2e on interface 3 (HeadsetControl PR #641, replies from a real headset on Windows: 78 %
        // through the transmitter, 70 % charging on the cable). Not confirmed on hardware here.
        Entry {
            channel: Some(vec![Rule { interface: Some(5), ..LOGITECH_CENTURION }]),
            steps: centurion_steps(11),
            ..Entry::new("Logitech ASTRO A20 X", "headset", LOGITECH, &[0x0b35])
        },
        Entry {
            family: Some("Logitech ASTRO A20 X".into()),
            wired: true,
            channel: Some(vec![LOGITECH_CENTURION]),
            steps: centurion_cable_steps(),
            ..Entry::new("Logitech ASTRO A20 X (cable)", "headset", LOGITECH, &[0x0b2e])
        },
        // Logitech G PRO X 2 LIGHTSPEED (issue #256). HeadsetControl (PRs #512, #538, #593) first asks the
        // headset through the receiver's bridge (index 3) where its battery feature 0x0104 is, then reads
        // the battery at that index, as for the G522 but with the one-byte 51 framing; the fixed index 4
        // it used before (buildLegacyBatteryRequest) is the fallback. 51 05 .. 00 is the bridge's
        // "headset off" event, 51 03 an acknowledgement. (upgrade-electron 5b32f6e)
        Entry {
            channel: Some(vec![LOGITECH_CENTURION]),
            steps: vec![
                Step::new(pad(&[0x51, 0x0a, 0x00, 0x03, 0x1a, 0x00, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04], 64), |f, _, _| {
                    if f.len() < 11 || f[0] != 0x51 {
                        return None;
                    }
                    if f[1] == 0x05 && f[4] == 0x00 && f[6] == 0x00 {
                        return Some(OFFLINE);
                    }
                    if f[3] != 0x03 || f[4] != 0x10 || f[8] != 0x00 || f[9] != 0x0a || f[10] == 0 {
                        return None;
                    }
                    Some(Fields::default().with_scratch("_battery", i64::from(f[10])).into())
                }),
                Step::skippable(
                    |r| {
                        let index = r.scratch_value("_battery").filter(|&i| i != 0)?;
                        Some(pad(&[0x51, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, index as u8, 0x0a], 64))
                    },
                    |f, _, r| {
                        if f.len() < 13 || f[0] != 0x51 {
                            return None;
                        }
                        if f[1] == 0x05 && f[4] == 0x00 && f[6] == 0x00 {
                            return Some(OFFLINE);
                        }
                        let index = r.scratch_value("_battery")?;
                        if f[3] != 0x03 || f[4] != 0x10 || i64::from(f[8]) != index || f[9] != 0x0a || !(1..=100).contains(&f[10]) {
                            return None;
                        }
                        Some(Part::new(f[10], f[12] == 1 || f[12] == 2))
                    },
                ),
            ],
            fallback_steps: Some(vec![Step::new(pad(&[0x51, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x04, 0x0a], 64), |f, _, _| {
                if f.len() < 13 || f[0] != 0x51 {
                    return None;
                }
                if f[1] == 0x05 && f[6] == 0x00 {
                    return Some(OFFLINE);
                }
                if f[1] != 0x0b || f[8] != 0x04 {
                    return None;
                }
                (1..=100).contains(&f[10]).then(|| Part::new(f[10], f[12] == 0x02))
            })]),
            ..Entry::new("Logitech G PRO X 2", "headset", LOGITECH, &[0x0af7])
        },
        // Dark Project ONIONITE 87 on its 2.4G receiver 342d:e411 (issues #484, #486): Dark Project's own
        // WEB LAB (software.darkproject.eu, read 2026-12-13; dongle "GskyWirelessModuleSeries", collection
        // ff60:0061) asks 05 01 01 0a 07 8b as report 0 and stores the answer's "batteryvalue" (byte 8
        // after the report), though it doesn't show it. The Red Square Alumix TKL answers the same request
        // with its real level. Report 7 framing (Red Square's) is the fallback. No charging flag. Not
        // confirmed on hardware. (upgrade-electron 5b32f6e)
        Entry {
            product: Some(re(r"(?i)ONIONITE")),
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: vec![Step::new(pad(&[0x00, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33), gsky_battery).with_timeout(2500)],
            fallback_steps: Some(vec![Step::new(pad(&[0x07, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33), gsky_battery).with_timeout(2500)]),
            fallback_on_refusal: true,
            ..Entry::new("Dark Project ONIONITE 87 (2.4G)", "keyboard", 0x342d, &[0xe411])
        },
        // Maono PD100W wireless mic on its receiver "Maono Wireless Mic RX" 352f:0414 (issue #408), as
        // Maono Link 4.8.3 asks it (MaonoDevicesInfo pid_0414 PD100XW.dll; read 2026-12-10): a 64-byte C4
        // frame on the receiver's interface 3, C4 <length 9> 00 00 04 <id lo hi> <0x10000 - sum, lo hi>;
        // the answer lists 4-byte <id> <value> entries, id 0x0042 the mic's level. C4 is the report id as
        // well as the header; the 65-byte 00 C4 framing is the fallback when Windows refuses that. Not
        // confirmed on hardware. (upgrade-electron 5b32f6e)
        Entry {
            channel: Some(vec![Rule::path(r"(?i)mi_03&col0[2-9]").interface(3)]),
            steps: vec![Step::new(pad(&[0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe], 64), maono_battery).with_timeout(1500)],
            fallback_steps: Some(vec![
                Step::new(pad(&[0x00, 0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe], 65), maono_battery).with_timeout(1500),
            ]),
            fallback_on_refusal: true,
            ..Entry::new("Maono PD100W", "headset", 0x352f, &[0x0414])
        },
        // "USB Receiver" 1919:1919 (issue #277): its scan held feature report 5 05 01 02 .., the answer to
        // command 01 in the report-5 family of the Redragon M690 PRO (OpenMouse-Project/mouse-protocol
        // USBPcap captures, 258a:002e/002f): 05 80 is the link check (05 80 01 linked, 00 off), 05 90 the
        // status. Exactly 8 bytes, as that firmware answers no other length. Not confirmed on hardware.
        // (upgrade-electron 5b32f6e)
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![
                m690_step(pad(&[0x05, 0x80], 8), |f, _, _| {
                    if f.first() != Some(&0x05) || f.get(1) != Some(&0x80) {
                        None
                    } else if f.get(2) == Some(&1) {
                        Some(Part::empty())
                    } else {
                        Some(OFFLINE)
                    }
                })
                .with_wait(60),
                m690_step(pad(&[0x05, 0x90], 8), redragon_power),
            ],
            ..Entry::new("Mouse on 1919:1919 receiver", "mouse", 0x1919, &[0x1919])
        },
        // Yealink BT51 Bluetooth dongle 6993:b204 (issue #459), as Yealink USB Connect 4.42.11.0 asks it
        // (libyealinkusbsdk.dll GetBatery; read 2026-12-13). RC8 framing, 64-byte reports: C8 <channel << 3
        // | scrambled << 2 | last << 1 | first> <length lo, packet index in the top 6 bits> <data>. The
        // request is message 0x0231 on channel 2 (16-byte header, p4 = 2); the dongle acks it there and
        // the headset's level comes as notification 0x000A on channel 7: 02 <dev id 4 bytes> <percent>
        // <charge state, 1 = charging> ... Not confirmed on hardware. (upgrade-electron 5b32f6e)
        Entry {
            channel: Some(vec![Rule::page(0xff00)]),
            steps: vec![Step::new(pad(&[0xc8, 0x13, 0x10, 0x00, 0x31, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02], 64), yealink_battery)
                .with_timeout(2000)],
            ..Entry::new("Yealink BT51 (headset)", "headset", 0x6993, &[0xb204])
        },
        // Genesis Zircon 660 Pro on its 2.4G dongle 331a:502e (issue #485), as Genesis' own Zircon 660 Pro
        // software asks it: output report 5, 33 bytes, 05 24 FA 48, on the collection with no usage on
        // page 01 (the app's ini names 502e and the cable 5031, where it just shows 100 %). Not
        // confirmed on hardware yet. (upgrade-electron 00483c3)
        Entry {
            channel: Some(vec![Rule::page(0x01).no_usage(), Rule::page(0x01).usage(0)]),
            steps: vec![Step::new(pad(&[0x05, 0x24, 0xfa, 0x48], 33), genesis_zircon)],
            ..Entry::new("Genesis Zircon 660 Pro", "mouse", 0x331a, &[0x502e])
        },
        // SMX Bonobo V2 RGB (issue #530): its web driver's device list gives 248a:8373 for the 2.4G
        // receiver and 248a:fb01 for the mouse on its cable (the app shows it charging there). Output
        // report 5, 33 bytes, 05 24 FA 48 (24 = 66 XOR the sum), on the usage page 1 collection with
        // no usage, like the Genesis Zircon 660 Pro. Not confirmed on hardware yet. (upgrade-electron 830fdfa)
        Entry {
            channel: Some(vec![Rule::page(0x01).no_usage(), Rule::page(0x01).usage(0)]),
            steps: vec![Step::new(pad(&[0x05, 0x24, 0xfa, 0x48], 33), smx_bonobo)],
            ..Entry::new("SMX Bonobo V2 RGB", "mouse", 0x248a, &[0x8373])
        },
        Entry {
            wired: true,
            channel: Some(vec![Rule::page(0x01).no_usage(), Rule::page(0x01).usage(0)]),
            steps: vec![Step::new(pad(&[0x05, 0x24, 0xfa, 0x48], 33), |f, p, r| {
                let mut part = smx_bonobo(f, p, r)?;
                if let Part::Fields(fields) = &mut part {
                    fields.charging = Some(true);
                }
                Some(part)
            })],
            ..Entry::new("SMX Bonobo V2 RGB (cable)", "mouse", 0x248a, &[0xfb01])
        },
        // MelGeek's MG-Dongle 0416:e324 (issue #441), as MelGeek Hive (hive.melgeek.com, its Rust WASM
        // core read with wabt on 2026-12-14) asks it on its "256" protocol: 10 60, zero-padded; the
        // answer repeats 10 60, byte 2 its length (over 19: the long form), byte 9 the link (8 USB, 9
        // 2.4G), byte 10 the level (Hive takes it only up to 100), long form bytes 15-16 the current
        // (above 0: charging). The dongle also pushes F0 B0 frames with the same layout. Hive sends with
        // report F0 when the dongle has it, else its largest report; the owner's scan doesn't show
        // which, so the ids are tried in turn. Not confirmed. (upgrade-electron 519c66b)
        Entry {
            channel: Some(vec![Rule::page(0xff01), Rule::page(0xff00)]),
            steps: vec![Step::new(vec![0x00, 0x10, 0x60], melgeek_battery)
                .with_report_ids(vec![0xf0, 0, 1, 2, 3, 4, 5, 6, 7, 8])
                .with_timeout(1700)],
            ..Entry::new("MelGeek keyboard (MG-Dongle)", "keyboard", 0x0416, &[0xe324])
        },
        // Jabra Link 390 (HeadsetControl PR #632, 2e51 on Windows) and Link 380 (PR #596, 24c7).
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x05)]),
            steps: vec![jabra_step(0x04)],
            ..Entry::new("Jabra Link 390", "headset", 0x0b0e, &[0x2e50, 0x2e51, 0x2e56, 0x2e57])
        },
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![jabra_step(0x04)],
            ..Entry::new("Jabra Link 380", "headset", 0x0b0e, &[0x24c7, 0x24c8, 0x24c9, 0x24ca, 0x24e9])
        },
        // On their own USB: Evolve3 75 (HeadsetControl PR #632, 2548 on Windows), Evolve2 65 Flex
        // (2519).
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x05)]),
            steps: vec![jabra_step(0x08)],
            ..Entry::new("Jabra Evolve3 75", "headset", 0x0b0e, &[0x2546, 0x2547, 0x2548])
        },
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![jabra_step(0x08)],
            ..Entry::new("Jabra Evolve2 65 Flex", "headset", 0x0b0e, &[0x2517, 0x2518, 0x2519])
        },
        // Lenovo Wireless VoIP Headset (HeadsetControl lenovo_wireless_voip.hpp, PR #497): feature
        // report 24 01, answered as input 27 01 <error> .. .. .. .. <level>.
        Entry {
            channel: Some(vec![Rule::page(0xff07).usage(0x0222)]),
            steps: vec![Step::new(pad(&[0x24, 0x01], 61), |f, _, _| {
                if f.len() < 8 || f[0] != 0x27 || f[1] != 0x01 {
                    return None;
                }
                if f[2] != 0 {
                    return Some(OFFLINE);
                }
                (1..=100).contains(&f[7]).then(|| Part::level(f[7]))
            })
            .with_via(Via::FeatureInput)],
            ..Entry::new("Lenovo Wireless VoIP Headset", "headset", 0x17ef, &[0xa07d])
        },
        // Logitech G321 LIGHTSPEED receiver (G321 Studio LightspeedConnection.cs, MIT; Wireless Device
        // Battery Monitor logitech_g321.rs, PR #107 tried on hardware): feature 24 2B 00 (67 bytes) on
        // FF00:0212, answered as input 27 2B 00 0B <address x6> <version x4> <level>. No charging
        // flag; no answer = headset off. Nothing goes to its FF0B collection. Not confirmed yet.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x0212).interface(3)]),
            steps: vec![Step::new(pad(&[0x24, 0x2b, 0x00], 67), |f, _, _| {
                if f.len() < 15 || f[0] != 0x27 || f[1] != 0x2b || f[2] != 0x00 || f[3] != 0x0b {
                    return None;
                }
                (1..=100).contains(&f[14]).then(|| Part::level(f[14]))
            })
            .with_via(Via::FeatureInput)
            .with_timeout(800)],
            ..Entry::new("Logitech G321", "headset", LOGITECH, &[0x0b39])
        },
    ]);
    v
}

/// Armoury Crate's Avnera request for the Strix Go 2.4, dongle and cable.
const STRIX_GO_REQUEST: [u8; 10] = [0xff, 0x08, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x03, 0x52, 0x01];

/// EPOS's battery request: kind 4 to node 4, body length 4, the body's CRC, then the body.
fn epos_request() -> Vec<u8> {
    let mut r = vec![0x01, 0xeb, 0xfe, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00, 0x04, 0x00, epos_crc(&EPOS_BATTERY_BODY), 0x00];
    r.extend_from_slice(&EPOS_BATTERY_BODY);
    r
}

/// ASUS Gear Link's earbud battery reply (the Cetra Open entry): CC 12 12 00 00 <left> <right> <case>.
/// The lower earbud in 1-100; neither = off (both in the case or away).
fn cetra_open_level(f: &[u8]) -> Option<Part> {
    if f.len() < 8 || f[0] != 0xcc {
        return None;
    }
    if f[1] == 0xff && f[2] == 0xaa {
        return Some(OFFLINE);
    }
    if f[1] != 0x12 || f[2] != 0x12 {
        return None; // the receiver's own events (22 ..) and other replies
    }
    Some([f[5], f[6]].into_iter().filter(|v| (1..=100).contains(v)).min().map_or(OFFLINE, Part::level))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use crate::drivers::table::{find, find_in, Partial};
    use crate::drivers::tabled::channels_for;
    use crate::{Channel, LogicalDevice};
    use std::ffi::CString;

    fn frame(bytes: &[u8]) -> Vec<u8> {
        pad(bytes, 64)
    }

    fn entry(vendor_id: u16, product_id: u16) -> &'static Entry {
        static MINE: std::sync::LazyLock<Vec<Entry>> = std::sync::LazyLock::new(entries);
        find_in(&MINE, &test_device(vendor_id, product_id, "", &[])).unwrap_or_else(|| panic!("no entry for {vendor_id:04x}:{product_id:04x}"))
    }

    fn parse(step: &Step, f: &[u8]) -> Option<Part> {
        (step.parse)(f, 0, &Partial::default())
    }

    fn request(step: &Step) -> Vec<u8> {
        step.request.build(&Partial::default()).unwrap()
    }

    fn xor(bytes: &[u8]) -> u8 {
        bytes.iter().fold(0, |x, b| x ^ b)
    }

    fn fields(c: u8, ch: bool, mv: u32) -> Option<Part> {
        Some(Fields::new(c, ch).with_voltage(mv).into())
    }

    /// Every entry is found by `find` for each of its ids (none is shadowed in table.js either),
    /// within this run and in the whole table.
    #[test]
    fn every_entry_is_found_for_each_id() {
        let mine = entries();
        assert_eq!(mine.len(), 92);
        for e in &mine {
            for &p in &e.product_ids {
                // an entry matched on its name (the MCHOSE V9 PRO) is looked for under that name
                let d = test_device(e.vendor_id, p, if e.product.is_some() { &e.name } else { "" }, &[]);
                assert!(std::ptr::eq(find_in(&mine, &d).unwrap(), e), "{} {p:04x}", e.name);
                let found = find(&d).unwrap();
                assert_eq!((&found.name, &found.product_ids), (&e.name, &e.product_ids), "{p:04x}");
            }
        }
    }

    // test/check-1205.test.js on upgrade-electron.
    #[test]
    fn icefall_pro_g375_i_chip_battery_command_1f_on_ff87_0020() {
        let g375 = entry(0x379a, 0x0921);
        assert_eq!(g375.name, "Icefall PRO G375 (I-CHIP)");
        let rule = &g375.channel.as_ref().unwrap()[0];
        assert_eq!((rule.usage_page, rule.usage), (Some(0xff87), crate::drivers::table::UsageRule::Is(0x20)));
        let step = &g375.steps[0];
        assert_eq!(request(step)[..8], [0x06, 0x1f, 0x00, 0x00, 0x02, 0x21, 0x00, 0x00]);
        assert_eq!(request(step).len(), 64);
        // The scan's answer is 100 %, which counts as not charging.
        assert_eq!(parse(step, &frame(&[0x06, 0x1f, 0x00, 0x00, 0x0a, 0xe3, 0x00, 0x55, 0x64, 0x01])), Some(Part::new(100, false)));
        assert_eq!(parse(step, &frame(&[0x06, 0x1f, 0x00, 0x00, 0x0a, 0xb1, 0x00, 0x55, 0x32, 0x01])), Some(Part::new(50, true)));
        // The other frame from the scan is the link check (command 55), not a level; a refusal (0F) neither.
        assert_eq!(parse(step, &frame(&[0x06, 0x55, 0x00, 0x00, 0x00, 0x55, 0x00, 0x00, 0x01])), None);
        assert_eq!(parse(step, &frame(&[0x06, 0x1f, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x0f, 0x00])), None);
    }

    // test/check-1205.test.js 'Logitech G321: 24 2B 00 on FF00:0212 interface 3, level at byte 14 of
    // the 27 2B 00 0B answer (issue #84)'
    #[test]
    fn logitech_g321_asks_24_2b_00_and_reads_byte_14() {
        let g321 = entry(0x046d, 0x0b39);
        assert_eq!(g321.name, "Logitech G321");
        let rule = &g321.channel.as_ref().unwrap()[0];
        assert_eq!((rule.usage_page, rule.usage, rule.interface), (Some(0xff00), crate::drivers::table::UsageRule::Is(0x0212), Some(3)));
        let step = &g321.steps[0];
        assert_eq!(step.via, Via::FeatureInput);
        assert_eq!(step.timeout_ms, Some(800));
        assert_eq!(request(step).len(), 67);
        assert_eq!(request(step)[..4], [0x24, 0x2b, 0x00, 0x00]);
        // The frame recorded at 77 % on hardware (address zeroed), padded to the 61-byte input report.
        let mut answer = vec![0x27, 0x2b, 0x00, 0x0b, 0, 0, 0, 0, 0, 0, 0x01, 0x01, 0x01, 0x00, 0x4d];
        answer.resize(61, 0);
        assert_eq!(parse(step, &answer), Some(Part::level(77)));
        let mut other = answer.clone();
        other[3] = 0x0a;
        assert_eq!(parse(step, &other), None);
        assert_eq!(parse(step, &[0x27, 0x2b, 0x00, 0x0b, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0xc8]), None);
        // The owner's scan: the device is found on its FF00:0212 collection.
        let mut d = crate::device::test_device(0x046d, 0x0b39, "G321 LIGHTSPEED", &[(0x0c, 1), (0xff00, 0x0212), (0xff0b, 0x0101)]);
        for c in &mut d.channels {
            c.interface = 3;
        }
        assert_eq!(crate::drivers::table::find(&d).unwrap().name, "Logitech G321");
    }

    #[test]
    fn ajazz_aj179_nl_p_dongle_642e_and_cable_6d2e_read_like_the_aj159_nl_p() {
        let dongle = entry(0x7768, 0x642e);
        assert_eq!(dongle.family.as_deref(), Some("AJAZZ AJ159 NearLink"));
        assert!(!dongle.wired);
        assert!(entry(0x7768, 0x6d2e).wired);
    }

    #[test]
    fn entries_keep_the_js_order_and_fields() {
        let mine = entries();
        let names: Vec<&str> = mine.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(&names[..20], &[
            "HECATE G5 Max",
            "HECATE G5 Max (dock base)",
            "HECATE G5 MAX v2",
            "HECATE G5 Max (cable)",
            "HECATE G3 Max",
            "HECATE G3 Max (cable)",
            "ATK X1 NearLink",
            "ATK X1 NearLink",
            "EWEADN DK87 / DK68 / DK75 / T75 (2.4 GHz receiver)",
            "Icefall PRO G375 (I-CHIP)",
            "AJAZZ AJ159 NearLink",
            "AJAZZ AJ159 NearLink (cable)",
            "Keychron Ultra-Link 8K",
            "SKN Ultra-Link 8K",
            "Lemokey G1",
            "Keychron Link-KM",
            "Keychron 8K mouse",
            "Lemokey 8K mouse",
            "SKN 8K mouse",
            "VGN (Keychron platform)",
        ]);
        assert_eq!(names[90], "Lenovo Wireless VoIP Headset");
        assert_eq!(names[91], "Logitech G321");
        let core = names.iter().position(|n| *n == "HyperX Cloud Core Wireless").unwrap();
        assert_eq!(&names[core + 1..core + 3], ["HyperX Cloud Stinger Core Wireless", "HyperX Cloud Stinger Core Wireless (HP)"], "8dec3be");
        let x2 = names.iter().position(|n| *n == "Logitech G PRO X 2").unwrap();
        assert_eq!(
            names[x2 + 1..x2 + 10],
            ["Dark Project ONIONITE 87 (2.4G)", "Maono PD100W", "Mouse on 1919:1919 receiver", "Yealink BT51 (headset)", "Genesis Zircon 660 Pro", "SMX Bonobo V2 RGB", "SMX Bonobo V2 RGB (cable)", "MelGeek keyboard (MG-Dongle)", "Jabra Link 390"],
            "upgrade-electron 5b32f6e, 519c66b, 00483c3, 830fdfa"
        );
        let v9 = names.iter().position(|n| *n == "MCHOSE V9 PRO").unwrap();
        assert_eq!(names[v9 + 1..v9 + 3], ["ENDORFY Viro Wireless", "Logitech G633, G933"]);
        let g633 = names.iter().position(|n| *n == "Logitech G633, G933").unwrap();
        assert_eq!(names[g633 + 1..g633 + 5], ["Logitech G733", "Logitech G733", "Logitech G733", "Logitech G533"]);
        let g733_ids: Vec<&[u16]> = mine[g633 + 1..g633 + 4].iter().map(|e| e.product_ids.as_slice()).collect();
        assert_eq!(g733_ids, [&[0x0ab5][..], &[0x0afe], &[0x0b1f]], "JS Object.entries order: integer keys ascending");
        assert!(mine.iter().all(|e| e.wake.is_some() == e.name.starts_with("HECATE")));
        assert_eq!(entry(0x1b1c, 0x0a62).family.as_deref(), Some("Corsair HS80 RGB, Virtuoso XT"));
        assert_eq!(entry(0x35bb, 0xa211).family.as_deref(), Some("HECATE G5 Max"));
        // the step options the JS sets
        let s = &entry(0x1532, 0x0528).steps[0];
        assert_eq!((s.via, s.report_id, s.length, s.wait_ms, s.tries), (Via::Feature, 0xff, 64, Some(100), Some(5)));
        let s = &entry(0x0b05, 0x18d7).steps[0];
        assert_eq!((s.via, s.wait_ms, s.tries), (Via::Feature, Some(35), Some(3)));
        let s = &entry(0x0b05, 0x1963).steps[0];
        assert_eq!((s.wait_ms, s.tries), (Some(50), Some(4)));
        let s = &entry(0x0951, 0x1740).steps[1]; // after the optional link question
        assert_eq!((s.wait_ms, s.tries, request(s).len()), (Some(20), Some(8), 64));
        assert_eq!(&request(s)[..12], &[0xff, 0x07, 0x00, 0xfd, 0x04, 0x0c, 0xf1, 0x02, 0x01, 0x04, 0xf0, 0x0c]);
        assert_eq!(request(&entry(0x1038, 0x230a).steps[0]), vec![0x00, 0xb0]);
        assert_eq!(request(&entry(0x1038, 0x2244).steps[0]).len(), 64);
        let hs80 = request(&entry(0x1b1c, 0x0a69).steps[0]);
        assert_eq!((hs80.len(), &hs80[..5]), (64, &[0x02, 0x08, 0x02, 0x0f, 0x00][..]));
        let g533 = entry(0x046d, 0x0a66);
        assert_eq!(g533.channel.as_ref().unwrap()[0].interface, Some(3));
        assert_eq!(&request(&g533.steps[0])[..4], &[0x11, 0xff, 0x07, 0x01]);
        assert_eq!(request(&entry(0x046d, 0x0aa7).steps[0])[2..4], [0x06, 0x0d]);
        assert_eq!(request(&entry(0x046d, 0x0a5c).steps[0]).len(), 20);
    }

    // test/recheck-1201.test.js 'HECATE G5 Max: read as HECATE's own app reads it'
    #[test]
    fn hecate_read_as_hecates_own_app_reads_it() {
        let step = &entry(0x35bb, 0xa00b).steps[0];
        assert_eq!(parse(step, &frame(&[0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x01, 64, 0])), Some(Part::new(64, false)));
        assert_eq!(parse(step, &frame(&[0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x00, 64, 1])), Some(OFFLINE), "headset not on the air");
        assert_eq!(parse(step, &frame(&[0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x01, 100, 2])), Some(Part::new(100, false)), "2 is full");
        assert_eq!(parse(step, &frame(&[0xd0, 0x35, 0xbb, 0x01, 0x00, 0x01, 64, 0])), None, "the echo of the request");
        let cable = &entry(0x35bb, 0xa211).steps[0];
        assert_eq!(parse(cable, &frame(&[0xe0, 0x35, 0xbb, 0x07, 0x00, 0x00, 55, 1])), Some(Part::new(55, true)), "on the cable it is always there");
    }

    // test/scan-1130.test.js 'HECATE G5 Max: receiver, dock base and cable replies (#310)'
    #[test]
    fn hecate_receiver_dock_and_cable_replies() {
        let rx = entry(0x35bb, 0xa00b);
        let dock = entry(0x35bb, 0xa228);
        assert_eq!(request(&rx.steps[0]), vec![0xd0, 0x35, 0xbb, 0x01, 0x00]);
        assert_eq!(parse(&rx.steps[0], &[0xd0, 0x35, 0xbb, 0x0a, 0, 1, 73, 0]), Some(Part::new(73, false)));
        assert_eq!(parse(&dock.steps[0], &[0xd0, 0x35, 0xbb, 0x0a, 0, 1, 73, 1]), Some(Part::new(73, true)));
        assert_eq!(parse(&rx.steps[0], &[0xd0, 0x35, 0xbb, 0x01, 0, 0, 0, 0]), None);
        assert_eq!(parse(&rx.steps[0], &[0x4a, 0x4c, 0, 0, 0, 0, 0, 0]), None);
        let cable = entry(0x35bb, 0xa211);
        assert_eq!(parse(&cable.steps[0], &[0xe0, 0x35, 0xbb, 0x07, 0, 1, 40, 1]), Some(Part::new(40, true)));
        for id in [0xa229, 0xa23e] {
            assert!(std::ptr::eq(entry(0x35bb, id), cable));
        }
        assert_eq!(request(&entry(0x35bb, 0xa23f).steps[0])[0], 0xd0);
        assert_eq!(request(&cable.steps[0])[0], 0xe0);
        assert!(parse(&rx.steps[0], &[0xd0, 0x35]).is_none(), "a short frame");
    }

    fn device_with_paths(vendor_id: u16, product_id: u16, channels: &[(&str, u16, u16, i32)]) -> LogicalDevice {
        let mut d = test_device(vendor_id, product_id, "", &[]);
        d.channels = channels
            .iter()
            .map(|&(path, usage_page, usage, interface)| Channel { path: CString::new(path).unwrap(), usage_page, usage, interface })
            .collect();
        d
    }

    // test/recheck-1201.test.js 'HECATE: the collections are picked by their Windows path' (the
    // channel order; the wake and its cooldown are the engine's, tested in tabled.rs)
    #[test]
    fn hecate_collections_are_picked_by_their_windows_path() {
        let rx = device_with_paths(0x35bb, 0xa00b, &[
            (r"\\?\hid#vid_35bb&pid_a00b&mi_03&col04#x", 0xff02, 2, -1),
            (r"\\?\hid#vid_35bb&pid_a00b&mi_03&col03#x", 0xff02, 2, -1),
            (r"\\?\hid#vid_35bb&pid_a00b&mi_03&col02#x", 0x0c, 1, -1),
        ]);
        let e = entry(0x35bb, 0xa00b);
        let order: Vec<String> = channels_for(&rx, e.channel.as_deref()).iter().map(|c| c.path_str()[c.path_str().len() - 8..].to_string()).collect();
        assert_eq!(order, ["&col03#x", "&col04#x"], "its own collection first, then the other 0xFF02 one");
        let wake = e.wake.as_ref().unwrap();
        assert_eq!((wake.request.clone(), wake.wait_ms), (vec![0xed, 0x01], Some(200)));
        let led: Vec<&Channel> = channels_for(&rx, Some(&wake.channel));
        assert_eq!(led.len(), 1);
        assert!(led[0].path_str().ends_with("&col04#x"), "the wake-up goes to the LED collection");
        // the dock base and v2 use interface 4, the cable col02 / col03
        let dock = entry(0x35bb, 0xa228);
        assert!(dock.channel.as_ref().unwrap()[0].path.as_ref().unwrap().is_match("MI_04&COL03"));
        assert!(entry(0x35bb, 0xa211).wake.as_ref().unwrap().channel[0].path.as_ref().unwrap().is_match("mi_03&col03"));
    }

    // test/protocols.test.js 'ATK NearLink asks for power info on the report id ATK's hub uses and
    // matches the request code'
    #[test]
    fn atk_nearlink_report_ids_and_request_code() {
        let dongle = entry(0x373b, 0x108c);
        assert_eq!(&request(&dongle.steps[0])[..4], &[0x05, 0x01, 0x00, 0x1a]);
        assert_eq!(&request(&dongle.fallback_steps.as_ref().unwrap()[0])[..4], &[0x04, 0x01, 0x00, 0x1a]);
        let pages: Vec<Option<u16>> = dongle.channel.as_ref().unwrap().iter().map(|c| c.usage_page).collect();
        assert_eq!(pages, [Some(0xffb2), Some(0xffb1)]);
        assert!(dongle.fallback_on_refusal);
        for id in [0x108b, 0x1179, 0x11b5, 0x1156] {
            let e = entry(0x373b, id);
            assert_eq!(&request(&e.steps[0])[..4], &[0x04, 0x01, 0x00, 0x1a]);
            assert_eq!(&request(&e.fallback_steps.as_ref().unwrap()[0])[..4], &[0x05, 0x01, 0x00, 0x1a]);
            assert!(e.fallback_on_refusal);
        }
        let x1 = &entry(0x373b, 0x108b).steps[0];
        assert_eq!(parse(x1, &frame(&[0x04, 0x01, 0x00, 0x1a, 0, 0, 0, 0, 71, 1])), Some(Part::new(71, true)));
        assert_eq!(parse(x1, &frame(&[0x04, 0x01, 0x00, 0x1a, 0, 0, 0, 0, 101, 0])), Some(Part::new(100, false)));
        assert_eq!(parse(x1, &frame(&[0x04, 0x02, 0x00, 0x1a, 0, 0, 0, 0, 71, 1])), None);
        assert_eq!(parse(x1, &frame(&[0x04, 0x01, 0x00, 0x1a, 0, 0, 0, 0, 0, 0])), Some(OFFLINE));
        // test/webdrivers-2026-11-27.test.js
        assert_eq!(entry(0x373b, 0x1179).name, "ATK X1 NearLink");
        assert_eq!(entry(0x391d, 0x1a35).name, "VGN (Keychron platform)");
    }

    // test/protocols.test.js 'Ultra-Link 8K (Keychron and SKN) asks b3 06 and reads level |
    // charging at byte 20'
    #[test]
    fn ultra_link_asks_b3_06_and_reads_byte_20() {
        for vendor_id in [0x3434, 0x362d] {
            let step = &entry(vendor_id, 0xd028).steps[0];
            let r = request(step);
            assert_eq!((&r[..3], r.len()), (&[0xb3, 0x06, 0x00][..], 64));
            // From HaloBattery issue #373: an M6 8K at 99%, then on its charger.
            let mut reply = vec![
                0xb4, 0x06, 0x00, 0x44, 0x44, 0x04, 0x90, 0x01, 0x20, 0x03, 0x40, 0x06, 0x80, 0x0c, 0x88, 0x13, 0x15, 0x05, 0x04, 0x0a, 0x63, 0x00,
            ];
            assert_eq!(parse(step, &frame(&reply)), Some(Part::new(99, false)));
            reply[20] = 0xe3;
            assert_eq!(parse(step, &frame(&reply)), Some(Part::new(99, true)));
            let mut echo = vec![0xb3, 0x06];
            echo.extend([0u8; 30]);
            assert_eq!(parse(step, &frame(&echo)), None, "an echo");
        }
        let e = entry(0x391d, 0x1a23);
        assert_eq!((e.kind, e.channel.as_ref().unwrap()[0].usage_page), ("mouse", Some(0xffc1)));
    }

    // test/recheck-1201.test.js 'Keychron Ultra-Link 8K: the pushed b6 e2 status counts too (#164: 85 %)'
    #[test]
    fn ultra_link_pushed_b6_e2_status_counts_too() {
        let step = &entry(0x362d, 0xd028).steps[0];
        assert_eq!(parse(step, &frame(&[0xb6, 0xe2, 0x01, 0x01, 0x00, 0x55, 0x00, 0x02, 0x05])), Some(Part::new(85, false)));
        assert_eq!(parse(step, &frame(&[0xb6, 0xe2, 0x01, 0x01, 0x01, 0x40])), Some(Part::new(0x40, true)));
        assert_eq!(parse(step, &frame(&[0xb6, 0xe2, 0x01, 0x00, 0x00, 0x55])), None, "not linked");
        let mut b4 = frame(&[0xb4, 0x06]);
        b4[20] = 0x80 | 70;
        assert_eq!(parse(step, &b4), Some(Part::new(70, true)));
        // level 0 or above 100 in the b4 06 reply is off; a short b6 e2 is not read as one
        b4[20] = 0x80;
        assert_eq!(parse(step, &b4), Some(OFFLINE));
        assert_eq!(parse(step, &[0xb6, 0xe2, 0x01, 0x01, 0x00]), None);
        assert_eq!(parse(step, &[0xb4, 0x06, 0x00]), None);
    }

    // test/check-1203 'AJAZZ AJ159 NearLink 7768:6426 (#345): class 05 info read on FFB2, level at
    // byte 13, pushes accepted'
    #[test]
    fn ajazz_aj159_nearlink_reads_its_info_block_and_pushes() {
        let dev = test_device(0x7768, 0x6426, "", &[(0xffb2, 1)]);
        let e = crate::drivers::table::find(&dev).unwrap();
        assert_eq!(e.name, "AJAZZ AJ159 NearLink");
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        assert_eq!(request(&e.steps[0])[..6], [0x06, 0x05, 0x01, 0x00, 0x00, 0x00]);
        let mut info = vec![0x06, 0x05, 0x24, 0x00, 0x00, 0x01, 0x00, 0x26, 0x6d, 0, 0, 0, 0, 77];
        info.resize(64, 0);
        assert_eq!(parse(&e.steps[0], &info), Some(Part::level(77)));
        let mut asleep = info.clone();
        asleep[7] = 0;
        asleep[8] = 0;
        assert_eq!(parse(&e.steps[0], &asleep), None, "an empty block is no answer, not 0 %");
        // the frame from #345's scan: 50 %, charge byte 0
        assert_eq!(parse(&e.steps[0], &[0x06, 0xfa, 0x03, 0x00, 0x00, 0x03, 0x32, 0x00, 0x00]), Some(Part::new(50, false)));
        assert_eq!(parse(&e.steps[0], &[0x06, 0xfa, 0x02, 0x00, 0x00, 0x06, 0x00, 0x00]), None, "the mode push");
        assert_eq!(parse(&e.steps[0], &[0x06, 0xfa, 0x03, 0x00, 0x00, 0x03, 0x32, 0x01]), Some(Part::new(50, false)), "the dongle relays charge 1 unreliably");
        let wired = crate::drivers::table::find(&test_device(0x7768, 0x6d26, "", &[(0xffb2, 1)])).unwrap();
        assert!(wired.wired);
        assert_eq!(parse(&wired.steps[0], &[0x06, 0xfa, 0x03, 0x00, 0x00, 0x03, 0x32, 0x01]), Some(Part::new(50, true)));
        assert_eq!(wired.family.as_deref(), Some("AJAZZ AJ159 NearLink"));
    }

    // test/check-1203 'EWEADN receiver 056d:c077 (#350): getPoorNum 1F on report 6, level and state
    // after the header'
    #[test]
    fn eweadn_receiver_reads_get_poor_num() {
        let dev = test_device(0x056d, 0xc077, "", &[(0xff87, 0x20), (0xff88, 0x21)]);
        let e = crate::drivers::table::find(&dev).unwrap();
        assert_eq!(e.kind, "keyboard");
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let r = request(&e.steps[0]);
        assert_eq!(r.len(), 33);
        assert_eq!(r[..8], [0x06, 0x1f, 0x00, 0x00, 0x19, 0x38, 0x00, 0x00]);
        let reply = |level: u8, state: u8| {
            let mut f = vec![0x06, 0x1f, 0x00, 0x00, 0x19, 0, 0, 0, level, state, 0];
            f.resize(33, 0);
            f
        };
        assert_eq!(parse(&e.steps[0], &reply(64, 0)), Some(Part::new(64, false)));
        assert_eq!(parse(&e.steps[0], &reply(80, 1)), Some(Part::new(80, true)));
        assert_eq!(parse(&e.steps[0], &reply(0, 2)), Some(Part::new(100, false)));
        assert_eq!(parse(&e.steps[0], &reply(0, 0)), None);
        assert_eq!(parse(&e.steps[0], &[0x06, 0x12, 0x00, 0x00, 0, 0, 0, 0, 50, 0, 0]), None, "another command's reply");
    }

    // test/protocols.test.js 'Razer Barracuda X Chroma reads level (0x21) and cable (0x2a) from its dongle'
    #[test]
    fn razer_barracuda_x_chroma_reads_level_and_cable() {
        let barracuda = entry(0x1532, 0x0574);
        assert_eq!(barracuda.name, "Razer Barracuda X Chroma");
        // Captured from a real dongle: byte 8 is 0x80 here, 95% in byte 13.
        let reply = [0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0x80, 0x80, 0x21, 0x01, 0x01, 0x5f];
        assert_eq!(parse(&barracuda.steps[0], &frame(&reply)), Some(Part::level(95)));
        let cable = |b: u8| frame(&[0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0x80, 0x80, 0x2a, 0x01, 0x01, b]);
        assert_eq!(parse(&barracuda.steps[1], &cable(0)), Some(Part::charging(false)));
        assert_eq!(parse(&barracuda.steps[1], &cable(1)), Some(Part::charging(true)));
        assert_eq!(parse(&barracuda.steps[1], &frame(&reply)), None, "the battery reply isn't the cable's");
        assert_eq!(parse(&barracuda.steps[1], &cable(2)), None);
        let r = request(&barracuda.steps[1]);
        assert_eq!(&r[..11], &[0x02, 0x00, 0x60, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x80, 0x2a], "razerHeadsetRequest(0x2a): domain 0x80");
        let d = test_device(0x1532, 0x0574, "", &[(0x59, 1), (0xff13, 1), (0x0c, 1), (0x0b, 5), (0xff14, 1)]);
        assert_eq!(crate::drivers::detect(&d).map(|drv| drv.id()), Some("tabled"));
    }

    // test/protocols.test.js 'Razer BlackShark V3 asks class 0x21 with the XOR byte and reads byte 13'
    #[test]
    fn blackshark_v3_asks_class_0x21_and_reads_byte_13() {
        let step = &entry(0x1532, 0x0577).steps[0];
        let r = request(step);
        assert_eq!(&r[..11], &[0x02, 0x00, 0x60, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x80, 0x21]);
        assert_eq!(r[62], 0xc7); // as Joule logs it
        assert_eq!(r.len(), 64);
        assert_eq!(parse(step, &frame(&[0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0, 0x80, 0x21, 0x01, 0x01, 35])), Some(Part::level(35)));
        assert_eq!(parse(step, &frame(&[0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0, 0x80, 0x21, 0x01, 0x01, 0xff])), Some(OFFLINE));
        // From the issue #21 scan: class 0x60, not the battery.
        assert_eq!(parse(step, &frame(&[0x02, 0x02, 0x60, 0, 0, 0, 0x0a, 0, 0, 0x80, 0x60, 0x01, 0x06, 0x08])), None);
        // the headset's own push (02 at byte 11) counts; the V2's 0x61 at byte 2 does not here
        assert_eq!(parse(step, &frame(&[0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0, 0x80, 0x21, 0x02, 0x01, 36])), Some(Part::level(36)));
        assert_eq!(parse(step, &frame(&[0x02, 0x02, 0x61, 0, 0, 0, 0x05, 0, 0, 0x80, 0x21, 0x01, 0x01, 36])), None);
    }

    // test/protocols.test.js 'Razer BlackShark V3 for PlayStation 1532:101E: the V3 class 0x21 frame on FF14 (#516)'
    #[test]
    fn blackshark_v3_for_playstation_101e_asks_the_v3_class_0x21_on_ff14() {
        let ps = entry(0x1532, 0x101e);
        assert_eq!(ps.name, "Razer BlackShark V3 for PlayStation");
        let step = &ps.steps[0];
        let r = request(step);
        assert_eq!(&r[..13], &[0x02, 0x00, 0x60, 0, 0, 0, 0x04, 0, 0, 0x80, 0x21, 0, 0]);
        assert_eq!(r[62], 0xc7);
        assert_eq!(parse(step, &frame(&[0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0, 0x80, 0x21, 0x01, 0x01, 31])), Some(Part::level(31)));
        // From the owner's scan: Synapse's EQ-bands reply (class 0x15), not the battery.
        let mut eq = frame(&[0x02, 0x02, 0x60, 0, 0, 0, 0x0f, 0, 0, 0x80, 0x15, 0x01, 0x0b, 0x05, 0, 0, 0x03, 0x03, 0, 0, 0x02, 0x03, 0x01, 0x01]);
        eq[62] = 0xf4;
        assert_eq!(parse(step, &eq), None);
        let d = test_device(0x1532, 0x101e, "", &[(0x0c, 1), (0xff13, 1), (0xff14, 1)]);
        assert_eq!(crate::drivers::detect(&d).map(|drv| drv.id()), Some("tabled"));
    }

    // test/check-1217.test.js 'SMX Bonobo V2 RGB 248a:8373 / fb01: 05 24 FA 48, level 100 x (raw - 750) / 235 (#530)'
    #[test]
    fn smx_bonobo_v2_rgb_05_24_fa_48_level_from_raw() {
        let rx = entry(0x248a, 0x8373);
        let cable = entry(0x248a, 0xfb01);
        assert!(rx.name == "SMX Bonobo V2 RGB" && cable.wired);
        let r = request(&rx.steps[0]);
        assert_eq!((&r[..4], r.len()), (&[0x05, 0x24, 0xfa, 0x48][..], 33));
        let raw = |raw: u16| pad(&[0x05, 0x00, 0xfa, 0x48, (raw & 0xff) as u8, (raw >> 8) as u8], 33);
        let p = |e: &Entry, f: &[u8]| (e.steps[0].parse)(f, 0, &Partial::default());
        assert_eq!(p(rx, &raw(985)), Some(Part::level(100)));
        assert_eq!(p(rx, &raw(868)), Some(Part::level(50)));
        assert_eq!(p(rx, &raw(700)), Some(Part::level(0)));
        assert_eq!(p(rx, &raw(0)), None);
        assert_eq!(p(rx, &pad(&[0x05, 0x00, 0xfa, 0x49, 1, 2], 33)), None);
        assert_eq!(p(cable, &raw(868)), Some(Part::new(50, true)));
        for id in ["248a:8373", "248a:fb01"] {
            assert!(crate::unconfirmed::IDS.contains(&id), "{id}");
        }
    }

    // test/check-1217.test.js 'HyperX Cloud Stinger Core Wireless dongles use the Cloud Core request (#526)'
    #[test]
    fn hyperx_cloud_stinger_core_wireless_dongles_use_the_cloud_core_request() {
        let core = request(&entry(KINGSTON, 0x173f).steps[0]);
        for (vendor_id, product_id) in [(KINGSTON, 0x170b), (HP, 0x0a93), (HP, 0x0a8e)] {
            let e = entry(vendor_id, product_id);
            assert!(e.name.contains("Stinger Core"), "{product_id:04x}");
            assert_eq!(request(&e.steps[0]), core);
            assert!(crate::unconfirmed::IDS.contains(&format!("{vendor_id:04x}:{product_id:04x}").as_str()));
        }
    }

    // test/protocols.test.js 'MCHOSE V9 PRO reads like the X9'
    #[test]
    fn mchose_v9_pro_reads_like_the_x9() {
        static MINE: std::sync::LazyLock<Vec<Entry>> = std::sync::LazyLock::new(entries);
        let named = |product: &str| find_in(&MINE, &test_device(0x291d, 0x385d, product, &[]));
        let v9 = &named("MCHOSE V9 PRO").expect("the V9 PRO").steps[0];
        // the same generic C-Media dongle id under other headsets' names isn't claimed (#318, #488)
        assert!(named("GEAR SX2 Ultra").is_none());
        assert!(named("Skadi HSW191B").is_none());
        assert!(named("").is_none());
        assert!(named("MCHOSE G9 Pro").is_some());
        assert!(named("V9PRO").is_some());
        assert_eq!(&request(v9)[..3], &[0x55, 0x65, 0x01]);
        assert_eq!(parse(v9, &frame(&[0x55, 0x65, 0x32, 0x02])), Some(Part::new(50, false)));
        assert_eq!(parse(v9, &frame(&[0x55, 0x65, 0x64, 0x04])), Some(Part::new(100, false))); // #43's scan
        assert_eq!(parse(v9, &frame(&[0x55, 0x65, 0x32, 26])), Some(OFFLINE));
        assert_eq!(parse(v9, &frame(&[0x55, 0x0a])), Some(OFFLINE));
        assert_eq!(parse(v9, &frame(&[0x55, 0x65, 0x32, 0x05])), None);
    }

    // test/check-1219 'MCHOSE V9 PRO firmware 0024 answers state 0 on battery (#43): 55 65 28 00 = 40 %'
    #[test]
    fn mchose_v9_pro_firmware_0024_answers_state_0_on_battery() {
        static MINE: std::sync::LazyLock<Vec<Entry>> = std::sync::LazyLock::new(entries);
        let v9 = &find_in(&MINE, &test_device(0x291d, 0x385d, "MCHOSE V9 PRO", &[])).unwrap().steps[0];
        assert_eq!(parse(v9, &frame(&[0x55, 0x65, 0x28, 0x00])), Some(Part::new(40, false)));
        assert_eq!(parse(v9, &[0x55, 0x65, 0x32, 0x03]), Some(Part::new(50, true)));
        assert_eq!(parse(v9, &[0x55, 0x65, 0x00, 0x00]), None);
        // other headsets on the shared parser keep the strict states
        let x9 = &crate::drivers::table::find(&test_device(0x3837, 0x6045, "", &[(0xff90, 1)])).unwrap().steps[0];
        assert_eq!(parse(x9, &[0x55, 0x65, 0x28, 0x00]), None);
    }

    // test/check-1221 'MCHOSE S9 PRO 291d:385d (#583): the V9 PRO entry by name (M HUB BLK 55 65 01); other 385d names left out'
    #[test]
    fn mchose_s9_pro_takes_the_v9_pro_entry_by_name() {
        // the reporter's channels
        let chans = [(0xff82, 1), (0x0c, 1), (0xff22, 1), (0x0b, 1), (0xff90, 1)];
        let e = find(&test_device(0x291d, 0x385d, "MCHOSE S9 PRO", &chans)).unwrap();
        assert_eq!(e.name, "MCHOSE V9 PRO");
        assert_eq!(request(&e.steps[0])[..3], [0x55, 0x65, 0x01]);
        assert_eq!(parse(&e.steps[0], &[0x55, 0x65, 0x28, 0x02]), Some(Part::new(40, false)));
        assert!(find(&test_device(0x291d, 0x385d, "GEAR SX1 Ultra", &chans)).is_none(), "#577 shares the id");
        assert!(find(&test_device(0x291d, 0x385d, "Secret Gear SX2 Ultra", &chans)).is_none());
    }

    // test/protocols.test.js 'switched-off devices read as off instead of a made-up level' (G733)
    #[test]
    fn g733_error_answer_is_off_and_other_answers_are_skipped() {
        let g733 = &entry(0x046d, 0x0ab5).steps[0];
        assert_eq!(parse(g733, &pad(&[0x11, 0xff, 0xff, 0x08, 0x0a, 0x05], 20)), Some(OFFLINE));
        // Answers to other software's requests are not this headset's battery
        assert_eq!(parse(g733, &pad(&[0x11, 0xff, 0xff, 0x08, 0x1c, 0x05], 20)), None);
        assert_eq!(parse(g733, &pad(&[0x11, 0xff, 0x04, 0x0a, 0x0f, 0xa0, 1], 20)), None);
        assert_eq!(parse(g733, &pad(&[0x11, 0xff, 0x08, 0x1a, 0x0f, 0xa0, 1], 20)), None);
        // 0x0fa0 = 4000 mV on the G633 curve (between 4100 = 100 and 3950 = 80: 86.67 -> 87)
        let g633 = &entry(0x046d, 0x0a5c).steps[0];
        assert_eq!(parse(g633, &pad(&[0x11, 0xff, 0x08, 0x0a, 0x0f, 0xa0, 0x03], 20)), fields(87, true, 4000));
        // and on the 0ab5 G733's own curve (between 4001 = 80 and 3968 = 75: 79.85 -> 80)
        assert_eq!(parse(g733, &pad(&[0x11, 0xff, 0x08, 0x0a, 0x0f, 0xa0, 0x03], 20)), fields(80, true, 4000));
    }

    // test/research-1210.test.js 'Logitech G733: G HUB curve per model (#402)'
    #[test]
    fn logitech_g733_g_hub_curve_per_model() {
        let level = |product_id: u16, mv: u32| {
            let e = entry(0x046d, product_id);
            parse(&e.steps[0], &pad(&[0x11, 0xff, 0x08, 0x0a, (mv >> 8) as u8, (mv & 0xff) as u8, 0x01], 20))
        };
        let capacity = |product_id: u16, mv: u32| level(product_id, mv).and_then(|p| p.fields().and_then(|f| f.capacity));
        assert_eq!(capacity(0x0afe, 3820), Some(83));
        assert_eq!(capacity(0x0afe, 3802), Some(73));
        assert_eq!(capacity(0x0afe, 3870), Some(100));
        assert_eq!(capacity(0x0ab5, 3820), Some(50));
        assert_eq!(capacity(0x0b1f, 3820), Some(55));
        assert_eq!(level(0x0afe, 3400), Some(OFFLINE));
        assert_eq!(capacity(0x0a5c, 3820), Some(54)); // the G633 keeps its curve
        for id in [0x0ab5, 0x0afe, 0x0b1f] {
            assert_eq!(entry(0x046d, id).name, "Logitech G733");
        }
        assert_eq!(entry(0x046d, 0x0a87).name, "Logitech G633, G933");
    }

    // test/check-1219 'Logitech PRO X Wireless 046d:0aba (#550): its own G HUB curve, 3766 mV is about 53 %'
    #[test]
    fn logitech_pro_x_wireless_has_its_own_g_hub_curve() {
        let e = entry(0x046d, 0x0aba);
        assert_eq!(e.name, "Logitech PRO X Wireless");
        let at = |mv: u32| {
            parse(&e.steps[0], &pad(&[0x11, 0xff, 0x06, 0x0d, (mv >> 8) as u8, (mv & 0xff) as u8, 0x01], 20)).and_then(|p| p.fields().and_then(|f| f.capacity))
        };
        assert_eq!(at(3766), Some(53));
        assert!(at(4102).unwrap() >= 99);
        assert!((21..35).contains(&at(3700).unwrap()));
        for id in [0x0aa7, 0x0aaa, 0x0afb, 0x0afc] {
            assert_eq!(entry(0x046d, id).name, "Logitech G PRO");
        }
    }

    // test/protocols.test.js 'Logitech headsets convert voltage through the model curve'
    #[test]
    fn logitech_headsets_convert_voltage_through_the_model_curve() {
        let g733 = &entry(0x046d, 0x0a5c).steps[0]; // the JS test moved to the G633 (f976486)
        let at = |mv: u32, state: u8| parse(g733, &pad(&[0x11, 0xff, 8, 0x0a, (mv >> 8) as u8, (mv & 0xff) as u8, state], 20));
        assert_eq!(at(4100, 1), fields(100, false, 4100));
        assert_eq!(at(3750, 1), fields(40, false, 3750));
        assert_eq!(at(3750, 3).unwrap().fields().unwrap().charging, Some(true));
        assert_eq!(at(3000, 1), Some(OFFLINE));
        assert_eq!(parse(g733, &[0x11, 0xff, 8, 0x0a, 0x0f, 0xa0]), None, "a short frame");
    }

    // test/protocols.test.js 'mice on the Compx receiver chip use the VXE protocol, other chips with
    // the same name do not': the NearLink layout of 373b:108b is not kysona's
    #[test]
    fn atk_nearlink_layout_is_not_routed_to_kysona() {
        let d = test_device(0x373b, 0x108b, "", &[(1, 2), (1, 6), (0xffb1, 1), (0xffb2, 1)]);
        assert_ne!(crate::drivers::detect(&d).map(|drv| drv.id()), Some("kysona"));
    }

    // test/protocols.test.js 'Logitech G535 tries the HID++ collection first, then the media-key one'
    #[test]
    fn g535_tries_hidpp_first_then_media_keys() {
        let g535 = entry(0x046d, 0x0ac4);
        let d = device_with_paths(0x046d, 0x0ac4, &[("media", 0x0c, 1, 3), ("hidpp", 0xff43, 0x0202, 3)]);
        let order: Vec<String> = channels_for(&d, g535.channel.as_deref()).iter().map(|c| c.path_str()).collect();
        assert_eq!(order, ["hidpp", "media"]);
    }

    // test/headsets-2026-11-27.test.js 'HyperX, Corsair and SteelSeries ids join their families'
    #[test]
    fn hs80_on_its_cable_is_wired() {
        assert!(entry(0x1b1c, 0x0a69).wired);
        let s = &entry(0x1b1c, 0x0a69).steps[0];
        // 01 00 02 00 <lo hi>: the receiver target answers, 0x03b6 = 950 tenths = 95 %
        assert_eq!(parse(s, &frame(&[0x01, 0x00, 0x02, 0x00, 0xb6, 0x03])), Some(Part::level(95)));
    }

    // test/headsets-2026-11-27.test.js 'FIFINE HT6 reads like the X9, with 55 0A meaning off'
    #[test]
    fn fifine_ht6_reads_like_the_x9() {
        let s = &entry(0x3142, 0x00c3).steps[0];
        assert_eq!(&request(s)[..4], &[0x55, 0x65, 0x01, 0x00]);
        assert_eq!(parse(s, &frame(&[0x55, 0x65, 80, 3])), Some(Part::new(80, true)));
        assert_eq!(parse(s, &frame(&[0x55, 0x65, 80, 0x1a])), Some(OFFLINE));
        assert_eq!(parse(s, &frame(&[0x55, 0x0a])), Some(OFFLINE));
    }

    // test/headsets-2026-11-27.test.js 'Corsair SABRE v3 PRO: Slipstream V2 frame, 513 bytes to the receiver'
    #[test]
    fn sabre_v3_pro_slipstream_v2_frame() {
        let rx = &entry(0x1b1c, 0x2b42).steps[0];
        let r = request(rx);
        assert_eq!(r.len(), 513);
        assert_eq!(&r[..6], &[0x00, 0x01, 0x01, 0x01, 0x02, 0x0f]);
        assert_eq!(parse(rx, &[0x01, 0x00, 0x01, 0x02, 0x00, 0xac, 0x03]), Some(Part::level(94)));
        assert_eq!(parse(rx, &[0x00, 0x00, 0x04, 0x0d, 0, 0, 0]), None);
        let cable = &entry(0x1b1c, 0x2b43).steps[0];
        let r = request(cable);
        assert_eq!(&r[..6], &[0x00, 0x00, 0x01, 0x01, 0x02, 0x0f]);
        assert_eq!(r.len(), 65);
        assert_eq!(parse(cable, &[0x00, 0x00, 0x01, 0x02, 0x00, 0xac, 0x03]), Some(Part::level(94)));
        assert_eq!(parse(cable, &[0x00, 0x00, 0x01, 0x02, 0x01, 0xac, 0x03]), Some(OFFLINE));
    }

    // test/headsets-2026-11-27.test.js 'Razer V2 HyperSpeed and Kraken V4: the V3 frame by domain'
    #[test]
    fn razer_v2_hyperspeed_and_kraken_v4_by_domain() {
        let rx = &entry(0x1532, 0x0565).steps[0];
        assert_eq!(request(rx)[9], 0x80);
        assert_eq!(request(rx)[62], 0xc7); // XOR for domain 0x80, command 0x21
        let cable = &entry(0x1532, 0x056b).steps[0];
        assert_eq!(request(cable)[9], 0x00);
        assert_eq!(request(cable)[62], 0x47);
        let reply = frame(&[0x02, 0x00, 0x61, 0, 0, 0, 5, 0, 0, 0x80, 0x21, 0x01, 0x01, 87]);
        assert_eq!(parse(rx, &reply), Some(Part::level(87)));
        assert_eq!(parse(rx, &frame(&[0x02, 0x00, 0x61, 0, 0, 0, 5, 0, 0, 0x80, 0x21, 0x01, 0x01, 0xff])), Some(OFFLINE));
        assert_eq!(&request(&entry(0x1532, 0x0576).steps[0])[..11], &[0x02, 0x00, 0x60, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x80, 0x21]); // the V3 entry is unchanged
        // the cable takes a reply as 0x00 or 0x80
        assert_eq!(parse(cable, &reply), Some(Part::level(87)));
        assert!(std::ptr::eq(entry(0x1532, 0x0567), entry(0x1532, 0x056e)));
        // none of the new headset entries steals a device another driver reads
        assert_eq!(entry(0x1532, 0x0577).name, "Razer BlackShark V3");
    }

    // test/headsets-2026-11-27.test.js 'none of the new headset entries steals a device another
    // driver reads'; test/protocols.test.js (the BlackShark V3 and G733 routes)
    #[test]
    fn devices_are_routed_to_tabled_only_on_their_collection() {
        let id = |d: &LogicalDevice| crate::drivers::detect(d).map(|drv| drv.id());
        let v2 = device_with_paths(0x1532, 0x0565, &[("a", 0xff14, 0x01, 3)]);
        assert_eq!(id(&v2), Some("tabled"));
        let v2_other = device_with_paths(0x1532, 0x0565, &[("a", 0xff00, 0x01, 3)]);
        assert_eq!(id(&v2_other), None);
        let v3 = test_device(0x1532, 0x0577, "", &[(0x0c, 1), (0xff13, 1), (0x0b, 5), (0xff14, 1)]);
        assert_eq!(id(&v3), Some("tabled"));
        let g733 = device_with_paths(0x046d, 0x0ab5, &[("a", 0xff43, 0x0202, 3), ("b", 0xff00, 2, 2)]);
        assert_eq!(id(&g733), Some("tabled"));
    }

    // test/research-1210.test.js 'HECATE G3 Max (#453), ENDORFY Viro (#401), HUAWEI CD28-S (#319), MSI
    // GM41 (#155)': the HECATE and ENDORFY parts (CD28-S in devices2, GM41 in msi_gm41.rs)
    #[test]
    fn hecate_g3_max_and_endorfy_viro() {
        let hex = |s: &str| s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect::<Vec<u8>>();
        let g3 = entry(0x35bb, 0xa22b);
        assert_eq!((g3.name.as_str(), g3.family.as_deref()), ("HECATE G3 Max", Some("HECATE G3 Max")));
        assert_eq!(request(&g3.steps[0]), [0xd0, 0x35, 0xbb, 0x01, 0x00]);
        assert_eq!(parse(&g3.steps[0], &hex("d0 35 bb 04 00 01 5a 00")), Some(Part::new(90, false)));
        assert!(!g3.wired);
        assert_eq!(entry(0x35bb, 0xa226).name, "HECATE G3 Max");
        let cable = entry(0x35bb, 0xa22a);
        assert!(cable.wired);
        assert_eq!((cable.name.as_str(), cable.family.as_deref()), ("HECATE G3 Max (cable)", Some("HECATE G3 Max")));
        assert_eq!(request(&cable.steps[0])[0], 0xe0);
        assert_eq!(entry(0x35bb, 0xa225).name, "HECATE G3 Max (cable)");
        // the collections HECATE's device files name
        let path = |e: &Entry| match &e.channel.as_ref().unwrap()[0].path {
            Some(re) => re.as_str().to_string(),
            None => String::new(),
        };
        let wake = |e: &Entry| e.wake.as_ref().unwrap().channel[0].path.as_ref().map(|re| re.as_str().to_string());
        assert_eq!((path(g3), wake(g3).as_deref()), ("(?i)mi_03&col03".to_string(), Some("(?i)mi_03&col04")));
        assert_eq!((path(cable), wake(cable).as_deref()), ("(?i)mi_03&col02".to_string(), Some("(?i)mi_03&col03")));

        let viro = entry(0x3738, 0x00ee);
        assert_eq!((viro.name.as_str(), viro.kind), ("ENDORFY Viro Wireless", "headset"));
        assert_eq!(request(&viro.steps[0])[..4], [0x55, 0x65, 0x01, 0x00]);
        assert_eq!(request(&viro.steps[0]).len(), 64);
        assert_eq!(parse(&viro.steps[0], &hex("55 65 4b 02")), Some(Part::new(75, false)));
        assert_eq!(parse(&viro.steps[0], &hex("55 65 32 03")), Some(Part::new(50, true)));
        let rule = &viro.channel.as_ref().unwrap()[0];
        assert_eq!((rule.usage_page, rule.usage), (Some(0xff13), crate::drivers::table::UsageRule::Is(0x01)));
    }

    // test/check-1201b.test.js 'Barracuda X (2021) 0536 takes the Avnera read; EPOS BTD 800 reads
    // the Capricorn battery datagram'
    #[test]
    fn barracuda_x_2021_and_epos_btd_800() {
        assert!(entry(0x1532, 0x0536).name.contains("Barracuda X (2021)"));
        let epos = &entry(0x1395, 0x0382).steps[0];
        // the request EPOS Gaming Suite sends: kind 4, node 4, body 12 00 03 00 with CRC A5
        assert_eq!(request(epos), vec![0x01, 0xeb, 0xfe, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00, 0x04, 0x00, 0xa5, 0x00, 0x12, 0x00, 0x03, 0x00]);
        // captured on the owner's BTD 800 (issue #324) at 100 %
        let seen = frame(&[0x01, 0xeb, 0xfe, 0x01, 0x00, 0x01, 0x00, 0x04, 0x00, 0x06, 0x00, 0xf8, 0x00, 0x12, 0x00, 0x03, 0x00, 0x64, 0x00]);
        assert_eq!(parse(epos, &seen), Some(Part::level(100)));
        let mut bad = seen.clone();
        bad[11] = 0x00;
        assert_eq!(parse(epos, &bad), None, "a wrong CRC is not read");
        let other = frame(&[0x01, 0xeb, 0xfe, 0x01, 0x00, 0x01, 0x00, 0x04, 0x00, 0x06, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x0c, 0x00, 0x06, 0x00]);
        assert_eq!(parse(epos, &other), None);
        let unreached = frame(&[0x01, 0xeb, 0xfe, 0x01, 0x00, 0x05, 0x30, 0x01, 0x00, 0x04, 0x00, 0xa5, 0x00, 0x12, 0x00, 0x03, 0x00]);
        assert_eq!(parse(epos, &unreached), Some(OFFLINE));
    }

    // test/headsets-2026-11-27.test.js 'Razer BlackShark V2 Pro 2020 and Nari: Avnera feature read in millivolts'
    #[test]
    fn blackshark_v2_pro_2020_and_nari_millivolts() {
        let s = &entry(0x1532, 0x0528).steps[0];
        assert_eq!(s.via, Via::Feature);
        assert_eq!(&request(s)[..9], &[0xff, 0x0a, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x02, 0x05]);
        let reply = |state: u8, mv: u32| frame(&[0xff, 0x0f, 0x05, 0xfe, 0x12, 0x04, 0x1f, 0x08, 0x05, 0, 0, state, (mv >> 8) as u8, (mv & 0xff) as u8]);
        assert_eq!(parse(s, &reply(0x01, 4150)), fields(100, false, 4150));
        assert_eq!(parse(s, &reply(0x09, 3900)).unwrap().fields().unwrap().charging, Some(true));
        assert_eq!(parse(s, &reply(0x01, 0)), Some(OFFLINE));
        assert_eq!(parse(s, &frame(&[0xff, 0x01, 0x00, 0xfe])), None);
        // values from the JS: 3900 = 70 %, charge complete (06) = 100 %, 3755 charging = 46 %, 3000 = 0 %
        assert_eq!(parse(s, &reply(0x01, 3900)), fields(70, false, 3900));
        assert_eq!(parse(s, &reply(0x06, 3800)), fields(100, false, 3800));
        assert_eq!(parse(s, &reply(0x09, 3755)), fields(46, true, 3755));
        assert_eq!(parse(s, &reply(0x01, 3000)), fields(0, false, 3000));
    }

    // test/check-1203 'Razer Nari Essential 1532:051e (#412): the level Synapse shows (byte 14), millivolts as fallback'
    #[test]
    fn razer_nari_essential_reads_byte_14_millivolts_as_fallback() {
        let d = test_device(0x1532, 0x051e, "Razer Hid Interface", &[(0xff00, 0x01)]);
        let e = find(&d).unwrap();
        assert_eq!(e.name, "Razer Nari Essential, Nari Ultimate");
        let s = &e.steps[0];
        assert_eq!(s.via, Via::Feature);
        assert_eq!(&request(s)[..9], &[0xff, 0x0a, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x02, 0x05]);
        // Modzeleczek/RazerNariBatteryLevel's Synapse capture (64 bytes, zero-padded): 3552 mV, byte 14 = 30.
        let reply = frame(&[0xff, 0x0f, 0x05, 0xfe, 0x12, 0x04, 0x1f, 0x08, 0x05, 0x03, 0x05, 0x02, 0x0d, 0xe0, 0x1e]);
        assert_eq!(parse(s, &reply), fields(30, false, 3552));
        let mut off = reply.clone();
        off[12] = 0;
        off[13] = 0;
        assert_eq!(parse(s, &off), Some(OFFLINE));
        // byte 14 out of range: the millivolts; charge complete: 100
        let mut no_level = reply.clone();
        no_level[14] = 0;
        assert_eq!(parse(s, &no_level), fields(from_voltage(3552.0, &LI_ION), false, 3552));
        let mut full = reply.clone();
        full[11] = 0x06;
        assert_eq!(parse(s, &full), fields(100, false, 3552));
        let mut charging = reply;
        charging[11] = 0x09;
        assert_eq!(parse(s, &charging), fields(30, true, 3552));
        assert_eq!(parse(s, &frame(&[0xff, 0x0f, 0x05, 0xfe])[..14]), None, "too short");
    }

    // test/headsets-2026-11-27.test.js 'Razer BlackShark V3 X: feature report 7, checksum over bytes 3-60'
    #[test]
    fn blackshark_v3x_feature_report_7() {
        let steps = &entry(0x1532, 0x057d).steps;
        let (level, charge) = (&steps[0], &steps[1]);
        assert_eq!(request(level)[62], 0x85);
        assert_eq!(request(charge)[62], 0x81);
        let reply = |cmd: u8, value: u8| {
            let mut f = frame(&[0x07, 0x02, 0x03, 0, 0, 0, 0x02, 0x07, cmd, 0, value]);
            f[62] = xor(&f[3..61]);
            f
        };
        assert_eq!(parse(level, &reply(0x80, 49)), Some(Part::level(49)));
        assert_eq!(parse(charge, &reply(0x84, 1)), Some(Part::charging(true)));
        let mut busy = reply(0x80, 49);
        busy[1] = 0x01;
        assert_eq!(parse(level, &busy), None);
        assert_eq!(parse(level, &reply(0x80, 0)), Some(OFFLINE));
        assert_eq!(parse(level, &reply(0x80, 101)), Some(OFFLINE));
        assert_eq!(parse(charge, &reply(0x84, 0)), Some(Part::charging(false)));
        assert_eq!((level.via, level.report_id, level.length, level.wait_ms, level.tries), (Via::Feature, 0x07, 64, Some(50), Some(4)));
    }

    // test/headsets-2026-11-27.test.js 'ASUS Strix Go and TUF H3, HyperX Cloud Core: Avnera millivolts to levels'
    #[test]
    fn strix_go_tuf_h3_and_cloud_core_millivolts() {
        let go = &entry(0x0b05, 0x18d6).steps[0];
        let go_reply = |chg: u8, mv: u32| frame(&[0xff, 0x1b, 0, 0, 0, 0, 0, 0, 0, chg, 0, (mv & 0xff) as u8, (mv >> 8) as u8]);
        assert_eq!(parse(go, &go_reply(0x03, 3850)), fields(75, false, 3850));
        assert_eq!(parse(go, &go_reply(0x0a, 4300)).unwrap().fields().unwrap().capacity, Some(100));
        assert_eq!(parse(go, &frame(&[0xff, 0x00])), Some(OFFLINE));
        let go_cable = &entry(0x0b05, 0x18d7).steps[0];
        assert_eq!(parse(go_cable, &go_reply(0x03, 3850)).unwrap().fields().unwrap().charging, Some(true));
        assert_eq!(parse(go_cable, &frame(&[0xff, 0x00])), Some(OFFLINE), "off stays off on the cable");
        assert_eq!(parse(go_cable, &go_reply(0x03, 900)), None);
        let tuf = &entry(0x0b05, 0x1963).steps[0];
        let tuf_reply = |chg: u8, mv: u32| frame(&[0xff, 0x12, 0x05, 0xfe, 0x0c, 0x04, 0x1f, 0x0b, 0x01, chg, 0, (mv & 0xff) as u8, (mv >> 8) as u8]);
        assert_eq!(parse(tuf, &tuf_reply(0x03, 3904)).unwrap().fields().unwrap().capacity.unwrap() % 25, 0);
        assert_eq!(parse(tuf, &tuf_reply(0x0a, 3904)), None);
        let core = &entry(0x0951, 0x173f).steps[1]; // step 0 asks if the headset is on
        assert_eq!(parse(core, &frame(&[0xff, 0x12, 0x05, 0xfe, 0, 0, 0, 0, 0, 0x05, 0, 0x2c, 0x0f])).unwrap().fields().unwrap().charging, Some(true));
        // A millivolt value no cell can have is a stray frame, not a low battery; 0 is off.
        assert_eq!(parse(core, &frame(&[0xff, 0x12, 0x05, 0xfe, 0, 0, 0, 0, 0, 0x03, 0, 0x10, 0x00])), None);
        assert_eq!(parse(tuf, &tuf_reply(0x03, 0)), Some(OFFLINE));
        assert_eq!(parse(tuf, &tuf_reply(0x03, 6000)), None);
        assert_eq!(parse(go, &go_reply(0x03, 900)), None);
        // the levels the JS gives (Li-ion curve rounded up to quarters; Cloud Flight curve)
        for (mv, level) in [(3904, 75), (3320, 0), (3330, 0), (3600, 25), (4150, 100), (4000, 100), (3701, 50)] {
            assert_eq!(parse(tuf, &tuf_reply(0x03, mv)), fields(level, false, mv), "{mv}");
        }
        assert_eq!(parse(tuf, &tuf_reply(0x05, 3904)), fields(75, true, 3904));
        let core_reply = |mv: u32| frame(&[0xff, 0x12, 0x05, 0xfe, 0, 0, 0, 0, 0, 0x03, 0, (mv & 0xff) as u8, (mv >> 8) as u8]);
        for (mv, level) in [(3900, 80), (3916, 84), (3650, 9), (2600, 6), (4000, 100)] {
            assert_eq!(parse(core, &core_reply(mv)), fields(level, false, mv), "{mv}");
        }
        assert_eq!(parse(core, &core_reply(0)), Some(OFFLINE));
        assert_eq!(parse(core, &[0xff, 0x12, 0x05, 0xfe]), None, "a short frame");
    }

    // test/check-1201b.test.js 'ROG Delta II reads CC 12 07 byte 6 and CC 12 08 byte 5, as G-Helper does'
    #[test]
    fn rog_delta_ii_reads_like_g_helper() {
        for pid in [0x1afa, 0x1d41, 0x1b84] {
            assert_eq!(entry(0x0b05, pid).name, "ASUS ROG Delta II, Pelta");
        }
        let delta = entry(0x0b05, 0x1afa);
        let r = request(&delta.steps[0]);
        assert_eq!((&r[..4], r.len()), (&[0xcc, 0x12, 0x07, 0x00][..], 64));
        // measured on a Delta II (measureer/ROGDeltaTray): sleep 5 min, 79 %, warning 30, prompt on
        assert_eq!(parse(&delta.steps[0], &frame(&[0xcc, 0x12, 0x07, 0, 0, 0x05, 0x4f, 0x1e, 0x01])), Some(Part::level(79)));
        assert_eq!(parse(&delta.steps[0], &frame(&[0xcc, 0x12, 0x07, 0, 0, 0xff, 0xaa])), Some(OFFLINE));
        assert_eq!(parse(&delta.steps[0], &frame(&[0xcc, 0xff, 0xaa])), Some(OFFLINE));
        assert_eq!(parse(&delta.steps[0], &frame(&[0xcc, 0x12, 0x09, 0, 0, 0x30])), None, "an event of its own is skipped");
        assert_eq!(parse(&delta.steps[1], &frame(&[0xcc, 0x12, 0x08, 0, 0, 1])), Some(Part::charging(true)));
        assert_eq!(parse(&delta.steps[1], &frame(&[0xcc, 0x12, 0x08, 0, 0, 0])), Some(Part::charging(false)));
        assert_eq!(parse(&delta.steps[0], &[0xcc, 0xff, 0xaa]), None, "shorter than 9 bytes");
    }

    // test/headsets-2026-11-27.test.js 'HyperX Cloud Alpha 2: on/off first, then level and charging'
    #[test]
    fn cloud_alpha_2_on_off_then_level() {
        let steps = &entry(0x03f0, 0x08be).steps;
        assert_eq!(parse(&steps[0], &frame(&[0x53, 0x01, 0])), Some(OFFLINE));
        assert_eq!(parse(&steps[0], &frame(&[0x53, 0x01, 1])), Some(Part::empty()));
        assert_eq!(parse(&steps[1], &frame(&[0x51, 0x02, 91, 1])), Some(Part::new(91, true)));
    }

    // test/headsets-2026-11-27.test.js 'SteelSeries Nova Pro Omni / Elite and GameBuds'
    #[test]
    fn nova_pro_omni_elite_and_gamebuds() {
        let omni = &entry(0x1038, 0x2290).steps[0];
        let reply = |level: u8, status: u8| {
            let mut f = frame(&[0x01, 0xb0]);
            f[6] = level;
            f[15] = status;
            f
        };
        assert_eq!(parse(omni, &reply(31, 0x02)), Some(Part::new(31, true)));
        assert_eq!(parse(omni, &reply(31, 0x01)), Some(OFFLINE));
        assert_eq!(parse(omni, &reply(0, 0x08)), Some(OFFLINE));
        assert_eq!(parse(omni, &reply(140, 0x08)), None); // a protocol error, not the headset being off
        let buds = &entry(0x1038, 0x230a).steps[0];
        // Only buds out of the case (3) count, as HeadsetControl reads them; a docked bud (2) is charging.
        assert_eq!(parse(buds, &frame(&[0xb0, 0, 0, 0x03, 0x02, 80, 64])), Some(Part::new(80, false)));
        assert_eq!(parse(buds, &frame(&[0xb0, 0, 0, 0x03, 0x03, 80, 64])), Some(Part::new(64, false)));
        assert_eq!(parse(buds, &frame(&[0xb0, 0, 0, 0x02, 0x02, 80, 64])), Some(OFFLINE));
        assert_eq!(parse(buds, &frame(&[0xb0, 0, 0, 0x03, 0x00, 80, 0])), Some(Part::new(80, false)));
        assert_eq!(parse(buds, &frame(&[0xb0, 0, 0, 0x00, 0x00, 0, 0])), Some(OFFLINE));
        assert_eq!(parse(buds, &[0xb0, 0, 0, 0x03, 0x03, 80]), None, "a short frame");
    }

    // test/headsets-2026-11-27.test.js 'Logitech G325 and PRO X 2: fixed-index requests and their replies'
    #[test]
    fn g325_and_pro_x_2_fixed_index_requests() {
        let g325 = &entry(0x046d, 0x0b21).fallback_steps.as_ref().unwrap()[0]; // the index is looked up first now
        assert_eq!(&request(g325)[..11], &[0x50, 0x23, 0x0b, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x07, 0x0a]);
        assert_eq!(parse(g325, &frame(&[0x50, 0x23, 0x03, 0x00, 0x03, 0x1a])), None); // the acknowledgement
        assert_eq!(parse(g325, &frame(&[0x50, 0x23, 0x0b, 0x00, 0x03, 0x10, 0x00, 0x06, 0x00, 0x07, 0x0a, 0xb4, 72, 0x02])), Some(Part::new(72, true)));
        let x2 = &entry(0x046d, 0x0af7).fallback_steps.as_ref().unwrap()[0]; // the fixed index 4, now the fallback (#256)
        assert_eq!(&request(x2)[..10], &[0x51, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x04, 0x0a]);
        assert_eq!(parse(x2, &frame(&[0x51, 0x0b, 0, 0, 0, 0, 0, 0, 0x04, 0, 75, 0, 0x00])), Some(Part::new(75, false)));
        assert_eq!(parse(x2, &frame(&[0x51, 0x05, 0, 0, 0, 0, 0x00])), Some(OFFLINE));
        assert_eq!(parse(x2, &frame(&[0x51, 0x03, 0, 0, 0, 0, 0])), None);
        let centurion = entry(0x046d, 0x0b21).channel.as_ref().unwrap()[0].clone();
        assert_eq!((centurion.usage_page, centurion.interface), (Some(0xffa0), Some(3)));
    }

    // test/check-1212.test.js '12-13 waiting issues: PRO X 2 lookup, ONIONITE, Maono, 1919, Yealink,
    // Darmoshark, MAD G, ATK 8K, Rapoo 187b, K63' (the table parts in this run of entries)
    #[test]
    fn waiting_issues_12_13_pro_x_2_onionite_maono_1919_yealink() {
        static MINE: std::sync::LazyLock<Vec<Entry>> = std::sync::LazyLock::new(entries);
        let named = |v: u16, p: u16, product: &str| find_in(&MINE, &test_device(v, p, product, &[]));
        let fr = |bytes: &[u8], n: usize| pad(bytes, n);
        let with_battery = |i: i64| {
            let mut p = Partial::default();
            p.merge(&Fields::default().with_scratch("_battery", i));
            p
        };
        // PRO X 2 (#256): battery feature index from Root.getFeature, then the battery at it
        let x2 = &entry(0x046d, 0x0af7).steps;
        assert_eq!(&request(&x2[0])[..12], &[0x51, 0x0a, 0x00, 0x03, 0x1a, 0x00, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04]);
        assert_eq!(parse(&x2[0], &fr(&[0x51, 0x0a, 0x00, 0x03, 0x10, 0, 0, 0, 0x00, 0x0a, 0x06], 64)), Some(Fields::default().with_scratch("_battery", 6).into()));
        assert_eq!(parse(&x2[0], &fr(&[0x51, 0x05, 0x00, 0x03, 0x00, 0x00, 0x00], 64)), Some(OFFLINE));
        assert_eq!(parse(&x2[0], &fr(&[0x51, 0x0a, 0x00, 0x03, 0x10, 0, 0, 0, 0x00, 0x0a, 0x00], 64)), None, "no index");
        let six = with_battery(6);
        assert_eq!(&x2[1].request.build(&six).unwrap()[..10], &[0x51, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x06, 0x0a]);
        assert_eq!(x2[1].request.build(&Partial::default()), None, "skipped without an index");
        assert_eq!((x2[1].parse)(&fr(&[0x51, 0x0b, 0x00, 0x03, 0x10, 0, 0, 0, 0x06, 0x0a, 81, 0, 0x01], 64), 0x0af7, &six), Some(Part::new(81, true)));
        assert_eq!((x2[1].parse)(&fr(&[0x51, 0x0b, 0x00, 0x03, 0x10, 0, 0, 0, 0x04, 0x0a, 81, 0, 0x01], 64), 0x0af7, &six), None, "another index");
        // ONIONITE 87 (#484): report 0 answer, level at byte 8; Red Square's report-7 framing still works
        let onion = named(0x342d, 0xe411, "ONIONITE87_2.4G").expect("ONIONITE");
        assert_eq!(onion.name, "Dark Project ONIONITE 87 (2.4G)");
        assert_eq!(parse(&onion.steps[0], &fr(&[0x05, 0xa1, 0x01, 0x0a, 0x07, 0x8b, 0x0a, 0x05, 100], 32)), Some(Part::level(100)));
        assert_eq!(parse(&onion.steps[0], &fr(&[0x07, 0x05, 0xa1, 0x01, 0x0a, 0x07, 0x8b, 0x0a, 0x05, 64], 33)), Some(Part::level(64)));
        assert_eq!(parse(&onion.steps[0], &fr(&[0x05, 0xa1, 0x01, 0x0a, 0x07, 0x8b, 0x0a, 0x05, 0], 32)), None);
        assert_eq!(&request(&onion.steps[0])[..7], &[0x00, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b]);
        assert_eq!(&request(&onion.fallback_steps.as_ref().unwrap()[0])[..7], &[0x07, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b]);
        assert!(onion.fallback_on_refusal);
        assert!(named(0x342d, 0xe411, "RSQ_20055").is_none(), "Red Square's name is another entry's");
        assert_eq!(crate::drivers::table::find(&test_device(0x342d, 0xe411, "RSQ_20055", &[])).unwrap().name, "Red Square Alumix TKL");
        // Maono PD100W (#408)
        let maono = named(0x352f, 0x0414, "").expect("Maono");
        assert_eq!(&request(&maono.steps[0])[..9], &[0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe]);
        assert_eq!(request(&maono.fallback_steps.as_ref().unwrap()[0]).len(), 65);
        assert_eq!(parse(&maono.steps[0], &fr(&[0xc4, 0x0d, 0x00, 0x00, 0x04, 0x42, 0x00, 57, 0x00, 0x00, 0x00], 64)), Some(Part::level(57)));
        assert_eq!(parse(&maono.steps[0], &fr(&[0xc4, 0x0d, 0x00, 0x00, 0x04, 0x42, 0x00, 0, 0x00], 64)), Some(OFFLINE));
        assert_eq!(
            parse(&maono.steps[0], &fr(&[0x00, 0xc4, 0x11, 0x00, 0x00, 0x04, 0x42, 0x00, 57, 0x00, 0x49, 0x00, 1, 0], 65)),
            Some(Part::new(57, true)),
            "00 C4 framing, and 0x0049 charging"
        );
        // 1919:1919 (#277)
        let r1919 = named(0x1919, 0x1919, "").expect("1919");
        assert_eq!(parse(&r1919.steps[0], &[0x05, 0x80, 0x00, 0, 0, 0, 0, 0]), Some(OFFLINE));
        assert_eq!(parse(&r1919.steps[0], &[0x05, 0x80, 0x01, 0, 0, 0, 0, 0]), Some(Part::empty()));
        assert_eq!(parse(&r1919.steps[1], &[0x05, 0x90, 0x11, 77, 0, 0, 0, 0]), Some(Part::new(77, false)));
        assert_eq!((r1919.steps[1].via, r1919.steps[1].report_id, r1919.steps[1].length), (Via::Feature, 0x05, 8));
        // Yealink BT51 (#459): channel-7 notification 0x000A
        let yl = &named(0x6993, 0xb204, "").expect("Yealink").steps[0];
        assert_eq!(&request(yl)[..13], &[0xc8, 0x13, 0x10, 0x00, 0x31, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02]);
        assert_eq!(parse(yl, &fr(&[0xc8, 0x3b, 0x14, 0x00, 0x0a, 0x00, 0x10, 0x00, 0x02, 0x01, 0, 0, 0, 0x46, 0x00], 64)), Some(Part::new(70, false)));
        assert_eq!(parse(yl, &fr(&[0xc8, 0x13, 0x10, 0x00, 0x31, 0x02], 64)), None, "the ack on channel 2");
    }

    // test/check-1212.test.js 'Genesis Zircon 660 Pro: Genesis software 05 24 FA 48, voltage in 10 % steps (#485)'
    #[test]
    fn genesis_zircon_660_pro_genesis_software_05_24_fa_48_voltage_in_10_percent_steps() {
        let e = entry(0x331a, 0x502e);
        let step = &e.steps[0];
        assert_eq!(request(step).len(), 33);
        assert_eq!(request(step)[..4], [0x05, 0x24, 0xfa, 0x48]);
        // raw 1000 -> 4125 mV -> 90 %
        assert_eq!(parse(step, &[0x05, 0x24, 0xfa, 0x48, 0xe8, 0x03, 0x00]), Some(Part::new(90, false)));
        assert_eq!(parse(step, &[0x05, 0x24, 0xfa, 0x48, 0xe8, 0x03, 0x01]), Some(Part::new(90, true)));
        assert_eq!(parse(step, &[0x05, 0x24, 0xfa, 0x48, 0x00, 0x00, 0x00]), Some(OFFLINE));
        assert_eq!(parse(step, &[0x05, 0x24, 0xfa, 0x49, 0xe8, 0x03, 0x00]), None); // a DPI/profile frame
        assert_eq!(parse(step, &[0x05, 0x24, 0xfa, 0x48, 0x40, 0x03, 0x00]), Some(Part::new(30, false))); // 832 -> 3432 mV
        assert_eq!(parse(step, &[0x05, 0x24, 0xfa, 0x48, 0x00, 0x03, 0x00]), Some(Part::new(10, false))); // 768 -> 3168 mV
        assert_eq!(parse(step, &[0x05, 0x24, 0xfa, 0x48, 0xe8, 0x03]), None, "too short");
        let rules = e.channel.as_ref().unwrap();
        assert_eq!((rules[0].usage_page, rules[0].usage, rules[1].usage), (Some(0x01), crate::drivers::table::UsageRule::Absent, crate::drivers::table::UsageRule::Is(0)));
        // windows gives the no-usage collection usage 0, so both rules take it, as in the JS
        let d = test_device(0x331a, 0x502e, "", &[(0x01, 0), (0x01, 2), (0xff00, 1)]);
        let pages: Vec<(u16, u16)> = channels_for(&d, e.channel.as_deref()).iter().map(|c| (c.usage_page, c.usage)).collect();
        assert_eq!(pages, [(0x01, 0)]);
    }

    // test/check-1212.test.js 'MelGeek MG-Dongle: Hive's 10 60, level at byte 10 after the header (#441)'
    #[test]
    fn melgeek_mg_dongle_hives_10_60_level_at_byte_10_after_the_header() {
        let step = &entry(0x0416, 0xe324).steps[0];
        assert_eq!(request(step), [0x00, 0x10, 0x60]);
        assert_eq!(step.report_ids.as_ref().unwrap()[0], 0xf0);
        // report id F0, short form: 2.4G, 97 %, 3.8 V
        assert_eq!(parse(step, &frame(&[0xf0, 0x10, 0x60, 0x0e, 0, 0, 0, 0, 0, 0, 0x09, 0x61, 0x26])), Some(Part::new(97, false)));
        // pushed F0 B0, long form with current above 0
        let push = frame(&[0x06, 0xf0, 0xb0, 0x18, 0, 0, 0, 0, 0, 0, 0x09, 50, 0, 0x7c, 0x01, 25, 0x0c, 0x00]);
        assert_eq!(parse(step, &push), Some(Part::new(50, true)));
        assert_eq!(parse(step, &frame(&[0xf0, 0x10, 0x60, 0x0e, 0, 0, 0, 0, 0, 0, 0x09, 0xc8])), None); // over 100
        assert_eq!(parse(step, &frame(&[0xf0, 0x10, 0x61])), None);
        // no report id, on USB (link 8): charging
        assert_eq!(parse(step, &frame(&[0x10, 0x60, 0x0e, 0, 0, 0, 0, 0, 0, 0x08, 64])), Some(Part::new(64, true)));
        assert_eq!(parse(step, &[0xf0, 0x10, 0x60, 0x0e]), None, "too short");
        let pages: Vec<Option<u16>> = entry(0x0416, 0xe324).channel.as_ref().unwrap().iter().map(|r| r.usage_page).collect();
        assert_eq!(pages, [Some(0xff01), Some(0xff00)]);
    }

    // test/headsets-2026-11-27.test.js 'Jabra GN battery, Lenovo VoIP, Poly BT600 and JBL Quantum'
    // (the Jabra and Lenovo parts; Poly and JBL come later in the table)
    #[test]
    fn jabra_gn_battery_and_lenovo_voip() {
        let link = &entry(0x0b0e, 0x2e51).steps[0];
        assert_eq!(&request(link)[..7], &[0x05, 0x04, 0x00, 0x5a, 0x46, 0x12, 0x02]);
        assert_eq!(parse(link, &frame(&[0x05, 0x01, 0x04, 0x5a, 0xc6, 0x12, 0x02, 0x01, 66])), Some(Part::new(66, true)));
        assert_eq!(parse(link, &frame(&[0x05, 0x01, 0x04, 0x5a, 0xc6, 0xfe, 0xf4])), Some(OFFLINE));
        assert_eq!(request(&entry(0x0b0e, 0x2548).steps[0])[1], 0x08);
        assert_eq!(request(&entry(0x0b0e, 0x2519).steps[0])[1], 0x08);
        assert_eq!(request(&entry(0x0b0e, 0x24e9).steps[0])[1], 0x04);
        let lenovo = &entry(0x17ef, 0xa07d).steps[0];
        assert_eq!(lenovo.via, Via::FeatureInput);
        assert_eq!(request(lenovo).len(), 61);
        assert_eq!(parse(lenovo, &pad(&[0x27, 0x01, 0x00, 0, 0, 0, 0, 58], 61)), Some(Part::level(58)));
        assert_eq!(parse(lenovo, &pad(&[0x27, 0x01, 0x01], 61)), Some(OFFLINE));
        assert_eq!(parse(lenovo, &pad(&[0x27, 0x01, 0x00, 0, 0, 0, 0, 0], 61)), None);
    }

    // test/check-1212.test.js 'ROG Cetra Open Wireless 0b05:1cac: Gear Link CC 12 12 earbuds, CC 12 11 charging (#479)'
    #[test]
    fn rog_cetra_open_gear_link_earbuds_and_charging() {
        let hx = |s: &str| frame(&s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect::<Vec<u8>>());
        let found = find(&device_with_paths(0x0b05, 0x1cac, &[("a", 0xff00, 1, -1)])).expect("an entry");
        assert!(found.name.contains("Cetra Open"));
        let [level, charging] = &found.steps[..] else { panic!("two steps") };
        assert_eq!(request(level)[..5], [0xcc, 0x12, 0x12, 0x00, 0x00]);
        assert_eq!(parse(level, &hx("cc 12 12 00 00 5f 60 50")), Some(Part::level(95)));
        assert_eq!(parse(level, &hx("cc 12 12 00 00 ff 40 50")), Some(Part::level(64))); // one bud in the case
        assert_eq!(parse(level, &hx("cc 12 12 00 00 ff ff 50")), Some(OFFLINE));
        assert_eq!(parse(level, &hx("cc ff aa 12 12")), Some(OFFLINE));
        assert_eq!(parse(level, &hx("cc 22 12 00 00 5f 60 50")), None); // an event, not the answer
        assert_eq!(parse(charging, &hx("cc 12 11 00 00 03 00")), Some(Part::charging(true)));
        assert_eq!(parse(charging, &hx("cc 12 11 00 00 00 01")), Some(Part::charging(false)));
        assert!(crate::unconfirmed::IDS.contains(&"0b05:1cac"));
    }

    // test/check-1212.test.js 'Logitech G522 046d:0b18: battery feature looked up through the bridge, then read (#436)'
    #[test]
    fn logitech_g522_battery_feature_looked_up_then_read() {
        let hx = |s: &str| frame(&s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect::<Vec<u8>>());
        let found = find(&device_with_paths(0x046d, 0x0b18, &[("a", 0xffa0, 1, 3)])).expect("an entry");
        assert!(found.name.contains("G522"));
        let [lookup, battery] = &found.steps[..] else { panic!("two steps") };
        assert_eq!(request(lookup)[..13], [0x50, 0x23, 0x0a, 0x00, 0x03, 0x1a, 0x00, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04]);
        assert_eq!(parse(lookup, &hx("50 23 03 00 03 1a")), None); // the bridge's acknowledgement
        assert_eq!(parse(lookup, &hx("50 23 0b 00 03 10 00 06 00 00 0f 05 00 03")), None); // G HUB's
        let mut reading = Partial::default();
        match parse(lookup, &hx("50 23 0b 00 03 10 00 06 00 00 0a 06 00 00")) {
            Some(Part::Fields(f)) => reading.merge(&f),
            other => panic!("{other:?}"),
        }
        assert_eq!(reading.scratch_value("_battery"), Some(6));
        assert_eq!(reading.capacity, None);
        assert_eq!(battery.request.build(&reading).unwrap()[..11], [0x50, 0x23, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x06, 0x0a]);
        assert!(battery.request.skips(&Partial::default()));
        let read = |s: &str| (battery.parse)(&hx(s), 0x0b18, &reading);
        assert_eq!(read("50 23 0b 00 03 10 00 06 00 06 0a 2f 32 00"), Some(Part::new(47, false)));
        assert_eq!(read("50 23 0b 00 03 10 00 06 00 06 0a 46 46 01"), Some(Part::new(70, true)));
        assert_eq!(read("50 23 0b 00 03 10 00 06 00 05 0a 46 46 01"), None);
        assert!(!crate::unconfirmed::IDS.contains(&"046d:0b18"), "confirmed by its owner (#436)");
    }

    // upgrade-electron a35445b: Viro Studio's driver files install the same driver for 0072 and 00f0 (#474).
    #[test]
    fn endorfy_viro_black_0072_and_00f0() {
        for pid in [0x00ee, 0x0072, 0x00f0] {
            assert_eq!(entry(0x3738, pid).name, "ENDORFY Viro Wireless");
        }
        assert!(crate::unconfirmed::IDS.contains(&"3738:0072") && crate::unconfirmed::IDS.contains(&"3738:00f0"));
    }
}
