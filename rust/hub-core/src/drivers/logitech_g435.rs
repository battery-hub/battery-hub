//! Logitech G435 headset on its newer dongle 046d:0adf (issue #204); port of
//! src/main/hid/drivers/logitech-g435.js (upgrade-electron 4304fbe). The dongle passes Airoha "RACE"
//! commands to the headset: 64-byte unnumbered reports on FF00/0001, `<command> <length> <CRC lo hi>
//! <body>`, the CRC-16/XMODEM over the whole report with its own bytes zero. From TaskbarVitals
//! (logitech_g435_0adf.cpp, tested on hardware with sound playing) and ferloom (logitech_g435.rs),
//! which send the same bytes:
//!
//! ```text
//! 84 [01], 85 [01]       open a session
//! 80 [50 41 06 01 0D ..] start, then 80 [50 41 0E <seq> 01 E0] / [.. 02 E1 01] / [.. 01 E0]: route
//!                        commands to the headset (nothing of this is kept)
//! 80 [50 41 06 <seq> 01 00 31]  the cell's voltage: the answer holds 00 07 00 06 <seq> 00 <mV lo hi>
//! 85 [02]                always closes the session
//! ```
//!
//! There is no charging flag, and the level is an estimate from the voltage. No answer means the
//! headset is off or asleep; it is then left alone for 15 minutes, as ferloom does, so asking doesn't
//! keep it awake (#399). The older dongle 046d:0acb needs its bootloader for this and cuts the sound:
//! it isn't read. Not confirmed on hardware here.

use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::barracuda_x::{crc16_xmodem, Io};
use super::exchange::from_voltage;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const REPORT_SIZE: usize = 64;
/// How long a silent headset is left alone.
const QUIET: Duration = Duration::from_secs(15 * 60);
const REPLY_MS: u64 = 800;
const CURVE: [(f64, f64); 16] = [
    (4200.0, 100.0),
    (4150.0, 95.0),
    (4100.0, 90.0),
    (4050.0, 85.0),
    (4000.0, 80.0),
    (3950.0, 75.0),
    (3900.0, 70.0),
    (3850.0, 62.0),
    (3800.0, 55.0),
    (3750.0, 45.0),
    (3700.0, 35.0),
    (3650.0, 25.0),
    (3600.0, 15.0),
    (3550.0, 10.0),
    (3500.0, 5.0),
    (3400.0, 0.0),
];
const START: [u8; 19] =
    [0x50, 0x41, 0x06, 0x01, 0x0d, 0x00, 0x25, 0x34, 0x12, 0x5a, 0x5a, 0x01, 0x00, 0x00, 0x00, 0xf0, 0x00, 0x00, 0x00];

pub struct LogitechG435;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01)
}

/// The 64-byte report, without the report id.
pub fn build_frame(command: u8, body: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; REPORT_SIZE];
    frame[0] = command;
    frame[1] = body.len() as u8;
    frame[4..4 + body.len()].copy_from_slice(body);
    let crc = crc16_xmodem(&frame);
    frame[2] = (crc & 0xff) as u8;
    frame[3] = (crc >> 8) as u8;
    frame
}

/// The millivolts answering question `seq`, wherever they are in the report.
pub fn parse_voltage(frame: &[u8], seq: u8) -> Option<u32> {
    frame
        .windows(8)
        .filter(|w| w[..6] == [0x00, 0x07, 0x00, 0x06, seq, 0x00])
        .map(|w| u32::from(w[6]) | (u32::from(w[7]) << 8))
        .find(|mv| (2500..=4500).contains(mv))
}

/// JS module-level `sequence`: 2-127 and round again.
static SEQUENCE: Mutex<u8> = Mutex::new(2);

fn next_sequence() -> u8 {
    let mut sequence = SEQUENCE.lock().unwrap_or_else(PoisonError::into_inner);
    let seq = *sequence;
    *sequence = if seq >= 0x7f { 2 } else { seq + 1 };
    seq
}

/// Logical id -> when the headset may be asked again.
static QUIET_UNTIL: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Mutex::default);

/// One command; the leading 0 is the report id Windows wants for an unnumbered report.
fn send(io: &mut impl Io, path: &CStr, command: u8, body: &[u8], wait_ms: u64) -> Res<()> {
    io.write(path, &[&[0x00], &build_frame(command, body)[..]].concat())?;
    if wait_ms > 0 {
        io.sleep(wait_ms);
    }
    Ok(())
}

/// The JS `try` block: the session, then the voltage; `Ok(None)` when no answer came.
fn ask(io: &mut impl Io, path: &CStr) -> Res<Option<u32>> {
    send(io, path, 0x84, &[0x01], 50)?;
    send(io, path, 0x85, &[0x01], 50)?;
    send(io, path, 0x80, &START, 450)?;
    send(io, path, 0x80, &[0x50, 0x41, 0x0e, next_sequence(), 0x01, 0xe0], 120)?;
    send(io, path, 0x80, &[0x50, 0x41, 0x0e, next_sequence(), 0x02, 0xe1, 0x01], 120)?;
    send(io, path, 0x80, &[0x50, 0x41, 0x0e, next_sequence(), 0x01, 0xe0], 120)?;
    io.read_queued(path)?;
    let seq = next_sequence();
    send(io, path, 0x80, &[0x50, 0x41, 0x06, seq, 0x01, 0x00, 0x31], 0)?;
    let deadline = Instant::now() + Duration::from_millis(REPLY_MS);
    while Instant::now() < deadline {
        if let Some(mv) = parse_voltage(&io.read(path, 100)?, seq) {
            return Ok(Some(mv));
        }
    }
    Ok(None)
}

pub(super) fn read_battery_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    let path = channel.path.as_c_str();
    let quiet = || QUIET_UNTIL.lock().unwrap_or_else(PoisonError::into_inner);
    if quiet().get(&d.id).is_some_and(|until| Instant::now() < *until) {
        return Err("headset is off".into());
    }
    io.acquire(path)?;
    let heard = ask(io, path);
    // The session is closed whatever happened, its own failure ignored. Except after a failed HID call: the
    // JS session closed that handle, so this write failed at once there, whereas `Hid` would open a new one.
    if heard.is_ok() {
        let _ = send(io, path, 0x85, &[0x02], 0);
    }
    let Some(mv) = heard? else {
        quiet().insert(d.id.clone(), Instant::now() + QUIET);
        return Err("headset is off".into());
    };
    quiet().remove(&d.id);
    Ok(Reading::level(from_voltage(f64::from(mv), &CURVE)).with_voltage(mv))
}

impl Driver for LogitechG435 {
    fn id(&self) -> &'static str {
        "logitech-g435"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == 0x046d && d.product_id == 0x0adf && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_battery_with(hid, d)
    }

    fn slow(&self) -> bool {
        true
    }
}
