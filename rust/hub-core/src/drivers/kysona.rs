//! VXE / Kysona-family wireless mice (shared OEM firmware) and the other brands on the same Compx
//! receiver chip. Port of src/main/hid/drivers/kysona.js (upgrade-electron branch).
//!
//! Reverse-engineered from Linux's in-tree driver drivers/hid/hid-kysona.c:
//! - Request: report 0x08, sub-command 0x04 (BATTERY_REPORT_ID), fixed trailing checksum 0x49.
//! - The answer arrives asynchronously on the same 0xFF02 collection: byte 6 capacity percent
//!   (0-100), byte 7 charging flag (0/1), bytes 8-9 voltage in mV, big-endian.
//!
//! Linux now runs this family in drivers/hid/hid-pulsar.c, which also asks the receiver whether it
//! has the mouse at all (CMD_STATUS): sub-command 0x03, checksum 0x4a. Byte 6 of the answer is 1 while
//! the mouse is connected and 0 when it isn't. Checked on a VXE R1 Pro: 0 within a second of
//! switching it off, 1 again on switching it on, and also 0 once it naps, about 10 s after the last
//! move. VXE's own app (V HUB, hub.atk.pro) asks the receiver the same before reading the battery
//! and, when the mouse isn't there, shows it as sleeping and keeps its last battery level (its tray
//! gets the last level with a sleep flag). So that answer is "mouse is asleep", not "off": the card
//! keeps the last level.
//!
//! A receiver is asked one of three ways, picked per collection path and remembered:
//! input reports (`read_by_input`, the usual way); the Redragon split, asked on 0xFF02 and answered
//! as report 9 on 0xFF01 (`read_split`); or feature reports only (`read_by_feature`).
//!
//! The JS talked to node-hid. Here every call goes through the `HidIo` trait, which [`Hid`]
//! implements, so the read loops also run against a scripted device in the tests (as
//! test/hid-session.test.js does). compx.rs and mchose_mouse.rs use it too.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::exchange::{sleep_ms, TIMEOUT};
use super::{compx, table, Driver};
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const USAGE_PAGE_COMMAND: u16 = 0xff02;
const FRAME_LENGTH: usize = 17;
/// Battery request: report 0x08, sub-command 0x04, checksum 0x49.
pub const BATTERY_REQUEST: [u8; FRAME_LENGTH] = [0x08, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x49];
/// Status request (hid-pulsar.c CMD_STATUS): report 0x08, sub-command 0x03, checksum 0x4a.
pub const STATUS_REQUEST: [u8; FRAME_LENGTH] = [0x08, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x4a];
/// "Not connected" this many times in a row; one can catch the switch moving.
const OFF_ANSWERS: u32 = 2;
pub const ASLEEP: &str = "mouse is asleep";
const RESPONSE_TIMEOUT: Duration = Duration::from_millis(4000);
/// This firmware often ignores a single request; poke until it answers.
const REPOKE_MS: u64 = 500;
const REPOKE: Duration = Duration::from_millis(REPOKE_MS);
const READ_SLICE_MS: i32 = 100;

/// VXE.
const KNOWN_VENDOR_IDS: [u16; 1] = [0x3554];
/// Other brands on the same Compx receiver chip: ATK/MADLIONS (0x373B, which Linux's hid-pulsar
/// lists for the VXE R1 SE dongle 373b:1085), and receivers that call themselves Compx under
/// 0x25A7 and 0x260D. They're only claimed with the chip's own layout, the command collection
/// 0xFF02/0x0002 next to 0xFF04/0x0002: the same name sits on other chips (NearLink, 0xFFB1).
/// 0x379A is HATOR's (Quasar 3 PRO 379a:3328, issue #261: its report 8 answer 08 04 .. 5f was the
/// real 95 %).
const COMPX_CHIP_VENDOR_IDS: [u16; 4] = [0x373b, 0x25a7, 0x260d, 0x379a];
/// The Compx-named receivers' vendor id, Redragon's among them (25a7:fa07, fa3f, fa70, fa7c ...).
const VENDOR_25A7: u16 = 0x25a7;

/// VGN (0x391D) puts several protocols under one vendor id. These mice and receivers are the ones
/// its web driver (drive.vgnlab.com.cn, type "vgn-y2") reads with this protocol, byte for byte:
/// Dragonfly 3 MasterGT 391d:101d with receiver 391d:1a1a (issue #235), and its siblings.
const VGN: u16 = 0x391d;
const VGN_COMPX_PIDS: [u16; 16] = [
    0x1005, 0x1a05, 0x101d, 0x1a1a, 0x1032, 0x102d, 0x1034, 0x1a2f, 0x1035, 0x1a30, 0x1036, 0x1a31, 0x1038, 0x1a32,
    0x1039, 0x1a33,
];

/// Other brands on the same frame, by exact id (each of these vendor ids also has products that
/// speak something else), on 0xFF02/0x0002:
/// - Pulsar 8K Dongle Gen.2 and CrazyLight cables (HaloBattery #164 and its Gen.2 notes;
///   pulsar-mouse-linux, tested on the mice): 3710:5406, 3414, 3510, 3527, 5504, 7507
/// - G-Wolves shared 8K receiver 33e4:3854 (HaloBattery #297: 80 %, 4013 mV)
/// - Endgame Gear XM2we 3367:1961 and iRocks M31R 14a5:c009 / c010: the Redragon split, feature 8
///   in and report 9 on 0xFF01 out (okms/xm2we-linux PROTOCOL.md; HaloBattery: 90 % = the official
///   tool, #309)
/// - HECATE G3M PRO (upgraded) receiver 35bb:d3fb (issue #391): HECATE's own HIDUsb.dll asks 08 04
///   on 0xFF02/0x0002 (956zs/hecatectl, 90 % on hardware; evren-oct/vigil-watt, 50 % from HECATE
///   Connect's config). By exact id: HECATE's G5 Max headsets under 0x35bb have that collection too.
///   Not confirmed on hardware.
/// - CHERRY XTRFY 1K Mouse Receiver 046a:0330 (issue #594) and the M64 Wireless on its cable 046a:0332
///   (commitblyat/compx-mouse-tool PROTOCOL.md, on the mouse with firmware 2.00; krisgfx9 caught
///   08 04 00 00 00 02 5f 00 0f f4 .. e5 at 95 %, 4084 mV). Not confirmed on hardware here.
///   (upgrade-electron ac4b0b5)
/// - Pwnage Symm 3, dongle 3662:2012 (Pwnage's own web hub 3.5.5: Command.BatteryLevel 4, percent at 6, charging
///   at 7; krisgfx9 caught 08 04 00 00 00 02 28 00 0E CE .. 43 at 40 %) and cable 3662:2011 (the hub's list). Not
///   confirmed on hardware here. (upgrade-electron 00ad686)
const OTHER_BRANDS: [&str; 21] = [
    "046a:0330", "046a:0332", "3662:2012", "3662:2011", "3710:5406", "3710:3414", "3710:3510", "3710:3527", "3710:5504", "3710:7507", "33e4:3854", "3367:1961", "14a5:c009",
    "14a5:c010", "35bb:d3fb",
    // Corsair SABRE v2 PRO, MG and CF, receivers and cables (Corsair's own web hub; 50 %, 3863 mV on 1b1c:2b2a).
    // (upgrade-electron 45c0635)
    "1b1c:2b2a", "1b1c:2b34", "1b1c:2b35", "1b1c:2b28", "1b1c:2b29", "1b1c:2b25",
];

/// kysona.js `MORE_COMPX`, added for 3.0 from the makers' own lists (none confirmed on hardware here): Pulsar's
/// cMouse page (HaloBattery #660 read 5502 and 3524), G-Wolves env-models.json (3619 and 5618 read on hardware),
/// DAREU's JM list (krisgfx9 read 1074, 1090, 1154, 1196), HATOR's hub, HECATE's Compx mice, Hitscan
/// Hyperlight's 1K receiver, ENDORFY LIV Plus, Endgame Gear XM2we and OP1we on their cable. (upgrade-electron a0ac74d)
#[rustfmt::skip]
const MORE_COMPX: [(u16, &[u16]); 8] = [
    (0x3710, &[
        0x5501, 0x5502, 0x5503, 0x5407, 0x5601, 0x5603, 0x3415, 0x3501, 0x3502, 0x3503, 0x3504, 0x3505, 0x3506, 0x3507, 0x3508, 0x3509,
        0x3511, 0x3512, 0x3513, 0x3514, 0x3515, 0x3516, 0x3517, 0x3518, 0x3519, 0x3520, 0x3521, 0x3522, 0x3523, 0x3524, 0x3525, 0x3526,
        0x3528, 0x3529, 0x3601, 0x3603, 0x3604, 0x3605, 0x3606, 0x3607, 0x3608, 0x3609, 0x3610, 0x3611, 0x3612, 0x3613, 0x3614, 0x3615,
        0x3618, 0x3619, 0x7501, 0x7502, 0x7503, 0x7504, 0x7505, 0x7506, 0x7508, 0x7509, 0x7510, 0x7601, 0x7602, 0x7603, 0x7604, 0x7605,
        0x9502, 0x9503, 0x9601,
    ]),
    (0x33e4, &[
        0x3850, 0x2791, 0x5391, 0x3591, 0x5618, 0x5619, 0x5418, 0x5419, 0x5219, 0x4718, 0x4719, 0x3619, 0x3519, 0x1619, 0x2719, 0x2619,
        0x4219, 0x2119, 0x1719, 0x9929,
    ]),
    (0x260d, &[
        0x1074, 0x1084, 0x1108, 0x1107, 0x1114, 0x1115, 0x1112, 0x1117, 0x1118, 0x1283, 0x1135, 0x1134, 0x1136, 0x1154, 0x1153, 0x1185,
        0x1196, 0x1217, 0x1156, 0x1155, 0x1165, 0x1168, 0x1181, 0x1182, 0x1163, 0x1298, 0x1305, 0x1319, 0x1335, 0x1175, 0x1174, 0x1193,
        0x1244, 0x1271, 0x1219, 0x1218, 0x1220, 0x1233, 0x1235, 0x1287, 0x1304, 0x1328, 0x1227, 0x1226, 0x1238, 0x1237, 0x1295, 0x1316,
        0x1337, 0x1246, 0x1245, 0x1259, 0x1284, 0x1286, 0x1302, 0x1303, 0x1329, 0x1257, 0x1250, 0x1258, 0x1289, 0x1261, 0x1260, 0x1264,
        0x1265, 0x1299, 0x1330, 0x1334, 0x1288, 0x1301, 0x1333, 0x1332, 0x1090,
    ]),
    (0x379a, &[
        0x3308, 0x3307, 0x3319, 0x3318, 0x3322, 0x3321, 0x0cf0, 0x0cef, 0x3331, 0x3330, 0x3328, 0x3327, 0x3608, 0x3607, 0x3901, 0x3900,
        0x3904, 0x3903, 0x3907, 0x3906, 0x3930, 0x3929, 0x0cec, 0x0ceb,
    ]),
    (0x35bb, &[
        0xd3fc, 0xd018, 0xd013, 0xd012, 0xd017, 0xd016, 0xd011, 0xd010, 0xd3fa, 0xd3fd,
    ]),
    (0x3770, &[
        0x0200, 0x0100,
    ]),
    (0x3299, &[
        0x00a7, 0x00a6,
    ]),
    (0x3367, &[
        0x1960, 0x1962,
    ]),
];

fn is_other_brand(d: &LogicalDevice) -> bool {
    OTHER_BRANDS.contains(&d.id_hex().as_str()) || MORE_COMPX.iter().any(|(v, ids)| *v == d.vendor_id && ids.contains(&d.product_id))
}

/// Receivers whose report 9 level is 0-10 without saying so: VSG Aquila Fly 25a7:fa3f (issue #224,
/// checked against VSG's own software from 10 to 100%) and 25a7:fa07, the Redragon M913's receiver,
/// which dokutan/mouse_m908 reads as 0-10. fa07 and fa08 are the Redragon M901P-KS's receiver and
/// cable: Redragon's own software for it (OemDrv, read 2026-12-01) takes only levels 0-10 there and
/// shows them x10. 0xfa4a: Ardor Gaming Renegade (issue #406); its owner on BatteryTray
/// (qu1ncky/BatteryTray #18) captured 09 04 00 00 00 02 07 .. 3F while Ardor's own utility showed
/// 70 %, the frame in #406's scan. fa55 / fa56: the first Fantech Helios XD3, receiver and cable;
/// Fantech's own program counts 1-10 (GitterBois/fantech-helios-xd3-linux; upgrade-electron ba2d6f5).
const TENTHS_RECEIVERS: [u16; 6] = [0xfa3f, 0xfa07, 0xfa08, 0xfa4a, 0xfa55, 0xfa56];

/// Some receivers in this family, such as 25a7:fa07 (Redragon M901P-KS, issue #92) and 25a7:fa7c
/// (AJAZZ AJ199, issue #196), have report 8 only as a 17-byte feature report, so the command
/// collection has no input report and every read fails. Those are asked with SetFeature and
/// answered with GetFeature. A path is remembered as feature-only once a read fails there and
/// forgotten again if the feature way fails too.
static FEATURE_ONLY: PathSet = LazyLock::new(Default::default);
const FEATURE_WAIT_MS: u64 = 150;
/// The feature answer can take a moment, so it is read a few times before the request is sent again.
const FEATURE_READS: usize = 4;

/// Redragon receivers (25a7:fa07 is the M913's, issue #92; VSG Aquila Fly 25a7:fa3f, issue #224)
/// take the request as feature report 8 on the command collection, but answer it as input report 9
/// on 0xFF01, a collection with only an input report (shown as "ff01:----"). So that one is opened
/// and emptied first, since Windows only keeps reports for an open handle, and the answer is read
/// there. Sources: OpenMouse-Project/mouse-protocol (Redragon M719 Pro 25a7:fa7e, checked on the
/// mouse; Pulsar on 25a7:fa7b/fa7c) and packerlschupfer/pulsar-mouse-linux. Paths that answered
/// this way are remembered here.
static SPLIT: PathSet = LazyLock::new(Default::default);

/// A set of collection paths kept across reads (a JS module-level `new Set()` of paths).
pub(crate) type PathSet = LazyLock<Mutex<HashSet<CString>>>;

fn paths(set: &PathSet) -> MutexGuard<'_, HashSet<CString>> {
    set.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn path_known(set: &PathSet, path: &CStr) -> bool {
    paths(set).contains(path)
}

pub(crate) fn remember_path(set: &PathSet, path: &CStr) {
    paths(set).insert(path.to_owned());
}

pub(crate) fn forget_path(set: &PathSet, path: &CStr) {
    paths(set).remove(path);
}

/// The HID calls these drivers make (session.js plus node-hid), with the meaning of the [`Hid`]
/// methods of the same name. [`Hid`] is the real one; the tests use a scripted device.
pub(crate) trait HidIo {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize>;
    /// node-hid's own `dev.write`: a failed one leaves the handle being listened on open.
    fn write_keeping_handle(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize>;
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>>;
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()>;
    /// HidD_SetOutputReport (the Electron app ran output-report.ps1 for it).
    fn send_output_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()>;
}

impl HidIo for Hid {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        Hid::acquire(self, path)
    }
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Hid::read(self, path, timeout_ms)
    }
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        Hid::read_queued(self, path)
    }
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        Hid::write(self, path, bytes)
    }
    fn write_keeping_handle(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        Hid::write_keeping_handle(self, path, bytes)
    }
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        Hid::get_feature_report(self, path, report_id, length)
    }
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        Hid::send_feature_report(self, path, bytes)
    }
    fn send_output_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        Hid::send_output_report(self, path, bytes)
    }
}

pub struct Kysona;

fn has_compx_layout(d: &LogicalDevice) -> bool {
    d.has_collection(0xff02, 0x0002) && d.has_collection(0xff04, 0x0002)
}

/// The collection that carries the Redragon split's answers (0xFF01), if the device has one.
fn answer_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff01)
}

/// kysona.js `matches`.
pub(crate) fn matches(d: &LogicalDevice) -> bool {
    if compx::matches(d) {
        return false;
    }
    // A device the table describes with its own frame (Lofree's keyboard flag, Zebronics) is left to it.
    if table::find(d).is_some() {
        return false;
    }
    if d.vendor_id == VGN {
        return VGN_COMPX_PIDS.contains(&d.product_id) && d.has_collection(0xff02, 0x0002);
    }
    if is_other_brand(d) {
        return d.has_collection(0xff02, 0x0002);
    }
    if KNOWN_VENDOR_IDS.contains(&d.vendor_id) {
        return d.find_channel(USAGE_PAGE_COMMAND, None).is_some();
    }
    if COMPX_CHIP_VENDOR_IDS.contains(&d.vendor_id) && has_compx_layout(d) {
        return true;
    }
    // Redragon-style receivers with only the command collection and the answer-only 0xFF01
    // (25a7:fa70, issue #151). Its scan shows no feature report 8, so read_split sends the request
    // as a plain write.
    d.vendor_id == VENDOR_25A7 && d.has_collection(0xff02, 0x0002) && answer_channel(d).is_some()
}

/// One raw frame to a reading, or `None` if it isn't a usable battery frame.
///
/// Report 0x09 is the same answer from receivers that send it on another collection (see
/// `read_split`). Redragon's own software reads its level as 0-10 when byte 5 (the data length) is
/// 1 or byte 4 is 0x0A, and bit 7 of the level as charging (OpenMouse-Project/mouse-protocol,
/// Redragon M719 Pro). Some receivers send 0-10 without either sign: `tenths` is set for those
/// (TENTHS_RECEIVERS). At 100 the mouse is full: it keeps saying "charging" while on its cable, so
/// that is read as done.
pub fn parse_frame(arr: &[u8], tenths: bool) -> Option<Reading> {
    parse_frame_with(arr, tenths, false)
}

/// DAREU: Compx receivers of DAREU mice (vendor 260d), whose own ALL IN ONE app (1.5.8.26,
/// PageDeviceInfoJm.BatteryCallback) draws a charging bolt for state 2 as well (#392).
/// (upgrade-electron a89926b)
const DAREU: u16 = 0x260d;
/// The SABRE v2 PRO: Corsair's own hub counts state 2 as charging too.
const CORSAIR: u16 = 0x1b1c;

/// JS `parseFrame(arr, tenths, twoCharges)`: `two_charges` counts state 2 of an 08 04 frame as
/// charging too (DAREU).
pub fn parse_frame_with(arr: &[u8], tenths: bool, two_charges: bool) -> Option<Reading> {
    if arr.get(1) != Some(&0x04) {
        return None;
    }
    if arr[0] == 0x08 {
        // the firmware sometimes sends a zeroed "not ready yet" frame; keep waiting for a real one
        let mut capacity = *arr.get(6)?;
        if !(1..=100).contains(&capacity) {
            return None;
        }
        if tenths && capacity <= 10 {
            capacity *= 10;
        }
        // charging only when byte 7 is 1, as ATK/VXE's own hub reads it (COMPX GetBatteryLevel,
        // Jr.charging); DAREU's own app also when it is 2
        let charging = capacity < 100 && (arr.get(7) == Some(&1) || (two_charges && arr.get(7) == Some(&2)));
        // JS `(arr[8] << 8) | arr[9]`: a missing byte counts as 0
        let byte = |i: usize| u32::from(arr.get(i).copied().unwrap_or(0));
        return Some(Reading::new(capacity, charging).with_voltage((byte(8) << 8) | byte(9)));
    }
    if arr[0] != 0x09 || arr.len() < 8 {
        return None;
    }
    let mut capacity = arr[6] & 0x7f;
    if (tenths || arr[5] == 0x01 || arr[4] == 0x0a) && capacity <= 10 {
        capacity *= 10;
    }
    if !(1..=100).contains(&capacity) {
        return None;
    }
    Some(Reading::new(capacity, capacity < 100 && (arr[7] != 0 || arr[6] & 0x80 != 0)))
}

/// The receiver's answer to the status request: `Some(true)` while it has the mouse, `Some(false)`
/// when it doesn't, `None` for any other frame. The checksum is checked as Linux does.
pub fn parse_status(arr: &[u8]) -> Option<bool> {
    if arr.len() < FRAME_LENGTH || (arr[0] != 0x08 && arr[0] != 0x09) || arr[1] != 0x03 || arr[6] > 1 {
        return None;
    }
    let sum = arr[..FRAME_LENGTH - 1].iter().fold(0u8, |s, b| s.wrapping_add(*b));
    if 0x55u8.wrapping_sub(sum) != arr[FRAME_LENGTH - 1] {
        return None;
    }
    Some(arr[6] == 1)
}

/// The command collection first, then the other vendor collections, in case a receiver in this
/// family refuses the request on 0xFF02. (The Compx keyboard receiver that first showed this turned
/// out to speak another protocol, which has its own driver now.)
fn command_channels(d: &LogicalDevice) -> Vec<&Channel> {
    let Some(main) = d.find_channel(USAGE_PAGE_COMMAND, None) else {
        return Vec::new();
    };
    let mut channels = vec![main];
    channels.extend(d.channels.iter().filter(|c| !std::ptr::eq(*c, main) && c.usage_page >= 0xff00));
    channels
}

/// JS `/cannot write|could not read/i`: the collection can't be used this way, try the next one.
fn refused(message: &str) -> bool {
    let m = message.to_lowercase();
    m.contains("cannot write") || m.contains("could not read")
}

/// How a collection is named in a combined error: "ff02:0002", or "ff03:----" without a usage.
fn channel_name(c: &Channel) -> String {
    let usage = if c.usage == 0 { "----".to_string() } else { format!("{:04x}", c.usage) };
    format!("{:x}:{usage}", c.usage_page)
}

/// kysona.js `readBattery`.
pub(crate) fn read_battery(io: &mut impl HidIo, d: &LogicalDevice) -> Res<Reading> {
    // Cards added before the Compx keyboard receiver had its own driver are saved under this one.
    if compx::matches(d) {
        return compx::read_battery(io, d);
    }
    read_mouse(io, d)
}

/// Pulsar's own configurator (PULSAR BIBIMBAP 1.2.3, its cMouse page, read 2026-12-12; issue #467)
/// shows a level worked out from the voltage the mouse sends (bytes 8-9), not the mouse's own level
/// byte: 5 % per step of this table (mV), straight between steps, 100 above the last (99 while
/// charging). The configurator also nudges 0 and 15 up by one. The mouse's own byte is kept when no
/// voltage came. (upgrade-electron 0e59ab3)
const PULSAR: u16 = 0x3710;
/// Redragon's King Pro 4K (M916-PRO-4K) software (v1.0.0.4, its HIDUsb.dll and Cfg BatteryParam; read
/// 2026-12-13, issue #432) works the level out from the voltage with this same table and the same
/// steps, for its receivers 3554:f54c / f54f and the mouse on its cable f54d. Scyrox's S-center
/// 3.1.0 web driver (www.scyrox.net, read 2026-12-14, issue #506) does the same for its receivers
/// f517 / f5f4 / f5f7 and cables f515 / f5f6. Exact ids: 3554 is also VXE's (none of these is in
/// ATK/VXE's hub). (upgrade-electron b3f42d5, b324dd2)
const VOLTAGE_LEVEL: [(u16, u16); 8] = [
    (0x3554, 0xf54c),
    (0x3554, 0xf54f),
    (0x3554, 0xf54d),
    (0x3554, 0xf517),
    (0x3554, 0xf5f4),
    (0x3554, 0xf5f7),
    (0x3554, 0xf515),
    (0x3554, 0xf5f6),
];

/// kysona.js `usesVoltage`: the level comes from the voltage table.
pub fn uses_voltage(d: &LogicalDevice) -> bool {
    d.vendor_id == PULSAR || VOLTAGE_LEVEL.contains(&(d.vendor_id, d.product_id))
}
const PULSAR_MV: [u32; 21] =
    [3050, 3420, 3480, 3540, 3600, 3660, 3720, 3760, 3800, 3840, 3880, 3920, 3940, 3960, 3980, 4000, 4020, 4040, 4060, 4080, 4110];

/// kysona.js `pulsarLevel(mv, charging)`: None below the table or without a voltage.
pub fn pulsar_level(mv: Option<u32>, charging: bool) -> Option<u8> {
    let mv = mv.filter(|&mv| mv > 0)?;
    let Some(step) = PULSAR_MV.iter().position(|&top| mv < top) else {
        return Some(if charging { 99 } else { 100 });
    };
    if step == 0 {
        return None; // below the table: the mouse's own byte says more
    }
    let low = PULSAR_MV[step - 1];
    let mut level = f64::from(mv - low) / (f64::from(PULSAR_MV[step] - low) / 5.0) + 5.0 * (step - 1) as f64;
    if level == 0.0 || level == 15.0 {
        level += 1.0;
    }
    // JS Math.round: half up (the level is never negative here).
    let level = (level + 0.5).floor() as u8;
    (level != 0).then_some(level)
}

fn pulsar_reading(reading: Reading) -> Reading {
    match pulsar_level(reading.voltage_mv, reading.charging == Some(true)) {
        Some(capacity) => Reading { capacity, ..reading },
        None => reading,
    }
}

/// The mouse read itself, also used by compx.rs when the 3554:fa09 receiver turns out to carry a
/// mouse.
pub(crate) fn read_mouse(io: &mut impl HidIo, d: &LogicalDevice) -> Res<Reading> {
    let channels = command_channels(d);
    if channels.is_empty() {
        return Err("no command channel".into());
    }
    // A channel that refuses the request, or has no input report and doesn't answer through feature
    // reports either, passes to the next one. If none answers, the error names what each one said,
    // so a device report shows where it failed.
    let answers = answer_channel(d);
    let tenths = reads_tenths(d);
    let two_charges = d.vendor_id == DAREU || d.vendor_id == CORSAIR;
    let mut failures: Vec<(&Channel, String)> = Vec::new();
    for (i, channel) in channels.iter().enumerate() {
        match read_from(io, channel, if i == 0 { answers } else { None }, tenths, two_charges) {
            Ok(reading) if uses_voltage(d) => return Ok(pulsar_reading(reading)),
            Ok(reading) => return Ok(reading),
            Err(e) if refused(&e) => failures.push((channel, e)),
            Err(e) => return Err(e),
        }
    }
    if failures.len() == 1 {
        return Err(failures.remove(0).1);
    }
    Err(failures.iter().map(|(c, e)| format!("{} {e}", channel_name(c))).collect::<Vec<_>>().join("; "))
}

fn read_from(io: &mut impl HidIo, channel: &Channel, answers: Option<&Channel>, tenths: bool, two_charges: bool) -> Res<Reading> {
    let path = channel.path.as_c_str();
    if let Some(answers) = answers {
        if path_known(&SPLIT, path) {
            return read_split(io, channel, answers, tenths, two_charges);
        }
    }
    if path_known(&FEATURE_ONLY, path) {
        return read_by_feature(io, channel, tenths, two_charges);
    }
    let e = match read_by_input(io, channel, tenths, two_charges) {
        Ok(reading) => return Ok(reading),
        Err(e) => e,
    };
    if !e.to_lowercase().contains("could not read") {
        return Err(e);
    }
    if let Some(answers) = answers {
        match read_split(io, channel, answers, tenths, two_charges) {
            Ok(reading) => {
                remember_path(&SPLIT, path);
                return Ok(reading);
            }
            Err(split_error) if split_error == ASLEEP => return Err(split_error),
            Err(_) => {}
        }
    }
    remember_path(&FEATURE_ONLY, path);
    match read_by_feature(io, channel, tenths, two_charges) {
        Ok(reading) => Ok(reading),
        Err(feature_error) if feature_error == ASLEEP => Err(feature_error),
        // Not a feature-only receiver either: report what went wrong both ways.
        Err(feature_error) => Err(format!("{e} (feature reports: {feature_error})")),
    }
}

/// Send `request` as a feature report and read the answer back as feature report `request[0]`, a
/// few times while it is our own request read back. Returns an empty frame when nothing else came.
fn ask_by_feature(io: &mut impl HidIo, path: &CStr, request: &[u8; FRAME_LENGTH]) -> Res<Vec<u8>> {
    io.send_feature_report(path, request)?;
    for _ in 0..FEATURE_READS {
        sleep_ms(FEATURE_WAIT_MS);
        let answer = io.get_feature_report(path, request[0], FRAME_LENGTH)?;
        // our own request read back is no answer
        if !answer.starts_with(request) {
            return Ok(answer);
        }
    }
    Ok(Vec::new())
}

fn read_by_feature(io: &mut impl HidIo, channel: &Channel, tenths: bool, two_charges: bool) -> Res<Reading> {
    let path = channel.path.as_c_str();
    let result = ask_by_feature_until_answered(io, path, tenths, two_charges);
    if let Err(e) = &result {
        if e != ASLEEP {
            forget_path(&FEATURE_ONLY, path);
        }
    }
    result
}

fn ask_by_feature_until_answered(io: &mut impl HidIo, path: &CStr, tenths: bool, two_charges: bool) -> Res<Reading> {
    io.acquire(path)?;
    let deadline = Instant::now() + RESPONSE_TIMEOUT;
    let mut off_in_a_row = 0;
    while Instant::now() < deadline {
        let status = parse_status(&ask_by_feature(io, path, &STATUS_REQUEST)?);
        if status == Some(false) {
            off_in_a_row += 1;
            if off_in_a_row >= OFF_ANSWERS {
                return Err(ASLEEP.into());
            }
        } else {
            off_in_a_row = 0;
            if let Some(reading) = parse_frame_with(&ask_by_feature(io, path, &BATTERY_REQUEST)?, tenths, two_charges) {
                return Ok(reading);
            }
        }
        sleep_ms(REPOKE_MS);
    }
    Err(TIMEOUT.into())
}

/// The Redragon split (see SPLIT): ask on the command collection, read the answer on `answers`.
fn read_split(io: &mut impl HidIo, channel: &Channel, answers: &Channel, tenths: bool, two_charges: bool) -> Res<Reading> {
    let out = channel.path.as_c_str();
    let input = answers.path.as_c_str();
    io.acquire(out)?;
    io.acquire(input)?;
    io.read_queued(input)?;
    let mut by_write = false;
    let deadline = Instant::now() + RESPONSE_TIMEOUT;
    let mut next_poke = Instant::now();
    let mut off_in_a_row = 0;
    let mut connected: Option<bool> = None;
    while Instant::now() < deadline {
        if Instant::now() >= next_poke {
            split_send(io, out, &STATUS_REQUEST, &mut by_write)?;
            if connected != Some(false) {
                split_send(io, out, &BATTERY_REQUEST, &mut by_write)?;
            }
            next_poke = Instant::now() + REPOKE;
        }
        let frame = io.read(input, READ_SLICE_MS)?;
        if let Some(reading) = parse_frame_with(&frame, tenths, two_charges) {
            return Ok(reading);
        }
        match parse_status(&frame) {
            Some(true) => {
                connected = Some(true);
                off_in_a_row = 0;
            }
            Some(false) => {
                connected = Some(false);
                off_in_a_row += 1;
                if off_in_a_row >= OFF_ANSWERS {
                    return Err(ASLEEP.into());
                }
            }
            None => {}
        }
    }
    Err(TIMEOUT.into())
}

/// A request on the split's command collection: feature report 8 where the receiver has one, a
/// plain write once it refuses that (25a7:fa70 has no feature report 8).
fn split_send(io: &mut impl HidIo, out: &CStr, request: &[u8], by_write: &mut bool) -> Res<()> {
    if !*by_write {
        match io.send_feature_report(out, request) {
            Ok(()) => return Ok(()),
            Err(_) => *by_write = true,
        }
    }
    io.write(out, request).map(|_| ())
}

/// Ask whether the receiver has the mouse, and for the battery only while it says yes. A battery
/// request makes the receiver try to reach the mouse, and while it tries, its status answer can say
/// "connected" for a mouse that is asleep or off (seen on a VXE R1 Pro), so the status question
/// goes on until the battery answers. A receiver that never answers it gets the battery request
/// anyway.
fn read_by_input(io: &mut impl HidIo, channel: &Channel, tenths: bool, two_charges: bool) -> Res<Reading> {
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    io.read_queued(path)?; // a late reply to an old request is stale

    let deadline = Instant::now() + RESPONSE_TIMEOUT;
    let mut next_poke = Instant::now();
    let mut pokes = 0u32;
    let mut connected: Option<bool> = None; // the latest status answer
    let mut off_in_a_row = 0;
    while Instant::now() < deadline {
        if Instant::now() >= next_poke {
            io.write_keeping_handle(path, &STATUS_REQUEST)?;
            if connected == Some(true) || (connected.is_none() && pokes > 0) {
                io.write_keeping_handle(path, &BATTERY_REQUEST)?;
            }
            pokes += 1;
            next_poke = Instant::now() + REPOKE;
        }
        let frame = io.read(path, READ_SLICE_MS)?;
        if let Some(reading) = parse_frame_with(&frame, tenths, two_charges) {
            return Ok(reading);
        }
        match parse_status(&frame) {
            Some(true) => {
                if connected != Some(true) {
                    next_poke = Instant::now(); // ask for the battery straight away
                }
                connected = Some(true);
                off_in_a_row = 0;
            }
            Some(false) => {
                connected = Some(false);
                off_in_a_row += 1;
                if off_in_a_row >= OFF_ANSWERS {
                    return Err(ASLEEP.into());
                }
            }
            None => {}
        }
    }
    Err(TIMEOUT.into())
}

/// Whether this device's level comes in tenths (TENTHS_RECEIVERS). On its cable the mouse shows up
/// under its own wired id, which the poller reads for the receiver's card and marks with `saved_as`
/// (the card's id, "vendor:product:serial"). That read keeps the receiver's scale: on 2.0.9 the VSG
/// fell back to 0-10 on the cable (issue #224).
pub fn reads_tenths(d: &LogicalDevice) -> bool {
    TENTHS_RECEIVERS.contains(&d.product_id) || d.saved_as.as_deref().is_some_and(tenths_id)
}

/// JS `const [v, p] = String(id).split(':').map(Number)`: a 25a7 receiver that reads 0-10.
fn tenths_id(id: &str) -> bool {
    let mut parts = id.split(':').map(js_number);
    let vendor = parts.next().flatten();
    let product = parts.next().flatten();
    vendor == Some(f64::from(VENDOR_25A7)) && product.is_some_and(|p| TENTHS_RECEIVERS.iter().any(|&t| f64::from(t) == p))
}

/// JS `Number(text)` for the parts of a card id: surrounding whitespace is ignored, "" is 0, a
/// decimal, 0x, 0o or 0b number is its value, anything else is NaN (`None`).
fn js_number(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return Some(0.0);
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = t.strip_prefix(prefix) {
            if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                return None;
            }
            return u64::from_str_radix(digits, radix).ok().map(|v| v as f64);
        }
    }
    if t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E')) {
        return t.parse().ok();
    }
    None
}

impl Driver for Kysona {
    fn id(&self) -> &'static str {
        "kysona"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        matches(d)
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_battery(hid, d)
    }

    /// The mouse reappears under another product id while charging over its cable.
    fn has_wired_identity(&self) -> bool {
        true
    }
}

/// A scripted stand-in for the HID layer, like FakeDevice in test/hid-session.test.js. Shared with
/// the compx and mchose_mouse tests.
#[cfg(test)]
pub(crate) mod fake {
    use std::collections::{HashMap, VecDeque};
    use std::ffi::{CStr, CString};
    use std::time::Duration;

    use super::HidIo;
    use crate::Res;

    /// What a device sends back for a request: the input reports it queues.
    pub type Answer = fn(&[u8]) -> Vec<Vec<u8>>;

    #[derive(Default)]
    pub struct Dev {
        /// What each read returns, in order: a frame (empty: nothing came in time) or an error.
        /// Once it runs out, reads time out with no data, as a quiet device's do.
        pub reads: VecDeque<Res<Vec<u8>>>,
        /// Every write, whole, refused ones included.
        pub sent: Vec<Vec<u8>>,
        pub write_error: Option<String>,
        /// Input reports the device queues for each write it takes.
        pub on_write: Option<Answer>,
        /// Feature reports to return, in order; `None`, or running out, reads back the last one sent.
        pub features: VecDeque<Option<Vec<u8>>>,
        pub feature_error: Option<String>,
        /// Every feature report sent, refused ones included.
        pub features_sent: Vec<Vec<u8>>,
        pub send_feature_error: Option<String>,
        /// Every HidD_SetOutputReport, refused ones included.
        pub outputs_sent: Vec<Vec<u8>>,
        pub output_error: Option<String>,
        /// Input reports the device queues for each output report it takes.
        pub on_output: Option<Answer>,
    }

    #[derive(Default)]
    pub struct Fake {
        pub devices: HashMap<CString, Dev>,
        /// Every open fails with this while it is set.
        pub open_error: Option<String>,
    }

    impl Fake {
        pub fn dev(&mut self, path: &str) -> &mut Dev {
            self.devices.entry(CString::new(path).unwrap()).or_default()
        }

        fn at(&mut self, path: &CStr) -> Res<&mut Dev> {
            if let Some(e) = &self.open_error {
                return Err(e.clone());
            }
            Ok(self.devices.entry(path.to_owned()).or_default())
        }
    }

    impl HidIo for Fake {
        fn acquire(&mut self, path: &CStr) -> Res<()> {
            self.at(path).map(|_| ())
        }

        fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            match self.at(path)?.reads.pop_front() {
                Some(next) => next,
                None => {
                    if timeout_ms > 0 {
                        std::thread::sleep(Duration::from_millis(timeout_ms as u64));
                    }
                    Ok(Vec::new())
                }
            }
        }

        fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
            let mut frames = Vec::new();
            while frames.len() < 64 {
                let frame = self.read(path, 0)?;
                if frame.is_empty() {
                    break;
                }
                frames.push(frame);
            }
            Ok(frames)
        }

        fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
            let dev = self.at(path)?;
            dev.sent.push(bytes.to_vec());
            if let Some(e) = &dev.write_error {
                return Err(e.clone());
            }
            if let Some(answer) = dev.on_write {
                dev.reads.extend(answer(bytes).into_iter().map(Ok));
            }
            Ok(bytes.len())
        }

        fn write_keeping_handle(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.write(path, bytes)
        }

        fn get_feature_report(&mut self, path: &CStr, _report_id: u8, _length: usize) -> Res<Vec<u8>> {
            let dev = self.at(path)?;
            if let Some(e) = &dev.feature_error {
                return Err(e.clone());
            }
            let next = dev.features.pop_front().flatten();
            Ok(next.or_else(|| dev.features_sent.last().cloned()).unwrap_or_default())
        }

        fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
            let dev = self.at(path)?;
            dev.features_sent.push(bytes.to_vec());
            match &dev.send_feature_error {
                Some(e) => Err(e.clone()),
                None => Ok(()),
            }
        }

        fn send_output_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
            let dev = self.at(path)?;
            dev.outputs_sent.push(bytes.to_vec());
            if let Some(e) = &dev.output_error {
                return Err(e.clone());
            }
            if let Some(answer) = dev.on_output {
                dev.reads.extend(answer(bytes).into_iter().map(Ok));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::fake::Fake;
    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;

    /// A device whose collections have the given paths. Paths are unique per test: the remembered
    /// feature-only and split paths are shared by every test in the process.
    fn device(vendor_id: u16, product_id: u16, channels: &[(u16, u16, &str)]) -> LogicalDevice {
        let pages: Vec<(u16, u16)> = channels.iter().map(|(p, u, _)| (*p, *u)).collect();
        let mut d = test_device(vendor_id, product_id, "test", &pages);
        for (c, (_, _, path)) in d.channels.iter_mut().zip(channels) {
            c.path = CString::new(*path).unwrap();
        }
        d
    }

    /// hid-session.test.js `mouse()`: one 0xFF02/0x0002 collection, no ids.
    fn mouse(path: &str) -> LogicalDevice {
        device(0, 0, &[(0xff02, 2, path)])
    }

    fn reply(capacity: u8, charging: u8) -> Vec<u8> {
        vec![8, 4, 0, 0, 0, 0, capacity, charging, 0x0f, 0xa0]
    }

    fn hex(text: &str) -> Vec<u8> {
        text.split(' ').map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    // Status answers exactly as a VXE R1 Pro receiver sent them, with the mouse on and off.
    fn status_on() -> Vec<u8> {
        hex("08 03 00 00 00 01 01 b5 b6 0d 00 00 00 00 00 00 d0")
    }

    fn status_off() -> Vec<u8> {
        hex("08 03 00 00 00 01 00 b5 b6 0d 00 00 00 00 00 00 d1")
    }

    /// A 17-byte report with the status checksum (hid-session.test.js `frame9`).
    fn frame9(bytes: &[u8]) -> Vec<u8> {
        let mut f = bytes.to_vec();
        f.resize(17, 0);
        let sum = f[..16].iter().fold(0u8, |s, b| s.wrapping_add(*b));
        f[16] = 0x55u8.wrapping_sub(sum);
        f
    }

    fn script(fake: &mut Fake, path: &str, reads: Vec<Vec<u8>>) {
        fake.dev(path).reads = reads.into_iter().map(Ok).collect();
    }

    fn could_not_read() -> Res<Vec<u8>> {
        Err("could not read data from device".into())
    }

    fn commands(sent: &[Vec<u8>]) -> Vec<u8> {
        sent.iter().map(|f| f[1]).collect()
    }

    fn capacity(r: Res<Reading>) -> u8 {
        r.unwrap().capacity
    }

    fn detected(d: &LogicalDevice) -> Option<&'static str> {
        detect(d).map(|x| x.id())
    }

    // test/check-1208.test.js 'Redragon King Pro 4K receiver 3554:f54f is already read as a Compx (VXE
    // family) receiver (issue #432)'
    #[test]
    fn redragon_king_pro_4k_receiver_is_read_as_a_compx_receiver() {
        // The collections other projects saw on this receiver: FF02:0002, FF03:0000, FF04:0002.
        let d = test_device(0x3554, 0xf54f, "", &[(0xff02, 2), (0xff03, 0), (0xff04, 2)]);
        assert_eq!(detected(&d), Some("kysona"));
    }

    // test/check-1203 'Ardor Gaming Renegade 25a7:fa4a (#406): the receiver counts in tens, 07 = 70 %'
    #[test]
    fn ardor_gaming_renegade_counts_in_tens() {
        let renegade = test_device(0x25a7, 0xfa4a, "Compx 2.4G Wireless Receiver", &[(0xff02, 0x02), (0xff04, 0x02), (0xff01, 0)]);
        assert!(reads_tenths(&renegade));
        // #406's scan, as BatteryTray #18's owner captured it with Ardor's utility at 70 %.
        let frame = [0x09, 0x04, 0x00, 0x00, 0x00, 0x02, 0x07, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0x3f];
        assert_eq!(parse_frame(&frame, true).unwrap().capacity, 70);
        assert_eq!(detected(&renegade), Some("kysona"));
    }

    // test/check-1205.test.js on upgrade-electron.
    #[test]
    fn hecate_g3m_pro_receiver_35bb_d3fb_is_read_with_the_08_04_request() {
        // The collections from the owner's scan (issue #391).
        let channels = [(1, 6), (1, 2), (0xff03, 0), (0x0c, 1), (1, 0x80), (0xff02, 2), (0xff04, 2)];
        assert_eq!(detected(&test_device(0x35bb, 0xd3fb, "", &channels)), Some("kysona"));
        assert!(!Kysona.matches(&test_device(0x35bb, 0xa228, "", &channels)), "other HECATE ids are not claimed");
    }

    // test/check-1222.test.js 'CHERRY XTRFY 1K receiver 046a:0330 is read with the Compx mouse frame' (#594)
    #[test]
    fn cherry_xtrfy_1k_receiver_046a_0330_is_read_with_the_compx_mouse_frame() {
        let channels = [(0xff05, 0), (0xff03, 0), (0x0c, 1), (1, 0x80), (0xff02, 2), (0xff04, 2), (1, 2), (1, 6)];
        assert_eq!(detected(&test_device(0x046a, 0x0330, "Cherry XTRFY 1K Mouse Receiver", &channels)), Some("kysona"));
        assert_eq!(detected(&test_device(0x046a, 0x0332, "CHERRY XTRFY M64", &channels)), Some("kysona"));
        let frame = [0x08, 0x04, 0, 0, 0, 0x02, 0x5f, 0, 0x0f, 0xf4, 0, 0, 0, 0, 0, 0, 0xe5];
        let reading = parse_frame(&frame, false).unwrap();
        assert_eq!((reading.capacity, reading.charging, reading.voltage_mv), (95, Some(false), Some(4084)));
        // CHERRY's other products keep their own drivers
        assert_ne!(detected(&test_device(0x046a, 0xa087, "", &channels)), Some("kysona"));
    }

    #[test]
    fn dareu_a950_air_and_its_receiver_are_claimed_by_the_compx_chip_reader() {
        // issue #392
        let channels = [(1, 2), (0xff05, 0), (0xff03, 0), (0x0c, 1), (1, 0x80), (0xff02, 2), (0xff04, 2), (1, 6)];
        assert_eq!(detected(&test_device(0x260d, 0x1174, "", &channels)), Some("kysona"));
        assert_eq!(detected(&test_device(0x260d, 0x1175, "", &channels)), Some("kysona"));
    }

    // test/check-1212.test.js 'Pulsar mice: the level comes from the voltage, as Pulsar's own
    // configurator works it out (#467)'
    #[test]
    fn pulsar_level_comes_from_the_voltage_as_pulsars_configurator_works_it_out() {
        assert_eq!(pulsar_level(Some(3800), false), Some(40));
        assert_eq!(pulsar_level(Some(4000), false), Some(75));
        assert_eq!(pulsar_level(Some(4110), false), Some(100));
        assert_eq!(pulsar_level(Some(4200), true), Some(99));
        assert_eq!(pulsar_level(Some(3050), false), Some(1), "0 is nudged to 1, as in Pulsar's code");
        assert_eq!(pulsar_level(Some(2900), false), None, "below the table: the mouse's own byte stays");
        assert_eq!(pulsar_level(Some(0), false), None);
        assert_eq!(pulsar_level(None, false), None);
        // inside a step, and 15 nudged to 16
        assert_eq!(pulsar_level(Some(3450), false), Some(8));
        assert_eq!(pulsar_level(Some(3540), false), Some(16));
        assert_eq!(pulsar_level(Some(3600), false), Some(20));
    }

    // test/devices-30b.test.js 'Corsair SABRE v2 PRO speaks the Compx frame; 2 is charging too'
    #[test]
    fn corsair_sabre_v2_pro_speaks_the_compx_frame_2_is_charging_too() {
        for (state, charging) in [(0, false), (1, true), (2, true)] {
            let mut fake = Fake::default();
            let path = ["sabre-0", "sabre-1", "sabre-2"][usize::from(state)];
            let sabre = device(0x1b1c, 0x2b2a, &[(0xff02, 2, path)]);
            assert_eq!(detected(&sabre), Some("kysona"));
            script(&mut fake, path, vec![vec![], status_on(), reply(50, state)]);
            let reading = read_mouse(&mut fake, &sabre).unwrap();
            assert_eq!((reading.capacity, reading.charging), (50, Some(charging)));
        }
    }

    // test/check-1212.test.js 'Redragon King Pro 4K receivers use the voltage table, other 3554 ids keep
    // the mouse's byte (#432)'
    // test/check-1212.test.js 'DAREU Compx receivers: charging state 2 is charging too, other makers only 1
    // (#392)' (upgrade-electron a89926b)
    #[test]
    fn dareu_compx_receivers_charging_state_2_is_charging_too_other_makers_only_1() {
        let f = [0x08, 0x04, 0, 0, 0, 0, 60, 2, 0x0f, 0xa0];
        assert_eq!(parse_frame(&f, false).unwrap().charging, Some(false));
        assert_eq!(parse_frame_with(&f, false, true).unwrap().charging, Some(true));
        assert_eq!(parse_frame(&[0x08, 0x04, 0, 0, 0, 0, 60, 1, 0, 0], false).unwrap().charging, Some(true));
        assert_eq!(parse_frame_with(&[0x08, 0x04, 0, 0, 0, 0, 100, 2, 0, 0], false, true).unwrap().charging, Some(false), "full");
        // a whole read: DAREU's receiver gets state 2 as charging, another maker's doesn't
        let mut fake = Fake::default();
        let dareu = device(0x260d, 0x1175, &[(0xff02, 2, "dareu-2")]);
        script(&mut fake, "dareu-2", vec![vec![], status_on(), reply(60, 2)]);
        assert_eq!(read_mouse(&mut fake, &dareu).unwrap().charging, Some(true));
        let vxe = device(0x3554, 0xf58c, &[(0xff02, 2, "vxe-2")]);
        script(&mut fake, "vxe-2", vec![vec![], status_on(), reply(60, 2)]);
        assert_eq!(read_mouse(&mut fake, &vxe).unwrap().charging, Some(false));
    }

    #[test]
    fn king_pro_4k_receivers_use_the_voltage_table_other_3554_ids_keep_the_mouses_byte() {
        let d = |v, p| device(v, p, &[(0xff02, 2, "kp-a"), (0xff04, 2, "kp-b")]);
        assert!(uses_voltage(&d(0x3554, 0xf54f)));
        assert!(uses_voltage(&d(0x3554, 0xf54c)));
        assert!(uses_voltage(&d(0x3554, 0xf54d)));
        assert!(uses_voltage(&d(0x3710, 0x5406)));
        assert!(!uses_voltage(&d(0x3554, 0xf58c)));
        assert_eq!(detected(&d(0x3554, 0xf54f)), Some("kysona"));
        let mut fake = Fake::default();
        let king = device(0x3554, 0xf54f, &[(0xff02, 2, "k-king")]);
        script(&mut fake, "k-king", vec![vec![], status_on(), reply(88, 0)]);
        assert_eq!(read_mouse(&mut fake, &king).unwrap().capacity, 75, "4000 mV");
    }

    // test/check-1212.test.js 'Scyrox S-center receivers: level from the voltage, the reporter's
    // 3641 mV is 23 % (#506)'
    #[test]
    fn scyrox_s_center_receivers_level_from_the_voltage_3641_mv_is_23() {
        let d = |p| device(0x3554, p, &[(0xff02, 2, "sc-a")]);
        for p in [0xf517, 0xf5f4, 0xf5f7, 0xf515, 0xf5f6] {
            assert!(uses_voltage(&d(p)), "{p:04x}");
            assert!(crate::unconfirmed::IDS.contains(&format!("3554:{p:04x}").as_str()), "{p:04x}");
        }
        assert!(!uses_voltage(&d(0xf500)));
        assert_eq!(pulsar_level(Some(3641), false), Some(23));
    }

    #[test]
    fn only_a_pulsar_mouse_gets_the_level_from_its_voltage() {
        // reply() carries 0x0FA0 = 4000 mV, which Pulsar's table puts at 75 %
        for (vendor, path, want) in [(0x3710, "k-pulsar", 75), (0x3554, "k-not-pulsar", 88)] {
            let mut fake = Fake::default();
            let d = device(vendor, 0x5406, &[(0xff02, 2, path)]);
            script(&mut fake, path, vec![vec![], status_on(), reply(88, 0)]);
            let reading = read_mouse(&mut fake, &d).unwrap();
            assert_eq!((reading.capacity, reading.voltage_mv), (want, Some(4000)), "{vendor:04x}");
        }
    }

    #[test]
    fn two_no_mouse_answers_mean_asleep() {
        let mut fake = Fake::default();
        let d = mouse("k-asleep");
        script(&mut fake, "k-asleep", vec![vec![], status_off(), vec![], vec![], vec![], vec![], vec![], status_off()]);
        assert_eq!(read_battery(&mut fake, &d), Err("mouse is asleep".to_string()));
    }

    #[test]
    fn one_no_mouse_answer_while_the_switch_moves_is_not_enough() {
        let mut fake = Fake::default();
        let d = mouse("k-switch");
        script(&mut fake, "k-switch", vec![vec![], status_off(), status_on(), status_off(), reply(88, 0)]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 88);
    }

    #[test]
    fn connected_from_a_receiver_busy_reaching_a_sleeping_mouse_is_not_trusted() {
        // As seen with two programs asking at once: "connected" first, then the truth.
        let mut fake = Fake::default();
        let d = mouse("k-busy");
        script(&mut fake, "k-busy", vec![vec![], status_on(), vec![], vec![], status_off(), vec![], vec![], status_off()]);
        assert_eq!(read_battery(&mut fake, &d), Err(ASLEEP.to_string()));
    }

    #[test]
    fn no_battery_request_while_the_receiver_has_no_mouse() {
        let mut fake = Fake::default();
        let d = mouse("k-nobattery");
        script(&mut fake, "k-nobattery", vec![vec![], status_off(), vec![], vec![], status_off()]);
        assert_eq!(read_battery(&mut fake, &d), Err(ASLEEP.to_string()));
        let sent = commands(&fake.dev("k-nobattery").sent);
        assert!(!sent.is_empty() && !sent.contains(&0x04), "sent {sent:?}");
    }

    #[test]
    fn battery_is_asked_straight_away_once_the_receiver_has_the_mouse() {
        let mut fake = Fake::default();
        let d = mouse("k-straight");
        script(&mut fake, "k-straight", vec![vec![], status_on(), vec![], reply(77, 0)]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 77);
        assert_eq!(commands(&fake.dev("k-straight").sent), [0x03, 0x03, 0x04]);
        // the requests go out whole, checksums included
        assert_eq!(fake.dev("k-straight").sent[0], STATUS_REQUEST.to_vec());
        assert_eq!(fake.dev("k-straight").sent[2], BATTERY_REQUEST.to_vec());
    }

    #[test]
    fn no_mouse_answers_with_a_wrong_checksum_are_ignored() {
        let mut fake = Fake::default();
        let d = mouse("k-badsum");
        let mut corrupt = status_off();
        corrupt[16] = 0xd0;
        script(&mut fake, "k-badsum", vec![vec![], corrupt.clone(), corrupt, reply(73, 0)]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 73);
    }

    #[test]
    fn a_battery_answer_wins_over_a_stale_no_mouse() {
        let mut fake = Fake::default();
        let d = mouse("k-stale");
        script(&mut fake, "k-stale", vec![vec![], status_off(), reply(90, 0)]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 90);
    }

    #[test]
    fn a_feature_only_receiver_is_asked_with_feature_reports() {
        // #92, #196
        let mut fake = Fake::default();
        let d = mouse("k-feature");
        let dev = fake.dev("k-feature");
        dev.reads = vec![could_not_read()].into();
        let mut battery = reply(80, 0);
        battery.resize(17, 0);
        dev.features = vec![Some(status_on()), Some(battery)].into();
        assert_eq!(capacity(read_battery(&mut fake, &d)), 80);
        assert_eq!(commands(&fake.dev("k-feature").features_sent), [0x03, 0x04]);
        // remembered: the next read goes straight to feature reports
        let mut battery = reply(79, 0);
        battery.resize(17, 0);
        fake.dev("k-feature").features = vec![Some(status_on()), Some(battery)].into();
        assert_eq!(capacity(read_battery(&mut fake, &d)), 79);
        assert!(fake.dev("k-feature").sent.is_empty(), "no output report written");
    }

    #[test]
    fn on_a_feature_only_receiver_our_own_request_read_back_is_not_no_mouse() {
        let mut fake = Fake::default();
        let d = mouse("k-echo");
        let dev = fake.dev("k-echo");
        dev.reads = vec![could_not_read()].into();
        let mut battery = reply(64, 0);
        battery.resize(17, 0);
        dev.features = vec![None, None, Some(status_on()), Some(battery)].into();
        assert_eq!(capacity(read_battery(&mut fake, &d)), 64);
    }

    #[test]
    fn when_the_command_collection_fails_both_ways_the_next_one_is_asked_and_the_error_names_both() {
        let mut fake = Fake::default();
        let first = fake.dev("k-both-a");
        first.reads = vec![could_not_read()].into();
        first.feature_error = Some("could not get feature report".into());
        script(&mut fake, "k-both-b", vec![vec![], reply(55, 0)]);
        let d = device(0, 0, &[(0xff02, 2, "k-both-a"), (0xff04, 2, "k-both-b")]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 55);

        let a = fake.dev("k-both-c");
        a.reads = vec![could_not_read()].into();
        a.feature_error = Some("could not get feature report".into());
        fake.dev("k-both-d").write_error = Some("Cannot write to hid device".into());
        let both = device(0, 0, &[(0xff02, 2, "k-both-c"), (0xff03, 0, "k-both-d")]);
        let e = read_battery(&mut fake, &both).unwrap_err();
        assert_eq!(
            e,
            "ff02:0002 could not read data from device (feature reports: could not get feature report); \
             ff03:---- Cannot write to hid device"
        );
    }

    #[test]
    fn status_answers_are_checked_like_linux_checks_them() {
        assert_eq!(parse_status(&status_on()), Some(true));
        assert_eq!(parse_status(&status_off()), Some(false));
        let mut corrupt = status_off();
        corrupt[16] = 0xd0; // checksum of the "on" frame
        assert_eq!(parse_status(&corrupt), None);
        assert_eq!(parse_status(&reply(50, 0)), None);
        assert_eq!(parse_status(&[8, 3, 0, 0, 0, 1, 1]), None, "too short to carry a checksum");
        assert_eq!(parse_status(&[]), None);
        // report 9 too (the split), and a level other than 0/1 is no status
        assert_eq!(parse_status(&frame9(&[9, 3, 0, 0, 0, 1, 1])), Some(true));
        assert_eq!(parse_status(&frame9(&[8, 3, 0, 0, 0, 1, 2])), None);
        // the requests carry the same checksum the answers do
        assert_eq!(frame9(&[8, 3]), STATUS_REQUEST.to_vec());
        assert_eq!(frame9(&[8, 4]), BATTERY_REQUEST.to_vec());
    }

    #[test]
    fn reads_a_reply_and_again_on_the_next_poll() {
        let mut fake = Fake::default();
        let d = mouse("k-reply");
        script(&mut fake, "k-reply", vec![vec![], reply(65, 1)]);
        assert_eq!(read_battery(&mut fake, &d), Ok(Reading::new(65, true).with_voltage(4000)));
        script(&mut fake, "k-reply", vec![vec![], reply(64, 0)]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 64);
    }

    #[test]
    fn discards_a_late_reply_left_over_from_an_earlier_request() {
        let mut fake = Fake::default();
        let d = mouse("k-late");
        script(&mut fake, "k-late", vec![reply(99, 0), vec![], reply(70, 0)]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 70);
    }

    #[test]
    fn skips_zeroed_not_ready_frames() {
        let mut fake = Fake::default();
        let d = mouse("k-zero");
        script(&mut fake, "k-zero", vec![vec![], reply(0, 0), reply(42, 0)]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 42);
    }

    #[test]
    fn a_rejected_write_fails_the_read_and_stops_writing() {
        let mut fake = Fake::default();
        let d = mouse("k-nowrite");
        fake.dev("k-nowrite").write_error = Some("Cannot write to hid device".into());
        let e = read_battery(&mut fake, &d).unwrap_err();
        assert!(e.contains("Cannot write"), "{e}");
        assert_eq!(fake.dev("k-nowrite").sent.len(), 1);
    }

    #[test]
    fn a_failed_read_both_ways_fails_and_the_next_poll_tries_input_reports_again() {
        let mut fake = Fake::default();
        let d = mouse("k-failed");
        let dev = fake.dev("k-failed");
        dev.reads = vec![could_not_read()].into();
        dev.feature_error = Some("could not get feature report".into()); // not a feature-only receiver either
        let e = read_battery(&mut fake, &d).unwrap_err();
        assert!(e.contains("could not read"), "{e}");
        fake.dev("k-failed").feature_error = None;
        script(&mut fake, "k-failed", vec![vec![], reply(30, 0)]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 30);
    }

    #[test]
    fn a_failed_open_can_be_retried() {
        let mut fake = Fake::default();
        let d = mouse("k-open");
        fake.open_error = Some("cannot open device with path x".into());
        let e = read_battery(&mut fake, &d).unwrap_err();
        assert!(e.contains("cannot open"), "{e}");
        fake.open_error = None;
        script(&mut fake, "k-open", vec![vec![], reply(30, 0)]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 30);
    }

    #[test]
    fn a_receiver_that_refuses_writes_on_ff02_is_tried_on_its_other_vendor_collections() {
        let mut fake = Fake::default();
        fake.dev("k-fa09-ff02").write_error = Some("Cannot write to hid device".into());
        script(&mut fake, "k-fa09-ff04", vec![vec![], reply(66, 0)]);
        let d = device(0, 0, &[(0x01, 2, "k-fa09-mouse"), (0xff04, 2, "k-fa09-ff04"), (0xff02, 2, "k-fa09-ff02")]);
        assert_eq!(capacity(read_battery(&mut fake, &d)), 66);
        assert_eq!(fake.dev("k-fa09-ff02").sent.len(), 1, "the command collection is still tried first");
        assert!(fake.dev("k-fa09-mouse").sent.is_empty(), "never the mouse collection");
    }

    #[test]
    fn when_every_collection_refuses_writes_that_is_the_error() {
        let mut fake = Fake::default();
        fake.dev("k-only-ff02").write_error = Some("Cannot write to hid device".into());
        let d = mouse("k-only-ff02");
        assert_eq!(read_battery(&mut fake, &d), Err("Cannot write to hid device".to_string()));
    }

    #[test]
    fn other_errors_stop_at_the_first_collection() {
        let mut fake = Fake::default();
        let d = device(0, 0, &[(0xff02, 2, "k-timeout-a"), (0xff04, 2, "k-timeout-b")]);
        let started = Instant::now();
        assert_eq!(read_battery(&mut fake, &d), Err(TIMEOUT.to_string()));
        assert!(started.elapsed() >= RESPONSE_TIMEOUT);
        assert!(fake.dev("k-timeout-b").sent.is_empty());
        // a quiet receiver is poked every 500 ms: status first, then status and battery
        let sent = commands(&fake.dev("k-timeout-a").sent);
        assert_eq!(&sent[..3], [0x03, 0x03, 0x04]);
        assert!(sent.len() >= 5 && sent.len() <= 15, "sent {sent:?}");
    }

    #[test]
    fn no_command_channel() {
        let mut fake = Fake::default();
        let d = device(0x3554, 0xf58a, &[(0x01, 2, "k-none"), (0xff04, 2, "k-none-ff04")]);
        assert_eq!(read_battery(&mut fake, &d), Err("no command channel".to_string()));
    }

    #[test]
    fn a_card_saved_for_the_compx_keyboard_receiver_is_read_with_the_compx_protocol() {
        let mut fake = Fake::default();
        let mut push = vec![0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 0x47, 0x01];
        push.resize(19, 0);
        push.push(push.iter().fold(0u8, |s, b| s.wrapping_add(*b)));
        script(&mut fake, "k-fa09-cmd", vec![vec![], push]);
        let receiver = device(0x3554, 0xfa09, &[(0xff02, 2, "k-fa09-cmd")]);
        assert_eq!(read_battery(&mut fake, &receiver), Ok(Reading::new(71, false)));
        let sent = commands(&fake.dev("k-fa09-cmd").sent);
        assert!(sent.contains(&0x05) && sent.contains(&0x4a), "session and battery requests in report 0x13 format");
        assert!(fake.dev("k-fa09-cmd").sent.iter().all(|f| f[0] == 0x13));
    }

    /// hid-session.test.js `redragon()`: the request goes out as feature report 8 on 0xFF02, the
    /// answer comes back as input report 9 on 0xFF01 (issues #92, #224).
    fn redragon(fake: &mut Fake, name: &str, answers: Vec<Vec<u8>>) -> LogicalDevice {
        let command = format!("{name}-ff02");
        let input = format!("{name}-ff01");
        fake.dev(&command).reads = vec![could_not_read()].into();
        script(fake, &input, answers);
        device(0, 0, &[(0xff02, 2, &command), (0xff01, 0, &input)])
    }

    #[test]
    fn a_redragon_receiver_is_asked_on_ff02_and_answers_with_report_9_on_ff01_level_0_to_10() {
        let mut fake = Fake::default();
        let d = redragon(&mut fake, "k-redragon", vec![vec![], frame9(&[9, 3, 0, 0, 0, 1, 1]), frame9(&[9, 4, 0, 0, 0x0a, 1, 8, 0])]);
        assert_eq!(read_battery(&mut fake, &d), Ok(Reading::new(80, false)));
        assert_eq!(&commands(&fake.dev("k-redragon-ff02").features_sent)[..2], [0x03, 0x04]);
        assert_eq!(fake.dev("k-redragon-ff02").features_sent[0], STATUS_REQUEST.to_vec());
        // remembered: the next read goes straight to the split, without an input read on 0xFF02
        fake.dev("k-redragon-ff02").reads = vec![Ok(reply(12, 0))].into();
        script(&mut fake, "k-redragon-ff01", vec![vec![], frame9(&[9, 4, 0, 0, 0, 2, 64, 1])]);
        assert_eq!(read_battery(&mut fake, &d), Ok(Reading::new(64, true)));
        assert_eq!(fake.dev("k-redragon-ff02").reads.len(), 1, "0xFF02 was not read");
    }

    #[test]
    fn report_9_with_a_percent_level_and_charging() {
        assert_eq!(parse_frame(&frame9(&[9, 4, 0, 0, 0, 2, 64, 1]), false), Some(Reading::new(64, true)));
        assert_eq!(parse_frame(&frame9(&[9, 4, 0, 0, 0, 1, 0x85, 0]), false), Some(Reading::new(50, true)));
        assert_eq!(parse_frame(&frame9(&[9, 4, 0, 0, 0, 1, 0, 0]), false), None);
        assert_eq!(parse_frame(&frame9(&[9, 0x0a, 0, 0, 0, 1, 5, 0]), false), None);
        // the partial port's vector: tenths by byte 5, charging by bit 7
        assert_eq!(parse_frame(&[0x09, 0x04, 0, 0, 0, 0x01, 0x87, 0, 0], false), Some(Reading::new(70, true)));
    }

    #[test]
    fn a_redragon_receiver_saying_twice_it_has_no_mouse_means_asleep() {
        let mut fake = Fake::default();
        let d = redragon(&mut fake, "k-redragon-off", vec![vec![], frame9(&[9, 3, 0, 0, 0, 1, 0]), frame9(&[9, 3, 0, 0, 0, 1, 0])]);
        assert_eq!(read_battery(&mut fake, &d), Err(ASLEEP.to_string()));
        // asleep is no failure of the split: it is not remembered as feature-only
        assert!(!path_known(&FEATURE_ONLY, &CString::new("k-redragon-off-ff02").unwrap()));
        // and no battery request goes out once it says it has no mouse
        assert_eq!(commands(&fake.dev("k-redragon-off-ff02").features_sent), [0x03, 0x04]);
    }

    #[test]
    fn the_vsg_aquila_fly_reads_0_to_10_and_100_on_the_cable_is_full() {
        // #224
        assert_eq!(parse_frame(&frame9(&[9, 4, 0, 0, 0, 2, 6, 0]), true), Some(Reading::new(60, false)));
        assert_eq!(parse_frame(&frame9(&[9, 4, 0, 0, 0, 2, 8, 1]), true), Some(Reading::new(80, true)));
        assert_eq!(parse_frame(&frame9(&[9, 4, 0, 0, 0, 2, 10, 1]), true), Some(Reading::new(100, false)));
        assert_eq!(parse_frame(&frame9(&[9, 4, 0, 0, 0, 2, 6, 0]), false), Some(Reading::new(6, false)));
        let mut fake = Fake::default();
        let mut d = redragon(&mut fake, "k-vsg", vec![vec![], frame9(&[9, 4, 0, 0, 0, 2, 7, 0])]);
        d.product_id = 0xfa3f;
        assert_eq!(capacity(read_battery(&mut fake, &d)), 70);
    }

    #[test]
    fn a_split_receiver_without_feature_report_8_is_asked_by_plain_write() {
        // 25a7:fa70 (issue #151)
        let mut fake = Fake::default();
        let d = redragon(&mut fake, "k-fa70", vec![vec![], frame9(&[9, 4, 0, 0, 0, 2, 45, 0])]);
        fake.dev("k-fa70-ff02").send_feature_error = Some("could not send feature report to device".into());
        assert_eq!(read_battery(&mut fake, &d), Ok(Reading::new(45, false)));
        let command = fake.dev("k-fa70-ff02");
        assert_eq!(command.features_sent.len(), 1, "the feature report is tried once");
        // the status request refused as a feature report goes again as a plain write, then the battery
        assert_eq!(commands(&command.sent), [0x03, 0x04]);
        assert_eq!(command.sent[0], STATUS_REQUEST.to_vec());
    }

    #[test]
    fn a_feature_only_receiver_saying_twice_it_has_no_mouse_is_asleep_and_stays_feature_only() {
        let mut fake = Fake::default();
        let d = mouse("k-feature-off");
        let dev = fake.dev("k-feature-off");
        dev.reads = vec![could_not_read()].into();
        dev.features = vec![Some(status_off()), Some(status_off())].into();
        assert_eq!(read_battery(&mut fake, &d), Err(ASLEEP.to_string()));
        assert!(path_known(&FEATURE_ONLY, &CString::new("k-feature-off").unwrap()));
        assert_eq!(commands(&fake.dev("k-feature-off").features_sent), [0x03, 0x03], "no battery request");
    }

    #[test]
    fn battery_frames_report_8() {
        // 50 %, not charging, 3892 mV: what the user's VXE NordicMouse 1K dongle reported.
        let f = [0x08, 0x04, 0, 0, 0, 0, 50, 0, 0x0f, 0x34, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_frame(&f, false), Some(Reading::new(50, false).with_voltage(3892)));
        let mut charging = f;
        charging[7] = 1;
        assert_eq!(parse_frame(&charging, false).unwrap().charging, Some(true));
        charging[7] = 2;
        assert_eq!(parse_frame(&charging, false).unwrap().charging, Some(false));
        let mut full = f;
        full[6] = 100;
        full[7] = 1;
        assert_eq!(parse_frame(&full, false).unwrap().charging, Some(false)); // full on its cable is done
        let mut over = f;
        over[6] = 101;
        assert_eq!(parse_frame(&over, false), None);
        assert_eq!(parse_frame(&BATTERY_REQUEST, false), None); // our own request: level 0
        // HATOR Quasar 3 PRO (#261)
        let quasar = [0x08, 0x04, 0, 0, 0, 0x02, 0x5f, 0x00, 0x0f, 0xeb, 0, 0, 0, 0, 0, 0, 0xee];
        assert_eq!(parse_frame(&quasar, false), Some(Reading::new(95, false).with_voltage(0x0feb)));
    }

    #[test]
    fn short_frames_never_panic() {
        let frames: [&[u8]; 5] = [&[], &[0x08], &[0x08, 0x04], &[0x09, 0x04, 0, 0, 0, 0, 5], &[0x08, 0x04, 0, 0, 0, 0]];
        for f in frames {
            assert_eq!(parse_frame(f, false), None, "{f:?}");
            assert_eq!(parse_frame(f, true), None, "{f:?}");
            assert_eq!(parse_status(f), None, "{f:?}");
        }
        // JS reads the missing bytes as undefined: not charging, and 0 in the voltage
        assert_eq!(parse_frame(&[0x08, 0x04, 0, 0, 0, 0, 50], false), Some(Reading::new(50, false).with_voltage(0)));
        assert_eq!(parse_frame(&[0x08, 0x04, 0, 0, 0, 0, 50, 1, 0x0f], false), Some(Reading::new(50, true).with_voltage(0x0f00)));
    }

    #[test]
    fn the_vsg_on_its_cable_keeps_the_receiver_scale() {
        // issue #224
        let mut wired = test_device(0x25a7, 0xfa40, "VSG", &[]);
        wired.saved_as = Some(format!("{}:{}:", 0x25a7, 0xfa3f));
        assert!(reads_tenths(&wired));
        assert!(!reads_tenths(&test_device(0x25a7, 0xfa40, "VSG", &[])));
        assert!(reads_tenths(&test_device(0x25a7, 0xfa3f, "VSG", &[])));
        wired.saved_as = Some(format!("{}:{}:", 0x1234, 0xfa3f));
        assert!(!reads_tenths(&wired));
        let frame8 = |level: u8, charging: u8| [0x08, 0x04, 0, 0, 0, 0, level, charging, 0x0f, 0xa0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_frame(&frame8(6, 1), true), Some(Reading::new(60, true).with_voltage(4000)));
        assert_eq!(parse_frame(&frame8(10, 1), true).unwrap().charging, Some(false));
        assert_eq!(parse_frame(&frame8(60, 1), false).unwrap().capacity, 60);
        let frame9 = [0x09, 0x04, 0, 0, 0, 0, 0x86, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_frame(&frame9, true), Some(Reading::new(60, true)));
    }

    #[test]
    fn the_redragon_m901p_ks_cable_reads_0_to_10_like_its_receiver() {
        let frame9 = [0x09, 0x04, 0x00, 0x00, 0x00, 0x00, 8, 0];
        assert_eq!(parse_frame(&frame9, true).unwrap().capacity, 80);
        assert!(reads_tenths(&test_device(0x25a7, 0xfa08, "M901P-KS", &[])));
        assert!(reads_tenths(&test_device(0x25a7, 0xfa07, "M901P-KS", &[])));
    }

    #[test]
    fn card_ids_are_read_like_js_number() {
        assert!(tenths_id("9639:64063:"));
        assert!(tenths_id("9639:64063"));
        assert!(tenths_id(" 9639 :64063:abc"));
        assert!(tenths_id("0x25a7:64007:"));
        assert!(!tenths_id("9639:64064:"));
        assert!(!tenths_id("9639"));
        assert!(!tenths_id(""));
        assert!(!tenths_id("abc:64063:"));
        assert_eq!(js_number(""), Some(0.0));
        assert_eq!(js_number("12"), Some(12.0));
        assert_eq!(js_number("0x"), None);
        assert_eq!(js_number("inf"), None);
        // JS Number also reads 0o and 0b prefixes, and nothing after a sign
        assert_eq!(js_number("0o22647"), Some(9639.0));
        assert_eq!(js_number("0b11"), Some(3.0));
        assert_eq!(js_number("0b12"), None);
        assert_eq!(js_number("-0x10"), None);
        assert!(tenths_id("0o22647:0xfa3f:"));
    }

    #[test]
    fn compx_chip_mice_use_the_vxe_protocol_other_chips_with_the_same_name_do_not() {
        let compx_layout = [(1, 2, "c1"), (1, 6, "c2"), (0xff02, 2, "c3"), (0xff04, 2, "c4"), (0xff03, 0, "c5")];
        assert_eq!(detected(&device(0x373b, 0x1085, &compx_layout)), Some("kysona")); // Linux hid-pulsar's ATK dongle
        assert_eq!(detected(&device(0x260d, 0x1074, &compx_layout)), Some("kysona"));
        assert_eq!(detected(&device(0x25a7, 0xfa07, &compx_layout)), Some("kysona"));
        let nearlink = [(1, 2, "n1"), (1, 6, "n2"), (0xffb1, 1, "n3"), (0xffb2, 1, "n4")];
        assert!(!matches(&device(0x373b, 0x108b, &nearlink)));
        let no_command = [(1, 2, "f1"), (0xff01, 0, "f2"), (0xff02, 2, "f3")];
        assert_eq!(detected(&device(0x25a7, 0xfa70, &no_command)), Some("kysona")); // issue #151: the split, by plain write
        assert!(!matches(&device(0x25a7, 0xfa70, &[(1, 2, "g1"), (0xff02, 2, "g2")])));
        assert_eq!(detected(&device(0x379a, 0x3328, &compx_layout)), Some("kysona")); // HATOR Quasar 3 PRO, issue #261
        assert_eq!(detected(&device(0x3554, 0xf58a, &[(0xff02, 2, "v1")])), Some("kysona"));
        assert_eq!(detected(&device(0x3554, 0xfa09, &compx_layout)), Some("compx"));
        // ATK 373b:101b with an 0xFF05 collection that has no usage
        let atk = [(0xff05, 0, "a1"), (0xff02, 2, "a2"), (0xff04, 2, "a3"), (1, 2, "a4")];
        assert_eq!(detected(&device(0x373b, 0x101b, &atk)), Some("kysona"));
        assert_eq!(detected(&device(0x373b, 0x1085, &[(0xff02, 2, "b1"), (0xff04, 2, "b2")])), Some("kysona"));
        // the chip layout needs both collections, with these usages
        assert!(!matches(&device(0x373b, 0x1085, &[(0xff02, 2, "d1"), (0xff04, 1, "d2")])));
        assert!(!matches(&device(0x260d, 0x1075, &[(0xff02, 2, "e1")]))); // 1074 is on DAREU's own list since 3.0
    }

    #[test]
    fn vgn_dragonfly_3_uses_the_vxe_protocol() {
        let compx_layout = [(1, 2, "c1"), (0xff02, 2, "c2"), (0xff04, 2, "c3")];
        assert_eq!(detected(&device(0x391d, 0x101d, &compx_layout)), Some("kysona"));
        assert_eq!(detected(&device(0x391d, 0x1a1a, &compx_layout)), Some("kysona"));
        assert!(!matches(&device(0x391d, 0x9999, &compx_layout)));
        assert!(!matches(&device(0x391d, 0x101d, &[(0xff02, 1, "c4")])));
    }

    #[test]
    fn pulsar_g_wolves_endgame_gear_and_irocks_by_exact_id() {
        let compx_layout = [(1, 2, "c1"), (0xff02, 2, "c2"), (0xff04, 2, "c3"), (0xff01, 0, "c4")];
        for (v, p) in [(0x3710, 0x5406), (0x3710, 0x3414), (0x33e4, 0x3854), (0x3367, 0x1961), (0x14a5, 0xc009)] {
            assert_eq!(detected(&device(v, p, &compx_layout)), Some("kysona"), "{v:04x}:{p:04x}");
        }
        assert!(!matches(&device(0x3710, 0x5402, &compx_layout)));
        assert!(!matches(&device(0x3710, 0x5406, &[(0xff00, 1, "c5")])));
        // VXE R1 Pro still kysona
        assert_eq!(detected(&device(0x3554, 0xf58a, &compx_layout)), Some("kysona"));
    }

    #[test]
    fn vxe_ids_left_to_other_drivers() {
        let ch = [(0xff02, 2, "x"), (0xff04, 2, "y")];
        // the Compx keyboard receiver has its own driver
        let receiver = device(0x3554, 0xfa09, &[(0x01, 6, "r1"), (0xff02, 2, "r2"), (0xff04, 2, "r3")]);
        assert!(!matches(&receiver));
        assert_eq!(detected(&receiver), Some("compx"));
        // a VXE receiver that isn't Lofree's: the table's Lofree entry goes by its name
        let mut vxe = device(0x3554, 0xfa0a, &ch);
        vxe.product = "VXE R1".into();
        assert!(matches(&vxe));
        // Lofree's "2.4G Wireless Receiver" and Zebronics' 3554:fc0a are the table's (once it is
        // filled in, which another port does): kysona leaves whatever the table describes alone.
        let mut lofree = device(0x3554, 0xfa0a, &ch);
        lofree.product = "2.4G Wireless Receiver".into();
        assert_eq!(matches(&lofree), table::find(&lofree).is_none());
    }

    #[test]
    fn driver_flags() {
        assert_eq!(Kysona.id(), "kysona");
        assert!(Kysona.has_wired_identity());
        assert!(!Kysona.slow());
        assert!(!Kysona.needs_identify());
        assert!(!Kysona.event_driven());
    }

    #[test]
    fn channel_names_in_errors() {
        let d = device(0, 0, &[(0xff02, 2, "n1"), (0xff03, 0, "n2"), (0xff0a, 0x104, "n3")]);
        let names: Vec<String> = d.channels.iter().map(channel_name).collect();
        assert_eq!(names, ["ff02:0002", "ff03:----", "ff0a:0104"]);
        // the command collection first, then the other vendor collections in their order
        let d = device(0, 0, &[(1, 2, "o1"), (0xff04, 2, "o2"), (0xff02, 2, "o3"), (0xff05, 0, "o4"), (0x0c, 1, "o5")]);
        let order: Vec<String> = command_channels(&d).iter().map(|c| c.path_str()).collect();
        assert_eq!(order, ["o3", "o2", "o4"]);
    }
}
