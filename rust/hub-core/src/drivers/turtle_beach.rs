//! Turtle Beach Burst II Air on its receiver (10f5:5004, issue #366) and its cable (10f5:5002), as
//! burstcontrol (artyomkulimov, MIT) reads it; that project worked the protocol out of Swarm II's
//! own BURST_II_AIR.dll and read the battery on a real mouse (51 % on the cable). Ported from
//! src/main/hid/drivers/turtle-beach.js. Not confirmed on hardware.
//!
//! ```text
//! Feature report 3, 64 bytes, on the 0xFF00/0x0001 collection:
//!   request  03 <sum of bytes 2-63> <command> <payload length> 00 <target: 1 receiver, 0 cable> <payload>
//!   reply    03 <command> 00 <body length> 00 <body>
//! ```
//!
//! On the receiver every transaction is wrapped in 80 (take) ... 81 (give back), and 81 is always
//! sent. The battery is settings block 0, ten bytes: 82 with the header 40 00 <kind 0> 00 00 00 00
//! <10> 00 00, then 82 with 81 (chunk 1); the chunk's body is 81 <block>, the level at block byte
//! 5, charging at 7.
//!
//! The Pure Air (transmitter 10f5:5012, cable 5010; issue #552) is read the same way: Turtle Beach's own
//! Swarm II device list (Device_Json 0.0.0.37) puts it on the same Pixart v2 platform with the same
//! transmitter / cable / BLE id pattern, its Swarm II plugin's changelog matches the Burst II Air's entry
//! for entry, and its owner's scan shows the same six collections. Not confirmed on hardware.

use std::ffi::CStr;

use super::exchange::sleep_ms;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x10f5;
const RECEIVERS: [u16; 2] = [0x5004, 0x5012];
pub const CABLES: [u16; 2] = [0x5002, 0x5010];
/// turtle-beach.js `NAMES`: the card family of each id.
pub fn name_of(product_id: u16) -> Option<&'static str> {
    match product_id {
        0x5004 | 0x5002 => Some("Turtle Beach Burst II Air"),
        0x5012 | 0x5010 => Some("Turtle Beach Pure Air"),
        _ => None,
    }
}
const LENGTH: usize = 64;
const BUSY: [u8; 2] = [0xc0, 0x02];
const NOT_ANSWERING: &str = "mouse is not answering";
/// The receiver needs the time to reach the mouse.
const WAIT_MS: u64 = 50;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == 0xff00 && c.usage == 0x01)
}

/// turtle-beach.js `packet`: report 3, the sum of bytes 2-63 at byte 1.
pub fn packet(command: u8, payload: &[u8], target: u8) -> [u8; LENGTH] {
    let mut bytes = [0u8; LENGTH];
    bytes[0] = 3;
    bytes[2] = command;
    bytes[3] = payload.len() as u8;
    bytes[5] = target;
    for (i, b) in payload.iter().enumerate().take(LENGTH - 6) {
        bytes[6 + i] = *b;
    }
    bytes[1] = bytes[2..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    bytes
}

/// The reply's body, or "mouse is not answering" (another command's reply, too short, or busy).
fn body_of(reply: &[u8], command: u8) -> Res<Vec<u8>> {
    if reply.len() < 5 || reply[0] != 3 || reply[1] != command || reply[2] != 0 || reply.len() < 5 + usize::from(reply[3]) {
        return Err(NOT_ANSWERING.into());
    }
    let body = reply[5..5 + usize::from(reply[3])].to_vec();
    if body == BUSY {
        return Err(NOT_ANSWERING.into());
    }
    Ok(body)
}

/// turtle-beach.js `parseBattery`: the level and charging from block 0's first chunk (81 <ten bytes>).
pub fn parse_battery(chunk: &[u8]) -> Option<Reading> {
    if chunk.len() < 11 || chunk[0] != 0x81 {
        return None;
    }
    let level = chunk[6];
    if level > 100 {
        return None;
    }
    Some(Reading::new(level, chunk[8] != 0))
}

/// What a read needs from the HID session (a fake in the tests).
trait Io {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()>;
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>>;
    fn sleep(&mut self, ms: u64);
}

impl Io for Hid {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        Hid::acquire(self, path)
    }
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        Hid::send_feature_report(self, path, bytes)
    }
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        Hid::get_feature_report(self, path, report_id, length)
    }
    fn sleep(&mut self, ms: u64) {
        sleep_ms(ms);
    }
}

fn exchange(io: &mut impl Io, path: &CStr, target: u8, command: u8, payload: &[u8]) -> Res<Vec<u8>> {
    io.send_feature_report(path, &packet(command, payload, target))?;
    io.sleep(WAIT_MS);
    body_of(&io.get_feature_report(path, 3, LENGTH)?, command)
}

/// Block 0: its header (echoed in the first 9 bytes), then its first chunk.
fn work(io: &mut impl Io, path: &CStr, target: u8) -> Res<Reading> {
    let header = [0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 10, 0x00, 0x00];
    let answer = exchange(io, path, target, 0x82, &header)?;
    if answer.len() < 9 || answer[..9] != header[..9] {
        return Err(NOT_ANSWERING.into());
    }
    let mut chunk = vec![0x81];
    chunk.extend_from_slice(&[0u8; 57]);
    parse_battery(&exchange(io, path, target, 0x82, &chunk)?).ok_or_else(|| NOT_ANSWERING.to_string())
}

fn read_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    let target = if CABLES.contains(&d.product_id) { 0 } else { 1 };
    if target == 0 {
        return work(io, path, target);
    }
    exchange(io, path, target, 0x80, &[])?;
    let result = work(io, path, target);
    let _ = exchange(io, path, target, 0x81, &[]); // always given back
    result
}

pub struct TurtleBeach;

impl Driver for TurtleBeach {
    fn id(&self) -> &'static str {
        "turtle-beach"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && (RECEIVERS.contains(&d.product_id) || CABLES.contains(&d.product_id)) && channel_of(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_with(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;
    use crate::device::test_device;

    const RECEIVER: u16 = 0x5004;
    const CABLE: u16 = 0x5002;

    /// test/check-1204 `withBurst`: answers each feature request like the Burst II Air.
    struct Fake {
        battery: Vec<u8>,
        fail_chunk: bool,
        sent: Vec<Vec<u8>>,
    }

    impl Io for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn send_feature_report(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
            self.sent.push(bytes.to_vec());
            Ok(())
        }
        fn get_feature_report(&mut self, _path: &CStr, _report_id: u8, _length: usize) -> Res<Vec<u8>> {
            let last = self.sent.last().unwrap();
            let command = last[2];
            let payload = &last[6..6 + usize::from(last[3])];
            let body: Vec<u8> = if command == 0x82 && payload.first() == Some(&0x40) {
                [&payload[..9], &[0x00, 57]].concat()
            } else if command == 0x82 && payload.first() == Some(&0x81) {
                if self.fail_chunk {
                    vec![0xc0, 0x02]
                } else {
                    [&[0x81][..], &self.battery].concat()
                }
            } else {
                Vec::new()
            };
            let mut reply = vec![0x03, command, 0x00, body.len() as u8, 0x00];
            reply.extend(body);
            reply.resize(64, 0);
            Ok(reply)
        }
        fn sleep(&mut self, _ms: u64) {}
    }

    fn fake(battery: &[u8], fail_chunk: bool) -> Fake {
        Fake { battery: battery.to_vec(), fail_chunk, sent: Vec::new() }
    }

    fn burst(product_id: u16) -> LogicalDevice {
        let ch = |path: &str, page: u16, usage: u16| Channel { path: CString::new(path).unwrap(), usage_page: page, usage, interface: -1 };
        LogicalDevice { channels: vec![ch("cfg", 0xff00, 1), ch("x", 0xff02, 1), ch("m", 1, 2)], ..test_device(VENDOR, product_id, "", &[]) }
    }

    // test/check-1204 'Turtle Beach Burst II Air receiver (#366): 80, block 0 read, 81; level at block byte 5'
    #[test]
    fn receiver_takes_reads_block_0_and_gives_back() {
        assert_eq!(crate::drivers::detect(&burst(RECEIVER)).map(|d| d.id()), Some("turtle-beach"));
        let mut io = fake(&[0, 0, 0, 0, 0, 11, 0, 0, 0, 0], false);
        assert_eq!(read_with(&mut io, &burst(RECEIVER)), Ok(Reading::new(11, false)));
        assert_eq!(io.sent.iter().map(|p| p[2]).collect::<Vec<_>>(), [0x80, 0x82, 0x82, 0x81]);
        assert!(io.sent.iter().all(|p| p.len() == 64 && p[0] == 3 && p[5] == 1));
        assert_eq!(io.sent[1][..16], [0x03, 0xd7, 0x82, 0x0a, 0x00, 0x01, 0x40, 0, 0, 0, 0, 0, 0, 0x0a, 0, 0]);
    }

    // test/check-1204 'Burst II Air: the cable skips 80/81 and asks with target 0; charging is any nonzero byte 7'
    #[test]
    fn cable_skips_80_81_and_asks_target_0() {
        let mut io = fake(&[0, 0, 0, 0, 0, 51, 0, 1, 0, 0], false);
        assert_eq!(read_with(&mut io, &burst(CABLE)), Ok(Reading::new(51, true)));
        assert_eq!(io.sent.iter().map(|p| p[2]).collect::<Vec<_>>(), [0x82, 0x82]);
        assert!(io.sent.iter().all(|p| p[5] == 0));
    }

    // test/check-1204 'Burst II Air: a busy answer is "not answering", and 81 is still sent'
    #[test]
    fn busy_is_not_answering_and_81_is_still_sent() {
        let mut io = fake(&[], true);
        assert_eq!(read_with(&mut io, &burst(RECEIVER)), Err(NOT_ANSWERING.into()));
        assert_eq!(io.sent.last().unwrap()[2], 0x81);
    }

    #[test]
    fn cable_and_receiver_are_one_mouse() {
        let rx = crate::cable::family_of(VENDOR, RECEIVER, "", Some("turtle-beach")).unwrap();
        let wire = crate::cable::family_of(VENDOR, CABLE, "", Some("turtle-beach")).unwrap();
        assert_eq!(rx.key, "family:Turtle Beach Burst II Air");
        assert_eq!(rx.key, wire.key);
        assert_eq!((rx.cable, wire.cable), (Some(false), Some(true)));
    }

    // 62505b0 (#552): the Pure Air is read like the Burst II Air, with its own card family
    #[test]
    fn pure_air_reads_like_the_burst_ii_air_with_its_own_family() {
        assert_eq!(crate::drivers::detect(&burst(0x5012)).map(|d| d.id()), Some("turtle-beach"));
        assert_eq!(crate::drivers::detect(&burst(0x5010)).map(|d| d.id()), Some("turtle-beach"));
        let mut io = fake(&[0, 0, 0, 0, 0, 64, 0, 0, 0, 0], false);
        assert_eq!(read_with(&mut io, &burst(0x5012)), Ok(Reading::new(64, false)));
        assert_eq!(io.sent.iter().map(|p| p[2]).collect::<Vec<_>>(), [0x80, 0x82, 0x82, 0x81]);
        assert!(io.sent.iter().all(|p| p[5] == 1));
        let mut io = fake(&[0, 0, 0, 0, 0, 30, 0, 1, 0, 0], false);
        assert_eq!(read_with(&mut io, &burst(0x5010)), Ok(Reading::new(30, true)));
        assert_eq!(io.sent.iter().map(|p| p[2]).collect::<Vec<_>>(), [0x82, 0x82]);
        assert!(io.sent.iter().all(|p| p[5] == 0));
        let rx = crate::cable::family_of(VENDOR, 0x5012, "", Some("turtle-beach")).unwrap();
        let wire = crate::cable::family_of(VENDOR, 0x5010, "", Some("turtle-beach")).unwrap();
        assert_eq!((rx.key.as_str(), wire.key.as_str()), ("family:Turtle Beach Pure Air", "family:Turtle Beach Pure Air"));
        assert_eq!((rx.cable, wire.cable), (Some(false), Some(true)));
        for id in ["10f5:5012", "10f5:5010"] {
            assert!(crate::unconfirmed::IDS.contains(&id), "{id}");
        }
    }
}
