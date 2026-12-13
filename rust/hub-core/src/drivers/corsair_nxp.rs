//! CORSAIR K63 Wireless on its USB receiver (1b1c:1b50, issue #387): Corsair's older (NXP)
//! protocol, as ckb-next reads it (nxp_proto.h CMD_GET 0x0e, FIELD_BATTERY 0x50; device.c
//! nxp_get_battery_info). Ported from src/main/hid/drivers/corsair-nxp.js.
//!
//! ```text
//! request  0e 50                          report 0x0e, "get field: battery"
//! answer   0e 50 00 00 <level> <status>   level 0-4 (ckb-next: 0, 15, 30, 50, 100 %),
//!                                         status 1 on battery, 2 charging, 3 charged
//! ```
//!
//! The owner's scan (iCUE showing "High") caught 0e 50 00 00 04 01 on the receiver's ffc2:0003
//! collection, which is level 4 (High) on battery. iCUE itself shows only High, Medium and Low for
//! this keyboard, so the level is coarse. Answers to iCUE's own asking arrive here too, so what came
//! since the last poll is read first; then the receiver is asked on each ffc2 collection Windows
//! takes the write on. Not confirmed on hardware yet.

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x1b1c;
const PRODUCTS: [u16; 1] = [0x1b50];
const GET: u8 = 0x0e;
const BATTERY: u8 = 0x50;
const LEVELS: [u8; 5] = [0, 15, 30, 50, 100];
const ANSWER_WAIT_MS: u64 = 2000; // ckb-next waits 2 s
const READ_SLICE_MS: i32 = 100;

fn listen_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xffc2 && c.usage == 0x03)
}

/// ffc2:0004 first, then ffc2:0003.
fn ask_channels(d: &LogicalDevice) -> Vec<&Channel> {
    [0x04, 0x03].iter().filter_map(|&usage| d.channels.iter().find(|c| c.usage_page == 0xffc2 && c.usage == usage)).collect()
}

/// corsair-nxp.js `parseBattery`: 0e 50 .. .. <level 1-4> <status 1-3>, else `None`.
pub fn parse_battery(f: &[u8]) -> Option<Reading> {
    if f.len() < 6 || f[0] != GET || f[1] != BATTERY {
        return None;
    }
    let (level, status) = (f[4], f[5]);
    if !(1..=4).contains(&level) || !(1..=3).contains(&status) {
        return None;
    }
    Some(Reading::new(LEVELS[usize::from(level)], status == 2))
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

fn read_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let channel = listen_channel(d).ok_or_else(|| "no command channel".to_string())?;
    let listen = channel.path.as_c_str();
    io.acquire(listen)?;
    // the latest answer that came since the last poll (iCUE's asking too)
    if let Some(heard) = io.read_queued(listen)?.iter().filter_map(|f| parse_battery(f)).last() {
        return Ok(heard);
    }
    // These collections have no report ids, so Windows takes the first byte as report id 0 and drops
    // it: ckb-next sends the bare 64-byte frame 0e 50 00.., so it goes out as 00 0e 50 .. (65 bytes;
    // issue #387, where 0e 50 alone was never answered and only iCUE's answers were heard). The old
    // 2-byte write is the second try. Each is asked on the first collection Windows takes the write
    // on (hidapi pads it). (upgrade-electron 5b32f6e)
    let mut long = vec![0u8; 65];
    long[1..3].copy_from_slice(&[GET, BATTERY]);
    let mut last_error: Option<String> = None;
    for request in [long, vec![GET, BATTERY]] {
        let mut written = false;
        for target in ask_channels(d) {
            let path = target.path.as_c_str();
            let sent = if path == listen { Ok(()) } else { io.acquire(path) }.and_then(|()| io.write(path, &request));
            match sent {
                Ok(_) => {
                    written = true;
                    break;
                }
                Err(e) => last_error = Some(e),
            }
        }
        if !written {
            continue;
        }
        let deadline = Instant::now() + Duration::from_millis(ANSWER_WAIT_MS);
        while Instant::now() < deadline {
            if let Some(reading) = parse_battery(&io.read(listen, READ_SLICE_MS)?) {
                return Ok(reading);
            }
        }
        last_error = None;
    }
    Err(last_error.unwrap_or_else(|| "keyboard is not answering".into()))
}

pub struct CorsairNxp;

impl Driver for CorsairNxp {
    fn id(&self) -> &'static str {
        "corsair-nxp"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && PRODUCTS.contains(&d.product_id) && listen_channel(d).is_some()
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

    fn frame(bytes: &[u8]) -> Vec<u8> {
        let mut f = bytes.to_vec();
        f.resize(64, 0);
        f
    }

    /// The owner's receiver (issue #387); paths "<page>:<usage>".
    fn receiver() -> LogicalDevice {
        let ch = |page: u16, usage: u16| Channel { path: CString::new(format!("{page:x}:{usage:x}")).unwrap(), usage_page: page, usage, interface: -1 };
        LogicalDevice {
            channels: vec![ch(0x0c, 1), ch(1, 6), ch(0xffc0, 2), ch(0xffc2, 4), ch(0xffc2, 3), ch(1, 0x80)],
            ..test_device(VENDOR, 0x1b50, "", &[])
        }
    }

    // test/corsair-k63-wireless 'K63 Wireless: the receiver goes to the Corsair NXP reader'
    #[test]
    fn the_receiver_goes_to_the_corsair_nxp_reader() {
        assert_eq!(crate::drivers::detect(&receiver()).map(|d| d.id()), Some("corsair-nxp"));
    }

    // test/corsair-k63-wireless 'the scan frame (iCUE "High") is 100 % on battery; the other steps follow ckb-next'
    #[test]
    fn the_levels_follow_ckb_next() {
        assert_eq!(parse_battery(&frame(&[0x0e, 0x50, 0x00, 0x00, 0x04, 0x01])), Some(Reading::new(100, false)));
        assert_eq!(parse_battery(&frame(&[0x0e, 0x50, 0x00, 0x00, 0x03, 0x01])), Some(Reading::new(50, false)));
        assert_eq!(parse_battery(&frame(&[0x0e, 0x50, 0x00, 0x00, 0x01, 0x02])), Some(Reading::new(15, true)));
        assert_eq!(parse_battery(&frame(&[0x0e, 0x50, 0x00, 0x00, 0x04, 0x03])), Some(Reading::new(100, false)));
    }

    // test/corsair-k63-wireless 'other frames and out-of-range values give nothing'
    #[test]
    fn other_frames_and_out_of_range_values_give_nothing() {
        assert_eq!(parse_battery(&frame(&[0x0e, 0x51, 0x00, 0x00, 0x02, 0x00])), None);
        assert_eq!(parse_battery(&frame(&[0x03, 0x00, 0x00, 0x00, 0x08])), None);
        assert_eq!(parse_battery(&frame(&[0x0e, 0x50, 0x00, 0x00, 0x00, 0x01])), None);
        assert_eq!(parse_battery(&frame(&[0x0e, 0x50, 0x00, 0x00, 0x05, 0x01])), None);
        assert_eq!(parse_battery(&frame(&[0x0e, 0x50, 0x00, 0x00, 0x04, 0x00])), None);
    }

    #[derive(Default)]
    struct Fake {
        queued: Vec<Vec<u8>>,
        refuse: Vec<&'static str>,
        reads: VecDeque<Vec<u8>>,
        written: Vec<String>,
        sizes: Vec<usize>,
    }

    impl Io for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(std::mem::take(&mut self.queued))
        }
        fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
            let path = path.to_string_lossy().into_owned();
            self.written.push(path.clone());
            self.sizes.push(bytes.len());
            if self.refuse.contains(&path.as_str()) {
                return Err("Cannot write to hid device".into());
            }
            Ok(bytes.len())
        }
        fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            Ok(self.reads.pop_front().unwrap_or_default())
        }
    }

    #[test]
    fn an_answer_already_queued_is_taken_without_asking() {
        let mut io = Fake { queued: vec![frame(&[0x0e, 0x50, 0, 0, 0x02, 0x01]), frame(&[0x0e, 0x50, 0, 0, 0x03, 0x02]), frame(&[0x01])], ..Fake::default() };
        assert_eq!(read_with(&mut io, &receiver()), Ok(Reading::new(50, true)), "the latest valid frame");
        assert!(io.written.is_empty());
    }

    #[test]
    fn asks_on_ffc2_0004_then_0003_and_reads_the_answer() {
        let mut io = Fake { refuse: vec!["ffc2:4"], reads: VecDeque::from([frame(&[0x05]), frame(&[0x0e, 0x50, 0, 0, 0x04, 0x01])]), ..Fake::default() };
        assert_eq!(read_with(&mut io, &receiver()), Ok(Reading::new(100, false)));
        assert_eq!(io.written, ["ffc2:4", "ffc2:3"]);
        assert_eq!(io.sizes, [65, 65], "00 0e 50 and 62 zeros first, as ckb-next's frame (#387)");
    }

    #[test]
    fn every_write_refused_is_the_last_error_and_silence_is_not_answering() {
        let mut io = Fake { refuse: vec!["ffc2:4", "ffc2:3"], ..Fake::default() };
        assert_eq!(read_with(&mut io, &receiver()), Err("Cannot write to hid device".into()));
        assert_eq!(io.sizes, [65, 65, 2, 2], "both forms tried on both collections");
        // silence: the 65-byte form, then the old 2-byte one, 2 s each
        let mut io = Fake::default();
        assert_eq!(read_with(&mut io, &receiver()), Err("keyboard is not answering".into()));
        assert_eq!(io.written, ["ffc2:4", "ffc2:4"]);
        assert_eq!(io.sizes, [65, 2]);
    }
}
