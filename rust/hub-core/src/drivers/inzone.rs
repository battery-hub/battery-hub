//! SONY INZONE Buds over its USB dongle (054c:0ec2), and the INZONE H5 / H9 II headsets on their
//! own dongles. Port of src/main/hid/drivers/inzone.js (upgrade-electron).
//!
//! The Buds' battery GET and its reply follow the protocol notes of openinzone
//! (github.com/penguinwokrs/openinzone), inzone-buds-battery-tray, InzoneBattery and
//! InzoneBudsBattery, and were checked on real hardware.
//!
//! Request on the command collection (0xFF04/0x0001), report 0x02, 64 bytes:
//!   02 0C | 01 00 FC 08 96 C3 41 04 01 <TID lo> <TID hi> <checksum>
//!   41 = to the earbuds (4) from the PC (1), 04 = battery event, 01 = GET
//! Reply:
//!   02 12 04 FF 0F 00 96 C3 14 04 10 <TID lo> <TID hi> | LS LL RS RR CS CC | checksum
//!   10 = answer to a GET; each part is a status byte and a level (0-100, 0xFF = not reported)
//!
//! INZONE Hub talks on the same collection, so a reply only counts when its event, type, TID and
//! checksum all match. A Hub battery reply that happens to carry our TID can't be told apart, but it
//! holds the same earbuds' levels.

use std::sync::{Mutex, PoisonError};

use super::exchange::{self, pad};
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Parts, Profile, Reading, Res};

const REPORT_ID: u8 = 0x02;
const REQUEST_HEAD: [u8; 11] = [REPORT_ID, 0x0c, 0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01];
const REQUEST_LENGTH: usize = 64;
const BATTERY_EVENT: u8 = 0x04;
const GET_ANSWER: u8 = 0x10;
const REPLY_LENGTH: usize = 20;
/// Away from the small numbers INZONE Hub uses.
pub const FIRST_TID: u16 = 0x4000;
const SONY: u16 = 0x054c;
const DONGLE: u16 = 0x0ec2;
const REPLY_MS: u64 = 1000;
/// A reply can go missing just after the earbuds go into the case.
const ATTEMPTS: usize = 2;
const COMMAND_PAGE: u16 = 0xff04;
const OFF: &str = "headset is off";

/// INZONE H5 (0ebf) and H9 II (0fa8) take the same request on their own dongles and answer with one
/// battery:
///   02 <len> 04 FF 0B 00 96 C3 14 04 10 <tid lo> <tid hi> <charger> <level> <sum>
/// level 0xFF when the headset is off (HeadsetControl sony_inzone_h5 / h9_ii and getSonyBattery; an
/// H5 reply seen by HaloBattery: 02 0e 04 ff 0b 00 96 c3 14 04 10 02 01 00 32 b6 = 50 %). The sum
/// covers bytes 5 to <len>, as the Buds' does. HeadsetControl names 0xFF04/0x0002 for the H5,
/// HaloBattery 0x0001: both are tried.
const HEADSETS: [u16; 2] = [0x0ebf, 0x0fa8];

pub struct Inzone;

/// The low byte of the sum (JS `reduce((a, b) => a + b, 0) & 0xff`).
fn low_byte(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b))
}

/// The battery GET for transaction `tid`, padded to 64 bytes. The checksum covers bytes 6 on.
pub fn request(tid: u16) -> Vec<u8> {
    let mut body = REQUEST_HEAD.to_vec();
    body.push((tid & 0xff) as u8);
    body.push((tid >> 8) as u8);
    let sum = low_byte(&body[6..]);
    body.push(sum);
    pad(&body, REQUEST_LENGTH)
}

/// A part's level: 0-100, anything else (0xFF) is "not reported".
fn level(value: u8) -> Option<u8> {
    (value <= 100).then_some(value)
}

/// `{ left, right, case }` from our reply to this TID, or `None` for any other frame.
pub fn parse_reply(frame: &[u8], tid: u16) -> Option<Parts> {
    if frame.len() < REPLY_LENGTH || frame[0] != REPORT_ID {
        return None;
    }
    if frame[9] != BATTERY_EVENT || frame[10] != GET_ANSWER {
        return None;
    }
    if frame[11] != (tid & 0xff) as u8 || frame[12] != (tid >> 8) as u8 {
        return None;
    }
    if frame[19] != low_byte(&frame[5..19]) {
        return None;
    }
    Some(Parts { left: level(frame[14]), right: level(frame[16]), case: level(frame[18]) })
}

static TID_NEXT: Mutex<u16> = Mutex::new(FIRST_TID);

/// The next transaction id: counts up from 0x4000 and wraps from 0xFFFF to 1.
pub fn next_tid() -> u16 {
    let mut next = TID_NEXT.lock().unwrap_or_else(PoisonError::into_inner);
    let tid = *next;
    *next = if tid == u16::MAX { 1 } else { tid + 1 };
    tid
}

/// JS `_resetTid(value = FIRST_TID)`, for the tests.
#[cfg(test)]
fn reset_tid(value: u16) {
    *TID_NEXT.lock().unwrap_or_else(PoisonError::into_inner) = value;
}

/// An INZONE H5 / H9 II answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadsetAnswer {
    Level(Reading),
    /// Level 0xFF: the headset is off (JS `{ off: true }`).
    Off,
}

/// The H5 / H9 II answer to this TID, or `None` for any other frame.
pub fn parse_headset(frame: &[u8], tid: u16) -> Option<HeadsetAnswer> {
    if frame.len() < 16 || frame[0] != REPORT_ID {
        return None;
    }
    let len = frame[1] as usize;
    if len + 1 >= frame.len() {
        return None;
    }
    if frame[9] != BATTERY_EVENT || frame[10] != GET_ANSWER {
        return None;
    }
    if frame[11] != (tid & 0xff) as u8 || frame[12] != (tid >> 8) as u8 {
        return None;
    }
    // JS slice(5, len + 1) is empty when len + 1 < 5.
    if frame[len + 1] != low_byte(frame.get(5..len + 1).unwrap_or(&[])) {
        return None;
    }
    if frame[14] == 0xff {
        return Some(HeadsetAnswer::Off);
    }
    (frame[14] <= 100).then(|| HeadsetAnswer::Level(Reading::new(frame[14], frame[13] != 0)))
}

fn command_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == COMMAND_PAGE && c.usage == 0x0001)
}

/// 0xFF04/0x0001, then 0xFF04/0x0002, whichever the headset has.
fn headset_channels(d: &LogicalDevice) -> Vec<&Channel> {
    [0x0001u16, 0x0002]
        .iter()
        .filter_map(|usage| d.channels.iter().find(|c| c.usage_page == COMMAND_PAGE && c.usage == *usage))
        .collect()
}

fn is_headset(d: &LogicalDevice) -> bool {
    d.vendor_id == SONY && HEADSETS.contains(&d.product_id)
}

/// exchange.js `exchange`, behind a trait so the tests can script the device as the JS tests do.
trait Exchange {
    fn exchange<T>(
        &mut self,
        channel: &Channel,
        request: &[u8],
        accept: impl FnMut(&[u8]) -> Option<T>,
        timeout_ms: u64,
    ) -> Res<T>;
}

struct Live<'a>(&'a mut Hid);

impl Exchange for Live<'_> {
    fn exchange<T>(
        &mut self,
        channel: &Channel,
        request: &[u8],
        accept: impl FnMut(&[u8]) -> Option<T>,
        timeout_ms: u64,
    ) -> Res<T> {
        exchange::exchange(self.0, channel, request, accept, timeout_ms)
    }
}

fn is_timeout(message: &str) -> bool {
    message.starts_with("timeout")
}

/// H5 / H9 II: each collection is asked twice. Silence on a collection that took the request means
/// the headset is off; a request every collection refused is an error to show, not "off".
fn read_headset(x: &mut impl Exchange, d: &LogicalDevice) -> Res<Reading> {
    let mut silent = false; // a collection that took the request but got no answer
    let mut refused: Option<String> = None;
    for channel in headset_channels(d) {
        for _ in 0..ATTEMPTS {
            let tid = next_tid();
            let answer = match x.exchange(channel, &request(tid), |f| parse_headset(f, tid), REPLY_MS) {
                Ok(answer) => answer,
                Err(e) if is_timeout(&e) => {
                    silent = true;
                    continue;
                }
                Err(e) => {
                    refused = Some(e);
                    break; // this collection refuses the request: try the other one
                }
            };
            return match answer {
                HeadsetAnswer::Off => Err(OFF.into()),
                HeadsetAnswer::Level(reading) => Ok(reading),
            };
        }
    }
    match refused {
        Some(e) if !silent => Err(e),
        _ => Err(OFF.into()),
    }
}

/// The Buds: the card shows the lower earbud. With neither earbud reporting, or no reply at all (the
/// case is closed), the earbuds are treated as switched off, as the poller does for other headsets.
fn read_buds(x: &mut impl Exchange, d: &LogicalDevice) -> Res<Reading> {
    let channel = command_channel(d).ok_or_else(|| "no command channel".to_string())?;
    for _ in 0..ATTEMPTS {
        let tid = next_tid();
        let parts = match x.exchange(channel, &request(tid), |f| parse_reply(f, tid), REPLY_MS) {
            Ok(parts) => parts,
            Err(e) if is_timeout(&e) => continue,
            Err(e) => return Err(e),
        };
        let Some(capacity) = [parts.left, parts.right].into_iter().flatten().min() else {
            return Err(OFF.into());
        };
        // Charging can't be read. It is reported as false rather than unknown, because the poller
        // would otherwise guess it from a rising level, and the level jumps whenever the lower earbud
        // goes into the case.
        return Ok(Reading { capacity, charging: Some(false), voltage_mv: None, parts: Some(parts), model: None });
    }
    Err(OFF.into())
}

fn read(x: &mut impl Exchange, d: &LogicalDevice) -> Res<Reading> {
    if is_headset(d) {
        read_headset(x, d)
    } else {
        read_buds(x, d)
    }
}

impl Driver for Inzone {
    fn id(&self) -> &'static str {
        "inzone"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        if is_headset(d) {
            return !headset_channels(d).is_empty();
        }
        d.vendor_id == SONY && d.product_id == DONGLE && command_channel(d).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read(&mut Live(hid), d)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::sync::MutexGuard;

    use super::*;
    use crate::device::test_device;
    use crate::drivers;
    use crate::icons::icon_for;

    /// Tests that depend on the TID counter run one at a time (JS test files run in order).
    static TID_LOCK: Mutex<()> = Mutex::new(());

    fn tid_lock() -> MutexGuard<'static, ()> {
        TID_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ears in, TID 1: left 99, right 99, case 96 (captured on real hardware).
    const REPLY: [u8; 20] =
        [0x02, 0x12, 0x04, 0xff, 0x0f, 0x00, 0x96, 0xc3, 0x14, 0x04, 0x10, 0x01, 0x00, 0x00, 0x63, 0x00, 0x63, 0xff, 0x60, 0xa7];

    fn with_sum(f: &[u8]) -> Vec<u8> {
        let mut g = f.to_vec();
        g[19] = low_byte(&g[5..19]);
        g
    }

    fn reply_for(tid: u16, left: u8, right: u8, case: u8) -> Vec<u8> {
        let mut f = REPLY.to_vec();
        f[11] = (tid & 0xff) as u8;
        f[12] = (tid >> 8) as u8;
        f[14] = left;
        f[16] = right;
        f[18] = case;
        with_sum(&f)
    }

    fn reply(tid: u16) -> Vec<u8> {
        reply_for(tid, 0x63, 0x63, 0x60)
    }

    /// A device with channels given as (path, usage page, usage).
    fn device(vendor_id: u16, product_id: u16, channels: &[(&str, u16, u16)]) -> LogicalDevice {
        let mut d = test_device(vendor_id, product_id, "Hid Interface", &[]);
        d.channels = channels
            .iter()
            .map(|(path, page, usage)| Channel { path: CString::new(*path).unwrap(), usage_page: *page, usage: *usage, interface: -1 })
            .collect();
        d
    }

    fn buds() -> LogicalDevice {
        device(SONY, DONGLE, &[("p3", 0xff04, 0x0001), ("p1", 0xff13, 0x0001)])
    }

    fn h5() -> LogicalDevice {
        device(SONY, 0x0ebf, &[("h1", 0xff04, 0x0001), ("h2", 0xff04, 0x0002)])
    }

    /// What each exchange call does (the JS tests' scripts): frames fed to accept, a timeout, or an
    /// error. Calls past the end of the script time out.
    enum Step {
        Frames(Vec<Vec<u8>>),
        Timeout,
        Fail(&'static str),
    }

    struct Call {
        path: String,
        request: Vec<u8>,
        timeout_ms: u64,
    }

    struct Script {
        steps: Vec<Step>,
        calls: Vec<Call>,
    }

    impl Exchange for Script {
        fn exchange<T>(
            &mut self,
            channel: &Channel,
            request: &[u8],
            mut accept: impl FnMut(&[u8]) -> Option<T>,
            timeout_ms: u64,
        ) -> Res<T> {
            self.calls.push(Call { path: channel.path_str(), request: request.to_vec(), timeout_ms });
            match self.steps.get(self.calls.len() - 1) {
                Some(Step::Fail(message)) => Err(message.to_string()),
                Some(Step::Frames(frames)) => {
                    for f in frames {
                        if let Some(result) = accept(f) {
                            return Ok(result);
                        }
                    }
                    Err(exchange::TIMEOUT.into())
                }
                Some(Step::Timeout) | None => Err(exchange::TIMEOUT.into()),
            }
        }
    }

    /// JS withScript: TIDs start at 1, as in the captured reply.
    fn with_script(steps: Vec<Step>, f: impl FnOnce(&mut Script)) {
        let _lock = tid_lock();
        reset_tid(1);
        let mut script = Script { steps, calls: Vec::new() };
        f(&mut script);
        reset_tid(FIRST_TID);
    }

    #[test]
    fn the_battery_request_for_tid_1_matches_the_capture() {
        let r = request(1);
        assert_eq!(r.len(), 64);
        assert_eq!(r[..14], [0x02, 0x0c, 0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01, 0x01, 0x00, 0xa0]);
        assert!(r[14..].iter().all(|b| *b == 0));
    }

    #[test]
    fn the_tid_goes_in_little_endian_and_changes_the_checksum() {
        let r = request(0x4001);
        let sum = (0x96u32 + 0xc3 + 0x41 + 0x04 + 0x01 + 0x01 + 0x40) & 0xff;
        assert_eq!(r[11..14], [0x01, 0x40, sum as u8]);
    }

    #[test]
    fn the_captured_reply_reads_left_99_right_99_case_96() {
        assert_eq!(parse_reply(&REPLY, 1), Some(Parts { left: Some(99), right: Some(99), case: Some(96) }));
    }

    #[test]
    fn an_unreported_part_is_none() {
        let mut f = REPLY.to_vec();
        f[16] = 0xff;
        assert_eq!(parse_reply(&with_sum(&f), 1), Some(Parts { left: Some(99), right: None, case: Some(96) }));
    }

    #[test]
    fn a_level_above_100_that_is_not_0xff_counts_as_unreported() {
        let mut f = REPLY.to_vec();
        f[14] = 0x65;
        assert_eq!(parse_reply(&with_sum(&f), 1).unwrap().left, None);
    }

    #[test]
    fn frames_that_are_not_our_battery_reply_are_skipped() {
        assert_eq!(parse_reply(&REPLY, 2), None, "other TID");
        let mut ev = REPLY.to_vec();
        ev[9] = 0x01;
        assert_eq!(parse_reply(&with_sum(&ev), 1), None, "other event");
        let mut ty = REPLY.to_vec();
        ty[10] = 0x20;
        assert_eq!(parse_reply(&with_sum(&ty), 1), None, "notification type");
        let mut bad = REPLY.to_vec();
        bad[19] = 0x00;
        assert_eq!(parse_reply(&bad, 1), None, "bad checksum");
        assert_eq!(parse_reply(&REPLY[..19], 1), None, "short frame");
        let mut id = REPLY.to_vec();
        id[0] = 0x07;
        assert_eq!(parse_reply(&id, 1), None, "other report id");
        assert_eq!(parse_reply(&[], 1), None, "empty frame");
    }

    #[test]
    fn tids_count_up_from_0x4000_and_wrap_from_0xffff_to_1() {
        let _lock = tid_lock();
        reset_tid(FIRST_TID);
        assert_eq!(next_tid(), 0x4000);
        assert_eq!(next_tid(), 0x4001);
        reset_tid(0xffff);
        assert_eq!(next_tid(), 0xffff);
        assert_eq!(next_tid(), 1);
        reset_tid(FIRST_TID);
    }

    #[test]
    fn matches_the_dongle_by_id_and_command_collection_only() {
        assert!(Inzone.matches(&buds()));
        let mut no_command = buds();
        no_command.channels.remove(0);
        assert!(!Inzone.matches(&no_command));
        let mut other = buds();
        other.product_id = 0x0ce6;
        assert!(!Inzone.matches(&other));
    }

    #[test]
    fn the_driver_list_picks_inzone_for_the_buds_and_playstation_for_a_dualsense() {
        assert_eq!(drivers::detect(&buds()).map(|d| d.id()), Some("inzone"));
        let dualsense = device(SONY, 0x0ce6, &[("d", 0x0001, 0x0005)]);
        assert_eq!(drivers::detect(&dualsense).map(|d| d.id()), Some("playstation"));
    }

    #[test]
    fn reads_the_captured_reply_after_skipping_a_reply_to_inzone_hub() {
        let hub = reply(2);
        with_script(vec![Step::Frames(vec![hub, REPLY.to_vec()])], |s| {
            let reading = read(s, &buds()).unwrap();
            assert_eq!(
                reading,
                Reading {
                    capacity: 99,
                    charging: Some(false),
                    voltage_mv: None,
                    parts: Some(Parts { left: Some(99), right: Some(99), case: Some(96) }),
                    model: None,
                }
            );
            assert_eq!(s.calls.len(), 1);
            assert_eq!(s.calls[0].path, "p3");
            assert_eq!(s.calls[0].timeout_ms, 1000);
            assert_eq!(s.calls[0].request, request(1));
        });
    }

    #[test]
    fn the_card_shows_the_lower_earbud() {
        with_script(vec![Step::Frames(vec![reply_for(1, 0x63, 0x50, 0x60)])], |s| {
            assert_eq!(read(s, &buds()).unwrap().capacity, 80);
        });
    }

    #[test]
    fn one_earbud_reported_is_enough() {
        with_script(vec![Step::Frames(vec![reply_for(1, 0x63, 0xff, 0x60)])], |s| {
            let reading = read(s, &buds()).unwrap();
            assert_eq!(reading.capacity, 99);
            assert_eq!(reading.parts.unwrap().right, None);
        });
    }

    #[test]
    fn no_earbud_reported_means_the_headset_is_off() {
        with_script(vec![Step::Frames(vec![reply_for(1, 0xff, 0xff, 0x60)])], |s| {
            assert_eq!(read(s, &buds()), Err("headset is off".to_string()));
        });
    }

    #[test]
    fn a_missed_reply_is_asked_again_with_a_new_tid() {
        with_script(vec![Step::Timeout, Step::Frames(vec![reply(2)])], |s| {
            assert_eq!(read(s, &buds()).unwrap().capacity, 99);
            assert_eq!(s.calls.len(), 2);
            assert_ne!(s.calls[0].request[11..13], s.calls[1].request[11..13]);
        });
    }

    #[test]
    fn two_missed_replies_mean_the_headset_is_off() {
        with_script(vec![Step::Timeout, Step::Timeout], |s| {
            assert_eq!(read(s, &buds()), Err("headset is off".to_string()));
            assert_eq!(s.calls.len(), 2);
        });
    }

    #[test]
    fn a_failed_write_is_reported_as_it_is() {
        with_script(vec![Step::Fail("could not write")], |s| {
            assert_eq!(read(s, &buds()), Err("could not write".to_string()));
            assert_eq!(s.calls.len(), 1);
        });
    }

    /// The poller guesses charging from a rising level when a reading says unknown. The card follows
    /// the lower earbud, so putting that earbud in the case makes the level jump to the other one,
    /// which must not read as charging.
    #[test]
    fn a_jump_to_the_other_earbud_is_never_left_to_be_guessed_as_charging() {
        let steps = vec![Step::Frames(vec![reply_for(1, 0x32, 0x63, 0x60)]), Step::Frames(vec![reply_for(2, 0xff, 0x63, 0x60)])];
        with_script(steps, |s| {
            let before = read(s, &buds()).unwrap();
            let after = read(s, &buds()).unwrap();
            assert_eq!([before.capacity, after.capacity], [50, 99]);
            assert_eq!(before.charging, Some(false));
            assert_eq!(after.charging, Some(false));
        });
    }

    /// The dongle calls itself "Hid Interface", so the icon comes from the driver, as for MCHOSE and
    /// Audeze.
    #[test]
    fn the_buds_get_the_headset_icon_whatever_the_dongle_calls_itself() {
        assert_eq!(icon_for("Hid Interface", "inzone"), "headset");
        assert_eq!(icon_for("Hid Interface", ""), "plug");
        assert_eq!(icon_for("Wireless Controller", "playstation"), "controller");
    }

    #[test]
    fn h5_a_request_both_collections_refuse_is_an_error_not_the_headset_being_off() {
        with_script(vec![Step::Fail("Cannot write to hid device"), Step::Fail("Cannot write to hid device")], |s| {
            assert_eq!(read(s, &h5()), Err("Cannot write to hid device".to_string()));
            assert_eq!(s.calls.len(), 2);
            assert_eq!([s.calls[0].path.as_str(), s.calls[1].path.as_str()], ["h1", "h2"]);
        });
    }

    #[test]
    fn h5_silence_on_a_collection_that_took_the_request_is_the_headset_being_off() {
        with_script(vec![Step::Fail("Cannot write to hid device"), Step::Timeout, Step::Timeout], |s| {
            assert_eq!(read(s, &h5()), Err("headset is off".to_string()));
            assert_eq!(s.calls.len(), 3);
        });
    }

    /// The H5 reply HaloBattery saw, padded to 64 bytes as it arrives.
    const H5_REPLY: [u8; 16] = [0x02, 0x0e, 0x04, 0xff, 0x0b, 0x00, 0x96, 0xc3, 0x14, 0x04, 0x10, 0x02, 0x01, 0x00, 0x32, 0xb6];

    #[test]
    fn inzone_h5_and_h9_ii_one_battery_the_generic_checksum_0xff_when_off() {
        let frame = pad(&H5_REPLY, 64);
        assert_eq!(parse_headset(&frame, 0x0102), Some(HeadsetAnswer::Level(Reading::new(50, false))));
        assert_eq!(parse_headset(&frame, 0x0103), None);
        let mut off = H5_REPLY;
        off[14] = 0xff;
        off[15] = 0xb6u8.wrapping_sub(0x32).wrapping_add(0xff);
        assert_eq!(parse_headset(&pad(&off, 64), 0x0102), Some(HeadsetAnswer::Off));
        let detect = |product_id, usage| drivers::detect(&device(SONY, product_id, &[("c", 0xff04, usage)])).map(|d| d.id());
        assert_eq!(detect(0x0ebf, 0x0002), Some("inzone"));
        assert_eq!(detect(0x0fa8, 0x0001), Some("inzone"));
        assert_ne!(detect(0x0ce6, 0x0001), Some("inzone"));
    }

    #[test]
    fn h5_charger_byte_and_levels_above_100() {
        let mut f = H5_REPLY;
        f[13] = 0x01; // on the charger
        f[15] = f[15].wrapping_add(1);
        assert_eq!(parse_headset(&pad(&f, 64), 0x0102), Some(HeadsetAnswer::Level(Reading::new(50, true))));
        let mut high = H5_REPLY;
        high[14] = 0x65;
        high[15] = high[15].wrapping_add(0x65 - 0x32);
        assert_eq!(parse_headset(&pad(&high, 64), 0x0102), None);
    }

    #[test]
    fn h5_frames_with_a_length_past_the_end_are_skipped_without_panicking() {
        // Exactly 16 bytes: <len> + 1 = 15 is the last byte, so this one parses...
        assert!(parse_headset(&H5_REPLY, 0x0102).is_some());
        // ...but a length that points at or past the end does not.
        let mut long = H5_REPLY;
        long[1] = 0x0f;
        assert_eq!(parse_headset(&long, 0x0102), None);
        long[1] = 0xff;
        assert_eq!(parse_headset(&pad(&long, 64), 0x0102), None);
        assert_eq!(parse_headset(&H5_REPLY[..15], 0x0102), None, "short frame");
        assert_eq!(parse_headset(&[], 0x0102), None, "empty frame");
        // A length below 4 sums nothing (JS slice(5, 2) is empty), so the checksum byte must be 0.
        let mut tiny = pad(&H5_REPLY, 64);
        tiny[1] = 0x01;
        tiny[2] = 0x00;
        assert_eq!(parse_headset(&tiny, 0x0102), Some(HeadsetAnswer::Level(Reading::new(50, false))));
    }

    #[test]
    fn h5_answers_on_the_second_collection_when_the_first_refuses() {
        let mut answer = pad(&H5_REPLY, 64);
        answer[11] = 0x02; // TID 2: the first call used TID 1
        answer[12] = 0x00;
        answer[15] = answer[15].wrapping_sub(0x01);
        with_script(vec![Step::Fail("Cannot write to hid device"), Step::Frames(vec![answer])], |s| {
            assert_eq!(read(s, &h5()), Ok(Reading::new(50, false)));
            assert_eq!(s.calls[1].path, "h2");
        });
    }

    #[test]
    fn h5_off_answer_is_the_headset_being_off() {
        let mut off = pad(&H5_REPLY, 64);
        off[11] = 0x01;
        off[12] = 0x00;
        off[14] = 0xff;
        off[15] = low_byte(&off[5..15]);
        with_script(vec![Step::Frames(vec![off])], |s| {
            assert_eq!(read(s, &h5()), Err("headset is off".to_string()));
            assert_eq!(s.calls.len(), 1);
        });
    }

    #[test]
    fn headsets_need_one_of_their_command_collections() {
        let none = device(SONY, 0x0ebf, &[("x", 0xff13, 0x0001)]);
        assert!(!Inzone.matches(&none));
        assert!(Inzone.matches(&device(SONY, 0x0fa8, &[("x", 0xff04, 0x0002)])));
        // Usage 0x0001 is tried first, whatever order Windows lists the collections in.
        let swapped = device(SONY, 0x0ebf, &[("h2", 0xff04, 0x0002), ("h1", 0xff04, 0x0001)]);
        let order: Vec<String> = headset_channels(&swapped).iter().map(|c| c.path_str()).collect();
        assert_eq!(order, ["h1", "h2"]);
    }
}
