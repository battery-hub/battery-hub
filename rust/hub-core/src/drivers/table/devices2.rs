//! table.js `DEVICES`, the entries that start on lines 777-1091 (upgrade-electron branch): from the
//! ASUS ROG Falchion to the MCHOSE K87 V3, in table.js order (`find` takes the first match).

use super::helpers::*;
use super::devices3::keychron_mouse;
use super::table_more::level_only;
use super::{re, Entry, Fields, Part, Partial, Request, Rule, Step, Via};

/// AULA's 20 01 request as the same maker's drivers build it (AULA F108 Pro, AJAZZ AK820 Pro):
/// output report 0, 20 01 and zeros, the sum of the bytes (0x21) at byte 32, 33 bytes written.
/// JS literal `[0,32,1,0,...,0,33]`.
fn aula_20_01() -> Vec<u8> {
    let mut r = vec![0u8; 33];
    r[1] = 0x20;
    r[2] = 0x01;
    r[32] = 0x21;
    r
}

/// MSI's battery query 0F 20: byte 14 of the reply, bit 7 charging, the rest the percent.
fn msi_0f20() -> Step {
    Step::new(pad(&[0x00, 0x0f, 0x20], 65), |f, _, _| {
        if f.len() < 15 || f[0] != 0x0f || f[1] != 0x20 || (f[14] & 0x7f) > 100 {
            return None;
        }
        if f[14] == 0 {
            return Some(OFFLINE); // level 0 and not charging: asleep or off
        }
        Some(Part::new(f[14] & 0x7f, f[14] & 0x80 != 0))
    })
}

/// The 20 01 00 <level> answer, a level above 100 counted as 100 (AULA F108 Pro).
fn aula_20_01_capped(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    (f.len() >= 4 && f[0] == 0x20 && f[1] == 0x01 && f[2] == 0x00 && f[3] >= 1).then(|| Part::level(f[3].min(100)))
}

/// table.js `aj179Battery`: the AJ179 V2 receiver 249A:5C2F reply: 10 .. byte 12 bit 0 = charging,
/// byte 13 = percent.
fn aj179_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    (f.len() >= 15 && f[0] == 0x10 && (1..=100).contains(&f[13])).then(|| Part::new(f[13], f[12] & 1 == 1))
}

/// GameSir Super Nova's device-info answer: 06 <len> 0A 01 .., byte 13 the percent (capped at 100),
/// FF while charging (no level then), 0 no level.
fn gamesir_super_nova(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 15 || f[0] != 0x06 || f[2] != 0x0a || f[3] != 0x01 {
        None
    } else if f[13] == 0xff {
        Some(Part::charging(true))
    } else if f[13] >= 1 {
        Some(Part::new(f[13].min(100), false))
    } else {
        None
    }
}

/// The AK820 Pro's 20 01 00 <level> answer: level 0 is what its dongle gives (also to AJAZZ's own
/// app), said as it is; above 100 counts as 100.
fn ak820_pro_level(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 4 || f[0] != 0x20 || f[1] != 0x01 || f[2] != 0x00 {
        return None;
    }
    if f[3] == 0 {
        return Some(Part::fail("keyboard gives no battery level over its 2.4 GHz dongle"));
    }
    Some(Part::level(f[3].min(100)))
}

/// Jackrabbit firmware's RAW81 v2 framing (jdlien/ak820-pro, raw81; as the #307 owner's tested reader
/// builds it): C6 <session> <sequence hi lo> <CRC-16/CCITT-FALSE of the rest, hi lo> <mask> <25 bytes of
/// the command after its 07, each XOR mask>. The dongle treats 5A 5B 5C 61 as window bytes, so none of
/// them may appear in the packet or in the 81 + packet byte sum. (upgrade-electron 20f20af)
const RAW81_WINDOW: [u8; 4] = [0x5a, 0x5b, 0x5c, 0x61];

fn crc16_ccitt(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xffff;
    for &b in bytes {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

fn raw81_packet(session: u8, sequence: u16, command: &[u8]) -> Vec<u8> {
    let mut body = command[1..].to_vec();
    body.resize(25, 0);
    let mut mask = 0u8;
    while RAW81_WINDOW.contains(&mask) || body.iter().any(|b| RAW81_WINDOW.contains(&(b ^ mask))) {
        mask += 1;
    }
    let [seq_hi, seq_lo] = sequence.to_be_bytes();
    let header = [0xc6, session, seq_hi, seq_lo];
    let mut tail = vec![mask];
    tail.extend(body.iter().map(|b| b ^ mask));
    let crc = crc16_ccitt(&[&header[..], &tail[..]].concat());
    let mut packet = header.to_vec();
    packet.extend(crc.to_be_bytes());
    packet.extend(tail);
    packet
}

/// A random-enough number for the RAW81 session and sequence (JS `Math.random`): std's randomly
/// seeded hasher over a counter.
fn raw81_random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    h.finish()
}

/// HC_CONN 07 13 02 in a RAW81 packet with a fresh session and sequence that keep clear of the
/// window bytes; `None` if none was found (the step is skipped).
fn raw81_request() -> Option<Vec<u8>> {
    let clean = |bytes: &[u8]| !bytes.iter().any(|b| RAW81_WINDOW.contains(b));
    for _ in 0..4096 {
        let r = raw81_random();
        let session = 1 + (r % 255) as u8;
        let sequence = (r >> 16) as u16;
        let [hi, lo] = sequence.to_be_bytes();
        if session == 0x81 || !clean(&[session, hi, lo]) {
            continue;
        }
        let packet = raw81_packet(session, sequence, &[0x07, 0x13, 0x02]);
        let sum = packet.iter().fold(0x81u32, |a, &b| a + u32::from(b)) as u8;
        if clean(&packet) && !RAW81_WINDOW.contains(&sum) {
            return Some(packet);
        }
    }
    None
}

/// The Jackrabbit answer 07 13 02 ..: byte 6 bit 3 set = no battery, 24-25 the level in permille (LE),
/// 26-27 mV, 30 the state (2 charging, 3 full, 4 USB), byte 5 the radio module's raw percent.
fn raw81_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 31 || f[0] != 0x07 || f[1] != 0x13 || f[2] != 0x02 || f[6] & 0x08 != 0 {
        return None;
    }
    let permille = u16::from_le_bytes([f[24], f[25]]);
    let capacity = if permille <= 1000 {
        ((permille + 5) / 10) as u8
    } else if f[5] <= 100 {
        f[5]
    } else {
        return None;
    };
    let mv = u16::from_le_bytes([f[26], f[27]]);
    let fields = Fields::new(capacity, f[30] == 2);
    Some(if mv > 0 && mv < 0xffff { fields.with_voltage(u32::from(mv)) } else { fields }.into())
}

/// VGN V4 / BY Tech getBatteryStatus: report 9, 64 bytes, 87 00 00 01 00 00, the last byte 255
/// minus the sum of the bytes before it (report id included) = 0x6E.
fn bytech_87_request() -> Vec<u8> {
    let mut r = pad(&[0x09, 0x87, 0x00, 0x00, 0x01, 0x00, 0x00], 64);
    let sum: u32 = r[..63].iter().map(|&b| u32::from(b)).sum();
    r[63] = (0xff - sum % 256) as u8;
    r
}

/// The answer (after an optional report id 9): 87 00 .. 01 00, a length 2-56, the level 1-100 and a
/// flags byte whose high nibble set means charging.
fn bytech_87_level(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let o = usize::from(f.first() == Some(&0x09));
    if f.len() < o + 8 || f[o] != 0x87 || f[o + 1] != 0 || f[o + 3] != 0x01 || f[o + 4] != 0 {
        return None;
    }
    if !(2..=56).contains(&f[o + 5]) || !(1..=100).contains(&f[o + 6]) {
        return None;
    }
    Some(Part::new(f[o + 6], f[o + 7] & 0xf0 != 0))
}

/// table.js `BYTECH_KEYBOARD`: the battery question of BY Tech's keyboard SDK in its plain form (see the VGN
/// V98Pro V4 entry).
pub(super) fn bytech_keyboard() -> Step {
    Step::new(bytech_87_request(), bytech_87_level)
}

/// table.js `NUPHY_STEPS`: GetBase (the current mode), then GetFunc for that mode's battery byte.
fn nuphy_steps() -> Vec<Step> {
    vec![
        Step::new(vec![0x00, 0x55, 0x04, 0x00, 0x10, 0x10, 0x00, 0x00, 0x00], |f, p, _| {
            if nuphy_refused(f, 0x04, p) {
                Some(Part::fail(NUPHY_NO_LEVEL))
            } else if f.len() < 9 || f[0] != 0xaa || f[1] != 0x04 || f[5] != 0 || f[6] != 0 {
                None
            } else {
                let mode = f[8] ^ f[2];
                Some(Fields::default().with_scratch(NUPHY_MODE, i64::from(if mode <= 7 { mode } else { 0 })).into())
            }
        }),
        Step::dynamic(|r| nuphy_func_request(nuphy_offset(r)), |f, p, r| nuphy_battery(f, nuphy_offset(r), p)),
    ]
}

/// GET_DEVICE_INFO 55 10 reply, first packet (address 0): level info[17] (byte 25), charging
/// info[18] (byte 26) 1 or 2. AULA MINI60 HE and the SONiX 0c45:fefc receiver.
fn device_info_first(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    (f.len() > 26 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 0 && f[4] == 0 && (1..=100).contains(&f[25]))
        .then(|| Part::new(f[25], f[26] == 1 || f[26] == 2))
}

/// JS `SONIX_INFO_STEPS`: AJAZZ's GET_DEVICE_INFO on SONiX 2.4G receivers (ajazz.driveall.cn and its
/// sister driver sites): the first 24-byte packet holds the level at info[17] (byte 25) and charging
/// at info[18] (byte 26); the second packet is asked as AJAZZ's driver asks for it too, and nothing
/// in it is needed.
pub(super) fn sonix_info_steps() -> Vec<Step> {
    vec![
        Step::new(ajazz_info_request(0, false), device_info_first),
        Step::new(ajazz_info_request(24, true), |f, _, _| {
            (f.first() == Some(&0x55) && f.get(1) == Some(&0x10) && f.get(3) == Some(&24)).then(Part::empty)
        }),
    ]
}

/// JS `SONIX_LONG_STEPS`: the makers' sites ask in one 48-byte packet where the reports are 64 bytes long; Windows
/// refuses it on 32-byte ones, which take the two short packets. (upgrade-electron 91ad1cf)
fn sonix_long_steps() -> Vec<Step> {
    let long = Step::new(pad(&[0x00, 0xaa, 0x10, 0x30, 0, 0, 0, 0x01], 65), device_info_first).with_timeout(500).optional();
    let short = sonix_info_steps().into_iter().map(|step| {
        let bytes = step.request.build(&Partial::default()).unwrap_or_default();
        let request = move |reading: &Partial| reading.capacity.is_none().then(|| bytes.clone());
        Step { request: Request::Skippable(Box::new(request)), ..step }
    });
    std::iter::once(long).chain(short).collect()
}

/// table.js `era75`: AULA Era75 (hub.aulacn.com, doReadBattery): a fixed frame with its CRC; level at 8,
/// 9 = 1 or 2 charging.
fn era75(frame: [u8; 8]) -> Step {
    let request = pad(&[&[0x00], &frame[..]].concat(), 33);
    Step::new(request, move |f, _, _| {
        if f.len() < 10 || f[0] != frame[0] || f[1] != 0x16 || f[2] != 0 || f[5] < 1 {
            None
        } else {
            level_in(f[8], f[9] == 1 || f[9] == 2)
        }
    })
    .with_timeout(1000)
}

fn era75_entry(name: &str, vendor_id: u16, wired: bool) -> Entry {
    Entry {
        family: Some("AULA Era75".into()),
        wired,
        channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
        steps: vec![era75([0x51, 0x16, 0, 0, 0, 0, 0xb5, 0x38])],
        fallback_steps: Some(vec![era75([0x11, 0x16, 0, 0, 0, 0, 0xc2, 0x1b])]),
        ..Entry::new(name, "keyboard", vendor_id, &[0x0784])
    }
}

/// JS `f[0] === 0x00 && f[1] === 0x55 ? 1 : 0`: hidapi may keep the zero report id.
fn zero_id_offset(f: &[u8]) -> usize {
    usize::from(f.first() == Some(&0x00) && f.get(1) == Some(&0x55))
}

pub(super) fn entries() -> Vec<Entry> {
    vec![
        // The Falchion family puts the level at byte 10 (byte 5 is a 0-10 gauge there): Falchion 193c /
        // its dongle 193e, Falchion RX LP 1b04 (HaloBattery checked it on hardware).
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x00, 0x12, 0x01], 65), |f, _, _| asus_keyboard(f, 10))],
            ..Entry::new("ASUS ROG Falchion", "keyboard", 0x0b05, &[0x193c, 0x193e, 0x1b04])
        },
        // Lofree Flow Lite84 on its Compx receiver (HaloBattery lofree.py, from Lofree's own Control HUB;
        // #165 and #557 on hardware). The VXE frame with the keyboard flag 0x80 at byte 5, summing to
        // 0x55: 08 03 .. 80 .. CA asks if it is on (byte 6 = 1), 08 04 .. 80 .. C9 for the level (6) and
        // charging (7). Its receiver is 3554:fa0a, or Apple's 05ac:024f, both named
        // "2.4G Wireless Receiver".
        Entry {
            product: Some(re(r"(?i)^2\.4G Wireless Receiver$")),
            channel: Some(vec![Rule::page(0xff02).usage(0x02)]),
            steps: lofree_steps(),
            ..Entry::new("Lofree Flow Lite84", "keyboard", 0x3554, &[0xfa0a])
        },
        Entry {
            product: Some(re(r"(?i)^2\.4G Wireless Receiver$")),
            channel: Some(vec![Rule::page(0xff02).usage(0x02)]),
            steps: lofree_steps(),
            ..Entry::new("Lofree Flow Lite84", "keyboard", 0x05ac, &[0x024f])
        },
        // Alienware Pro Wireless Gaming Keyboard receiver (HaloBattery alienware.py, a USBPcap of
        // Alienware Command Center; on hardware: 92 %, charging followed the cable): feature report
        // 0E A1, answered as input 0E A1 <level> <state>, state 0x04 = charging. The channel also
        // pushes other 0E frames.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x00, 0x0e, 0xa1], 65), |f, _, _| {
                let o = usize::from(f.first() == Some(&0x00));
                if f.len() < o + 4 || f[o] != 0x0e || f[o + 1] != 0xa1 || f[o + 2] < 1 || f[o + 2] > 100 {
                    return None;
                }
                Some(Part::new(f[o + 2], f[o + 3] == 0x04))
            })
            .with_via(Via::FeatureInput)],
            ..Entry::new("Alienware Pro Wireless Keyboard", "keyboard", 0x413c, &[0x211d])
        },
        // Red Square Alumix TKL (HaloBattery redsquare.py, from conf.red-square.org; tested by its #460
        // reporter): report 7, settings READ (0x8B), the battery after sleep time and debounce. No
        // charging.
        Entry {
            product: Some(re(r"(?i)RSQ[ _]20055")),
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: vec![Step::new(pad(&[0x07, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33), |f, _, _| {
                if f.len() < 10 || f[0] != 0x07 || f[1] != 0x05 || f[2] != 0xa1 || f[6] != 0x8b || f[9] < 1 || f[9] > 100 {
                    None
                } else {
                    Some(Part::level(f[9]))
                }
            })],
            ..Entry::new("Red Square Alumix TKL", "keyboard", 0x342d, &[0xe411])
        },
        // GANSS GS3075T on a SONiX 0c45:fefe receiver (HaloBattery gs3075t.py, level and charge
        // measured by its #379 reporter): AA 10 18 after the zero report id; the reply 55 10 18 has
        // the level at byte 25 and 0x01 / 0x02 at 26 on the cable (full / charging). hidapi may keep
        // the zero, so both offsets.
        Entry {
            product: Some(re(r"(?i)GS3075T")),
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: vec![Step::new(pad(&[0x00, 0xaa, 0x10, 0x18], 33), |f, _, _| {
                let o = zero_id_offset(f);
                if f.len() < o + 27 || f[o] != 0x55 || f[o + 1] != 0x10 || f[o + 2] != 0x18 {
                    return None;
                }
                let level = f[o + 25];
                (1..=100).contains(&level).then(|| Part::new(level, f[o + 26] == 0x01 || f[o + 26] == 0x02))
            })],
            ..Entry::new("GANSS GS3075T", "keyboard", 0x0c45, &[0xfefe])
        },
        // ASUS ROG mice (see asus_mouse): the Gladius III AimPoint (issue #118) takes 12 07 unnumbered,
        // the ROG OMNI receiver (issues #86, #424) has its own driver, rog_omni.rs.
        Entry {
            channel: Some(vec![Rule::page(0xff01)]),
            steps: vec![Step::new(pad(&[0x00, 0x12, 0x07], 65), asus_mouse)],
            ..Entry::new("ASUS ROG Gladius III AimPoint", "mouse", 0x0b05, &[0x1a72])
        },
        // HUAWEI 星跃鼠标 GT 竞技版 CD28-S on its NearLink receiver 12d1:10db (issue #319), as HUAWEI
        // GoPlay 13.0.5.185 reads it (HidReadDevicePowerInfo; read 2026-12-10): output report 5 (4 off
        // the receiver) on 0xFFB3/1, 05 <sum lo hi of bytes 3-63> 1A 06; the answer repeats 1A at byte
        // 3, FF or FE at byte 7 is an error, AA at byte 3 means no data. Level at byte 8, state at byte
        // 9 (1 on power, 2 full). The ATK NearLink power info, framed Huawei's way. Not confirmed on
        // hardware.
        Entry {
            channel: Some(vec![Rule::page(0xffb3).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x05, 0x20, 0x00, 0x1a, 0x06], 64), |f, _, _| {
                if f.len() < 10 || f[0] != 0x05 || f[3] != 0x1a || f[7] == 0xff || f[7] == 0xfe {
                    return None;
                }
                Some(if f[8] == 0 { OFFLINE } else { Part::new(f[8].min(100), f[9] > 0) })
            })
            .with_timeout(2000)],
            ..Entry::new("HUAWEI CD28-S (NearLink receiver)", "mouse", 0x12d1, &[0x10db])
        },
        // MSI VERSA 300 Elite Wireless (issue #154): the battery query MSI's GM31 answers (0F 20) on
        // 0xFF0D/0x00B0. Reply 0F 20 ..., byte 14: bit 7 charging, the rest the percent. MSI Center's
        // 41 80 is never sent.
        Entry {
            channel: Some(vec![Rule::page(0xff0d).usage(0xb0)]),
            steps: vec![msi_0f20()],
            ..Entry::new("MSI VERSA 300 Elite Wireless", "mouse", 0x0db0, &[0x9e22])
        },
        // MSI Clutch GM31 Lightweight Wireless, receiver and cable: the same question on FF00 (krisgfx9 msi.cpp, on
        // hardware: 0F 20 00 00 23 05 7A 91 00 00 00 00 05 80 56 = 86 %, as MSI Center). Not confirmed here.
        // (this entry to the Gigabyte one: upgrade-electron 45c0635)
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![msi_0f20()],
            ..Entry::new("MSI Clutch GM31 Lightweight Wireless", "mouse", 0x0db0, &[0x0d3c, 0x0d3b])
        },
        // MSI FORGE GK600 TKL WIRELESS and FORGE TKL WIRELESS Frieren: the SONiX question 20 01 with its sum in the
        // last byte (krisgfx9 sonix.cpp, untested there too). No charging state.
        Entry {
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: vec![Step::new(aula_20_01(), |f, _, _| {
                if f.len() < 4 || f[..3] != [0x20, 0x01, 0x00] || f[3] > 100 {
                    return None;
                }
                Some(if f[3] == 0 { OFFLINE } else { Part::level(f[3]) })
            })],
            ..Entry::new("MSI FORGE GK600 TKL Wireless", "keyboard", 0x0db0, &[0x8a8f, 0x0ca0])
        },
        // Alienware AW620M, AW720M and AW610M: C0 0A on FF00/0001, each with its own offsets. AW620M (gokceonur/
        // aw620m-macos): C0 0A 09 00 00 46 .. 46 00 = 70 % at byte 10, 11 the charge state. AW720M (USER-TOURNE/
        // Tourne-Style): 5 and 4. AW610M (ferloom #1069, checked against AWCC): 10 and 6. All read on hardware there,
        // not confirmed here.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![alienware_mouse(|f| level_in(f[10], (1..=3).contains(&f[11])), true)],
            ..Entry::new("Alienware AW620M", "mouse", 0x413c, &[0x302d, 0x302e])
        },
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![alienware_mouse(|f| if f[2] < 4 { None } else { level_in(f[5], f[4] == 2) }, true)],
            ..Entry::new("Alienware AW720M", "mouse", 0x413c, &[0x3029])
        },
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![alienware_mouse(|f| level_in(f[10], f[6] == 1), false)],
            fallback_steps: Some(vec![alienware_mouse(|f| level_in(f[10], f[6] == 1), false)]), // "try again" while it wakes
            ..Entry::new("Alienware AW610M", "mouse", 0x0461, &[0x4ec0, 0x4e9d])
        },
        // Gigabyte AORUS M10 INFINITY and ICE, receivers and cables, as Gigabyte's own web app reads them (gimateweb.
        // gigabyte.com, read 2026-12-22): feature report 0 with command 30, answered 30 <percent> <1 = on battery>
        // <1 = full>. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff90), Rule::page(0xffa0)]),
            steps: vec![Step::feature(0x00, 65, |f, _, _| {
                let o = f.iter().take(2).position(|&b| b == 0x30)?; // with or without the id in front
                if f.len() < o + 4 {
                    return None;
                }
                level_in(f[o + 1], f[o + 2] != 1 && f[o + 3] != 1)
            })
            .with_request(pad(&[0x00, 0x30], 65))
            .with_wait(30)
            .with_tries(5)],
            ..Entry::new("Gigabyte AORUS M10", "mouse", 0x0414, &[0x7a68, 0x7a75, 0x7a67, 0x7a73])
        },
        // Waizowl OGM 8K receiver (issue #169): the Nordic framing of Darmoshark's N5, whose requests
        // sum to 0xA1; the frame the scan caught, 1f 00 81 01, does too. 41 00 81 01 asks for the base
        // info; the level is at byte 6, or at 11 when bytes 6-7 are 15 19.
        // 1915:0727 is the 1K receiver (Waizowl's own hub).
        // The JS request is the literal [0,65,0,129,1,0,...,0,222] (65 bytes), which is
        // nordicRequest(0x41, 222); the parse is nordicBattery's (both checked in the tests).
        Entry {
            channel: Some(vec![Rule::page(0xff0a).usage(0x01)]),
            steps: vec![Step::new(nordic_request(0x41, 222), nordic_battery)],
            ..Entry::new("Waizowl OGM 8K", "mouse", 0x1915, &[0x0728, 0x0727])
        },
        // The cable gives the level as 100 while the mouse charges, so only the charging is taken (as cable.rs
        // does).
        Entry {
            family: Some("Waizowl OGM 8K".into()),
            wired: true,
            channel: Some(vec![Rule::page(0xff0a).usage(0x01)]),
            steps: vec![Step::new(nordic_request(0x01, 0x1e), |f, p, r| match nordic_battery(f, p, r)? {
                Part::Fields(level) if level.capacity.is_some_and(|c| c < 100) => Some(level.into()),
                _ => Some(Part::charging(true)),
            })],
            ..Entry::new("Waizowl OGM (cable)", "mouse", 0x1915, &[0x0726, 0x07a0, 0x07a2, 0x072c, 0x07a1, 0x07a3])
        },
        // 1915:0723 is the Darmoshark N5 receiver, the same frames (HaloBattery #430, 63 %). 0725 is the
        // Darmoshark M5 Pro's "MOJI 8K NRF Dongle" (issue #483): Darmoshark's own web driver (darmoshark.cc,
        // read 2026-12-13) lists it and reads it with this same getPower frame (upgrade-electron 5b32f6e). 0734
        // is its 8K NRF receiver, in the same list.
        Entry {
            family: Some("Darmoshark".into()),
            channel: Some(vec![Rule::page(0xff0a).usage(0x01)]),
            steps: vec![Step::new(nordic_request(0x41, 0xde), nordic_battery)],
            ..Entry::new("Darmoshark receiver", "mouse", 0x1915, &[0x0723, 0x0725, 0x0734])
        },
        // Corsair Void Wireless v2 on its cable (1b1c:2a09, issue #106): wired Bragi devices answer as
        // the receiver target (OpenLinkHub, hs80rgbWU).
        Entry {
            family: Some("Corsair Void Wireless v2".into()),
            wired: true,
            // Framed for Windows like the receivers (issue #514, upgrade-electron 441463a).
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![bragi_step(&[], BRAGI_RECEIVER, 0x0f, bragi_battery)],
            ..Entry::new("Corsair Void Wireless v2 (cable)", "headset", 0x1b1c, &[0x2a09])
        },
        // The AULA F108 Pro's dongle uses Apple's vendor id (05ac:024f, issue #81), so it is matched on
        // its name. As AULA's own F108 Pro driver reads it (DeviceDriver.exe from
        // AULA_F108Pro_Driver_1.0.0.1, read 2026-12-01; its config: "2.4G TYPE-A" 05AC:024F MI_03,
        // "F108Pro Dongle"): on the command collection with 33-byte reports, at most every 15 s, 00 20 01
        // and zeros with the sum of the bytes at byte 32 (0x21), 33 bytes written; the answer must start
        // 20 01 00; byte 3 is the level (0 no reading, above 100 counts as 100). No charging state, and
        // no reading on the cable. HaloBattery (aula_f108.py) got 00 20 01 00 21 back when the keyboard
        // showed 33 %.
        Entry {
            product: Some(re(r"(?i)F108\s*Pro")),
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: vec![Step::new(aula_20_01(), aula_20_01_capped)],
            ..Entry::new("AULA F108 Pro (dongle)", "keyboard", 0x05ac, &[0x024f])
        },
        // AULA S75 Pro on its 2.4G dongle (05ac:024f, product "2.4G Dongle"; issue #81): AULA's S75Pro driver
        // (DeviceDriver.exe Beta 1.0.0.2, config 05AC:024F MI_03, battery cmd 0x20; decompiled by open-aula,
        // not read here) sends the same 20 01 as the F108 Pro; aula-s75-macos tested it on a real S75 Pro,
        // AulaToolkit and aula-s75-pro-linux agree: reply 20 01 00 <percent>, no charging flag. The owner's
        // scan: its FF60 collection answered the zero ping with zeros; 0f 01 fe 0e on FF59 is a fixed answer
        // (same on a HATOR Rockfall 3 at 50 %), not battery. Matched on the exact name: Keychron and MCHOSE
        // also use 05ac:024f. Confirmed by its owner (issue #81, upgrade-electron 4b74364).
        Entry {
            product: Some(re(r"(?i)^2\.4G Dongle$")),
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: vec![Step::new(aula_20_01(), aula_20_01_capped)],
            ..Entry::new("AULA S75 Pro (dongle)", "keyboard", 0x05ac, &[0x024f])
        },
        // GANSS GS3104T-PRO on its 2.4G dongle (05ac:024f, product "GS3104T-PRO 2.4G", issue #497),
        // matched on its name: the id is shared with AULA, AJAZZ, Lofree, Keychron and MCHOSE. GANSS's
        // own web driver (ganss.driveall.cn, read 2026-12-14) lists this exact name and reads
        // GET_DEVICE_INFO (AA 10 18) on the FF60 collection: level info[17] (byte 25 of the 55 10
        // reply), charging info[18]. vigil-watt captured the F108 Pro query on a real GS3104T-Pro
        // (00 20 01 .. 21 -> 20 01 00 61 .. = 97 %) and X-Battery reads it the same way, so that is
        // asked first and AA 10 when it gets no answer. The reporter's FF60 answered the scan's zero
        // ping with 55 00, the driveall reply header. Not confirmed on hardware yet. (upgrade-electron
        // 3463ae7)
        Entry {
            product: Some(re(r"(?i)GS3104T")),
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: vec![Step::new(aula_20_01(), |f, _, _| {
                (f.len() >= 4 && f[0] == 0x20 && f[1] == 0x01 && f[2] == 0x00 && (1..=100).contains(&f[3])).then(|| Part::level(f[3]))
            })],
            fallback_steps: Some(vec![Step::new(pad(&[0x00, 0xaa, 0x10, 0x18], 33), |f, _, _| {
                let o = zero_id_offset(f);
                if f.len() < o + 27 || f[o] != 0x55 || f[o + 1] != 0x10 || f[o + 3] != 0 || f[o + 4] != 0 {
                    return None;
                }
                let level = f[o + 25];
                (1..=100).contains(&level).then(|| Part::new(level, f[o + 26] == 0x01 || f[o + 26] == 0x02))
            })]),
            ..Entry::new("GANSS GS3104T-PRO (2.4G dongle)", "keyboard", 0x05ac, &[0x024f])
        },
        // AULA and EWEADN keyboards on their SONiX 2.4G receiver 0c45:fefe (the scans of issues #109 and
        // #160 were taken on the cable, 0c45:8006 / 800a), as AulaToolkit and vigil-watt read them
        // (checked on an X87): output report 0, 20 01 and a last byte that sums the 31 before it; reply
        // 20 01 00 <percent>. AULA's own web hub (aula.driveall.cn, re-checked 2026-12-01) reads the fefe
        // dongles it lists (its HE boards) with GET_DEVICE_INFO instead: AA 10 18 on this collection, the
        // level at byte 25 of the 55 10 reply; that is tried when 20 01 gets no answer (same parse as the
        // GANSS GS3075T entry). The F108 Pro V2, F87 Pro V2D and V2Z dongles have FF68/61 instead, asked only
        // with GET_DEVICE_INFO (hub.aulacn.com).
        Entry {
            family: Some("AULA keyboards (SONiX)".into()),
            channel: Some(vec![Rule::page(0xff60).usage(0x61), Rule::page(0xff68).usage(0x61)]),
            steps_on: vec![(0xff68, sonix_long_steps())],
            steps: vec![Step::new(aula_20_01(), |f, _, _| {
                (f.len() >= 4 && f[0] == 0x20 && f[1] == 0x01 && f[2] == 0x00 && (1..=100).contains(&f[3])).then(|| Part::level(f[3]))
            })],
            fallback_steps: Some(vec![Step::new(pad(&[0x00, 0xaa, 0x10, 0x18], 33), |f, _, _| {
                let o = zero_id_offset(f);
                if f.len() < o + 27 || f[o] != 0x55 || f[o + 1] != 0x10 || f[o + 3] != 0 || f[o + 4] != 0 {
                    return None;
                }
                let level = f[o + 25];
                (1..=100).contains(&level).then(|| Part::new(level, f[o + 26] == 0x01 || f[o + 26] == 0x02))
            })]),
            ..Entry::new("AULA, EWEADN keyboards (SONiX 2.4G receiver)", "keyboard", 0x0c45, &[0xfefe])
        },
        // AJAZZ AK820 Pro on its 2.4G dongle 0c45:fdfd (issues #307, #314). AJAZZ's own AK820 Pro driver
        // (DeviceDriver.exe, "AJAZZ AK820Pro" Beta 1.0.0.5, read 2026-12-01) opens
        // VID_0C45&PID_FDFD&MI_03 and, at most every 15 s, builds 00 20 01 in a 65-byte buffer; it uses
        // byte 3 of the answer as the level (0 no reading, above 100 counts as 100) and shows no charging
        // state. The routine that sends it (the same code as in AULA's F108 Pro driver, from the same
        // maker; checked in both) puts the sum of the bytes at byte 32, writes 33 bytes and takes only an
        // answer that starts 20 01 00, as Battery Hub 2.0.10 did. On interface 3, the FF60 collection
        // first. On the units seen so far the dongle answers 20 01 00 with level 0, also to AJAZZ's own
        // app (two owners' USB captures, Wireless-Device-Battery-Monitor #774 and #883), which then
        // shows a bars icon, as the keyboard's own screen does. 2.0.11 read byte 3 of the answer to the
        // app's other request (02, its handshake) as 4 bars from one capture at full battery; two
        // owners then saw 100 % while the keyboard showed 3 and 4 of its 5 bars (#314: Bluetooth said
        // 60 %; #334), so that byte is not the level and the bars were dropped. The card says the
        // dongle gives no level (#314, #333, #334) rather than that the keyboard doesn't answer.
        // An AK820 Pro running jdlien's Jackrabbit QMK firmware (github.com/jdlien/ak820-pro) does answer, over
        // the same dongle, a RAW81 v2 packet carrying HC_CONN 07 13 02; its owner tested this on real hardware
        // (#307: 51 %, 3888 mV). That is tried first, briefly; a stock keyboard doesn't answer it and gets the
        // stock request below, as before. (upgrade-electron 20f20af)
        Entry {
            channel: Some(vec![Rule::page(0xff60).interface(3), Rule::any().interface(3)]),
            steps: vec![Step {
                timeout_ms: Some(400),
                ..Step::skippable(
                    |_| {
                        raw81_request().map(|p| {
                            let mut r = vec![0x00];
                            r.extend(p);
                            r
                        })
                    },
                    raw81_battery,
                )
            }],
            fallback_steps: Some(vec![Step::new(aula_20_01(), ak820_pro_level)]),
            ..Entry::new("AJAZZ AK820 Pro (2.4G dongle)", "keyboard", 0x0c45, &[0xfdfd])
        },
        // VGN V98Pro V4 keyboards on their 2.4G dongles 391d:2a03 (8K), 2a04 (issue #331), TIMI 2a0a.
        // VGN HUB (drive.vgnlab.com.cn) lists them as "bykeyboard" on 0xFF60/0x61 and reads them with
        // its BY Tech SDK (vendor-bytech, obfuscated): getBatteryStatus, command 0x87, as MyFinder
        // decoded it from that SDK (myfinder-device-battery vgn_v4_keyboard.py; facts only): report 9,
        // 64 bytes, 87 00 00 01 00 00, the last byte 255 minus the sum of the bytes before it (report id
        // included); the answer echoes 87 00 .. 01 00, then a length, the level and a flags byte (high
        // nibble set = charging). The owner's scan showed report 9 on this collection with an FE frame,
        // the SDK's own notice. Asked directly here; some dongles may want the SDK's 8K framing (0x66
        // packets) instead. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff60).usage(0x61)]),
            steps: vec![bytech_keyboard()],
            ..Entry::new("VGN V98Pro V4 (2.4G dongle)", "keyboard", 0x391d, &[0x2a03, 0x2a04, 0x2a0a])
        },
        // AJAZZ AF82 on its 2.4G dongle (05ac:024f, product "2.4G", maker DaKai; issue #81): as AJAZZ's
        // own web driver reads it (ajazz.mkbms.cn, the AF82 page of a-jazz.com links it): it opens the
        // 0x00C0/1 collection (or 0xFF00/0x0E) and writes with the report id of that collection's first
        // output report. That id isn't in the owner's scan, so the ids are tried until Windows takes
        // one. Not confirmed on hardware.
        Entry {
            product: Some(re(r"(?i)^2\.4G$")),
            channel: Some(vec![Rule::page(0x00c0).usage(0x01), Rule::page(0xff00).usage(0x0e)]),
            steps: vec![Step::new(vec![0x00, 0x55, 0xaa, 0x80], ajazz_mkbms).with_report_ids((0..=10).collect())],
            ..Entry::new("AJAZZ AF82 (2.4G dongle)", "keyboard", 0x05ac, &[0x024f])
        },
        // AULA MINI60 HE on its cable (0c45:8032, issue #316; AJAZZ's driveall hub lists this id for
        // AULA): the same GET_DEVICE_INFO as the 0c45:fefc entry below, in one 48-byte packet on the
        // 64-byte reports of 0xFF68, as MyFinder reads the AK980 PRO on its cable (0c45:8039, same
        // collections; confirmed on hardware in its #966): level info[17] (byte 25), charging
        // info[18] == 1. Never the 0xFF67 collection (the lighting and firmware channel). A model
        // without a battery answers 0 and shows nothing. Not confirmed on hardware.
        Entry {
            product: Some(re(r"(?i)MINI\s*60\s*HE")),
            channel: Some(vec![Rule::page(0xff68)]),
            steps: vec![Step::new(pad(&[0x00, 0xaa, 0x10, 0x30, 0x00, 0x00, 0x00, 0x01, 0x00], 65), device_info_first)],
            ..Entry::new("AULA MINI60 HE", "keyboard", 0x0c45, &[0x8032])
        },
        // AJAZZ AK820 MAX, AULA F87 Pro V2C and other keyboards on the SONiX receiver 0c45:fefc (issue
        // #287), read as AJAZZ's own driver does (ajazz.driveall.cn, its GET_DEVICE_INFO in the
        // layout-classic bundle; it lists 0c45:fefc for the AK820 MAX): the 48-byte device info in two
        // 24-byte packets on the 33-byte reports of 0xFF80/0x0001, request
        // AA 10 18 <addr lo> <addr hi> 00 <last packet> 00, reply 55 10 <len> <addr lo> <addr hi> .. with
        // the info from byte 8: the level is info[17] (byte 25) and charging is info[18] == 1 (byte 26),
        // as its screens show them. The AK820 MAX's scan (#287) shows the protocol on that collection:
        // the dongle's 55 FC 04 "2.4G disconnected" notice. HaloBattery and
        // Wireless-Device-Battery-Monitor read the same byte but sent 00 for the length. Not yet
        // confirmed on hardware. AULA's hub opens the NOVA87, NOVA75 Pro, F75 V2, F87 Pro V2C and F108 Pro V2C
        // dongles on FF68/61 (never FF67) and the NOVA98's on FF80/71; fefd is AJAZZ's AK820 MAX on FF60/61
        // (AULA's and EWEADN's driveall lists).
        Entry {
            family: Some("AULA keyboards (SONiX)".into()),
            channel: Some(vec![
                Rule::page(0xff80).usage(0x01),
                Rule::page(0xff68).usage(0x61),
                Rule::page(0xff80).usage(0x71),
                Rule::page(0xff60).usage(0x61),
            ]),
            steps: sonix_info_steps(),
            ..Entry::new("AJAZZ AK820 MAX, AULA F87 Pro (SONiX 2.4G receiver)", "keyboard", 0x0c45, &[0xfefc, 0xfefd])
        },
        // Weikav NUT75, NUT65 V2 and MOX65 on the SONiX receiver 0c45:fef9 (issue #364): Weikav's own
        // web driver (weikav.driveall.cn, layout-classic bundle, read 2026-12-04) lists fef9 for these
        // three and reads them with the same GET_DEVICE_INFO (batteryLevel info[17], chargeStatus
        // info[18]). It opens any of the pages FF68, FF80, FF60, FF00, FF01, FF1B; #364's receiver has
        // FF60, where its scan caught the 55 FC 04 "2.4G disconnected" notice. Not confirmed on
        // hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff80).usage(0x01), Rule::page(0xff60)]),
            steps: sonix_info_steps(),
            ..Entry::new("Weikav NUT75, NUT65 V2, MOX65 (SONiX 2.4G receiver)", "keyboard", 0x0c45, &[0xfef9])
        },
        // The receiver 0c45:fefa (AJAZZ AK820 / AK980 / SK98, Epomaker EK65 and TH65, GANSS GS3108T, AULA
        // NOVA87, Langtu T87) in AJAZZ's, Epomaker's and GANSS's driveall drivers: the same read, on the first
        // of these pages. Not confirmed on hardware.
        Entry {
            family: Some("AULA keyboards (SONiX)".into()),
            channel: Some(vec![
                Rule::page(0xff68).usage(0x61),
                Rule::page(0xff80).usage(0x01),
                Rule::page(0xff60),
                Rule::page(0xff00),
                Rule::page(0xff01),
            ]),
            steps: sonix_long_steps(),
            ..Entry::new("AJAZZ, Epomaker, GANSS keyboards (SONiX 2.4G receiver)", "keyboard", 0x0c45, &[0xfefa])
        },
        // AULA's keyboards on their cable (hub.aulacn.com): F87 Pro V2, F108 Pro V2, F75 V2, F75 Master, NOVA75
        // Pro, NOVA87, NOVA98, F87S 8K, MG75, F75 HE. The hub always shows the cable as charging. Not confirmed
        // on hardware.
        Entry {
            family: Some("AULA keyboards (SONiX)".into()),
            wired: true,
            many_models: true,
            channel: Some(vec![Rule::page(0xff68).usage(0x61)]),
            steps: vec![Step::new(pad(&[0x00, 0xaa, 0x10, 0x30, 0x00, 0x00, 0x00, 0x01, 0x00], 65), |f, _, _| {
                if f.len() > 26 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 0 && f[4] == 0 {
                    level_in(f[25], f[25] < 100)
                } else {
                    None
                }
            })],
            ..Entry::new(
                "AULA keyboards (cable)",
                "keyboard",
                0x38a6,
                &[
                    0x2710, 0x2711, 0x2712, 0x2736, 0x2737, 0x2738, 0x2746, 0x2747, 0x2748, 0x271a, 0x2739, 0x273a, 0x2749, 0x273f, 0x2768,
                    0x2758, 0x275c, 0x275a, 0x275e, 0x273b, 0x275d, 0x2908, 0x276d, 0x2729, 0x2742,
                ],
            )
        },
        // AULA Era75 (see era75). Not confirmed on hardware.
        era75_entry("AULA Era75 (dongle)", 0x6d66, false),
        era75_entry("AULA Era75 (cable)", 0x6d67, true),
        // NuPhy keyboards as NuPhy IO reads them (its web app, drive.nuphy.io, re-checked 2026-12-01), on
        // the collection with no usage (unnumbered 64-byte reports): 55 <cmd> 00 <sum> <len> <off lo>
        // <off hi> 00, the sum the low byte of bytes 4-63; replies start AA <cmd>, data from byte 8.
        // GetBase (04, 16 bytes) gives the current mode at byte 8; the battery is one byte of GetFunc (05)
        // at mode x 64 + 32 (getBatteryState): percent in bits 0-6, charging in bit 7. When GetBase gets
        // no answer, offset 0x20 (mode 0) is read, as TaskbarVitals nuphy.cpp does (checked on a WH80 on
        // its cable 19f5:a011). NuPhy IO drives the WH80's dongle 8f01 as the keyboard itself (issue
        // #300); the U1 dongle 2620 (#291) it opens only to update its firmware, and it shows a battery
        // only for the WH80. On a real Air75 V3 ISO Dongle (2620; PR #450, issue #448) GetBase and GetFunc
        // were refused (AA <cmd> FF, no data), so that answer says the dongle gives no level, as for the
        // AK820 Pro. Not checked with the Node, Kick75 or Halo Lite on 2620. Dongles not yet confirmed.
        // The Node 75 and Node 100 on their cables (1030-103c, every layout NuPhy IO lists, read
        // 2026-12-04; issue #291) are keyboards to NuPhy IO, read the same way. Not yet confirmed.
        Entry {
            channel: Some(vec![Rule::page(0x01).no_usage()]),
            steps: nuphy_steps(),
            // The runner calls parse(frame, productId, reading): the offset is fixed here, not taken from
            // it (PR #450; this port read 0x20 here already).
            fallback_steps: Some(vec![Step::new(nuphy_func_request(0x20), |f, p, _| nuphy_battery(f, 0x20, p))]),
            ..Entry::new(
                "NuPhy keyboards (NuPhy IO)",
                "keyboard",
                0x19f5,
                &[0xa011, 0x2620, 0x1030, 0x1031, 0x1032, 0x1033, 0x1034, 0x1035, 0x1036, 0x1037, 0x1038, 0x103a, 0x103b, 0x103c],
            )
        },
        // The WH80's dongle: when GetBase gets no answer, the block an owner measured (krisgfx9 docs/nuphy.md):
        // 36 bytes from offset 40, the level at byte 40 of the answer. It says 100 while the cable is in, with no
        // charging flag. (this entry and the next: upgrade-electron 584ef59)
        Entry {
            channel: Some(vec![Rule::page(0x01).no_usage()]),
            steps: nuphy_steps(),
            fallback_steps: Some(vec![Step::new(vec![0x00, 0x55, 0x05, 0x00, 0x76, 0x36, 0x40, 0x00, 0x00], |f, _, _| {
                if f.len() < 64 || f[0] != 0xaa || f[1] != 0x05 || f[4] != 0x36 || f[5] != 0x40 || f[6] != 0 || !nuphy_sum(f) {
                    None
                } else {
                    level_only((f[40] ^ f[2]) & 0x7f)
                }
            })]),
            ..Entry::new("NuPhy WH80 (2.4G dongle)", "keyboard", 0x19f5, &[0x8f01])
        },
        // Royal Kludge keyboards (K99, R87 Pro V2, R98 Pro GT, R99, T87, T98) on their 19f5 dongles: Royal Kludge's
        // web driver (drive.rkgaming.com) lists them on this same collection, and MyFinder reads the 8f0b (an RK
        // T98) with NuPhy's frames, the data XORed with byte 2. Not confirmed on hardware here.
        Entry {
            channel: Some(vec![Rule::page(0x01).no_usage()]),
            steps: nuphy_steps(),
            ..Entry::new("Royal Kludge keyboard (2.4G dongle)", "keyboard", 0x19f5, &[0x8f0b, 0x8f1f, 0x8f21, 0x8f22])
        },
        // AJAZZ AJ200 / AJ200P "NL AI" mice on their receivers (vendor 0x363c, issue #293), from OpenMouse
        // mouse-protocol (docs/ajazz-aj200p.md, checked on the ED1C receiver) as
        // Wireless-Device-Battery-Monitor documents it (ajazz_aj200p.rs): report 0B, 0B 13 reads identity
        // and battery; the reply 0A or 0B, 13, <length>, 00 = ok, then the payload: [13] charging,
        // [14] level, [16] 1 = on the receiver. The same 0B 13 as ATK's Hechi mice.
        Entry {
            channel: Some(vec![Rule::page(0xffa0).usage(0x02)]),
            steps: vec![Step::new(vec![0x0b, 0x13, 0x00], |f, _, _| {
                if f.len() < 21
                    || (f[0] != 0x0a && f[0] != 0x0b)
                    || f[1] != 0x13
                    || f[2] < 18
                    || f[3] != 0
                    || f[18] < 1
                    || f[18] > 100
                {
                    None
                } else {
                    Some(Part::new(f[18], f[17] == 1 && f[20] != 1))
                }
            })],
            ..Entry::new(
                "AJAZZ AJ200 (NL AI)",
                "mouse",
                0x363c,
                &[0xed00, 0xed05, 0xed08, 0xed0a, 0xed0c, 0xed1c, 0xed1e, 0xed26, 0xfc08, 0xfc0a, 0xfc0c, 0xfc1c, 0xfc1e, 0xfc26],
            )
        },
        // AJAZZ AJ179 V2 on its 2.4G receiver 249A:5C2F (XCTECH "Wireless-Receiver"; issues #105, #112,
        // #351), from thumb2086's PR #353, checked on a real mouse. Only MI_02 takes the 32-byte output
        // report, so the entry names the interface. Report 0x10 asks for the battery; the reply echoes
        // it: 10 00 01 0B 4E 36 32 34 84 01 11 01 00 5F 01 00 .. 00 E1. Byte 13 = percent (seen 13 to
        // 100), byte 12 bit 0 = charging. With the mouse off the receiver can still answer from its
        // cached frame. AJAZZ's own driver only writes settings and never reads it.
        // The output report has no report id, so on Windows the request goes out as report 0 + 32 bytes
        // (issues #405, #112: a VALKYRIE VK M3, model "M220" in bytes 4-7, answered only that way, 67 %
        // six times in a row); the first byte as report 0x10 got no answer there. That old framing stays as
        // the fallback.
        Entry {
            channel: Some(vec![Rule::any().interface(2)]),
            steps: vec![Step::new(pad(&[0x00, 0x10], 33), aj179_battery)],
            fallback_steps: Some(vec![Step::new(pad(&[0x10], 32), aj179_battery)]),
            ..Entry::new("AJAZZ AJ179 V2", "mouse", 0x249a, &[0x5c2f])
        },
        // The AJ179 V2 on its cable while it charges (issue #548: the owner saw an "AJAZZ AJ179" appear then).
        // AJAZZ's config.xml (as Ajazzy lists it) gives the AJ179 V2 (N624) the cable ids 248A:5C2E, 5D2E and
        // 5E2E (also in thumb2086's PR #353; #105 was one on 5D2E), with the same 0x10 request on MI_02 as the
        // receiver; Ajazzy reads an AJ179 V2 MAX this way over its cable. Not confirmed on an AJ179 V2 cable.
        Entry {
            wired: true,
            channel: Some(vec![Rule::any().interface(2)]),
            steps: vec![Step::new(pad(&[0x00, 0x10], 33), aj179_battery)],
            fallback_steps: Some(vec![Step::new(pad(&[0x10], 32), aj179_battery)]),
            ..Entry::new("AJAZZ AJ179 V2 (cable)", "mouse", 0x248a, &[0x5c2e, 0x5d2e, 0x5e2e])
        },
        // Keychron Nape Pro trackball (ZMK) on the Link-KM receiver 3434:d026 or its own cable 0440, from
        // nvalis/nape_pro (docs/protocol-reference.md, checked on a real d026), KeychronNapeBatteryWidget
        // and NapeBar: on the raw HID collection 0xFF60/0x61 (32-byte reports), B2 asks the receiver for
        // its three slots (at bytes 2, 7, 12: vid and pid, then 1 = linked; the Nape Pro is pid 0440,
        // sent as 40 04, which the JS comment reads big-endian as "4004"; see nape_linked),
        // and A7 31, passed to the trackball, answers A7 31 <level> <charging>. A7 31 is only sent once a
        // Nape Pro is linked. d027 (issue #292) is a keyboard-and-mouse receiver like the Link-KM, so it
        // is asked too.
        // With no Nape Pro linked, a mouse on the same receiver (krisgfx9 read an M6 and a BM25 on d026).
        Entry {
            channel: Some(vec![Rule::page(0xff60).usage(0x61), Rule::page(0xffc1).usage(0x01)]),
            steps_on: vec![(0xffc1, vec![keychron_mouse()])],
            steps: vec![
                Step::new(vec![0x00, 0xb2], |f, product_id, r| {
                    if product_id == 0x0440 {
                        Some(Part::empty())
                    } else {
                        nape_linked(f, product_id, r)
                    }
                }),
                Step::new(vec![0x00, 0xa7, 0x31], |f, _, _| {
                    if f.len() < 4 || f[0] != 0xa7 || f[1] != 0x31 || f[2] < 1 || f[2] > 100 {
                        None
                    } else {
                        Some(Part::new(f[2], f[3] == 1))
                    }
                })
                .silent_is_off(),
            ],
            ..Entry::new("Keychron Nape Pro", "mouse", 0x3434, &[0xd026, 0xd027, 0x0440])
        },
        // GameSir Nova 2 Lite on its receiver (3537:1098) or cable (100f), as GameSir's own app reads it
        // (GameSir Connect 1.17.7, model T4N2, sapjoyuniapis.dll SAPJoyUniDevice_GetDeviceInfo; read
        // 2026-12-01): 01 01 on the 0xFF7A collection (64-byte reports, no report id); the first answer
        // that isn't an F4 frame (the controller's state) is the device info: bytes 0-5 the receiver's
        // address, byte 18 the level, FF while charging (no level then). Issue #284. 1040 ("XBOX 360 For
        // Windows", the GameSir Nova Lite) was taken from other projects, isn't in GameSir's app, and
        // didn't answer this on two owners' Nova Lite (issues #428, #438), so it is left out.
        Entry {
            channel: Some(vec![Rule::page(0xff7a)]),
            steps: vec![Step::new(vec![0x00, 0x01, 0x01], |f, _, _| {
                if f.len() < 19 || f[0] == 0xf4 {
                    None
                } else if f[18] == 0xff {
                    Some(Part::charging(true))
                } else if f[18] >= 1 {
                    // above 100 shows as 100, as GameSir Connect does (upgrade-electron a89926b)
                    Some(Part::new(f[18].min(100), false))
                } else {
                    None
                }
            })],
            ..Entry::new("GameSir Nova 2 Lite", "controller", 0x3537, &[0x1098, 0x100f])
        },
        // GameSir Nova Vision (receiver 10bd, an owner's capture: byte 18 5E = 94 %; cable 1141) and T3XS (cable 105a,
        // receiver 10be): the same question. Byte 18 has the charging flag on top (GameSir's own app); FF, as on the
        // Nova 2 Lite, is charging without a level (the owner's note). Not confirmed on hardware here.
        // (this entry to the LeadJoy one: upgrade-electron 45c0635)
        Entry {
            channel: Some(vec![Rule::page(0xff7a)]),
            steps: vec![Step::new(vec![0x00, 0x01, 0x01], |f, _, _| {
                if f.len() < 19 || f[0] == 0xf4 {
                    None
                } else if f[18] == 0xff {
                    Some(Part::charging(true))
                } else {
                    level_in(f[18] & 0x7f, f[18] & 0x80 != 0)
                }
            })],
            ..Entry::new("GameSir Nova Vision, T3XS", "controller", 0x3537, &[0x10bd, 0x1141, 0x105a, 0x10be])
        },
        // GameSir Cyclone 3 and Nova 3 S, from GameSir's own app as krisgfx9's issue #2787 writes it down: 20 00 04 24,
        // answered 20 00 23 .. with the percent at 21 and 1 at 22 on USB or the dock. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xff7a)]),
            steps: vec![Step::new(pad(&[0x00, 0x20, 0x00, 0x04, 0x24], 64), |f, _, _| {
                if f.len() < 23 || f[..3] != [0x20, 0x00, 0x23] {
                    return None;
                }
                level_in(f[21], f[22] == 1)
            })],
            ..Entry::new("GameSir Cyclone 3, Nova 3 S", "controller", 0x3537, &[0x10ed, 0x10ef, 0x10e8, 0x10e9])
        },
        // BIGBIG WON Rainbow 2 Pro and Black Shark (413d:2104, 79 % on hardware) and MOJHON Gale 2 (e2b7:122c, as the
        // maker's app): 00 A5 04 04 AD -> A5 06 04 <level> <1 charging> <sum> (ferloom bigbigwon.rs, padtune,
        // vigil-watt). Not confirmed on hardware here.
        Entry {
            channel: Some(vec![Rule::page(0xff7a).usage(0x01)]),
            steps: vec![mojhon_step()],
            ..Entry::new("BIGBIG WON Rainbow 2 Pro", "controller", 0x413d, &[0x2104])
        },
        Entry {
            channel: Some(vec![Rule::page(0xffab).usage(0x01)]),
            steps: vec![mojhon_step()],
            ..Entry::new("MOJHON Gale 2", "controller", 0xe2b7, &[0x122c])
        },
        // LeadJoy Saber Plus and its siblings on 4131:3519 (HaloBattery #728, 26 % and charging on hardware): A5 framing
        // around MessagePack, {c:14} asks. The pad's own number jumps up while it charges. Not confirmed here.
        Entry {
            channel: Some(vec![Rule::page(0xff80).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x00, 0xa5, 0x08, 0xcc, 0x81, 0xa1, 0x63, 0x0e, 0x0c], 65), leadjoy_battery)],
            ..Entry::new("LeadJoy controller", "controller", 0x4131, &[0x3519])
        },
        // GameSir Super Nova on its receiver 3537:103E ("Controller (GameSir-Dongle)", issue #430). Its
        // vendor collection 0xFFA0/0x0001 takes output report 07 (32 bytes) and answers on input report
        // 06 (64 bytes):
        //   request 07 03 0A 01      reply 06 <len> 0A 01 .. byte 13 = percent, FF = charging (no level then)
        // From Wireless-Device-Battery-Monitor gamesir_sapjoy.rs (taken from GameSir's own client,
        // confirmed on a NovaPro there) and myfinder-device-battery gamesir.py (same bytes, 103E named
        // "GameSir Super Nova"). GameSir Connect itself was only read for the Nova 2 Lite (T4N2). The
        // report 06 frames that come by themselves (the controller's state, as in the owner's scan)
        // don't echo 0A 01 and are not taken. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0xffa0).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x07, 0x03, 0x0a, 0x01], 32), gamesir_super_nova)],
            ..Entry::new("GameSir Super Nova", "controller", 0x3537, &[0x103e, 0x1050, 0x100e]) // 1050 Tarantula Pro, 100e NovaPro on its cable
        },
        // BEITONG BTP-KP70A on its XInput dongle 20bc:5130 (issue #458; upgrade-electron e3ecfb6), as BEITONG's
        // own iControl 1.0.6 reads it (kp70.js, read 2026-12-12): the 0x00FF/0x0003 collection, 64-byte
        // reports, report 2. Its base-info request is header 0x15 (command 5, sub 1); the answer 02 15
        // <level> .. <charge state, low nibble, 1 = charging>. The owner's scan caught one by itself:
        // 02 15 54 00 .. = 84 %, while Windows' coarse Xbox reading said full. The bytes iControl's native
        // module appends to the request weren't read, so the dongle's own 02 15 reports are taken too. Not
        // confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0x00ff).usage(0x03)]),
            steps: vec![Step::new(pad(&[0x02, 0x15], 64), |f, _, _| {
                if f.len() < 5 || f[0] != 0x02 || f[1] != 0x15 || !(1..=100).contains(&f[2]) {
                    return None;
                }
                Some(Part::new(f[2], f[4] & 0x0f == 1))
            })
            .with_timeout(2000)],
            ..Entry::new("BEITONG BTP-KP70A", "controller", 0x20bc, &[0x5130])
        },
        // The rest of the KP and C family has the same frame in the table in BEITONG's app (vigil-watt's reading of
        // it; KP20D and KP20EB read on hardware elsewhere). Cables and receivers: KP20D, KP20DL, KP20EB, KP40D, KP40
        // Wuthering Waves, KP40E, KP50B-E, KP70A-C, C1-C4. (upgrade-electron 45c0635)
        Entry {
            channel: Some(vec![Rule::page(0x00ff).usage(0x03)]),
            steps: vec![beitong_step(0x15)],
            ..Entry::new(
                "BEITONG KP and C controllers",
                "controller",
                0x20bc,
                &[
                    0x5158, 0x5159, 0x516f, 0x5170, 0x5190, 0x5191, 0x515b, 0x515c, 0x5163, 0x5164, 0x5165, 0x5166, 0x5194, 0x5195, 0x5133,
                    0x5134, 0x5149, 0x514a, 0x5150, 0x5151, 0x5152, 0x5153, 0x512f, 0x515f, 0x5160, 0x516d, 0x516e, 0x5173, 0x5174, 0x518a,
                    0x518b, 0x518c, 0x518d, 0x519b, 0x519c, 0x519d, 0x519e, 0x5350,
                ],
            )
        },
        // The Pangu is on page FF80 on its receiver 5162.
        Entry {
            channel: Some(vec![Rule::page(0x00ff), Rule::page(0xff80)]),
            steps: vec![beitong_step(0x15)],
            ..Entry::new("BEITONG Pangu", "controller", 0x20bc, &[0x5161, 0x5162])
        },
        // The scrambled frame: KP20A, KP40A/B, KP40F and one sold as KP40D (5128 and 5146 read on hardware elsewhere).
        // 5125 and 5127 were made with both kinds. An awake pad answers only some of the questions.
        Entry {
            channel: Some(vec![Rule::page(0x00ff).usage(0x03)]),
            steps: vec![beitong_step(0xad)],
            fallback_steps: Some(vec![beitong_step(0x15)]),
            ..Entry::new(
                "BEITONG KP20A, KP40",
                "controller",
                0x20bc,
                &[0x5126, 0x5128, 0x5145, 0x5146, 0x5154, 0x5155, 0x515d, 0x515e, 0x5169, 0x516a, 0x5125, 0x5127],
            )
        },
        // MCHOSE K87 V3 / G87 V3 on the 2.4G receiver 3837:1015 (issue #305), as MCHOSE's own M HUB reads
        // it (CZ SDK QhwSDK.getBattery, command 2308 = 0x0904, filter 0xFF80/0x0001; re-checked
        // 2026-12-01; also Wireless-Device-Battery-Monitor mchose_qhw.rs): 4D 01 03 00 04 09 00 <seq>
        // <xor of bytes 2-7>; the reply 4D 01 03 02 04 09 00 <seq> <state> <level> has state 0 on
        // battery, 1 charging, 2 full.
        Entry {
            channel: Some(vec![Rule::page(0xff80).usage(0x01)]),
            steps: vec![Step::dynamic(
                |_| qhw_request(),
                |f, _, _| {
                    if f.len() < 10
                        || f[0] != 0x4d
                        || f[1] != 1
                        || f[2] != 3
                        || f[3] != 2
                        || f[4] != 4
                        || f[5] != 9
                        || f[8] > 2
                        || f[9] < 1
                        || f[9] > 100
                    {
                        None
                    } else {
                        Some(Part::new(f[9], f[8] == 1))
                    }
                },
            )],
            ..Entry::new("MCHOSE K87 V3, G87 V3 (2.4G)", "keyboard", 0x3837, &[0x1015])
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::super::{find_in, Request, UsageRule};
    use super::*;
    use crate::device::test_device;
    use crate::LogicalDevice;

    fn dev(vendor_id: u16, product_id: u16, product: &str) -> LogicalDevice {
        test_device(vendor_id, product_id, product, &[(0xff00, 0x01)])
    }

    /// JS `table.find({ vendorId, productId, product })`, within this run of entries (so a test
    /// does not depend on the other files of the split).
    fn entry(vendor_id: u16, product_id: u16, product: &str) -> Option<&'static Entry> {
        static ALL: std::sync::LazyLock<Vec<Entry>> = std::sync::LazyLock::new(entries);
        find_in(&ALL, &dev(vendor_id, product_id, product))
    }

    fn get(vendor_id: u16, product_id: u16, product: &str) -> &'static Entry {
        entry(vendor_id, product_id, product).unwrap_or_else(|| panic!("no entry for {vendor_id:04x}:{product_id:04x} {product:?}"))
    }

    fn p() -> Partial {
        Partial::default()
    }

    fn frame(bytes: &[u8]) -> Vec<u8> {
        pad(bytes, 64)
    }

    fn req(step: &Step) -> Vec<u8> {
        step.request.build(&p()).unwrap()
    }

    fn mode(m: i64) -> Partial {
        let mut r = Partial::default();
        r.merge(&Fields::default().with_scratch(NUPHY_MODE, m));
        r
    }

    #[test]
    fn the_entries_in_table_js_order() {
        let names: Vec<String> = entries().into_iter().map(|e| e.name).collect();
        assert_eq!(
            names,
            [
                "ASUS ROG Falchion",
                "Lofree Flow Lite84",
                "Lofree Flow Lite84",
                "Alienware Pro Wireless Keyboard",
                "Red Square Alumix TKL",
                "GANSS GS3075T",
                "ASUS ROG Gladius III AimPoint",
                "HUAWEI CD28-S (NearLink receiver)",
                "MSI VERSA 300 Elite Wireless",
                "MSI Clutch GM31 Lightweight Wireless",
                "MSI FORGE GK600 TKL Wireless",
                "Alienware AW620M",
                "Alienware AW720M",
                "Alienware AW610M",
                "Gigabyte AORUS M10",
                "Waizowl OGM 8K",
                "Waizowl OGM (cable)",
                "Darmoshark receiver",
                "Corsair Void Wireless v2 (cable)",
                "AULA F108 Pro (dongle)",
                "AULA S75 Pro (dongle)",
                "GANSS GS3104T-PRO (2.4G dongle)",
                "AULA, EWEADN keyboards (SONiX 2.4G receiver)",
                "AJAZZ AK820 Pro (2.4G dongle)",
                "VGN V98Pro V4 (2.4G dongle)",
                "AJAZZ AF82 (2.4G dongle)",
                "AULA MINI60 HE",
                "AJAZZ AK820 MAX, AULA F87 Pro (SONiX 2.4G receiver)",
                "Weikav NUT75, NUT65 V2, MOX65 (SONiX 2.4G receiver)",
                "AJAZZ, Epomaker, GANSS keyboards (SONiX 2.4G receiver)",
                "AULA keyboards (cable)",
                "AULA Era75 (dongle)",
                "AULA Era75 (cable)",
                "NuPhy keyboards (NuPhy IO)",
                "NuPhy WH80 (2.4G dongle)",
                "Royal Kludge keyboard (2.4G dongle)",
                "AJAZZ AJ200 (NL AI)",
                "AJAZZ AJ179 V2",
                "AJAZZ AJ179 V2 (cable)",
                "Keychron Nape Pro",
                "GameSir Nova 2 Lite",
                "GameSir Nova Vision, T3XS",
                "GameSir Cyclone 3, Nova 3 S",
                "BIGBIG WON Rainbow 2 Pro",
                "MOJHON Gale 2",
                "LeadJoy controller",
                "GameSir Super Nova",
                "BEITONG BTP-KP70A",
                "BEITONG KP and C controllers",
                "BEITONG Pangu",
                "BEITONG KP20A, KP40",
                "MCHOSE K87 V3, G87 V3 (2.4G)",
            ]
        );
    }

    /// Every entry is found for each of its ids (with a product string its pattern accepts), and only
    /// entries that share ids with an earlier one are told apart by name.
    #[test]
    fn every_entry_is_found_for_each_of_its_ids() {
        let names = [
            ("Lofree Flow Lite84", "2.4G Wireless Receiver"),
            ("Red Square Alumix TKL", "RSQ 20055 2.4G"),
            ("GANSS GS3075T", "GS3075T 2.4G"),
            ("AULA F108 Pro (dongle)", "F108Pro Dongle"),
            ("AULA S75 Pro (dongle)", "2.4G Dongle"),
            ("GANSS GS3104T-PRO (2.4G dongle)", "GS3104T-PRO 2.4G"),
            ("AJAZZ AF82 (2.4G dongle)", "2.4G"),
            ("AULA MINI60 HE", "KEYBOARD MINI 60 HE"),
        ];
        let all = entries();
        for (i, e) in all.iter().enumerate() {
            let product = names.iter().find(|(n, _)| *n == e.name).map_or("Some receiver", |(_, s)| *s);
            assert_eq!(e.product.is_some(), names.iter().any(|(n, _)| *n == e.name), "{}", e.name);
            for &pid in &e.product_ids {
                let found = find_in(&all, &dev(e.vendor_id, pid, product)).unwrap();
                assert!(std::ptr::eq(found, &all[i]), "{} {pid:04x} found {}", e.name, found.name);
            }
        }
        // the whole table too, unless an entry before this file shares the id (none does today)
        for e in &all {
            for &pid in &e.product_ids {
                let product = names.iter().find(|(n, _)| *n == e.name).map_or("Some receiver", |(_, s)| *s);
                let found = crate::drivers::table::find(&dev(e.vendor_id, pid, product)).unwrap();
                assert_eq!(found.name, e.name, "{pid:04x}");
            }
        }
    }

    // test/keyboards-2026-11-27 'ASUS ROG keyboards: 12 01, level at 5 (Falchion family at 10), FF AA asleep'
    #[test]
    fn falchion_reads_the_level_at_byte_10() {
        let falchion = &get(0x0b05, 0x1b04, "").steps[0];
        assert_eq!(req(falchion)[..3], [0x00, 0x12, 0x01]);
        assert_eq!(req(falchion).len(), 65);
        assert_eq!((falchion.parse)(&frame(&[0x12, 0x01, 0, 0, 0, 8, 0, 0, 0, 0, 82]), 0x1b04, &p()), Some(Part::new(82, false)));
        assert_eq!((falchion.parse)(&frame(&[0xff, 0xaa]), 0x1b04, &p()), Some(OFFLINE));
        assert_eq!((falchion.parse)(&[0x12, 0x01, 0, 0, 0, 8, 0, 0, 0, 0], 0x1b04, &p()), None, "short frame");
        assert_eq!(get(0x0b05, 0x193c, "").channel.as_ref().unwrap()[0].usage, UsageRule::Is(0x01));
        assert!(entry(0x0b05, 0x1a64, "").is_none()); // Falchion Ace: no battery
    }

    // test/keyboards-2026-11-27 'Lofree on its Compx receiver: the keyboard flag, and only by name'
    #[test]
    fn lofree_on_its_receiver_by_name() {
        let lofree = get(0x3554, 0xfa0a, "2.4G Wireless Receiver");
        let (status, battery) = (&lofree.steps[0], &lofree.steps[1]);
        assert_eq!(req(status), [0x08, 0x03, 0, 0, 0, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xca]);
        assert_eq!(req(battery)[16], 0xc9);
        assert_eq!((status.parse)(&frame(&[0x08, 0x03, 0, 0, 0, 0, 0]), 0xfa0a, &p()), Some(OFFLINE));
        assert_eq!((battery.parse)(&frame(&[0x08, 0x04, 0, 0, 0, 0, 66, 1]), 0xfa0a, &p()), Some(Part::new(66, true)));
        assert!(entry(0x3554, 0xfa0a, "VXE Mouse").is_none());
        assert_eq!(get(0x05ac, 0x024f, "2.4G Wireless Receiver").name, "Lofree Flow Lite84");
        assert_eq!(get(0x05ac, 0x024f, "2.4g wireless receiver").name, "Lofree Flow Lite84");
        assert_eq!(get(0x05ac, 0x024f, "F108Pro Dongle").name, "AULA F108 Pro (dongle)");
        // AULA S75 Pro (#81): matched on its exact dongle name; 20 01 00 <percent>, 0 = no reading
        let s75 = get(0x05ac, 0x024f, "2.4G Dongle");
        assert_eq!(s75.name, "AULA S75 Pro (dongle)");
        assert_eq!((s75.steps[0].parse)(&[0x20, 0x01, 0x00, 0x64], 0x024f, &p()), Some(Part::level(100)));
        assert_eq!((s75.steps[0].parse)(&[0x20, 0x01, 0x00, 0x00], 0x024f, &p()), None);
        assert_eq!((s75.steps[0].parse)(&[0x0f, 0x01, 0xfe, 0x0e], 0x024f, &p()), None); // the scan's fixed answer
        assert_eq!(req(&s75.steps[0]), aula_20_01());
        assert!(entry(0x05ac, 0x024f, "2.4G Dongle 2").is_none(), "only the exact name");
        assert!(entry(0x05ac, 0x024f, "Magic Keyboard").is_none());
        let ch = &lofree.channel.as_ref().unwrap()[0];
        assert_eq!((ch.usage_page, ch.usage), (Some(0xff02), UsageRule::Is(0x02)));
    }

    // test/check-1212.test.js 'GANSS GS3104T-PRO on 05ac:024f is told apart by its name: 20 01, then
    // GANSS's AA 10 (#497)'
    #[test]
    fn ganss_gs3104t_pro_on_05ac_024f_is_told_apart_by_its_name() {
        let e = get(0x05ac, 0x024f, "GS3104T-PRO 2.4G");
        assert_eq!(e.name, "GANSS GS3104T-PRO (2.4G dongle)");
        assert_eq!(get(0x05ac, 0x024f, "2.4G").name, "AJAZZ AF82 (2.4G dongle)");
        assert_eq!(req(&e.steps[0]), aula_20_01());
        let mut r = vec![0u8; 32];
        r[0] = 0x20;
        r[1] = 0x01;
        r[3] = 0x61;
        assert_eq!((e.steps[0].parse)(&r, 0x024f, &p()), Some(Part::level(97)));
        r[3] = 101;
        assert_eq!((e.steps[0].parse)(&r, 0x024f, &p()), None, "not capped, unlike the F108 Pro");
        let fallback = &e.fallback_steps.as_ref().unwrap()[0];
        assert_eq!(req(fallback)[..4], [0x00, 0xaa, 0x10, 0x18]);
        assert_eq!(req(fallback).len(), 33);
        let mut g = vec![0u8; 33];
        g[0] = 0x55;
        g[1] = 0x10;
        g[2] = 0x18;
        g[25] = 60;
        g[26] = 1;
        assert_eq!((fallback.parse)(&g, 0x024f, &p()), Some(Part::new(60, true)));
        g[26] = 2;
        assert_eq!((fallback.parse)(&g, 0x024f, &p()), Some(Part::new(60, true)));
        g[26] = 0;
        assert_eq!((fallback.parse)(&g, 0x024f, &p()), Some(Part::new(60, false)));
        assert_eq!((fallback.parse)(&[0x55, 0, 0, 0], 0x024f, &p()), None);
    }

    // test/keyboards-2026-11-27 'GANSS GS3075T: AA 10 18 by name on the SONiX receiver, AULA stays on 20 01'
    #[test]
    fn ganss_by_name_on_the_sonix_receiver() {
        let ganss = &get(0x0c45, 0xfefe, "GS3075T 2.4G").steps[0];
        assert_eq!(req(ganss).len(), 33);
        assert_eq!(req(ganss)[..4], [0x00, 0xaa, 0x10, 0x18]);
        let mut reply = vec![0u8; 32];
        reply[0] = 0x55;
        reply[1] = 0x10;
        reply[2] = 0x18;
        reply[25] = 64;
        reply[26] = 0x02;
        assert_eq!((ganss.parse)(&reply, 0xfefe, &p()), Some(Part::new(64, true)));
        let mut with_id = vec![0x00];
        with_id.extend_from_slice(&reply);
        assert_eq!((ganss.parse)(&with_id, 0xfefe, &p()), Some(Part::new(64, true)));
        reply[26] = 0x00;
        assert_eq!((ganss.parse)(&reply, 0xfefe, &p()), Some(Part::new(64, false)));
        assert_eq!((ganss.parse)(&reply[..26], 0xfefe, &p()), None, "short frame");
        assert_eq!(req(&get(0x0c45, 0xfefe, "AULA 2.4G").steps[0])[..3], [0x00, 0x20, 0x01]);
    }

    // test/keyboards-2026-11-27 'Alienware, Red Square, Apex Pro and the Cherry request'
    #[test]
    fn alienware_and_red_square() {
        let alien = &get(0x413c, 0x211d, "").steps[0];
        assert_eq!(alien.via, Via::FeatureInput);
        assert_eq!(req(alien)[..3], [0x00, 0x0e, 0xa1]);
        assert_eq!(req(alien).len(), 65);
        assert_eq!((alien.parse)(&[0x0e, 0xa1, 92, 0x04], 0x211d, &p()), Some(Part::new(92, true)));
        assert_eq!((alien.parse)(&[0x00, 0x0e, 0xa1, 92, 0x00], 0x211d, &p()), Some(Part::new(92, false)));
        assert_eq!((alien.parse)(&[0x0e, 0x05, 92, 0x00], 0x211d, &p()), None);
        assert_eq!((alien.parse)(&[0x00, 0x0e, 0xa1, 92], 0x211d, &p()), None, "short frame");
        assert_eq!((alien.parse)(&[], 0x211d, &p()), None);
        let rsq = &get(0x342d, 0xe411, "RSQ 20055 2.4G").steps[0];
        assert_eq!(req(rsq), pad(&[0x07, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33));
        assert_eq!((rsq.parse)(&pad(&[0x07, 0x05, 0xa1, 0x01, 0x0a, 0x07, 0x8b, 5, 2, 71], 33), 0xe411, &p()), Some(Part::level(71)));
        assert_eq!(get(0x342d, 0xe411, "RSQ_20055_2.4G").name, "Red Square Alumix TKL");
        assert!(entry(0x342d, 0xe411, "Some keyboard").is_none());
    }

    // test/research-1210.test.js 'HECATE G3 Max (#453), ENDORFY Viro (#401), HUAWEI CD28-S (#319), MSI
    // GM41 (#155)': the CD28-S part
    #[test]
    fn huawei_cd28_s_nearlink_receiver() {
        let hex = |s: &str| s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect::<Vec<u8>>();
        let e = get(0x12d1, 0x10db, "");
        assert_eq!((e.name.as_str(), e.kind), ("HUAWEI CD28-S (NearLink receiver)", "mouse"));
        let cd28 = &e.steps[0];
        assert_eq!(req(cd28)[..6], [0x05, 0x20, 0x00, 0x1a, 0x06, 0x00]);
        assert_eq!((req(cd28).len(), cd28.timeout_ms), (64, Some(2000)));
        assert_eq!((cd28.parse)(&hex("05 00 00 aa 00 00 00 00 ff 00"), 0x10db, &p()), None); // the owner's frames
        assert_eq!((cd28.parse)(&hex("05 20 00 07 0f 00 00 00 10 01"), 0x10db, &p()), None);
        assert_eq!((cd28.parse)(&hex("05 20 00 1a 06 00 00 00 28 00"), 0x10db, &p()), Some(Part::new(40, false)));
        assert_eq!((cd28.parse)(&hex("05 22 00 1a 06 00 00 00 64 02"), 0x10db, &p()), Some(Part::new(100, true)));
        assert_eq!((cd28.parse)(&hex("05 22 00 1a 06 00 00 00 00 02"), 0x10db, &p()), Some(OFFLINE));
        assert_eq!((cd28.parse)(&hex("05 22 00 1a 06 00 00 ff 40 02"), 0x10db, &p()), None);
        assert_eq!((cd28.parse)(&hex("05 22 00 1a 06 00 00 fe 40 02"), 0x10db, &p()), None);
        assert_eq!((cd28.parse)(&hex("05 22 00 1a 06 00 00 00 c8 00"), 0x10db, &p()), Some(Part::new(100, false)));
        assert_eq!((cd28.parse)(&hex("05 22 00 1a 06 00 00 00 40"), 0x10db, &p()), None);
        let rule = &e.channel.as_ref().unwrap()[0];
        assert_eq!((rule.usage_page, rule.usage), (Some(0xffb3), crate::drivers::table::UsageRule::Is(0x01)));
    }

    // test/protocols 'ASUS ROG mice, MSI VERSA 300, Waizowl OGM 8K and the Void v2 on its cable'
    #[test]
    fn asus_mice_versa_ogm_and_the_void_cable() {
        let gladius = &get(0x0b05, 0x1a72, "").steps[0];
        assert_eq!(req(gladius)[..3], [0x00, 0x12, 0x07]);
        assert_eq!(req(gladius).len(), 65);
        assert_eq!((gladius.parse)(&frame(&[0x12, 0x07, 0, 0, 66, 0, 0, 0, 0, 1]), 0x1a72, &p()), Some(Part::new(66, true)));
        assert_eq!((gladius.parse)(&frame(&[0xff, 0xaa, 0, 0, 0, 0, 0, 0, 0, 0]), 0x1a72, &p()), Some(OFFLINE));
        assert_eq!((gladius.parse)(&frame(&[0x12, 0x07, 0, 0, 0, 0, 0, 0, 0, 0]), 0x1a72, &p()), Some(OFFLINE));
        assert!(entry(0x0b05, 0x1ace, "").is_none(), "the ROG OMNI receiver has its own driver, rog_omni.rs");

        let versa = &get(0x0db0, 0x9e22, "").steps[0];
        assert_eq!(req(versa)[..3], [0x00, 0x0f, 0x20]);
        let mut asleep = vec![0u8; 16];
        asleep[0] = 0x0f;
        asleep[1] = 0x20;
        assert_eq!((versa.parse)(&asleep, 0x9e22, &p()), Some(OFFLINE));
        let mut v = asleep.clone();
        v[14] = 0x80 | 58;
        assert_eq!((versa.parse)(&v, 0x9e22, &p()), Some(Part::new(58, true)));
        v[14] = 0x80; // charging from empty
        assert_eq!((versa.parse)(&v, 0x9e22, &p()), Some(Part::new(0, true)));
        v[14] = 101;
        assert_eq!((versa.parse)(&v, 0x9e22, &p()), None);
        assert_eq!((versa.parse)(&v[..14], 0x9e22, &p()), None);

        let ogm = &get(0x1915, 0x0728, "").steps[0];
        let r = req(ogm);
        // the JS literal [0,65,0,129,1,0,...,0,222]
        let mut literal = vec![0u8; 65];
        literal[1] = 65;
        literal[3] = 129;
        literal[4] = 1;
        literal[64] = 222;
        assert_eq!(r, literal);
        assert_eq!(r[1..].iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0xa1);
        let mut reply = vec![0u8; 64];
        reply[0] = 0x01;
        reply[2] = 0x8c;
        reply[3] = 0x01;
        reply[6] = 72;
        reply[63] = 0xa1u8.wrapping_sub(reply[..63].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        assert_eq!((ogm.parse)(&reply, 0x0728, &p()), Some(Part::new(72, false)));
        reply[6] = 0x15;
        reply[7] = 0x19;
        reply[11] = 40;
        reply[63] = 0;
        reply[63] = 0xa1u8.wrapping_sub(reply[..63].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        assert_eq!((ogm.parse)(&reply, 0x0728, &p()), Some(Part::new(40, false)), "15 19: the level at byte 11");
        reply[63] = reply[63].wrapping_add(1);
        // an answer's bytes needn't add up (HaloBattery PR #613)
        assert_eq!((ogm.parse)(&reply, 0x0728, &p()), Some(Part::new(40, false)));
        // test/mice-2026-11-27: the Darmoshark N5 receiver
        assert_eq!(get(0x1915, 0x0723, "").name, "Darmoshark receiver");

        // test/review-fixes 'F4: the Corsair Void Wireless v2 on its cable is wired'
        let void = get(0x1b1c, 0x2a09, "");
        assert_eq!(void.steps.len(), 1);
        assert!(void.wired);
        assert_eq!(void.family.as_deref(), Some("Corsair Void Wireless v2"));
        assert_eq!(req(&void.steps[0]), pad(&[0x02, BRAGI_RECEIVER, BRAGI_GET, 0x0f, 0x00], 64));
        // the receiver target answers from 00; 0x02ee tenths = 75 %
        assert_eq!((void.steps[0].parse)(&[0x01, 0x00, 0x02, 0x00, 0xee, 0x02], 0x2a09, &p()), Some(Part::level(75)));
    }

    // test/keyboards-2026-11-27, test/recheck-1201 'AULA F108 Pro: above 100 counts as 100, as AULA's driver does'
    #[test]
    fn aula_f108_pro_dongle() {
        let step = &get(0x05ac, 0x024f, "F108 Pro Dongle").steps[0];
        let r = req(step);
        assert_eq!(r.len(), 33);
        assert_eq!(r[..3], [0x00, 0x20, 0x01]);
        assert_eq!(r[32], 0x21);
        assert_eq!((step.parse)(&[0x20, 0x01, 0x00, 120], 0x024f, &p()), Some(Part::level(100)));
        assert_eq!((step.parse)(&[0x20, 0x01, 0x00, 33], 0x024f, &p()), Some(Part::level(33)));
        assert_eq!((step.parse)(&[0x20, 0x01, 0x00, 0], 0x024f, &p()), None);
        assert_eq!((step.parse)(&[0x20, 0x01, 0x00], 0x024f, &p()), None);
        let ch = &get(0x05ac, 0x024f, "F108Pro Dongle").channel.as_ref().unwrap()[0];
        assert_eq!((ch.usage_page, ch.usage), (Some(0xff60), UsageRule::Is(0x61)));
    }

    // test/more-drivers 'AULA receivers answer 20 01', test/recheck-1201 'AULA fefe: AULA's own
    // GET_DEVICE_INFO is the fallback when 20 01 gets no answer', test/scan-1130 (checksum)
    #[test]
    fn aula_sonix_receiver_and_its_fallback() {
        let aula = get(0x0c45, 0xfefe, "USB Receiver");
        assert_eq!(aula.name, "AULA, EWEADN keyboards (SONiX 2.4G receiver)");
        let step = &aula.steps[0];
        let r = req(step);
        assert_eq!(r.len(), 33);
        assert_eq!(r[1..32].iter().fold(0u8, |a, b| a.wrapping_add(*b)), r[32]);
        assert_eq!(r[32], 33);
        assert_eq!((step.parse)(&[0x20, 0x01, 0x00, 76], 0xfefe, &p()), Some(Part::level(76)));
        assert_eq!((step.parse)(&[0x20, 0x01, 0x00, 120], 0xfefe, &p()), None, "no cap here");
        assert_eq!((step.parse)(&[0x20, 0x01, 0x00, 0], 0xfefe, &p()), None);

        let fb = &aula.fallback_steps.as_ref().unwrap()[0];
        assert!(!aula.fallback_on_refusal);
        assert_eq!(req(fb)[..5], [0x00, 0xaa, 0x10, 0x18, 0x00]);
        assert_eq!(req(fb).len(), 33);
        let mut reply = frame(&[0x55, 0x10, 0x18, 0x00, 0x00]);
        reply[25] = 77;
        reply[26] = 0;
        assert_eq!((fb.parse)(&reply, 0xfefe, &p()), Some(Part::new(77, false)));
        let mut with_id = vec![0x00];
        with_id.extend_from_slice(&reply);
        assert_eq!((fb.parse)(&with_id, 0xfefe, &p()), Some(Part::new(77, false)), "with the zero report id kept");
        let mut second = frame(&[0x55, 0x10, 0x18, 0x18, 0x00]);
        second[25] = 77;
        assert_eq!((fb.parse)(&second, 0xfefe, &p()), None, "the second packet holds no level");
        reply[26] = 0x01;
        assert_eq!((fb.parse)(&reply, 0xfefe, &p()), Some(Part::new(77, true)));
    }

    // test/check-1219 'AK820 Pro with Jackrabbit firmware (#307): RAW81 HC_CONN first, the stock request as fallback'
    #[test]
    fn ajazz_ak820_pro_jackrabbit_raw81_first() {
        let e = get(0x0c45, 0xfdfd, "");
        assert_eq!(e.name, "AJAZZ AK820 Pro (2.4G dongle)");
        assert_eq!(req(&e.fallback_steps.as_ref().unwrap()[0])[1], 32, "stock 20 01 request kept as fallback");
        assert_eq!(e.steps[0].timeout_ms, Some(400));
        assert_eq!(crc16_ccitt(b"123456789"), 0x29b1); // Python binascii.crc_hqx(b'123456789', 0xFFFF)
        for _ in 0..50 {
            let r = req(&e.steps[0]);
            assert_eq!((r.len(), r[0]), (33, 0x00));
            let p = &r[1..];
            assert_eq!(p[0], 0xc6);
            assert!(!p.iter().any(|b| RAW81_WINDOW.contains(b)), "no window byte");
            assert!(!RAW81_WINDOW.contains(&(p.iter().fold(0x81u32, |a, &b| a + u32::from(b)) as u8)));
            assert_eq!(u16::from_be_bytes([p[4], p[5]]), crc16_ccitt(&[&p[..4], &p[6..]].concat()));
            let body: Vec<u8> = p[7..].iter().map(|b| b ^ p[6]).collect();
            assert_eq!(body.len(), 25);
            assert_eq!(body[..3], [0x13, 0x02, 0x00]);
            assert!(body[2..].iter().all(|&b| b == 0));
        }
        let parse = &e.steps[0].parse;
        let mut reply = vec![0u8; 32];
        reply[..3].copy_from_slice(&[0x07, 0x13, 0x02]);
        reply[5] = 83;
        reply[24..26].copy_from_slice(&514u16.to_le_bytes());
        reply[26..28].copy_from_slice(&3888u16.to_le_bytes());
        reply[30] = 1;
        assert_eq!(parse(&reply, 0xfdfd, &p()), Some(Fields::new(51, false).with_voltage(3888).into())); // the owner's 51.4 %
        reply[30] = 2;
        assert_eq!(parse(&reply, 0xfdfd, &p()).unwrap().fields().unwrap().charging, Some(true));
        reply[6] = 0x08;
        assert_eq!(parse(&reply, 0xfdfd, &p()), None, "no battery");
        assert_eq!(parse(&[0x20, 0x01, 0x00, 0x00], 0xfdfd, &p()), None);
    }

    // test/scan-1130 'AJAZZ AK820 Pro dongle 0c45:fdfd: 20 01 with its checksum' (the stock request is the
    // fallback since #307's Jackrabbit read)
    #[test]
    fn ajazz_ak820_pro_dongle() {
        let e0 = get(0x0c45, 0xfdfd, "");
        assert_eq!(e0.name, "AJAZZ AK820 Pro (2.4G dongle)");
        let e = &e0.fallback_steps.as_ref().unwrap()[..];
        let r = req(&e[0]);
        assert_eq!(r.len(), 33);
        assert_eq!(r[..3], [0x00, 0x20, 0x01]);
        assert_eq!(r[32], 0x21, "the sum of the bytes at byte 32");
        let ch = e0.channel.as_ref().unwrap();
        assert_eq!(ch.len(), 2);
        assert_eq!((ch[0].interface, ch[0].usage_page, ch[0].usage), (Some(3), Some(0xff60), UsageRule::Any));
        assert_eq!((ch[1].interface, ch[1].usage_page, ch[1].usage), (Some(3), None, UsageRule::Any));
        let parse = &e[0].parse;
        assert_eq!(parse(&[0x20, 0x01, 0x00, 55], 0xfdfd, &p()), Some(Part::level(55)));
        assert_eq!(parse(&[0x20, 0x00, 0x05, 55], 0xfdfd, &p()), None, "the answer must start 20 01 00");
        assert_eq!(parse(&[0x20, 0x01, 0x00, 180], 0xfdfd, &p()), Some(Part::level(100)));
        assert_eq!(
            parse(&[0x20, 0x01, 0x00, 0], 0xfdfd, &p()),
            Some(Part::fail("keyboard gives no battery level over its 2.4 GHz dongle")),
            "level 0, also to AJAZZ's app"
        );
        assert_eq!(e.len(), 1, "the 02 answer is not read as bars: it said 100 % at 3 and 4 of 5 bars (#314, #334)");
        assert_eq!(parse(&[0, 0, 0, 0], 0xfdfd, &p()), None);
        assert_eq!(req(&get(0x0c45, 0xfefe, "").steps[0]).last(), Some(&33), "the AULA receiver keeps its checksum");
    }

    // test/ajazz-aj179-v2.test.js: captured on a real AJ179 V2 by thumb2086 (PR #353), mouse on its battery
    #[test]
    fn ajazz_aj179_v2_on_mi_02() {
        let mut battery = vec![0x10, 0x00, 0x01, 0x0b, 0x4e, 0x36, 0x32, 0x34, 0x84, 0x01, 0x11, 0x01, 0x00, 0x5f, 0x01];
        battery.extend([0u8; 16]);
        battery.push(0xe1);
        let mut charging = battery[..12].to_vec();
        charging.extend([0x01, 0x64]);
        charging.extend_from_slice(&battery[14..31]);
        charging.push(0xe7);
        let e = get(0x249a, 0x5c2f, "Wireless-Receiver");
        assert_eq!(e.name, "AJAZZ AJ179 V2");
        let ch = e.channel.as_ref().unwrap();
        assert_eq!((ch.len(), ch[0].interface, ch[0].usage_page, ch[0].usage), (1, Some(2), None, UsageRule::Any));
        let r = req(&e.steps[0]);
        assert_eq!(r.len(), 33);
        assert_eq!(r[..2], [0x00, 0x10]);
        assert!(r[2..].iter().all(|&b| b == 0));
        let fallback = &e.fallback_steps.as_ref().unwrap()[0];
        let f = req(fallback);
        assert_eq!(f.len(), 32);
        assert_eq!(f[0], 0x10);
        assert!(f[1..].iter().all(|&b| b == 0));
        let parse = |f: &[u8]| (e.steps[0].parse)(f, 0x5c2f, &p());
        assert_eq!(parse(&battery), Some(Part::new(95, false)));
        assert_eq!(parse(&charging), Some(Part::new(100, true)));
        let mut other = vec![0x12, 0x02, 0xff];
        other.resize(32, 0);
        assert_eq!(parse(&other), None);
        assert_eq!(parse(&[0x10, 0x00, 0x01]), None);
        for b in [0x00, 0xff] {
            let mut f = battery.clone();
            f[13] = b;
            assert_eq!(parse(&f), None);
        }
    }

    // test/check-1219 'AJAZZ AJ179 V2 cable 248a:5c2e/5d2e/5e2e (#548): same 0x10 request on MI_02, paired with the receiver card'
    #[test]
    fn ajazz_aj179_v2_cable_asks_like_the_receiver() {
        let rx = get(0x249a, 0x5c2f, "");
        for pid in [0x5c2e, 0x5d2e, 0x5e2e] {
            let e = get(0x248a, pid, "");
            assert_eq!(e.name, "AJAZZ AJ179 V2 (cable)");
            assert!(e.wired);
            let ch = e.channel.as_ref().unwrap();
            assert_eq!((ch.len(), ch[0].interface), (1, Some(2)));
            assert_eq!(req(&e.steps[0]), req(&rx.steps[0]));
            assert_eq!(req(&e.fallback_steps.as_ref().unwrap()[0]), req(&rx.fallback_steps.as_ref().unwrap()[0]));
            let mut reply = vec![0u8; 32];
            reply[0] = 0x10;
            reply[12] = 1;
            reply[13] = 58;
            assert_eq!((e.steps[0].parse)(&reply, pid, &p()), Some(Part::new(58, true)));
            let id = format!("248a:{pid:04x}");
            assert!(crate::unconfirmed::IDS.contains(&id.as_str()), "{id}");
        }
        let fam = |v: u16, pid: u16| crate::cable::family_of(v, pid, "", Some("tabled")).map(|f| (f.key, f.cable));
        assert_eq!(fam(0x248a, 0x5d2e), Some(("family:AJAZZ AJ179 V2".to_string(), Some(true))));
        assert_eq!(fam(0x249a, 0x5c2f), Some(("family:AJAZZ AJ179 V2".to_string(), None)));
    }

    // test/ajazz-aj179-v2.test.js 'AJ179 V2: the VALKYRIE VK M3 reply reads 67 %, the status frame is skipped'
    // (captured on a VALKYRIE VK M3, "M220", by its owner on Windows, issue #405)
    #[test]
    fn ajazz_aj179_v2_the_valkyrie_vk_m3_reply() {
        let mut valkyrie = vec![0x10, 0x00, 0x01, 0x0b, 0x4d, 0x32, 0x32, 0x30, 0x84, 0x01, 0x11, 0x01, 0x00, 0x43, 0x01];
        valkyrie.extend([0u8; 16]);
        valkyrie.push(0xbc);
        let mut status = vec![0x00, 0x02, 0xff];
        status.resize(32, 0);
        let e = get(0x249a, 0x5c2f, "Wireless-Receiver");
        assert_eq!((e.steps[0].parse)(&valkyrie, 0x5c2f, &p()), Some(Part::new(67, false)));
        assert_eq!((e.steps[0].parse)(&status, 0x5c2f, &p()), None);
        assert_eq!((e.fallback_steps.as_ref().unwrap()[0].parse)(&valkyrie, 0x5c2f, &p()), Some(Part::new(67, false)));
    }

    // test/check-1204 'Weikav NUT75 on 0c45:fef9 (#364): AJAZZ GET_DEVICE_INFO on FF60, level byte 25'
    #[test]
    fn weikav_nut75_reads_get_device_info_on_ff60() {
        let mut dev = test_device(0x0c45, 0xfef9, "", &[(0xff70, 0x71), (0xff60, 0x61)]);
        dev.channels[0].path = std::ffi::CString::new("a").unwrap();
        dev.channels[1].path = std::ffi::CString::new("b").unwrap();
        let e = crate::drivers::table::find(&dev).unwrap();
        assert!(e.name.contains("NUT75"));
        let paths: Vec<String> = crate::drivers::tabled::channels_for(&dev, e.channel.as_deref()).iter().map(|c| c.path_str()).collect();
        assert_eq!(paths, ["b"]);
        let mut reply = vec![0u8; 33];
        reply[0] = 0x55;
        reply[1] = 0x10;
        reply[25] = 62;
        reply[26] = 1;
        assert_eq!((e.steps[0].parse)(&reply, 0xfef9, &p()), Some(Part::new(62, true)));
        let fefc = get(0x0c45, 0xfefc, "");
        assert_eq!(fefc.steps.len(), e.steps.len(), "one protocol for both receivers");
        for (a, b) in fefc.steps.iter().zip(&e.steps) {
            assert_eq!(req(a), req(b));
        }
    }

    // test/check-1204 'NuPhy Node 75 / Node 100 on their cables (#291) are read like the WH80'
    #[test]
    fn nuphy_node_75_and_100_cables() {
        for pid in [0x1036, 0x1037, 0x1030] {
            assert_eq!(get(0x19f5, pid, "").name, "NuPhy keyboards (NuPhy IO)");
        }
    }

    // test/check-1201b 'VGN V98Pro V4 dongle 391d:2a04: BY Tech getBatteryStatus 87 on report 9 (#331)'
    #[test]
    fn vgn_v98pro_v4_dongle() {
        let vgn = get(0x391d, 0x2a04, "");
        assert_eq!(vgn.name, "VGN V98Pro V4 (2.4G dongle)");
        for pid in [0x2a03, 0x2a0a] {
            assert_eq!(get(0x391d, pid, "").name, vgn.name);
        }
        let r = req(&vgn.steps[0]);
        assert_eq!(r.len(), 64);
        assert_eq!(r[..7], [0x09, 0x87, 0, 0, 1, 0, 0]);
        assert_eq!(r[63], 0x6e, "255 minus the sum, report id included");
        let parse = &vgn.steps[0].parse;
        let reply = |lvl: u8, flags: u8| {
            let mut f = vec![0x09, 0x87, 0x00, 0x00, 0x01, 0x00, 0x02, lvl, flags];
            f.resize(64, 0);
            f
        };
        assert_eq!(parse(&reply(46, 0x00), 0x2a04, &p()), Some(Part::new(46, false)));
        assert_eq!(parse(&reply(46, 0x10), 0x2a04, &p()), Some(Part::new(46, true)));
        assert_eq!(parse(&r, 0x2a04, &p()), None, "the request itself (length 0) is not a reading");
        let mut notice = vec![0x09, 0xfe, 0x02, 0x01];
        notice.resize(64, 0);
        assert_eq!(parse(&notice, 0x2a04, &p()), None, "the FE notice from the scan");
        assert_eq!(parse(&[0x87, 0x00, 0x00, 0x01, 0x00, 0x02, 0x5a, 0x00], 0x2a04, &p()), Some(Part::new(90, false)), "without the report id");
        assert_eq!(parse(&[0x09, 0x87, 0x00, 0x00, 0x01, 0x00, 0x02], 0x2a04, &p()), None, "too short");
        let ch = vgn.channel.as_ref().unwrap();
        assert_eq!((ch[0].usage_page, ch[0].usage), (Some(0xff60), UsageRule::Is(0x61)));
    }

    // test/check-1201b 'AJAZZ AF82 on 05ac:024f reads 55 AA 80 as AJAZZ mkbms driver does, trying report ids'
    #[test]
    fn ajazz_af82_dongle() {
        let af82 = get(0x05ac, 0x024f, "2.4G");
        assert_eq!(af82.name, "AJAZZ AF82 (2.4G dongle)");
        assert_eq!(get(0x05ac, 0x024f, "2.4G Wireless Receiver").name, "Lofree Flow Lite84", "the Lofree receiver keeps its entry");
        let step = &af82.steps[0];
        assert_eq!(req(step), [0x00, 0x55, 0xaa, 0x80]);
        assert_eq!(step.report_ids.as_deref(), Some(&[0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10][..]));
        let ch = af82.channel.as_ref().unwrap();
        assert_eq!((ch[0].usage_page, ch[0].usage), (Some(0x00c0), UsageRule::Is(0x01)));
        assert_eq!((ch[1].usage_page, ch[1].usage), (Some(0xff00), UsageRule::Is(0x0e)));
        let reply = |flags: u8, pct: u8, id: Option<u8>| {
            let mut d = vec![0x55, 0x01, 0x80, 0x20, flags, pct, 0x02];
            d.extend(std::iter::repeat_n(0u8, 40));
            match id {
                None => d,
                Some(id) => std::iter::once(id).chain(d).collect(),
            }
        };
        assert_eq!((step.parse)(&reply(0x00, 76, None), 0x024f, &p()), Some(Part::new(76, false)));
        assert_eq!((step.parse)(&reply(0x80, 40, Some(6)), 0x024f, &p()), Some(Part::new(40, true)));
        assert_eq!((step.parse)(&reply(0xc0, 97, Some(6)), 0x024f, &p()), Some(Part::new(100, false)), "full shows 100");
        let mut off = vec![0x55, 0x01, 0x80, 0xff, 0xff, 0xff, 0x00];
        off.extend(std::iter::repeat_n(0u8, 40));
        assert_eq!((step.parse)(&off, 0x024f, &p()), Some(OFFLINE));
        let mut other = vec![0x55, 0x01, 0x81, 0x11, 0, 50];
        other.extend(std::iter::repeat_n(0u8, 40));
        assert_eq!((step.parse)(&other, 0x024f, &p()), None);
    }

    // test/check-1201b 'AULA MINI60 HE on its cable asks AA 10 30 on 0xFF68 and reads info[17]'
    #[test]
    fn aula_mini60_he() {
        let mini = get(0x0c45, 0x8032, "KEYBOARD MINI 60 HE");
        assert_eq!(mini.name, "AULA MINI60 HE");
        assert!(entry(0x0c45, 0x8032, "Some other keyboard").is_none());
        assert_eq!(req(&mini.steps[0])[..9], [0x00, 0xaa, 0x10, 0x30, 0, 0, 0, 0x01, 0]);
        assert_eq!(req(&mini.steps[0]).len(), 65);
        let mut f = frame(&[0x55, 0x10, 0x30, 0, 0, 0, 0, 0]);
        f[25] = 64;
        f[26] = 1;
        assert_eq!((mini.steps[0].parse)(&f, 0x8032, &p()), Some(Part::new(64, true)));
        f[25] = 0;
        assert_eq!((mini.steps[0].parse)(&f, 0x8032, &p()), None, "a model without a battery shows nothing");
        assert_eq!((mini.steps[0].parse)(&f[..26], 0x8032, &p()), None);
        let ch = &mini.channel.as_ref().unwrap()[0];
        assert_eq!((ch.usage_page, ch.usage), (Some(0xff68), UsageRule::Any));
    }

    // test/scan-1130 'AK820 MAX dongle 0c45:fefc: asked exactly as AJAZZ's own driver asks', test/scan-1129
    #[test]
    fn ak820_max_on_fefc() {
        let e = get(0x0c45, 0xfefc, "");
        assert_eq!(req(&e.steps[0]), [0x00, 0xaa, 0x10, 0x18, 0, 0, 0, 0, 0]);
        assert_eq!(req(&e.steps[1]), [0x00, 0xaa, 0x10, 0x18, 24, 0, 0, 1, 0]);
        let reply = |addr: u8, info: &[u8]| {
            let mut r = vec![0x55, 0x10, 0x18, addr, 0, 0, 0, 0];
            r.extend_from_slice(info);
            r
        };
        let mut info = vec![0u8; 24];
        info[17] = 80;
        info[18] = 1;
        assert_eq!((e.steps[0].parse)(&reply(0, &info), 0xfefc, &p()), Some(Part::new(80, true)));
        info[18] = 0;
        assert_eq!((e.steps[0].parse)(&reply(0, &info), 0xfefc, &p()), Some(Part::new(80, false)));
        let mut notice = vec![0x55, 0xfc, 0x04, 0, 0, 0, 0, 0];
        notice.extend_from_slice(&[0u8; 24]);
        assert_eq!((e.steps[0].parse)(&notice, 0xfefc, &p()), None); // the disconnect notice
        assert_eq!((e.steps[1].parse)(&reply(24, &[0u8; 24]), 0xfefc, &p()), Some(Part::empty()));
        assert_eq!((e.steps[1].parse)(&[0x55, 0x10], 0xfefc, &p()), None);
        assert_eq!((e.steps[1].parse)(&[], 0xfefc, &p()), None);
        // scan-1129
        let mut ak = vec![0u8; 32];
        ak[0] = 0x55;
        ak[1] = 0x10;
        ak[25] = 80;
        assert_eq!((e.steps[0].parse)(&ak, 0xfefc, &p()), Some(Part::new(80, false)));
        let mut seen = vec![0x55, 0xfc, 0x04];
        seen.extend_from_slice(&[0u8; 29]);
        assert_eq!((e.steps[0].parse)(&seen, 0xfefc, &p()), None); // seen in #287's scan
    }

    // test/scan-1129 'table parsers: AK820 MAX, NuPhy, AJ200, Nape Pro, GameSir Nova'
    #[test]
    fn nuphy_reads_the_battery_of_the_current_mode() {
        let nuphy = get(0x19f5, 0x2620, "");
        let ch = &nuphy.channel.as_ref().unwrap()[0];
        assert_eq!((ch.usage_page, ch.usage), (Some(0x01), UsageRule::Absent));
        assert_eq!(req(&nuphy.steps[0]), [0x00, 0x55, 0x04, 0x00, 0x10, 0x10, 0x00, 0x00, 0x00]);
        let mut nu = vec![0u8; 64];
        nu[..9].copy_from_slice(&[0xaa, 0x05, 0x00, 0, 0x01, 0x20, 0x00, 0x00, 0x80 | 50]);
        nu[3] = nu[4..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        let fallback = &nuphy.fallback_steps.as_ref().unwrap()[0];
        assert_eq!(fallback.request.build(&p()), Some(vec![0x00, 0x55, 0x05, 0x00, 0x21, 0x01, 0x20, 0x00, 0x00]));
        assert_eq!((fallback.parse)(&nu, 0x2620, &p()), Some(Part::new(50, true)));
        assert_eq!((nuphy.steps[1].parse)(&nu, 0x2620, &mode(0)), Some(Part::new(50, true)));
        nu[3] ^= 1;
        assert_eq!((fallback.parse)(&nu, 0x2620, &p()), None);
        // mode 1 (Windows on a WH80) at offset 96
        let base = [0xaa, 0x04, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x01];
        assert_eq!((nuphy.steps[0].parse)(&base, 0x2620, &p()), Some(Fields::default().with_scratch(NUPHY_MODE, 1).into()));
        let odd = [0xaa, 0x04, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x09];
        assert_eq!((nuphy.steps[0].parse)(&odd, 0x2620, &p()), Some(Fields::default().with_scratch(NUPHY_MODE, 0).into()), "a mode above 7 is 0");
        assert_eq!((nuphy.steps[0].parse)(&base[..8], 0x2620, &p()), None);
        assert_eq!(nuphy.steps[1].request.build(&mode(1)), Some(vec![0x00, 0x55, 0x05, 0x00, 0x61, 0x01, 0x60, 0x00, 0x00]));
        assert_eq!(nuphy.steps[1].request.build(&p()), Some(vec![0x00, 0x55, 0x05, 0x00, 0x21, 0x01, 0x20, 0x00, 0x00]));
        let mut m1 = vec![0u8; 64];
        m1[..9].copy_from_slice(&[0xaa, 0x05, 0x00, 0, 0x01, 0x60, 0x00, 0x00, 77]);
        m1[3] = m1[4..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        assert_eq!((nuphy.steps[1].parse)(&m1, 0x2620, &mode(1)), Some(Part::new(77, false)));
        assert_eq!((nuphy.steps[1].parse)(&m1, 0x2620, &mode(0)), None, "another mode's byte");
        // mode 7: offset 0x1e0, both bytes of the offset in the request and its sum
        assert_eq!(nuphy.steps[1].request.build(&mode(7)), Some(vec![0x00, 0x55, 0x05, 0x00, 0xe2, 0x01, 0xe0, 0x01, 0x00]));
    }

    // test/scan-1129.test.js 'NuPhy U1 dongle (19f5:2620): a refused read says the dongle gives no level
    // (PR #450)'
    #[test]
    fn nuphy_u1_dongle_a_refused_read_says_the_dongle_gives_no_level() {
        let nuphy = get(0x19f5, 0x2620, "");
        // An owner's Air75 V3 ISO Dongle: AA <cmd> FF, the request's bytes 3-7 echoed, no data.
        let base = frame(&[0xaa, 0x04, 0xff, 0x10, 0x10, 0x00, 0x00, 0x00]);
        let func = frame(&[0xaa, 0x05, 0xff, 0x21, 0x01, 0x20, 0x00, 0x00]);
        let refused = Some(Part::fail("keyboard gives no battery level over its 2.4 GHz dongle"));
        let fallback = &nuphy.fallback_steps.as_ref().unwrap()[0];
        assert_eq!((nuphy.steps[0].parse)(&base, 0x2620, &p()), refused);
        assert_eq!((nuphy.steps[1].parse)(&func, 0x2620, &p()), refused);
        assert_eq!((fallback.parse)(&func, 0x2620, &p()), refused);
        // the same frames from another NuPhy id are just not an answer (GetBase's, with bytes 5-6 zero,
        // reads as mode 0 there, as in the JS)
        assert_eq!((fallback.parse)(&func, 0x8f01, &p()), None);
        assert_eq!((nuphy.steps[0].parse)(&base, 0xa011, &p()), Some(Fields::default().with_scratch(NUPHY_MODE, 0).into()));
        // GetBase's refusal is not GetFunc's
        assert_eq!((nuphy.steps[0].parse)(&func, 0x2620, &p()), None);
        assert_eq!((fallback.parse)(&base, 0x2620, &p()), None);
    }

    // test/check-1209.test.js 'NuPhy fallback read checks offset 0x20, not the product id the runner
    // passes (PR #450)'
    #[test]
    fn nuphy_fallback_read_checks_offset_0x20_not_the_product_id() {
        let mut d = test_device(0x19f5, 0xa011, "", &[(1, 0)]);
        d.channels[0].path = std::ffi::CString::new("a").unwrap();
        let nuphy = crate::drivers::table::find(&d).unwrap();
        let mut f = vec![0u8; 64];
        f[..9].copy_from_slice(&[0xaa, 0x05, 0x00, 0x00, 0x01, 0x20, 0x00, 0x00, 0x80 | 42]);
        f[3] = f[4..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        assert_eq!((nuphy.fallback_steps.as_ref().unwrap()[0].parse)(&f, 0xa011, &p()), Some(Part::new(42, true)));
    }

    #[test]
    fn aj200_nape_pro_and_gamesir() {
        let aj = &get(0x363c, 0xed00, "").steps[0];
        assert_eq!(req(aj), [0x0b, 0x13, 0x00]);
        let mut f = vec![0u8; 128];
        f[..4].copy_from_slice(&[0x0b, 0x13, 20, 0]);
        f[17] = 0;
        f[18] = 97;
        f[20] = 1;
        assert_eq!((aj.parse)(&f, 0xed00, &p()), Some(Part::new(97, false)));
        f[17] = 1;
        assert_eq!((aj.parse)(&f, 0xed00, &p()), Some(Part::new(97, false)), "on the receiver: not charging");
        f[20] = 0;
        assert_eq!((aj.parse)(&f, 0xed00, &p()), Some(Part::new(97, true)));
        f[0] = 0x0a;
        assert_eq!((aj.parse)(&f, 0xed00, &p()), Some(Part::new(97, true)));
        assert_eq!((aj.parse)(&f[..20], 0xed00, &p()), None);
        f[2] = 17;
        assert_eq!((aj.parse)(&f, 0xed00, &p()), None);
        assert_eq!(get(0x363c, 0xfc26, "").name, "AJAZZ AJ200 (NL AI)");

        let nape = get(0x3434, 0xd026, "");
        assert_eq!(req(&nape.steps[0]), [0x00, 0xb2]);
        assert_eq!(req(&nape.steps[1]), [0x00, 0xa7, 0x31]);
        let mut b2 = vec![0u8; 32];
        b2[0] = 0xb2;
        b2[7..12].copy_from_slice(&[0x34, 0x34, 0x40, 0x04, 1]);
        assert_eq!((nape.steps[0].parse)(&b2, 0xd026, &p()), Some(Part::empty()));
        b2[11] = 0;
        assert_eq!((nape.steps[0].parse)(&b2, 0xd026, &p()), Some(OFFLINE));
        assert_eq!((nape.steps[0].parse)(&[], 0x0440, &p()), Some(Part::empty()), "on its own cable nothing is asked");
        assert_eq!((nape.steps[1].parse)(&[0xa7, 0x31, 64, 1], 0xd026, &p()), Some(Part::new(64, true)));
        assert_eq!((nape.steps[1].parse)(&[0xa7, 0x31, 0, 0], 0xd026, &p()), None);
        // test/recheck-1201 'Keychron Nape Pro: the receiver slot holds the pid little-endian (0440), charging only on 1'
        let nape = get(0x3434, 0xd027, "");
        assert_eq!((nape.steps[0].parse)(&frame(&[0xb2, 0, 0x34, 0x34, 0x40, 0x04, 0x01]), 0xd027, &p()), Some(Part::empty()));
        assert_eq!((nape.steps[0].parse)(&frame(&[0xb2, 0, 0x34, 0x34, 0x40, 0x04, 0x00]), 0xd027, &p()), Some(OFFLINE), "slot not connected");
        assert_eq!((nape.steps[1].parse)(&frame(&[0xa7, 0x31, 66, 1]), 0xd027, &p()), Some(Part::new(66, true)));
        assert_eq!((nape.steps[1].parse)(&frame(&[0xa7, 0x31, 66, 2]), 0xd027, &p()), Some(Part::new(66, false)));

        let gs_step = &get(0x3537, 0x1098, "").steps[0];
        assert_eq!(req(gs_step), [0x00, 0x01, 0x01]);
        let mut gs = vec![0u8; 64];
        gs[0] = 0x5c;
        gs[18] = 73; // bytes 0-5: the receiver's address
        assert_eq!((gs_step.parse)(&gs, 0x1098, &p()), Some(Part::new(73, false)));
        gs[18] = 0xff;
        assert_eq!((gs_step.parse)(&gs, 0x1098, &p()), Some(Part::charging(true)));
        gs[18] = 0;
        assert_eq!((gs_step.parse)(&gs, 0x1098, &p()), None);
        let mut state = vec![0u8; 64];
        state[0] = 0xf4;
        state[18] = 50;
        assert_eq!((gs_step.parse)(&state, 0x1098, &p()), None, "F4 is the controller state, not the answer");
        assert_eq!((gs_step.parse)(&gs[..18], 0x1098, &p()), None);
    }

    // test/scan-1130 'MCHOSE K87 V3: QHW request and reply (#305)'
    #[test]
    fn mchose_k87_v3_qhw() {
        let e = get(0x3837, 0x1015, "");
        assert!(matches!(e.steps[0].request, Request::Dynamic(_)));
        let r = req(&e.steps[0]);
        assert_eq!(r[..7], [0x4d, 1, 3, 0, 4, 9, 0]);
        assert_eq!(r[8], r[2..8].iter().fold(0, |x, b| x ^ b));
        let mut reply = vec![0x4d, 1, 3, 2, 4, 9, 0, r[7], 0, 57];
        reply.extend_from_slice(&[0u8; 54]);
        assert_eq!((e.steps[0].parse)(&reply, 0x1015, &p()), Some(Part::new(57, false)));
        reply[8] = 1;
        assert_eq!((e.steps[0].parse)(&reply, 0x1015, &p()), Some(Part::new(57, true)));
        reply[8] = 2; // full
        assert_eq!((e.steps[0].parse)(&reply, 0x1015, &p()), Some(Part::new(57, false)));
        reply[8] = 3;
        assert_eq!((e.steps[0].parse)(&reply, 0x1015, &p()), None);
        assert_eq!((e.steps[0].parse)(&r, 0x1015, &p()), None); // the request read back
        let ch = &e.channel.as_ref().unwrap()[0];
        assert_eq!((ch.usage_page, ch.usage), (Some(0xff80), UsageRule::Is(0x01)));
    }

    // test/scan-1129 'every new device goes to the driver meant for it': the table claims these
    // devices with their scanned collections (a usage of 0 is node-hid's undefined).
    #[test]
    fn the_table_claims_the_scanned_layouts() {
        let all = entries();
        let layouts: [(u16, u16, &[(u16, u16)]); 6] = [
            (0x0c45, 0xfefc, &[(1, 6), (1, 2), (0xff70, 0x71), (0x0c, 1), (1, 0x80), (0xff80, 1)]),
            (0x19f5, 0x2620, &[(0x0c, 1), (1, 0), (1, 6), (1, 2), (1, 0x80)]),
            (0x19f5, 0x8f01, &[(0xff70, 0x71), (1, 2), (1, 6), (1, 0), (0x0c, 1)]),
            (0x363c, 0xed00, &[(1, 2), (0x0c, 1), (0xffb1, 1), (0xffa0, 2), (0xffdf, 1), (1, 6), (0xffaa, 0x12)]),
            (0x3434, 0xd027, &[(1, 2), (0xff60, 0x61), (1, 0x80), (0x0c, 1), (1, 6)]),
            (0x3537, 0x1098, &[(0xff7a, 1)]),
        ];
        for (v, pid, pages) in layouts {
            let d = test_device(v, pid, "", pages);
            let e = find_in(&all, &d).unwrap();
            let chosen = crate::drivers::tabled::channels_for(&d, e.channel.as_deref());
            assert!(!chosen.is_empty(), "{v:04x}:{pid:04x}");
            if v == 0x19f5 {
                assert_eq!((chosen.len(), chosen[0].usage_page, chosen[0].usage), (1, 1, 0), "NuPhy: only the collection with no usage");
            }
        }
        // the AK820 Pro dongle: interface 3, its FF60 collection before the others there
        let mut d = test_device(0x0c45, 0xfdfd, "", &[(0x01, 0x06), (0x0c, 0x01), (0xff60, 0x61), (0x01, 0x80)]);
        for (i, c) in d.channels.iter_mut().enumerate() {
            c.interface = if i == 0 { 0 } else { 3 };
        }
        let e = find_in(&all, &d).unwrap();
        let chosen: Vec<u16> = crate::drivers::tabled::channels_for(&d, e.channel.as_deref()).iter().map(|c| c.usage_page).collect();
        assert_eq!(chosen, [0xff60, 0x0c, 0x01]);
    }

    /// Short and empty frames never panic, whatever the parser.
    #[test]
    fn no_parser_panics_on_short_frames() {
        let full = frame(&[0x55, 0x10, 0x18, 0x00, 0x00]);
        for e in entries() {
            for step in e.steps.iter().chain(e.fallback_steps.iter().flatten()) {
                for n in 0..=full.len() {
                    for pid in e.product_ids.iter().copied() {
                        let _ = (step.parse)(&full[..n], pid, &p());
                        let _ = (step.parse)(&vec![0xffu8; n], pid, &p());
                    }
                }
            }
        }
    }

    // test/check-1208.test.js 'GameSir Super Nova receiver 3537:103e: 07 03 0A 01 on ffa0:0001, level
    // at byte 13 (issue #430)'
    #[test]
    fn gamesir_super_nova_receiver_reads_07_03_0a_01_on_ffa0_level_at_byte_13() {
        // The collections from the owner's scan: 0001:0005, 0001:0006, 0001:0002, 000c:0001, ffa0:0001.
        let super_nova = test_device(0x3537, 0x103e, "Controller (GameSir-Dongle)", &[(1, 5), (1, 6), (1, 2), (0x0c, 1), (0xffa0, 1)]);
        assert_eq!(crate::drivers::detect(&super_nova).map(|d| d.id()), Some("tabled"));
        let entry = crate::drivers::table::find(&super_nova).unwrap();
        assert_eq!((entry.name.as_str(), entry.kind), ("GameSir Super Nova", "controller"));
        let rules = entry.channel.as_ref().unwrap();
        assert_eq!((rules.len(), rules[0].usage_page, rules[0].usage, rules[0].interface), (1, Some(0xffa0), UsageRule::Is(0x01), None));
        assert!(rules[0].path.is_none());
        let step = &entry.steps[0];
        assert_eq!(step.request.build(&p()), Some(pad(&[0x07, 0x03, 0x0a, 0x01], 32)));
        // The device-info answer (report 06, echoing 0A 01), the owner's 95 %.
        let mut info = frame(&[0x06, 0x0e, 0x0a, 0x01]);
        info[13] = 95;
        assert_eq!((step.parse)(&info, 0x103e, &p()), Some(Part::new(95, false)));
        info[13] = 0xff;
        assert_eq!((step.parse)(&info, 0x103e, &p()), Some(Part::charging(true)));
        info[13] = 0;
        assert_eq!((step.parse)(&info, 0x103e, &p()), None);
        info[13] = 120;
        assert_eq!((step.parse)(&info, 0x103e, &p()), Some(Part::new(100, false)), "JS Math.min(f[13], 100)");
        // The owner's scan: report 06 frames the controller sends by itself (its state, sticks at
        // 80 80), with the changing bytes as zeros. They don't echo 0A 01, so they are no answer.
        let state = frame(&[
            0x06, 0, 0, 0, 0, 0, 0, 0x80, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0x0e, 0x00, 0x65, 0x01, 0x67, 0x14, 0x3f, 0x00, 0x14, 0x3f,
        ]);
        assert_eq!((step.parse)(&state, 0x103e, &p()), None);
        assert_eq!((step.parse)(&info[..14], 0x103e, &p()), None, "JS f.length < 15");
        assert!(crate::unconfirmed::IDS.contains(&"3537:103e"));
    }

    // upgrade-electron 61c88e0 (#428, #438): 3537:1040 is no longer claimed.
    #[test]
    fn gamesir_nova_2_lite_no_longer_claims_3537_1040() {
        let nova = entries().into_iter().find(|e| e.name == "GameSir Nova 2 Lite").unwrap();
        assert_eq!(nova.product_ids, [0x1098, 0x100f]);
        let lite = test_device(0x3537, 0x1040, "XBOX 360 For Windows", &[(0xff7a, 1)]);
        assert!(crate::drivers::table::find(&lite).is_none());
        assert!(!crate::unconfirmed::IDS.contains(&"3537:1040"));
    }

    // upgrade-electron a89926b: a Nova 2 Lite level above 100 shows as 100, as GameSir Connect does;
    // 0xFF is still charging
    #[test]
    fn gamesir_nova_2_lite_caps_a_level_above_100() {
        let nova = entries().into_iter().find(|e| e.name == "GameSir Nova 2 Lite").unwrap();
        let at = |b: u8| {
            let mut f = vec![0u8; 64];
            f[0] = 0x01;
            f[18] = b;
            (nova.steps[0].parse)(&f, 0x1098, &Default::default())
        };
        assert_eq!(at(104), Some(Part::new(100, false)));
        assert_eq!(at(77), Some(Part::new(77, false)));
        assert_eq!(at(0xff), Some(Part::charging(true)));
        assert_eq!(at(0), None);
    }

    // test/check-1212.test.js 'BEITONG BTP-KP70A dongle 20bc:5130: iControl 02 15 base info, the owner's 84 % (#458)'
    #[test]
    fn beitong_btp_kp70a_icontrol_base_info() {
        let hx = |s: &str| frame(&s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect::<Vec<u8>>());
        let found = crate::drivers::table::find(&test_device(0x20bc, 0x5130, "", &[(0x00ff, 0x03)])).expect("an entry");
        assert!(found.name.contains("KP70A"));
        assert_eq!(found.kind, "controller");
        let [step] = &found.steps[..] else { panic!("one step") };
        assert_eq!(req(step)[..3], [0x02, 0x15, 0x00]);
        assert_eq!(step.timeout_ms, Some(2000));
        assert_eq!((step.parse)(&hx("02 15 54 00 50 01 01 f0 0f 00 00 f2 ab e7"), 0, &p()), Some(Part::new(84, false)));
        assert_eq!((step.parse)(&hx("02 15 32 00 01"), 0, &p()), Some(Part::new(50, true)));
        assert_eq!((step.parse)(&hx("02 21 00 12 02 45 58 e7"), 0, &p()), None);
        assert!(crate::unconfirmed::IDS.contains(&"20bc:5130"));
    }
}
