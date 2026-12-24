//! RAWM mice on the RAWM Receiver (Nordic, 1915:232a, issue #522), read the way RAWM's own Hub Web
//! 2.0 does it (rawmtech.com/hub.html -> hub.miracletek.net/hub/js/library.min.js, v=202606012357,
//! read 2026-12-17; its device list names 1915:232a "USB Receiver", soc NORDIC).
//!
//! The hub opens the vendor collection FF00:0001 and writes report 0 with 64 bytes. A packet to the
//! receiver is 80|n + n bytes; one to the paired mouse (client channel 0) is C0, 80|n + n bytes. Its
//! first message to each is a QUERY frame without the CRC wrapper: 01 0D 03 00 00 + Unix seconds in
//! 8 bytes, little endian (byte 0 = command | length bits 8-11, byte 1 = length of the whole frame).
//! It asks the receiver first and the mouse after the receiver's answer.
//!
//! What comes back: a report that starts with C0|channel belongs to that client channel (the byte is
//! dropped), any other to the receiver. Then 40|n announces a buffer size, anything else carries n
//! bytes of a stream. In the stream every frame follows FF FF FF FF. Frame 02 (QUERY_RESULT) holds a
//! JSON text over several reports: "battery" is the level in percent, "chr" 1 charging. Frame 0B 17
//! (NOTIFY, mouse battery) carries <percent> <charging> and comes on its own. A mouse that sends
//! nothing within the hub's 3 s alive time is off. Not confirmed on hardware yet. Ported from
//! src/main/hid/drivers/rawm.js (upgrade-electron 8dec3be).

use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x1915;
/// 3.0: RAWM's 8K receivers (library.min.js device list; 232b and 2346 read on hardware by three projects,
/// #598) and its mice on their own cable (234a and 2334 on hardware), which answer without the channel byte.
/// (upgrade-electron a0ac74d)
const RECEIVERS: [u16; 5] = [0x232a, 0x232b, 0x2335, 0x2346, 0x234b];
pub const CABLES: [u16; 15] = [
    0x2328, 0x2329, 0x232c, 0x232d, 0x232e, 0x232f, 0x2330, 0x2331, 0x2332, 0x2334, 0x2336, 0x2337, 0x2338, 0x2339, 0x234a,
];
const REPORT_LENGTH: usize = 64;
pub const RECEIVER_CHANNEL: u8 = 0xff;
pub const MOUSE_CHANNEL: u8 = 0;
const QUERY: u8 = 0x01;
const QUERY_RESULT: u8 = 0x02;
const NOTIFY: u8 = 0x0b;
const NOTIFY_MOUSE_BATTERY: u8 = 0x17;
const OS_PC: u8 = 0x03;
const MAGIC: [u8; 4] = [0xff; 4];
const RECEIVER_MS: u64 = 1500;
const ALIVE_MS: u64 = 3000;
/// The device sends only while the PC keeps writing, so the hub's keep-alive goes out until the answer is
/// whole (krisgfx9 docs/rawm.md).
const PING: [u8; 4] = [0x0e, 0x04, 0x00, 0x00];
const PING_EVERY_MS: u64 = 80;

static BATTERY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""battery"\s*:\s*(\d+)"#).unwrap());
static CHR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""chr"\s*:\s*(\d+)"#).unwrap());

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01)
}

/// rawm.js `queryFrame`: 01 0D 03 00 00 + `seconds` as 8 bytes, little endian.
pub fn query_frame(seconds: u64) -> Vec<u8> {
    let mut frame = vec![QUERY, 0, OS_PC, 0x00, 0x00];
    frame.extend_from_slice(&seconds.to_le_bytes());
    let len = frame.len();
    frame[0] |= ((len >> 4) & 0xf0) as u8;
    frame[1] = (len & 0xff) as u8;
    frame
}

/// rawm.js `packet`: report id 0, then the packet (C0|channel first for a client), zero-padded to 64.
pub fn packet(channel: u8, frame: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(REPORT_LENGTH);
    if channel != RECEIVER_CHANNEL {
        body.push(0xc0 | channel);
    }
    body.push(0x80 | frame.len() as u8);
    body.extend_from_slice(frame);
    let mut out = vec![0x00];
    out.extend_from_slice(&body);
    out.resize(1 + REPORT_LENGTH, 0);
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub channel: u8,
    pub command: u8,
    pub payload: Vec<u8>,
}

fn index_of_magic(bytes: &[u8]) -> Option<usize> {
    bytes.windows(MAGIC.len()).position(|w| w == MAGIC)
}

/// rawm.js `createReader`: collects each channel's stream from the input reports and hands out
/// whole frames.
#[derive(Default)]
pub struct Reader {
    streams: HashMap<u8, Vec<u8>>,
}

impl Reader {
    /// The frames this report completes.
    pub fn feed(&mut self, report: &[u8]) -> Vec<Frame> {
        if report.is_empty() {
            return Vec::new();
        }
        let mut b = report;
        let mut channel = RECEIVER_CHANNEL;
        if b[0] & 0xc0 == 0xc0 {
            channel = b[0] & 0x3f;
            b = &b[1..];
        }
        if b.is_empty() || b[0] & 0xc0 == 0x40 {
            return Vec::new();
        }
        let n = usize::from(b[0] & 0x3f);
        let mut rest = self.streams.remove(&channel).unwrap_or_default();
        rest.extend_from_slice(&b[1..b.len().min(1 + n)]);
        let mut frames = Vec::new();
        loop {
            let Some(at) = index_of_magic(&rest) else {
                rest = rest[rest.len().saturating_sub(3)..].to_vec();
                break;
            };
            let start = at + MAGIC.len();
            if rest.len() < start + 2 {
                rest = rest[at..].to_vec();
                break;
            }
            let length = (usize::from(rest[start] & 0xf0) << 4) | usize::from(rest[start + 1]);
            if length < 2 {
                rest = rest[start..].to_vec();
                continue;
            }
            if rest.len() < start + length {
                rest = rest[at..].to_vec();
                break;
            }
            frames.push(Frame { channel, command: rest[start] & 0x0f, payload: rest[start + 2..start + length].to_vec() });
            rest = rest[start + length..].to_vec();
        }
        self.streams.insert(channel, rest);
        frames
    }
}

/// rawm.js `readingOf`: a mouse reading from a frame, or `None`.
pub fn reading_of(frame: &Frame) -> Option<Reading> {
    let p = &frame.payload;
    if frame.command == NOTIFY && p.len() >= 3 && p[0] == NOTIFY_MOUSE_BATTERY {
        return (1..=100).contains(&p[1]).then(|| Reading::new(p[1], p[2] == 1));
    }
    if frame.command != QUERY_RESULT {
        return None;
    }
    let end = p.iter().position(|&b| b == 0).unwrap_or(p.len());
    let text: String = p[..end].iter().map(|&b| char::from(b)).collect();
    let level: u32 = BATTERY.captures(&text)?[1].parse().ok()?;
    if !(1..=100).contains(&level) {
        return None;
    }
    let charging = CHR.captures(&text).and_then(|c| c[1].parse::<u32>().ok()) == Some(1);
    Some(Reading::new(level as u8, charging))
}

/// What a read needs from the HID session (a fake in the tests).
pub(super) trait Io {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<()>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
}

impl Io for Hid {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        Hid::acquire(self, path)
    }
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        Hid::read_queued(self, path)
    }
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        Hid::write(self, path, bytes).map(|_| ())
    }
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Hid::read(self, path, timeout_ms)
    }
}

/// Reads for up to `ms`, pinging `channel` and feeding every report to `reader`, until `pick` takes a frame.
fn wait_for<T>(
    io: &mut impl Io,
    path: &CStr,
    reader: &mut Reader,
    ms: u64,
    channel: u8,
    mut pick: impl FnMut(&Frame) -> Option<T>,
) -> Res<Option<T>> {
    let every = Duration::from_millis(PING_EVERY_MS);
    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut next_ping = Instant::now() + every;
    while Instant::now() < deadline {
        if Instant::now() >= next_ping {
            io.write(path, &packet(channel, &PING))?;
            next_ping = Instant::now() + every;
        }
        let report = io.read(path, PING_EVERY_MS as i32)?;
        for frame in reader.feed(&report) {
            if let Some(found) = pick(&frame) {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

pub(super) fn read_with(io: &mut impl Io, d: &LogicalDevice, now: impl Fn() -> u64) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no battery channel".to_string())?;
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    let mut reader = Reader::default();
    // The newest level the mouse sent on its own since the last read.
    let mut pushed: Option<Reading> = None;
    for report in io.read_queued(path)? {
        for frame in reader.feed(&report) {
            if frame.channel == MOUSE_CHANNEL {
                pushed = reading_of(&frame).or(pushed);
            }
        }
    }
    io.write(path, &packet(RECEIVER_CHANNEL, &query_frame(now())))?;
    if CABLES.contains(&d.product_id) {
        return wait_for(io, path, &mut reader, ALIVE_MS, RECEIVER_CHANNEL, reading_of)?.ok_or_else(|| "mouse is not answering".into());
    }
    let receiver = wait_for(io, path, &mut reader, RECEIVER_MS, RECEIVER_CHANNEL, |f| {
        if f.channel == MOUSE_CHANNEL {
            pushed = reading_of(f).or(pushed);
        }
        (f.channel == RECEIVER_CHANNEL && f.command == QUERY_RESULT).then_some(())
    })?;
    if receiver.is_none() {
        return pushed.ok_or_else(|| "receiver is not answering".into());
    }
    io.write(path, &packet(MOUSE_CHANNEL, &query_frame(now())))?;
    let reading = wait_for(io, path, &mut reader, ALIVE_MS, MOUSE_CHANNEL, |f| if f.channel == MOUSE_CHANNEL { reading_of(f) } else { None })?;
    reading.or(pushed).ok_or_else(|| "mouse is off".into())
}

fn unix_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub struct Rawm;

impl Driver for Rawm {
    fn id(&self) -> &'static str {
        "rawm"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && (RECEIVERS.contains(&d.product_id) || CABLES.contains(&d.product_id)) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_with(hid, d, unix_seconds)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::detect;

    const RECEIVER: u16 = RECEIVERS[0];

    fn pad(bytes: &[u8], n: usize) -> Vec<u8> {
        let mut v = bytes.to_vec();
        v.resize(n, 0);
        v
    }

    /// The test's `reports`: a frame after FF FF FF FF, in packets of 80|n bytes, C0|channel first
    /// for the mouse.
    fn reports(channel: u8, frame: &[u8]) -> Vec<Vec<u8>> {
        let mut stream = MAGIC.to_vec();
        stream.extend_from_slice(frame);
        stream
            .chunks(40)
            .map(|chunk| {
                let mut body = vec![0x80 | chunk.len() as u8];
                body.extend_from_slice(chunk);
                if channel != RECEIVER_CHANNEL {
                    body.insert(0, 0xc0 | channel);
                }
                pad(&body, 64)
            })
            .collect()
    }

    fn json_frame(text: &str) -> Vec<u8> {
        let mut payload = text.as_bytes().to_vec();
        payload.push(0);
        let length = payload.len() + 2;
        let mut frame = vec![0x02 | ((length >> 4) & 0xf0) as u8, (length & 0xff) as u8];
        frame.extend(payload);
        frame
    }

    // test/check-1217.test.js 'RAWM receiver 1915:232a: the hub's QUERY frame and packets (#522)'
    #[test]
    fn rawm_receiver_232a_query_frame_and_packets() {
        let frame = query_frame(0x6760a1b2);
        assert_eq!(frame, vec![0x01, 0x0d, 0x03, 0x00, 0x00, 0xb2, 0xa1, 0x60, 0x67, 0, 0, 0, 0]);
        let to_receiver = packet(RECEIVER_CHANNEL, &frame);
        assert_eq!(to_receiver.len(), 65);
        assert_eq!(&to_receiver[..4], &[0x00, 0x8d, 0x01, 0x0d]);
        assert_eq!(&packet(0, &frame)[..5], &[0x00, 0xc0, 0x8d, 0x01, 0x0d]);
        let d = test_device(VENDOR, RECEIVER, "RAWM Receiver", &[(0xff00, 0x01), (0x01, 0x02)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("rawm"));
        assert!(crate::unconfirmed::IDS.contains(&"1915:232a"));
    }

    // 'RAWM: the mouse's JSON spread over reports, and its battery notify'
    #[test]
    fn the_mouse_json_spread_over_reports_and_its_battery_notify() {
        let mut reader = Reader::default();
        let json = format!(r#"{{"r":"1.9.3","dn":"SA-MH01","battery":81,"chr":0,"crc":1,"pad":"{}"}}"#, "x".repeat(150));
        let parts = reports(0, &json_frame(&json));
        assert!(parts.len() > 3);
        let frames: Vec<Frame> = parts.iter().flat_map(|r| reader.feed(r)).collect();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].channel, 0);
        assert_eq!(reading_of(&frames[0]), Some(Reading::new(81, false)));
        let notify: Vec<Frame> = reports(0, &[0x0b, 0x05, 0x17, 0x2a, 0x01]).iter().flat_map(|r| reader.feed(r)).collect();
        assert_eq!(reading_of(&notify[0]), Some(Reading::new(42, true)));
        // the receiver's own answer has no battery
        let answer: Vec<Frame> = reports(0xff, &json_frame(r#"{"r":"1.9.1","dn":"RAWM Receiver","esb_ch":0}"#)).iter().flat_map(|r| reader.feed(r)).collect();
        assert_eq!(answer[0].channel, 0xff);
        assert_eq!(reading_of(&answer[0]), None);
        assert!(reader.feed(&pad(&[0x40 | 0x20], 64)).is_empty(), "buffer-size notice");
    }

    #[derive(Default)]
    struct Fake {
        mouse_answers: bool,
        writes: Vec<Vec<u8>>,
        queue: VecDeque<Vec<u8>>,
    }

    impl Io for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(Vec::new())
        }
        fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
            if bytes[2..5] == PING[..3] || bytes[3..6] == PING[..3] {
                return Ok(());
            }
            self.writes.push(bytes[..3].to_vec());
            if bytes[1] == 0x8d {
                self.queue.extend(reports(0xff, &json_frame(r#"{"dn":"RAWM Receiver","esb_ch":0}"#)));
            } else if self.mouse_answers {
                self.queue.extend(reports(0, &json_frame(r#"{"dn":"SA-SH01","battery":81,"chr":1}"#)));
            }
            Ok(())
        }
        fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            match self.queue.pop_front() {
                Some(r) => Ok(r),
                None => {
                    std::thread::sleep(Duration::from_millis(timeout_ms as u64));
                    Ok(Vec::new())
                }
            }
        }
    }

    // 'RAWM: asks the receiver, then the mouse; silence from the mouse is off'
    #[test]
    fn asks_the_receiver_then_the_mouse_silence_from_the_mouse_is_off() {
        let d = test_device(VENDOR, RECEIVER, "RAWM Receiver", &[(0xff00, 0x01)]);
        let mut ok = Fake { mouse_answers: true, ..Fake::default() };
        assert_eq!(read_with(&mut ok, &d, || 0x6760a1b2), Ok(Reading::new(81, true)));
        assert_eq!(ok.writes, vec![vec![0x00, 0x8d, 0x01], vec![0x00, 0xc0, 0x8d]]);
        let mut off = Fake::default();
        assert_eq!(read_with(&mut off, &d, || 0), Err("mouse is off".into()));
    }

    // test/check-1224.test.js 'RAWM HS Receiver 1915:2346 (#598, #623)': the level its owner's Set up profile
    // found (report C0, byte 9 = 73 %) is the mouse's own battery message on client channel 0.
    #[test]
    fn rawm_2346_sends_its_level_where_its_owner_found_it() {
        let report = pad(&[0xc0, 0x89, 0xff, 0xff, 0xff, 0xff, 0x0b, 0x05, 0x17, 0x49], 64);
        let frames = Reader::default().feed(&report);
        assert_eq!(report[9], 73);
        assert_eq!(frames.first().and_then(reading_of), Some(Reading::new(73, false)));
    }
}
