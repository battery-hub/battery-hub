//! table.js `DEVICES`, first run: the entries starting at lines 473-776 on upgrade-electron
//! (SteelSeries Arctis 1 .. ASUS ROG Claymore II, Azoth, Strix Scope), in table.js order.

use super::helpers::*;
use super::{Entry, Fields, Part, Partial, Rule, Step};

/// The Cloud Flight's 21 FF 05 voltage read (shared by the Kingston and the HP ids): a 15- or
/// 20-byte reply with the millivolts big-endian at bytes 3-4.
fn cloud_flight_step() -> Step {
    Step::new(pad(&[0x21, 0xff, 0x05], 20), |f: &[u8], _: u16, _: &Partial| {
        if f.len() != 15 && f.len() != 20 {
            return None;
        }
        let mv = (u32::from(f[3]) << 8) | u32::from(f[4]);
        if mv < 3000 {
            return None; // no live cell: another message, or no headset behind the dongle
        }
        Some(Fields::new(from_voltage(f64::from(mv), &CLOUD_FLIGHT_CURVE), mv > CLOUD_FLIGHT_CHARGING_MV).with_voltage(mv).into())
    })
}

/// JS `MC_HEADSET_BATTERY`: MCHOSE's "MC" headset protocol (V9 Pro 2, R9), as its M HUB web driver
/// (buildMCFrame, createReadBatteryCommand, parseBatteryResponse) and
/// fuyue521/Wireless-Device-Battery-Monitor-CN (tested on a V9 Pro 2) send it (issue #229):
///
/// ```text
/// 55 AA 01 00 01 00 01 0B                read battery: start, version, flags, length, type 00 01, 0x0B
/// 55 AA 01 .. .. 00 01 0B <on> <level>   <on> 0 = asleep; level bit 7 = charging
/// ```
///
/// The headset also pushes 55 AA .. 00 04 22 <on> <level>. A frame with the check flag set carries
/// an XOR byte after the body, which the parse doesn't need.
fn mc_headset_battery() -> Step {
    Step::new(pad(&[0x55, 0xaa, 0x01, 0x00, 0x01, 0x00, 0x01, 0x0b, 0x00], 64), |f, _, _| {
        if f.len() < 10 || f[0] != 0x55 || f[1] != 0xaa || f[5] != 0x00 {
            return None;
        }
        let reply = f[6] == 0x01 && f[7] == 0x0b;
        let pushed = f[6] == 0x04 && f[7] == 0x22;
        if !reply && !pushed {
            return None;
        }
        if f[8] == 0 {
            return Some(OFFLINE);
        }
        Some(Part::new(clamp_percent((f[9] & 0x7f).into()), f[9] & 0x80 != 0))
    })
}

pub(super) fn entries() -> Vec<Entry> {
    vec![
        // ---- Headsets ----
        Entry {
            channel: Some(vec![Rule::page(0xff43).usage(0x0202).interface(3)]),
            steps: vec![Step::new(vec![0x06, 0x12], |f, _, _| {
                if f.len() < 4 || f[0] != 0x06 || f[1] != 0x12 {
                    None
                } else if f[2] == 0x01 {
                    Some(OFFLINE)
                } else {
                    Some(Part::level(clamp_percent(f[3].into())))
                }
            })],
            ..Entry::new("SteelSeries Arctis 1", "headset", STEELSERIES, &[0x12b3, 0x12b6, 0x12d5, 0x12d7])
        },
        Entry {
            channel: Some(vec![Rule::page(0xff43).usage(0x0202).interface(5)]),
            steps: vec![arctis7_level()],
            ..Entry::new("SteelSeries Arctis 7", "headset", STEELSERIES, &[0x1252, 0x1260, 0x1280])
        },
        // The 2018 dongle keeps the last level while the headset is off, so the link is asked first:
        // 06 14 -> 06 14 03 = linked (Linux hid-steelseries, HaloBattery). A dongle that doesn't answer it
        // is read as before.
        Entry {
            family: Some("SteelSeries Arctis 7".into()),
            channel: Some(vec![Rule::page(0xff43).usage(0x0202).interface(5)]),
            steps: vec![
                Step::new(vec![0x06, 0x14], |f, _, _| {
                    if f.len() < 3 || f[0] != 0x06 || f[1] != 0x14 {
                        None
                    } else if f[2] == 0x03 {
                        Some(Part::empty())
                    } else {
                        Some(OFFLINE)
                    }
                })
                .with_timeout(600)
                .optional(),
                arctis7_level(),
            ],
            ..Entry::new("SteelSeries Arctis 7 (2018)", "headset", STEELSERIES, &[0x12ad])
        },
        Entry {
            channel: Some(vec![NOVA_CHANNEL]),
            steps: vec![Step::new(STATUS_REQUEST.to_vec(), |f, _, _| {
                if f.len() < 4 || f[0] != 0xb0 {
                    None
                } else if f[1] == 0x01 || f[1] == 0x02 {
                    Some(OFFLINE)
                } else {
                    Some(Part::new(scale(f[2].into(), 0.0, 4.0), f[3] == 0x01))
                }
            })],
            ..Entry::new("SteelSeries Arctis 7+", "headset", STEELSERIES, &[0x220e, 0x2212, 0x2216, 0x2236])
        },
        Entry {
            channel: Some(vec![Rule::any().interface(0)]),
            // AA 01 = linked. 55 is no status and 03 the last one kept, both with the headset off
            // (Linux hid-steelseries, Arctis-Sound-Manager arctis_9.yaml).
            steps: vec![Step::new(vec![0x00, 0x20], |f, _, _| {
                if f.len() < 5 {
                    None
                } else if f[0] == 0x55 || f[0] == 0x03 || (f[0] == 0xaa && f[1] != 0x01) {
                    Some(OFFLINE)
                } else if f[0] != 0xaa {
                    None
                } else if f[4] == 0xff {
                    Some(OFFLINE)
                } else {
                    Some(Part::new(scale(f[3].into(), 100.0, 154.0), f[4] == 0x01))
                }
            })],
            ..Entry::new("SteelSeries Arctis 9", "headset", STEELSERIES, &[0x12c2, 0x12c4])
        },
        // 2255 and 2264 are Nova 5X revisions in Arctis-Sound-Manager's nova_5.yaml (not seen by
        // anyone here yet).
        Entry {
            channel: Some(vec![NOVA_CHANNEL]),
            steps: vec![Step::new(STATUS_REQUEST.to_vec(), nova_wireless)],
            ..Entry::new("SteelSeries Arctis Nova 3P/5", "headset", STEELSERIES, &[0x2269, 0x226d, 0x2232, 0x2253, 0x2255, 0x2264])
        },
        Entry {
            channel: Some(vec![NOVA_CHANNEL]),
            steps: vec![Step::new(STATUS_REQUEST.to_vec(), nova7)],
            ..Entry::new(
                "SteelSeries Arctis Nova 7",
                "headset",
                STEELSERIES,
                // 22ab: the WoW edition after its update, in percent (GG's own spec, through Arctis-Sound-Manager)
                &[0x22ab, 0x2202, 0x2206, 0x223a, 0x2258, 0x227a, 0x227e, 0x229e, 0x22a1, 0x22a4, 0x22a5, 0x22a9, 0x22ad, 0x220a, 0x22a7, 0x2298],
            )
        },
        // Arctis Nova 4 and 4X: GG's own spec for the dongle, as Arctis-Sound-Manager writes it down: B0 <link: 3
        // on> <level 0-4> <1 charging, 2 plugged in, 3 on battery>. Owners' scans of 12f2 show the collection.
        // Not confirmed on hardware.
        Entry {
            channel: Some(vec![NOVA_CHANNEL]),
            steps: vec![Step::new(STATUS_REQUEST.to_vec(), |f, _, _| {
                if f.len() < 4 || f[0] != 0xb0 {
                    None
                } else if f[1] != 0x03 {
                    Some(OFFLINE)
                } else if f[2] > 4 {
                    None
                } else {
                    Some(Part::new(scale(f[2].into(), 0.0, 4.0), f[3] == 0x01))
                }
            })],
            ..Entry::new("SteelSeries Arctis Nova 4", "headset", STEELSERIES, &[0x12f2, 0x12f6])
        },
        // Arctis Pro Wireless, its base station's command collection (Linux hid-steelseries; an owner's Windows
        // log: 00 41 -> 04 02, 00 40 -> 02 00 = 50 %). The answers don't repeat the question: byte 1 is 02 for
        // the link (04 linked, 02 off) and 00 for the level (0-4). The level is stale while the headset is off,
        // so the link is asked first. No charging flag. Not confirmed on hardware here.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01).interface(0)]),
            steps: vec![
                Step::new(pad(&[0x00, 0x41, 0xaa], 33), |f, _, _| match f {
                    [0x04, 0x02, ..] => Some(Part::empty()),
                    [0x02, 0x02, ..] => Some(OFFLINE),
                    _ => None,
                }),
                Step::new(pad(&[0x00, 0x40, 0xaa], 33), |f, _, _| match f {
                    [level @ 0..=4, 0x00, ..] => Some(Part::level(level * 25)),
                    _ => None,
                }),
            ],
            ..Entry::new("SteelSeries Arctis Pro Wireless", "headset", STEELSERIES, &[0x1290])
        },
        // Issue #313: "Cannot write". On interface 4 the base station has two vendor collections:
        // 0xFFC0/0x0001 takes output report 6 and 0xFF00/0x0001 only report 7 (rigstats
        // SteelSeriesBaseStation.cs, read on hardware with GG's level; Wireless-Device-Battery-Monitor
        // #805), so 06 B0 goes to 0xFFC0 only, short, and hidapi pads it. The reply starts 06 B0: byte 6
        // the level 0-8, byte 15 01 off / 02 charging on the cable (HeadsetControl, Linux-Arctis-Manager).
        // 225d is a later revision. Not confirmed on hardware here.
        Entry {
            channel: Some(vec![Rule::page(0xffc0).usage(0x01).interface(4), Rule::page(0xffc0).interface(4)]),
            steps: vec![Step::new(vec![0x06, 0xb0], |f, _, _| {
                if f.len() < 16 || f[0] != 0x06 || f[1] != 0xb0 {
                    None
                } else if f[15] == 0x01 {
                    Some(OFFLINE)
                } else if f[6] > 8 || (f[6] == 0 && f[15] == 0) {
                    None
                } else {
                    Some(Part::new(scale(f[6].into(), 0.0, 8.0), f[15] == 0x02))
                }
            })],
            ..Entry::new("SteelSeries Arctis Nova Pro Wireless", "headset", STEELSERIES, &[0x12e0, 0x12e5, 0x225d])
        },
        Entry {
            steps: hyperx_alpha_steps(),
            ..Entry::new("HyperX Cloud Alpha Wireless", "headset", HP, &[0x098d])
        },
        // The same headset on its Kingston-era dongles (HeadsetControl and two more projects list both ids with
        // the same frames). Not confirmed on hardware.
        Entry {
            steps: hyperx_alpha_steps(),
            ..Entry::new("HyperX Cloud Alpha Wireless (Kingston)", "headset", KINGSTON, &[0x1743, 0x1765])
        },
        // 1749 is the Cloud Flight for PlayStation (franco314/hyperx-battery, on Windows; HyperHeadset #30).
        Entry {
            steps: vec![cloud_flight_step()],
            ..Entry::new("HyperX Cloud Flight", "headset", KINGSTON, &[0x16c4, 0x1723, 0x1749])
        },
        // The Cloud Flight under HP's vendor id (HyperHeadset #30: an owner's lsusb; the same code path there).
        Entry {
            steps: vec![cloud_flight_step()],
            ..Entry::new("HyperX Cloud Flight (HP)", "headset", HP, &[0x0e90])
        },
        // Issue #180. From windows-taskbar-battery PR #2 (tested on Windows against NGENUITY's level)
        // and nogenuity's classic.rs, which send the same bytes: report 06 with BB 02 at bytes 14-15;
        // the answer (report 0x0b, as the #180 scan saw on ff13) echoes BB 02 at bytes 2-3, level at 7.
        // 1718 is the Kingston-era Cloud II Wireless on the same protocol (HaloBattery #192,
        // HeadsetControl PR #519); 0b92 is only in HyperHeadset's list.
        Entry {
            channel: Some(vec![Rule::page(0xff13).usage(0x01)]),
            steps: vec![
                Step::new(
                    pad(&[0x06, 0x00, 0x02, 0x00, 0x9a, 0x00, 0x00, 0x68, 0x4a, 0x8e, 0x0a, 0x00, 0x00, 0x00, 0xbb, 0x02], 62),
                    |f, _, _| {
                        if f.len() < 8 || f[0] == 0x0a || f[2] != 0xbb || f[3] != 0x02 {
                            None
                        } else if f[7] == 0 || f[7] > 100 {
                            Some(OFFLINE)
                        } else {
                            Some(Part::level(f[7]))
                        }
                    },
                ),
                Step::new(
                    pad(&[0x06, 0x00, 0x02, 0x00, 0x9a, 0x00, 0x00, 0x68, 0x4a, 0x8e, 0x0a, 0x00, 0x00, 0x00, 0xbb, 0x03], 62),
                    |f, _, _| {
                        if f.len() < 5 || f[0] == 0x0a || f[2] != 0xbb || f[3] != 0x03 {
                            return None;
                        }
                        hyperx_charging(f[4])
                    },
                )
                .with_timeout(400)
                .optional(),
            ],
            ..Entry::new("HyperX Cloud Flight S", "headset", KINGSTON, &[0x16ea, 0x16eb, 0x1718, 0x0b92])
        },
        // From auto94's HyperX-Cloud-2-Battery-Monitor (MainForm.cpp, tested on the Core on Windows):
        // write 66 89, the reply carries the level at byte 4 (issues #117, #145). The Cloud III answers
        // on 0xFF13/0x0001; for the Core that project takes the collection with the highest usage.
        // 0fcc: other receiver (HaloBattery, HyperBatteryMonitor).
        Entry {
            channel: Some(vec![Rule::page(0xff13).usage(0x01)]),
            steps: hyperx_cloud3_steps(),
            ..Entry::new("HyperX Cloud III Wireless", "headset", HP, &[0x05b7, 0x0c9d, 0x0fcc])
        },
        // 0795 is the id it has while charging (HaloBattery #155, answers too); 069f is only in HyperHeadset.
        Entry {
            steps: hyperx_cloud3_steps(),
            ..Entry::new("HyperX Cloud II Core Wireless", "headset", HP, &[0x0995, 0x0795, 0x069f])
        },
        // Same project: 0c 02 03 01 00 06 on collection 0x01C0/0x0001, level at byte 6, 0xff while off
        // (issue #33). 02cc: HaloBattery #106, 89 % = NGENUITY.
        Entry {
            channel: Some(vec![Rule::page(0x01c0).usage(0x01)]),
            steps: vec![hyperx_01c0_level(), hyperx_01c0_charging()],
            ..Entry::new("HyperX Cloud III S Wireless", "headset", HP, &[0x06be, 0x02cc])
        },
        // Cloud Stinger 3 and CloudX Stinger 3 Wireless, the Cloud III S's exchange: PC receiver 01c6,
        // PlayStation 03c6 (an owner confirmed the level), Xbox 0dc5 (HyperBatteryMonitor). Charging only comes
        // as an event, so it stays unknown. Not confirmed on hardware here.
        Entry {
            channel: Some(vec![Rule::page(0x01c0).usage(0x01)]),
            steps: vec![hyperx_01c0_level()],
            ..Entry::new("HyperX Cloud Stinger 3 Wireless", "headset", HP, &[0x01c6, 0x03c6, 0x0dc5])
        },
        // Cloud MIX 2: the same level question (HyperBatteryMonitor, HyperHeadset; an owner's log). No charging
        // source. Not confirmed on hardware.
        Entry {
            channel: Some(vec![Rule::page(0x01c0).usage(0x01)]),
            steps: vec![hyperx_01c0_level()],
            ..Entry::new("HyperX Cloud MIX 2", "headset", HP, &[0x0fae])
        },
        Entry {
            channel: Some(vec![Rule::page(0xff90).usage(0x0303).interface(0)]),
            steps: vec![
                cloud2_step(0x02, cloud2_level, 52),
                cloud2_step(0x03, |f| Some(Part::charging(f[4] == 1)), 52),
            ],
            ..Entry::new("HyperX Cloud II Wireless", "headset", HP, &[0x0696])
        },
        // The HP-era Cloud II Wireless dongle 03f0:018b (issue #87): its 0xFF90/0x0303 collection is not
        // on interface 0 either, so the entry above never matched it (the owner's 2.0.11 scan said
        // "Driver: none"), and its reports are 20 bytes, as the scan's 06 FF BB frames show.
        // HyperHeadset (cloud_ii_wireless_dts.rs) lists 018B and asks 06 FF BB 02 in 20 bytes, level at
        // byte 7. The scan's frames were the headset's own mute and link messages, with no level. Not
        // confirmed yet.
        Entry {
            channel: Some(vec![Rule::page(0xff90).usage(0x0303)]),
            steps: vec![
                cloud2_step(0x02, cloud2_level, 20),
                cloud2_step(0x03, |f| Some(Part::charging(f[4] == 1)), 20),
            ],
            ..Entry::new("HyperX Cloud II Wireless (HP)", "headset", HP, &[0x018b])
        },
        // HyperX Cloud Flight 2 Wireless 03f0:0ac1 (issue #150). NGENUITY can't be read, so this
        // follows two projects that read it on the headset: HyperBatteryMonitor (CloudFlight2Device.cs)
        // asks 50 02 on 0xFF90/0xFF00 and gets 51 02 <percent> <1 = on its cable>; vigil-watt
        // (hyperx-cf2.md, measured against NGENUITY 3.1.0) saw the same 51 02 answer and FB 13 00
        // <percent> pushed at every 1 % step. The owner's scan caught the FB 0A link pushes on that
        // collection. The two disagree on what FB 0A 00 means, so it isn't used. The request is sent
        // short: Windows pads it to the collection's length. Not confirmed yet.
        Entry {
            channel: Some(vec![Rule::page(0xff90).usage(0xff00)]),
            steps: vec![Step::new(vec![0x50, 0x02], |f: &[u8], _: u16, _: &Partial| {
                if f.len() >= 4 && f[0] == 0x51 && f[1] == 0x02 && (1..=100).contains(&f[2]) {
                    Some(Part::new(f[2], f[3] == 1))
                } else if f.len() >= 4 && f[0] == 0xfb && f[1] == 0x13 && (1..=100).contains(&f[3]) {
                    Some(Part::level(f[3]))
                } else {
                    None
                }
            })],
            ..Entry::new("HyperX Cloud Flight 2 Wireless", "headset", HP, &[0x0ac1])
        },
        // Read like the Cloud II Wireless (auto94's HyperX-Cloud-2-Battery-Monitor, HyperHeadset), but
        // its 0xFF90/0x0303 collection is not on interface 0, so the Cloud II entry never matched it
        // (issue #206). HyperHeadset probes every interface on Windows for the same reason. Its reports
        // are 20 bytes long (the scan in #206 and HyperHeadset's packets), not 52.
        Entry {
            channel: Some(vec![Rule::page(0xff90).usage(0x0303)]),
            steps: vec![
                cloud2_step(0x02, cloud2_level, 20),
                cloud2_step(0x03, |f| Some(Part::charging(f[4] == 1)), 20),
            ],
            ..Entry::new("HyperX Cloud Stinger 2 Wireless", "headset", HP, &[0x0d93])
        },
        // Woken the way HeadsetControl does it without switching to software mode (which pops in the
        // headset): the receiver's firmware and a heartbeat, then a heartbeat to the headset.
        // On Windows (issue #514; HeadsetControl #657, #521) MI_04 FF42:0001 takes a 64-byte output
        // report with id 0x02 and FF42:0002 has none: the 65-byte 00 02 .. write those projects send
        // works on Linux only (the kernel drops the 00), so it is framed like the Virtuoso SE (issue
        // #99, on hardware). (upgrade-electron 441463a)
        // 2a03, 2a0f, 2a0c, 2a05, 2a12: Xbox and second ids of the same family in OpenLinkHub's devices.go.
        Entry {
            family: Some("Corsair Void Wireless v2".into()),
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![
                bragi_step(&[], BRAGI_RECEIVER, 0x13, |_| Some(Part::empty())),
                bragi_step(&[], BRAGI_RECEIVER, 0x12, |_| Some(Part::empty())),
                bragi_step(&[], BRAGI_HEADSET, 0x12, |_| Some(Part::empty())),
                bragi_step(&[], BRAGI_HEADSET, 0x0f, bragi_battery),
                // the answer doesn't name its property, so anything but 0-3 is another one's
                bragi_step(&[], BRAGI_HEADSET, 0x10, bragi_charge).with_timeout(600).optional(),
            ],
            // 2a1a: the HS80 v2 MAX (HaloBattery #783, 84 % on hardware), where property 10 followed the cable.
            // (upgrade-electron 45c0635)
            ..Entry::new(
                "Corsair Void Wireless v2, HS80 MAX, Virtuoso MAX",
                "headset",
                0x1b1c,
                &[0x2a08, 0x0a97, 0x2a02, 0x2a03, 0x2a0f, 0x2a0c, 0x2a05, 0x2a12, 0x2a1a],
            )
        },
        // Slipstream receivers (issue #46) relay to the mouse or keyboard behind them (target 0x09).
        // With several paired, this reads the first one only. 1b7f (Dark Core RGB Pro SE) and 1ba6 were
        // checked on hardware by HaloBattery; 1b81, 1b66, 1b65, 2b00 and 1b94 are the same dongles in
        // ckb-next and OpenLinkHub's tables.
        Entry {
            family: Some("Corsair wireless mice".into()),
            channel: Some(vec![Rule::page(0xff42)]),
            steps: vec![olh_step(BRAGI_HEADSET, 0x0f, bragi_battery)],
            fallback_steps: Some(vec![
                bragi_step(&[0x00], BRAGI_RECEIVER, 0x12, |_| Some(Part::empty())),
                bragi_step(&[0x00], BRAGI_HEADSET, 0x0f, bragi_battery),
            ]),
            ..Entry::new(
                "Corsair Slipstream receiver",
                "mouse",
                0x1b1c,
                &[0x1bdc, 0x1b7f, 0x1ba6, 0x1b81, 0x1b66, 0x1b65, 0x2b00, 0x1b94],
            )
        },
        // The K65 PLUS Wireless dongle (HaloBattery #154, on hardware: 01 02 00 e8 03 = 100 %). The
        // 0x0002 notice channel is never written.
        Entry {
            family: Some("Corsair wireless keyboards".into()),
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![olh_step(BRAGI_HEADSET, 0x0f, bragi_battery)],
            ..Entry::new("Corsair K65 PLUS Wireless (dongle)", "keyboard", 0x1b1c, &[0x2b07])
        },
        // Corsair wireless mice on their cable answer for themselves (target 0x08): OpenLinkHub's *WU
        // packages (m75WU and others). 1bb5 (M65 RGB Ultra Wireless) is checked on hardware by
        // HaloBattery #411; the others are the same packages in OpenLinkHub and ckb-next.
        Entry {
            family: Some("Corsair wireless mice".into()),
            wired: true,
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![olh_step(BRAGI_RECEIVER, 0x0f, bragi_battery)],
            fallback_steps: Some(vec![bragi_step(&[0x00], BRAGI_RECEIVER, 0x0f, bragi_battery)]),
            ..Entry::new(
                "Corsair wireless mice (cable)",
                "mouse",
                0x1b1c,
                &[
                    0x1bb5, 0x1bd6, 0x1b80, 0x1b7e, 0x1b4c, 0x1b5e, 0x1bb8, 0x1bdb, 0x2b22, 0x1bf1, 0x2b08, 0x1bf2, 0x1bb2, 0x2b32, 0x2b2e,
                    0x1b98,
                ],
            )
        },
        // NIGHTSWORD v2 on its cable: OpenLinkHub nightswordv2WU sends the SABRE v3 PRO cable's
        // Slipstream V2 frame (512-byte reports there; hidapi pads the 65-byte write). Level in tenths
        // at bytes 5-6.
        Entry {
            family: Some("Corsair wireless mice".into()),
            wired: true,
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x00, 0x00, 0x01, 0x01, 0x02, 0x0f], 65), slipstream_v2(0x00, bragi_battery))],
            ..Entry::new("Corsair NIGHTSWORD v2 (cable)", "mouse", 0x1b1c, &[0x2b1c])
        },
        // Slipstream v2 receiver 2b1b (VANGUARD 96, VANGUARD AIR 99, NIGHTSWORD v2), read on hardware by HaloBattery
        // (#729: 01 00 01 02 00 b4 00 = 18 %). 2b3c is a second one in Corsair's own web hub. It goes silent
        // while the device is on its cable. Not confirmed on hardware here. (upgrade-electron 45c0635)
        Entry {
            family: Some("Corsair VANGUARD".into()),
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![
                Step::new(pad(&[0x00, 0x01, 0x01, 0x01, 0x02, 0x0f], 65), slipstream_v2(0x01, bragi_battery)),
                Step::new(pad(&[0x00, 0x01, 0x01, 0x01, 0x02, 0x10], 65), slipstream_v2(0x01, bragi_charge)).with_timeout(600).optional(),
            ],
            ..Entry::new("Corsair Slipstream v2 receiver", "keyboard", 0x1b1c, &[0x2b1b, 0x2b3c])
        },
        // VANGUARD 96 on its cable: 00 00 01 00 02 0F, answered with 00 where the receiver has 01 (HaloBattery #729:
        // 00 00 00 02 00 e8 03 = 100 %). The AIR 99 (2b21) is asked with session 1 in OpenLinkHub, the fallback.
        // Its reports are longer than 65 bytes; hidapi pads the write.
        Entry {
            wired: true,
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vanguard_cable(0x00),
            fallback_steps: Some(vanguard_cable(0x01)),
            ..Entry::new("Corsair VANGUARD (cable)", "keyboard", 0x1b1c, &[0x2b0f, 0x2b21])
        },
        // K57 RGB Wireless on its receiver (BatteryTray's captured frames: 01 02 00 e8 03 = 100 %, property 10 = 03
        // full); the keyboard on its cable is 1b6e, in the entry below.
        Entry {
            family: Some("Corsair wireless keyboards".into()),
            channel: Some(vec![Rule::page(0xff42)]),
            steps: vec![
                olh_step(BRAGI_HEADSET, 0x0f, bragi_battery),
                olh_step(BRAGI_HEADSET, 0x10, bragi_charge).with_timeout(600).optional(),
            ],
            ..Entry::new("Corsair K57 RGB Wireless", "keyboard", 0x1b1c, &[0x1b62])
        },
        // Corsair wireless keyboards on their cable (OpenLinkHub k70coretklWU, k100airWU, k70pmWU and
        // the K65 PLUS and MAKR 75 packages): target 0x08. 1b6e K57, 1bd3 the K70 PRO MINI's second id.
        Entry {
            family: Some("Corsair wireless keyboards".into()),
            wired: true,
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![olh_step(BRAGI_RECEIVER, 0x0f, bragi_battery)],
            fallback_steps: Some(vec![bragi_step(&[0x00], BRAGI_RECEIVER, 0x0f, bragi_battery)]),
            ..Entry::new(
                "Corsair wireless keyboards (cable)",
                "keyboard",
                0x1b1c,
                &[0x2b02, 0x2b10, 0x2b11, 0x2b23, 0x1bab, 0x1bb6, 0x2b04, 0x1b6e, 0x1bd3],
            )
        },
        // 0x0a40 is a Virtuoso SE receiver HeadsetControl doesn't list yet (issue #99); its scan shows
        // the same Bragi replies. 0a6b: the HS80 RGB Wireless receiver (HaloBattery, from
        // ST1CKEL/HS80_Control); 0a3f: the Virtuoso SE on its USB cable (OpenLinkHub virtuosoSEWU),
        // which, like 0a3d, answers on 0x09 (HeadsetControl corsair_virtuoso_xt resolveTarget). 0a42, 0a44: the
        // first Virtuoso RGB Wireless; 0a73: the HS80 RGB's second receiver (OpenLinkHub, BatteryTray). Not
        // confirmed on hardware. (upgrade-electron 45c0635)
        Entry {
            family: Some("Corsair HS80 RGB, Virtuoso XT".into()),
            channel: Some(vec![Rule::page(0xff42).usage(0x01)]),
            steps: vec![bragi_step(&[], BRAGI_HEADSET, 0x0f, bragi_battery)],
            ..Entry::new("Corsair Virtuoso SE and XT", "headset", 0x1b1c, &[0x0a3e, 0x0a3d, 0x0a40, 0x0a64, 0x0a6b, 0x0a3f, 0x0a42, 0x0a44, 0x0a73])
        },
        Entry {
            channel: Some(vec![Rule::page(0xffc5).usage(0x01).interface(3)]),
            steps: vec![Step::new(vec![0xc9, 0x64], |f, _, _| {
                if f.len() < 5 || f[0] != 100 {
                    return None;
                }
                if f[4] == 0 {
                    return Some(OFFLINE);
                }
                Some(Part::new(clamp_percent((f[2] & 0x7f).into()), f[4] == 4 || f[4] == 5))
            })],
            ..Entry::new(
                "Corsair Void and Virtuoso",
                "headset",
                0x1b1c,
                &[
                    0x1b1c, 0x1b27, 0x0a14, 0x0a16, 0x0a17, 0x0a1d, 0x0a1a, 0x1b2a, 0x1b23, 0x1b29, 0x0a55, 0x0a51, 0x0a52, 0x0a38, 0x0a4f,
                    0x0a2b, 0x0a75, 0x0a56,
                ],
            )
        },
        Entry {
            channel: Some(vec![Rule::page(0xff90).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x55, 0x65, 0x01], 64), mchose_status)],
            ..Entry::new("MCHOSE X9", "headset", 0x3837, &[0x6045])
        },
        // MCHOSE V9 Turbo (3837:600d, issue #442): the V9 Turbo+'s M HUB read (55 65 01 on FF90). The
        // owner's scan has 55 65 32 02 at 50 % and 55 65 00 1a asleep; Wireless-Device-Battery-Monitor
        // (mchose_x9.rs, via HaloBattery #193/#215) reads 600D the same way, 60 % as M HUB showed. M HUB
        // itself was not reachable to re-read. Not confirmed on hardware here.
        Entry {
            channel: Some(vec![Rule::page(0xff90).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x55, 0x65, 0x01], 64), mchose_status)],
            ..Entry::new("MCHOSE V9 Turbo", "headset", 0x3837, &[0x600d])
        },
        // Misiom Aries Pro (Actions, 39a5:3d21, issue #532): O HUB 1.2.2's ariesProBattery.js opens the
        // FF90/0001 collection, writes 55 70 in 64 bytes and takes the first 64-byte answer that starts
        // 55 70: byte 2 is the level, over 100 is refused. It has no charging or off state. Only this
        // request goes to FF90; FF82 is never touched. Not confirmed on hardware yet. (upgrade-electron 98ad2f5)
        Entry {
            channel: Some(vec![Rule::page(0xff90).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x55, 0x70], 64), |f, _, _| {
                (f.len() >= 3 && f[0] == 0x55 && f[1] == 0x70 && (1..=100).contains(&f[2])).then(|| Part::level(f[2]))
            })],
            ..Entry::new("Misiom Aries Pro", "headset", 0x39a5, &[0x3d21])
        },
        // AULA A700 (C-Media dongle, issues #519, #520): AULA Hub 2.3.39's C-Media Xear Service
        // (CmXearService.exe, battery.rs) writes report 55 65 01 to the headset and reads 55 65 <level>
        // <status>: 2 on battery, 3 charging, 4 full (AULA's UI counts both as charging), 1A
        // disconnected. The owner's scan has 55 65 50 02 (80 %, as the generic reader showed) and
        // 55 65 00 1a, sent by the headset on its own. AULA's own lists name the A700 001f; AULA Hub
        // matches it by name, so 0001 counts only with the name. Not confirmed on hardware yet.
        Entry {
            product: Some(super::re(r"(?i)A700")),
            channel: Some(vec![Rule::page(0xff90).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x55, 0x65, 0x01], 64), |f, p, r| {
                let part = mchose_status(f, p, r)?;
                if part != OFFLINE && f[3] == 4 {
                    return Some(Part::new(clamp_percent(f[2].into()), true));
                }
                Some(part)
            })],
            ..Entry::new("AULA A700", "headset", 0x38a6, &[0x0001, 0x001f])
        },
        // MCHOSE's "MC" headset protocol (mc_headset_battery above; issue #229).
        Entry {
            channel: Some(vec![Rule::page(0xff07).usage(0x0222)]),
            steps: vec![mc_headset_battery()],
            ..Entry::new("MCHOSE V9 Pro 2", "headset", 0x3837, &[0x6011])
        },
        // MCHOSE R9 (3837:6013, issue #386): M HUB lists it next to the V9 Pro 2 as an MC-protocol
        // headset (MC_HEADSET_MODEL_KEYS, report 0x55, READ_BATTERY 0x0B, battery push 04 22). Its
        // owner's scan has both: 01 0B 01 4B and 04 22 01 4B (75 %, the headset at about 80 %), and
        // 04 22 00 FF while asleep.
        Entry {
            channel: Some(vec![Rule::page(0xff07).usage(0x0222)]),
            steps: vec![mc_headset_battery()],
            ..Entry::new("MCHOSE R9", "headset", 0x3837, &[0x6013])
        },
        // HeadsetControl logitech_astro_a50_gen4 (issue #35): one reply per request, 02 STATUS LEN
        // PAYLOAD, status 0x02 = ok with payload. The base keeps the last level after the headset is
        // off, so the link (0x54, bit 1) is asked first. Battery 0x7c: bit 7 charging, the rest percent.
        // The replies don't say which request they answer, and a late link reply (02 02 01 02) read as
        // the battery showed 2 % now and then (issue #266), so a battery of 3 % or less isn't taken.
        Entry {
            channel: Some(vec![Rule::page(0xff32).usage(0x74)]),
            steps: vec![
                Step::new(pad(&[0x02, 0x54, 0x00], 64), |f, _, _| {
                    if f.len() < 4 || f[0] != 0x02 || f[1] != 0x02 {
                        None
                    } else if f[3] & 0x02 != 0 {
                        Some(Part::empty())
                    } else {
                        Some(OFFLINE)
                    }
                }),
                Step::new(pad(&[0x02, 0x7c, 0x00], 64), |f, _, _| {
                    if f.len() < 4 || f[0] != 0x02 || f[1] != 0x02 || (f[3] & 0x7f) <= 3 {
                        None
                    } else {
                        Some(Part::new(clamp_percent((f[3] & 0x7f).into()), f[3] & 0x80 != 0))
                    }
                }),
            ],
            // 002d and 002a are the Xbox edition's ids (WDBM astro.cpp, the same code), not confirmed on hardware.
            ..Entry::new("Astro A50 Gen 4", "headset", 0x9886, &[0x002c, 0x002d, 0x002a])
        },
        // HeadsetControl logitech_astro_a50 (Gen 5 base, issue #53): 02 0c LEN 00 CMD HANDLE ...;
        // battery is CMD 0x06, reply byte 6 = percent, byte 8 = docked/charging. Matched on CMD.
        Entry {
            channel: Some(vec![Rule::page(0xff32)]),
            steps: vec![Step::new(pad(&[0x02, 0x0c, 0x03, 0x00, 0x06, 0x0c], 64), |f, _, _| {
                // length 3 is our own question handed back
                if f.len() < 9 || f[0] != 0x02 || f[1] != 0x0c || f[2] <= 3 || f[4] != 0x06 || f[6] > 100 {
                    None
                } else {
                    Some(Part::new(f[6], f[8] != 0))
                }
            })],
            // 0b0b is the A50 X: an owner read 95 % on Windows, as G HUB, and charging on the dock (HaloBattery #793).
            ..Entry::new("Astro A50 Gen 5, A50 X", "headset", LOGITECH, &[0x0b1c, 0x0b0b])
        },
        // MCHOSE keyboards on the 3837:3033 2.4G receiver (G75 V2, G87 V2, K87S, K99 V3; issue #50).
        // From MCHOSE's own web driver (M HUB, mchose.com.cn, the CZ SDK "glw" family): an unnumbered
        // 64-byte report on the collection with no usage, 55 <command> 00 <sum of the next four> <size>
        // <offset lo hi> 00. Command 5 reads the func config (getFuncConfig, offset 64 x profile): its
        // byte 32 (40 in the reply, which starts aa 05) is rf_battery in the low 7 bits and isCharging in
        // the top bit (getFuncConfigStructByData). Command 4, asked before 2026-12-01, is the base info,
        // which holds no battery. Profile 0 is read, as Wireless-Device-Battery-Monitor does (checked
        // there on a G75 V2 on this receiver). Not confirmed on hardware here.
        Entry {
            channel: Some(vec![Rule::page(0x01).no_usage()]),
            steps: vec![Step::new(pad(&[0x00, 0x55, 0x05, 0x00, 0x38, 0x38, 0x00, 0x00, 0x00], 65), |f, _, _| {
                if f.len() < 41 || f[0] != 0xaa || f[1] != 0x05 || f[5] != 0 || f[6] != 0 || (f[40] & 0x7f) == 0 {
                    None
                } else {
                    Some(Part::new(clamp_percent((f[40] & 0x7f).into()), f[40] & 0x80 != 0))
                }
            })],
            ..Entry::new("MCHOSE G75 V2, G87 V2, K87S, K99 V3 (2.4G)", "keyboard", 0x3837, &[0x3033])
        },
        // ASUS ROG Claymore II (issue #212), as G-Helper reads it (seerge/g-helper, ClaymoreII.cs; an
        // owner's log in its issue #5482): unnumbered output 12 01 on interface 1 (0xFF00/0x0001). The
        // reply, without the report id, is 12 01 .. .. .. <percent> .. .. <charging>; FF AA means asleep.
        // Only 12 01 is sent: G-Helper's other commands on this keyboard change its settings.
        // The same 12 01 reads ROG keyboards G-Helper lists with a battery (AsusKeyboard.cs,
        // Models/Azoth.cs, StrixScopeII.cs, StrixScopeRX.cs); HaloBattery confirmed it on an Azoth and an
        // Azoth X: Azoth 1a83 / its dongle 1a85, Azoth X 1c24 / 1c25, Azoth Extreme 1b3f and SE 1cef,
        // Strix Scope II 96 Wireless 1aae, Scope II 96 RX 1b78, Scope RX TKL Wireless 1a07.
        Entry {
            channel: Some(vec![Rule::page(0xff00).usage(0x01)]),
            steps: vec![Step::new(pad(&[0x00, 0x12, 0x01], 65), |f, _, _| asus_keyboard(f, 5))],
            ..Entry::new(
                "ASUS ROG Claymore II, Azoth, Strix Scope",
                "keyboard",
                0x0b05,
                &[0x196b, 0x1a83, 0x1a85, 0x1c24, 0x1c25, 0x1b3f, 0x1cef, 0x1aae, 0x1b78, 0x1a07],
            )
        },
    ]
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::super::{find, find_in, Request, UsageRule};
    use super::*;
    use crate::device::{test_device, Channel};
    use crate::drivers::tabled::channels_for;
    use crate::LogicalDevice;

    fn dev(vendor_id: u16, product_id: u16) -> LogicalDevice {
        test_device(vendor_id, product_id, "", &[])
    }

    /// test/*.test.js `entry(vendorId, productId)` = `table.find(...)`.
    fn entry(vendor_id: u16, product_id: u16) -> &'static Entry {
        find(&dev(vendor_id, product_id)).unwrap_or_else(|| panic!("no entry for {vendor_id:04x}:{product_id:04x}"))
    }

    fn frame(bytes: &[u8]) -> Vec<u8> {
        pad(bytes, 64)
    }

    fn none() -> Partial {
        Partial::default()
    }

    fn req(step: &Step) -> Vec<u8> {
        step.request.build(&none()).expect("a request")
    }

    fn parse(step: &Step, f: &[u8]) -> Option<Part> {
        (step.parse)(f, 0, &none())
    }

    fn offline(p: Option<Part>) -> bool {
        p.is_some_and(|p| p.is_offline())
    }

    // test/check-1217.test.js 'AULA A700 (C-Media 38a6:0001): AULA Hub's 55 65 01, 55 65 <level>
    // <status>, 1A off, 4 full (#519)'
    #[test]
    fn aula_a700_asks_55_65_01_and_counts_full_as_charging() {
        let ch = [(0xff90, 0x01), (0xff21, 0x01)];
        let e = find(&test_device(0x38a6, 0x0001, "AULA-A700", &ch)).expect("the A700");
        assert_eq!(e.name, "AULA A700");
        assert!(find(&test_device(0x38a6, 0x0001, "Other Headset", &ch)).is_none());
        let step = &e.steps[0];
        let r = req(step);
        assert_eq!((&r[..4], r.len()), (&[0x55, 0x65, 0x01, 0x00][..], 64));
        assert_eq!(parse(step, &frame(&[0x55, 0x65, 0x50, 0x02])), Some(Part::new(80, false)), "the owner's frame");
        assert_eq!(parse(step, &frame(&[0x55, 0x65, 0x40, 0x03])), Some(Part::new(64, true)));
        assert_eq!(parse(step, &frame(&[0x55, 0x65, 0x64, 0x04])), Some(Part::new(100, true)));
        assert!(offline(parse(step, &frame(&[0x55, 0x65, 0x00, 0x1a]))));
        assert_eq!(parse(step, &frame(&[0x55, 0x65, 0x00, 0x20])), None);
        assert!(crate::unconfirmed::IDS.contains(&"38a6:0001") && crate::unconfirmed::IDS.contains(&"38a6:001f"));
    }

    // test/check-1217.test.js 'Misiom Aries Pro 39a5:3d21: O HUB's 55 70 on FF90, level at byte 2 (#532)'
    #[test]
    fn misiom_aries_pro_asks_55_70_on_ff90_level_at_byte_2() {
        let e = find(&test_device(0x39a5, 0x3d21, "", &[(0xff90, 0x01), (0xff82, 0x01)])).expect("the Aries Pro");
        assert_eq!(e.name, "Misiom Aries Pro");
        let step = &e.steps[0];
        let r = req(step);
        assert_eq!((&r[..3], r.len()), (&[0x55, 0x70, 0x00][..], 64));
        assert_eq!(parse(step, &frame(&[0x55, 0x70, 0x50])), Some(Part::level(80)));
        assert_eq!(parse(step, &frame(&[0x55, 0x70, 0x65])), None);
        assert_eq!(parse(step, &frame(&[0x55, 0x65, 0x50])), None);
        assert!(crate::unconfirmed::IDS.contains(&"39a5:3d21"));
    }

    // test/mchose-r9.test.js: frames from the owner's scan (issue #386), padded to 64 bytes
    #[test]
    fn mchose_r9_reads_the_mc_battery_frames() {
        let hex = |s: &str| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        let frame = |s: &str| pad(&hex(s), 64);
        let dev = test_device(0x3837, 0x6013, "MCHOSE R9", &[(0xff07, 0x0222), (0x000c, 1), (0x000b, 5)]);
        let e = crate::drivers::table::find(&dev).unwrap();
        assert_eq!(e.name, "MCHOSE R9");
        let ch = e.channel.as_ref().unwrap();
        assert_eq!((ch.len(), ch[0].usage_page, ch[0].usage), (1, Some(0xff07), UsageRule::Is(0x0222)));
        assert_eq!(req(&e.steps[0])[..9], [0x55, 0xaa, 0x01, 0x00, 0x01, 0x00, 0x01, 0x0b, 0x00]);
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let s = &e.steps[0];
        assert_eq!(parse(s, &frame("55aa01010300010b014b42")), Some(Part::new(75, false)));
        assert_eq!(parse(s, &frame("55aa010103000422014b6e")), Some(Part::new(75, false)));
        assert!(offline(parse(s, &frame("55aa01010300042200ffdb"))));
        assert_eq!(parse(s, &frame("55aa01010200010c000e")), None, "the EQ mode frame");
        assert_eq!(parse(s, &frame("55aa010106000600800000001899")), None, "the firmware frame");
    }

    #[test]
    fn every_entry_is_found_for_each_of_its_ids() {
        let mine = entries();
        assert_eq!(mine.len(), 45);
        assert_eq!(mine[0].name, "SteelSeries Arctis 1");
        assert_eq!(mine[44].name, "ASUS ROG Claymore II, Azoth, Strix Scope");
        for e in &mine {
            assert!(!e.steps.is_empty() && !e.kind.is_empty(), "{}", e.name);
            for s in e.steps.iter().chain(e.fallback_steps.iter().flatten()) {
                assert!(matches!(&s.request, Request::Bytes(b) if !b.is_empty()), "{}", e.name);
            }
            for &pid in &e.product_ids {
                // The first entries of the table: nothing earlier can shadow these. An entry matched
                // on its name (the AULA A700, 8dec3be) is looked for under that name.
                let d = test_device(e.vendor_id, pid, if e.product.is_some() { &e.name } else { "" }, &[]);
                assert_eq!(find_in(&mine, &d).unwrap().name, e.name, "{:04x}:{pid:04x}", e.vendor_id);
                assert_eq!(find(&d).unwrap().name, e.name, "{:04x}:{pid:04x}", e.vendor_id);
            }
        }
    }

    // protocols.test.js 'no product id is claimed twice in the device table' (within this run)
    #[test]
    fn no_product_id_is_claimed_twice() {
        let mut seen = std::collections::HashSet::new();
        for e in entries() {
            for pid in e.product_ids {
                assert!(seen.insert((e.vendor_id, pid)), "{}:{pid:04x}", e.vendor_id);
            }
        }
    }

    #[test]
    fn arctis_1_7_and_7_plus() {
        let a1 = &entry(0x1038, 0x12b3).steps[0];
        assert_eq!(req(a1), vec![0x06, 0x12]);
        assert_eq!(parse(a1, &[0x06, 0x12, 0x00, 77]), Some(Part::level(77)));
        assert!(offline(parse(a1, &[0x06, 0x12, 0x01, 77])));
        assert_eq!(parse(a1, &[0x06, 0x12, 0x00]), None);
        assert_eq!(entry(0x1038, 0x12b3).channel.as_ref().unwrap()[0].interface, Some(3));
        let a7 = &entry(0x1038, 0x1252).steps[0];
        assert_eq!(req(a7), vec![0x06, 0x18]);
        assert_eq!(parse(a7, &[0x06, 0x18, 150]), Some(Part::level(100)));
        assert_eq!(parse(a7, &[0x06, 0x18]), None);
        let plus = &entry(0x1038, 0x220e).steps[0];
        assert_eq!(req(plus), vec![0x00, 0xb0]);
        assert_eq!(parse(plus, &frame(&[0xb0, 3, 3, 1])), Some(Part::new(75, true)));
        assert_eq!(parse(plus, &frame(&[0xb0, 3, 2, 0])), Some(Part::new(50, false)));
        assert!(offline(parse(plus, &frame(&[0xb0, 1, 3, 1]))));
    }

    // protocols.test.js 'Arctis Nova 7 reads levels and percent by model, and knows when the headset is off'
    #[test]
    fn arctis_nova_7_reads_levels_and_percent_by_model() {
        let p = &entry(0x1038, 0x2202).steps[0].parse;
        assert_eq!(p(&frame(&[0xb0, 3, 3, 3]), 0x2202, &none()), Some(Part::new(75, false)));
        assert_eq!(p(&frame(&[0xb0, 3, 0x64, 1]), 0x227e, &none()), Some(Part::new(100, true)));
        assert_eq!(p(&frame(&[0xb0, 3, 41, 3]), 0x227e, &none()), Some(Part::new(41, false)));
        assert!(offline(p(&frame(&[0xb0, 0, 0, 0]), 0x2202, &none())));
    }

    // protocols.test.js 'Arctis 9 maps its raw range onto a percentage'
    #[test]
    fn arctis_9_maps_its_raw_range_onto_a_percentage() {
        let s = &entry(0x1038, 0x12c2).steps[0];
        assert_eq!(req(s), vec![0x00, 0x20]);
        assert_eq!(parse(s, &frame(&[0xaa, 1, 0, 0x64, 0])), Some(Part::new(0, false)));
        assert_eq!(parse(s, &frame(&[0xaa, 1, 0, 0x9a, 1])), Some(Part::new(100, true)));
        assert_eq!(parse(s, &frame(&[0xaa, 1, 0, 0x7f, 1])).unwrap().fields().unwrap().charging, Some(true));
        assert!(offline(parse(s, &frame(&[0xaa, 1, 0, 0x7f, 0xff]))));
    }

    // headsets-2026-11-27.test.js 'HyperX, Corsair and SteelSeries ids join their families'
    #[test]
    fn hyperx_corsair_and_steelseries_ids_join_their_families() {
        assert_eq!(entry(0x0951, 0x1718).name, "HyperX Cloud Flight S");
        assert_eq!(entry(0x0951, 0x1749).name, "HyperX Cloud Flight");
        assert_eq!(entry(0x03f0, 0x0795).name, "HyperX Cloud II Core Wireless");
        assert_eq!(entry(0x03f0, 0x0fcc).name, "HyperX Cloud III Wireless");
        assert_eq!(entry(0x03f0, 0x02cc).name, "HyperX Cloud III S Wireless");
        assert_eq!(entry(0x03f0, 0x0e90).name, "HyperX Cloud Flight (HP)");
        assert_eq!(entry(0x1b1c, 0x0a6b).name, "Corsair Virtuoso SE and XT");
        assert_eq!(entry(0x1038, 0x2255).name, "SteelSeries Arctis Nova 3P/5");
    }

    // recheck-1201.test.js 'Arctis Nova Pro Wireless: only a 06 B0 reply on the 0xFFC0 collection counts'
    #[test]
    fn arctis_nova_pro_wireless_only_a_06_b0_reply_on_the_ffc0_collection_counts() {
        let nova = entry(0x1038, 0x12e0);
        let rules = nova.channel.as_ref().unwrap();
        assert!(rules.iter().all(|r| r.usage_page == Some(0xffc0) && r.interface == Some(4)), "never the report-7 collection");
        assert_eq!(rules[0].usage, UsageRule::Is(0x01));
        assert_eq!(rules[1].usage, UsageRule::Any);
        let step = &nova.steps[0];
        assert_eq!(req(step), vec![0x06, 0xb0], "short; hidapi pads it");
        let reply = |level: u8, state: u8| {
            let mut f = frame(&[0x06, 0xb0]);
            f[6] = level;
            f[15] = state;
            f
        };
        assert_eq!(parse(step, &reply(4, 0x08)), Some(Part::new(50, false)));
        assert_eq!(parse(step, &reply(8, 0x02)), Some(Part::new(100, true)));
        assert!(offline(parse(step, &reply(4, 0x01))));
        assert_eq!(parse(step, &reply(9, 0x08)), None);
        let mut other = reply(4, 0x08);
        other[0] = 0x07;
        other[1] = 0x25;
        assert_eq!(parse(step, &other), None, "a pushed 07 25 frame is not the answer");
        assert_eq!(parse(step, &reply(4, 0x08)[..15]), None, "short frame");
    }

    // protocols.test.js 'HyperX Cloud Alpha Wireless needs all three answers' and
    // 'HyperX Cloud Alpha Wireless: a level of 0 is not a reading'
    #[test]
    fn hyperx_cloud_alpha_wireless() {
        let steps = &entry(0x03f0, 0x098d).steps;
        let (link, charge, level) = (&steps[0], &steps[1], &steps[2]);
        assert_eq!(req(link), pad(&[0x21, 0xbb, 0x03], 31));
        assert!(offline(parse(link, &frame(&[0x21, 0xbb, 0x03, 0x01]))));
        assert_eq!(parse(link, &frame(&[0x21, 0xbb, 0x03, 0x02])), Some(Part::empty()));
        assert_eq!(parse(charge, &frame(&[0x21, 0xbb, 0x0c, 0x01])), Some(Part::charging(true)));
        assert_eq!(parse(level, &frame(&[0x21, 0xbb, 0x0b, 66])), Some(Part::level(66)));
        assert_eq!(parse(level, &frame(&[0x21, 0xbb, 0x0c, 66])), None);
        let charging = |c: bool| Partial { charging: Some(c), ..Default::default() };
        assert!(offline((level.parse)(&frame(&[0x21, 0xbb, 0x0b, 0]), 0x098d, &charging(false))));
        assert_eq!((level.parse)(&frame(&[0x21, 0xbb, 0x0b, 0]), 0x098d, &charging(true)), Some(Part::empty()));
        assert!(offline((level.parse)(&frame(&[0x21, 0xbb, 0x0b, 0]), 0x098d, &none())), "charging unknown");
    }

    #[test]
    fn hyperx_cloud_flight_reads_the_voltage() {
        for (v, p) in [(0x0951, 0x16c4), (0x03f0, 0x0e90)] {
            let s = &entry(v, p).steps[0];
            assert_eq!(req(s), pad(&[0x21, 0xff, 0x05], 20));
            let reply = |mv: u32, len: usize| pad(&[0x21, 0xff, 0x05, (mv >> 8) as u8, (mv & 0xff) as u8], len);
            assert_eq!(parse(s, &reply(3975, 20)), Some(Fields::new(100, false).with_voltage(3975).into()));
            assert_eq!(parse(s, &reply(3850, 15)), Some(Fields::new(65, false).with_voltage(3850).into()));
            assert_eq!(parse(s, &reply(0x100c, 20)), Some(Fields::new(100, true).with_voltage(0x100c).into()));
            assert_eq!(parse(s, &reply(0x100b, 20)).unwrap().fields().unwrap().charging, Some(false));
            assert_eq!(parse(s, &reply(3850, 64)), None, "only 15- or 20-byte replies");
            assert_eq!(parse(s, &[]), None);
        }
    }

    // protocols.test.js 'HyperX Cloud Flight S asks BB 02 and reads byte 7 of the echo'
    #[test]
    fn hyperx_cloud_flight_s_asks_bb_02_and_reads_byte_7_of_the_echo() {
        let step = &entry(0x0951, 0x16ea).steps[0];
        let r = req(step);
        assert_eq!(r[..17], [0x06, 0x00, 0x02, 0x00, 0x9a, 0x00, 0x00, 0x68, 0x4a, 0x8e, 0x0a, 0x00, 0x00, 0x00, 0xbb, 0x02, 0x00]);
        assert_eq!(r.len(), 62);
        assert_eq!(parse(step, &frame(&[0x0b, 0, 0xbb, 0x02, 0, 0, 0, 73])), Some(Part::level(73)));
        assert_eq!(parse(step, &frame(&[0x0b, 0, 0xbb, 0x03, 1, 0, 0, 0])), None);
        assert_eq!(parse(step, &frame(&[0x0a, 0, 0xbb, 0x02, 0, 0, 0, 73])), None);
        assert!(offline(parse(step, &frame(&[0x0b, 0, 0xbb, 0x02, 0, 0, 0, 0]))));
        assert!(offline(parse(step, &frame(&[0x0b, 0, 0xbb, 0x02, 0, 0, 0, 101]))));
    }

    // protocols.test.js 'HyperX Cloud III, Cloud II Core and Cloud III S read the way auto94 documents'
    #[test]
    fn hyperx_cloud_iii_cloud_ii_core_and_cloud_iii_s() {
        let iii = &entry(0x03f0, 0x05b7).steps[0];
        let r = req(iii);
        assert_eq!(r[..3], [0x66, 0x89, 0x00]);
        assert_eq!(r.len(), 52);
        assert_eq!(parse(iii, &frame(&[0x66, 0x89, 0, 0, 72])), Some(Part::level(72)));
        assert_eq!(parse(iii, &frame(&[0x66, 0x0d, 0x0f, 0x53, 0x49])), None);
        assert!(offline(parse(&entry(0x03f0, 0x0995).steps[0], &frame(&[0x66, 0x89, 0, 0, 0xff]))));
        let s = &entry(0x03f0, 0x06be).steps[0];
        assert_eq!(req(s)[..6], [0x0c, 0x02, 0x03, 0x01, 0x00, 0x06]);
        assert_eq!(req(s).len(), 52);
        assert_eq!(parse(s, &frame(&[0x0c, 0x02, 0x03, 0x01, 0x00, 0x06, 40])), Some(Part::level(40)));
        assert!(offline(parse(s, &frame(&[0x0c, 0x02, 0x03, 0x01, 0x00, 0x06, 0xff]))));
        // #206: its collection is not on interface 0, and its reports are 20 bytes
        let stinger = entry(0x03f0, 0x0d93);
        assert_eq!(stinger.name, "HyperX Cloud Stinger 2 Wireless");
        assert_eq!(stinger.channel.as_ref().unwrap()[0].interface, None);
        assert_eq!(req(&stinger.steps[0]).len(), 20);
        let reply = [0x06, 0xff, 0xbb, 0x02, 0, 0, 0, 87, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse(&stinger.steps[0], &reply), Some(Part::level(87)));
        assert_eq!(entry(0x03f0, 0x0696).channel.as_ref().unwrap()[0].interface, Some(0));
        assert_eq!(entry(0x03f0, 0x018b).channel.as_ref().unwrap()[0].interface, None, "#87: the HP-era dongle is not on interface 0 either");
        // check-1205.test.js (#150): the Cloud Flight 2 asks 50 02 on ff90:ff00
        let cf2 = entry(0x03f0, 0x0ac1);
        assert_eq!(cf2.name, "HyperX Cloud Flight 2 Wireless");
        let rule = &cf2.channel.as_ref().unwrap()[0];
        assert_eq!((rule.usage_page, rule.usage), (Some(0xff90), crate::drivers::table::UsageRule::Is(0xff00)));
        assert_eq!(req(&cf2.steps[0]), [0x50, 0x02]);
        assert_eq!(parse(&cf2.steps[0], &frame(&[0x51, 0x02, 59, 0x00])), Some(Part::new(59, false)));
        assert_eq!(parse(&cf2.steps[0], &frame(&[0x51, 0x02, 80, 0x01])), Some(Part::new(80, true)));
        assert_eq!(parse(&cf2.steps[0], &frame(&[0xfb, 0x13, 0x00, 42])), Some(Part::level(42)));
        // The link pushes from the owner's scan carry no level.
        assert_eq!(parse(&cf2.steps[0], &frame(&[0xfb, 0x0a, 0x01])), None);
        assert_eq!(parse(&cf2.steps[0], &frame(&[0xfb, 0x0a, 0x00])), None);
        let cloud2 = &entry(0x03f0, 0x0696).steps;
        assert_eq!(req(&cloud2[0]), pad(&[0x06, 0xff, 0xbb, 0x02, 0x00], 52));
        assert_eq!(parse(&cloud2[1], &frame(&[0x06, 0xff, 0xbb, 0x03, 1])), Some(Part::charging(true)));
    }

    // protocols.test.js 'Corsair Bragi headsets read the battery in tenths, and know a missing headset'
    #[test]
    fn corsair_bragi_headsets_read_the_battery_in_tenths() {
        let steps = &entry(0x1b1c, 0x2a08).steps;
        assert!(std::ptr::eq(entry(0x1b1c, 0x0a97), entry(0x1b1c, 0x2a08)));
        let battery = &steps[steps.len() - 2]; // the last one asks whether it charges
        let r = req(battery);
        assert_eq!(r[..5], [0x02, 0x09, 0x02, 0x0f, 0x00]);
        assert_eq!(r.len(), 64);
        assert_eq!(parse(battery, &frame(&[0x01, 0x01, 0x02, 0x00, 0x52, 0x03])), Some(Part::level(85)));
        assert_eq!(parse(battery, &frame(&[0x01, 0x01, 0x02, 0x00, 0x1c, 0x1b])), None);
        assert!(offline(parse(battery, &frame(&[0x01, 0x00, 0x02, 0x05, 0x00, 0x00]))));
        assert_eq!(parse(battery, &frame(&[0x01, 0x01, 0x06, 0x00, 0x00, 0x00])), None);
        assert_eq!(parse(&steps[0], &frame(&[0x01, 0x00, 0x02, 0x00, 0x13, 0x01])), Some(Part::empty()));
        assert_eq!(parse(&steps[2], &frame(&[0x01, 0x00, 0x02, 0x00, 0x13, 0x01])), None);
        assert_eq!(req(&steps[0])[..5], [0x02, 0x08, 0x02, 0x13, 0x00]);
        let se = &entry(0x1b1c, 0x0a40).steps[0];
        assert_eq!(req(se)[..5], [0x02, 0x09, 0x02, 0x0f, 0x00]);
        assert_eq!(req(se).len(), 64);
        assert_eq!(parse(se, &frame(&[0x01, 0x01, 0x02, 0x00, 0x5a, 0x00])), Some(Part::level(9)));
    }

    // protocols.test.js 'Corsair Void v2 / HS80 MAX / Virtuoso MAX write report 2 at 64 bytes on
    // FF42:0001 only (#514)' (upgrade-electron 441463a)
    #[test]
    fn corsair_void_v2_hs80_max_virtuoso_max_write_report_2_at_64_bytes_on_ff42_0001_only() {
        let max = entry(0x1b1c, 0x2a02);
        assert!(std::ptr::eq(max, entry(0x1b1c, 0x2a08)));
        for step in &max.steps {
            assert_eq!(req(step)[0], 0x02);
            assert_eq!(req(step).len(), 64);
        }
        let d = test_device(0x1b1c, 0x2a02, "", &[(0xff42, 0x01), (0xff42, 0x02)]);
        let picked: Vec<String> = channels_for(&d, max.channel.as_deref()).iter().map(|c| c.path_str()).collect();
        assert_eq!(picked, ["p0"]);
        let cable = entry(0x1b1c, 0x2a09);
        assert_eq!(req(&cable.steps[0])[0], 0x02);
        assert_eq!(req(&cable.steps[0]).len(), 64);
    }

    // tabled.test.js 'Corsair dongles read the OpenLinkHub frame, and fall back to the headset frame'
    #[test]
    fn corsair_dongles_read_the_openlinkhub_frame_and_fall_back_to_the_headset_frame() {
        let slip = entry(0x1b1c, 0x1bdc);
        let s0 = &slip.steps[0];
        assert_eq!(req(s0)[..5], [0x00, 0x09, 0x02, 0x0f, 0x00]);
        assert_eq!(req(s0).len(), 65);
        assert_eq!(parse(s0, &[0x01, 0x02, 0x00, 0xe8, 0x03]), Some(Part::level(100)));
        assert_eq!(parse(s0, &[0x01, 0x02, 0x00, 0x26, 0x02]), Some(Part::level(55)));
        assert!(offline(parse(s0, &[0x01, 0x02, 0x05, 0, 0])));
        assert_eq!(parse(s0, &[0x01, 0x01, 0x02, 0x00, 0xe8, 0x03]), None);
        assert_eq!(slip.fallback_steps.as_ref().unwrap().len(), 2);
        assert_eq!(entry(0x1b1c, 0x2b07).kind, "keyboard");
        let cable = entry(0x1b1c, 0x1bb5);
        assert_eq!(req(&cable.steps[0])[..4], [0x00, 0x08, 0x02, 0x0f]);
        assert!(cable.wired);
        let rules = cable.channel.as_ref().unwrap();
        assert_eq!((rules.len(), rules[0].usage_page, rules[0].usage, rules[0].interface), (1, Some(0xff42), UsageRule::Is(0x01), None));
        assert_eq!(parse(&cable.steps[0], &[0x00, 0x02, 0x00, 0x3e, 0x03]), Some(Part::level(83)));
        assert_eq!(parse(&cable.steps[0], &[0x01, 0x02, 0x00, 0x3e, 0x03]), None);
        assert_eq!(parse(s0, &[0x00, 0x02, 0x00, 0xe8, 0x03]), None);
    }

    // tabled.test.js 'NIGHTSWORD v2 on its cable speaks Slipstream V2; so do the VANGUARD keyboards'
    #[test]
    fn nightsword_v2_on_its_cable_speaks_slipstream_v2() {
        let ns = entry(0x1b1c, 0x2b1c);
        assert_eq!(ns.name, "Corsair NIGHTSWORD v2 (cable)");
        assert_eq!(req(&ns.steps[0])[..6], [0x00, 0x00, 0x01, 0x01, 0x02, 0x0f]);
        assert_eq!(req(&ns.steps[0]).len(), 65);
        assert_eq!(parse(&ns.steps[0], &[0x00, 0x00, 0x01, 0x02, 0x00, 0xe8, 0x03]), Some(Part::level(100)));
        for pid in [0x2b0f, 0x2b21] {
            assert_eq!(entry(0x1b1c, pid).name, "Corsair VANGUARD (cable)");
        }
    }

    // cable.test.js 'families named across differently named entries' (the pairs within this run)
    #[test]
    fn corsair_families_pair_the_dongles_with_their_cables() {
        let family = |p: u16| entry(0x1b1c, p).family.clone();
        assert_eq!(family(0x1bdc), family(0x1bb5));
        assert_eq!(family(0x1bdc), family(0x2b1c));
        assert_eq!(family(0x2b07), family(0x2b10));
        assert_eq!(family(0x2a08).as_deref(), Some("Corsair Void Wireless v2"));
        assert_eq!(family(0x0a6b).as_deref(), Some("Corsair HS80 RGB, Virtuoso XT"));
        assert!(!entry(0x1b1c, 0x1bdc).wired && entry(0x1b1c, 0x2b10).wired);
    }

    // protocols.test.js 'Corsair Void clears the microphone flag from the level'
    #[test]
    fn corsair_void_clears_the_microphone_flag_from_the_level() {
        let s = &entry(0x1b1c, 0x0a14).steps[0];
        assert_eq!(req(s), vec![0xc9, 0x64]);
        assert_eq!(parse(s, &[100, 0, 0x80 | 57, 177, 1]), Some(Part::new(57, false)));
        assert_eq!(parse(s, &[100, 0, 40, 177, 5]).unwrap().fields().unwrap().charging, Some(true));
        assert!(offline(parse(s, &[100, 0, 0, 177, 0])));
        assert_eq!(parse(s, &[99, 0, 40, 177, 1]), None);
        assert_eq!(parse(s, &[100, 0, 40, 177]), None);
    }

    // protocols.test.js 'MCHOSE V9 Pro 2 speaks the MC protocol, and the X9 reads charging, full and asleep'
    // test/check-1209.test.js 'MCHOSE V9 Turbo 3837:600d (#442): asked 55 65 01 on ff90, the owner's
    // scan frames'
    #[test]
    fn mchose_v9_turbo_is_asked_55_65_01_on_ff90() {
        let dev = test_device(0x3837, 0x600d, "MCHOSE V9 Turbo", &[(0xff21, 1), (0xff90, 1), (0x000c, 1)]);
        let entry = crate::drivers::table::find(&dev).unwrap();
        assert_eq!((entry.name.as_str(), entry.kind), ("MCHOSE V9 Turbo", "headset"));
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
        let step = &entry.steps[0];
        assert_eq!(step.request.build(&Partial::default()).unwrap()[..3], [0x55, 0x65, 0x01]);
        let run = |f: &[u8]| (step.parse)(&pad(f, 64), 0x600d, &Partial::default());
        assert_eq!(run(&[0x55, 0x65, 0x32, 0x02]), Some(Part::new(50, false))); // owner: 50 %
        assert_eq!(run(&[0x55, 0x65, 0x00, 0x1a]), Some(OFFLINE));
        for other in [[0x55, 0x22, 0x02, 0x04], [0x55, 0x22, 0x04, 0x05], [0x55, 0x11, 0x01, 0x00]] {
            assert_eq!(run(&other), None);
        }
        assert!(crate::unconfirmed::IDS.contains(&"3837:600d"));
    }

    #[test]
    fn mchose_v9_pro_2_and_x9() {
        let v9p2 = entry(0x3837, 0x6011);
        let rule = &v9p2.channel.as_ref().unwrap()[0];
        assert_eq!((rule.usage_page, rule.usage, rule.interface), (Some(0xff07), UsageRule::Is(0x0222), None));
        let step = &v9p2.steps[0];
        assert_eq!(req(step)[..9], [0x55, 0xaa, 0x01, 0x00, 0x01, 0x00, 0x01, 0x0b, 0x00]);
        assert_eq!(req(step).len(), 64);
        assert_eq!(parse(step, &frame(&[0x55, 0xaa, 0x01, 0x00, 0x03, 0x00, 0x01, 0x0b, 0x01, 80])), Some(Part::new(80, false)));
        assert_eq!(parse(step, &frame(&[0x55, 0xaa, 0x01, 0x00, 0x03, 0x00, 0x04, 0x22, 0x01, 0x80 | 45])), Some(Part::new(45, true)));
        assert!(offline(parse(step, &frame(&[0x55, 0xaa, 0x01, 0x00, 0x03, 0x00, 0x01, 0x0b, 0x00, 0]))));
        assert_eq!(parse(step, &frame(&[0x55, 0xaa, 0x01, 0x00, 0x03, 0x00, 0x01, 0x0c, 0x01, 50])), None);
        let x9 = &entry(0x3837, 0x6045).steps[0];
        assert_eq!(req(x9)[..3], [0x55, 0x65, 0x01]);
        assert_eq!(req(x9).len(), 64);
        assert_eq!(parse(x9, &frame(&[0x55, 0x65, 0x32, 0x03])), Some(Part::new(50, true)));
        assert_eq!(parse(x9, &frame(&[0x55, 0x65, 0x64, 0x04])), Some(Part::new(100, false)));
        assert!(offline(parse(x9, &frame(&[0x55, 0x65, 0x32, 26]))));
        assert_eq!(parse(x9, &frame(&[0x55, 0x65, 0x32, 0x05])), None);
    }

    // protocols.test.js 'MCHOSE V9 PRO reads like the X9, and the Astro A50 Gen 4 checks the headset
    // is linked first' (the Astro half) and scan-1129.test.js 'Astro A50 Gen 4: a late link reply is
    // not read as 2 % (issue #266)'
    #[test]
    fn astro_a50_gen_4_checks_the_link_first_and_skips_a_late_link_reply() {
        let steps = &entry(0x9886, 0x002c).steps;
        let (link, level) = (&steps[0], &steps[1]);
        assert_eq!(req(link), pad(&[0x02, 0x54, 0x00], 64));
        assert_eq!(req(level), pad(&[0x02, 0x7c, 0x00], 64));
        assert_eq!(parse(link, &frame(&[0x02, 0x02, 0x01, 0x02])), Some(Part::empty()));
        assert!(offline(parse(link, &frame(&[0x02, 0x02, 0x01, 0x00]))));
        assert_eq!(parse(level, &frame(&[0x02, 0x02, 0x01, 0x80 | 64])), Some(Part::new(64, true)));
        assert_eq!(parse(level, &frame(&[0x02, 0x01, 0x01, 0x00])), None);
        assert_eq!(parse(level, &frame(&[0x02, 0x02, 0x01, 0x02])), None);
        assert_eq!(parse(level, &frame(&[0x02, 0x02, 0x01, 0x80 | 3])), None);
        assert_eq!(parse(level, &frame(&[0x02, 0x02, 0x01, 4])), Some(Part::new(4, false)));
    }

    #[test]
    fn astro_a50_gen_5_matches_on_the_command() {
        let s = &entry(0x046d, 0x0b1c).steps[0];
        assert_eq!(req(s), pad(&[0x02, 0x0c, 0x03, 0x00, 0x06, 0x0c], 64));
        assert_eq!(parse(s, &frame(&[0x02, 0x0c, 0x06, 0x00, 0x06, 0x0c, 88, 0, 1])), Some(Part::new(88, true)));
        assert_eq!(parse(s, &frame(&[0x02, 0x0c, 0x06, 0x00, 0x06, 0x0c, 88, 0, 0])), Some(Part::new(88, false)));
        assert_eq!(parse(s, &frame(&[0x02, 0x0c, 0x06, 0x00, 0x07, 0x0c, 88, 0, 1])), None);
        assert_eq!(parse(s, &[0x02, 0x0c, 0x06, 0x00, 0x06, 0x0c, 88, 0]), None);
    }

    // protocols.test.js 'MCHOSE 2.4G keyboards read the func config block (command 5), on the
    // collection with no usage'
    #[test]
    fn mchose_24g_keyboards_read_the_func_config_block() {
        let kb = entry(0x3837, 0x3033);
        let step = &kb.steps[0];
        assert_eq!(req(step)[..9], [0x00, 0x55, 0x05, 0x00, 0x38, 0x38, 0x00, 0x00, 0x00]);
        assert_eq!(req(step).len(), 65);
        let reply = |b: u8| {
            let mut f = vec![0u8; 64];
            f[0] = 0xaa;
            f[1] = 0x05;
            f[4] = 56;
            f[40] = b;
            f
        };
        assert_eq!(parse(step, &reply(73)), Some(Part::new(73, false)));
        assert_eq!(parse(step, &reply(0x80 | 40)), Some(Part::new(40, true)));
        let mut base = reply(73);
        base[1] = 0x04;
        assert_eq!(parse(step, &base), None, "the base info (command 4) holds no battery");
        assert_eq!(parse(step, &reply(0x80)), None, "a level of 0 is not a reading");
        assert_eq!(parse(step, &reply(73)[..40]), None);
        let d = test_device(0x3837, 0x3033, "", &[(1, 6), (1, 0), (0xff31, 0x74)]);
        let picked: Vec<String> = channels_for(&d, kb.channel.as_deref()).iter().map(|c| c.path_str()).collect();
        assert_eq!(picked, ["p1"]);
        assert_ne!(crate::drivers::detect(&test_device(0x3837, 0x3033, "", &[(1, 2), (0xff0b, 0x104), (0xff01, 1)])).map(|d| d.id()), Some("mchose-mouse"));
    }

    // protocols.test.js 'a table entry only opens the collection the protocol lives on'
    #[test]
    fn a_table_entry_only_opens_the_collection_the_protocol_lives_on() {
        let mut d = test_device(0x1038, 0x2202, "", &[]);
        d.channels = vec![
            Channel { path: CString::new("a").unwrap(), usage_page: 0x0c, usage: 1, interface: 0 },
            Channel { path: CString::new("b").unwrap(), usage_page: 0xffc0, usage: 1, interface: 3 },
        ];
        let picked: Vec<String> = channels_for(&d, find(&d).unwrap().channel.as_deref()).iter().map(|c| c.path_str()).collect();
        assert_eq!(picked, ["b"]);
    }

    // protocols.test.js 'ROG Claymore II asks 12 01 ...' and keyboards-2026-11-27.test.js 'ASUS ROG
    // keyboards: 12 01, level at 5 (Falchion family at 10), FF AA asleep' (the entries in this run)
    #[test]
    fn rog_keyboards_ask_12_01() {
        let rog = &entry(0x0b05, 0x196b).steps[0];
        assert_eq!(req(rog)[..3], [0x00, 0x12, 0x01]);
        assert_eq!(req(rog).len(), 65);
        assert_eq!(parse(rog, &frame(&[0x12, 0x01, 0, 0, 0, 0x4d, 0, 0, 1])), Some(Part::new(77, true)));
        assert!(offline(parse(rog, &frame(&[0x12, 0x01, 0, 0, 0, 0xff, 0xaa, 0, 0]))));
        assert_eq!(parse(rog, &frame(&[0x12, 0x02, 0, 0, 0, 50, 0, 0, 0])), None);
        assert!(offline(parse(rog, &frame(&[0xff, 0xaa, 0, 0, 0, 0, 0, 0, 0]))));
        let azoth = &entry(0x0b05, 0x1a85).steps[0];
        assert_eq!(req(azoth)[..3], [0x00, 0x12, 0x01]);
        assert_eq!(parse(azoth, &frame(&[0x12, 0x01, 0, 0, 0, 77, 0, 0, 1])), Some(Part::new(77, true)));
        assert!(offline(parse(azoth, &frame(&[0xff, 0xaa]))));
        assert_eq!(entry(0x0b05, 0x196b).name, "ASUS ROG Claymore II, Azoth, Strix Scope");
        assert!(find(&dev(0x0b05, 0x1a64)).is_none(), "Falchion Ace: no battery");
    }

    #[test]
    fn short_and_empty_frames_never_panic() {
        for e in entries() {
            for s in e.steps.iter().chain(e.fallback_steps.iter().flatten()) {
                for len in 0..70 {
                    for fill in [0x00u8, 0x01, 0x02, 0x7f, 0x80, 0xff] {
                        let _ = (s.parse)(&vec![fill; len], e.product_ids[0], &none());
                    }
                }
            }
        }
    }
}
