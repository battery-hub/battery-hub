//! BenQ ZOWIE DW mice (EC-DW, FK-DW, S-DW, U2-DW, ZA-DW ...) on their 4K receiver 04a5:800a
//! (issue #339), and the EC-DW on its cable (04a5:800d), as zowie-battery-tray (IgnacioBarb, MIT)
//! reads them; that project took the frames from ZOWIE's own "FW update tool for ZOWIE DW mouse".
//! Ported from src/main/hid/drivers/zowie.js.
//!
//! ```text
//! command: output report 0x08, 16 bytes, on the 0xFF03 collection: 08 B4 15 00 ...  (read-only)
//! reply:   input report 0x09, 16 bytes, on the 0xFF04 collection: 09 HH LL 00 C8 ...
//!          HHLL = battery voltage in hundredths of a volt; 0 = no mouse on the receiver.
//! ```
//!
//! The mouse gives only its voltage. The level comes from that project's curve, whose three middle
//! points are the mouse's own LED thresholds. On the receiver, 4.25 V or more means it is charging.
//! Not confirmed on hardware.

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::exchange::js_round;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x04a5;
/// 8008: the standard receiver of the U2 (two projects; upgrade-electron a0ac74d).
const RECEIVERS: [u16; 2] = [0x800a, 0x8008];
pub const CABLE: u16 = 0x800d;
const LENGTH: usize = 16;
const CHARGING_MV: u32 = 4250;
const CURVE: [(u32, f64); 6] = [(3500, 0.0), (3680, 10.0), (3760, 25.0), (3890, 50.0), (4000, 75.0), (4200, 100.0)];
const TIMEOUT_MS: u64 = 1500;

/// 08 B4 15, zero-filled to 16 bytes.
pub fn request() -> [u8; LENGTH] {
    let mut r = [0u8; LENGTH];
    r[..3].copy_from_slice(&[0x08, 0xb4, 0x15]);
    r
}

fn command_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff03)
}

fn reply_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff04)
}

/// zowie.js `percentOf`: the curve, straight between its points, rounded the JS way.
pub fn percent_of(mv: u32) -> u8 {
    if mv <= CURVE[0].0 {
        return 0;
    }
    for i in 1..CURVE.len() {
        let (v1, p1) = CURVE[i];
        if mv <= v1 {
            let (v0, p0) = CURVE[i - 1];
            return js_round(p0 + (p1 - p0) * f64::from(mv - v0) / f64::from(v1 - v0)) as u8;
        }
    }
    100
}

/// zowie.js `millivoltsOf`: the battery reply as millivolts, or `None` for any other frame (the
/// E6 frame included).
pub fn millivolts_of(f: &[u8]) -> Option<u32> {
    if f.len() < 5 || f[0] != 0x09 || f[1] == 0xe6 || f[4] != 0xc8 {
        return None;
    }
    Some((u32::from(f[1]) * 256 + u32::from(f[2])) * 10)
}

fn reading_of(mv: u32, on_cable: bool) -> Res<Reading> {
    if mv == 0 {
        return Err("mouse is off".into());
    }
    Ok(Reading::new(percent_of(mv), on_cable || mv >= CHARGING_MV))
}

/// What a read needs from the HID session (a fake in the tests).
trait Io {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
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
}

/// The request on 0xFF03, then the 0xFF04 frames until the battery reply; silence (an empty
/// read) or the deadline is "mouse is not answering".
fn read_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let (Some(command), Some(reply)) = (command_channel(d), reply_channel(d)) else {
        return Err("no command channel".into());
    };
    let (command, reply) = (command.path.as_c_str(), reply.path.as_c_str());
    io.acquire(command)?;
    io.acquire(reply)?;
    io.read_queued(reply)?; // drop anything left from before
    io.write(command, &request())?;
    let deadline = Instant::now() + Duration::from_millis(TIMEOUT_MS);
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now()).as_millis().max(1) as i32;
        let frame = io.read(reply, left)?;
        if frame.is_empty() {
            break;
        }
        if let Some(mv) = millivolts_of(&frame) {
            return reading_of(mv, d.product_id == CABLE);
        }
    }
    Err("mouse is not answering".into())
}

pub struct Zowie;

impl Driver for Zowie {
    fn id(&self) -> &'static str {
        "zowie"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && (RECEIVERS.contains(&d.product_id) || d.product_id == CABLE) && command_channel(d).is_some() && reply_channel(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_with(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::ffi::CString;

    use super::*;
    use crate::device::test_device;

    /// test/check-1203 `withZowie`: `frames` are what the reply collection gives after the request.
    #[derive(Default)]
    struct Fake {
        frames: VecDeque<Vec<u8>>,
        written: Vec<(String, Vec<u8>)>,
    }

    impl Io for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(Vec::new())
        }
        fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.written.push((path.to_string_lossy().into_owned(), bytes.to_vec()));
            Ok(bytes.len())
        }
        fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            Ok(self.frames.pop_front().unwrap_or_default())
        }
    }

    fn fake(frames: &[Vec<u8>]) -> Fake {
        Fake { frames: frames.iter().cloned().collect(), ..Fake::default() }
    }

    fn receiver(product_id: u16) -> LogicalDevice {
        let ch = |path: &str, page: u16, usage: u16| Channel { path: CString::new(path).unwrap(), usage_page: page, usage, interface: -1 };
        LogicalDevice { channels: vec![ch("cmd", 0xff03, 1), ch("rep", 0xff04, 1), ch("m", 1, 2)], ..test_device(VENDOR, product_id, "", &[]) }
    }

    fn reply(hi: u8, lo: u8) -> Vec<u8> {
        let mut f = vec![0x09, hi, lo, 0x00, 0xc8];
        f.resize(16, 0);
        f
    }

    // test/check-1203 'ZOWIE DW receiver 04a5:800a (#339): 08 B4 15 on FF03, voltage reply on FF04'
    #[test]
    fn receiver_is_asked_on_ff03_and_answers_on_ff04() {
        assert_eq!(crate::drivers::detect(&receiver(RECEIVERS[0])).map(|d| d.id()), Some("zowie"));
        assert_ne!(crate::drivers::detect(&receiver(0x8005)).map(|d| d.id()), Some("zowie"), "the EC-CW receiver speaks something else");
        // 0x0186 = 390 -> 3.90 V, just over the 50 % LED threshold
        let mut io = fake(&[vec![0x01, 0x02], reply(0x01, 0x86)]);
        assert_eq!(read_with(&mut io, &receiver(RECEIVERS[0])), Ok(Reading::new(52, false)));
        assert_eq!(io.written[0].0, "cmd");
        assert_eq!(io.written[0].1.len(), 16);
        assert_eq!(io.written[0].1[..3], [0x08, 0xb4, 0x15]);
    }

    // test/check-1203 'ZOWIE: 0 V is "mouse is off", 4.25 V or more is charging, no reply is "not
    // answering", cable charges'
    #[test]
    fn off_charging_silence_and_cable() {
        assert_eq!(read_with(&mut fake(&[reply(0, 0)]), &receiver(RECEIVERS[0])), Err("mouse is off".into()));
        // 4.39 V on the dock
        assert_eq!(read_with(&mut fake(&[reply(0x01, 0xb7)]), &receiver(RECEIVERS[0])), Ok(Reading::new(100, true)));
        assert_eq!(read_with(&mut fake(&[]), &receiver(RECEIVERS[0])), Err("mouse is not answering".into()));
        // 3.82 V on the EC-DW's cable
        assert_eq!(read_with(&mut fake(&[reply(0x01, 0x7e)]), &receiver(CABLE)), Ok(Reading::new(37, true)));
        assert_eq!(millivolts_of(&[0x09, 0xe6, 0x00, 0x00, 0xc8]), None, "the E6 frame is not a battery reply");
        assert_eq!(percent_of(3400), 0);
        assert_eq!(percent_of(3760), 25);
        assert_eq!(percent_of(4300), 100);
    }

    // test/check-1203 'ZOWIE cable and receiver are one mouse'
    #[test]
    fn cable_and_receiver_are_one_mouse() {
        let rx = crate::cable::family_of(VENDOR, RECEIVERS[0], "", Some("zowie")).unwrap();
        let wire = crate::cable::family_of(VENDOR, CABLE, "", Some("zowie")).unwrap();
        assert_eq!(rx.key, wire.key);
        assert_eq!(wire.cable, Some(true));
        assert_eq!(rx.cable, Some(false));
    }
}
