//! msi-gm41.js: the MSI GM41 Lightweight Wireless (issue #155), its receiver 0db0:0d4c and the mouse
//! on its cable 0d4b, as MSI's own MSI Center 2.0.76 reads it (UC_Gaming Gear.dll:
//! Class_Mouse_GM41W.ReadInput, MainWindow.GM41WBattery; read 2026-12-10). MSI Center sends nothing
//! for it: the mouse sends A0 <raw lo> <raw hi> <charging> by itself on its interface 1
//! (0xFF10/0x0006 in the owner's scan), and the level is (raw - 1693) / 3.14, kept within 1-100. On
//! the cable MSI Center always shows it charging. Nothing is written to it. Not confirmed on
//! hardware.

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x0db0;
const RECEIVER: u16 = 0x0d4c;
const CABLE: u16 = 0x0d4b;
const TIMEOUT: Duration = Duration::from_millis(4000);
const READ_MS: i32 = 100;
/// MSI Center's own divisor (GM41WBattery), not pi: with pi, raw 2007 would give 99 instead of 100.
#[allow(clippy::approx_constant)]
const MSI_CENTER_DIVISOR: f64 = 3.14;

pub struct MsiGm41;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff10 && c.usage == 0x06)
}

/// JS `parseFrame(f, productId)`: an A0 frame, with or without a report id in front.
pub fn parse_frame(f: &[u8], product_id: u16) -> Option<Reading> {
    let o = if f.first() == Some(&0xa0) {
        0
    } else if f.get(1) == Some(&0xa0) {
        1
    } else {
        return None;
    };
    if f.len() < o + 4 {
        return None;
    }
    let raw = u16::from(f[o + 1]) | (u16::from(f[o + 2]) << 8);
    // JS Math.min(100, Math.max(1, Math.trunc((raw - 1693) / 3.14)))
    let capacity = ((f64::from(raw) - 1693.0) / MSI_CENTER_DIVISOR).trunc().clamp(1.0, 100.0) as u8;
    Some(Reading::new(capacity, product_id == CABLE || f[o + 3] > 0))
}

/// The HID calls the read makes, so tests can stand in for the mouse (and its clock).
trait Io {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
    fn now(&self) -> Instant;
}

impl Io for Hid {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        Hid::acquire(self, path)
    }

    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        Hid::read_queued(self, path)
    }

    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Hid::read(self, path, timeout_ms)
    }

    fn now(&self) -> Instant {
        Instant::now()
    }
}

fn read_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no status channel".to_string())?;
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    // the newest frame that waited in the queue
    if let Some(r) = io.read_queued(path)?.iter().rev().find_map(|f| parse_frame(f, d.product_id)) {
        return Ok(r);
    }
    let deadline = io.now() + TIMEOUT;
    while io.now() < deadline {
        if let Some(r) = parse_frame(&io.read(path, READ_MS)?, d.product_id) {
            return Ok(r);
        }
    }
    // It sends its level while it is used; until it does, the card waits instead of failing.
    Err("waiting for the mouse to send its level".into())
}

impl Driver for MsiGm41 {
    fn id(&self) -> &'static str {
        "msi-gm41"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && (d.product_id == RECEIVER || d.product_id == CABLE) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_with(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;
    use std::collections::VecDeque;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    // test/research-1210.test.js 'HECATE G3 Max (#453), ENDORFY Viro (#401), HUAWEI CD28-S (#319), MSI
    // GM41 (#155)': the GM41 part
    #[test]
    fn msi_center_s_formula_and_the_cable() {
        let receiver = test_device(0x0db0, 0x0d4c, "GM41", &[(0xff10, 0x06)]);
        assert_eq!(crate::drivers::detect(&receiver).map(|x| x.id()), Some("msi-gm41"));
        assert_eq!(parse_frame(&hex("a0 85 07 00"), 0x0d4c), Some(Reading::new(73, false)));
        assert_eq!(parse_frame(&hex("a0 d7 07 01"), 0x0d4c), Some(Reading::new(100, true)));
        assert_eq!(parse_frame(&hex("a0 00 06 00"), 0x0d4b), Some(Reading::new(1, true)));
        assert_eq!(parse_frame(&hex("f5 00 06 00"), 0x0d4c), None);
        // a report id in front; too short; far above the top of the formula
        assert_eq!(parse_frame(&hex("01 a0 85 07 00"), 0x0d4c), Some(Reading::new(73, false)));
        assert_eq!(parse_frame(&hex("a0 85 07"), 0x0d4c), None);
        assert_eq!(parse_frame(&hex("01 a0 85 07"), 0x0d4c), None);
        assert_eq!(parse_frame(&hex("a0 ff ff 00"), 0x0d4c), Some(Reading::new(100, false)));
        assert_eq!(parse_frame(&[], 0x0d4c), None);
        assert_eq!(parse_frame(&[0x01], 0x0d4c), None);
    }

    #[test]
    fn only_its_two_ids_on_their_ff10_collection() {
        assert!(MsiGm41.matches(&test_device(0x0db0, 0x0d4b, "", &[(0xff10, 0x06)])));
        assert!(!MsiGm41.matches(&test_device(0x0db0, 0x0d4c, "", &[(0xff10, 0x05)])));
        assert!(!MsiGm41.matches(&test_device(0x0db0, 0x9e22, "", &[(0xff10, 0x06)])));
        assert!(!MsiGm41.matches(&test_device(0x0db1, 0x0d4c, "", &[(0xff10, 0x06)])));
    }

    /// A mouse that sends `frames` one per read; a read with nothing moves the clock on by its wait.
    struct Mouse {
        queued: Vec<Vec<u8>>,
        frames: VecDeque<Vec<u8>>,
        reads: usize,
        start: Instant,
        elapsed: Duration,
    }

    impl Mouse {
        fn new(queued: Vec<Vec<u8>>, frames: Vec<Vec<u8>>) -> Self {
            Mouse { queued, frames: frames.into(), reads: 0, start: Instant::now(), elapsed: Duration::ZERO }
        }
    }

    impl Io for Mouse {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }

        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(std::mem::take(&mut self.queued))
        }

        fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            assert_eq!(timeout_ms, 100);
            self.reads += 1;
            match self.frames.pop_front() {
                Some(f) => {
                    self.elapsed += Duration::from_millis(1);
                    Ok(f)
                }
                None => {
                    self.elapsed += Duration::from_millis(100);
                    Ok(Vec::new())
                }
            }
        }

        fn now(&self) -> Instant {
            self.start + self.elapsed
        }
    }

    fn mouse_on(product_id: u16) -> LogicalDevice {
        test_device(0x0db0, product_id, "", &[(0xff10, 0x06)])
    }

    #[test]
    fn the_newest_queued_frame_is_taken_without_waiting() {
        let mut io = Mouse::new(vec![hex("a0 85 07 00"), hex("f5 00"), hex("a0 d7 07 01"), hex("00 11")], vec![]);
        assert_eq!(read_with(&mut io, &mouse_on(0x0d4c)), Ok(Reading::new(100, true)));
        assert_eq!(io.reads, 0);
    }

    #[test]
    fn it_listens_for_up_to_4_s_then_waits_for_the_mouse() {
        let mut io = Mouse::new(vec![], vec![hex("f5 00 00 00"), hex("a0 85 07 00")]);
        assert_eq!(read_with(&mut io, &mouse_on(0x0d4b)), Ok(Reading::new(73, true)), "on the cable it is charging");
        let mut silent = Mouse::new(vec![], vec![]);
        assert_eq!(read_with(&mut silent, &mouse_on(0x0d4c)), Err("waiting for the mouse to send its level".into()));
        assert_eq!((silent.reads, silent.elapsed), (40, TIMEOUT));
        assert!(crate::diagnostics::is_expected_failure("waiting for the mouse to send its level", false));
        let mut io = Mouse::new(vec![], vec![]);
        assert_eq!(read_with(&mut io, &test_device(0x0db0, 0x0d4c, "", &[(0xff00, 1)])), Err("no status channel".into()));
    }
}
