//! Glorious Model O 2 Wireless (093a:822d, issue #502), Model D 2 Wireless (824d) and Model O 2
//! Mini Wireless (826d) on their receivers, and the three on their cables (822a / 824a / 826a), as
//! Glorious CORE 2.1.24 reads them (MouseV2DeviceHandler, read 2026-12-14): it only listens on the
//! FF00:FF00 collection and never asks. The mouse sends input report 6, FB, <level>, <charging,
//! non-zero> on its own; lccpianoman/glor measured one about every 65 s on a real 822d. Nothing is
//! written. The session keeps the collection open between reads, so the newest report that came in
//! since the last read is the reading. Not confirmed on hardware yet. Ported from
//! src/main/hid/drivers/glorious-v2.js (upgrade-electron 89951c0).

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x093a;
const PRODUCTS: [u16; 6] = [0x822d, 0x824d, 0x826d, 0x822a, 0x824a, 0x826a];
const LISTEN_MS: u64 = 1500;
const READ_MS: i32 = 100;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0xff00)
}

/// glorious-v2.js `parsePush`: 06 FB <level> <charging>, or `None` for any other frame.
pub fn parse_push(f: &[u8]) -> Option<Reading> {
    if f.len() < 4 || f[0] != 0x06 || f[1] != 0xfb || f[2] > 100 {
        return None;
    }
    Some(Reading::new(f[2], f[3] != 0))
}

/// What a read needs from the HID session (a fake in the tests). No write: this driver never asks.
trait Io {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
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
}

/// The newest queued 06 FB report, else whatever comes within `LISTEN_MS`.
fn read_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no battery channel".to_string())?;
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    if let Some(reading) = io.read_queued(path)?.iter().filter_map(|f| parse_push(f)).next_back() {
        return Ok(reading);
    }
    let deadline = Instant::now() + Duration::from_millis(LISTEN_MS);
    while Instant::now() < deadline {
        if let Some(reading) = parse_push(&io.read(path, READ_MS)?) {
            return Ok(reading);
        }
    }
    // About once a minute: until the mouse sends one, the card waits instead of failing.
    Err("waiting for the mouse to send its level".into())
}

pub struct GloriousV2;

impl Driver for GloriousV2 {
    fn id(&self) -> &'static str {
        "glorious-v2"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && PRODUCTS.contains(&d.product_id) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_with(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;

    #[derive(Default)]
    struct Fake {
        queued: Vec<Vec<u8>>,
        frames: VecDeque<Vec<u8>>,
        reads: usize,
    }

    impl Io for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(std::mem::take(&mut self.queued))
        }
        fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            self.reads += 1;
            match self.frames.pop_front() {
                Some(f) => Ok(f),
                None => {
                    std::thread::sleep(Duration::from_millis(timeout_ms as u64));
                    Ok(Vec::new())
                }
            }
        }
    }

    fn model_o_2(product_id: u16) -> LogicalDevice {
        test_device(VENDOR, product_id, "Model O 2 Wireless", &[(0x01, 0x02), (0xff00, 0xff00)])
    }

    // test/check-1212.test.js 'Glorious Model O 2 Wireless: listens for 06 FB <level> <charging> on
    // FF00:FF00, as Glorious CORE does (#502)'
    #[test]
    fn model_o_2_wireless_listens_for_06_fb_level_charging_on_ff00_ff00() {
        let d = model_o_2(0x822d);
        assert_eq!(detect(&d).map(|x| x.id()), Some("glorious-v2"));
        assert_ne!(detect(&model_o_2(0xeb01)).map(|x| x.id()), Some("glorious-v2"));
        assert!(!GloriousV2.matches(&test_device(VENDOR, 0x822d, "", &[(0xff00, 0x01)])), "only FF00:FF00");
        for p in PRODUCTS {
            assert_eq!(detect(&model_o_2(p)).map(|x| x.id()), Some("glorious-v2"), "{p:04x}");
            // the receiver 822d is confirmed by its owner (#502, upgrade-electron 632bc89)
            assert_eq!(crate::unconfirmed::IDS.contains(&format!("093a:{p:04x}").as_str()), p != 0x822d, "{p:04x}");
        }
        assert_eq!(parse_push(&[0x06, 0xfb, 90, 0]), Some(Reading::new(90, false)));
        assert_eq!(parse_push(&[0x06, 0xfb, 55, 1]), Some(Reading::new(55, true)));
        assert_eq!(parse_push(&[0x06, 0xf6, 1, 0]), None);
        assert_eq!(parse_push(&[0x06, 0xfb, 101, 0]), None);
        assert_eq!(parse_push(&[0x06, 0xfb, 50]), None, "short");
        // the newest queued level wins; the trait has no write, so nothing can be sent
        let mut io = Fake { queued: vec![vec![0x06, 0xfb, 80, 0], vec![0x06, 0xf9, 0, 0], vec![0x06, 0xfb, 79, 0]], ..Fake::default() };
        assert_eq!(read_with(&mut io, &d), Ok(Reading::new(79, false)));
        assert_eq!(io.reads, 0);
    }

    #[test]
    fn it_listens_when_nothing_is_queued_and_says_it_is_waiting_otherwise() {
        let d = model_o_2(0x824a);
        let mut io = Fake { frames: VecDeque::from([vec![0x06, 0xf9, 0, 0], vec![0x06, 0xfb, 64, 1]]), ..Fake::default() };
        assert_eq!(read_with(&mut io, &d), Ok(Reading::new(64, true)));
        let mut silent = Fake::default();
        assert_eq!(read_with(&mut silent, &d), Err("waiting for the mouse to send its level".into()));
        assert!(silent.reads >= 10);
    }

    #[test]
    fn cable_and_receiver_are_one_mouse() {
        let rx = crate::cable::family_of(VENDOR, 0x822d, "", Some("glorious-v2")).unwrap();
        let wire = crate::cable::family_of(VENDOR, 0x822a, "", Some("glorious-v2")).unwrap();
        assert_eq!(rx.key, wire.key);
    }
}
