//! Compx's shared 2.4G keyboard receiver 3554:fa09, and other keyboard receivers with its frames.
//! Port of src/main/hid/drivers/compx.js (upgrade-electron branch).
//!
//! 3554:fa09 is used by several keyboards: AULA F87 Pro and F99 Pro, Lingbao K98 and MCHOSE G75.
//! They share the collection 0xFF02/0x0002 with 20-byte report 0x13, and each answers the battery
//! in one of two ways. Sources: dongfangshu/AulaF87ProBattery (docs/PROTOCOL.md) and
//! evren-oct/vigil-watt (docs/hardware/aula.md, lingbao.md, mchose.md), both checked on real
//! keyboards. Not tested here: nobody on this project has one.
//!
//! ```text
//! every frame       13 <command> <argument> ... <sum of bytes 0-18, low 8 bits>
//! open session      13 05 01 -> ack 13 05 01 00 0A 03 ...          (the receiver answers this)
//! battery push      13 0A 01 00 04 05 <percent> <flags>  (K98, F99 Pro, after the session)
//! battery query     13 4A 00 / 13 4A 01 -> 13 4A 01 00 02 <percent> <state>  (F87 Pro / G75)
//! link status push  13 0A 01 00 04 02 <1 linked / 0 not>: 0 means the keyboard is off or asleep
//! ```
//!
//! Flags and state follow the charging rule of HATOR's own driver (Beiying OemDrv, the HELLYBERRY
//! software, read 2026-12-01): charging when the high nibble is set and the low nibble is 0 (0x10
//! on power).
//!
//! The AULA project found a plain write got no answer on battery power, and sends with
//! HidD_SetOutputReport instead, so that is tried when a plain write gets nothing. The Electron app
//! ran output-report.ps1 for it, which opened a handle of its own for the control transfers while
//! the driver kept reading on the session handle; here `Hid::send_output_report` does the same
//! (a refused report leaves the reading handle, and the replies queued on it, alone), with the
//! script's pacing and time limit.
//!
//! 3554:fa09 also carries mice (issues #244, #190, #82, #116), which speak the VXE mouse frame
//! instead (kysona.rs).

use std::ffi::CStr;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use super::exchange::{sleep_ms, TIMEOUT};
use super::kysona::{self, forget_path, path_known, remember_path, HidIo, PathSet};
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x3554;
const PRODUCT: u16 = 0xfa09;
const USAGE_PAGE: u16 = 0xff02;
const LENGTH: usize = 20;
/// How long plain writes get to draw an answer.
const PLAIN_MS: u64 = 1500;
/// How long the answer to the control transfers is waited for, from when they are out.
const CONTROL_MS: u64 = 2000;
const REPOKE_MS: u64 = 500;
const READ_SLICE_MS: i32 = 100;
/// The Electron app stopped output-report.ps1 after this long.
const SCRIPT_TIMEOUT_MS: u64 = 6000;
/// output-report.ps1 waited this long after each report.
const REPORT_GAP_MS: u64 = 60;
/// Any failure of output-report.ps1, as the Electron app reported it.
const SEND_FAILED: &str = "could not send to device";
const KEYBOARD_OFF: &str = "keyboard is off";

/// A request: `13 <command> <argument>`, zeros, and the sum of the first 19 bytes.
pub const fn frame(command: u8, argument: u8) -> [u8; LENGTH] {
    let mut f = [0u8; LENGTH];
    f[0] = 0x13;
    f[1] = command;
    f[2] = argument;
    let mut sum = 0u8;
    let mut i = 0;
    while i < LENGTH - 1 {
        sum = sum.wrapping_add(f[i]);
        i += 1;
    }
    f[LENGTH - 1] = sum;
    f
}

const SESSION: [u8; LENGTH] = frame(0x05, 0x01);
const QUERIES: [[u8; LENGTH]; 2] = [frame(0x4a, 0x01), frame(0x4a, 0x00)];
/// Every request, in the order they go out: the session, then both battery queries.
pub const REQUESTS: [[u8; LENGTH]; 3] = [SESSION, QUERIES[0], QUERIES[1]];

/// MCHOSE's K87 (41e4:2001) and G98 Pro (41e4:2004) receivers send the same 13 4A frames
/// (HaloBattery mchose_kb.py from MCHOSE's M HUB, #378 on hardware: 94 % on battery, 50 % charging
/// on the cable).
const MCHOSE_KB: u16 = 0x41e4;
const MCHOSE_KB_PRODUCTS: [u16; 2] = [0x2001, 0x2004];
/// MCHOSE's G87 V2 (1K) receiver 3837:201b (issue #591): M HUB ("G87V21k") asks it 13 4A 01 on
/// 0xFF02/0x0002, level then flags; its owner's scan caught the push 13 0A 01 00 04 05 5E .. 85
/// (94 %, then 95 %; M HUB shows tens, so 100). The 8K G87 V2 is another receiver, 3837:3033 (the
/// table). Not confirmed. (upgrade-electron 3265c8c)
const MCHOSE_G87_V2: (u16, u16) = (0x3837, 0x201b);
/// VGN's "beiying" keyboard dongles, in its web driver with the same report 0x13 and 4A query:
/// N75 V2 391d:2a01, V108 391d:2a02, V87 V2 258a:027b, V98pro V3 258a:024f / 027f. Only these ids:
/// 258a is SinoWealth's, and other keyboards under it take flash writes on their command channel.
/// And HATOR HELLYBERRY HK75WL 379a:a006 (issue #274): its scan caught 13 0A 01 00 04 02 01 00 ..
/// 25 on 0xFF02/0x0002: this framing with its sum, but sub-report 02, not the 05 battery frame, so
/// the scan holds no level. HATOR's web hub doesn't list it. Not confirmed.
/// BASIKE BA-KEY391 and Royal Kludge keyboards on the "Gaming KB" receiver 258a:0150 (issue #89):
/// Royal Kludge's own RK Keyboard Software V4.6 lists this receiver and reads it with this 13 4A 01
/// frame (level, then state), though it keeps the level hidden by default. The owners' scans caught
/// the 13 0A link push. Not confirmed on hardware.
///
/// More Royal Kludge receivers in its web driver: 0233 (R108 Pro, R98 Pro V2, X87, A72), 01bb (R98 Pro, R87 Pro;
/// also MCHOSE's G98 Pro, whose capture shows 13 4A 01 00 02 64 01). Not confirmed on hardware.
/// (upgrade-electron 584ef59)
const VGN_KB: [&str; 9] =
    ["391d:2a01", "391d:2a02", "258a:027b", "258a:024f", "258a:027f", "379a:a006", "258a:0150", "258a:0233", "258a:01bb"];

/// fa09 receivers that turned out to carry a mouse go straight to the mouse read: the keyboard
/// session before it cost the Electron app a PowerShell start and up to 13 s, past hid-client's
/// 12 s limit.
static MOUSE_RECEIVERS: PathSet = LazyLock::new(Default::default);

pub struct Compx;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == USAGE_PAGE && (c.usage == 0 || c.usage == 2))
}

/// compx.js `matches`.
pub(crate) fn matches(d: &LogicalDevice) -> bool {
    let known = (d.vendor_id == VENDOR && d.product_id == PRODUCT)
        || (d.vendor_id == MCHOSE_KB && MCHOSE_KB_PRODUCTS.contains(&d.product_id))
        || (d.vendor_id, d.product_id) == MCHOSE_G87_V2
        || VGN_KB.contains(&d.id_hex().as_str());
    known && channel_of(d).is_some()
}

/// What a frame from the receiver says (JS: a reading, `{ offline: true }` or `{ ack: true }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parsed {
    Reading(Reading),
    /// Link status 0: the keyboard is off or asleep.
    Offline,
    /// The receiver's answer to the session request.
    Ack,
}

/// A battery reading, the link-status "offline", the receiver's session answer, or `None` for
/// anything else (other frames, wrong sums, our own requests echoed back).
pub fn parse_frame(f: &[u8]) -> Option<Parsed> {
    if f.len() < LENGTH || f[0] != 0x13 {
        return None;
    }
    let sum = f[..LENGTH - 1].iter().fold(0u8, |s, b| s.wrapping_add(*b));
    if sum != f[LENGTH - 1] {
        return None;
    }
    let (level, flags) = if f[1] & 0x7f == 0x4a && f[2] == 0x01 && f[3] == 0x00 && f[4] == 0x02 {
        (f[5], f[6])
    } else if f[1] == 0x0a && f[2] == 0x01 && f[4] == 0x04 && f[5] == 0x05 {
        (f[6], f[7])
    } else if f[1] == 0x0a && f[2] == 0x01 && f[4] == 0x04 && f[5] == 0x02 && f[6] == 0x00 {
        return Some(Parsed::Offline);
    } else if f[1] & 0x7f == 0x05 && f[2] == 0x01 && f[4] & 0x0f > 0 {
        // the answer to 13 05 01 (HATOR's driver: GetPSD, the device id; its length varies by keyboard)
        return Some(Parsed::Ack);
    } else {
        return None;
    };
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(Parsed::Reading(Reading::new(level, flags & 0xf0 != 0 && flags & 0x0f == 0)))
}

/// output-report.ps1: every request with HidD_SetOutputReport, with the script's 60 ms after each.
/// The script failed when the device couldn't be opened or no report went out, and the Electron app
/// stopped it after 6 s; any of those was "could not send to device". Each report goes on a handle
/// of its own that gives up after those 6 s too (hid.rs OUTPUT_REPORT_LIMIT), so a stuck one ends
/// the sending about when the script would have been stopped.
fn send_control(io: &mut impl HidIo, path: &CStr) -> Res<()> {
    let give_up_at = Instant::now() + Duration::from_millis(SCRIPT_TIMEOUT_MS);
    let mut sent = 0;
    for request in &REQUESTS {
        if Instant::now() >= give_up_at {
            return Err(SEND_FAILED.into());
        }
        if io.send_output_report(path, request).is_ok() {
            sent += 1;
        }
        sleep_ms(REPORT_GAP_MS);
    }
    // Still sending at 6 s, the script was stopped: a failure whatever had gone out.
    if sent == 0 || Instant::now() >= give_up_at {
        return Err(SEND_FAILED.into());
    }
    Ok(())
}

/// What the listening learns besides a battery answer.
#[derive(Default)]
struct Heard {
    /// The receiver acknowledged the session, so it is there.
    answered: bool,
    /// The last refused write: plain writes are tried, not required.
    write_error: Option<String>,
}

/// Read frames on `path` while `more()` holds, writing every request each 500 ms when `poke`.
/// Returns the first battery answer: the reading, or "keyboard is off" for link status 0.
fn listen(
    io: &mut impl HidIo,
    path: &CStr,
    heard: &mut Heard,
    poke: bool,
    more: impl Fn() -> bool,
) -> Res<Option<Res<Reading>>> {
    let mut next_poke = Instant::now();
    while more() {
        if poke && Instant::now() >= next_poke {
            for request in &REQUESTS {
                if let Err(e) = io.write_keeping_handle(path, request) {
                    heard.write_error = Some(e);
                }
            }
            next_poke = Instant::now() + Duration::from_millis(REPOKE_MS);
        }
        match parse_frame(&io.read(path, READ_SLICE_MS)?) {
            Some(Parsed::Reading(reading)) => return Ok(Some(Ok(reading))),
            Some(Parsed::Offline) => return Ok(Some(Err(KEYBOARD_OFF.into()))),
            Some(Parsed::Ack) => heard.answered = true,
            None => {}
        }
    }
    Ok(None)
}

/// compx.js `readBattery`.
/// A mouse that is off or asleep is still the one on this receiver.
fn mouse_still_there(error: &str) -> bool {
    error.ends_with(" is off") || error.ends_with(" is asleep")
}

pub(crate) fn read_battery(io: &mut impl HidIo, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    let path = channel.path.as_c_str();
    if path_known(&MOUSE_RECEIVERS, path) {
        let result = kysona::read_mouse(io, d);
        if let Err(e) = &result {
            if !mouse_still_there(e) {
                forget_path(&MOUSE_RECEIVERS, path); // ask the keyboard way again next time
            }
        }
        return result;
    }
    io.acquire(path)?;
    io.read_queued(path)?; // a late reply to an old request is stale

    let mut heard = Heard::default();
    let plain_until = Instant::now() + Duration::from_millis(PLAIN_MS);
    if let Some(answer) = listen(io, path, &mut heard, true, || Instant::now() < plain_until)? {
        return answer;
    }

    // The same requests as control transfers, read back on this handle. The wait runs from when
    // they are out.
    let give_up_at = Instant::now() + Duration::from_millis(SCRIPT_TIMEOUT_MS + CONTROL_MS);
    let control_error = send_control(io, path).err();
    let control_until = Instant::now() + Duration::from_millis(CONTROL_MS);
    let more = || {
        let now = Instant::now();
        now < give_up_at && now < control_until
    };
    if let Some(answer) = listen(io, path, &mut heard, false, more)? {
        return answer;
    }
    if heard.answered {
        return Err("keyboard is not answering".into());
    }
    // No session answer at all: 3554:fa09 also carries mice (issues #244, #190, #82, #116), which
    // speak the VXE mouse frame instead.
    if d.vendor_id == VENDOR {
        let reading = kysona::read_mouse(io, d)?;
        remember_path(&MOUSE_RECEIVERS, path);
        return Ok(reading);
    }
    Err(heard.write_error.or(control_error).unwrap_or_else(|| TIMEOUT.to_string()))
}

impl Driver for Compx {
    fn id(&self) -> &'static str {
        "compx"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        matches(d)
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_battery(hid, d)
    }

    /// hid-client.js SLOW_DRIVERS: plain writes, control transfers and a mouse read after them can
    /// take longer than the usual 12 s.
    fn slow(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;
    use crate::drivers::kysona::fake::Fake;

    fn device(vendor_id: u16, product_id: u16, channels: &[(u16, u16, &str)]) -> LogicalDevice {
        let pages: Vec<(u16, u16)> = channels.iter().map(|(p, u, _)| (*p, *u)).collect();
        let mut d = test_device(vendor_id, product_id, "test", &pages);
        for (c, (_, _, path)) in d.channels.iter_mut().zip(channels) {
            c.path = CString::new(*path).unwrap();
        }
        d
    }

    fn hex_bytes(text: &str) -> Vec<u8> {
        let mut f: Vec<u8> = text.split(' ').map(|b| u8::from_str_radix(b, 16).unwrap()).collect();
        f.resize(LENGTH, 0);
        f
    }

    fn with_sum(mut f: Vec<u8>) -> Vec<u8> {
        f[LENGTH - 1] = f[..LENGTH - 1].iter().fold(0u8, |s, b| s.wrapping_add(*b));
        f
    }

    /// recheck-1201.test.js `f(...)`: these bytes, zeros, and the sum.
    fn f(bytes: &[u8]) -> Vec<u8> {
        let mut a = bytes.to_vec();
        a.resize(LENGTH, 0);
        with_sum(a)
    }

    fn reading(capacity: u8, charging: bool) -> Option<Parsed> {
        Some(Parsed::Reading(Reading::new(capacity, charging)))
    }

    fn requests() -> Vec<Vec<u8>> {
        REQUESTS.iter().map(|r| r.to_vec()).collect()
    }

    #[test]
    fn requests_carry_the_checksums_the_sources_document() {
        assert_eq!(frame(0x4a, 0x00)[19], 0x5d); // AULA F87 Pro: 13 4A 00 ... 5D
        assert_eq!(frame(0x4a, 0x01)[19], 0x5e); // MCHOSE G75: 13 4A 01 ... 5E
        assert_eq!(frame(0x05, 0x01).len(), 20);
        assert_eq!(&SESSION[..3], [0x13, 0x05, 0x01]);
        assert_eq!(SESSION[19], 0x19);
        assert_eq!(REQUESTS, [frame(0x05, 0x01), frame(0x4a, 0x01), frame(0x4a, 0x00)]);
    }

    #[test]
    fn reads_both_battery_answers_captured_on_real_keyboards() {
        // AULA F87 Pro, unplugged, 95%
        assert_eq!(parse_frame(&with_sum(hex_bytes("13 4A 01 00 02 5F 01"))), reading(95, false));
        // MCHOSE G75 Pro, 36%
        assert_eq!(parse_frame(&with_sum(hex_bytes("13 4A 01 00 02 24 01"))), reading(36, false));
        // Lingbao K98 push after the session, 100%
        assert_eq!(parse_frame(&with_sum(hex_bytes("13 0A 01 00 04 05 64 01"))), reading(100, false));
        // on external power
        let power = parse_frame(&with_sum(hex_bytes("13 4A 01 00 02 64 10")));
        assert_eq!(power, reading(100, true));
        // the receiver's session answer (AULA F99 Pro)
        assert_eq!(parse_frame(&with_sum(hex_bytes("13 05 01 00 0A 03 00 00 00 01 58 01"))), Some(Parsed::Ack));
    }

    #[test]
    fn wrong_checksums_echoes_and_empty_levels_are_not_readings() {
        let real = with_sum(hex_bytes("13 4A 01 00 02 5F 01"));
        assert_eq!(real[19], 0xc0, "matches the captured frame");
        let mut corrupt = real.clone();
        corrupt[19] = 0xc1;
        assert_eq!(parse_frame(&corrupt), None);
        assert_eq!(parse_frame(&frame(0x4a, 0x00)), None, "our own request echoed back");
        assert_eq!(parse_frame(&with_sum(hex_bytes("13 4A 01 00 02 00 01"))), None);
        assert_eq!(parse_frame(&with_sum(hex_bytes("13 4A 01 00 02 65 01"))), None, "above 100");
        assert_eq!(parse_frame(&SESSION), None, "our own session request echoed back");
        assert_eq!(parse_frame(&real[..19]), None, "too short");
        assert_eq!(parse_frame(&[]), None);
        // a longer input report is read by its first 20 bytes, as the JS does
        let mut long = real.clone();
        long.extend([0xaa; 12]);
        assert_eq!(parse_frame(&long), reading(95, false));
        let mut other = real.clone();
        other[0] = 0x14;
        assert_eq!(parse_frame(&with_sum(other)), None);
    }

    #[test]
    fn beiying_keyboards_charging_by_nibbles_link_status_push_and_any_getpsd_answer() {
        // HATOR HELLYBERRY
        assert_eq!(parse_frame(&f(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 70, 0x10])), reading(70, true));
        assert_eq!(parse_frame(&f(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 100, 0x11])), reading(100, false));
        assert_eq!(parse_frame(&f(&[0x13, 0x4a, 0x01, 0x00, 0x02, 64, 0x00])), reading(64, false));
        assert_eq!(parse_frame(&f(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x02, 0x00])), Some(Parsed::Offline), "link status 0");
        assert_eq!(parse_frame(&f(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x02, 0x01])), None, "link status 1 (#274) is no reading");
        assert_eq!(parse_frame(&f(&[0x13, 0x05, 0x01, 0x00, 0x06])), Some(Parsed::Ack));
        assert_eq!(parse_frame(&f(&[0x13, 0x05, 0x01, 0x00, 0x0a, 0x03])), Some(Parsed::Ack));
        // with the high bit of the command set, as answers carry it
        assert_eq!(parse_frame(&f(&[0x13, 0xca, 0x01, 0x00, 0x02, 33, 0x01])), reading(33, false));
        assert_eq!(parse_frame(&f(&[0x13, 0x85, 0x01, 0x00, 0x10])), None, "no length in the low nibble");
    }

    // test/check-1222.test.js 'MCHOSE G87 V2 1K receiver 3837:201b: 13 4A 01 and the 0A push on
    // ff02:0002, as M HUB reads it (#591)'
    #[test]
    fn mchose_g87_v2_1k_receiver_3837_201b() {
        let channels = [(1, 2), (1, 6), (0xff02, 1), (0xff00, 1), (0xff02, 2), (1, 0x80), (0xff01, 1), (0x0c, 1), (1, 0x0e)];
        let d = crate::device::test_device(0x3837, 0x201b, "MCHOSE 2.4G Wireless", &channels);
        assert_eq!(crate::drivers::detect(&d).map(|d| d.id()), Some("compx"));
        assert_eq!(channel_of(&d).unwrap().path_str(), "p4");
        // the owner's scan, sums included
        let scan = |head: &[u8], sum: u8| {
            let mut frame = head.to_vec();
            frame.resize(LENGTH - 1, 0);
            frame.push(sum);
            frame
        };
        assert_eq!(parse_frame(&scan(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x02, 0x01], 0x25)), None, "awake, no level");
        assert_eq!(parse_frame(&scan(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 0x5e], 0x85)), reading(94, false));
        assert_eq!(parse_frame(&scan(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 0x5f], 0x86)), reading(95, false));
        // the question, and an answer to it
        assert_eq!(frame(0x4a, 0x01)[19], 0x5e);
        assert_eq!(parse_frame(&f(&[0x13, 0x4a, 0x01, 0x00, 0x02, 0x5f, 0x10])), reading(95, true));
        assert!(crate::unconfirmed::IDS.contains(&"3837:201b"));
    }

    #[test]
    fn which_receivers_are_claimed() {
        let ch = [(0xff02, 2, "x"), (0xff04, 2, "y")];
        // MCHOSE K87 and G98 Pro
        assert!(matches(&device(0x41e4, 0x2001, &ch)));
        assert!(matches(&device(0x41e4, 0x2004, &ch)));
        assert!(!matches(&device(0x41e4, 0x2120, &ch))); // Ace 68 Air-II, can't be read (#170)
        // VGN's beiying dongles, by exact id
        let ff02 = [(0xff02, 2, "z")];
        assert!(matches(&device(0x391d, 0x2a01, &ff02)));
        assert!(matches(&device(0x258a, 0x027b, &ff02)));
        assert!(!matches(&device(0x258a, 0x0049, &ff02))); // Redragon Azure (#228): never
        // the HELLYBERRY HK75WL keyboard dongle (issue #274)
        let hk75 = [(0xff00, 1, "h1"), (1, 6, "h2"), (0xff02, 2, "h3"), (0xff01, 1, "h4"), (0xff02, 1, "h5")];
        assert!(matches(&device(0x379a, 0xa006, &hk75)));
        assert!(!matches(&device(0x379a, 0xa007, &hk75)));
        // the "Gaming KB" receiver 258a:0150 (BASIKE, Royal Kludge; issue #89), and only it
        assert!(matches(&device(0x258a, 0x0150, &ff02)));
        assert!(!matches(&device(0x258a, 0x0151, &ff02)));
        // test/devices-30e.test.js: more Royal Kludge receivers, and the captured frame
        assert!(matches(&device(0x258a, 0x0233, &ff02)) && matches(&device(0x258a, 0x01bb, &ff02)));
        assert_eq!(parse_frame(&f(&[0x13, 0x4a, 0x01, 0x00, 0x02, 0x64, 0x01])), reading(100, false));
        // test/research-1210 'BASIKE / RK receiver 258a:0150 is read by compx (#89)'
        let gaming_kb = crate::device::test_device(0x258a, 0x0150, "Gaming KB", &[(0xff02, 0x02)]);
        assert_eq!(crate::drivers::detect(&gaming_kb).map(|d| d.id()), Some("compx"));
        // the command collection is 0xFF02 with usage 2 or none
        assert!(matches(&device(0x3554, 0xfa09, &[(0xff02, 0, "u0")])));
        assert!(!matches(&device(0x3554, 0xfa09, &[(0xff02, 1, "u1"), (0xff04, 2, "u2")])));
        assert_eq!(channel_of(&device(0x379a, 0xa006, &hk75)).unwrap().path_str(), "h3");
    }

    #[test]
    fn the_compx_keyboard_receiver_gets_its_own_driver_not_the_kysona_mouse_one() {
        let receiver = device(0x3554, 0xfa09, &[(0x01, 6, "a"), (0xff02, 2, "b"), (0xff04, 2, "c")]);
        assert_eq!(detect(&receiver).map(|x| x.id()), Some("compx"));
        let vxe = device(0x3554, 0xf58a, &[(0xff02, 2, "d")]);
        assert_eq!(detect(&vxe).map(|x| x.id()), Some("kysona"));
        assert!(Compx.slow());
        assert!(!Compx.has_wired_identity());
        assert_eq!(Compx.id(), "compx");
    }

    /// compx-fallback.test.js `MouseOnly`: a receiver that answers only the VXE mouse frame.
    fn mouse_only(b: &[u8]) -> Vec<Vec<u8>> {
        match (b[0], b[1]) {
            (0x08, 0x03) => vec![vec![0x08, 0x03, 0, 0, 0, 1, 1, 0xb5, 0xb6, 0x0d, 0, 0, 0, 0, 0, 0, 0xd0]],
            (0x08, 0x04) => vec![vec![0x08, 0x04, 0, 0, 0, 0, 58, 0, 0x0f, 0xa0]],
            _ => Vec::new(),
        }
    }

    fn mouse_asleep(b: &[u8]) -> Vec<Vec<u8>> {
        match (b[0], b[1]) {
            (0x08, 0x03) => vec![vec![0x08, 0x03, 0, 0, 0, 1, 0, 0xb5, 0xb6, 0x0d, 0, 0, 0, 0, 0, 0, 0xd1]],
            _ => Vec::new(),
        }
    }

    #[test]
    fn a_fa09_receiver_that_never_answers_the_keyboard_session_is_read_as_a_mouse() {
        let mut fake = Fake::default();
        let receiver = device(0x3554, 0xfa09, &[(0xff02, 2, "c-fa09")]);
        let dev = fake.dev("c-fa09");
        dev.on_write = Some(mouse_only);
        dev.output_error = Some("could not send output report to device".into()); // no answer that way either
        assert!(matches(&receiver));
        assert_eq!(read_battery(&mut fake, &receiver).unwrap().capacity, 58);
        let dev = fake.dev("c-fa09");
        assert!(dev.sent.iter().any(|b| b[0] == 0x13), "the keyboard session was tried first");
        assert_eq!(dev.outputs_sent, requests(), "then as control transfers");
        assert!(dev.sent.iter().any(|b| b[0] == 0x08 && b[1] == 0x04), "then the mouse battery frame");

        // Once known to carry a mouse, the receiver is read as one straight away, without the
        // keyboard session.
        fake.dev("c-fa09").sent.clear();
        let started = Instant::now();
        assert_eq!(read_battery(&mut fake, &receiver).unwrap().capacity, 58);
        assert!(!fake.dev("c-fa09").sent.iter().any(|b| b[0] == 0x13), "no keyboard session the second time");
        assert!(started.elapsed() < Duration::from_millis(1500));

        // Off or asleep, it is still a mouse; a read that fails for another reason asks the keyboard way next
        // time.
        fake.dev("c-fa09").on_write = Some(mouse_asleep);
        assert_eq!(read_battery(&mut fake, &receiver), Err(kysona::ASLEEP.to_string()));
        assert!(path_known(&MOUSE_RECEIVERS, &CString::new("c-fa09").unwrap()));
        assert!(mouse_still_there("mouse is off"));
        assert!(!mouse_still_there("mouse is not answering"));
    }

    #[test]
    fn a_link_status_of_0_means_the_keyboard_is_off() {
        fn keyboard_off(b: &[u8]) -> Vec<Vec<u8>> {
            match b[1] {
                0x05 => vec![f(&[0x13, 0x05, 0x01, 0x00, 0x0a, 0x03])],
                _ => vec![f(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x02, 0x00])],
            }
        }
        let mut fake = Fake::default();
        let receiver = device(0x3554, 0xfa09, &[(0xff02, 2, "c-off")]);
        fake.dev("c-off").on_write = Some(keyboard_off);
        assert_eq!(read_battery(&mut fake, &receiver), Err("keyboard is off".to_string()));
        assert!(fake.dev("c-off").outputs_sent.is_empty(), "answered to plain writes");
    }

    #[test]
    fn a_push_left_from_the_last_poll_is_stale_and_the_session_push_is_read() {
        // The Lingbao K98 pushes its level after the session.
        fn k98(b: &[u8]) -> Vec<Vec<u8>> {
            match b[1] {
                0x05 => vec![f(&[0x13, 0x05, 0x01, 0x00, 0x0a, 0x03]), f(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 83, 0x01])],
                _ => Vec::new(),
            }
        }
        let mut fake = Fake::default();
        let receiver = device(0x3554, 0xfa09, &[(0xff02, 2, "c-push")]);
        fake.dev("c-push").reads = vec![Ok(f(&[0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 12, 0x01]))].into();
        fake.dev("c-push").on_write = Some(k98);
        assert_eq!(read_battery(&mut fake, &receiver), Ok(Reading::new(83, false)));
        assert!(fake.dev("c-push").outputs_sent.is_empty(), "answered to plain writes");
    }

    #[test]
    fn a_receiver_that_only_acknowledges_the_session_is_not_answering() {
        fn ack_only(b: &[u8]) -> Vec<Vec<u8>> {
            match b[1] {
                0x05 => vec![f(&[0x13, 0x05, 0x01, 0x00, 0x0a, 0x03])],
                _ => Vec::new(),
            }
        }
        let mut fake = Fake::default();
        let receiver = device(0x41e4, 0x2001, &[(0xff02, 2, "c-ack")]);
        fake.dev("c-ack").on_write = Some(ack_only);
        assert_eq!(read_battery(&mut fake, &receiver), Err("keyboard is not answering".to_string()));
        assert_eq!(fake.dev("c-ack").outputs_sent, requests(), "the control transfers were tried too");
    }

    #[test]
    fn an_answer_to_the_control_transfers_is_read() {
        // The AULA F87 Pro on battery: plain writes get nothing, HidD_SetOutputReport gets the level.
        fn f87(b: &[u8]) -> Vec<Vec<u8>> {
            match b[1] {
                0x4a => vec![f(&[0x13, 0x4a, 0x01, 0x00, 0x02, 0x5f, 0x01])],
                _ => Vec::new(),
            }
        }
        let mut fake = Fake::default();
        let receiver = device(0x391d, 0x2a01, &[(0xff02, 2, "c-control")]);
        fake.dev("c-control").on_output = Some(f87);
        let started = Instant::now();
        assert_eq!(read_battery(&mut fake, &receiver), Ok(Reading::new(95, false)));
        assert!(started.elapsed() >= Duration::from_millis(PLAIN_MS));
        let dev = fake.dev("c-control");
        assert_eq!(dev.outputs_sent, requests(), "all of them, as the script sent them");
        // the plain writes before them: the same requests, every 500 ms
        assert!(dev.sent.len() >= 3 && dev.sent.iter().all(|r| requests().contains(r)), "{:?}", dev.sent);
        assert_eq!(dev.sent[..3], requests()[..]);
    }

    #[test]
    fn no_answer_at_all_reports_the_refused_write_first() {
        let mut fake = Fake::default();
        let receiver = device(0x258a, 0x027b, &[(0xff02, 2, "c-silent")]);
        fake.dev("c-silent").write_error = Some("Cannot write to hid device".into());
        fake.dev("c-silent").output_error = Some("could not send output report to device".into());
        assert_eq!(read_battery(&mut fake, &receiver), Err("Cannot write to hid device".to_string()));

        let receiver = device(0x258a, 0x024f, &[(0xff02, 2, "c-silent-2")]);
        fake.dev("c-silent-2").output_error = Some("could not send output report to device".into());
        assert_eq!(read_battery(&mut fake, &receiver), Err(SEND_FAILED.to_string()));
        assert_eq!(fake.dev("c-silent-2").outputs_sent.len(), 3);
    }

    #[test]
    fn no_answer_and_nothing_refused_is_a_timeout() {
        let mut fake = Fake::default();
        let receiver = device(0x391d, 0x2a02, &[(0xff02, 2, "c-quiet")]);
        assert_eq!(read_battery(&mut fake, &receiver), Err(TIMEOUT.to_string()));
        assert!(fake.dev("c-quiet").sent.iter().all(|r| r[0] == 0x13), "never the mouse frame off VXE's own id");
    }

    #[test]
    fn no_command_channel() {
        let mut fake = Fake::default();
        assert_eq!(read_battery(&mut fake, &device(0x3554, 0xfa09, &[(0xff04, 2, "c-none")])), Err("no command channel".to_string()));
    }
}
