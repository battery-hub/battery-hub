//! Razer Barracuda X (2022) on its 2.4 GHz dongle (issues #120, #221, #244), ported from
//! src/main/hid/drivers/barracuda-x.js. The headset is an Airoha chip and the dongle a USB bridge
//! to it, so it doesn't speak Razer's usual protocol: it takes Airoha "RACE" commands. Mirrored
//! from mehdibouchami/razer-barracuda-x-battery (MIT, src/Protocol.cs), which credits
//! KhromotozzDevOut/razer-barracuda-battery-tray for the Macronix framing; HaloBattery reads the
//! 0552 the same way and confirmed it on hardware (3822 mV -> 38 %).
//!
//! ```text
//! RACE request  50 41 <group> <seq> <body...>
//! RACE reply    50 49 .. .. .. .. .. .. <len lo> <len hi> <group> <0x80|seq> <status> <payload...>
//!
//! remote mode   group 0x0E, body 02 E1 01  (only then does the dongle pass commands to the headset;
//!                                           in local mode it answers the battery request itself
//!                                           with a meaningless value)
//! percent       group 0x08, body 03 21 00 00  reply 50 49 08 .. [10]=21 [11]=01 [12]=len [13]=percent
//! cable         group 0x08, body 03 2A 00 00  reply [10]=2A [11]=01 [13]=01 plugged, 00 not
//! battery       group 0x06, body 01 00 31  reply [13..14] = millivolts, little-endian (fallback)
//! local mode    group 0x0E, body 02 E1 00  always sent on the way out, as Razer's own tool does
//! ```
//!
//! Two bridges exist, told apart by product id:
//! - 0x0552 Macronix: `01 40` enters app mode (answer `01 40 01 01`), then `01 80 <len> <race>`;
//!   replies `01 80 <len> <race frames>`.
//! - 0x0550 YS-Tech: `02 80 <len> <crc lo> <crc hi> <race>`, padded to 64 bytes, the
//!   CRC-16/XMODEM taken over the whole report; replies `02 <len> <race frames>`. The reference
//!   also reads an 'O'/'F' (taken/busy) acknowledgement with HidD_GetInputReport, which node-hid
//!   doesn't have, so the Electron app simply sends a request that gets no reply again, and so
//!   does this port.
//! - 0x0555 BlackShark V2 Pro (2023) dongle (issue #503): the YS-Tech frame without the CRC
//!   (bytes 3-4 stay 0) and with sequence 0, as Razer Synapse's own headset module sends it
//!   (OpenSynapse's RazerMxicHeadsetProtocol; OpenRazer PR #2862, HaloBattery, blackshark-battery
//!   and ferloom send the same bytes). Remote mode is sent twice, 35 ms apart, without waiting for
//!   an answer, as Synapse does; local mode once on the way out. Captured replies: 21 01 01 4B =
//!   75 %. The dongle also pushes 02 0D 50 49 01 C0 status reports, which don't fit a frame and are
//!   skipped. Not confirmed on hardware yet. (upgrade-electron c7561ab)
//! - 0x053A / 0x053C Barracuda Pro and Barracuda (2.4) dongles, 0x0539 / 0x053B their cables: the
//!   BlackShark's exchange in the Macronix frame (01 80 <len> <race>, no app mode) with sequence 08. Read
//!   on hardware by HaloBattery (Pro) and a Linux project (2.4); the cable ids are Razer's only.
//! - 0x0583, 0x0584 newer revisions of those two, and 0x0A49 the BlackShark V2 Pro for Xbox with its
//!   switch on PC: Razer's bundles put them on the BlackShark's class, asked the same way.
//! - 0x054E the earlier Barracuda X (2022) dongle, like the 0550 (krisgfx9, on hardware).
//!   (upgrade-electron 4304fbe)
//!
//! The level is the headset's own percentage and charging is its cable flag, both "customer data"
//! GETs (group 0x08) answered with op 01 and no 0x80|seq: from nightdevx/barracuda-x-battery (MIT,
//! barracuda.py, checked on a 0550) and leag/razer-barracuda (docs/PROTOCOL.md, 0552 captures:
//! GET 21 -> 21 01 01 VV, GET 2a -> 2a 01 01 VV; the headset also pushes 21/2a with op 02). Razer's
//! PC software doesn't read this headset (its level is in the Razer Audio phone app). When the
//! percentage gets no answer, the voltage is read instead and the level taken off a Li-ion curve
//! (checked against Razer's mobile app, 3975 mV = 70 %), with charging inferred from several
//! samples: they spread by 12 mV or more, or the lowest is 4180 mV or above. Not confirmed on
//! hardware here.

use std::ffi::CStr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::exchange::sleep_ms;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const RAZER: u16 = 0x1532;
const MACRONIX: u16 = 0x0552;
const YSTECH: u16 = 0x0550;
const BLACKSHARK: u16 = 0x0555;
const YSTECH_IDS: [u16; 2] = [YSTECH, 0x054e];
const BLACKSHARK_IDS: [u16; 4] = [BLACKSHARK, 0x0583, 0x0584, 0x0a49];
const BARRACUDA_PRO_IDS: [u16; 4] = [0x053a, 0x0539, 0x053c, 0x053b];

/// JS `DIRECT_IDS`: remote mode is sent blind, with a fixed sequence byte.
fn is_direct(product_id: u16) -> bool {
    BLACKSHARK_IDS.contains(&product_id) || BARRACUDA_PRO_IDS.contains(&product_id)
}

fn fixed_sequence(product_id: u16) -> u8 {
    if BARRACUDA_PRO_IDS.contains(&product_id) { 0x08 } else { 0x00 }
}

/// The BlackShark's pause between its two remote-mode frames.
const BLACKSHARK_REMOTE_GAP_MS: u64 = 35;
const VENDOR_PAGE: u16 = 0xff00;
const REPORT_SIZE: usize = 64;
/// A RACE command: its group and body.
type Command<'a> = (u8, &'a [u8]);
const REMOTE_MODE: Command<'static> = (0x0e, &[0x02, 0xe1, 0x01]);
const LOCAL_MODE: Command<'static> = (0x0e, &[0x02, 0xe1, 0x00]);
const GET_BATTERY: Command<'static> = (0x06, &[0x01, 0x00, 0x31]);
const PERCENT: u8 = 0x21;
const CABLE: u8 = 0x2a;
const SAMPLES: usize = 5;
const SAMPLE_GAP_MS: u64 = 300;
const REPLY_TIMEOUT_MS: u64 = 800;
const SENDS: usize = 3;
const CHARGE_JITTER_MV: u32 = 12;
const CHARGE_VOLTAGE_MV: u32 = 4180;
/// mV at 0, 10 ... 100 %.
const CURVE: [u32; 11] = [3300, 3680, 3750, 3790, 3830, 3870, 3910, 3960, 4020, 4080, 4150];

pub struct BarracudaX;

/// A customer-data GET of command `cmd` (group 0x08).
pub fn custom_get(cmd: u8) -> (u8, [u8; 4]) {
    (0x08, [0x03, cmd, 0x00, 0x00])
}

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == VENDOR_PAGE)
}

pub fn crc16_xmodem(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in bytes {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

/// JS module-level `sequence`: 1-127 and round again, shared by every request this driver sends.
static SEQUENCE: Mutex<u8> = Mutex::new(0);

fn next_sequence() -> u8 {
    let mut sequence = SEQUENCE.lock().unwrap_or_else(|e| e.into_inner());
    *sequence = *sequence % 127 + 1;
    *sequence
}

/// The output report carrying a RACE request on this bridge.
pub fn frame_for(product_id: u16, race: &[u8]) -> Vec<u8> {
    if product_id == MACRONIX {
        let mut frame = vec![0x01, 0x80, race.len() as u8];
        frame.extend_from_slice(race);
        return frame;
    }
    if BARRACUDA_PRO_IDS.contains(&product_id) {
        let mut frame = vec![0x01, 0x80, race.len() as u8];
        frame.extend_from_slice(race);
        frame.resize(frame.len().max(REPORT_SIZE), 0);
        return frame;
    }
    // (a request longer than the report would grow it, as the JS array does)
    let mut frame = vec![0u8; REPORT_SIZE.max(5 + race.len())];
    frame[0] = 0x02;
    frame[1] = 0x80;
    frame[2] = race.len() as u8;
    frame[5..5 + race.len()].copy_from_slice(race);
    if BLACKSHARK_IDS.contains(&product_id) {
        return frame;
    }
    let crc = crc16_xmodem(&frame);
    frame[3] = (crc & 0xff) as u8;
    frame[4] = (crc >> 8) as u8;
    frame
}

/// Which frames answer a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// By default the group and 0x80|seq (JS `answers(group, seq)`).
    Seq { group: u8, seq: u8 },
    /// A customer-data GET (group 0x08) is answered by its command id with op 01 instead
    /// (JS `customAnswer(cmd)`).
    Custom(u8),
}

impl Answer {
    fn matches(self, f: &[u8]) -> bool {
        match self {
            Answer::Seq { group, seq } => f.get(10) == Some(&group) && f.get(11) == Some(&(0x80 | seq)),
            Answer::Custom(cmd) => f.get(2) == Some(&0x08) && f.get(10) == Some(&cmd) && f.get(11) == Some(&0x01),
        }
    }
}

pub fn answers(group: u8, seq: u8) -> Answer {
    Answer::Seq { group, seq }
}

pub fn custom_answer(cmd: u8) -> Answer {
    Answer::Custom(cmd)
}

/// One input report can carry several RACE frames back to back (the dongle also sends status
/// events), so all of them are walked for the one answering this request.
fn find_frame(report: &[u8], offset: usize, length: usize, answer: Answer) -> Option<&[u8]> {
    let end = (offset + length).min(report.len());
    let mut pos = offset;
    while pos + 10 <= end {
        if report[pos] != 0x50 || report[pos + 1] != 0x49 {
            return None;
        }
        let frame_end = pos + 10 + (usize::from(report[pos + 8]) | (usize::from(report[pos + 9]) << 8));
        if frame_end > end {
            return None;
        }
        let frame = &report[pos..frame_end];
        if frame.len() >= 13 && answer.matches(frame) {
            return Some(frame);
        }
        pos = frame_end;
    }
    None
}

/// The RACE frame answering a request in an input report from either bridge, or `None`.
pub fn reply_in(product_id: u16, r: &[u8], answer: Answer) -> Option<&[u8]> {
    if product_id == MACRONIX || BARRACUDA_PRO_IDS.contains(&product_id) {
        if r.len() < 3 || r[0] != 0x01 || r[1] != 0x80 {
            return None;
        }
        return find_frame(r, 3, usize::from(r[2]), answer);
    }
    if r.len() < 2 || r[0] != 0x02 {
        return None;
    }
    find_frame(r, 2, usize::from(r[1]), answer)
}

/// The battery reply's millivolts (status 0, 2500-4500 mV), or `None`.
fn millivolts(reply: Option<&[u8]>) -> Option<u32> {
    let r = reply?;
    if r.len() < 15 || r[12] != 0x00 {
        return None;
    }
    let mv = u32::from(r[13]) | (u32::from(r[14]) << 8);
    (2500..=4500).contains(&mv).then_some(mv)
}

/// The first value byte of a customer-data reply, or `None`.
pub fn custom_value(reply: Option<&[u8]>) -> Option<u8> {
    let r = reply?;
    if r.len() < 14 || r[12] < 1 || r.len() < 13 + usize::from(r[12]) {
        return None;
    }
    Some(r[13])
}

/// The level off the Li-ion curve: 10 % steps, floored in between.
pub fn to_percent(mv: u32) -> u8 {
    if mv <= CURVE[0] {
        return 0;
    }
    for i in 1..CURVE.len() {
        if mv < CURVE[i] {
            // CURVE[i - 1] <= mv here, so nothing underflows; at most 99
            return ((i as u32 - 1) * 10 + ((mv - CURVE[i - 1]) * 10) / (CURVE[i] - CURVE[i - 1])) as u8;
        }
    }
    100
}

/// A reading from voltage samples: the lowest one, charging when they spread by 12 mV or more or
/// the lowest is 4180 mV or above. `None` for no samples (the JS never calls it with none).
pub fn from_samples(samples: &[u32]) -> Option<Reading> {
    let mv = *samples.iter().min()?;
    let highest = *samples.iter().max()?;
    let charging = highest - mv >= CHARGE_JITTER_MV || mv >= CHARGE_VOLTAGE_MV;
    Some(Reading::new(to_percent(mv).max(1), charging).with_voltage(mv))
}

/// The session.js calls this driver makes. `Hid` is the real thing; the tests simulate a dongle.
pub(super) trait Io {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
    fn sleep(&mut self, ms: u64);
}

impl Io for Hid {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        Hid::acquire(self, path)
    }

    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        Hid::read_queued(self, path)
    }

    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        Hid::write(self, path, bytes)
    }

    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Hid::read(self, path, timeout_ms)
    }

    fn sleep(&mut self, ms: u64) {
        sleep_ms(ms);
    }
}

/// JS `Math.max(1, deadline - Date.now())`.
fn ms_left(deadline: Instant) -> i32 {
    let left = deadline.saturating_duration_since(Instant::now()).as_millis();
    i32::try_from(left).unwrap_or(i32::MAX).max(1)
}

/// Send one RACE command and wait for the frame answering it: up to 3 sends, each followed by
/// 800 ms of reading (a read that times out ends the wait). `custom`: the command of a
/// customer-data GET, which is answered by that instead of the sequence number. `Ok(None)` when
/// nothing answered; `Err` only for a failed HID call.
fn race(io: &mut impl Io, path: &CStr, product_id: u16, (group, body): Command<'_>, custom: Option<u8>) -> Res<Option<Vec<u8>>> {
    let seq = if is_direct(product_id) { fixed_sequence(product_id) } else { next_sequence() };
    let answer = match custom {
        Some(cmd) => custom_answer(cmd),
        None => answers(group, seq),
    };
    let mut request = vec![0x50, 0x41, group, seq];
    request.extend_from_slice(body);
    let out = frame_for(product_id, &request);
    for _ in 0..SENDS {
        io.write(path, &out)?;
        let deadline = Instant::now() + Duration::from_millis(REPLY_TIMEOUT_MS);
        while Instant::now() < deadline {
            let frame = io.read(path, ms_left(deadline))?;
            if frame.is_empty() {
                break;
            }
            if let Some(reply) = reply_in(product_id, &frame, answer) {
                return Ok(Some(reply.to_vec()));
            }
        }
    }
    Ok(None)
}

/// The Macronix bridge's app mode: `01 40`, answered `01 40 01 01` within 800 ms.
fn enter_app_mode(io: &mut impl Io, path: &CStr) -> Res<bool> {
    io.write(path, &[0x01, 0x40])?;
    let deadline = Instant::now() + Duration::from_millis(REPLY_TIMEOUT_MS);
    while Instant::now() < deadline {
        let r = io.read(path, ms_left(deadline))?;
        if r.is_empty() {
            return Ok(false);
        }
        if r.first() == Some(&0x01) && r.get(1) == Some(&0x40) {
            return Ok(r.get(2) == Some(&0x01) && r.get(3) == Some(&0x01));
        }
    }
    Ok(false)
}

/// Why the remote-mode part ended without a reading.
enum Stop {
    /// A HID call failed (node-hid's message).
    Hid(String),
    /// The headset is away.
    Headset(&'static str),
}

/// What the headset told in remote mode: its own level, or voltage samples (maybe none).
enum Heard {
    Direct(Reading),
    Samples(Vec<u32>),
}

/// The JS `try` block: remote mode, then the percentage and cable flag, else the voltage.
fn in_remote_mode(io: &mut impl Io, path: &CStr, product_id: u16) -> Result<Heard, Stop> {
    let remote = race(io, path, product_id, REMOTE_MODE, None).map_err(Stop::Hid)?;
    let Some(remote) = remote else {
        return Err(Stop::Headset("headset is not answering"));
    };
    if remote.get(12) != Some(&0x00) {
        return Err(Stop::Headset("headset is off"));
    }
    let (group, body) = custom_get(PERCENT);
    let percent = custom_value(race(io, path, product_id, (group, &body), Some(PERCENT)).map_err(Stop::Hid)?.as_deref());
    if let Some(percent) = percent.filter(|p| *p <= 100) {
        let (group, body) = custom_get(CABLE);
        let cable = custom_value(race(io, path, product_id, (group, &body), Some(CABLE)).map_err(Stop::Hid)?.as_deref());
        return Ok(Heard::Direct(Reading::new(percent, cable == Some(1))));
    }
    let mut samples = Vec::new();
    for i in 0..SAMPLES {
        if i > 0 {
            io.sleep(SAMPLE_GAP_MS);
        }
        let reply = race(io, path, product_id, GET_BATTERY, None).map_err(Stop::Hid)?;
        if let Some(mv) = millivolts(reply.as_deref()) {
            samples.push(mv);
        }
    }
    Ok(Heard::Samples(samples))
}

/// A frame with the fixed sequence, sent without waiting for an answer.
fn send_direct(io: &mut impl Io, path: &CStr, product_id: u16, (group, body): Command<'_>) -> Res<usize> {
    let mut request = vec![0x50, 0x41, group, fixed_sequence(product_id)];
    request.extend_from_slice(body);
    io.write(path, &frame_for(product_id, &request))
}

/// JS `readDirect`'s `try` block: remote mode twice, then the percentage and cable flag.
fn direct_in_remote_mode(io: &mut impl Io, path: &CStr, product_id: u16) -> Result<Reading, Stop> {
    for _ in 0..2 {
        send_direct(io, path, product_id, REMOTE_MODE).map_err(Stop::Hid)?;
        io.sleep(BLACKSHARK_REMOTE_GAP_MS);
    }
    let (group, body) = custom_get(PERCENT);
    let percent = custom_value(race(io, path, product_id, (group, &body), Some(PERCENT)).map_err(Stop::Hid)?.as_deref());
    let Some(percent) = percent.filter(|p| *p <= 100) else {
        return Err(Stop::Headset("headset is off"));
    };
    let (group, body) = custom_get(CABLE);
    let cable = custom_value(race(io, path, product_id, (group, &body), Some(CABLE)).map_err(Stop::Hid)?.as_deref());
    Ok(Reading::new(percent, cable == Some(1)))
}

/// JS `readDirect`: local mode once on the way out, whatever happened (as below, not after a
/// failed HID call).
fn read_direct(io: &mut impl Io, path: &CStr, product_id: u16) -> Res<Reading> {
    let heard = direct_in_remote_mode(io, path, product_id);
    if !matches!(heard, Err(Stop::Hid(_))) {
        let _ = send_direct(io, path, product_id, LOCAL_MODE);
    }
    match heard {
        Ok(reading) => Ok(reading),
        Err(Stop::Hid(e)) => Err(e),
        Err(Stop::Headset(e)) => Err(e.to_string()),
    }
}

pub(super) fn read_battery_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    let path = channel.path.as_c_str();
    let product_id = d.product_id;
    io.acquire(path)?;
    io.read_queued(path)?;
    if is_direct(product_id) {
        return read_direct(io, path, product_id);
    }
    if product_id == MACRONIX && !enter_app_mode(io, path)? {
        return Err("headset is not answering".into());
    }
    let heard = in_remote_mode(io, path, product_id);
    // Back to local mode whatever happened, so the dongle is left the way Razer's software expects
    // (its own failure is ignored). Except after a failed HID call: the JS session closed that
    // handle, so this write failed at once there, whereas `Hid` would open a new one.
    if !matches!(heard, Err(Stop::Hid(_))) {
        let _ = race(io, path, product_id, LOCAL_MODE, None);
    }
    match heard {
        Ok(Heard::Direct(reading)) => Ok(reading),
        Ok(Heard::Samples(samples)) => from_samples(&samples).ok_or_else(|| "headset is off".to_string()),
        Err(Stop::Hid(e)) => Err(e),
        Err(Stop::Headset(e)) => Err(e.to_string()),
    }
}

impl Driver for BarracudaX {
    fn id(&self) -> &'static str {
        "barracuda-x"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == RAZER && (d.product_id == MACRONIX || YSTECH_IDS.contains(&d.product_id) || is_direct(d.product_id)) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_battery_with(hid, d)
    }

    /// Up to 3 sends of 800 ms per command, and five voltage samples 300 ms apart.
    fn slow(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::device::test_device;
    use crate::hid::ERR_WRITE;

    fn dongle_device(product_id: u16) -> LogicalDevice {
        test_device(RAZER, product_id, "", &[(VENDOR_PAGE, 1)])
    }

    // test/scan-1129.test.js 'Barracuda X: both dongles match on their vendor collection'
    #[test]
    fn both_dongles_match_on_their_vendor_collection() {
        assert!(BarracudaX.matches(&dongle_device(0x0550)));
        assert!(BarracudaX.matches(&dongle_device(0x0552)));
        assert!(!BarracudaX.matches(&dongle_device(0x0574)));
        assert_eq!(crate::drivers::detect(&dongle_device(0x0550)).map(|d| d.id()), Some("barracuda-x"));
        // not without the vendor collection, nor under another vendor id
        assert!(!BarracudaX.matches(&test_device(RAZER, 0x0550, "", &[(0x0c, 1), (0xff01, 1)])));
        assert!(!BarracudaX.matches(&test_device(0x1234, 0x0550, "", &[(VENDOR_PAGE, 1)])));
        // the Barracuda X (2021) is the table's Avnera read
        assert!(!BarracudaX.matches(&dongle_device(0x0536)));
        assert!(BarracudaX.slow());
    }

    // test/scan-1129.test.js 'Barracuda X: CRC-16/XMODEM and the two framings'
    #[test]
    fn crc16_xmodem_and_the_two_framings() {
        assert_eq!(crc16_xmodem(b"123456789"), 0x31c3);
        let race: [u8; 7] = [0x50, 0x41, 0x06, 0x01, 0x01, 0x00, 0x31];
        assert_eq!(frame_for(0x0552, &race), [&[0x01, 0x80, 7][..], &race[..]].concat());
        let ys = frame_for(0x0550, &race);
        assert_eq!(ys.len(), 64);
        assert_eq!(ys[..3], [0x02, 0x80, 7]);
        assert_eq!(ys[5..12], race);
        let mut check = ys.clone();
        check[3] = 0;
        check[4] = 0;
        assert_eq!(crc16_xmodem(&check), u16::from(ys[3]) | (u16::from(ys[4]) << 8));
    }

    /// Byte for byte what barracuda-x.js frameFor sends (golden vectors from the JS).
    #[test]
    fn frames_are_the_js_frames() {
        assert_eq!(crc16_xmodem(&[]), 0);
        assert_eq!(crc16_xmodem(&[0xff; 64]), 0x278e);
        let cases: [(&[u8], [u8; 2]); 5] = [
            (&[0x50, 0x41, 0x0e, 0x01, 0x02, 0xe1, 0x01], [0x33, 0x3e]), // remote mode, seq 1
            (&[0x50, 0x41, 0x0e, 0x7f, 0x02, 0xe1, 0x00], [0xeb, 0x8d]), // local mode, seq 127
            (&[0x50, 0x41, 0x08, 0x02, 0x03, 0x21, 0x00, 0x00], [0xf7, 0x6c]), // GET 21
            (&[0x50, 0x41, 0x08, 0x03, 0x03, 0x2a, 0x00, 0x00], [0x04, 0x3a]), // GET 2A
            (&[0x50, 0x41, 0x06, 0x04, 0x01, 0x00, 0x31], [0x78, 0xde]), // battery
        ];
        for (race, crc) in cases {
            let ys = frame_for(YSTECH, race);
            let mut expected = vec![0x02, 0x80, race.len() as u8, crc[0], crc[1]];
            expected.extend_from_slice(race);
            expected.resize(64, 0);
            assert_eq!(ys, expected);
            assert_eq!(frame_for(MACRONIX, race), [&[0x01, 0x80, race.len() as u8][..], race].concat());
        }
    }

    /// The BlackShark dongle as the JS test fakes it: each read answers the last command written
    /// (byte 10), the first GET 21 with a status report in front.
    #[derive(Default)]
    struct BlackShark {
        writes: Vec<Vec<u8>>,
        sleeps: Vec<u64>,
        sent_status: bool,
        percent: u8,
    }

    impl Io for BlackShark {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(Vec::new())
        }
        fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.writes.push(bytes.to_vec());
            Ok(bytes.len())
        }
        fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            let head = [0x02, 0x0e, 0x50, 0x49, 0x08, 0xce, 0x2d, 0x83, 0x03, 0x00, 0x04, 0x00];
            Ok(match self.writes.last().map(|f| f[10]) {
                Some(0x21) if !self.sent_status => {
                    self.sent_status = true;
                    vec![0x02, 0x0d, 0x50, 0x49, 0x01, 0xc0, 0, 0, 0, 0, 0x30, 0]
                }
                Some(0x21) => [&head[..], &[0x21, 0x01, 0x01, self.percent]].concat(),
                Some(0x2a) => [&head[..], &[0x2a, 0x01, 0x01, 0x01]].concat(),
                _ => Vec::new(),
            })
        }
        fn sleep(&mut self, ms: u64) {
            self.sleeps.push(ms);
        }
    }

    // test/check-1212.test.js 'Razer BlackShark V2 Pro (2023) dongle 1532:0555: Synapse's PA frames
    // without CRC, seq 0, reply 21 01 01 <pct> (#503)'
    #[test]
    fn blackshark_v2_pro_2023_dongle_synapses_frames_without_crc_seq_0() {
        let d = test_device(RAZER, 0x0555, "Razer BlackShark V2 Pro 2.4", &[(0x0c, 1), (VENDOR_PAGE, 1)]);
        assert_eq!(crate::drivers::detect(&d).map(|x| x.id()), Some("barracuda-x"));
        let remote = frame_for(0x0555, &[0x50, 0x41, 0x0e, 0x00, 0x02, 0xe1, 0x01]);
        assert_eq!(remote[..12], [0x02, 0x80, 0x07, 0, 0, 0x50, 0x41, 0x0e, 0x00, 0x02, 0xe1, 0x01]);
        assert_eq!(remote.len(), 64);
        let mut io = BlackShark { percent: 0x4b, ..BlackShark::default() };
        assert_eq!(read_battery_with(&mut io, &d), Ok(Reading::new(75, true)));
        let sent: Vec<Vec<u8>> = io.writes.iter().map(|f| f[7..12].to_vec()).collect();
        assert_eq!(
            sent,
            [
                vec![0x0e, 0, 2, 0xe1, 1],
                vec![0x0e, 0, 2, 0xe1, 1],
                vec![0x08, 0, 3, 0x21, 0],
                vec![0x08, 0, 3, 0x2a, 0],
                vec![0x0e, 0, 2, 0xe1, 0]
            ]
        );
        assert_eq!(io.sleeps, [35, 35]);
        assert!(io.writes.iter().all(|f| f[3] == 0 && f[4] == 0), "no CRC");
        // a level over 100 is the headset being off; local mode still goes out
        let mut off = BlackShark { percent: 0xff, ..BlackShark::default() };
        assert_eq!(read_battery_with(&mut off, &d), Err("headset is off".to_string()));
        assert_eq!(off.writes.last().unwrap()[7..12], [0x0e, 0, 2, 0xe1, 0]);
        assert!(crate::unconfirmed::IDS.contains(&"1532:0555"));
    }

    #[test]
    fn the_sequence_runs_1_to_127() {
        for _ in 0..300 {
            let seq = next_sequence();
            assert!((1..=127).contains(&seq), "{seq}");
        }
    }

    // test/scan-1129.test.js 'Barracuda X: the battery reply is found behind a status event, and
    // read off the curve'
    #[test]
    fn the_battery_reply_behind_a_status_event_and_the_curve() {
        let event: [u8; 12] = [0x50, 0x49, 0, 0, 0, 0, 0, 0, 2, 0, 0x11, 0x00];
        let answer: [u8; 15] = [0x50, 0x49, 0, 0, 0, 0, 0, 0, 5, 0, 0x06, 0x85, 0x00, 0xee, 0x0e]; // 3822 mV
        let ys = [&[0x02, (event.len() + answer.len()) as u8][..], &event[..], &answer[..]].concat();
        let frame = reply_in(0x0550, &ys, answers(0x06, 0x05)).unwrap();
        assert_eq!(u16::from(frame[13]) | (u16::from(frame[14]) << 8), 3822);
        assert_eq!(millivolts(Some(frame)), Some(3822));
        assert_eq!(reply_in(0x0550, &ys, answers(0x06, 0x06)), None);
        assert!(reply_in(0x0552, &[&[0x01, 0x80, answer.len() as u8][..], &answer[..]].concat(), answers(0x06, 0x05)).is_some());
        assert_eq!(to_percent(3822), 38);
        assert_eq!(to_percent(3975), 72);
        assert_eq!(from_samples(&[3822, 3825, 3820]), Some(Reading::new(37, false).with_voltage(3820)));
        assert_eq!(from_samples(&[3900, 3940]).unwrap().charging, Some(true));
    }

    /// toPercent over 3200-4300 mV, the same as the JS (weighted sum computed from barracuda-x.js),
    /// and fromSamples at its edges.
    #[test]
    fn the_curve_is_the_js_curve() {
        let sum: u64 = (3200..=4300u32).map(|mv| u64::from(to_percent(mv)) * u64::from(mv - 3199)).sum();
        assert_eq!(sum, 36_991_435);
        for (mv, percent) in [
            (3300, 0),
            (3301, 0),
            (3679, 9),
            (3680, 10),
            (3681, 10),
            (3749, 19),
            (3750, 20),
            (3829, 39),
            (3830, 40),
            (4149, 99),
            (4150, 100),
            (4151, 100),
            (2500, 0),
            (4500, 100),
        ] {
            assert_eq!(to_percent(mv), percent, "{mv}");
        }
        assert_eq!(from_samples(&[3300]), Some(Reading::new(1, false).with_voltage(3300)));
        assert_eq!(from_samples(&[4180, 4181]), Some(Reading::new(100, true).with_voltage(4180)));
        assert_eq!(from_samples(&[4000, 4011]), Some(Reading::new(76, false).with_voltage(4000)));
        assert_eq!(from_samples(&[4000, 4012]), Some(Reading::new(76, true).with_voltage(4000)));
        assert_eq!(from_samples(&[]), None);
    }

    #[test]
    fn millivolts_need_status_0_and_a_plausible_value() {
        let reply = |status: u8, mv: u16| -> Vec<u8> {
            vec![0x50, 0x49, 0, 0, 0, 0, 0, 0, 5, 0, 0x06, 0x81, status, mv as u8, (mv >> 8) as u8]
        };
        assert_eq!(millivolts(Some(&reply(0, 2500)[..])), Some(2500));
        assert_eq!(millivolts(Some(&reply(0, 4500)[..])), Some(4500));
        assert_eq!(millivolts(Some(&reply(0, 2499)[..])), None);
        assert_eq!(millivolts(Some(&reply(0, 4501)[..])), None);
        assert_eq!(millivolts(Some(&reply(1, 3900)[..])), None);
        assert_eq!(millivolts(Some(&reply(0, 3900)[..14])), None);
        assert_eq!(millivolts(None), None);
    }

    // test/scan-1129.test.js 'Barracuda X: the headset's own percentage and cable flag
    // (customer-data GETs 21 and 2A)'
    #[test]
    fn the_headsets_own_percentage_and_cable_flag() {
        assert_eq!(custom_get(0x21), (0x08, [0x03, 0x21, 0x00, 0x00]));
        let event: [u8; 14] = [0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x20, 0x02, 0x01, 0x01]; // link event, op 02
        let percent: [u8; 14] = [0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x21, 0x01, 0x01, 0x26]; // 38 %
        let ys = [&[0x02, (event.len() + percent.len()) as u8][..], &event[..], &percent[..]].concat();
        let reply = reply_in(0x0550, &ys, custom_answer(0x21));
        assert_eq!(custom_value(reply), Some(38));
        assert_eq!(reply_in(0x0550, &ys, custom_answer(0x2a)), None);
        let pushed: [u8; 14] = [0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x21, 0x02, 0x01, 0x30]; // op 02: pushed, not the answer
        assert_eq!(reply_in(0x0552, &[&[0x01, 0x80, pushed.len() as u8][..], &pushed[..]].concat(), custom_answer(0x21)), None);
        let cable: [u8; 14] = [0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x2a, 0x01, 0x01, 0x01];
        let wrapped = [&[0x01, 0x80, cable.len() as u8][..], &cable[..]].concat();
        assert_eq!(custom_value(reply_in(0x0552, &wrapped, custom_answer(0x2a))), Some(1));
        assert_eq!(custom_value(Some(&[0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 3, 0, 0x21, 0x01, 0x00][..])), None);
        // the value length byte must be covered (golden vectors from barracuda-x.js customValue)
        assert_eq!(custom_value(Some(&[0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x21, 0x01, 0x02, 0x26][..])), None);
        assert_eq!(custom_value(Some(&[0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x21, 0x01, 0x02, 0x26, 0x00][..])), Some(38));
        assert_eq!(custom_value(Some(&[0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x21, 0x01, 0x00, 0x26][..])), None);
        assert_eq!(custom_value(None), None);
    }

    /// Edge cases of the frame walk, checked against barracuda-x.js replyIn.
    #[test]
    fn frames_are_walked_like_the_js() {
        let answer: [u8; 15] = [0x50, 0x49, 0, 0, 0, 0, 0, 0, 5, 0, 0x06, 0x85, 0x00, 0xee, 0x0e];
        let m = answers(0x06, 0x05);
        let ys = |head: &[u8], tail: &[u8]| [head, tail].concat();
        // the declared length cuts the frame short
        assert_eq!(reply_in(YSTECH, &ys(&[0x02, answer.len() as u8 - 1], &answer), m), None);
        // anything but a RACE frame where one should start ends the walk
        assert_eq!(reply_in(YSTECH, &ys(&[0x02, answer.len() as u8 + 1, 0x00], &answer), m), None);
        // the Macronix header is 01 80
        assert_eq!(reply_in(MACRONIX, &ys(&[0x01, 0x81, answer.len() as u8], &answer), m), None);
        assert_eq!(reply_in(MACRONIX, &[0x01, 0x80], m), None);
        assert_eq!(reply_in(YSTECH, &[0x02], m), None);
        assert_eq!(reply_in(YSTECH, &[], m), None);
        assert_eq!(reply_in(YSTECH, &ys(&[0x01, answer.len() as u8], &answer), m), None);
        // a declared length past the report is cut to the report
        assert_eq!(reply_in(YSTECH, &ys(&[0x02, 200], &answer), m), Some(&answer[..]));
        // a frame too short to answer is stepped over
        let tiny: [u8; 12] = [0x50, 0x49, 0, 0, 0, 0, 0, 0, 2, 0, 0x06, 0x85];
        let both = [&[0x02, (tiny.len() + answer.len()) as u8][..], &tiny[..], &answer[..]].concat();
        assert_eq!(reply_in(YSTECH, &both, m), Some(&answer[..]));
        // a frame running past the report is not read
        assert_eq!(reply_in(YSTECH, &ys(&[0x02, 200], &answer[..14]), m), None);
    }

    /// A Barracuda X dongle simulated from the protocol above: it decodes each request it is sent
    /// and answers as `Headset` says, with a status event in front of every answer.
    struct Dongle {
        product_id: u16,
        headset: Headset,
        /// Input reports waiting to be read, oldest first.
        inbox: VecDeque<Vec<u8>>,
        /// Every report written, in order (a failed write included).
        written: Vec<Vec<u8>>,
        /// Reports dropped by `read_queued` (stale ones), and when: the number written by then.
        drained: Vec<(usize, Vec<u8>)>,
        sleeps: Vec<u64>,
        /// Writes fail from this many on, as an unplugged dongle's do.
        writes_ok: usize,
    }

    #[derive(Default)]
    struct Headset {
        /// Answer to the Macronix app-mode request (01 40 ..), if any.
        app_mode: Option<[u8; 2]>,
        /// Status byte of the remote-mode answer; `None`: no answer.
        remote: Option<u8>,
        percent: Option<u8>,
        cable: Option<u8>,
        /// Successive answers to the battery request; none left: no answer.
        millivolts: VecDeque<u16>,
    }

    fn dongle(product_id: u16, headset: Headset) -> Dongle {
        Dongle {
            product_id,
            headset,
            inbox: VecDeque::new(),
            written: Vec::new(),
            drained: Vec::new(),
            sleeps: Vec::new(),
            writes_ok: usize::MAX,
        }
    }

    /// A RACE reply frame: 50 49 <b2> 00 00 00 00 00 <len lo> <len hi> <rest>.
    fn frame(b2: u8, rest: &[u8]) -> Vec<u8> {
        let mut f = vec![0x50, 0x49, b2, 0, 0, 0, 0, 0, rest.len() as u8, 0];
        f.extend_from_slice(rest);
        f
    }

    /// The input report a bridge sends with these RACE frames in it.
    fn report(product_id: u16, frames: &[Vec<u8>]) -> Vec<u8> {
        let body = frames.concat();
        let mut r = if product_id == MACRONIX { vec![0x01, 0x80, body.len() as u8] } else { vec![0x02, body.len() as u8] };
        r.extend_from_slice(&body);
        r.resize(64, 0);
        r
    }

    /// The RACE request inside a written report: (group, seq, body). Checks the framing.
    fn decode(product_id: u16, out: &[u8]) -> Option<(u8, u8, Vec<u8>)> {
        let race = if product_id == MACRONIX {
            if out.get(..2)? != [0x01, 0x80] {
                return None;
            }
            assert_eq!(out.len(), 3 + usize::from(out[2]), "Macronix requests are not padded");
            &out[3..]
        } else {
            assert_eq!(out.len(), 64);
            assert_eq!(out[..2], [0x02, 0x80]);
            let mut check = out.to_vec();
            check[3] = 0;
            check[4] = 0;
            assert_eq!(crc16_xmodem(&check), u16::from(out[3]) | (u16::from(out[4]) << 8));
            assert!(out[5 + usize::from(out[2])..].iter().all(|b| *b == 0));
            &out[5..5 + usize::from(out[2])]
        };
        assert_eq!(race[..2], [0x50, 0x41]);
        assert!((1..=127).contains(&race[3]));
        Some((race[2], race[3], race[4..].to_vec()))
    }

    impl Dongle {
        fn answer(&mut self, out: &[u8]) -> Option<Vec<u8>> {
            let pid = self.product_id;
            if out == [0x01, 0x40] {
                assert_eq!(pid, MACRONIX, "only the Macronix bridge has an app mode");
                return self.headset.app_mode.map(|a| vec![0x01, 0x40, a[0], a[1]]);
            }
            let (group, seq, body) = decode(pid, out)?;
            let reply = match (group, body.as_slice()) {
                (0x0e, [0x02, 0xe1, 0x01]) => frame(0x0e, &[0x0e, 0x80 | seq, self.headset.remote?]),
                (0x0e, [0x02, 0xe1, 0x00]) => frame(0x0e, &[0x0e, 0x80 | seq, 0x00]),
                (0x08, [0x03, PERCENT, 0x00, 0x00]) => frame(0x08, &[PERCENT, 0x01, 0x01, self.headset.percent?]),
                (0x08, [0x03, CABLE, 0x00, 0x00]) => frame(0x08, &[CABLE, 0x01, 0x01, self.headset.cable?]),
                (0x06, [0x01, 0x00, 0x31]) => {
                    let mv = self.headset.millivolts.pop_front()?;
                    frame(0x06, &[0x06, 0x80 | seq, 0x00, mv as u8, (mv >> 8) as u8])
                }
                _ => panic!("unexpected request {group:02x} {body:02x?}"),
            };
            // a link event and a pushed level (op 02) in front: neither is the answer
            let event = frame(0x08, &[0x20, 0x02, 0x01, 0x01]);
            let pushed = frame(0x08, &[PERCENT, 0x02, 0x01, 0x30]);
            Some(report(pid, &[event, pushed, reply]))
        }

        /// The RACE requests written, as (group, body), app-mode requests as (0x40, []).
        fn requests(&self) -> Vec<(u8, Vec<u8>)> {
            self.written
                .iter()
                .map(|out| {
                    if out[..] == [0x01, 0x40] {
                        (0x40, vec![])
                    } else {
                        decode(self.product_id, out).map(|(g, _, b)| (g, b)).unwrap()
                    }
                })
                .collect()
        }
    }

    impl Io for Dongle {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }

        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            let stale: Vec<Vec<u8>> = self.inbox.drain(..).collect();
            let written = self.written.len();
            self.drained.extend(stale.iter().map(|r| (written, r.clone())));
            Ok(stale)
        }

        fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.written.push(bytes.to_vec());
            if self.written.len() > self.writes_ok {
                return Err(ERR_WRITE.into());
            }
            if let Some(reply) = self.answer(bytes) {
                self.inbox.push_back(reply);
            }
            Ok(bytes.len())
        }

        fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            assert!((1..=800).contains(&timeout_ms), "{timeout_ms}");
            Ok(self.inbox.pop_front().unwrap_or_default())
        }

        fn sleep(&mut self, ms: u64) {
            self.sleeps.push(ms);
        }
    }

    fn remote() -> (u8, Vec<u8>) {
        (0x0e, vec![0x02, 0xe1, 0x01])
    }
    fn local() -> (u8, Vec<u8>) {
        (0x0e, vec![0x02, 0xe1, 0x00])
    }
    fn get(cmd: u8) -> (u8, Vec<u8>) {
        (0x08, vec![0x03, cmd, 0x00, 0x00])
    }
    fn battery() -> (u8, Vec<u8>) {
        (0x06, vec![0x01, 0x00, 0x31])
    }

    #[test]
    fn ys_tech_reads_the_headsets_own_percentage_and_cable_flag() {
        let mut io = dongle(YSTECH, Headset { remote: Some(0), percent: Some(38), cable: Some(1), ..Headset::default() });
        // a stale answer from an earlier read is dropped before anything is sent
        let stale = report(YSTECH, &[frame(0x08, &[PERCENT, 0x01, 0x01, 90])]);
        io.inbox.push_back(stale.clone());
        assert_eq!(read_battery_with(&mut io, &dongle_device(YSTECH)), Ok(Reading::new(38, true)));
        assert_eq!(io.drained, [(0, stale)]);
        assert_eq!(io.requests(), [remote(), get(PERCENT), get(CABLE), local()]);
        assert!(io.sleeps.is_empty());
    }

    #[test]
    fn macronix_enters_app_mode_first() {
        let headset =
            Headset { app_mode: Some([0x01, 0x01]), remote: Some(0), percent: Some(0), cable: Some(0), ..Headset::default() };
        let mut io = dongle(MACRONIX, headset);
        // 0 % stays 0 % (the poller tells an empty battery from a sleeping headset); a cable flag of 0 is
        // not charging
        assert_eq!(read_battery_with(&mut io, &dongle_device(MACRONIX)), Ok(Reading::new(0, false)));
        assert_eq!(io.requests(), [(0x40, vec![]), remote(), get(PERCENT), get(CABLE), local()]);
    }

    #[test]
    fn macronix_without_app_mode_is_not_answering_and_nothing_more_is_sent() {
        for app_mode in [Some([0x01, 0x00]), Some([0x00, 0x01]), None] {
            let mut io = dongle(MACRONIX, Headset { app_mode, remote: Some(0), percent: Some(50), ..Headset::default() });
            assert_eq!(read_battery_with(&mut io, &dongle_device(MACRONIX)), Err("headset is not answering".into()));
            assert_eq!(io.requests(), [(0x40, vec![])]);
        }
    }

    #[test]
    fn no_remote_mode_is_not_answering_and_local_mode_is_still_sent() {
        let mut io = dongle(YSTECH, Headset::default());
        assert_eq!(read_battery_with(&mut io, &dongle_device(YSTECH)), Err("headset is not answering".into()));
        assert_eq!(io.requests(), [remote(), remote(), remote(), local()]);
        // the same request each time, sequence number included
        assert_eq!(io.written[0], io.written[1]);
        assert_eq!(io.written[1], io.written[2]);
    }

    #[test]
    fn remote_mode_refused_means_the_headset_is_off() {
        let mut io = dongle(YSTECH, Headset { remote: Some(0x01), percent: Some(50), ..Headset::default() });
        assert_eq!(read_battery_with(&mut io, &dongle_device(YSTECH)), Err("headset is off".into()));
        assert_eq!(io.requests(), [remote(), local()]);
    }

    #[test]
    fn no_cable_answer_is_not_charging() {
        let mut io = dongle(YSTECH, Headset { remote: Some(0), percent: Some(100), ..Headset::default() });
        assert_eq!(read_battery_with(&mut io, &dongle_device(YSTECH)), Ok(Reading::new(100, false)));
        assert_eq!(io.requests(), [remote(), get(PERCENT), get(CABLE), get(CABLE), get(CABLE), local()]);
    }

    #[test]
    fn the_voltage_when_the_percentage_gets_no_answer() {
        let millivolts = VecDeque::from([3822, 3825, 3820, 3824, 3821]);
        let mut io = dongle(MACRONIX, Headset { app_mode: Some([1, 1]), remote: Some(0), millivolts, ..Headset::default() });
        assert_eq!(read_battery_with(&mut io, &dongle_device(MACRONIX)), Ok(Reading::new(37, false).with_voltage(3820)));
        let mut expected = vec![(0x40, vec![]), remote(), get(PERCENT), get(PERCENT), get(PERCENT)];
        expected.extend([battery(), battery(), battery(), battery(), battery(), local()]);
        assert_eq!(io.requests(), expected);
        assert_eq!(io.sleeps, [300, 300, 300, 300]);
    }

    #[test]
    fn a_percentage_over_100_is_not_a_level() {
        let millivolts = VecDeque::from([3900, 3940]); // spread by 40 mV: charging
        let headset = Headset { remote: Some(0), percent: Some(0xff), cable: Some(1), millivolts, ..Headset::default() };
        let mut io = dongle(YSTECH, headset);
        assert_eq!(read_battery_with(&mut io, &dongle_device(YSTECH)), Ok(Reading::new(57, true).with_voltage(3900)));
        // samples 3-5 get no answer and are sent 3 times each
        let batteries = io.requests().iter().filter(|r| **r == battery()).count();
        assert_eq!(batteries, 2 + 3 * 3);
        assert!(!io.requests().contains(&get(CABLE)));
    }

    #[test]
    fn no_level_and_no_voltage_means_the_headset_is_off() {
        let mut io = dongle(YSTECH, Headset { remote: Some(0), ..Headset::default() });
        assert_eq!(read_battery_with(&mut io, &dongle_device(YSTECH)), Err("headset is off".into()));
        assert_eq!(io.requests().len(), 1 + 3 + 5 * 3 + 1);
        assert_eq!(io.requests().last(), Some(&local()));
    }

    #[test]
    fn a_failed_write_is_the_error_and_local_mode_is_not_tried_again() {
        let mut io = dongle(YSTECH, Headset { remote: Some(0), percent: Some(50), cable: Some(0), ..Headset::default() });
        io.writes_ok = 1;
        assert_eq!(read_battery_with(&mut io, &dongle_device(YSTECH)), Err(ERR_WRITE.into()));
        assert_eq!(io.requests(), [remote(), get(PERCENT)]);
    }

    #[test]
    fn no_vendor_collection_is_no_command_channel() {
        let d = test_device(RAZER, YSTECH, "", &[(0x0c, 1)]);
        let mut io = dongle(YSTECH, Headset::default());
        assert_eq!(read_battery_with(&mut io, &d), Err("no command channel".into()));
        assert!(io.written.is_empty());
    }
}
