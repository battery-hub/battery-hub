//! bytech-8k.js: keyboards on BY Tech's "8K Wireless Receiver" 372e:106c (issue #273), as AULA's own
//! web driver (AULA HUB, hub.aulacn.com, Wireless8K transport for product 4204) and VGN HUB's BY Tech
//! SDK (vendor-bytech, the same code: getBatteryStatus = command 0x87, notice FE 05 = battery change)
//! read them. Read 2026-12-10.
//!
//! On 0xFF60/0x0061 everything goes in 20-byte reports 9, each a small packet:
//!   09 66 <total | sync bit 2 << 5> <index | sync bit 1 << 6> <length | sync bit 0 << 7> <payload ≤14> <sum>
//! where the sum is the low byte of every byte from 0x66 to the payload's end, and sync is a 3-bit
//! counter. Every packet with a payload must be acknowledged with the same header and length 0, or
//! the receiver sends it again (the owner's scan caught the same frame 10 times). The 64-byte command
//! 09 87 00 00 01 .. <255 minus the sum> is sent as 5 packets; the keyboard answers 87 00 00 01 00
//! <length> <level> <flags> and sends FE 05 <level> <flags> by itself when the level changes. flags:
//! high nibble = charging, low nibble = full. #273's scan: 09 66 85 01 0e fe 05 27 00 .. 24 = 39 %, as
//! its owner saw. OpenAULA (protocol.md, measured on an AULA HERO 68 XS on this receiver) captured the
//! same first request packet. Not confirmed on hardware.

use std::ffi::CStr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x372e;
const PRODUCTS: [u16; 1] = [0x106c];
/// ATK's 8K keyboard receivers, which ATK HUB 3.2.35 reads with this BY Tech keyboard SDK
/// ("wireless8K", ff60:0061; issue #341): A87 Ultra 373b:1242, A98 Ultra 1244, RS8 Neo 1255. Not
/// confirmed on hardware. (upgrade-electron 5b32f6e)
const ATK: u16 = 0x373b;
const ATK_8K: [u16; 3] = [0x1242, 0x1244, 0x1255];
const REPORT: u8 = 0x09;
const SIZE: usize = 20;
const ACK_WAIT: Duration = Duration::from_millis(150);
const REPLY_WAIT: Duration = Duration::from_millis(1500);
/// How long the rest of an answer is read (and acknowledged) after the level came.
const REST_WAIT: Duration = Duration::from_millis(300);
const PACKETS: u8 = 5;
const TRIES_PER_PACKET: usize = 3;
const ATTEMPTS: usize = 2;

/// JS module `let sync = 1`: the 3-bit counter the next request starts from. It moves on by 5 (one
/// per packet) each request; adding 5 to a byte that wraps at 256 keeps `& 7` the same as JS
/// `(sync + 5) & 7`.
static SYNC: AtomicU8 = AtomicU8::new(1);

pub struct Bytech8k;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff60 && c.usage == 0x61)
}

/// JS `low`: the low byte of the sum.
fn low(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b))
}

/// JS `padded`: zeros up to 20 bytes (a longer frame stays as it is).
fn padded(mut bytes: Vec<u8>) -> Vec<u8> {
    if bytes.len() < SIZE {
        bytes.resize(SIZE, 0);
    }
    bytes
}

fn packet(total: u8, index: u8, payload: &[u8], sync: u8) -> Vec<u8> {
    let mut body = vec![0x66, total | ((sync & 4) << 5), index | ((sync & 2) << 6), payload.len() as u8 | ((sync & 1) << 7)];
    body.extend_from_slice(payload);
    let mut frame = Vec::with_capacity(SIZE);
    frame.push(REPORT);
    frame.extend_from_slice(&body);
    frame.push(low(&body));
    padded(frame)
}

/// JS `batteryRequest(sync)`: the 64-byte battery command as the 5 packets the SDK sends, sync
/// counting on from `sync`.
pub fn battery_request(sync: u8) -> Vec<Vec<u8>> {
    let mut command = [0u8; 63];
    command[0] = 0x87;
    command[3] = 0x01;
    command[62] = 0xff - ((u32::from(REPORT) + u32::from(low(&command[..62]))) % 256) as u8;
    let mut data = Vec::with_capacity(64);
    data.push(REPORT);
    data.extend_from_slice(&command);
    (0..PACKETS)
        .map(|i| {
            let start = usize::from(i) * 14;
            let slice = &data[start..(start + 14).min(data.len())];
            packet(PACKETS, i + 1, slice, sync.wrapping_add(i) & 7)
        })
        .collect()
}

fn payload_length(f: &[u8]) -> usize {
    usize::from(f[4] & 0x7f)
}

/// JS `valid`: a report 9 packet whose sum is right.
pub fn valid(f: &[u8]) -> bool {
    if f.len() < 6 || f[0] != REPORT || f[1] != 0x66 {
        return false;
    }
    let length = payload_length(f);
    length <= 14 && f.len() > 5 + length && f[5 + length] == low(&f[1..5 + length])
}

/// JS `ackFor`: the same header with length 0 (the sync bit kept).
pub fn ack_for(f: &[u8]) -> Vec<u8> {
    let length_bit = f[4] & 0x80;
    padded(vec![REPORT, f[1], f[2], f[3], length_bit, f[1].wrapping_add(f[2]).wrapping_add(f[3]).wrapping_add(length_bit)])
}

fn level(value: u8, flags: u8) -> Option<Reading> {
    if !(1..=100).contains(&value) {
        return None;
    }
    if flags & 0x0f != 0 {
        return Some(Reading::new(100, false));
    }
    Some(Reading::new(value, flags & 0xf0 != 0))
}

/// JS `parseFrame`: a reading from one packet, or `None`. Only first packets carry the level.
pub fn parse_frame(f: &[u8]) -> Option<Reading> {
    if !valid(f) || payload_length(f) < 4 || f[3] & 0x7f != 1 {
        return None;
    }
    if f[5] == 0xfe && f[6] == 0x05 {
        return level(f[7], f[8]);
    }
    let p = if f[5] == REPORT && f[6] == 0x87 { 6 } else { 5 };
    if f[p] != 0x87 || f[p + 1] != 0x00 || payload_length(f) < p + 3 {
        return None;
    }
    level(f[p + 6], f[p + 7])
}

/// The HID calls the read makes, so tests can stand in for the receiver (and its clock).
trait Io {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize>;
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

    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        Hid::write(self, path, bytes)
    }

    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Hid::read(self, path, timeout_ms)
    }

    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// JS `Math.max(1, end - Date.now())`.
fn ms_left(io: &impl Io, end: Instant) -> i32 {
    let left = end.saturating_duration_since(io.now()).as_millis();
    i32::try_from(left).unwrap_or(i32::MAX).max(1)
}

/// JS `take(f)`: acknowledge a packet with a payload, keep a reading from it, and say whether it
/// was an acknowledgement (length 0).
fn take(io: &mut impl Io, path: &CStr, f: &[u8], reading: &mut Option<Reading>) -> Res<bool> {
    if !valid(f) {
        return Ok(false);
    }
    if payload_length(f) > 0 {
        io.write(path, &ack_for(f))?;
    }
    if let Some(r) = parse_frame(f) {
        *reading = Some(r);
    }
    Ok(payload_length(f) == 0)
}

fn read_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    let mut reading = None;
    for f in io.read_queued(path)? {
        take(io, path, &f, &mut reading)?;
    }
    if let Some(r) = reading {
        return Ok(r);
    }
    let mut attempt = 0;
    while attempt < ATTEMPTS && reading.is_none() {
        attempt += 1;
        let packets = battery_request(SYNC.fetch_add(PACKETS, Ordering::Relaxed) & 7);
        for p in &packets {
            for _ in 0..TRIES_PER_PACKET {
                io.write(path, p)?;
                let end = io.now() + ACK_WAIT;
                let mut acked = false;
                while !acked && io.now() < end {
                    let f = io.read(path, ms_left(io, end))?;
                    if !f.is_empty() {
                        acked = take(io, path, &f, &mut reading)?;
                    }
                }
                if acked {
                    break;
                }
            }
        }
        let end = io.now() + REPLY_WAIT;
        while reading.is_none() && io.now() < end {
            let f = io.read(path, ms_left(io, end))?;
            if !f.is_empty() {
                take(io, path, &f, &mut reading)?;
            }
        }
        // Acknowledge the rest of the answer, so the receiver doesn't keep sending it.
        let rest = io.now() + REST_WAIT;
        while reading.is_some() && io.now() < rest {
            let f = io.read(path, ms_left(io, rest))?;
            if f.is_empty() {
                break;
            }
            take(io, path, &f, &mut reading)?;
        }
    }
    reading.ok_or_else(|| "keyboard is not answering".into())
}

impl Driver for Bytech8k {
    fn id(&self) -> &'static str {
        "bytech-8k"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        ((d.vendor_id == VENDOR && PRODUCTS.contains(&d.product_id)) || (d.vendor_id == ATK && ATK_8K.contains(&d.product_id)))
            && channel_of(d).is_some()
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

    /// #273's scan: 09 66 85 01 0e fe 05 27 00 .. 24 (39 %).
    fn owner_frame() -> Vec<u8> {
        padded(hex("09 66 85 01 0e fe 05 27 00 00 00 00 00 00 00 00 00 00 00 24"))
    }

    /// A first packet of `body` (from 0x66 to the payload's end) with its sum.
    fn framed(body: &[u8]) -> Vec<u8> {
        let mut f = vec![REPORT];
        f.extend_from_slice(body);
        f.push(low(body));
        padded(f)
    }

    // test/research-1210.test.js 'BY Tech 8K receiver 372e:106c: AULA HUB packets, the 0x87 query
    // and the FE 05 notice (#273)', the vectors
    #[test]
    fn packets_acks_and_the_battery_answer() {
        assert_eq!(parse_frame(&owner_frame()), Some(Reading::new(39, false)));
        let mut charging = owner_frame();
        charging[7] = 0x61;
        charging[8] = 0x10;
        charging[19] = 0x6e;
        assert_eq!(parse_frame(&charging), Some(Reading::new(97, true)));
        let mut bad = owner_frame();
        bad[19] = 0x25;
        assert_eq!(parse_frame(&bad), None);
        assert!(!valid(&bad));
        assert_eq!(ack_for(&owner_frame())[..6], hex("09 66 85 01 00 ec"));
        assert_eq!(ack_for(&owner_frame()).len(), 20);
        let request = battery_request(1);
        assert_eq!(request.len(), 5);
        assert_eq!(request[0], hex("09 66 05 01 8e 09 87 00 00 01 00 00 00 00 00 00 00 00 00 8b"));
        assert_eq!(request[4], hex("09 66 85 05 88 00 00 00 00 00 00 00 6e e6 00 00 00 00 00 00"));
        assert!(request.iter().all(|p| p.len() == 20 && valid(p)));
        let mut body = vec![0x66, 0x05, 0x01, 0x0e, 0x87, 0x00, 0x00, 0x01, 0x00, 0x02, 0x50, 0x10];
        body.resize(18, 0);
        assert_eq!(parse_frame(&framed(&body)), Some(Reading::new(80, true)));
    }

    #[test]
    fn levels_flags_and_frames_that_are_not_first_packets() {
        // full (low nibble) is 100 and not charging
        assert_eq!(parse_frame(&framed(&[0x66, 0x01, 0x01, 0x04, 0xfe, 0x05, 0x40, 0x11])), Some(Reading::new(100, false)));
        assert_eq!(parse_frame(&framed(&[0x66, 0x01, 0x01, 0x04, 0xfe, 0x05, 0, 0])), None);
        assert_eq!(parse_frame(&framed(&[0x66, 0x01, 0x01, 0x04, 0xfe, 0x05, 101, 0])), None);
        // not the first packet, or too short a payload
        assert_eq!(parse_frame(&framed(&[0x66, 0x02, 0x02, 0x04, 0xfe, 0x05, 0x40, 0])), None);
        assert_eq!(parse_frame(&framed(&[0x66, 0x01, 0x01, 0x03, 0xfe, 0x05, 0x40])), None);
        // the answer with the report byte first (09 87 ..): the level one byte later
        let mut body = vec![0x66, 0x05, 0x01, 0x0e, 0x09, 0x87, 0x00, 0x00, 0x01, 0x00, 0x02, 0x33, 0x00];
        body.resize(18, 0);
        assert_eq!(parse_frame(&framed(&body)), Some(Reading::new(0x33, false)));
        // an 87 answer cut short
        assert_eq!(parse_frame(&framed(&[0x66, 0x01, 0x01, 0x07, 0x87, 0, 0, 1, 0, 2, 0x50])), None);
        // the sync bits are not the index
        assert_eq!(parse_frame(&framed(&[0x66, 0x85, 0x81, 0x84, 0xfe, 0x05, 0x40, 0])), Some(Reading::new(64, false)));
        assert!(!valid(&[0x09, 0x66, 0x01, 0x01, 0x0f, 0]), "a payload longer than 14");
        assert!(!valid(&[0x08, 0x66, 0x01, 0x01, 0x00, 0x68]));
        assert!(valid(&[0x09, 0x66, 0x01, 0x01, 0x00, 0x68]));
    }

    #[test]
    fn only_the_8k_receiver_with_its_ff60_collection() {
        let d = test_device(0x372e, 0x106c, "8K Wireless Receiver", &[(0x0001, 6), (0xff60, 0x61)]);
        assert_eq!(crate::drivers::detect(&d).map(|x| x.id()), Some("bytech-8k"));
        // the JS test's layout: the FF02/0x0002 collection the drivers before it look for
        let js = test_device(0x372e, 0x106c, "8K Wireless Receiver", &[(0xff60, 0x61), (0xff02, 0x02)]);
        assert_eq!(crate::drivers::detect(&js).map(|x| x.id()), Some("bytech-8k"));
        assert!(!Bytech8k.matches(&test_device(0x372e, 0x106c, "", &[(0xff60, 0x62)])));
        assert!(!Bytech8k.matches(&test_device(0x372e, 0x106d, "", &[(0xff60, 0x61)])));
        assert!(!Bytech8k.matches(&test_device(0x372f, 0x106c, "", &[(0xff60, 0x61)])));
    }

    /// A receiver: acknowledges every packet with a payload (when `acks`), answers the 5th with
    /// `answer` (packets), and keeps a clock that a read with nothing to read moves on.
    struct Receiver {
        queued: Vec<Vec<u8>>,
        inbox: VecDeque<Vec<u8>>,
        written: Vec<Vec<u8>>,
        acks: bool,
        answer: Vec<Vec<u8>>,
        start: Instant,
        elapsed: Duration,
    }

    impl Receiver {
        fn new(acks: bool, answer: Vec<Vec<u8>>) -> Self {
            Receiver { queued: Vec::new(), inbox: VecDeque::new(), written: Vec::new(), acks, answer, start: Instant::now(), elapsed: Duration::ZERO }
        }

        /// What the host wrote, packets and acknowledgements apart.
        fn sent(&self) -> (Vec<&Vec<u8>>, Vec<&Vec<u8>>) {
            self.written.iter().partition(|f| payload_length(f) > 0)
        }
    }

    impl Io for Receiver {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }

        fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
            Ok(std::mem::take(&mut self.queued))
        }

        fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
            assert_eq!(bytes.len(), 20);
            assert!(valid(bytes), "{bytes:02x?}");
            self.written.push(bytes.to_vec());
            if payload_length(bytes) > 0 && self.acks {
                self.inbox.push_back(ack_for(bytes));
                if bytes[3] & 0x7f == 5 {
                    self.inbox.extend(self.answer.iter().cloned());
                }
            }
            Ok(bytes.len())
        }

        fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            assert!((1..=1500).contains(&timeout_ms), "{timeout_ms}");
            match self.inbox.pop_front() {
                Some(f) => {
                    self.elapsed += Duration::from_millis(1);
                    Ok(f)
                }
                None => {
                    self.elapsed += Duration::from_millis(timeout_ms as u64);
                    Ok(Vec::new())
                }
            }
        }

        fn now(&self) -> Instant {
            self.start + self.elapsed
        }
    }

    fn keyboard() -> LogicalDevice {
        test_device(0x372e, 0x106c, "", &[(0xff60, 0x61)])
    }

    fn answer(level: u8, flags: u8) -> Vec<Vec<u8>> {
        let mut first = vec![0x66, 0x05, 0x01, 0x0e, 0x87, 0x00, 0x00, 0x01, 0x00, 0x02, level, flags];
        first.resize(18, 0);
        let second = vec![0x66, 0x05, 0x02, 0x0e, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        vec![framed(&first), framed(&second)]
    }

    #[test]
    fn a_pushed_level_waiting_in_the_queue_is_taken_and_acknowledged() {
        let mut io = Receiver::new(true, Vec::new());
        io.queued = vec![owner_frame()];
        assert_eq!(read_with(&mut io, &keyboard()), Ok(Reading::new(39, false)));
        assert_eq!(io.written, [ack_for(&owner_frame())], "only the acknowledgement; nothing asked");
    }

    #[test]
    fn the_battery_command_goes_out_in_five_acknowledged_packets() {
        let mut io = Receiver::new(true, answer(80, 0x10));
        assert_eq!(read_with(&mut io, &keyboard()), Ok(Reading::new(80, true)));
        let (packets, acks) = io.sent();
        assert_eq!(packets.len(), 5, "each packet once: each was acknowledged");
        assert_eq!(packets.iter().map(|p| p[3] & 0x7f).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        // the sync bits count on from one packet to the next
        let sync = |p: &[u8]| ((p[2] & 0x80) >> 5) | ((p[3] & 0x80) >> 6) | ((p[4] & 0x80) >> 7);
        let first = sync(packets[0]);
        assert!(packets.iter().enumerate().all(|(i, p)| sync(p) == (first + i as u8) & 7));
        assert_eq!(packets.iter().map(|p| p[5..5 + payload_length(p)].to_vec()).collect::<Vec<_>>().concat()[..5], [0x09, 0x87, 0, 0, 0x01]);
        // both packets of the answer acknowledged (the second in the read after the level)
        let expected: Vec<Vec<u8>> = answer(80, 0x10).iter().map(|f| ack_for(f)).collect();
        assert_eq!(acks.into_iter().cloned().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_packet_not_acknowledged_is_sent_three_times_and_a_silent_receiver_is_not_answering() {
        let mut io = Receiver::new(false, Vec::new());
        assert_eq!(read_with(&mut io, &keyboard()), Err("keyboard is not answering".into()));
        let (packets, acks) = io.sent();
        assert_eq!((packets.len(), acks.len()), (2 * 5 * 3, 0));
        // two requests, the second with the next sync values
        assert_eq!(packets[0][3] & 0x7f, 1);
        assert_eq!(packets[15][3] & 0x7f, 1);
        assert_eq!(packets[0][5..19], packets[15][5..19], "the same command");
        // 150 ms per try, then 1.5 s for the answer, twice
        assert_eq!(io.elapsed, Duration::from_millis(2 * (5 * 3 * 150 + 1500)));
    }

    #[test]
    fn frames_with_a_wrong_sum_are_neither_taken_nor_acknowledged() {
        let mut bad = owner_frame();
        bad[19] = 0x25;
        let mut io = Receiver::new(true, vec![bad.clone()]);
        io.queued = vec![bad];
        assert_eq!(read_with(&mut io, &keyboard()), Err("keyboard is not answering".into()));
        let (_, acks) = io.sent();
        assert!(acks.is_empty());
    }

    #[test]
    fn a_request_without_the_collection_fails() {
        let mut io = Receiver::new(true, Vec::new());
        assert_eq!(read_with(&mut io, &test_device(0x372e, 0x106c, "", &[(0xff00, 1)])), Err("no command channel".into()));
    }
}
