//! ATK mouse receivers on the "BitMouse" platform, NearLink and 2.4G (issues #60, #79, #93, #122),
//! ported from src/main/hid/drivers/bitmouse.js. Read from ATK's own web driver
//! (v3-hub.atkgear.com, the BITMOUSE controller), which lists these receivers on collection
//! 0xFF05/0x0001:
//!
//! ```text
//! output report 8, 63 bytes: <sum of bytes 1-62> 72 02 00 <target> <command> 01 00 ...
//!   target 1 = the mouse behind the receiver; command 7 = battery level, 15 = charging state
//! input reply: the command is echoed at byte 5 (counting the report id), the value at byte 7
//! ```
//!
//! ATK's Compx receivers share the vendor id but show 0xFF05 without a usage, and are left to the
//! VXE driver (kysona).

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::exchange::TIMEOUT;
use super::Driver;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

pub struct Bitmouse;

const ATK: u16 = 0x373b;
const PAGE: u16 = 0xff05;
const REPORT_ID: u8 = 0x08;
/// The report's bytes after the report id.
const LENGTH: usize = 63;
const TARGET_MOUSE: u8 = 1;
const CMD_LEVEL: u8 = 7;
const CMD_CHARGING: u8 = 15;
const REPLY_MS: u64 = 800;
const READ_SLICE_MS: i32 = 50;

fn channel_of(d: &LogicalDevice) -> Option<&crate::Channel> {
    d.channels.iter().find(|c| c.usage_page == PAGE && c.usage == 1)
}

/// Output report 8 asking the mouse behind the receiver for `command`: 64 bytes with the report id,
/// the first data byte the sum of the other 62 (low 8 bits).
pub fn request(command: u8) -> Vec<u8> {
    let mut data = [0u8; LENGTH];
    data[1] = 0x72;
    data[2] = 0x02;
    data[4] = TARGET_MOUSE;
    data[5] = command;
    data[6] = 0x01;
    data[0] = data[1..].iter().fold(0u32, |sum, b| sum + u32::from(*b)) as u8;
    let mut out = Vec::with_capacity(LENGTH + 1);
    out.push(REPORT_ID);
    out.extend_from_slice(&data);
    out
}

/// The value from a reply to this command, or `None` for any other frame. ATK's hub (BITMOUSE
/// controller) skips replies whose status byte is 2 ("busy") and FF (error).
pub fn parse_reply(frame: &[u8], command: u8) -> Option<u8> {
    if frame.len() < 8 || frame[5] != command || frame[2] == 0xff || frame[2] == 0x02 {
        return None;
    }
    Some(frame[7])
}

/// The session.js calls a read makes, so the tests can play the receiver.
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

/// Drop stale replies, send the request, and wait up to 800 ms for its echo.
fn ask(io: &mut impl Io, path: &CStr, command: u8) -> Res<u8> {
    io.read_queued(path)?;
    io.write(path, &request(command))?;
    let deadline = Instant::now() + Duration::from_millis(REPLY_MS);
    while Instant::now() < deadline {
        if let Some(value) = parse_reply(&io.read(path, READ_SLICE_MS)?, command) {
            return Ok(value);
        }
    }
    Err(TIMEOUT.into())
}

fn read(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    let level = ask(io, path, CMD_LEVEL).map_err(|e| {
        // The receiver stays quiet without its mouse.
        if e.starts_with("timeout") {
            "mouse is not answering".to_string()
        } else {
            e
        }
    })?;
    if level == 0 || level > 100 {
        return Err("mouse is off".into());
    }
    // Any failure here leaves the charging state unknown (JS `null`).
    let charging = ask(io, path, CMD_CHARGING).ok().map(|v| v == 1);
    Ok(Reading { capacity: level, charging, voltage_mv: None, parts: None, model: None })
}

impl Driver for Bitmouse {
    fn id(&self) -> &'static str {
        "bitmouse"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == ATK && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;
    use crate::drivers::exchange::sleep_ms;
    use crate::hid::ERR_WRITE;

    /// protocols.test.js: a 64-byte reply with the command echoed at [5] and the value at [7].
    fn reply(cmd: u8, value: u8) -> Vec<u8> {
        let mut f = vec![0u8; 64];
        f[0] = 0x09;
        f[5] = cmd;
        f[7] = value;
        f
    }

    #[test]
    fn the_battery_request_is_checksummed_and_only_an_echo_of_it_counts() {
        let req = request(7);
        assert_eq!(req.len(), 64);
        assert_eq!(req[..8], [0x08, 0x7d, 0x72, 0x02, 0x00, 0x01, 0x07, 0x01]);
        assert!(req[8..].iter().all(|b| *b == 0));
        assert_eq!(request(15)[1], 0x85);
        assert_eq!(parse_reply(&reply(7, 64), 7), Some(64));
        assert_eq!(parse_reply(&reply(15, 1), 7), None);
        let mut busy = reply(7, 64);
        busy[2] = 0x02;
        assert_eq!(parse_reply(&busy, 7), None, "status 2 (busy) is skipped, as ATK's hub does");
        let mut error = reply(7, 64);
        error[2] = 0xff;
        assert_eq!(parse_reply(&error, 7), None, "status FF (error) is skipped too");
        assert_eq!(parse_reply(&reply(7, 64)[..7], 7), None);
        assert_eq!(parse_reply(&[], 7), None);

        let nearlink = test_device(0x373b, 0x11dc, "", &[(0x0c, 1), (0xffb1, 1), (0xffb3, 1), (0xff05, 1), (1, 2), (1, 6)]);
        assert_eq!(detect(&nearlink).map(|d| d.id()), Some("bitmouse"));
        assert_eq!(channel_of(&nearlink).map(|c| c.path_str()), Some("p3".into()));
        // ATK's Compx receiver shows 0xFF05 without a usage: the VXE driver's (kysona), not this one.
        let compx = test_device(0x373b, 0x101b, "", &[(0xff05, 0), (0xff02, 2), (0xff04, 2), (1, 2)]);
        assert!(!Bitmouse.matches(&compx));
        assert!(!Bitmouse.matches(&test_device(0x373c, 0x11dc, "", &[(0xff05, 1)])));
    }

    #[test]
    fn the_checksum_keeps_the_low_8_bits() {
        // 0x72 + 0x02 + 0x01 + 0xff + 0x01 = 0x175
        assert_eq!(request(0xff)[1], 0x75);
    }

    /// Plays a receiver: `respond` gives the frames it sends after each write; a read with nothing
    /// queued waits out its timeout and returns nothing, as hidapi does.
    struct Fake {
        respond: Box<dyn Fn(&[u8]) -> Vec<Vec<u8>>>,
        queue: VecDeque<Vec<u8>>,
        writes: Vec<Vec<u8>>,
        drained: usize,
        refuse_writes: bool,
    }

    impl Fake {
        fn new(respond: impl Fn(&[u8]) -> Vec<Vec<u8>> + 'static) -> Self {
            Fake { respond: Box::new(respond), queue: VecDeque::new(), writes: Vec::new(), drained: 0, refuse_writes: false }
        }
    }

    impl Io for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            self.drained += self.queue.len();
            Ok(self.queue.drain(..).collect())
        }
        fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
            if self.refuse_writes {
                return Err(ERR_WRITE.into());
            }
            self.writes.push(bytes.to_vec());
            self.queue.extend((self.respond)(bytes));
            Ok(bytes.len())
        }
        fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            Ok(self.queue.pop_front().unwrap_or_else(|| {
                sleep_ms(timeout_ms as u64);
                Vec::new()
            }))
        }
    }

    fn nearlink() -> LogicalDevice {
        test_device(0x373b, 0x11dc, "", &[(0x0c, 1), (0xff05, 1), (1, 2)])
    }

    #[test]
    fn read_asks_the_level_then_the_charging_state() {
        let mut fake = Fake::new(|req| {
            let mut busy = reply(req[6], 99);
            busy[2] = 0x02;
            let value = if req[6] == CMD_LEVEL { 64 } else { 1 };
            vec![reply(0x99, 1), busy, reply(req[6], value)]
        });
        fake.queue.push_back(reply(CMD_LEVEL, 12)); // stale, from before this read
        assert_eq!(read(&mut fake, &nearlink()), Ok(Reading::new(64, true)));
        assert_eq!(fake.writes, [request(CMD_LEVEL), request(CMD_CHARGING)]);
        assert_eq!(fake.drained, 1);

        let mut fake = Fake::new(|req| vec![reply(req[6], if req[6] == CMD_LEVEL { 100 } else { 0 })]);
        assert_eq!(read(&mut fake, &nearlink()), Ok(Reading::new(100, false)));
    }

    #[test]
    fn a_quiet_receiver_means_the_mouse_is_not_answering() {
        let mut fake = Fake::new(|_| Vec::new());
        assert_eq!(read(&mut fake, &nearlink()), Err("mouse is not answering".to_string()));
        assert_eq!(fake.writes.len(), 1);
    }

    #[test]
    fn level_0_or_above_100_is_off() {
        for level in [0u8, 101, 255] {
            let mut fake = Fake::new(move |req| vec![reply(req[6], if req[6] == CMD_LEVEL { level } else { 1 })]);
            assert_eq!(read(&mut fake, &nearlink()), Err("mouse is off".to_string()), "level {level}");
            assert_eq!(fake.writes.len(), 1, "the charging state is not asked");
        }
    }

    #[test]
    fn no_charging_answer_leaves_charging_unknown() {
        let mut fake = Fake::new(|req| if req[6] == CMD_LEVEL { vec![reply(CMD_LEVEL, 57)] } else { Vec::new() });
        assert_eq!(read(&mut fake, &nearlink()), Ok(Reading::level(57)));
    }

    #[test]
    fn other_errors_pass_through() {
        let mut fake = Fake::new(|_| Vec::new());
        fake.refuse_writes = true;
        assert_eq!(read(&mut fake, &nearlink()), Err(ERR_WRITE.to_string()));
        let no_channel = test_device(0x373b, 0x11dc, "", &[(1, 2)]);
        assert_eq!(read(&mut fake, &no_channel), Err("no command channel".to_string()));
    }
}
