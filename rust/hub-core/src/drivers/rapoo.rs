//! Rapoo's second-generation VT mice (24ae:1413, 24ae:1417; issues #51, #197), ported from
//! src/main/hid/drivers/rapoo.js. Read as rapoo-tray (Iris-0109, checked on hardware), FerrisPulse
//! and pedro3z0/rapoo-software-linux read them. The mouse sends input report 7 on 0xFF00/0x0002 by
//! itself every few seconds while it moves:
//!
//! ```text
//! 07 <link: 0x2_ dongle, 0x1_ cable> <dpi stage> <dpi x: 2 bytes> <dpi y: 2 bytes> <flags> <percent> ...
//! ```
//!
//! The flags are byte 7 (charging is bit 1) and the percent byte 8. To make it send one now,
//! "unlock" 06 A5 A3 (33 bytes) is written on 0xFF00/0x000E. Feature report 0x2B is never read:
//! on Rapoo it drops the link until a replug.

use std::ffi::CStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::{listen, Driver};
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x24ae;
/// 14a9 (VT9 Pro V2) and 4613 (the VT7 on its cable) push the same report 7 (HaloBattery
/// rapoo.py, #193 and #235 on a VT7). 14a1 is the VT0 Air MAX's dongle and 46a1 the mouse on its
/// cable (issue #388): Rapoo's own web driver (hub.rapoo.cn, driver "VT_nrf54L") reads its report 7
/// the same way, percent at f[8], and pedro3z0/rapoo-software-linux saw it every ~3 s on a 14a1.
/// Not confirmed on hardware.
///
/// 1414 is the VT9's receiver and 4614 its cable (Rapoo's AHUB manifest "VT9": productId [17940,
/// 5140], Dongle_NordicL5, driver VT_nrf54L; issue #513). Wireless-Device-Battery-Monitor captured
/// 07 10 03 40 06 40 06 01 64 ... (16-byte report, 100 %) on a 1414 and 07 12 ... 02 64 on the 4614
/// cable (charging). Not confirmed on hardware. (upgrade-electron 73a4859)
///
/// Rapoo's Telink mice (the MT760 family) push a different frame on the same channel, report 0xBB:
///
/// ```text
/// BB B0 <mode> <cpi> <cpi> <valid> <percent> ...
/// ```
///
/// Rapoo's AHUB web driver (Telink8273_Mouse, as X-Battery quotes it) only listens for it: byte 5
/// = 1 means byte 6 is the level, 0 that it isn't. MyFinder captured BB B0 01 40 06 01 58 (88 %)
/// from an MT760 receiver (1870); the MT760PRO NearLink receiver 186a (issue #413) sent
/// BB B0 02 00 00 01 31 01 at 49 % (owner: 50 %). The first VT9 PRO 4K's receiver 1205 (issue
/// #466) sends it every few seconds while it moves: BB B0 51 00 19 01 63 at the owner's 99 %. Nothing
/// is written to these (`LISTEN_ONLY`). Byte 5 = 2 is a level while charging (BB B0 71 84 03 02 5F from a
/// VT1 Pro Max on its cable; upgrade-electron ba2d6f5). Not confirmed on hardware.
///
/// Rapoo's V700DIY keyboards push a third frame on the same channel, report 0xBD, about every 5 s:
///
/// ```text
/// BD 01 00 6E 64 64 00 <state: 01 battery, 02 charging> <percent> <15 changing bytes>
/// ```
///
/// The V700DIY-98's receiver 1905 (issue #439): its owner's Set up profile reads byte 8 of this
/// 24-byte report and shows the right level (86 %); so does the V700-DIY 87's owner for receiver
/// 1906 (issue #446, 69 %). The layout and the charging byte are from Wireless-Device-Battery-Monitor
/// (rapoo_v700.rs, captured live on a V700DIY-75, receiver 1907). Rapoo's web driver was not
/// reachable here. Nothing is written. The built-in read is not confirmed on hardware.
const PRODUCTS: [u16; 13] = [0x1413, 0x1414, 0x1417, 0x14a1, 0x14a9, 0x4613, 0x4614, 0x46a1, 0x186a, 0x1205, 0x1905, 0x1906, 0x187b];
/// rapoo.js `LISTEN_ONLY`: receivers that get no unlock, only listened to.
/// 187b (issue #404) isn't in Rapoo's AHUB list, but its collections are those of the listed MT-series
/// Telink receivers (1870-1876, 186c: ff00:000e control, ffef update), and AHUB only listens there for
/// BB B0. It has no ff00:0002, so it is heard on ff00:000e, and nothing is written to it. Not
/// confirmed. (upgrade-electron 5b32f6e)
/// 3.0 adds OLD_VT and ON_CONTROL.
const LISTEN_ONLY: [u16; 5] = [0x186a, 0x1205, 0x1905, 0x1906, 0x187b];
/// 3.0: the rest of Rapoo's VT mice, receivers and cables, from the list in its AHUB web driver (hid.rapoo.cn, all
/// on ff00:0002 with report 7; the parse is confirmed on the ids above), and the RT mice, whose bytes are the
/// same. (upgrade-electron a0ac74d)
#[rustfmt::skip]
const VT_LIST: [u16; 141] = [
    0x1b17, 0x1b18, 0x1b19, 0x1b12, 0x1b13, 0x1b0c, 0x1b0d, 0x1b14, 0x1b0e, 0x1b0f, 0x1b15, 0x1b10, 0x1b11, 0x14a2, 0x1b0a, 0x1b09,
    0x1b04, 0x1b06, 0x1b07, 0x1b03, 0x1b05, 0x1b02, 0x1b0b, 0x1b08, 0x1b01, 0x1475, 0x1476, 0x146d, 0x146e, 0x1477, 0x1470, 0x1471,
    0x1478, 0x1473, 0x1474, 0x144a, 0x144b, 0x14a5, 0x14a6, 0x14a7, 0x14a8, 0x14aa, 0x14a4, 0x146a, 0x1468, 0x145d, 0x1462, 0x1464,
    0x145b, 0x1460, 0x1459, 0x146c, 0x1466, 0x1453, 0x1410, 0x1420, 0x1415, 0x1444, 0x1422, 0x1423, 0x1412, 0x1411, 0x1421, 0x1451,
    0x1452, 0x1416, 0x1418, 0x1b20, 0x1b21, 0x1b24, 0x4b17, 0x4b18, 0x4b19, 0x4b12, 0x4b13, 0x4b0c, 0x4b0d, 0x4b14, 0x4b0e, 0x4b0f,
    0x4b15, 0x4b10, 0x4b11, 0x46a2, 0x4b0a, 0x4b09, 0x4b04, 0x4b06, 0x4b07, 0x4b03, 0x4b05, 0x4b02, 0x4b0b, 0x4b08, 0x4b01, 0x4675,
    0x4676, 0x466d, 0x466e, 0x4677, 0x4670, 0x4671, 0x4678, 0x4673, 0x4674, 0x464a, 0x464b, 0x46a5, 0x46a6, 0x46a7, 0x46a8, 0x46aa,
    0x46a4, 0x466a, 0x4668, 0x465d, 0x4662, 0x4664, 0x465b, 0x4660, 0x4659, 0x466c, 0x4666, 0x4653, 0x4610, 0x4620, 0x4615, 0x4644,
    0x4622, 0x4623, 0x4612, 0x4611, 0x4621, 0x4651, 0x4652, 0x4616, 0x4618, 0x4b20, 0x4b21, 0x4617, 0x46a9,
];
/// Older VT mice that send BB frames by themselves (krisgfx9 read 185a, 1200, 1233 and 4433): VT9 PRO 1K, VT9 Air,
/// VT3 Pro, VT3 Pro Max, VT1 Pro Max. Only listened to.
const OLD_VT: [u16; 7] = [0x185a, 0x1200, 0x1215, 0x4415, 0x1244, 0x1233, 0x4433];
/// The MT550-MT770L office mice, which send on ff00:000e. Only listened to, and rare pushers.
const MT_ON_CONTROL: [u16; 14] = [
    0x4506, 0x1874, 0x4504, 0x1872, 0x4507, 0x1876, 0x4500, 0x1870, 0x4503, 0x1871, 0x4520, 0x186c, 0x4c00, 0x1c00,
];
/// More V700DIY / A83 Air keyboards on ff00:000e. Only listened to.
const KEYBOARDS_ON_CONTROL: [u16; 6] = [0x1907, 0x1924, 0x4805, 0x4806, 0x4807, 0x4824];

/// rapoo.js `ON_CONTROL`.
fn on_control(product_id: u16) -> bool {
    MT_ON_CONTROL.contains(&product_id) || KEYBOARDS_ON_CONTROL.contains(&product_id)
}

/// Listened to only, and for longer: OLD_VT and ON_CONTROL.
fn only_pushes(product_id: u16) -> bool {
    OLD_VT.contains(&product_id) || on_control(product_id)
}

pub const UNLOCK: [u8; 33] = {
    let mut u = [0u8; 33];
    u[0] = 0x06;
    u[1] = 0xa5;
    u[2] = 0xa3;
    u
};
const TIMEOUT: Duration = Duration::from_millis(4000);
/// The VT3 MAX (1417, issue #285) sends report 7 only every 6-10 s while idle, as
/// Wireless-Device-Battery-Monitor measured on one (rapoo.rs, issue #424 there), so it is heard
/// longer. 186a: one frame in three ~10 s scan windows; 1905/1906: ~5 s.
const SLOW_PUSHERS: [u16; 7] = [0x1417, 0x1414, 0x186a, 0x1205, 0x1905, 0x1906, 0x187b];
const SLOW_TIMEOUT: Duration = Duration::from_millis(10500);
/// rapoo.js `RARE_PUSHERS`: the MT760PRO (186a) sends its level only now and then (issue #413: one
/// frame while it was switched off and on during a scan, nothing for minutes on the card), and
/// nothing asks it for one: Rapoo's own web driver only listens too (read 2026-12-09). Until it
/// sends one, the card waits instead of failing. The first VT9 PRO 4K (1205, issue #466) sends
/// nothing at all while it lies still (its first scan was empty; OpenMouse measured the same on a
/// 1205): after the update to 2.1.2 its owner's card said "not answering". (upgrade-electron c30d71c)
const RARE_PUSHERS: [u16; 3] = [0x186a, 0x187b, 0x1205];
/// What a rare pusher says when nothing came: "waiting ..." is an expected failure (diagnostics),
/// so the card keeps its last level.
const WAITING: &str = "waiting for the mouse to send its level";
const REPOKE: Duration = Duration::from_millis(1000);
const READ_SLICE_MS: i32 = 100;

pub struct Rapoo;

/// Receivers with no ff00:0002, heard on their ff00:000e control collection.
const STATUS_ON_CONTROL: [u16; 1] = [0x187b];

fn status_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x02).or_else(|| {
        if STATUS_ON_CONTROL.contains(&d.product_id) || on_control(d.product_id) {
            d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x0e)
        } else {
            None
        }
    })
}

/// A receiver can list ff00:0002 twice, and the mouse may report on either one (HaloBattery, on a 185a),
/// so all of them are heard. That may be why the VT9 PRO 4K's receiver (issue #466) stays silent on some
/// PCs. (upgrade-electron ba2d6f5)
fn status_channels(d: &LogicalDevice) -> Vec<&Channel> {
    let listed: Vec<&Channel> = d.channels.iter().filter(|c| c.usage_page == 0xff00 && c.usage == 0x02).collect();
    if listed.is_empty() {
        status_channel(d).into_iter().collect()
    } else {
        listed
    }
}

fn command_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x0e)
}

/// The MT760PRO's NearLink receiver 186a is "MT760 NL" in Rapoo's A HUB Office 1.0.2 (rapoo.cn,
/// 2026-12-07; RapooDevice.dll: receiver 186a, cable 4510, ChipType 10 = NearLink 2K). Its
/// Mouse::getElectricity (message 0x7DA of the MT760 NL table) writes output report BA F7 F8 on
/// ff00:000e (BA report, F7 = NearLink over the receiver, F8 = battery), waits 50 ms and reads
/// input report BA (32 bytes) with HidD_GetInputReport, again while the status is 2 (busy):
///
/// ```text
/// <1 ok | 2 busy> <state: 1 battery, 2 slow charge, 3 fast charge> <percent>
/// ```
///
/// Read from the program, not confirmed on hardware (issue #413). If it doesn't answer, the card
/// still waits for the BB frame the mouse sends on its own. Windows only, as in the JS.
/// (upgrade-electron a7b246a)
const ASK: [(u16, [u8; 3]); 1] = [(0x186a, [0xba, 0xf7, 0xf8])];
const ASK_REPORT: u8 = 0xba;
/// The program's 32; 33 if Windows wants the report id counted on top.
const ASK_SIZES: [usize; 2] = [32, 33];
const ASK_TRIES: usize = 4;
const ASK_WAIT: Duration = Duration::from_millis(50);
/// The Electron app stopped get-input-report.ps1 after this long (SCRIPT_TIMEOUT_MS).
const SCRIPT_TIMEOUT: Duration = Duration::from_millis(4000);
/// Each answer can take up to two SCRIPT_TIMEOUTs (both report sizes), so asking gets a budget, checked
/// before each answer read, and the read as a whole a limit: one slow mouse must not hold the poller
/// thread (the Electron app keeps it below its worker's 20 s). (upgrade-electron 7750c13)
const ASK_BUDGET: Duration = Duration::from_millis(5000);
const READ_LIMIT: Duration = Duration::from_millis(17000);
/// JS `askSize`: the size that last worked.
static ASK_SIZE: AtomicUsize = AtomicUsize::new(ASK_SIZES[0]);

fn ask_request(product_id: u16) -> Option<&'static [u8; 3]> {
    ASK.iter().find(|(p, _)| *p == product_id).map(|(_, r)| r)
}

/// The BA answer: Windows puts the report id first; the program's status byte follows it.
pub fn parse_answer(r: &[u8]) -> Option<Reading> {
    let f = if r.first() == Some(&ASK_REPORT) { &r[1..] } else { r };
    if f.len() < 3 || f[0] != 1 {
        return None; // 2 = still asking the mouse
    }
    if !(1..=3).contains(&f[1]) || !(1..=100).contains(&f[2]) {
        return None;
    }
    Some(Reading::new(f[2], f[1] >= 2))
}

/// JS `readAnswer`: the size that worked last, else the other one (kept when it works).
fn read_answer(hid: &Hid, path: &CStr) -> Res<Vec<u8>> {
    let size = ASK_SIZE.load(Ordering::Relaxed);
    if let Ok(r) = hid.get_input_report(path, ASK_REPORT, size, SCRIPT_TIMEOUT) {
        return Ok(r);
    }
    let other = ASK_SIZES.into_iter().find(|&n| n != size).unwrap_or(size);
    let r = hid.get_input_report(path, ASK_REPORT, other, SCRIPT_TIMEOUT).map_err(|_| "mouse is not answering".to_string())?;
    ASK_SIZE.store(other, Ordering::Relaxed);
    Ok(r)
}

/// JS `ask(d, request)`: only the 3 bytes, as the program's hid_write sends them, then up to 4
/// reads of input report BA, 50 ms apart, while ASK_BUDGET lasts.
fn ask(hid: &mut Hid, d: &LogicalDevice, request: &[u8]) -> Res<Option<Reading>> {
    let Some(command) = command_channel(d) else { return Ok(None) };
    let path = command.path.as_c_str();
    hid.acquire(path)?;
    hid.write(path, request)?;
    let stop = Instant::now() + ASK_BUDGET;
    for _ in 0..ASK_TRIES {
        if Instant::now() >= stop {
            break;
        }
        std::thread::sleep(ASK_WAIT);
        if let Some(r) = parse_answer(&read_answer(hid, path)?) {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

/// Report 7 to a reading, or `None` for any other frame. The level reads 0 or 1 for a moment
/// after plugging in, so only 2-100 counts. The Telink BB B0 frame: a level when byte 5 says byte 6 is
/// one (1, charging unknown; 2 while charging, when it can also be 7F, unknown). The V700DIY's BD frame: state at byte 7 (1 battery, 2 charging),
/// percent at byte 8.
pub fn parse_status(f: &[u8]) -> Option<Reading> {
    if f.len() >= 7 && f[0] == 0xbb && f[1] == 0xb0 {
        if !(1..=100).contains(&f[6]) {
            return None;
        }
        return match f[5] {
            1 => Some(Reading::level(f[6])),
            2 => Some(Reading::new(f[6], true)),
            _ => None,
        };
    }
    if f.len() >= 9 && f[0] == 0xbd {
        return ((f[7] == 1 || f[7] == 2) && (1..=100).contains(&f[8])).then(|| Reading::new(f[8], f[7] == 2));
    }
    if f.len() < 9 || f[0] != 0x07 {
        return None;
    }
    let over = f[1] & 0x0f; // 0 receiver, 1 Bluetooth, 2 cable
    if f[1] & 0xf0 > 0x20 || over > 2 {
        return None;
    }
    if f.len() == 19 && over == 0 && f[18] & 0x80 == 0 {
        return None; // the receiver says no mouse is linked
    }
    if f[8] < 2 || f[8] > 100 {
        return None;
    }
    Some(Reading::new(f[8], f[7] & 0x02 != 0))
}

fn listen_for(product_id: u16) -> Duration {
    if SLOW_PUSHERS.contains(&product_id) || only_pushes(product_id) {
        SLOW_TIMEOUT
    } else {
        TIMEOUT
    }
}

impl Driver for Rapoo {
    fn id(&self) -> &'static str {
        "rapoo"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR
            && (PRODUCTS.contains(&d.product_id) || VT_LIST.contains(&d.product_id) || only_pushes(d.product_id))
            && status_channel(d).is_some()
    }

    /// hid-client.js SLOW_DRIVERS: the VT3 MAX is listened to for up to 10.5 s.
    fn slow(&self) -> bool {
        true
    }

    /// The mouse also reports on its own, so the newest report waiting is a reading too. Otherwise
    /// listen, writing the unlock on the command collection (when there is one) every second.
    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let started = Instant::now();
        let status = status_channels(d);
        if status.is_empty() {
            return Err("no status channel".into());
        }
        let mut heard = listen::open(hid, status.into_iter().map(|c| c.path.as_c_str()))?;
        // A mouse that can be asked is asked first: only the answer carries the charging state, and a
        // pushed BB frame waiting in the queue could be old (issue #413: a wrong level while it charged
        // from the PC, where A HUB said charging). (upgrade-electron 20af38c)
        let queued = listen::queued(hid, &mut heard, parse_status)?;
        if let Some(request) = ask_request(d.product_id).filter(|_| cfg!(windows)) {
            if let Ok(Some(r)) = ask(hid, d, request) {
                return Ok(r); // not taken: use the frames
            }
        }
        if let Some(r) = queued {
            return Ok(r);
        }
        let command = if LISTEN_ONLY.contains(&d.product_id) || only_pushes(d.product_id) { None } else { command_channel(d) };
        if let Some(c) = command {
            hid.acquire(c.path.as_c_str())?;
        }
        // Asking can be slow; the whole read stays within READ_LIMIT.
        let deadline = (Instant::now() + listen_for(d.product_id)).min(started + READ_LIMIT);
        let mut next_poke = Instant::now();
        while Instant::now() < deadline {
            if let Some(c) = command {
                if Instant::now() >= next_poke {
                    hid.write(c.path.as_c_str(), &UNLOCK)?;
                    next_poke = Instant::now() + REPOKE;
                }
            }
            if let Some(r) = listen::next(hid, &mut heard, parse_status, READ_SLICE_MS)? {
                return Ok(r);
            }
        }
        if RARE_PUSHERS.contains(&d.product_id) || OLD_VT.contains(&d.product_id) || MT_ON_CONTROL.contains(&d.product_id) {
            return Err(WAITING.into());
        }
        Err("mouse is not answering".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;
    use crate::drivers::tabled::HidPort;

    // test/more-drivers.test.js on upgrade-electron.
    #[test]
    fn vt_mice_report_their_level_in_input_report_7() {
        let d = test_device(0x24ae, 0x1413, "", &[(0xff00, 0x0e), (0xff00, 0x02)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("rapoo"));
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0x20, 0x03, 0x20, 0x03, 0x02, 77]), Some(Reading::new(77, true)));
        assert_eq!(parse_status(&[0x07, 0x11, 1, 0x20, 0x03, 0x20, 0x03, 0x00, 55]), Some(Reading::new(55, false)));
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0, 1]), None);
        assert_eq!(parse_status(&[0x07, 0x31, 1, 0, 0, 0, 0, 0, 50]), None);
        assert_eq!(UNLOCK.len(), 33);
    }

    // test/mice-2026-11-27.test.js on upgrade-electron.
    #[test]
    fn vt9_pro_v2_and_the_vt7_cable() {
        assert!(Rapoo.matches(&test_device(0x24ae, 0x14a9, "", &[(0xff00, 0x02)])));
        assert!(Rapoo.matches(&test_device(0x24ae, 0x4613, "", &[(0xff00, 0x02)])));
    }

    // test/check-1205.test.js on upgrade-electron.
    #[test]
    fn vt0_air_max_dongle_14a1_and_cable_46a1_are_read_like_the_other_vt_mice() {
        // The collections from the owner's scan (issue #388).
        let channels = [(1, 6), (0x0c, 1), (0xff00, 0x12), (0xff00, 2), (0xff00, 1), (1, 0x80), (0xff00, 0x0e), (0xff00, 0x0f), (0xff00, 0x10), (1, 2), (0xff00, 0x11)];
        assert_eq!(crate::drivers::detect(&test_device(0x24ae, 0x14a1, "", &channels)).map(|d| d.id()), Some("rapoo"));
        assert_eq!(crate::drivers::detect(&test_device(0x24ae, 0x46a1, "", &channels)).map(|d| d.id()), Some("rapoo"));
        assert_eq!(parse_status(&[0x07, 0x20, 1, 0x20, 0x03, 0x20, 0x03, 0x00, 64]), Some(Reading::new(64, false)));
    }

    // upgrade-electron 7750c13: asking gets 5 s (checked before each answer read, which can take two
    // SCRIPT_TIMEOUTs), and the whole read stays under 17 s, the longest listen included.
    #[test]
    fn asking_has_a_budget_and_the_read_a_limit() {
        assert_eq!((ASK_BUDGET, READ_LIMIT), (Duration::from_millis(5000), Duration::from_millis(17000)));
        let worst_ask = ASK_BUDGET + SCRIPT_TIMEOUT * 2 + ASK_WAIT;
        assert!(worst_ask < READ_LIMIT);
        assert!(SLOW_TIMEOUT < READ_LIMIT && TIMEOUT < READ_LIMIT);
    }

    // test/check-1205.test.js on upgrade-electron (73a4859).
    #[test]
    fn vt9_receiver_1414_and_cable_4614_are_read_like_the_other_vt_mice() {
        let channels = [(1, 2), (1, 6), (0x0c, 1), (1, 0x80), (0xff00, 0x0e), (0xff00, 0x0f), (0xff00, 0x10), (0xff00, 0x11), (0xff00, 2), (0xff00, 1)];
        assert_eq!(crate::drivers::detect(&test_device(0x24ae, 0x1414, "", &channels)).map(|d| d.id()), Some("rapoo"));
        assert_eq!(crate::drivers::detect(&test_device(0x24ae, 0x4614, "", &channels)).map(|d| d.id()), Some("rapoo"));
        assert_eq!(
            parse_status(&[0x07, 0x10, 0x03, 0x40, 0x06, 0x40, 0x06, 0x01, 0x64, 0x00, 0x03, 0x01, 0x00, 0x14, 0x46, 0x01]),
            Some(Reading::new(100, false))
        );
        assert_eq!(
            parse_status(&[0x07, 0x12, 0x04, 0x80, 0x0c, 0x80, 0x0c, 0x02, 0x64, 0x00, 0x03, 0x01, 0x00, 0x14, 0x46, 0x01, 0x02, 0x02, 0x00]),
            Some(Reading::new(100, true))
        );
        assert_eq!(listen_for(0x1414), SLOW_TIMEOUT);
    }

    // test/check-1203 'Rapoo MT760PRO NearLink 24ae:186a (#413): the pushed BB B0 frame from the owner's scan is 49 %'
    #[test]
    fn mt760pro_nearlink_pushed_bb_b0_frame_is_49_percent() {
        let channels = [(0xff00, 0x02), (0xff00, 0x0e)];
        assert_eq!(detect(&test_device(0x24ae, 0x186a, "Rapoo NearLink Mouse", &channels)).map(|x| x.id()), Some("rapoo"));
        assert_eq!(parse_status(&[0xbb, 0xb0, 0x02, 0x00, 0x00, 0x01, 0x31, 0x01]), Some(Reading::level(49)));
        assert_eq!(parse_status(&[0xbb, 0xb0, 0x01, 0x40, 0x06, 0x01, 0x58]), Some(Reading::level(88))); // MT760 1870, MyFinder
        assert_eq!(parse_status(&[0xbb, 0xb0, 0x02, 0x00, 0x00, 0x00, 0x31, 0x01]), None); // byte 5 = 0: not a level
        // nothing out of range, nothing too short; listened to as long as the VT3 MAX
        assert_eq!(parse_status(&[0xbb, 0xb0, 0x02, 0x00, 0x00, 0x01, 0x00]), None);
        assert_eq!(parse_status(&[0xbb, 0xb0, 0x02, 0x00, 0x00, 0x01, 0x65]), None);
        assert_eq!(parse_status(&[0xbb, 0xb0, 0x02, 0x00, 0x00, 0x01]), None);
        assert_eq!(listen_for(0x186a), Duration::from_millis(10500));
        assert!(LISTEN_ONLY.contains(&0x186a) && !LISTEN_ONLY.contains(&0x1413));
    }

    // test/check-1212.test.js 'Rapoo VT9 PRO 4K receiver 24ae:1205 is read from its BB B0 frame, listening only (#466)'
    #[test]
    fn vt9_pro_4k_receiver_1205_bb_b0_frame_listening_only() {
        let channels = [(0xff00, 0x0e), (0xff00, 0x02)];
        assert_eq!(detect(&test_device(0x24ae, 0x1205, "Rapoo Gaming Device", &channels)).map(|x| x.id()), Some("rapoo"));
        assert_eq!(parse_status(&[0xbb, 0xb0, 0x51, 0x00, 0x19, 0x01, 0x63]), Some(Reading::level(99)));
        assert_eq!(parse_status(&[0xbc, 0x51, 0x06, 0x00, 0x19, 0x00, 0x7f, 0x00, 0x84, 0x01]), None);
        assert!(LISTEN_ONLY.contains(&0x1205));
        // test/check-1222.test.js 'Rapoo VT9 PRO 4K 24ae:1205 is heard for longer than 4 s, and waits
        // while the mouse lies still (#466)'
        assert_eq!(listen_for(0x1205), Duration::from_millis(10500));
        assert!(RARE_PUSHERS.contains(&0x1205));
        assert_eq!(ask_request(0x1205), None, "nothing is written to it");
        assert!(crate::unconfirmed::IDS.contains(&"24ae:1205"));
    }

    // test/scan-1129.test.js on upgrade-electron.
    #[test]
    fn vt3_max_report_7_as_captured_at_76_percent() {
        let f = [0x07, 0x20, 0x00, 0x20, 0x03, 0x20, 0x03, 0x00, 0x4c, 0x00, 0x03, 0x01, 0x01, 0x17, 0x46, 0, 0, 0x01, 0xb8];
        assert_eq!(parse_status(&f), Some(Reading::new(76, false)));
    }

    #[test]
    fn status_edge_cases() {
        assert_eq!(UNLOCK[..3], [0x06, 0xa5, 0xa3]);
        assert!(UNLOCK[3..].iter().all(|&b| b == 0));
        // only bit 1 of the flags is charging
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0xfd, 60]), Some(Reading::new(60, false)));
        assert_eq!(parse_status(&[0x07, 0x22, 1, 0, 0, 0, 0, 0x02, 2]), Some(Reading::new(2, true)));
        assert_eq!(parse_status(&[0x07, 0x2f, 1, 0, 0, 0, 0, 0x02, 2]), None);
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0, 100]), Some(Reading::new(100, false)));
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0, 101]), None);
        assert_eq!(parse_status(&[0x07, 0x01, 1, 0, 0, 0, 0, 0, 50]), Some(Reading::new(50, false)));
        assert_eq!(parse_status(&[0x06, 0x21, 1, 0, 0, 0, 0, 0, 50]), None);
        assert_eq!(parse_status(&[0x07, 0x21, 1, 0, 0, 0, 0, 0]), None); // too short
        assert_eq!(parse_status(&[]), None); // a read that timed out
    }

    // test/states-1223-brands.test.js 'Rapoo: charging, an unlinked receiver, and a second status collection'
    #[test]
    fn charging_an_unlinked_receiver_and_a_second_status_collection() {
        assert_eq!(parse_status(&[0xbb, 0xb0, 0x71, 0x84, 0x03, 0x02, 0x5f]), Some(Reading::new(95, true)));
        assert_eq!(parse_status(&[0xbb, 0xb0, 0x71, 0x84, 0x03, 0x02, 0x7f]), None);
        assert_eq!(parse_status(&[0x07, 0x02, 0x01, 0xd0, 0x07, 0xd0, 0x07, 0x03, 0x64]), Some(Reading::new(100, true)));
        let mut linked = [0x07, 0x20, 0x03, 0x20, 0x03, 0x20, 0x03, 0x01, 0x19, 0, 0x04, 0x84, 0, 0x17, 0x46, 0, 0x02, 0x03, 0xbc];
        assert_eq!(parse_status(&linked).map(|r| r.capacity), Some(25));
        linked[18] = 0x3c;
        assert_eq!(parse_status(&linked), None);

        /// Only the second collection ever sends anything.
        struct Second;
        impl HidPort for Second {
            fn acquire(&mut self, _: &CStr) -> Res<()> {
                Ok(())
            }
            fn read(&mut self, path: &CStr, _: i32) -> Res<Vec<u8>> {
                Ok(if path == c"p1" { vec![0xbb, 0xb0, 0x51, 0xd0, 0x07, 0x01, 0x5e] } else { Vec::new() })
            }
            fn read_queued(&mut self, _: &CStr) -> Res<Vec<Vec<u8>>> {
                Ok(Vec::new())
            }
            fn write(&mut self, _: &CStr, bytes: &[u8]) -> Res<usize> {
                Ok(bytes.len())
            }
            fn get_feature_report(&mut self, _: &CStr, _: u8, _: usize) -> Res<Vec<u8>> {
                Ok(Vec::new())
            }
            fn send_feature_report(&mut self, _: &CStr, _: &[u8]) -> Res<()> {
                Ok(())
            }
        }
        let twice = test_device(VENDOR, 0x1205, "", &[(0xff00, 2), (0xff00, 2), (0xff00, 0x0e)]);
        let heard: Vec<&CStr> = status_channels(&twice).iter().map(|c| c.path.as_c_str()).collect();
        assert_eq!(heard, [c"p0", c"p1"]);
        let hear = |heard: &[&CStr]| listen::next(&mut Second, &mut heard.to_vec(), parse_status, READ_SLICE_MS);
        assert_eq!(hear(&heard), Ok(Some(Reading::level(94))));
        assert_eq!(hear(&heard[..1]), Ok(None));
        // a receiver without ff00:0002 is still heard on its control collection
        assert_eq!(status_channels(&test_device(VENDOR, 0x187b, "", &[(0xff00, 0x0e)])).len(), 1);
    }

    #[test]
    fn the_newest_queued_report_wins() {
        let a = vec![0x07, 0x21, 1, 0, 0, 0, 0, 0, 50];
        let b = vec![0x07, 0x21, 1, 0, 0, 0, 0, 0x02, 49];
        let junk = vec![0x07, 0x21, 1, 0, 0, 0, 0, 0, 1];
        /// The frames that queued up on the one collection.
        struct Queue(Vec<Vec<u8>>);
        impl listen::Ears for Queue {
            fn acquire(&mut self, _: &CStr) -> Res<()> {
                Ok(())
            }
            fn read_queued(&mut self, _: &CStr) -> Res<Vec<Vec<u8>>> {
                Ok(self.0.clone())
            }
            fn read(&mut self, _: &CStr, _: i32) -> Res<Vec<u8>> {
                Ok(Vec::new())
            }
        }
        let newest = |frames: &[Vec<u8>]| listen::queued(&mut Queue(frames.to_vec()), &mut vec![c"p"], parse_status).unwrap();
        assert_eq!(newest(&[a.clone(), b.clone(), junk.clone()]), Some(Reading::new(49, true)));
        assert_eq!(newest(&[b, a]), Some(Reading::new(50, false)));
        assert_eq!(newest(&[junk]), None);
        assert_eq!(newest(&[]), None);
    }

    // test/check-1209.test.js 'Rapoo V700DIY-98 24ae:1905 (#439): listens for report BD, level byte 8,
    // state byte 7' and 'Rapoo V700-DIY 87 24ae:1906 (#446): same BD frame, listen only'
    #[test]
    fn v700diy_receivers_listen_for_report_bd_level_byte_8_state_byte_7() {
        let channels = [(0xff00, 0x02), (0x0001, 0x06)];
        for pid in [0x1905, 0x1906] {
            assert_eq!(detect(&test_device(0x24ae, pid, "Rapoo 2.4G Wireless Device", &channels)).map(|x| x.id()), Some("rapoo"));
            assert!(LISTEN_ONLY.contains(&pid) && SLOW_PUSHERS.contains(&pid) && !RARE_PUSHERS.contains(&pid));
            assert_eq!(listen_for(pid), Duration::from_millis(10500));
        }
        let bd = |state: u8, level: u8| -> Vec<u8> { [0xbd, 0x01, 0x00, 0x6e, 0x64, 0x64, 0x00, state, level].into_iter().chain([0x5a; 15]).collect() };
        assert_eq!(parse_status(&bd(1, 86)), Some(Reading::new(86, false))); // owner's profile: byte 8 of 24 = 86 %
        assert_eq!(parse_status(&bd(2, 0x4a)), Some(Reading::new(74, true))); // V700DIY-75 capture (WDBM)
        assert_eq!(parse_status(&bd(1, 69)), Some(Reading::new(69, false))); // the V700-DIY 87's owner
        assert_eq!(parse_status(&bd(0, 50)), None);
        assert_eq!(parse_status(&bd(1, 0)), None);
        assert_eq!(parse_status(&bd(1, 101)), None);
        assert_eq!(parse_status(&bd(1, 50)[..8]), None, "JS f.length >= 9");
    }

    // test/check-1209.test.js 'Rapoo MT760PRO 186a: no frame yet means waiting, not a failure (#413)'
    #[test]
    fn mt760pro_with_no_frame_yet_is_waiting_not_a_failure() {
        assert_eq!(RARE_PUSHERS[0], 0x186a);
        assert!(RARE_PUSHERS.contains(&0x187b), "187b waits too (#404)");
        assert!(crate::diagnostics::is_expected_failure(WAITING, false));
        assert!(!crate::diagnostics::is_expected_failure("mouse is not answering", false));
    }

    // test/check-1212.test.js 'Rapoo MT760PRO NearLink 186a (#413): A HUB Office asks BA F7 F8; reply
    // status, state, percent'
    #[test]
    fn mt760pro_nearlink_186a_asks_ba_f7_f8_reply_status_state_percent() {
        assert_eq!(ask_request(0x186a), Some(&[0xba, 0xf7, 0xf8]));
        assert_eq!(ask_request(0x1413), None);
        let pad = |a: &[u8]| {
            let mut f = a.to_vec();
            f.resize(32, 0);
            f
        };
        assert_eq!(parse_answer(&pad(&[0x01, 0x01, 72])), Some(Reading::new(72, false)));
        assert_eq!(parse_answer(&pad(&[0x01, 0x03, 90])), Some(Reading::new(90, true)));
        assert_eq!(parse_answer(&pad(&[0xba, 0x01, 0x02, 50])), Some(Reading::new(50, true))); // Windows' report id first
        assert_eq!(parse_answer(&pad(&[0x02])), None); // busy
        assert_eq!(parse_answer(&pad(&[0xba, 0x02])), None);
        assert_eq!(parse_answer(&pad(&[0x01, 0x00, 72])), None);
    }

    #[test]
    fn claims_and_timeouts() {
        assert!(!Rapoo.matches(&test_device(0x24ae, 0x1413, "", &[(0xff00, 0x0e)])));
        assert!(!Rapoo.matches(&test_device(0x24ae, 0x1999, "", &[(0xff00, 0x02)])));
        assert!(!Rapoo.matches(&test_device(0x24af, 0x1413, "", &[(0xff00, 0x02)])));
        assert_eq!(listen_for(0x1417), Duration::from_millis(10500));
        assert_eq!(listen_for(0x1413), Duration::from_millis(4000));
        assert!(Rapoo.slow());
    }
}
