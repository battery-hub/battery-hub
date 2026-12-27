//! table.js `DEVICES`, lines 1398-1700 (upgrade-electron branch): the last run of the table, from
//! the Poly BT600 to the SteelSeries Aerox and Prime cable entry, in the same order (the ASUS mice
//! of `...asusMice()` sit where the JS spreads them).

use super::helpers::*;
use super::{re, Entry, Fields, Part, Partial, Request, Rule, Step, Via};

/// JBL Quantum's read-only feature report 0x68: 1 = headset on, else off.
/// EVGA X20 (issue #518), as EVGA Unleash RGB 1.0.28.0 reads it (EDispNetLib.dll
/// X20HidDevice.GetDeviceBatteryInfo, read 2026-12-15): feature report 0, 65 bytes, on the 0xFFFF
/// collection: 00 <status> <packet 00> <device: 02 on the 2.4G receiver 3842:2402, 00 on the cable
/// 3842:2420> <size 02> <type 00 device info> <83 DeviceBatteryInfoGet>. EVGA sets it, waits 20 ms,
/// gets it back and wants status A1 (A0 busy, A2 failed, A3 unsupported), 10 tries; [7] charging
/// (1 = charging), [8] percent (EVGA shows 0 as "?"). Status A4 is the sleeping mouse (OpenRGB
/// EVGAMouseController IsAsleepPacket). The ffa0 report 4 frames 04 06 01/00 are EVGA's
/// ConnectWireless notice, not a level. Not confirmed on hardware. (upgrade-electron 3183e36)
fn evga_x20_battery(device: u8) -> Step {
    Step::new(pad(&[0x00, 0x00, 0x00, device, 0x02, 0x00, 0x83], 65), |f, _, _| {
        if f.len() < 9 {
            None
        } else if f[1] == 0xa4 {
            Some(OFFLINE)
        } else if f[1] != 0xa1 || !(1..=100).contains(&f[8]) {
            None
        } else {
            Some(Part::new(f[8], f[7] == 1))
        }
    })
    .with_via(Via::Feature)
    .with_report_id(0x00)
    .with_length(65)
    .with_wait(20)
    .with_tries(10)
}

fn jbl_link() -> Step {
    Step::feature(0x68, 2, |f, _, _| match f.first() {
        Some(&0x68) => Some(if f.get(1) == Some(&1) { Part::empty() } else { OFFLINE }),
        _ => None,
    })
    .with_wait(0)
    .with_tries(1)
}

/// JBL Quantum's read-only feature report 0x49: the level in 5 % steps (kept from before when off).
fn jbl_level() -> Step {
    Step::feature(0x49, 2, |f, _, _| match (f.first(), f.get(1)) {
        (Some(&0x49), Some(&v)) if (1..=100).contains(&v) => Some(Part::level(v)),
        // JS: a lone 49 reads past the end (undefined < 1 is false) and accepts `{ capacity:
        // undefined }`, which adds nothing: tabled.js then says "waiting for device to report".
        (Some(&0x49), None) => Some(Part::empty()),
        _ => None,
    })
    .with_wait(0)
    .with_tries(1)
}

/// Redragon's SinoWealth mice answer 05 90 <state> <percent> on feature report 5: state 11 on
/// battery, 10 with the USB cable in (Redragon's own software, ReadPower: nUsbConnect). Full on the
/// cable isn't charging. JS `redragonPower`: a frame cut right before the percent reads undefined
/// there, which passes every check and gives `{ capacity: undefined, charging: false }`.
pub(super) fn redragon_power(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 3 || f[0] != 0x05 || f[1] != 0x90 || (f[2] != 0x10 && f[2] != 0x11) {
        return None;
    }
    match f.get(3) {
        Some(&v) if (1..=100).contains(&v) => Some(Part::new(v, f[2] == 0x10 && v < 100)),
        Some(_) => None,
        None => Some(Part::charging(false)),
    }
}

/// table.js `dareuTgBattery`: DAREU's TG firmware reply (tgdevice.js; ALL IN ONE 1.5.8.26
/// TgUsbHidDevice.GetBatteryStatus/CmdProcess): a 65-byte read, or one starting with report id 0x0A
/// or a byte with no low nibble, has the report id first, which is dropped. Then byte 0's low nibble
/// 2 = ok, the echo 07 80 at [2]-[3], [6] status (1 charging, 2 fast charging), [7] the level, [8] the
/// maximum; the app drops a level or maximum over 100. (upgrade-electron 285a9fa)
fn dareu_tg_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let g = if f.len() == 65 || (!f.is_empty() && (f[0] == 0x0a || f[0] & 0x0f == 0)) { &f[1..] } else { f };
    if g.len() < 9 || g[0] & 0x0f != 2 || g[2] != 0x07 || g[3] != 0x80 {
        return None;
    }
    if g[7] > 100 || g[8] > 100 {
        return None;
    }
    let charging = g[6] == 1 || g[6] == 2;
    if g[7] == 0 {
        return Some(if charging { Part::charging(true) } else { OFFLINE });
    }
    Some(Part::new(g[7], charging))
}

/// table.js `dareuTg`: the TG battery question with report id `report_id`, to `target` (10 the first slot
/// of a receiver, 00 the device on its cable).
fn dareu_tg(report_id: u8, target: u8) -> Step {
    Step::feature(report_id, 65, dareu_tg_battery).with_request(pad(&[report_id, target, 0x04, 0x07, 0x80], 65)).with_wait(50).with_tries(6)
}

/// table.js `akkoData`: Akko's 2.4G keyboard receiver (the Akko entry): feature report 0 comes back
/// with the report-id byte first; Akko's own byte numbers start after it.
fn akko_data(f: &[u8]) -> &[u8] {
    if f.first() == Some(&0) {
        &f[1..]
    } else {
        f
    }
}

/// table.js `akkoMode`: AA 55, a keyboard is on 2.4G.
fn akko_mode(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let g = akko_data(f);
    (g.len() >= 2 && g[0] == 0xaa && g[1] == 0x55).then(Part::empty)
}

/// table.js `akkoBattery`: <1 = can read> <level> <0 = online> <can write>; no charging flag.
fn akko_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let g = akko_data(f);
    if g.len() < 4 || g[0] > 1 || !(1..=100).contains(&g[1]) || g[2] > 1 || g[3] > 1 {
        return None;
    }
    Some(if g[0] == 1 && g[2] == 0 { Part::new(g[1], false) } else { OFFLINE })
}

/// table.js `royalaxeBattery`: ROYALAXE's answer to the same FB: 01 <level> <charging> 01 00 01, or
/// 00 <last level> 00 00 00 00 when it's off. (upgrade-electron 198ee81)
fn royalaxe_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let g = akko_data(f);
    if g.len() < 6 || !(1..=100).contains(&g[1]) || g[2] > 1 {
        return None;
    }
    if g[0] == 0 {
        return Some(OFFLINE);
    }
    (g[0] == 1 && g[3..6] == [1, 0, 1]).then(|| Part::new(g[1], g[2] == 1))
}

/// table.js `shinetekBattery`: Shinetek's status answer (the keyboards on 1a2c:8fff): AA 55 CC 33 0E <level>
/// <link: 0 none, 1 2.4G, 3 cable> <1 charging>. (upgrade-electron 76ab606)
fn shinetek_battery(f: &[u8], wired: bool) -> Option<Part> {
    if f.len() < 8 || f[..5] != [0xaa, 0x55, 0xcc, 0x33, 0x0e] {
        return None;
    }
    if f[6] == 0 {
        return if wired { None } else { Some(OFFLINE) };
    }
    if f[6] > 3 || !(1..=100).contains(&f[5]) {
        return None; // FF: a moment without a level, as the cable goes in or out
    }
    Some(if f[7] == 1 { Part::new(f[5], true) } else { Part::level(f[5]) })
}

/// One of the Shinetek keyboard entries.
fn shinetek(name: &str, product_ids: &[u16], wired: bool) -> Entry {
    Entry {
        family: Some("Shinetek keyboard".into()),
        many_models: true,
        wired,
        channel: Some(vec![Rule::page(0xff02).usage(0x02)]),
        steps: vec![Step::new(pad(&[0x00, 0xaa, 0x55, 0xcc, 0x33, 0x0e], 65), move |f, _, _| shinetek_battery(f, wired))],
        ..Entry::new(name, "keyboard", 0x1a2c, product_ids)
    }
}

/// table.js `atkEvisionReply`: ATK HUB's EVISION_V2 keyboard replies (the YOGO 75 PRO entry): AA,
/// byte 2 = FF an error, the request code echoed at bytes 5-6, data from byte 8.
fn atk_evision_reply(f: &[u8], code: u8) -> bool {
    f.len() >= 10 && f[0] == 0xaa && f[5] == code && f[6] == 0
}

/// table.js `pmoReply`: PMO's SDK replies (KRUX Drox): AA <cmd> echoed, 55 at byte 7 when done.
pub(super) fn pmo_reply(f: &[u8], cmd: u8) -> bool {
    f.len() >= 9 && f[0] == 0xaa && f[1] == cmd && f[7] == 0x55
}

/// table.js `PMO_STEPS` (KRUX Drox, PMO's 2.4G receiver): start AA 10, battery status AA 30 with length
/// 0x18, stop AA 11. PMOHub's battery status is {battery: min(100, t[8]), charging: t[9]}
/// (upgrade-electron b3f42d5).
fn pmo_steps() -> Vec<Step> {
    vec![
        Step::new(pad(&[0x00, 0xaa, 0x10, 0, 0, 0], 33), |f, _, _| pmo_reply(f, 0x10).then(Part::empty)),
        Step::new(pad(&[0x00, 0xaa, 0x30, 0, 0, 0x18], 33), |f, _, _| {
            (pmo_reply(f, 0x30) && f[8] >= 1).then(|| Part::new(f[8].min(100), f.len() > 9 && f[9] > 0))
        }),
        Step::no_reply(pad(&[0x00, 0xaa, 0x11, 0, 0, 0], 33), 30),
    ]
}

/// table.js `atkEvisionStart`: the start (AA 10) reply; an error means the keyboard isn't there.
pub(super) fn atk_evision_start(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if !atk_evision_reply(f, 0x01) {
        None
    } else if f[2] == 0xff {
        Some(OFFLINE)
    } else {
        Some(Part::empty())
    }
}

/// table.js `atkEvisionPower`: the power_info (AA 30) reply: level at byte 8 (capped at 100), byte 9
/// = 2 charging; level 0 while not charging is off.
pub(super) fn atk_evision_power(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if !atk_evision_reply(f, 0x02) {
        return None;
    }
    if f[2] == 0xff {
        return Some(OFFLINE);
    }
    let charging = f[9] == 2;
    if f[8] == 0 && !charging {
        return Some(OFFLINE);
    }
    Some(if f[8] == 0 { Part::charging(charging) } else { Part::new(f[8].min(100), charging) })
}

/// table.js `KEYCHRON_1K`: Keychron's 1K mouse question (see the Keychron Link entry), at the report's real
/// length and at the short one. (upgrade-electron 584ef59)
fn keychron_1k() -> Vec<Step> {
    let step = |length| {
        Step::feature(0x51, length, |f, _, _| {
            if f.len() < 13 || f[0] != 0x51 || f[1] != 0x06 {
                None
            } else {
                level_in(f[11], f[12] & 3 != 0)
            }
        })
        .with_request(pad(&[0x51, 0x06], 21))
        .with_wait(200)
        .with_tries(4)
    };
    let unless_read = |r: &Partial| r.capacity.is_none().then(|| pad(&[0x51, 0x06], 21));
    vec![step(1001).optional(), Step { request: Request::Skippable(Box::new(unless_read)), ..step(21) }]
}

/// The Redragon M690 PRO's feature report 5 (8 bytes), sent then read back.
pub(super) fn m690_step(request: Vec<u8>, parse: impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static) -> Step {
    Step::feature(0x05, 8, parse).with_request(request).with_wait(30).with_tries(3)
}

/// G-Wolves' getOldBattery reply: A1 02 8F .. <charging> <level>, with or without a byte before it; A0 in
/// its place: the mouse is asleep.
fn g_wolves_old_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let at = |first: u8| (0..3).find(|&o| f.get(o..o + 3) == Some(&[first, 0x02, 0x8f]));
    let Some(i) = at(0xa1) else { return at(0xa0).map(|_| OFFLINE) };
    if f.len() < i + 6 {
        return None;
    }
    let level = f[i + 5];
    (1..=100).contains(&level).then(|| Part::new(level, f[i + 4] == 1))
}

/// table.js `gwolvesOld`: getOldBattery over the receiver (link 1) or the cable (0).
pub(super) fn g_wolves_old_step(link: u8) -> Step {
    Step::feature(0x00, 65, g_wolves_old_battery).with_request(pad(&[0x00, 0x00, 0x02, 0x8f, link], 65)).with_wait(50).with_tries(4)
}

/// table.js `gwolvesNew`: getBatPer.
pub(super) fn g_wolves_new_step() -> Step {
    Step::feature(0x00, 65, g_wolves_bat_per).with_request(pad(&[0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83], 65)).with_wait(100).with_tries(4)
}

/// A G-Wolves old-protocol mouse (the VUK, the HTX Mini) on its receiver (link 1) or its cable
/// (link 0); named `family`, or `family (cable)` on the cable.
fn g_wolves_old(family: &str, product_ids: &[u16], link: u8, wired: bool) -> Entry {
    let name = if wired { format!("{family} (cable)") } else { family.to_string() };
    Entry {
        family: Some(family.into()),
        wired,
        channel: Some(vec![Rule::page(0xffff)]),
        steps: vec![g_wolves_old_step(link)],
        ..Entry::new(&name, "mouse", 0x33e4, product_ids)
    }
}

/// G-Wolves' getBatPer reply: A1 .. .. 02 .. 83 <charging> <level %>, with or without a byte before it.
fn g_wolves_bat_per(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    // the driver takes both A1 and A2
    let i = [0, 1].into_iter().find(|&o| matches!(f.get(o), Some(0xa1 | 0xa2)) && f.get(o + 3) == Some(&0x02) && f.get(o + 5) == Some(&0x83))?;
    if f.len() < i + 8 {
        return None;
    }
    let level = f[i + 7];
    (1..=100).contains(&level).then(|| Part::new(level, f[i + 6] == 1))
}

/// A G-Wolves "new protocol" mouse (mouse.fit getBatPer) on its receiver or its cable.
fn g_wolves_new(name: &str, product_id: u16, wired: bool, family: Option<&str>) -> Entry {
    Entry {
        family: family.map(Into::into),
        wired,
        channel: Some(vec![Rule::page(0xffff)]),
        steps: vec![g_wolves_new_step()],
        ..Entry::new(name, "mouse", 0x33e4, &[product_id])
    }
}

/// Pwnage mice (issue #629: Trinity CF on its dongle 3662:2006). Pwnage's own web hub
/// (pwnage.com/pages/drivers-hub, hub-3.5.5.min.js, read 2026-12-25) lists each mouse's cable and dongle id and
/// reads all five with one question: feature report 0 of 64 bytes, answered A1 with bytes 4 and 5 repeated; A0 =
/// busy or no mouse, asked again. The bytes are the G-Wolves ones: renanleonel (windows-taskbar-battery
/// pwnage.rs) caught A1 00 02 02 00 83 00 58 on 2006 while the hub showed 88 %, .. 01 49 on the cable 2005 (73 %,
/// charging) and A0 with the mouse off. It is the 0xFFFF collection without a usage, not 0xFFFF/0x0001. The
/// Symm 3 is a CompX mouse (kysona.rs). Not confirmed here. (upgrade-electron 00ad686)
const PWNAGE: [(&str, u16, u16); 5] = [
    ("StormBreaker V2", 0x2002, 0x2001),
    ("StormBreaker Max CF", 0x2004, 0x2003),
    ("Trinity CF", 0x2006, 0x2005),
    ("StormBreaker V3", 0x2008, 0x2007),
    ("Vanta", 0x200a, 0x200b),
];

/// [`PWNAGE`]: each mouse on its dongle, then on its cable.
fn pwnage() -> impl Iterator<Item = Entry> {
    PWNAGE.into_iter().flat_map(|(model, dongle, cable)| {
        [(dongle, false), (cable, true)].map(|(id, wired)| {
            let family = format!("Pwnage {model}");
            let name = if wired { format!("{family} (cable)") } else { family.clone() };
            Entry {
                family: Some(family),
                wired,
                channel: Some(vec![Rule::page(0xffff).no_usage(), Rule::page(0xffff).usage(0)]),
                steps: vec![g_wolves_new_step()],
                ..Entry::new(&name, "mouse", 0x3662, &[id])
            }
        })
    })
}

pub(super) fn entries() -> Vec<Entry> {
    let mut v = vec![
        // Plantronics / Poly BT600 dongle with a Voyager headset (HeadsetControl plantronics_bt600.hpp,
        // PR #536 checked live; HaloBattery #328 = Poly's app). Each read replays the attach first (it
        // changes nothing), then asks for the battery: level out of <count - 1> steps.
        Entry {
            channel: Some(vec![Rule::page(0xffa2).usage(0x03)]),
            steps: vec![
                Step::no_reply(vec![0x06, 0x01], 100),
                Step::no_reply(pad(&[0x07, 0x01, 0x01, 0x10, 0x07, 0x00, 0x00, 0x00, 0x01, 0x01, 0x02], 64), 150),
                Step::no_reply(pad(&[0x07, 0x01, 0x01, 0x10, 0x07, 0x20, 0x00, 0x00, 0x01, 0x01, 0x02], 64), 150),
                Step::new(pad(&[0x07, 0x01, 0x01, 0x10, 0x06, 0x20, 0x00, 0x00, 0x02, 0x0a, 0x1a], 64), |f, _, _| {
                    if f.len() < 14 || f[0] != 0x07 || f[1] != 0x01 || f[2] != 0x01 || f[3] != 0x10 {
                        return None;
                    }
                    if f[5] != 0x02 || f[8] != 0x03 || f[9] != 0x0a || f[10] != 0x1a || f[12] < 2 || f[11] >= f[12] {
                        return None;
                    }
                    let level = js_round(f64::from(f[11]) / (f64::from(f[12]) - 1.0) * 100.0);
                    Some(Part::new(clamp_percent(level as i64), f[13] != 0))
                }),
            ],
            ..Entry::new("Poly BT600 (Voyager headsets)", "headset", 0x047f, &[0x02ee, 0x02f7])
        },
        // JBL Quantum 810 and 910 (Visner-org/jbl-quantum-battery, tested): two read-only feature
        // reports, 0x68 = headset on, 0x49 = level in 5 % steps (kept from before when off, so 0x68
        // comes first).
        Entry {
            channel: Some(vec![Rule::page(0xff13)]),
            steps: vec![jbl_link(), jbl_level()],
            ..Entry::new("JBL Quantum 810, 910", "headset", 0x0ecb, &[0x2069, 0x2088])
        },
        // JBL Quantum 350 Wireless receiver (issue #280): the same two feature reports, on the
        // generic-desktop collection with no usage (krisgfx9/Wireless-Device-Battery-Monitor's JBL
        // driver; HaloBattery jbl_quantum350.py). The Quantum 360X (20a5, issue #281) shows the same
        // collection and is tried the same way; not yet confirmed. No charging byte.
        Entry {
            channel: Some(vec![Rule::page(0x0001).no_usage()]),
            steps: vec![jbl_link(), jbl_level()],
            ..Entry::new("JBL Quantum 350, 360X Wireless", "headset", 0x0ecb, &[0x206b, 0x20a5])
        },
        // SteelSeries Apex Pro TKL Wireless (2023) and Apex Pro Mini Wireless dongles
        // (GUHPY/SteelSeries-OpenGG ApexProtocol.cs, aw2p/APEX protocol.py; replies seen on hardware):
        // BC asks if the keyboard is linked (BC 01), D2 for the battery, in the Aerox's 5 % steps
        // (OpenGG notes the scale is unchecked).
        Entry {
            family: Some("SteelSeries Apex Pro Wireless".into()),
            channel: Some(vec![Rule::page(0xffc0).usage(0x01).interface(3)]),
            steps: vec![
                Step::new(pad(&[0x00, 0xbc], 65), |f, _, _| {
                    if f.len() < 2 || f[0] != 0xbc {
                        None
                    } else if f[1] == 0x01 {
                        Some(Part::empty())
                    } else {
                        Some(OFFLINE)
                    }
                }),
                Step::new(pad(&[0x00, 0xd2], 65), |f, p, r| if f.len() < 2 || f[0] != 0xd2 { None } else { aerox_battery(f, p, r) }),
            ],
            ..Entry::new("SteelSeries Apex Pro Wireless", "keyboard", STEELSERIES, &[0x1644, 0x1624, 0x1630])
        },
        Entry {
            family: Some("SteelSeries Apex Pro Wireless".into()),
            wired: true,
            channel: Some(vec![Rule::page(0xffc0).usage(0x01).interface(3)]),
            steps: vec![Step::new(pad(&[0x00, 0x92], 65), |f, p, r| if f.len() < 2 || f[0] != 0x92 { None } else { aerox_battery(f, p, r) })],
            ..Entry::new("SteelSeries Apex Pro TKL Wireless (cable)", "keyboard", STEELSERIES, &[0x1646, 0x1632, 0x1626]) // 1626: Apex Pro Mini, same base in GG's spec
        },
        // ---- Mice ----
        Entry {
            channel: Some(vec![Rule::page(0xffff).no_usage(), Rule::page(0xffff)]), // the scan: ffff:---- and ffff:0001
            steps: vec![evga_x20_battery(0x02)],
            ..Entry::new("EVGA X20", "mouse", 0x3842, &[0x2402])
        },
        Entry {
            wired: true,
            channel: Some(vec![Rule::page(0xffff).no_usage(), Rule::page(0xffff)]),
            steps: vec![evga_x20_battery(0x00)],
            ..Entry::new("EVGA X20 (cable)", "mouse", 0x3842, &[0x2420])
        },
        // ATK "Hechi" mice (ATK's web hub, class Fr; vendor driver decoded, not hardware-confirmed):
        // output report 0B. 0B 14 asks if the mouse is awake (byte 4 = 0: asleep or off), 0B 13 for its
        // info: byte 17 charging, 18 the level. ATK A9 PRO MAX 1147, its 1K dongle 1148 and 8K dongle 1196.
        Entry {
            channel: Some(vec![Rule::page(0xffa0).usage(0x02)]),
            steps: vec![
                Step::new(pad(&[0x0b, 0x14], 64), |f, _, _| {
                    if f.len() < 5 || f[0] != 0x0b || f[1] != 0x14 {
                        None
                    } else if f[4] == 0 {
                        Some(OFFLINE)
                    } else {
                        Some(Part::empty())
                    }
                }),
                Step::new(pad(&[0x0b, 0x13], 64), |f, _, _| {
                    if f.len() < 19 || f[0] != 0x0b || f[1] != 0x13 || f[18] < 1 {
                        None
                    } else {
                        Some(Part::new(f[18].min(100), f[17] == 1))
                    }
                }),
            ],
            ..Entry::new("ATK A9 PRO MAX (Hechi)", "mouse", 0x373b, &[0x1147, 0x1148, 0x1196])
        },
        // DAREU's TG receivers with report id 0: "USB 2.4G Receiver" 260D:0042 (issue #434; EK75, EK75
        // PRO, A80, COOL 98) and 0037 (Z82 PRO, EK87 PRO, EK81 MAX, EK106 PRO, DK108 PRO, Z68, A98, EK98
        // PRO, FK98, DK87 PRO, EK21, FLEX 75), as DAREU's own software reads the keyboard behind them: the
        // ALL IN ONE app 1.5.8.26 (TgUsbHidDevice.GetBatteryStatus, read 2026-12-14) and the web driver
        // (dr.dareu.com tgdevice.js). Feature report 0, 65 bytes, on the 0x000C/0x0001 collection:
        // <target> 04 07 80, the target 0x10 for the first slot. The app sends 04 as the length, the web
        // driver 03; both read the same 4-byte answer. Not confirmed on hardware. (upgrade-electron 285a9fa)
        Entry {
            channel: Some(vec![Rule::page(0x000c).usage(0x01)]),
            steps: vec![dareu_tg(0x00, 0x10)],
            fallback_steps: Some(vec![dareu_tg(0x0a, 0x10)]), // 0A: krisgfx9, on an EK75 Pro
            fallback_on_refusal: true,
            // 0112: its web driver's list
            ..Entry::new("DAREU 2.4G receiver (TG)", "keyboard", 0x260d, &[0x0042, 0x0037, 0x0112])
        },
        // DAREU's TG mouse receiver 260D:1131 (A980 PRO, A980 PRO MAX, A950 AIR on TG firmware), read the
        // same way with report id 0x0A (ALL IN ONE get_ReportId and the web driver's FwType 1). Not
        // confirmed on hardware. (upgrade-electron 285a9fa)
        Entry {
            channel: Some(vec![Rule::page(0x000c).usage(0x01)]),
            steps: vec![dareu_tg(0x0a, 0x10)],
            ..Entry::new("DAREU 2.4G mouse receiver (TG)", "mouse", 0x260d, &[0x1131])
        },
        // The same frame from dr.dareu.com's list: the FLEX 87's receivers, and keyboards and mice on their
        // cable, where the target is 00 (krisgfx9 read 0046). Not confirmed on hardware.
        Entry {
            family: Some("DAREU 2.4G receiver (TG)".into()),
            channel: Some(vec![Rule::page(0x000c).usage(0x01)]),
            steps: vec![dareu_tg(0x0a, 0x10)],
            ..Entry::new("DAREU FLEX 87 (TG)", "keyboard", 0x260d, &[0x0210, 0x0211])
        },
        Entry {
            family: Some("DAREU 2.4G receiver (TG)".into()),
            wired: true,
            many_models: true,
            channel: Some(vec![Rule::page(0x000c).usage(0x01)]),
            steps: vec![dareu_tg(0x00, 0x00)],
            fallback_steps: Some(vec![dareu_tg(0x0a, 0x00)]),
            fallback_on_refusal: true,
            ..Entry::new(
                "DAREU keyboards (cable)",
                "keyboard",
                0x260d,
                &[0x0030, 0x0043, 0x0046, 0x0051, 0x0056, 0x0060, 0x0070, 0x0136, 0x0161, 0x0178, 0x0206],
            )
        },
        Entry {
            family: Some("DAREU 2.4G mouse receiver (TG)".into()),
            wired: true,
            channel: Some(vec![Rule::page(0x000c).usage(0x01)]),
            steps: vec![dareu_tg(0x0a, 0x00)],
            ..Entry::new("DAREU mice (cable)", "mouse", 0x260d, &[0x1130, 0x1148, 0x1166, 0x1129, 0x1150, 0x1151, 0x1147, 0x1169])
        },
        // Akko's "2.4G Wireless Keyboard" receiver 25A7:2420 (issue #456), as Akko's own web driver reads it
        // (web.akkogear.com, read 2026-12-10: filter {type "DeviceYZW", 9639/9248, usage page 1, usage 6}, class
        // ZF, feature report 0, 64 bytes). It sends FD and reads back AA 55 (a keyboard is on 2.4G), then every
        // 2 s sends FB and reads back <1 = can read> <level> <0 = online> <can write>. It has no charging flag,
        // and while the keyboard is away it keeps the last level: krisgfx9 (Wireless-Device-Battery-Monitor,
        // docs/akko_keyboard_receiver.md) measured 01 3A 00 01 awake, 01 3D 01 01 idle and 00 3D 01 00 asleep.
        // ROYALAXE keyboards come with the same receiver (R108 / Y97, issue #642: no answer with FD first). An
        // R87's owner recorded it with FB alone (s0ng1v/Octans issue #142): 01 5A 00 01 00 01 = 90 %,
        // 01 5F 01 01 00 01 = 95 % on the charger, 00 55 00 00 00 00 switched off, so FB is asked by itself when
        // FD gets no AA 55. Not confirmed on hardware here. (upgrade-electron 198ee81)
        Entry {
            channel: Some(vec![Rule::page(0x0001).usage(0x06)]),
            steps: vec![
                Step::feature(0x00, 65, akko_mode).with_request(pad(&[0x00, 0xfd], 65)).with_wait(20).with_tries(4),
                Step::feature(0x00, 65, akko_battery).with_request(pad(&[0x00, 0xfb], 65)).with_wait(20).with_tries(4),
            ],
            fallback_steps: Some(vec![
                Step::feature(0x00, 65, royalaxe_battery).with_request(pad(&[0x00, 0xfb], 65)).with_wait(20).with_tries(4),
            ]),
            ..Entry::new("Akko 2.4G receiver", "keyboard", 0x25a7, &[0x2420])
        },
        // Keyboards on Shinetek's platform. AJAZZ's own web driver (ajazz.shinetek-ic.net,
        // page-9c57e487fba44e27.js, read 2026-12-27) opens FF02/0002 of the shared receiver 8fff and of each
        // cable and writes AA 55 CC 33 0E on report 0 (getDeviceStatusAndBattery). Owners' frames agree: an
        // AK820 Max Plus on the receiver 0E 42 01 00 = 66 % (BrimDeck #613), a LANGTU T98 0E 4E 01 = 78 %, FF as
        // the cable goes in (vigil-watt's docs), an Attack Shark X98 on 8fff (krisgfx9's semico.cpp). Byte 7
        // stayed 0 on that T98 while it charged, so 0 there isn't taken as "not charging". Several makers'
        // keyboards share the receiver. Its mice are asked another way that nobody has measured: left out, as are
        // 9fff (issue #647) and 7fff (issue #374, answers nothing). Not confirmed on hardware here.
        // (upgrade-electron 76ab606)
        shinetek("Shinetek keyboard receiver", &[0x8fff], false),
        shinetek("AJAZZ AK820 (cable)", &[0xa128], true),
        shinetek("AJAZZ AK108 V2 (cable)", &[0xa143], true),
        shinetek("AJAZZ AK820 MAX (cable)", &[0xa036, 0xa206, 0xa207, 0xa208], true),
        shinetek("Attack Shark X98 (cable)", &[0xa034], true),
        // ATK YOGO 75 PRO keyboard on its 2.4G dongle 373B:11FF (issue #444), as ATK's own ATK HUB reads it
        // (v3.2.35, read 2026-12-09: device table "0x11ff":"yogo_75pro", EVISION_V2 keyboard controller).
        // On 0xFF60/0x61 it writes 32-byte frames AA <cmd> <offset lo> <offset hi> <length> <request code
        // lo> <hi> 00..: first AA 10 (start), then AA 30 (power_info). A reply echoes the request code at
        // bytes 5-6, byte 2 = FF is an error, and its data starts at byte 8: the level (capped at 100),
        // then 2 = charging. ATK HUB tries a 64-byte frame when 32 gets no answer. Not confirmed on
        // hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: vec![
                Step::new(pad(&[0x00, 0xaa, 0x10, 0, 0, 0, 0x01, 0x00], 33), atk_evision_start),
                Step::new(pad(&[0x00, 0xaa, 0x30, 0, 0, 0, 0x02, 0x00], 33), atk_evision_power),
            ],
            fallback_steps: Some(vec![
                Step::new(pad(&[0x00, 0xaa, 0x10, 0, 0, 0, 0x01, 0x00], 65), atk_evision_start),
                Step::new(pad(&[0x00, 0xaa, 0x30, 0, 0, 0, 0x02, 0x00], 65), atk_evision_power),
            ]),
            family: Some("ATK YOGO 75".into()),
            ..Entry::new("ATK YOGO 75 PRO (dongle)", "keyboard", 0x373b, &[0x11ff, 0x1200])
        },
        // KRUX Drox keyboard on its 2.4G dongle 3299:2736 (issue #332). Krux's web driver
        // (krux.tech/drox-soft, read 2026-12-10) talks to this id in PMO's AA frames on 0xFF60/0x61: AA
        // <cmd> <offset lo hi> <length>, answered with the same header and 55 (done) or 0F (failed) at
        // byte 7. Its command list names 0x30 = battery status; PMO's own hub (pmohub.cn, the same code)
        // reads it as start AA 10, AA 30 with length 0x18, level at byte 8, then stop AA 11. Without the
        // start the keyboard answers 0F. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: pmo_steps(),
            ..Entry::new("KRUX Drox (dongle)", "keyboard", 0x3299, &[0x2736])
        },
        // PMO's shared 2.4G receiver 36b0:3002 (Aurora 80, PMO P75, WAVE 75, PMO 80; issue #342): PMOHub
        // 2.1.11 (pmohub.cn, read 2026-12-13) lists it as RECEIVER_24G and reads it with these same AA
        // frames on 0xFF60/0x61. Not confirmed on hardware. (upgrade-electron b3f42d5)
        Entry {
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: pmo_steps(),
            ..Entry::new("PMO keyboard (2.4G receiver)", "keyboard", 0x36b0, &[0x3002])
        },
        // A Keychron mouse behind the Keychron Link 3434:d030 (issue #72). Keychron's Launcher
        // (launcher.keychron.com, read 2026-12-13) talks to it through the Link's "bridge" collection
        // 0x008C/0x0001 with its 1K mouse protocol: feature report 0x51 06 (20 data bytes), 200 ms, then
        // GetFeature 0x51: 06 <version 2> <vid 2> <pid 2> .. <mode at 10> <level at 11> <state at 12,
        // non-zero charging>. Keychron keyboards on the Link have no battery command (Keychron's QMK
        // firmware), so they give no reading. Not confirmed on hardware. (upgrade-electron b3f42d5)
        // The report is 1001 bytes long there, so Windows refuses a shorter read (krisgfx9, on a real M3); the short
        // one stays as the second try. The cables of the M3, M1, M3 Mini, M2, M2 Mini, M6 and M7 take the same
        // command. (upgrade-electron 584ef59)
        Entry {
            family: Some("Keychron 1K mouse".into()),
            channel: Some(vec![Rule::page(0x008c).usage(0x0001)]),
            steps: keychron_1k(),
            ..Entry::new("Keychron mouse (Keychron Link)", "mouse", 0x3434, &[0xd030, 0xd031])
        },
        Entry {
            family: Some("Keychron 1K mouse".into()),
            wired: true,
            channel: Some(vec![Rule::page(0x008c).usage(0x0001)]),
            steps: keychron_1k(),
            ..Entry::new("Keychron 1K mouse (cable)", "mouse", 0x3434, &[0xd033, 0xd035, 0xd036, 0xd03b, 0xd03d, 0xd03f, 0xd044])
        },
        // ATK "Waizowl" mice (ATK's web hub, class Qr; vendor driver decoded, not hardware-confirmed):
        // report 2, 0E 81 01 = get control data; byte 5 the level, 6 the state (1 charging, 2 asleep or
        // not linked). ATK's hub sends and reads it as FEATURE report 2 (class I$ promiseRun:
        // sendFeatureReport, then receiveFeatureReport); it checks only the command id, byte 3. ATK
        // Duckbill ELITE 1282, 8K dongle 1283.
        Entry {
            channel: Some(vec![Rule::page(0xff02).usage(0x02)]),
            steps: vec![Step::feature(0x02, 64, |f, _, _| {
                if f.len() < 7 || f[0] != 0x02 || f[3] != 0x01 {
                    None
                } else if f[6] == 2 {
                    Some(OFFLINE)
                } else if f[5] < 1 || f[5] > 100 {
                    None
                } else {
                    Some(Part::new(f[5], f[6] == 1))
                }
            })
            .with_request(pad(&[0x02, 0x0e, 0x81, 0x01], 64))
            .with_wait(20)
            .with_tries(5)],
            ..Entry::new("ATK Duckbill ELITE (Waizowl)", "mouse", 0x373b, &[0x1282, 0x1283])
        },
        // MCHOSE's newer mice (M HUB newMouseFilters; vendor driver decoded, MyFinder implements it,
        // not hardware-confirmed): output report 4D 01 01 00 00 09 00 00 08 = read device info; the
        // reply echoes 00 09 at 4-5, byte 19 charge state, 20 the level (0 = not linked), FF at 8 = not
        // ready yet. M HUB retries a 0 before calling it off, so a 0 keeps waiting.
        Entry {
            channel: Some(vec![Rule::page(0xff01), Rule::page(0xff0b)]),
            steps: vec![Step::new(pad(&[0x4d, 0x01, 0x01, 0x00, 0x00, 0x09, 0x00, 0x00, 0x08], 64), |f, _, _| {
                if f.len() < 21 || f[0] != 0x4d || f[4] != 0x00 || f[5] != 0x09 || f[8] == 0xff {
                    None
                } else if f[20] == 0 || f[20] > 100 {
                    None
                } else {
                    Some(Part::new(f[20], f[19] == 1))
                }
            })],
            ..Entry::new(
                "MCHOSE A5 V3, A7 V3, K7 V2, R7 Ultra, V7 Pro, G3 V3",
                "mouse",
                0x3837,
                &[
                    0x1014, 0x1016, 0x1018, 0x101c, 0x101d, 0x4026, 0x4027, 0x4028, 0x4029, 0x402a, 0x4030, 0x4031, 0x4032,
                    0x4033, 0x4034, 0x4035, 0x4037, 0x4038, 0x403a, 0x403b, 0x403d, 0x403e, 0x4041,
                    0x4036, 0x403c, 0x403f, 0x4040, 0x4043, // cables: R7 Ultra, K7 V2 Ultra, A7 Magnetic, K5 V2, A7 V4 Ultra+ (M HUB)
                ],
            )
        },
        // VGN "ldMs" mice (VGN's web driver, class Wr; vendor driver decoded, not hardware-confirmed):
        // report A0, A0 02 25 = power, level at byte 3. Dragonfly F1 V2 Extreme 101b / receiver 1a18,
        // Falcon3 Extreme 102e / 1a2a, Falcon3 Extreme+ 1037 / 1a29.
        Entry {
            channel: Some(vec![Rule::page(0xffa0).usage(0x02)]),
            steps: vec![Step::new(pad(&[0xa0, 0x02, 0x25], 33), |f, _, _| {
                if f.len() < 4 || f[0] != 0xa0 || f[1] != 0x02 || f[2] != 0x25 || f[3] < 1 || f[3] > 100 {
                    None
                } else {
                    Some(Part::level(f[3]))
                }
            })],
            ..Entry::new(
                "VGN Dragonfly F1 V2 Extreme, Falcon3 Extreme",
                "mouse",
                0x391d,
                &[0x101b, 0x1a18, 0x102e, 0x1a2a, 0x1037, 0x1a29],
            )
        },
        // VGN "king" mice (VGN's web driver, class Zd; vendor driver decoded, not hardware-confirmed):
        // report 0x20 with the user-config read 08; the reply echoes 08 at byte 8, the level at 17.
        Entry {
            channel: Some(vec![Rule::page(0xff10).usage(0x10)]),
            steps: vec![vgn_king()],
            ..Entry::new("VGN (king)", "mouse", 0x372e, &[0x10ac, 0x10ad])
        },
        Entry {
            channel: Some(vec![Rule::page(0xff10).usage(0x10)]),
            steps: vec![vgn_king()],
            ..Entry::new("VGN (king)", "mouse", 0x9981, &[0x6002, 0x7002])
        },
        // Pulsar's Sonix "Fusion2" dongles and mice (pulsar-mouse-linux feinmann8k.py,
        // xlite_v4_wireless.py, fusion2_8k_dongle.py, x3.py; on hardware: dongle 88 %, X3 on its cable
        // 87 % and charging): feature report 0 on interface 3, register 08/81 read with a 16-bit sum at
        // the end; level at byte 6 (7 with the report id), FF = the dongle has no mouse; register 83
        // gives charging.
        Entry {
            channel: Some(vec![Rule::any().interface(3)]),
            steps: pulsar_fusion2_steps(),
            ..Entry::new(
                "Pulsar Xlite V4, X3, Feinmann (Fusion2)",
                "mouse",
                0x3710,
                &[0x5402, 0x5403, 0x5404, 0x3401, 0x3409, 0x3410],
            )
        },
        // Zebronics' Compx receiver 3554:fc0a doesn't speak the VXE frame: it keeps the level in feature
        // report 6, 06 00 02 00 <counter> <percent> 14 80 (TaskbarVitals zebronics.cpp, a local capture).
        // That capture only ever saw 64 (100 %), and a similar feature report 6 on other Compx receivers
        // turned out to stay at 100 % (issue #6), so it is on the not-confirmed list until an owner checks it.
        Entry {
            channel: Some(vec![Rule::page(0xff02).usage(0x02)]),
            steps: vec![Step::feature(0x06, 8, |f, _, _| {
                if f.len() < 6 || f[0] != 0x06 || f[5] < 1 || f[5] > 100 {
                    None
                } else {
                    Some(Part::level(f[5]))
                }
            })
            .with_wait(0)
            .with_tries(2)],
            ..Entry::new("Zebronics receiver", "mouse", 0x3554, &[0xfc0a])
        },
        // Darmoshark M3 XS Pro on its cable (HaloBattery #430, 63 %, which calls it the N5; Darmoshark's own list
        // says M3 XS Pro): the receiver's 41 00 81 01 as 01 00 81 01,
        // so the last byte is 0x1E to keep the frame's sum at 0xA1 (the receiver 1915:0723: devices2.rs).
        Entry {
            family: Some("Darmoshark".into()),
            wired: true,
            channel: Some(vec![Rule::page(0xff0a).usage(0x01)]),
            steps: vec![Step::new(nordic_request(0x01, 0x1e), nordic_battery)],
            ..Entry::new("Darmoshark M3 XS Pro (cable)", "mouse", 0x1915, &[0x073c])
        },
        // SteelSeries Aerox 3 Wireless Gen 2 (rivalcfg branch device_aerox3_wireless_gen2; the #276
        // owner's traces D2 00 61 00 = 97 %, 92 01 64 00): plain percent at byte 2, charging at 1,
        // 0xFF = not known yet.
        Entry {
            channel: Some(vec![Rule::any().interface(3)]),
            steps: vec![Step::new(vec![0x00, 0xd2], aerox3_gen2(0xd2))],
            ..Entry::new("SteelSeries Aerox 3 Wireless Gen 2", "mouse", STEELSERIES, &[0x1890])
        },
        Entry {
            wired: true,
            channel: Some(vec![Rule::any().interface(3)]),
            steps: vec![Step::new(vec![0x00, 0x92], aerox3_gen2(0x92))],
            ..Entry::new("SteelSeries Aerox 3 Wireless Gen 2 (cable)", "mouse", STEELSERIES, &[0x1892])
        },
        // Rival 650 Wireless (rivalcfg rival650.py): the Rival 3 Wireless's request, on interface 0.
        Entry {
            channel: Some(vec![Rule::any().interface(0)]),
            steps: vec![Step::new(vec![0x00, 0xaa, 0x01], |f, _, _| {
                if f.len() < 3 {
                    None
                } else if f[0] == 0 || f[0] > 100 || (f[0] == 0x40 && f[1] == 0xff) {
                    Some(OFFLINE)
                } else {
                    Some(Part::new(f[0], f[2] != 0))
                }
            })],
            ..Entry::new("SteelSeries Rival 650 Wireless", "mouse", STEELSERIES, &[0x1726])
        },
        // The Rival 650 on its cable (172b): the same request; a silent read isn't the mouse being off.
        Entry {
            wired: true,
            channel: Some(vec![Rule::any().interface(0)]),
            steps: vec![Step::new(vec![0x00, 0xaa, 0x01], |f, _, _| {
                if f.len() < 3 || f[0] == 0 || f[0] > 100 || (f[0] == 0x40 && f[1] == 0xff) {
                    None
                } else {
                    Some(Part::new(f[0], f[2] != 0))
                }
            })],
            ..Entry::new("SteelSeries Rival 650 Wireless (cable)", "mouse", STEELSERIES, &[0x172b])
        },
        // Rival Pro (rivalcfg PR #294, captured from GG and tested by its author): 92 00 <mouse %> ... GG's own
        // spec for this base station covers the Sensei Pro, Sensei Pro Mini, Rival Pro and Rival Pro Mini, on
        // 1880 and the travel dongle 1882 (OpenMouse; 1882 not seen on hardware).
        Entry {
            channel: Some(vec![Rule::page(0xffc0).usage(0x01), Rule::any().interface(2)]),
            steps: vec![Step::new(vec![0x00, 0x92], |f, _, _| {
                if f.len() < 3 || f[0] != 0x92 || f[2] < 1 || f[2] > 100 {
                    None
                } else {
                    Some(Part::level(f[2]))
                }
            })],
            ..Entry::new("SteelSeries Rival Pro, Sensei Pro", "mouse", STEELSERIES, &[0x1880, 0x1882])
        },
    ];
    // ...asusMice()
    v.extend(asus_mice());
    v.extend(vec![
        // HyperX Pulsefire Haste 2 Wireless and Haste 2 Core Wireless (NGENUITY's protocol; fuyue521's
        // notes, level = NGENUITY on 0ab5 and 0f98; HaloBattery hyperx_ngenuity.py): the Cloud Alpha
        // 2's two steps on 0xFF00/0x0001.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: hyperx_alpha2_steps(),
            // a waking mouse can leave the first question unanswered (krisgfx9 #376)
            fallback_steps: Some(hyperx_alpha2_steps()),
            ..Entry::new("HyperX Pulsefire Haste 2 Wireless", "mouse", HP, &[0x0f98, 0x0ab5, 0x0299]) // 0299: revision 2
        },
        // On its cable (0d97) 52 01 answers 0 although the mouse is there (OpenMouse
        // hyperx-pulsefire-haste-2-s.md, krisgfx9 #376), so only the battery is asked.
        Entry {
            wired: true,
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: hyperx_alpha2_steps().split_off(1),
            ..Entry::new("HyperX Pulsefire Haste 2 Wireless (cable)", "mouse", HP, &[0x0d97, 0x0f97]) // 0f97: revision 2
        },
    ]);
    // The same two questions on the rest of the family: Haste 2 Mini, Saga Pro (tested on hardware, ferloom #553;
    // its cable is on FF13) and Haste 2 S (its owner's reply 51 02 2F 00 1C 00 E8 0E = 47 %, ferloom #201; on
    // FF90/FF00). None is confirmed on hardware here. (upgrade-electron 4304fbe)
    let ff00 = || Rule::page(0xff00).usage(0x01);
    for (name, dongle, cable, channel) in [
        ("HyperX Pulsefire Haste 2 Mini Wireless", 0x0da0, 0x0ba0, vec![ff00()]),
        ("HyperX Pulsefire Saga Pro Wireless", 0x06bf, 0x04bf, vec![ff00(), Rule::page(0xff13)]),
        ("HyperX Pulsefire Haste 2 S Wireless", 0x0bb8, 0x0ab8, vec![Rule::page(0xff90).usage(0xff00)]),
    ] {
        v.push(Entry {
            channel: Some(channel.clone()),
            steps: hyperx_alpha2_steps(),
            fallback_steps: Some(hyperx_alpha2_steps()),
            ..Entry::new(name, "mouse", HP, &[dongle])
        });
        v.push(Entry {
            wired: true,
            channel: Some(channel),
            steps: hyperx_alpha2_steps().split_off(1),
            ..Entry::new(&format!("{name} (cable)"), "mouse", HP, &[cable])
        });
    }
    v.extend(vec![
        // The first Pulsefire Haste Wireless: the Dart's question, answered 51 00 00 09 <percent> <0, 1 charging,
        // 2 full> (an owner's replies in ferloom #1049). 51 .. 02 EC is an error, not a level. Not confirmed here.
        Entry {
            channel: Some(vec![Rule::page(0xff00), Rule::page(0xff13)]),
            steps: vec![hyperx_heartbeat(0x09)],
            ..Entry::new("HyperX Pulsefire Haste Wireless", "mouse", HP, &[0x028e, 0x048e])
        },
        // HyperX Pulsefire Dart (santeri3700's reverse engineering, from captures): the heartbeat 00 51,
        // answered 51 00 00 03 <percent> <charging 1 / full 2>. 16e1 is the dongle, 16e2 the cable.
        Entry {
            channel: Some(vec![Rule::page(0xff00), Rule::page(0xff13)]),
            steps: vec![hyperx_heartbeat(0x03)],
            ..Entry::new("HyperX Pulsefire Dart", "mouse", KINGSTON, &[0x16e1, 0x16e2])
        },
        // The Dart under HP's vendor id, from NGENUITY's tables. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff00), Rule::page(0xff13)]),
            steps: vec![hyperx_heartbeat(0x03)],
            ..Entry::new("HyperX Pulsefire Dart (HP)", "mouse", HP, &[0x068e, 0x088e])
        },
        // MSI VERSA PRO WIRELESS (HaloBattery msi.py parse_pro_reply, tested by its reporter):
        // 00 0D B0 01 .. 05 on 0x00FF/0x0001; reply byte 6 = 05, level at 8, 9 = 01 on external power.
        Entry {
            channel: Some(vec![Rule::page(0x00ff).usage(0x01)]),
            steps: vec![msi_pro_step()],
            ..Entry::new("MSI VERSA PRO Wireless", "mouse", 0x0db0, &[0x1fc6])
        },
        // MSI STRIKE PRO WIRELESS keyboard: the same frame (HaloBattery, on hardware). Not confirmed here.
        // (upgrade-electron 45c0635)
        Entry {
            channel: Some(vec![Rule::page(0x00ff).usage(0x01)]),
            steps: vec![msi_pro_step()],
            ..Entry::new("MSI STRIKE PRO Wireless", "keyboard", 0x0db0, &[0x1620])
        },
        // NZXT Lift Elite Wireless (HaloBattery nzxt.py, a USBPcap of CAM, #148; both links confirmed):
        // 4E 02 81 00 B0, reply 4E 02 97 ...: level 16-bit at 17-18, charging bit 0 of byte 22. Silent
        // while NZXT CAM is open.
        Entry {
            channel: Some(vec![Rule::page(0xffca).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x4e, 0x02, 0x81, 0x00, 0xb0], 64), |f, _, _| {
                if f.len() < 27 || f[0] != 0x4e || f[1] != 0x02 || f[2] != 0x97 {
                    return None;
                }
                let level = u16::from(f[17]) | (u16::from(f[18]) << 8);
                (1..=100).contains(&level).then(|| Part::new(level as u8, f[22] & 1 != 0))
            })],
            ..Entry::new("NZXT Lift Elite Wireless", "mouse", 0x1e71, &[0x2101, 0x2129])
        },
        // Cooler Master MM712 (checked by HaloBattery) and MM731 on their shared receiver 01b7 or cables
        // (syntactic-spice/coolermaster-usb-protocol, riVFerd/MM731-Controller): 46 81, reply 47 81
        // <model> ... level at 10, charging at 11.
        Entry {
            channel: Some(vec![Rule::page(0xff0a).interface(3)]),
            steps: vec![Step::new(vec![0x00, 0x46, 0x81, 0x00], |f, _, _| {
                if f.len() < 12 || f[0] != 0x47 || f[1] != 0x81 || f[10] < 1 || f[10] > 100 {
                    None
                } else {
                    Some(Part::new(f[10], f[11] != 0))
                }
            })],
            ..Entry::new("Cooler Master MM712, MM731", "mouse", 0x2516, &[0x01b7, 0x0169, 0x0167])
        },
        // VAXEE wireless dongles (ryanlewis/mousebatt protocol.rs, stuffz/mouse-battery-monitor;
        // HaloBattery vaxee.py on an E1 Wireless): feature report 0E A5 0B 01 01 -> value at 5 in 5 %
        // steps; 0x10 = charging.
        Entry {
            channel: Some(vec![Rule::page(0xff05)]),
            steps: vec![
                vaxee_step(0x0b, |v| (1..=20).contains(&v).then(|| Part::level(v * 5))),
                vaxee_step(0x10, |v| Some(Part::charging(v != 0))).optional(),
            ],
            ..Entry::new("VAXEE wireless", "mouse", 0x3057, &[0x1001, 0x1002, 0x2001, 0x2002])
        },
        // CROCIRIS X7 receiver (TaskbarVitals crociris.cpp, from the vendor's WebHID hub; 97 % on
        // hardware): AA 12, reply 55 12 <len> 00 <charging> <percent> <full> <link>; link low nibble
        // 1 = linked.
        Entry {
            channel: Some(vec![Rule::page(0xff0a).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x00, 0xaa, 0x12, 0x00, 0x00], 65), |f, _, _| {
                if f.len() < 8 || f[0] != 0x55 || f[1] != 0x12 {
                    None
                } else if (f[7] & 0x0f) != 1 || f[5] == 0 {
                    Some(OFFLINE)
                } else if f[5] > 100 {
                    None
                } else {
                    Some(Part::new(f[5], f[4] != 0))
                }
            })],
            ..Entry::new("CROCIRIS X7", "mouse", 0x36f9, &[0xaa20])
        },
        // DARKRIM SHADOW (TaskbarVitals docs/darkrim.md, from DARKRIM's app and hardware): a fixed
        // request with its CRC, reply FE 03 10 00 02 .. <b> at byte 11: low 7 bits percent, top bit
        // charging.
        Entry {
            channel: Some(vec![Rule::page(0xff02).usage(0x02).interface(3)]),
            steps: vec![Step::new(
                pad(&[0x00, 0xfe, 0x03, 0x10, 0x00, 0x01, 0x00, 0x01, 0x02, 0x00, 0x01, 0x00, 0x9b, 0x15], 65),
                |f, _, _| {
                    if f.len() < 12 || f[0] != 0xfe || f[1] != 0x03 || f[2] != 0x10 || f[4] != 0x02 {
                        return None;
                    }
                    let level = f[11] & 0x7f;
                    (1..=100).contains(&level).then(|| Part::new(level, f[11] & 0x80 != 0))
                },
            )],
            ..Entry::new("DARKRIM SHADOW", "headset", 0x3654, &[0x6901])
        },
        // Ninjutso Sora V3 (OpenMouse's ninjutso codecs; HaloBattery: both links matched NinjaForce):
        // feature report 6, 16 bytes; 06 12 = level, 06 11 = charging; the value at byte 8.
        // Its 2.4G receiver is eb02 (#379): NinjaForce (ninjaforce.co, read 2026-12-10) sends report 6 to
        // whichever collection declares it and, on its receivers (eb01, eb02, eb03), first asks 06 13
        // whether the mouse is online (byte 8 = 1). Windows refused report 6 on the receiver's 0xFF01, so
        // 0xFF00 and 0xFF02 follow.
        Entry {
            channel: Some(ninjutso_channels()),
            steps: ninjutso_steps(),
            ..Entry::new("Ninjutso Sora V3", "mouse", 0x093a, &[0xe010])
        },
        Entry {
            channel: Some(ninjutso_channels()),
            steps: ninjutso_receiver_steps(),
            ..Entry::new("Ninjutso Sora V3", "mouse", 0x093a, &[0xeb02, 0xeb03])
        },
        // Ninjutso TEN / TEN AIR receiver 093a:eb01 (issue #445): OpenMouse's mouse-protocol (from the
        // JavaScript of Ninjutso's NinjaForce web panel; not checked on hardware there) puts it in the Sora
        // V3's protocol group, read the same way. The owner's scan saw feature 6 all zeros, which is what
        // it returns before a request is set. NinjaForce itself was not reachable to re-read. Not confirmed
        // on hardware.
        Entry {
            channel: Some(ninjutso_channels()),
            steps: ninjutso_receiver_steps(),
            ..Entry::new("Ninjutso TEN", "mouse", 0x093a, &[0xeb01])
        },
        // G-Wolves VUK on its 8K Receiver-N (33e4:3917, issue #375) and its cable (3908). G-Wolves' web
        // driver (mouse.xyz) marks the VUK "old protocol"; its getOldBattery (read in a copy of that
        // driver's code): feature report 0 of 64 bytes, 00 02 8F <1 on the receiver, 0 on the cable>,
        // then the reply A1 02 8F .. <charging> <level> (with or without a byte before it). The
        // collection is the one with the 64-byte feature report (0xFFFF here). The receiver is confirmed by
        // its owner (#375); the cable is not confirmed yet.
        g_wolves_old("G-Wolves VUK", &[0x3917], 1, false),
        g_wolves_old("G-Wolves VUK", &[0x3908], 0, true),
        // The HTX Mini on its 8K Receiver-N 33e4:2717 (issue #578) and its cable 2708 is old protocol too
        // (mouse.fit 1.0.0.56 env-models.json: "HTX Mini", IsNewProtocol 0, PIDWireless 2717, PIDWired
        // 2708). Not confirmed on hardware. (upgrade-electron 05db970)
        g_wolves_old("G-Wolves HTX Mini", &[0x2717], 1, false),
        g_wolves_old("G-Wolves HTX Mini", &[0x2708], 0, true),
        // G-Wolves' "new protocol" mice (issue #546: Fenrir Pro on its 8K Receiver-N 33e4:3617). G-Wolves' web
        // driver (mouse.fit, 1.0.0.56, read 2026-12-19) lists them with XVI 1 and IsNewProtocol 1 and reads
        // them with getBatPer: feature report 0 of 64 bytes, 00 00 02 02 00 83 (byte 2 = WiredDeviceID, 2 for
        // all of them, on the receiver and the cable), 100 ms, then the reply A1 .. .. 02 .. 83 <charging>
        // <level %> (with or without a byte before it). No match means the mouse is asleep. Same 0xFFFF
        // collection as the VUK; #546's channels match #375's. 3817 is the shared 8K receiver (HTM Plus's own).
        // Not confirmed on hardware.
        g_wolves_new("G-Wolves Fenrir Pro", 0x3617, false, None),
        g_wolves_new("G-Wolves Fenrir Pro (cable)", 0x3608, true, None),
        g_wolves_new("G-Wolves HSK Pro 2.0", 0x6817, false, None),
        g_wolves_new("G-Wolves HSK Pro 2.0 (cable)", 0x6808, true, None),
        g_wolves_new("G-Wolves HTXU", 0x5617, false, None),
        g_wolves_new("G-Wolves HTXU (cable)", 0x5608, true, None),
        g_wolves_new("G-Wolves mouse (8K receiver)", 0x3817, false, Some("G-Wolves HTM Plus")),
        g_wolves_new("G-Wolves HTM Plus (cable)", 0x3808, true, Some("G-Wolves HTM Plus")),
    ]);
    v.extend(pwnage());
    // ...YXT_MICE.flatMap(...)
    v.extend(yxt_mice());
    v.extend(vec![
        // Not confirmed on hardware; the mouse of #640 isn't named, so other mice may use this receiver too.
        // (upgrade-electron b1dd8c9)
        Entry {
            channel: Some(vec![Rule::page(0xff01).usage(0x01)]),
            steps: cy_steps(),
            ..Entry::new("FURYCUBE G11 (CY receiver)", "mouse", 0xb832, &[0x0011])
        },
        // Delux M800 Pro / Kmart wireless mouse receiver and cable (fuyue521 misc_mice.cpp; OpenMouse's
        // kmart, confirmed on 5b2f): feature report 0C 01 20 00 <sequence> (the sequence must change),
        // level at 18, state at 19 (1 charging, 2 full). fuyue521 PollDeluxM800 checks the 0x20 echo.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![delux_step()],
            // the first answer can be empty until it is asked again (OpenMouse, M800Control)
            fallback_steps: Some(vec![delux_step()]),
            ..Entry::new("Delux M800 Pro", "mouse", 0x248a, &[0x5b2f, 0x5b2e])
        },
        // Redragon M690 PRO receiver (OpenMouse redragon, verified on firmware 2.95/2.97; BrimDeck):
        // feature report 5, 8 bytes. 05 80 asks if the mouse is linked, 05 90 for the status:
        // 05 90 11 <percent>. Its receiver calls itself "M690-PRO" (OpenMouse); other mice share its
        // id (the entry below).
        Entry {
            product: Some(re("(?i)M690")),
            channel: Some(vec![Rule::page(0xff00).usage(0x01).interface(1)]),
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
            ..Entry::new("Redragon M690 PRO", "mouse", 0x258a, &[0x002f])
        },
        // Redragon M602-KS and other mice on the same SinoWealth receiver id (258a:002f, issue #271).
        // Redragon's own M602-KS software (Redragon_M602KS_Software.exe, Cfg.ini PID 002E / PID2 002F;
        // read 2026-12-05) asks only the status: SetFeature 05 90 00.. (8 bytes), 20 ms, GetFeature
        // report 5. It never asks 05 80. The level is confirmed by its owner (issue #271, upgrade-electron
        // 4b74364); with the mouse off the receiver may go on giving the last one, but no scan shows that
        // state yet.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01).interface(1)]),
            steps: vec![m690_step(pad(&[0x05, 0x90], 8), redragon_power)],
            ..Entry::new("Redragon M602-KS", "mouse", 0x258a, &[0x002f])
        },
        // The answer has no command in it: a 16-bit level and the charging byte (19 00 00 = 25 %). 40 FF is
        // a SteelSeries dongle without its mouse; anything else out of shape belongs to another question.
        Entry {
            channel: Some(vec![Rule::any().interface(3)]),
            steps: vec![Step::new(vec![0x00, 0xaa, 0x01], |f, product_id, _| {
                if f.len() < 3 {
                    None
                } else if f[0] > 100 || f[1] == 0xff {
                    Some(OFFLINE)
                } else if f[0] == 0 || f[1] != 0 || (product_id == 0x1830 && f[2] > 1) {
                    None
                } else {
                    Some(Part::new(f[0], f[2] != 0))
                }
            })],
            ..Entry::new("SteelSeries Rival 3 Wireless", "mouse", STEELSERIES, &[0x1830, 0x1872])
        },
        Entry {
            channel: Some(vec![Rule::any().interface(3)]),
            steps: vec![Step::new(vec![0x00, 0xd2], aerox_mouse(0xd2))],
            // asked again: with GG open one question can get lost
            fallback_steps: Some(vec![Step::new(vec![0x00, 0xd2], aerox_mouse(0xd2))]),
            ..Entry::new(
                "SteelSeries Aerox and Prime Wireless",
                "mouse",
                STEELSERIES,
                &[0x1838, 0x1878, 0x1852, 0x185c, 0x1860, 0x1858, 0x1874, 0x1840, 0x1848],
            )
        },
        Entry {
            wired: true,
            channel: Some(vec![Rule::any().interface(3)]),
            steps: vec![Step::new(vec![0x00, 0x92], aerox_mouse(0x92))],
            fallback_steps: Some(vec![Step::new(vec![0x00, 0x92], aerox_mouse(0x92))]),
            ..Entry::new(
                "SteelSeries Aerox and Prime Wireless (cable)",
                "mouse",
                STEELSERIES,
                &[0x183a, 0x187a, 0x1854, 0x185e, 0x1862, 0x185a, 0x1876, 0x1842, 0x184a],
            )
        },
        // Finalmouse UltralightX dongle 361d:0100 (issue #571), from Finalmouse's own XPANEL web app (WebHID,
        // read 2026-12-20): output report 4 = <2+len> <80|cmd> <len> <payload>, answers on input report 5 as
        // <2+len> <cmd> <len> <payload>. XPANEL asks "all" (cmd 60) and takes the battery from the burst:
        // 26 = state of charge (> 100 = none) + mV, 05 = cell mV (XPANEL's own curve), 25 = charging, 24 = link
        // (0 = mouse not linked). The owner's scan has the dongle's own 0D frames (signal strength, -22 dBm),
        // not the battery. Which of 26 / 05 the ULX firmware sends isn't known, so either is taken; the short
        // request is padded by Windows to the collection's own length. Not confirmed on hardware yet.
        // (upgrade-electron 98f7766)
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![Step { timeout_ms: Some(3000), ..Step::new(vec![0x04, 0x02, 0xe0, 0x00], finalmouse_battery) }],
            fallback_steps: Some(vec![Step { timeout_ms: Some(3000), ..Step::new(vec![0x04, 0x02, 0x85, 0x00], finalmouse_battery) }]),
            ..Entry::new("Finalmouse UltralightX", "mouse", 0x361d, &[0x0100])
        },
        // Fractal Design Scape headset on its dongle 36bc:0001 (issue #566), from Fractal's own Adjust Pro web
        // app (WebHID, classes BTDongle and Headset, read 2026-12-20): output report 2 = <device> <command> on
        // the FF00/0001 collection, answered on input report 2 as <device> <command> <status 0> <data>.
        // F1 21 = the headset's state through the dongle: battery % at data[14], 1 at data[18] while the
        // headset is linked, 1 at data[22] on its cable. The dongle's own 11 21 "connected" byte flaps with
        // the radio (scapectl, on hardware), so it isn't asked. Not confirmed on hardware here yet.
        // (upgrade-electron 98f7766)
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![Step::new(vec![0x02, 0xf1, 0x21], |f, _, _| {
                if f.len() < 20 || f[..4] != [0x02, 0xf1, 0x21, 0] {
                    return None;
                }
                if f[19] != 1 {
                    return Some(OFFLINE); // off, out of range or on its stand
                }
                (1..=100).contains(&f[15]).then(|| Fields { capacity: Some(f[15]), charging: f.get(23).map(|&c| c == 1), ..Fields::default() }.into())
            })],
            ..Entry::new("Fractal Design Scape", "headset", 0x36bc, &[0x0001])
        },
    ]);
    v
}

/// table.js `FINALMOUSE_CURVE`: Finalmouse XPANEL's cell curve (3.00-4.38 V -> 0-100 %, linear between points).
const FINALMOUSE_CURVE: [(f64, f64); 7] =
    [(4380.0, 100.0), (4170.0, 75.0), (3880.0, 50.0), (3740.0, 25.0), (3660.0, 10.0), (3620.0, 5.0), (3000.0, 0.0)];

/// table.js `finalmouseBattery`: an input report 5 from the Finalmouse ULX dongle, 05 <2+len> <cmd> <len>
/// <payload>. 25 (charging) is noted for the burst's later frames; 24 with 0 = the mouse isn't linked.
fn finalmouse_battery(f: &[u8], _product_id: u16, reading: &Partial) -> Option<Part> {
    finalmouse_report(f, reading, 0x05)
}

/// The same payloads on input report `report` (the Starlight X's is 2).
pub(super) fn finalmouse_report(f: &[u8], reading: &Partial, report: u8) -> Option<Part> {
    if f.len() < 5 || f[0] != report || u16::from(f[1]) != u16::from(f[3]) + 2 {
        return None;
    }
    let (cmd, len) = (f[2] & 0x7f, f[3]);
    let charging = reading.scratch_value("_charging").map(|c| c == 1);
    let with_charging = |fields: Fields| Fields { charging, ..fields };
    let from_mv = |mv: u16| {
        (2500..=4600).contains(&mv).then(|| with_charging(Fields::level(from_voltage(f64::from(mv), &FINALMOUSE_CURVE)).with_voltage(u32::from(mv))).into())
    };
    match cmd {
        0x24 if len >= 1 => (f[4] == 0).then_some(OFFLINE),
        0x25 if len >= 1 => Some(Fields::note("_charging", i64::from(f[4] == 1)).into()),
        0x26 if len >= 1 => {
            if len >= 3 && f.get(4..7) == Some(&[0, 0, 0]) {
                None // no level and no voltage: not read yet
            } else if f[4] <= 100 {
                Some(with_charging(Fields::level(f[4])).into())
            } else if len >= 3 && f.len() >= 7 {
                from_mv(u16::from_le_bytes([f[5], f[6]]))
            } else {
                None
            }
        }
        0x05 if len >= 2 && f.len() >= 6 => from_mv(u16::from_le_bytes([f[4], f[5]])),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{find_in, UsageRule};
    use super::*;
    use crate::device::test_device;

    fn find<'a>(all: &'a [Entry], vendor_id: u16, product_id: u16) -> &'a Entry {
        find_named(all, vendor_id, product_id, "")
    }

    /// `find` for a device whose product string picks the entry (the M690 PRO's "M690-PRO").
    fn find_named<'a>(all: &'a [Entry], vendor_id: u16, product_id: u16, product: &str) -> &'a Entry {
        find_in(all, &test_device(vendor_id, product_id, product, &[]))
            .unwrap_or_else(|| panic!("no entry for {vendor_id:04x}:{product_id:04x}"))
    }

    fn p(step: &Step, f: &[u8]) -> Option<Part> {
        (step.parse)(f, 0, &Partial::default())
    }

    fn req(step: &Step) -> Vec<u8> {
        step.request.build(&Partial::default()).unwrap()
    }

    // test/check-1204 'G-Wolves VUK 33e4:3917 (#375): feature report 0, 00 02 8F 01, reply A1 02 8F .. charging level'
    #[test]
    fn g_wolves_vuk_reads_get_old_battery() {
        let dev = test_device(0x33e4, 0x3917, "", &[(0xffff, 1), (0xffa0, 1)]);
        let e = crate::drivers::table::find(&dev).unwrap();
        assert_eq!(e.name, "G-Wolves VUK");
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let s = &e.steps[0];
        assert_eq!((s.via, s.report_id, s.length, s.wait_ms, s.tries), (Via::Feature, 0x00, 65, Some(50), Some(4)));
        let r = req(s);
        assert_eq!(r.len(), 65);
        assert_eq!(r[..5], [0x00, 0x00, 0x02, 0x8f, 0x01]);
        let parse = |f: &[u8]| (s.parse)(f, 0x3917, &Partial::default());
        let mut with_byte = vec![0x00, 0xa1, 0x02, 0x8f, 0x00, 0x00, 0x4b];
        with_byte.resize(65, 0);
        assert_eq!(parse(&with_byte), Some(Part::new(75, false)));
        assert_eq!(parse(&[0xa1, 0x02, 0x8f, 0x00, 0x01, 0x40, 0]), Some(Part::new(64, true)));
        assert_eq!(parse(&[0x00, 0x00, 0x02, 0x8f, 0x01, 0, 0]), None, "our own request echoed back");
        let cable = crate::drivers::table::find(&test_device(0x33e4, 0x3908, "", &[(0xffff, 1)])).unwrap();
        assert!(cable.wired);
        assert_eq!(req(&cable.steps[0])[4], 0x00);
    }

    // test/check-1221 'G-Wolves HTX Mini 33e4:2717 (#578): old protocol like the VUK, 00 02 8F 01 / cable 2708 00 02 8F 00'
    #[test]
    fn g_wolves_htx_mini_is_old_protocol_like_the_vuk() {
        use crate::drivers::table::find;
        // the reporter's channels
        let chans = [(0xffff, 0), (0x01, 2), (0x01, 6), (0x0c, 1), (0x01, 0x80), (0xffa0, 1), (0xffff, 1)];
        let dev = test_device(0x33e4, 0x2717, "", &chans);
        let e = find(&dev).unwrap();
        assert_eq!(e.name, "G-Wolves HTX Mini");
        assert_eq!(e.family.as_deref(), Some("G-Wolves HTX Mini"));
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let s = &e.steps[0];
        let r = req(s);
        assert_eq!(r.len(), 65);
        assert_eq!(r[..5], [0x00, 0x00, 0x02, 0x8f, 0x01]);
        let mut reply = vec![0x00, 0xa1, 0x02, 0x8f, 0x00, 0x00, 90];
        reply.resize(65, 0);
        assert_eq!((s.parse)(&reply, 0x2717, &Partial::default()), Some(Part::new(90, false)));
        let cable = find(&test_device(0x33e4, 0x2708, "", &chans)).unwrap();
        assert_eq!(cable.name, "G-Wolves HTX Mini (cable)");
        assert!(cable.wired);
        assert_eq!(req(&cable.steps[0])[4], 0x00);
        assert_eq!(find(&test_device(0x33e4, 0x3917, "", &chans)).unwrap().name, "G-Wolves VUK", "VUK untouched");
        assert_eq!(find(&test_device(0x33e4, 0x3908, "", &chans)).unwrap().name, "G-Wolves VUK (cable)");
        let fam = |p| crate::cable::family_of(0x33e4, p, "", Some("tabled")).unwrap();
        assert_eq!((fam(0x2717).key, fam(0x2717).cable), ("family:G-Wolves HTX Mini".to_string(), None));
        assert_eq!((fam(0x2708).key, fam(0x2708).cable), ("family:G-Wolves HTX Mini".to_string(), Some(true)));
        for i in ["33e4:2717", "33e4:2708"] {
            assert!(crate::unconfirmed::IDS.contains(&i), "{i}");
        }
    }

    // test/check-1219 'G-Wolves Fenrir Pro 33e4:3617 (#546): getBatPer feature 0, 00 00 02 02 00 83, reply A1 .. .. 02 .. 83 chg level'
    #[test]
    fn g_wolves_new_protocol_reads_get_bat_per() {
        let dev = test_device(0x33e4, 0x3617, "", &[(0xffff, 1), (0xffa0, 1)]);
        let e = crate::drivers::table::find(&dev).unwrap();
        assert_eq!(e.name, "G-Wolves Fenrir Pro");
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let s = &e.steps[0];
        assert_eq!((s.via, s.report_id, s.length, s.wait_ms, s.tries), (Via::Feature, 0x00, 65, Some(100), Some(4)));
        let r = req(s);
        assert_eq!(r.len(), 65);
        assert_eq!(r[..7], [0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83]);
        let parse = |f: &[u8]| (s.parse)(f, 0x3617, &Partial::default());
        // node-hid on Windows: report id byte first
        let mut with_byte = vec![0x00, 0xa1, 0x00, 0x02, 0x02, 0x00, 0x83, 0x00, 67];
        with_byte.resize(65, 0);
        assert_eq!(parse(&with_byte), Some(Part::new(67, false)));
        assert_eq!(parse(&[0xa1, 0x00, 0x02, 0x02, 0x00, 0x83, 0x01, 40]), Some(Part::new(40, true)));
        assert_eq!(parse(&[0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83, 0, 0]), None, "our own request echoed back");
        assert_eq!(parse(&[0x00, 0xa1, 0x00, 0x02, 0x02, 0x00, 0x83, 0x00, 0]), None, "level 0");
        for (pid, wired) in [(0x3608, true), (0x6817, false), (0x6808, true), (0x5617, false), (0x5608, true), (0x3817, false), (0x3808, true)] {
            let x = crate::drivers::table::find(&test_device(0x33e4, pid, "", &[(0xffff, 1)])).unwrap();
            assert!(x.name.starts_with("G-Wolves"), "{pid:04x}");
            assert_eq!(x.wired, wired, "{pid:04x}");
            assert_eq!(req(&x.steps[0])[..7], r[..7]);
            let id = format!("33e4:{pid:04x}");
            assert!(crate::unconfirmed::IDS.contains(&id.as_str()), "{id}");
        }
        assert!(crate::unconfirmed::IDS.contains(&"33e4:3617"));
        let rx = crate::drivers::table::find(&test_device(0x33e4, 0x3817, "", &[(0xffff, 1)])).unwrap();
        let cable = crate::drivers::table::find(&test_device(0x33e4, 0x3808, "", &[(0xffff, 1)])).unwrap();
        assert_eq!((rx.family.as_deref(), cable.family.as_deref()), (Some("G-Wolves HTM Plus"), Some("G-Wolves HTM Plus")));
        assert_eq!(crate::drivers::table::find(&test_device(0x33e4, 0x3917, "", &[(0xffff, 1)])).unwrap().name, "G-Wolves VUK", "old protocol untouched");
    }

    fn frame(bytes: &[u8]) -> Vec<u8> {
        pad(bytes, 64)
    }

    #[test]
    fn every_entry_is_found_for_each_of_its_ids() {
        // In table.js no entry of this run is shadowed by an earlier one (checked with node over the
        // whole DEVICES), so every id finds its own entry, here and in the full table. The M690 PRO
        // is the one picked by its product string ("M690-PRO"); the M602-KS after it takes the rest.
        let all = entries();
        for (i, e) in all.iter().enumerate() {
            let product = if e.name == "Redragon M690 PRO" { "M690-PRO" } else { "" };
            assert_eq!(e.product.is_some(), !product.is_empty(), "{}", e.name);
            for &pid in &e.product_ids {
                let mine = find_in(&all, &test_device(e.vendor_id, pid, product, &[])).unwrap();
                assert!(std::ptr::eq(mine, e), "{} {pid:04x} found {}", e.name, mine.name);
                let global = super::super::find(&test_device(e.vendor_id, pid, product, &[])).unwrap();
                assert_eq!((global.name.as_str(), global.vendor_id), (e.name.as_str(), e.vendor_id), "entry {i}");
                assert_eq!(global.product_ids, e.product_ids);
            }
            // which entries fall back on a refusal is checked against table.js in the_table_is_the_electron_apps
            assert!(e.wake.is_none(), "{}", e.name);
            assert!(!e.steps.is_empty());
        }
    }

    // test/headsets-2026-11-27.test.js 'Jabra GN battery, Lenovo VoIP, Poly BT600 and JBL Quantum'
    #[test]
    fn poly_bt600_and_jbl_quantum() {
        let all = entries();
        let poly = &find(&all, 0x047f, 0x02ee).steps;
        assert_eq!(poly.len(), 4);
        let reply = frame(&[0x07, 0x01, 0x01, 0x10, 0x0c, 0x02, 0, 0, 0x03, 0x0a, 0x1a, 3, 5, 1]);
        assert_eq!(p(&poly[3], &reply), Some(Part::new(75, true)));
        // the attach replay: three setup frames, nothing read
        assert!(poly[..3].iter().all(|s| s.no_reply));
        assert_eq!((poly[0].wait_ms, poly[1].wait_ms, poly[2].wait_ms), (Some(100), Some(150), Some(150)));
        assert_eq!(req(&poly[0]), vec![0x06, 0x01]);
        assert_eq!(req(&poly[1]).len(), 64);
        assert_eq!(req(&poly[2])[5], 0x20);
        assert_eq!(&req(&poly[3])[..11], &[0x07, 0x01, 0x01, 0x10, 0x06, 0x20, 0x00, 0x00, 0x02, 0x0a, 0x1a]);
        // count 1 is too few steps; a level past the count is another answer
        let mut r = reply.clone();
        r[12] = 1;
        assert_eq!(p(&poly[3], &r), None);
        r[12] = 4;
        r[11] = 2;
        assert_eq!(p(&poly[3], &r), Some(Part::new(67, true)));
        r[11] = 9;
        assert_eq!(p(&poly[3], &r), None);
        assert_eq!(p(&poly[3], &reply[..13]), None);

        let quantum = &find(&all, 0x0ecb, 0x2069).steps;
        let (link68, level49) = (&quantum[0], &quantum[1]);
        assert_eq!(p(link68, &[0x68, 0]), Some(OFFLINE));
        assert_eq!(p(link68, &[0x68, 1]), Some(Part::empty()));
        assert_eq!(p(link68, &[0x49, 1]), None);
        assert_eq!(p(level49, &[0x49, 85]), Some(Part::level(85)));
        assert_eq!(p(level49, &[0x49, 0]), None);
        assert_eq!(p(level49, &[]), None);
        assert_eq!((link68.via, link68.report_id, link68.length, link68.wait_ms, link68.tries), (Via::Feature, 0x68, 2, Some(0), Some(1)));
        assert_eq!((level49.via, level49.report_id), (Via::Feature, 0x49));
        assert!(link68.request.build(&Partial::default()).is_none());
    }

    // test/scan-1129.test.js 'JBL Quantum 350 and 360X receivers are in the table'
    #[test]
    fn jbl_quantum_350_and_360x_are_in_the_table() {
        let all = entries();
        assert_eq!(find(&all, 0x0ecb, 0x206b).kind, "headset");
        let e = find(&all, 0x0ecb, 0x20a5);
        let rule = &e.channel.as_ref().unwrap()[0];
        assert_eq!((rule.usage_page, rule.usage), (Some(0x0001), UsageRule::Absent));
    }

    // test/keyboards-2026-11-27.test.js 'Alienware, Red Square, Apex Pro and the Cherry request'
    #[test]
    fn apex_pro_wireless() {
        let all = entries();
        let steps = &find(&all, 0x1038, 0x1644).steps;
        assert_eq!(p(&steps[0], &[0xbc, 0x00]), Some(OFFLINE));
        assert_eq!(p(&steps[0], &[0xbc, 0x01]), Some(Part::empty()));
        assert_eq!(p(&steps[1], &[0xd2, 0x14]), Some(Part::new(95, false)));
        assert_eq!(p(&steps[1], &[0x92, 0x14]), None);
        let cable = find(&all, 0x1038, 0x1646);
        assert_eq!(p(&cable.steps[0], &[0x92, 0x80 | 0x15]), Some(Part::new(100, true)));
        assert!(cable.wired);
        assert_eq!(req(&cable.steps[0]).len(), 65);
        // test/cable.test.js: the dongle and the cable are one family
        assert_eq!(cable.family, find(&all, 0x1038, 0x1624).family);
        // Apex Pro TKL Wireless (2023), issue #523: cable 1632 asks 92, dongle 1630 asks BC then D2
        // (upgrade-electron 4222692)
        let tkl2023 = find(&all, 0x1038, 0x1632);
        assert!(tkl2023.wired);
        assert_eq!(req(&tkl2023.steps[0])[..2], [0x00, 0x92]);
        assert_eq!(p(&tkl2023.steps[0], &[0x92, 0x15]), Some(Part::new(100, false)));
        // #523's scan saw only memory-like frames on FFC0 (report 33 = 21 00 54 00 ..): never taken as a level
        assert_eq!(p(&tkl2023.steps[0], &[0x21, 0x00, 0x54, 0x00, 0x58, 0x3e]), None);
        assert_eq!(find(&all, 0x1038, 0x1630).steps.iter().map(|s| req(s)[1]).collect::<Vec<_>>(), [0xbc, 0xd2]);
        assert_eq!(tkl2023.family, find(&all, 0x1038, 0x1630).family, "test/cable.test.js");
        assert!(["1038:1630", "1038:1632"].iter().all(|id| crate::unconfirmed::IDS.contains(id)));
    }

    // test/webdrivers-2026-11-27.test.js 'ATK Hechi and Waizowl; kysona leaves the Waizowl receivers alone'
    #[test]
    fn atk_hechi_and_waizowl() {
        let all = entries();
        let steps = &find(&all, 0x373b, 0x1196).steps;
        assert_eq!(p(&steps[0], &frame(&[0x0b, 0x14, 0, 0, 0])), Some(OFFLINE));
        assert_eq!(p(&steps[0], &frame(&[0x0b, 0x14, 0, 0, 1])), Some(Part::empty()));
        let mut reply = frame(&[0x0b, 0x13]);
        reply[17] = 1;
        reply[18] = 88;
        assert_eq!(p(&steps[1], &reply), Some(Part::new(88, true)));
        reply[18] = 200;
        assert_eq!(p(&steps[1], &reply), Some(Part::new(100, true)));
        let w = &find(&all, 0x373b, 0x1283).steps[0];
        assert_eq!(&req(w)[..4], &[0x02, 0x0e, 0x81, 0x01]);
        // ATK's hub sends and reads it as feature report 2, never as an output report.
        assert_eq!(w.via, Via::Feature);
        assert_eq!((w.report_id, w.length, w.wait_ms, w.tries), (2, 64, Some(20), Some(5)));
        assert_eq!(p(w, &frame(&[0x02, 0x0e, 0x81, 0x01, 3, 77, 0])), Some(Part::new(77, false)));
        assert_eq!(p(w, &frame(&[0x02, 0x0e, 0x00, 0x01, 3, 77, 1])), Some(Part::new(77, true)));
        assert_eq!(p(w, &frame(&[0x02, 0x0e, 0x81, 0x01, 3, 77, 2])), Some(OFFLINE));
    }

    // test/webdrivers-2026-11-27.test.js 'MCHOSE 0x4D, VGN ldMs and king, Pulsar Fusion2'
    #[test]
    fn mchose_vgn_and_pulsar_fusion2() {
        let all = entries();
        let m = &find(&all, 0x3837, 0x101d).steps[0];
        let r = req(m);
        assert_eq!(&r[..9], &[0x4d, 0x01, 0x01, 0x00, 0x00, 0x09, 0x00, 0x00, 0x08]);
        assert_eq!(r[2] ^ r[3] ^ r[4] ^ r[5] ^ r[6] ^ r[7], 0x08);
        let mut mr = frame(&[0x4d, 0x01, 0x01, 0x10, 0x00, 0x09]);
        mr[8] = 0x37;
        mr[19] = 1;
        mr[20] = 64;
        assert_eq!(p(m, &mr), Some(Part::new(64, true)));
        mr[20] = 0;
        assert_eq!(p(m, &mr), None); // M HUB retries a 0 before calling the mouse off
        mr[20] = 64;
        mr[8] = 0xff;
        assert_eq!(p(m, &mr), None);

        assert_eq!(p(&find(&all, 0x391d, 0x1a18).steps[0], &pad(&[0xa0, 0x02, 0x25, 91], 33)), Some(Part::level(91)));
        assert_eq!(req(&find(&all, 0x391d, 0x1a18).steps[0]).len(), 33);
        let mut king = frame(&[0x20]);
        king[8] = 0x08;
        king[17] = 55;
        assert_eq!(p(&find(&all, 0x9981, 0x7002).steps[0], &king), Some(Part::level(55)));
        assert_eq!(p(&find(&all, 0x372e, 0x10ac).steps[0], &king), Some(Part::level(55)));

        let steps = &find(&all, 0x3710, 0x5403).steps;
        let (level, charge) = (&steps[0], &steps[1]);
        let lr = req(level);
        assert_eq!(lr.len(), 65);
        assert_eq!(&lr[1..5], &[0x00, 0x08, 0x81, 0x01]);
        assert_eq!(&lr[63..], &[0x8a, 0x00]);
        assert_eq!(&req(charge)[63..], &[0x8c, 0x00]);
        let mut ready = vec![0u8; 65];
        ready[1] = 0x01;
        ready[2] = 0x08;
        ready[3] = 0x81;
        ready[7] = 88;
        assert_eq!(p(level, &ready), Some(Part::level(88)));
        ready[7] = 0xff;
        assert_eq!(p(level, &ready), Some(OFFLINE));
        let mut busy = ready.clone();
        busy[1] = 0x02;
        assert_eq!(p(level, &busy), None);
        let mut no_mouse = ready.clone();
        no_mouse[1] = 0x05; // status 05, the request echoed: no mouse on the dongle
        assert_eq!(p(level, &no_mouse), Some(OFFLINE));
        let mut ch = vec![0u8; 65];
        ch[1] = 0x01;
        ch[2] = 0x08;
        ch[3] = 0x83;
        ch[7] = 1;
        assert_eq!(p(charge, &ch), Some(Part::charging(true)));
        let rule = &find(&all, 0x3710, 0x5403).channel.as_ref().unwrap()[0];
        assert_eq!((rule.usage_page, rule.interface), (None, Some(3)));
    }

    // test/mice-2026-11-27.test.js 'Zebronics 3554:fc0a reads its feature report 6, not the VXE frame'
    #[test]
    fn zebronics_reads_feature_report_6() {
        let all = entries();
        let s = &find(&all, 0x3554, 0xfc0a).steps[0];
        assert_eq!(p(s, &[0x06, 0x00, 0x02, 0x00, 0x11, 73, 0x14, 0x80]), Some(Part::level(73)));
        assert_eq!((s.via, s.report_id, s.length, s.wait_ms, s.tries), (Via::Feature, 0x06, 8, Some(0), Some(2)));
        assert!(s.request.build(&Partial::default()).is_none());
    }

    // test/mice-2026-11-27.test.js 'the Rival 650 on its cable is its own wired entry'
    #[test]
    fn rival_650_cable_is_its_own_wired_entry() {
        let all = entries();
        let cable = find(&all, 0x1038, 0x172b);
        assert!(cable.wired);
        assert_eq!(p(&cable.steps[0], &[60, 0, 1]), Some(Part::new(60, true)));
        assert_eq!(p(&cable.steps[0], &[0, 0, 0]), None);
        let wireless = find(&all, 0x1038, 0x1726);
        assert!(!wireless.wired);
        assert_eq!(p(&wireless.steps[0], &[0, 0, 0]), Some(OFFLINE));
    }

    // test/mice-2026-11-27.test.js 'Darmoshark N5 receiver and cable: the Nordic frame sums to 0xA1'
    #[test]
    fn darmoshark_n5_cable_frame_sums_to_a1() {
        let all = entries();
        let cable = &find(&all, 0x1915, 0x073c).steps[0];
        let r = req(cable);
        assert_eq!(r.len(), 65);
        assert_eq!(r[1..].iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0xa1);
        let mut reply = vec![0u8; 64];
        reply[0] = 0x01;
        reply[3] = 0x01;
        reply[6] = 63;
        reply[63] = 0xa1u8.wrapping_sub(reply[..63].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        assert_eq!(p(cable, &reply), Some(Part::new(63, false)));
    }

    // test/mice-2026-11-27.test.js 'SteelSeries Aerox 3 Gen 2, Rival 650 and Rival Pro'
    #[test]
    fn aerox3_gen2_rival_650_and_rival_pro() {
        let all = entries();
        assert_eq!(p(&find(&all, 0x1038, 0x1890).steps[0], &[0xd2, 0x00, 0x61, 0x00]), Some(Part::new(97, false)));
        assert_eq!(p(&find(&all, 0x1038, 0x1892).steps[0], &[0x92, 0x01, 0x64, 0x00]), Some(Part::new(100, true)));
        assert_eq!(p(&find(&all, 0x1038, 0x1890).steps[0], &[0xd2, 0x00, 0xff, 0x00]), None);
        assert_eq!(p(&find(&all, 0x1038, 0x1726).steps[0], &[55, 0, 1]), Some(Part::new(55, true)));
        assert_eq!(p(&find(&all, 0x1038, 0x1880).steps[0], &[0x92, 0x00, 77, 0, 60]), Some(Part::level(77)));
        assert_eq!(req(&find(&all, 0x1038, 0x1880).steps[0]), vec![0x00, 0x92]);
    }

    // test/mice-2026-11-27.test.js 'ASUS ROG and TUF mice: 12 07 by interface, report 3 for the
    // SPEEDNOVA receiver'
    #[test]
    fn asus_rog_and_tuf_mice() {
        let all = entries();
        let chakram = find(&all, 0x0b05, 0x1a1a);
        assert_eq!(&req(&chakram.steps[0])[..3], &[0x00, 0x12, 0x07]);
        assert_eq!(p(&chakram.steps[0], &frame(&[0x12, 0x07, 0, 0, 64, 0, 0, 0, 0, 1])), Some(Part::new(64, true)));
        assert!(find(&all, 0x0b05, 0x1a18).wired);
        assert_eq!(req(&find(&all, 0x0b05, 0x1b63).steps[0]).len(), 64);
        let receiver = &find(&all, 0x0b05, 0x1ad0).steps[0];
        let reply = frame(&[0x03, 0x12, 0x07, 0x00, 0x00, 0x35, 0x02, 0x14, 0xfd, 0x0e, 0x00]);
        assert_eq!(p(receiver, &reply), Some(Part::new(53, false)));
        // test/protocols.test.js 'ASUS ROG mice, MSI VERSA 300, ...' on a mouse of this run
        assert_eq!(p(&chakram.steps[0], &frame(&[0xff, 0xaa])), Some(OFFLINE));
        assert_eq!(p(&chakram.steps[0], &frame(&[0x12, 0x07])), Some(OFFLINE));
        let md200 = find(&all, 0x0b05, 0x1a24).channel.as_ref().unwrap();
        assert_eq!((md200[0].usage_page, md200[0].interface, md200[1].usage_page, md200[1].interface), (Some(0xff01), Some(2), None, Some(2)));
        assert_eq!(find(&all, 0x0b05, 0x1c69).family.as_deref(), Some("ASUS ROG Harpe II Ace"));
        assert_eq!(find(&all, 0x0b05, 0x1b67).family.as_deref(), Some("ASUS ROG OMNI receiver"));
        assert_eq!(find(&all, 0x0b05, 0x1a70).family, None);
    }

    // test/check-1219 'Finalmouse UltralightX dongle 361d:0100 (#571): ask all on report 4, battery from 26 or 05 on report 5'
    #[test]
    fn finalmouse_ultralightx_asks_all_and_reads_26_or_05() {
        let dev = test_device(0x361d, 0x0100, "", &[(0x0001, 2), (0xff00, 1)]);
        let e = crate::drivers::table::find(&dev).unwrap();
        assert_eq!(e.name, "Finalmouse UltralightX");
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let s = &e.steps[0];
        assert_eq!((req(s), s.timeout_ms), (vec![0x04, 0x02, 0xe0, 0x00], Some(3000)));
        assert_eq!(req(&e.fallback_steps.as_ref().unwrap()[0]), [0x04, 0x02, 0x85, 0x00]);
        let parse = |f: &[u8], r: &Partial| (s.parse)(&frame(f), 0x0100, r);
        let none = Partial::default();
        assert_eq!(parse(&[0x05, 0x03, 0x0d, 0x01, 0xea], &none), None, "the owner's scan: signal strength, not battery");
        let noted = parse(&[0x05, 0x03, 0x25, 0x01, 0x01], &none).unwrap();
        let Part::Fields(f) = &noted else { panic!("{noted:?}") };
        assert!(f.keep_listening, "25 is noted, the step keeps listening");
        let mut reading = Partial::default();
        reading.merge(f);
        assert_eq!(parse(&[0x05, 0x05, 0x26, 0x03, 60, 0x10, 0x0f], &reading), Some(Part::new(60, true)));
        assert_eq!(parse(&[0x05, 0x04, 0x05, 0x02, 0x28, 0x0f], &none), Some(Fields::level(50).with_voltage(3880).into()));
        assert_eq!(parse(&[0x05, 0x05, 0x26, 0x03, 0xff, 0x8c, 0x10], &none), Some(Fields::level(83).with_voltage(4236).into()));
        assert_eq!(parse(&[0x05, 0x04, 0x05, 0x02, 0xff, 0xff], &none), None, "no reading");
        assert_eq!(parse(&[0x05, 0x03, 0x24, 0x01, 0x00], &none), Some(OFFLINE));
        assert!(crate::unconfirmed::IDS.contains(&"361d:0100"));
    }

    // test/check-1219 'Fractal Design Scape dongle 36bc:0001 (#566): 02 F1 21 battery at data[14], link at data[18], charging at data[22]'
    #[test]
    fn fractal_design_scape_asks_the_headset_through_the_dongle() {
        let dev = test_device(0x36bc, 0x0001, "", &[(0x000c, 1), (0xff13, 1), (0x000b, 5), (0xff00, 1)]);
        let e = crate::drivers::table::find(&dev).unwrap();
        assert_eq!((e.name.as_str(), e.kind), ("Fractal Design Scape", "headset"));
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        assert_eq!(e.steps.len(), 1, "the dongle's own 11 21 link byte flaps, so it is not asked");
        let s = &e.steps[0];
        assert_eq!(req(s), [0x02, 0xf1, 0x21]);
        let mut f = vec![0u8; 64];
        f[..3].copy_from_slice(&[0x02, 0xf1, 0x21]);
        assert_eq!(p(s, &f), Some(OFFLINE), "not linked");
        (f[15], f[19]) = (100, 1);
        assert_eq!(p(s, &f), Some(Part::new(100, false)));
        assert_eq!(p(s, &f[..20]), Some(Part::level(100)), "no charging byte");
        f[23] = 1;
        assert_eq!(p(s, &f), Some(Part::new(100, true)));
        f[15] = 0xff;
        assert_eq!(p(s, &f), None);
        f[3] = 1;
        assert_eq!(p(s, &f), None, "status not OK");
        assert!(crate::unconfirmed::IDS.contains(&"36bc:0001"));
    }

    // test/check-1219 'ROG Raikiri II 0b05:1c92 (#565): B0 12 04 on FF03/0001, level 5, charging 10, B0 FF AA off'
    #[test]
    fn asus_rog_raikiri_ii_asks_b0_12_04() {
        let all = entries();
        let e = find(&all, 0x0b05, 0x1c92);
        assert_eq!((e.name.as_str(), e.kind), ("ASUS ROG Raikiri II", "controller"));
        let ch = e.channel.as_ref().unwrap();
        assert_eq!((ch.len(), ch[0].usage_page, ch[0].usage), (1, Some(0xff03), UsageRule::Is(0x01)));
        let r = req(&e.steps[0]);
        assert_eq!((r.len(), &r[..3]), (64, &[0xb0, 0x12, 0x04][..]));
        assert_eq!(p(&e.steps[0], &frame(&[0xb0, 0x12, 0x04, 0, 0, 0x60, 0, 0, 0, 0, 0])), Some(Part::new(96, false)));
        assert_eq!(p(&e.steps[0], &frame(&[0xb0, 0x12, 0x04, 0, 0, 40, 0, 0, 0, 0, 1])), Some(Part::new(40, true)));
        assert_eq!(p(&e.steps[0], &frame(&[0xb0, 0xff, 0xaa])), Some(OFFLINE));
        assert_eq!(p(&e.steps[0], &frame(&[0xb0, 0x12, 0x04, 0, 0, 0])), None);
        assert!(crate::unconfirmed::IDS.contains(&"0b05:1c92"));
    }

    // test/mice-2026-11-27.test.js 'HyperX Haste 2 and Dart, MSI VERSA PRO, NZXT Lift Elite, Cooler Master'
    #[test]
    fn hyperx_msi_nzxt_cooler_master() {
        let all = entries();
        let steps = &find(&all, 0x03f0, 0x0f98).steps;
        assert_eq!(p(&steps[0], &frame(&[0x53, 0x01, 0])), Some(OFFLINE));
        assert_eq!(p(&steps[1], &frame(&[0x51, 0x02, 80, 0])), Some(Part::new(80, false)));
        assert_eq!(p(&find(&all, 0x0951, 0x16e1).steps[0], &frame(&[0x51, 0x00, 0x00, 0x03, 45, 1])), Some(Part::new(45, true)));
        assert_eq!(
            p(&find(&all, 0x0db0, 0x1fc6).steps[0], &frame(&[0, 0, 0, 0, 0, 0, 0x05, 0, 88, 0x02])),
            Some(Part::new(88, false))
        );
        let mut nzxt = vec![0u8; 28];
        nzxt[0] = 0x4e;
        nzxt[1] = 0x02;
        nzxt[2] = 0x97;
        nzxt[17] = 72;
        nzxt[22] = 1;
        let lift = &find(&all, 0x1e71, 0x2101).steps[0];
        assert_eq!(p(lift, &nzxt), Some(Part::new(72, true)));
        // the level is 16-bit: a high byte makes it out of range, not a wrapped percent
        nzxt[18] = 1;
        assert_eq!(p(lift, &nzxt), None);
        assert_eq!(p(lift, &nzxt[..26]), None);
        assert_eq!(
            p(&find(&all, 0x2516, 0x01b7).steps[0], &frame(&[0x47, 0x81, 0x50, 0, 0, 0, 0, 0, 0, 0, 66, 0])),
            Some(Part::new(66, false))
        );
    }

    // test/mice-2026-11-27.test.js 'VAXEE, CROCIRIS, DARKRIM, Ninjutso, Delux and Redragon M690 PRO'
    #[test]
    fn vaxee_crociris_darkrim_ninjutso_delux_m690() {
        let all = entries();
        let vaxee = &find(&all, 0x3057, 0x1001).steps;
        assert_eq!(&req(&vaxee[0])[..5], &[0x0e, 0xa5, 0x0b, 0x01, 0x01]);
        assert_eq!(p(&vaxee[0], &frame(&[0x0e, 0xa5, 0x0b, 0, 0, 17])), Some(Part::level(85)));
        assert_eq!(p(&vaxee[0], &frame(&[0x0e, 0xa5, 0x0b, 0, 0, 21])), None);
        assert_eq!(p(&vaxee[1], &frame(&[0x0e, 0xa5, 0x10, 0, 0, 1])), Some(Part::charging(true)));
        let cro = &find(&all, 0x36f9, 0xaa20).steps[0];
        assert_eq!(p(cro, &frame(&[0x55, 0x12, 6, 0, 0, 97, 0, 0x01])), Some(Part::new(97, false)));
        assert_eq!(p(cro, &frame(&[0x55, 0x12, 6, 0, 0, 97, 0, 0x00])), Some(OFFLINE));
        assert_eq!(p(cro, &frame(&[0x55, 0x12, 6, 0, 0, 0, 0, 0x01])), Some(OFFLINE));
        assert_eq!(p(cro, &frame(&[0x55, 0x12, 6, 0, 0, 101, 0, 0x01])), None);
        assert_eq!(
            p(&find(&all, 0x3654, 0x6901).steps[0], &frame(&[0xfe, 0x03, 0x10, 0x00, 0x02, 0, 0, 0x03, 0, 0x01, 0x01, 0x80 | 60])),
            Some(Part::new(60, true))
        );
        let (nin_online, nin) = (&find(&all, 0x093a, 0xeb02).steps[0], &find(&all, 0x093a, 0xeb02).steps[1]);
        assert_eq!(p(nin_online, &[0x06, 0x13, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Some(OFFLINE));
        assert_eq!(p(nin_online, &[0x06, 0x13, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]), Some(Part::empty()));
        assert_eq!(p(nin, &[0x06, 0x12, 0, 0, 0, 0, 0, 0, 90, 0, 0, 0, 0, 0, 0, 0]), Some(Part::level(90)));
        let delux = &find(&all, 0x248a, 0x5b2f).steps[0];
        let (a, b) = (req(delux), req(delux));
        assert_ne!(a[4], b[4]);
        assert_eq!((a.len(), &a[..4]), (33, &[0x0c, 0x01, 0x20, 0x00][..]));
        assert_eq!((delux.via, delux.report_id, delux.length, delux.wait_ms, delux.tries), (Via::Feature, 0x0c, 33, Some(50), Some(4)));
        let mut d_reply = vec![0u8; 33];
        d_reply[0] = 0x0c;
        d_reply[2] = 0x20;
        d_reply[18] = 70;
        d_reply[19] = 1;
        assert_eq!(p(delux, &d_reply), Some(Part::new(70, true)));
        // test/states-1223.test.js 'Delux M800: the 100 % it says on the charger does not replace the
        // level' (the remembered level is one for the app, so only this test reads it)
        let at = |level: u8, state: u8| {
            let mut f = d_reply.clone();
            (f[18], f[19]) = (level, state);
            f
        };
        assert_eq!(p(delux, &at(53, 0)), Some(Part::new(53, false)));
        assert_eq!(p(delux, &at(100, 1)), Some(Part::new(53, true)));
        assert_eq!(p(delux, &at(100, 2)), Some(Part::new(100, false)));
        d_reply[2] = 0x21; // fuyue521 PollDeluxM800 checks the 0x20 echo
        assert_eq!(p(delux, &d_reply), None);
        let m690 = &find_named(&all, 0x258a, 0x002f, "M690-PRO").steps;
        assert_eq!(p(&m690[0], &[0x05, 0x80, 0x00, 0, 0, 0, 0, 0]), Some(OFFLINE));
        assert_eq!(p(&m690[0], &[0x05, 0x80, 0x01, 0, 0, 0, 0, 0]), Some(Part::empty()));
        assert_eq!(p(&m690[1], &[0x05, 0x90, 0x11, 58, 0, 0, 0, 0]), Some(Part::new(58, false)));
        assert_eq!(req(&m690[0]), pad(&[0x05, 0x80], 8));
        assert_eq!((m690[1].via, m690[1].report_id, m690[1].length, m690[1].wait_ms, m690[1].tries), (Via::Feature, 0x05, 8, Some(30), Some(3)));
    }

    // test/protocols.test.js 'SteelSeries wireless mice decode the level and charge flag' and
    // 'switched-off devices read as off instead of a made-up level'
    #[test]
    fn steelseries_wireless_mice() {
        let all = entries();
        let aerox = find(&all, 0x1038, 0x1838);
        assert_eq!(req(&aerox.steps[0]), vec![0x00, 0xd2]);
        assert_eq!(p(&aerox.steps[0], &[0xd2, 15]), Some(Part::new(70, false)));
        assert_eq!(p(&aerox.steps[0], &[0xd2, 0x80 | 21]), Some(Part::new(100, true)));
        assert_eq!(p(&find(&all, 0x1038, 0x1830).steps[0], &[54, 0, 1]), Some(Part::new(54, true)));
        assert_eq!(p(&aerox.steps[0], &[0xd2, 0]), Some(OFFLINE)); // rivalcfg: level -5
        assert_eq!(p(&aerox.steps[0], &[0xd2, 0x7f]), Some(OFFLINE));
        assert_eq!(p(&find(&all, 0x1038, 0x1830).steps[0], &[0xff, 0, 0]), Some(OFFLINE));
        let cable = find(&all, 0x1038, 0x183a);
        assert!(cable.wired);
        assert_eq!(req(&cable.steps[0]), vec![0x00, 0x92]);
        assert_eq!(p(&cable.steps[0], &[0x92, 0x80 | 21]), Some(Part::Fields(Fields::new(100, true))));
    }

    // test/check-1205.test.js 'Redragon M602-KS on 258a:002f: only 05 90, as Redragon's own M602-KS
    // software asks; the M690 PRO keeps its link check (issue #271)'
    #[test]
    fn redragon_m602_ks_asks_only_05_90_and_the_m690_pro_keeps_its_link_check() {
        let channels = [(0xff00, 1), (1, 2)];
        let device = |product: &str| {
            let mut d = test_device(0x258a, 0x002f, product, &channels);
            d.channels[0].interface = 1;
            d.channels[1].interface = 0;
            d
        };
        let m602 = crate::drivers::table::find(&device("2.4G Wireless Mouse")).unwrap();
        assert_eq!(m602.name, "Redragon M602-KS");
        assert_eq!(m602.steps.len(), 1);
        let status = &m602.steps[0];
        assert_eq!(req(status), [0x05, 0x90, 0, 0, 0, 0, 0, 0]);
        assert_eq!((status.via, status.report_id, status.length, status.wait_ms, status.tries), (Via::Feature, 0x05, 8, Some(30), Some(3)));
        assert_eq!(p(status, &[0x05, 0x90, 0x11, 60, 0, 0, 0, 0]), Some(Part::new(60, false)));
        assert_eq!(p(status, &[0x05, 0x90, 0x10, 60, 0, 0, 0, 0]), Some(Part::new(60, true)), "10 = its USB cable is in");
        assert_eq!(p(status, &[0x05, 0x90, 0x10, 100, 0, 0, 0, 0]), Some(Part::new(100, false)));
        assert_eq!(p(status, &[0x05, 0x90, 0x12, 60, 0, 0, 0, 0]), None);
        assert_eq!(crate::drivers::table::find(&device("M690-PRO")).unwrap().name, "Redragon M690 PRO");
    }

    // A frame that stops right before the level: JS reads undefined there, every comparison with it
    // is false, so the parse accepts `{ capacity: undefined }` (adds nothing; tabled.js then says
    // "waiting for device to report") instead of waiting for another frame.
    #[test]
    fn a_frame_cut_before_the_level_is_accepted_empty_as_in_js() {
        let all = entries();
        for pid in [0x2069, 0x206b] {
            let level49 = &find(&all, 0x0ecb, pid).steps[1];
            assert_eq!(p(level49, &[0x49]), Some(Part::empty()));
            assert_eq!(p(level49, &[0x49, 0]), None);
            assert_eq!(p(level49, &[0x49, 101]), None);
            assert_eq!(p(level49, &[0x48]), None);
        }
        let status = &find_named(&all, 0x258a, 0x002f, "M690-PRO").steps[1];
        assert_eq!(p(status, &[0x05, 0x90, 0x11]), Some(Part::charging(false)));
        assert_eq!(p(status, &[0x05, 0x90]), None);
        assert_eq!(p(status, &[0x05, 0x90, 0x11, 0]), None);
        assert_eq!(p(status, &[0x05, 0x90, 0x11, 100]), Some(Part::new(100, false)));
        let link = &find_named(&all, 0x258a, 0x002f, "M690-PRO").steps[0];
        assert_eq!(p(link, &[0x05, 0x80]), Some(OFFLINE));
        assert_eq!(p(link, &[0x05]), None);
    }

    // test/protocols.test.js 'no product id is claimed twice in the device table' and 'every table
    // entry has a request to send and a parser', on this run.
    #[test]
    fn no_id_twice_and_every_step_sends_or_reads_a_feature() {
        let all = entries();
        let mut seen = std::collections::HashSet::new();
        for e in &all {
            assert!(!e.kind.is_empty(), "{}", e.name);
            // Keyed with the product pattern, as protocols.test.js does: entries that share an id
            // are told apart by the product string.
            let product = e.product.as_ref().map_or("", |re| re.as_str());
            for &pid in &e.product_ids {
                assert!(seen.insert((e.vendor_id, pid, product)), "{} {pid:04x}", e.name);
            }
            for s in &e.steps {
                let sends = s.request.build(&Partial::default()).is_some_and(|r| !r.is_empty());
                assert!(sends || s.via == Via::Feature, "{}", e.name);
            }
        }
    }

    #[test]
    fn short_and_empty_frames_never_panic() {
        let all = entries();
        let reading = Partial::default();
        for e in &all {
            for s in &e.steps {
                for n in 0..70 {
                    let _ = (s.parse)(&vec![0u8; n], e.product_ids[0], &reading);
                    let _ = (s.parse)(&vec![0xffu8; n], e.product_ids[0], &reading);
                }
            }
        }
    }

    // test/check-1212.test.js 'Keychron Link mouse bridge (#72), Link-KM (#342) and the PMO 2.4G receiver
    // (#342)' (upgrade-electron b3f42d5)
    #[test]
    fn keychron_link_mouse_bridge_link_km_and_the_pmo_receiver() {
        let find = |v, pid| crate::drivers::table::find(&test_device(v, pid, "", &[])).unwrap();
        let link = &find(0x3434, 0xd030).steps[0];
        assert_eq!((link.via, link.report_id, link.length, link.wait_ms, link.tries), (Via::Feature, 0x51, 1001, Some(200), Some(4)));
        assert_eq!(find(0x3434, 0xd030).steps[1].length, 21, "the short read as the second try");
        assert_eq!(req(link), pad(&[0x51, 0x06], 21));
        let mut f = vec![0u8; 21];
        f[0] = 0x51;
        f[1] = 0x06;
        f[11] = 63;
        f[12] = 1;
        assert_eq!(p(link, &f), Some(Part::new(63, true)));
        f[12] = 0;
        assert_eq!(p(link, &f), Some(Part::new(63, false)));
        f[11] = 0;
        assert_eq!(p(link, &f), None);
        assert_eq!(find(0x3434, 0xd030).kind, "mouse");
        assert_eq!(find(0x362d, 0xd107).name, "Keychron Link-KM");
        assert_eq!(find(0x362d, 0xd108).name, "Keychron Link-KM");
        let pmo = find(0x36b0, 0x3002);
        let mut r = vec![0u8; 32];
        r[0] = 0xaa;
        r[1] = 0x30;
        r[7] = 0x55;
        r[8] = 36;
        r[9] = 1;
        assert_eq!(p(&pmo.steps[1], &r), Some(Part::new(36, true)));
        // the KRUX Drox has the same steps
        let krux = find(0x3299, 0x2736);
        assert_eq!(krux.steps.len(), pmo.steps.len());
        for (a, b) in krux.steps.iter().zip(&pmo.steps) {
            assert_eq!((req(a), a.no_reply, a.wait_ms), (req(b), b.no_reply, b.wait_ms));
        }
        assert_eq!(p(&krux.steps[1], &r), Some(Part::new(36, true)));
    }

    // test/research-1210.test.js 'Ninjutso receivers: report 6 on 0xFF01, 0xFF00 or 0xFF02, online check
    // first (#379)'
    #[test]
    fn ninjutso_receivers_report_6_on_ff01_ff00_or_ff02_online_check_first() {
        let channels = [(0xff01, 1), (0x0001, 6), (0xff02, 1), (0x0001, 2), (0x000c, 1), (0x0001, 0x80), (0xff00, 1)];
        let dev = test_device(0x093a, 0xeb02, "Sora V3", &channels);
        let entry = crate::drivers::table::find(&dev).unwrap();
        let pages: Vec<u16> = crate::drivers::tabled::channels_for(&dev, entry.channel.as_deref()).iter().map(|c| c.usage_page).collect();
        assert_eq!(pages, [0xff01, 0xff00, 0xff02]);
        assert_eq!(req(&entry.steps[0])[1], 0x13);
        assert_eq!(p(&entry.steps[2], &[0x06, 0x11, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]), Some(Part::charging(true)));
        assert_eq!(p(&entry.steps[2], &[0x06, 0x11, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Some(Part::charging(false)));
        let cable = crate::drivers::table::find(&test_device(0x093a, 0xe010, "Sora V3", &channels)).unwrap();
        assert_eq!(req(&cable.steps[0])[1], 0x12); // the cable: no online check
        assert_eq!(cable.steps.len(), 2);
        let eb03 = crate::drivers::table::find(&test_device(0x093a, 0xeb03, "", &channels)).unwrap();
        assert_eq!((eb03.name.as_str(), req(&eb03.steps[0])[1]), ("Ninjutso Sora V3", 0x13));
    }

    // test/research-1210.test.js 'BASIKE / RK receiver 258a:0150 is read by compx (#89); KRUX Drox AA
    // frames (#332)' (the KRUX half; compx's is in compx.rs)
    #[test]
    fn krux_drox_aa_frames() {
        let krux = crate::drivers::table::find(&test_device(0x3299, 0x2736, "", &[])).unwrap();
        assert_eq!((krux.name.as_str(), krux.kind), ("KRUX Drox (dongle)", "keyboard"));
        let (start, power, stop) = (&krux.steps[0], &krux.steps[1], &krux.steps[2]);
        assert_eq!(req(start), pad(&[0x00, 0xaa, 0x10, 0, 0, 0], 33));
        assert_eq!(req(power)[..6], [0x00, 0xaa, 0x30, 0x00, 0x00, 0x18]);
        assert_eq!(req(power).len(), 33);
        let reply = |cmd: u8, status: u8, level: u8| [0xaa, cmd, 0, 0, 0x18, 0, 0, status, level, 0];
        assert_eq!(p(start, &reply(0x10, 0x55, 0)), Some(Part::empty()));
        assert_eq!(p(start, &reply(0x10, 0x0f, 0)), None);
        assert_eq!(p(power, &reply(0x30, 0x55, 78)), Some(Part::new(78, false)));
        assert_eq!(p(power, &reply(0x30, 0x55, 150)), Some(Part::new(100, false)));
        assert_eq!(p(power, &reply(0x30, 0x55, 0)), None);
        assert_eq!(p(power, &reply(0x30, 0x0f, 78)), None);
        assert_eq!(p(power, &reply(0x30, 0x55, 78)[..8]), None); // too short
        assert!(stop.no_reply);
        assert_eq!((stop.wait_ms, req(stop)[..3].to_vec()), (Some(30), vec![0x00, 0xaa, 0x11]));
        let channel = &krux.channel.as_ref().unwrap()[0];
        assert_eq!((channel.usage_page, channel.usage), (Some(0xff60), UsageRule::Is(0x61)));
    }

    // test/check-1209.test.js 'Ninjutso TEN 093a:eb01 (#445): feature 6, 06 12 level / 06 11 charging,
    // value at byte 8'
    #[test]
    fn ninjutso_ten_reads_feature_6_like_the_sora_v3() {
        let channels = [(0x000c, 1), (0x0001, 0x80), (0xff00, 1), (0xff01, 1), (0xff02, 1), (0x0001, 2), (0x0001, 6)];
        let dev = test_device(0x093a, 0xeb01, "Ninjutso Ten Air", &channels);
        let entry = crate::drivers::table::find(&dev).unwrap();
        assert_eq!((entry.name.as_str(), entry.kind), ("Ninjutso TEN", "mouse"));
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let (online, level, charge) = (&entry.steps[0], &entry.steps[1], &entry.steps[2]);
        assert_eq!(entry.steps.len(), 3);
        assert_eq!(req(online)[..5], [0x06, 0x13, 0x00, 0x00, 0x01]);
        assert_eq!(req(level)[..5], [0x06, 0x12, 0x00, 0x00, 0x01]);
        assert_eq!((level.via, level.report_id, level.length), (Via::Feature, 0x06, 16));
        let r = |cmd: u8, v: u8| [0x06, cmd, 0, 0, 1, 0, 0, 0, v, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(p(level, &r(0x12, 15)), Some(Part::level(15))); // owner: 15 %
        assert_eq!(p(level, &[0u8; 16]), None); // the scan's all-zero report 6
        assert_eq!(p(charge, &r(0x11, 1)), Some(Part::charging(true)));
        assert!(crate::unconfirmed::IDS.contains(&"093a:eb01"));
    }

    // test/check-1209.test.js 'ATK YOGO 75 PRO dongle 373b:11ff: AA 10 then AA 30, level at byte 8 (ATK
    // HUB, #444)'
    #[test]
    fn atk_yogo_75_pro_dongle_asks_aa_10_then_aa_30() {
        let dev = test_device(0x373b, 0x11ff, "", &[(0xff60, 0x61)]);
        let yogo = crate::drivers::table::find(&dev).unwrap();
        assert_eq!((yogo.name.as_str(), yogo.kind), ("ATK YOGO 75 PRO (dongle)", "keyboard"));
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let rules = yogo.channel.as_ref().unwrap();
        assert_eq!((rules.len(), rules[0].usage_page, rules[0].usage), (1, Some(0xff60), UsageRule::Is(0x61)));
        assert_eq!(req(&yogo.steps[0])[..8], [0x00, 0xaa, 0x10, 0, 0, 0, 0x01, 0x00]);
        assert_eq!(req(&yogo.steps[0]).len(), 33);
        assert_eq!(req(&yogo.steps[1])[..8], [0x00, 0xaa, 0x30, 0, 0, 0, 0x02, 0x00]);
        assert_eq!(req(&yogo.steps[1]).len(), 33);
        let fallback = yogo.fallback_steps.as_ref().unwrap();
        assert_eq!((req(&fallback[0]), req(&fallback[1])), (pad(&req(&yogo.steps[0]), 65), pad(&req(&yogo.steps[1]), 65)));
        assert!(!yogo.fallback_on_refusal);
        let reply = |code: u8, b2: u8, level: u8, state: u8| {
            let mut f = vec![0u8; 32];
            f[0] = 0xaa;
            f[1] = 0x30;
            f[2] = b2;
            f[5] = code;
            f[8] = level;
            f[9] = state;
            f
        };
        assert_eq!(p(&yogo.steps[0], &reply(0x01, 0, 0, 0)), Some(Part::empty()));
        assert_eq!(p(&yogo.steps[0], &reply(0x01, 0xff, 0, 0)), Some(OFFLINE));
        assert_eq!(p(&yogo.steps[1], &reply(0x02, 0, 51, 1)), Some(Part::new(51, false)));
        assert_eq!(p(&yogo.steps[1], &reply(0x02, 0, 80, 2)), Some(Part::new(80, true)));
        assert_eq!(p(&yogo.steps[1], &reply(0x02, 0xff, 0, 0)), Some(OFFLINE));
        assert_eq!(p(&yogo.steps[1], &reply(0x01, 0, 51, 1)), None); // the start's reply is not the level
        // edges: level 0 off unless charging, above 100 capped, short or a non-zero byte 6 is no reply
        assert_eq!(p(&yogo.steps[1], &reply(0x02, 0, 0, 1)), Some(OFFLINE));
        assert_eq!(p(&yogo.steps[1], &reply(0x02, 0, 0, 2)), Some(Part::charging(true)));
        assert_eq!(p(&yogo.steps[1], &reply(0x02, 0, 120, 1)), Some(Part::new(100, false)));
        assert_eq!(p(&yogo.steps[1], &reply(0x02, 0, 51, 1)[..9]), None);
        let mut b6 = reply(0x02, 0, 51, 1);
        b6[6] = 1;
        assert_eq!(p(&yogo.steps[1], &b6), None);
        assert!(crate::unconfirmed::IDS.contains(&"373b:11ff"));
    }

    // test/check-1209.test.js 'DAREU 2.4G receiver 260d:0042: TG battery read on feature report 0
    // (dr.dareu.com, #434)'
    #[test]
    fn akko_2_4g_receiver_fd_mode_check_then_fb_level() {
        // test/research-1210.test.js 'Akko 2.4G receiver 25a7:2420: FD mode check, then FB level (#456)'
        let d = test_device(0x25a7, 0x2420, "2.4G Wireless Keyboard", &[(1, 6)]);
        let akko = crate::drivers::table::find(&d).expect("Akko entry");
        assert_eq!((akko.name.as_str(), akko.kind), ("Akko 2.4G receiver", "keyboard"));
        assert_eq!(crate::drivers::detect(&d).map(|x| x.id()), Some("tabled"));
        let (mode, level) = (&akko.steps[0], &akko.steps[1]);
        for (step, code) in [(mode, 0xfd), (level, 0xfb)] {
            assert_eq!((req(step).len(), req(step)[0], req(step)[1]), (65, 0x00, code));
            assert!(req(step)[2..].iter().all(|&b| b == 0));
            assert_eq!((step.via, step.report_id, step.length, step.wait_ms, step.tries), (Via::Feature, 0x00, 65, Some(20), Some(4)));
        }
        let framed = |bytes: &[u8]| {
            let mut f = vec![0x00];
            f.extend(pad(bytes, 64));
            f
        };
        let p = Partial::default();
        assert_eq!((mode.parse)(&framed(&[0xaa, 0x55]), 0x2420, &p), Some(Part::empty()));
        assert_eq!((mode.parse)(&framed(&[0x00, 0x00]), 0x2420, &p), None);
        assert_eq!((mode.parse)(&[0xaa, 0x55], 0x2420, &p), Some(Part::empty()), "no report id in front");
        assert_eq!((mode.parse)(&[0x00, 0xaa], 0x2420, &p), None, "too short");
        assert_eq!((level.parse)(&framed(&[0x01, 57, 0x00, 0x01]), 0x2420, &p), Some(Part::new(57, false)));
        assert_eq!((level.parse)(&[0x01, 57, 0x00, 0x01], 0x2420, &p), Some(Part::new(57, false)));
        assert_eq!((level.parse)(&framed(&[0x01, 57, 0x01]), 0x2420, &p), Some(OFFLINE));
        assert_eq!((level.parse)(&framed(&[0x00, 57, 0x00]), 0x2420, &p), Some(OFFLINE), "the receiver only keeps the last level");
        assert_eq!((level.parse)(&framed(&[0x00, 0, 0x00]), 0x2420, &p), None);
        assert_eq!((level.parse)(&framed(&[0x01, 0, 0x00]), 0x2420, &p), None, "0 is no level");
        assert_eq!((level.parse)(&framed(&[0x01, 101, 0x00]), 0x2420, &p), None);
        assert_eq!((level.parse)(&framed(&[0x01, 100, 0x00]), 0x2420, &p), Some(Part::new(100, false)));
        assert_eq!((level.parse)(&[0x00, 0x01, 57], 0x2420, &p), None, "too short after the report id");
    }

    #[test]
    fn dareu_tg_receiver_reads_feature_report_0() {
        let dev = test_device(0x260d, 0x0042, "", &[(0x000c, 0x01)]);
        let dareu = crate::drivers::table::find(&dev).unwrap();
        assert_eq!((dareu.name.as_str(), dareu.kind), ("DAREU 2.4G receiver (TG)", "keyboard"));
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let step = &dareu.steps[0];
        assert_eq!((step.via, step.report_id, step.length, step.wait_ms, step.tries), (Via::Feature, 0x00, 65, Some(50), Some(6)));
        assert_eq!(req(step)[..5], [0x00, 0x10, 0x04, 0x07, 0x80]); // ALL IN ONE 1.5.8.26 sends 04
        assert_eq!(req(step).len(), 65);
        let reply = |status: u8, level: u8| {
            let mut f = vec![0u8; 65];
            f[1] = 0x12;
            f[2] = 3;
            f[3] = 7;
            f[4] = 0x80;
            f[7] = status;
            f[8] = level;
            f
        };
        assert_eq!(p(step, &reply(0, 87)), Some(Part::new(87, false)));
        assert_eq!(p(step, &reply(1, 60)), Some(Part::new(60, true)));
        assert_eq!(p(step, &reply(0, 0)), Some(OFFLINE));
        let mut bad = reply(0, 87);
        bad[1] = 0x11;
        assert_eq!(p(step, &bad), None);
        // edges: status 2 charges too, level 0 while charging has no level, above 100 is dropped
        // (285a9fa: ALL IN ONE drops it; it was capped), and a reply without its report id (first
        // byte's low nibble 2) is read as it is
        assert_eq!(p(step, &reply(2, 50)), Some(Part::new(50, true)));
        assert_eq!(p(step, &reply(1, 0)), Some(Part::charging(true)));
        assert_eq!(p(step, &reply(0, 150)), None);
        assert_eq!(p(step, &reply(0, 87)[1..]), Some(Part::new(87, false)));
        assert_eq!(p(step, &reply(0, 87)[1..8]), None, "short");
        assert!(crate::unconfirmed::IDS.contains(&"260d:0042"));
    }

    // test/check-1212.test.js 'DAREU TG receivers 0037 and 1131 (report id 0A), echo and range checks (#434)'
    #[test]
    fn dareu_tg_receivers_0037_and_1131_report_id_0a_echo_and_range_checks() {
        let find = |pid| crate::drivers::table::find(&test_device(0x260d, pid, "", &[])).unwrap();
        assert_eq!(find(0x0037).name, "DAREU 2.4G receiver (TG)");
        let mouse = find(0x1131);
        assert_eq!((mouse.name.as_str(), mouse.kind), ("DAREU 2.4G mouse receiver (TG)", "mouse"));
        let m = &mouse.steps[0];
        assert_eq!(req(m)[..5], [0x0a, 0x10, 0x04, 0x07, 0x80]);
        assert_eq!((m.via, m.report_id, m.length, m.wait_ms, m.tries), (Via::Feature, 0x0a, 65, Some(50), Some(6)));
        let reply = |id: u8, status: u8, level: u8, max: u8| {
            let mut f = vec![0u8; 65];
            f[0] = id;
            f[1] = 0x12;
            f[2] = 4;
            f[3] = 7;
            f[4] = 0x80;
            f[7] = status;
            f[8] = level;
            f[9] = max;
            f
        };
        assert_eq!(p(m, &reply(0x0a, 2, 55, 100)), Some(Part::new(55, true)));
        assert_eq!(p(m, &reply(0x0a, 0, 55, 100)[..64]), Some(Part::new(55, false)), "64 bytes, id 0A first");
        assert_eq!(p(m, &reply(0x0a, 0, 120, 100)), None);
        assert_eq!(p(m, &reply(0x0a, 0, 55, 200)), None);
        let mut no_echo = reply(0x0a, 0, 55, 100);
        no_echo[3] = 0x08;
        assert_eq!(p(m, &no_echo), None);
        for id in ["260d:0037", "260d:1131"] {
            assert!(crate::unconfirmed::IDS.contains(&id), "{id}");
        }
    }
    // test/check-1212.test.js 'EVGA X20: Unleash RGB DeviceBatteryInfoGet 83 on feature report 0, status A1 (#518)'
    #[test]
    fn evga_x20_device_battery_info_get_83_on_feature_report_0_status_a1() {
        let all = entries();
        let step = &find(&all, 0x3842, 0x2402).steps[0];
        assert_eq!((step.via, step.report_id, step.length, step.wait_ms, step.tries), (Via::Feature, 0x00, 65, Some(20), Some(10)));
        let r = req(step);
        assert_eq!(r.len(), 65);
        assert_eq!(r[..8], [0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83, 0x00]);
        let fr = |st: u8, chg: u8, lvl: u8| pad(&[0x00, st, 0x00, 0x02, 0x02, 0x00, 0x83, chg, lvl], 65);
        assert_eq!(p(step, &fr(0xa1, 0, 77)), Some(Part::new(77, false)));
        assert_eq!(p(step, &fr(0xa1, 1, 50)), Some(Part::new(50, true)));
        assert_eq!(p(step, &fr(0xa0, 0, 0)), None); // busy: read again
        assert_eq!(p(step, &fr(0xa1, 0, 0)), None); // EVGA shows "?"
        assert_eq!(p(step, &fr(0xa4, 0, 0)), Some(OFFLINE));
        let cable = find(&all, 0x3842, 0x2420);
        assert!(cable.wired);
        assert_eq!(req(&cable.steps[0])[3], 0x00);
        let d = test_device(0x3842, 0x2402, "", &[(0xffa0, 1), (0xffff, 0), (0xffff, 1)]);
        assert_eq!(crate::drivers::detect(&d).map(|x| x.id()), Some("tabled"));
        for id in ["3842:2402", "3842:2420"] {
            assert!(crate::unconfirmed::IDS.contains(&id), "{id}");
        }
    }
}
