//! Calibrated driver for devices with no known protocol: the port of
//! src/main/hid/drivers/generic.js and src/main/hid/scale.js (upgrade-electron branch).
//!
//! A profile, produced by the in-app calibration wizard (Discover screen, see inspector.rs), tells
//! exactly how to turn one raw byte into a battery percentage ([`Profile`], saved as JSON):
//!   usagePage, usage   the collection to talk to (`usage` is absent in older profiles)
//!   reportKind         "feature" or "input" (anything but "feature" reads input reports)
//!   reportId           the report the value is in
//!   readLength         bytes to request for feature reads
//!   trigger            bytes to write before listening (input mode only), or null
//!   byteOffset         index into the raw report (report id included at [0])
//!   scaleMin, scaleMax the raw values that mean 0% and 100%
//!
//! The device says nothing about charging, so readings carry `charging: None` (JS `null`) and the
//! poller infers it.
//!
//! generic.js has no `matches`: it is never detected, only chosen by id for calibrated cards and
//! for driver ids this build doesn't know (drivers/index.js `driverById`, here `drivers::by_id`).

use std::ffi::CStr;
use std::time::Instant;

use super::exchange::js_round;
use super::{listen, Driver};
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

/// How long input mode waits for the calibrated report (hid-client.js allows a generic read 12 s).
const INPUT_TIMEOUT_MS: u64 = 8000;
const READ_SLICE_MS: i32 = 100;

/// What generic.js throws for a card that has no profile: it reads `profile.usagePage` first, and
/// hid-client.js passes a missing profile as `null`. Kept word for word, as the user sees it.
const NO_PROFILE: &str = "Cannot read properties of null (reading 'usagePage')";
/// node-hid's error for a feature read of 0 bytes, which it refuses before asking the device.
const ZERO_LENGTH: &str = "Length parameter cannot be zero in getFeatureReport";

pub struct Generic;

/// scale.js `toPercent`: a raw value onto 0-100 across the calibrated range, rounded like JS
/// `Math.round`. A degenerate range (scaleMin == scaleMax) passes the raw value through, clamped.
///
/// The division comes before the multiplication, as in the JS: 23 on 0..40 is 57.49999... there,
/// so 57, where `23 * 100 / 40` would give 57.5 and round to 58 (exchange::scale does that).
pub fn to_percent(raw: f64, profile: &Profile) -> u8 {
    let (min, max) = (profile.scale_min, profile.scale_max);
    if max == min {
        return raw.clamp(0.0, 100.0) as u8;
    }
    let pct = ((raw - min) / (max - min)) * 100.0;
    js_round(pct).clamp(0.0, 100.0) as u8
}

/// scale.js `frameToReading`: a raw report to a reading, or `None` when the report can't be
/// trusted. A report too short to contain the calibrated byte would give NaN in the JS, and an
/// all-zero payload (everything after the report id) is a device saying "not ready", not a battery
/// at 0%.
pub fn frame_to_reading(frame: &[u8], profile: &Profile) -> Option<Reading> {
    let raw = *frame.get(profile.byte_offset)?;
    if frame.iter().skip(1).all(|&b| b == 0) {
        return None;
    }
    Some(Reading::level(to_percent(f64::from(raw), profile)))
}

/// generic.js `matching`: a reading from a frame of the calibrated report, `None` for any other.
fn matching(frame: &[u8], profile: &Profile) -> Option<Reading> {
    if frame.first() != Some(&profile.report_id) {
        return None;
    }
    frame_to_reading(frame, profile)
}

/// The calls the read makes on hid.rs's [`Hid`] (session.js in the JS), plus a clock, so the read
/// can be tested against a scripted device.
trait Session: listen::Ears {
    /// node-hid's own `dev.write` (generic.js writes the trigger on the handle, not through
    /// session.js): a refused write leaves the handle open.
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize>;
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>>;
    fn drop_handle(&mut self, path: &CStr);
    /// Milliseconds on a monotonic clock (JS `Date.now()` for the deadline).
    fn now_ms(&mut self) -> u64;
}

/// The real device: [`Hid`] and the system clock.
struct Live<'h> {
    hid: &'h mut Hid,
    started: Instant,
}

impl listen::Ears for Live<'_> {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        self.hid.acquire(path)
    }
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        self.hid.read_queued(path)
    }
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        self.hid.read(path, timeout_ms)
    }
}

impl Session for Live<'_> {
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        self.hid.write_keeping_handle(path, bytes)
    }
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        self.hid.get_feature_report(path, report_id, length)
    }
    fn drop_handle(&mut self, path: &CStr) {
        self.hid.drop_handle(path)
    }
    fn now_ms(&mut self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
}

const TIMEOUT: &str = "timeout waiting for device response";

/// generic.js `readInput`. The scan that made the profile heard every channel, so all collections with the
/// profile's page and usage are heard here too, not only the first (issue #466; upgrade-electron ea694f7).
fn read_input<S: Session>(s: &mut S, device: &LogicalDevice, channel: &Channel, profile: &Profile) -> Res<Reading> {
    let twins = device.channels.iter().filter(|c| c.usage_page == channel.usage_page && c.usage == channel.usage);
    let mut heard = listen::open(s, std::iter::once(channel).chain(twins).map(|c| c.path.as_c_str()))?;
    let parse = |frame: &[u8]| matching(frame, profile);
    // The handles stay open between polls, so a frame broadcast since the last one is waiting.
    // The newest one counts.
    if let Some(reading) = listen::queued(s, &mut heard, parse)? {
        return Ok(reading);
    }

    // Optionally nudge the device, then wait. Many wireless devices broadcast the frame on their
    // own and reject writes ("Cannot write to hid device"), so a failed trigger must NOT abort the
    // read. It goes out again on the next poll: the handle stays open either way.
    if let Some(trigger) = &profile.trigger {
        for path in &heard {
            let _ = s.write(path, trigger);
        }
    }

    let deadline = s.now_ms() + INPUT_TIMEOUT_MS;
    while s.now_ms() < deadline {
        if let Some(reading) = listen::next(s, &mut heard, parse, READ_SLICE_MS)? {
            return Ok(reading);
        }
    }
    Err(TIMEOUT.into())
}

/// generic.js `readBattery`.
fn read_with<S: Session>(s: &mut S, device: &LogicalDevice, profile: Option<&Profile>) -> Res<Reading> {
    let profile = profile.ok_or_else(|| NO_PROFILE.to_string())?;
    let channel = device
        .find_channel(profile.usage_page, profile.usage)
        .ok_or_else(|| "calibrated channel not present on this device".to_string())?;
    if profile.report_kind != "feature" {
        return read_input(s, device, channel, profile);
    }
    let path = channel.path.as_c_str();
    s.acquire(path)?;

    // node-hid refuses a 0-byte feature read before asking the device, and session.js drops the
    // handle on any feature failure. Only a hand-edited profile has no readLength.
    if profile.read_length == 0 {
        s.drop_handle(path);
        return Err(ZERO_LENGTH.into());
    }
    let report = s.get_feature_report(path, profile.report_id, profile.read_length)?;
    frame_to_reading(&report, profile).ok_or_else(|| "waiting for device to report".to_string())
}

impl Driver for Generic {
    fn id(&self) -> &'static str {
        "generic"
    }

    /// Never detected (see the module docs).
    fn matches(&self, _device: &LogicalDevice) -> bool {
        false
    }

    fn read_battery(&self, hid: &mut Hid, device: &LogicalDevice, profile: Option<&Profile>) -> Res<Reading> {
        let mut live = Live { hid, started: Instant::now() };
        read_with(&mut live, device, profile)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::listen::Ears;
    use super::*;
    use crate::device::test_device;
    use crate::hid::{ERR_GET_FEATURE, ERR_READ, ERR_WRITE};

    /// A scripted device, like the FakeDevice in test/hid-session.test.js: `reads` holds what each
    /// read returns (a frame or an error); when it runs out, reads time out with no data. A timed
    /// read moves the clock on by its timeout.
    #[derive(Default)]
    struct Fake {
        reads: VecDeque<Res<Vec<u8>>>,
        feature: Option<Res<Vec<u8>>>,
        write_error: bool,
        writes: Vec<Vec<u8>>,
        feature_calls: Vec<(u8, usize)>,
        acquired: Vec<String>,
        drops: usize,
        clock: u64,
    }

    impl Ears for Fake {
        fn acquire(&mut self, path: &CStr) -> Res<()> {
            self.acquired.push(path.to_string_lossy().into_owned());
            Ok(())
        }
        // As hid.rs does it: zero-timeout reads until one comes back empty, at most 64.
        fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
            let mut frames = Vec::new();
            while frames.len() < 64 {
                let frame = self.read(path, 0)?;
                if frame.is_empty() {
                    break;
                }
                frames.push(frame);
            }
            Ok(frames)
        }
        fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            self.clock += timeout_ms as u64;
            self.reads.pop_front().unwrap_or(Ok(Vec::new()))
        }
    }

    impl Session for Fake {
        fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.writes.push(bytes.to_vec());
            if self.write_error {
                Err(ERR_WRITE.into())
            } else {
                Ok(bytes.len())
            }
        }
        fn get_feature_report(&mut self, _path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
            self.feature_calls.push((report_id, length));
            self.feature.clone().expect("no feature report scripted")
        }
        fn drop_handle(&mut self, _path: &CStr) {
            self.drops += 1;
        }
        fn now_ms(&mut self) -> u64 {
            self.clock
        }
    }

    /// test/hid-session.test.js `inputProfile`.
    fn input_profile() -> Profile {
        Profile {
            usage_page: 0xff02,
            usage: Some(2),
            report_kind: "input".into(),
            report_id: 5,
            read_length: 0,
            trigger: None,
            byte_offset: 2,
            scale_min: 0.0,
            scale_max: 100.0,
        }
    }

    fn feature_profile() -> Profile {
        Profile { report_kind: "feature".into(), read_length: 8, byte_offset: 6, ..input_profile() }
    }

    /// Only the scale matters to toPercent (test/drivers.test.js passes `{ scaleMin, scaleMax }`).
    fn scaled(scale_min: f64, scale_max: f64) -> Profile {
        Profile { scale_min, scale_max, ..input_profile() }
    }

    /// The test's `mouse()`: one collection on 0xFF02, usage 2.
    fn mouse() -> LogicalDevice {
        test_device(0x3554, 0xf58a, "mouse", &[(0xff02, 2)])
    }

    fn frames(list: &[&[u8]]) -> VecDeque<Res<Vec<u8>>> {
        list.iter().map(|f| Ok(f.to_vec())).collect()
    }

    fn read(fake: &mut Fake, device: &LogicalDevice, profile: &Profile) -> Res<Reading> {
        read_with(fake, device, Some(profile))
    }

    // ---- test/drivers.test.js: calibrated (generic) scaling ----

    #[test]
    fn to_percent_maps_a_raw_byte_across_the_calibrated_range() {
        let profile = scaled(0.0, 200.0);
        assert_eq!(to_percent(0.0, &profile), 0);
        assert_eq!(to_percent(100.0, &profile), 50);
        assert_eq!(to_percent(200.0, &profile), 100);
    }

    #[test]
    fn to_percent_handles_a_non_zero_scale_min() {
        assert_eq!(to_percent(150.0, &scaled(100.0, 200.0)), 50);
    }

    #[test]
    fn to_percent_clamps_values_outside_the_calibrated_range() {
        let profile = scaled(0.0, 100.0);
        assert_eq!(to_percent(-5.0, &profile), 0);
        assert_eq!(to_percent(255.0, &profile), 100);
    }

    #[test]
    fn to_percent_falls_back_to_a_clamped_passthrough_when_the_range_is_degenerate() {
        let profile = scaled(50.0, 50.0);
        assert_eq!(to_percent(42.0, &profile), 42);
        assert_eq!(to_percent(160.0, &profile), 100);
    }

    #[test]
    fn to_percent_rounds_to_a_whole_percent() {
        assert_eq!(to_percent(1.0, &scaled(0.0, 3.0)), 33);
    }

    // ---- beyond the JS tests ----

    #[test]
    fn to_percent_divides_first_like_the_js() {
        // JS: Math.round((23 / 40) * 100) = Math.round(57.49999999999999) = 57; 23 * 100 / 40 = 57.5.
        assert_eq!(to_percent(23.0, &scaled(0.0, 40.0)), 57);
        // (29 / 200) * 100 = 14.499999999999998 in JS.
        assert_eq!(to_percent(29.0, &scaled(0.0, 200.0)), 14);
        // A true half rounds up, as Math.round does: 1 / 8 * 100 = 12.5.
        assert_eq!(to_percent(1.0, &scaled(0.0, 8.0)), 13);
        // A wizard profile from "the app shows 80%" for a raw 200: scaleMax = round(200 * 100 / 80) = 250.
        assert_eq!(to_percent(200.0, &scaled(0.0, 250.0)), 80);
        // An inverted range works too (raw falls as the battery drains... or rises).
        assert_eq!(to_percent(25.0, &scaled(100.0, 0.0)), 75);
    }

    #[test]
    fn frame_to_reading_needs_the_byte_and_a_non_zero_payload() {
        let profile = Profile { byte_offset: 2, ..scaled(0.0, 100.0) };
        assert_eq!(frame_to_reading(&[5, 1, 80], &profile), Some(Reading::level(80)));
        assert_eq!(frame_to_reading(&[5, 1], &profile), None, "too short: no reading, not NaN");
        assert_eq!(frame_to_reading(&[], &profile), None);
        assert_eq!(frame_to_reading(&[5, 0, 0], &profile), None, "all-zero payload is 'not ready'");
        // Only the bytes after the report id count: a zero report id with a payload is fine.
        assert_eq!(frame_to_reading(&[0, 0, 40], &profile), Some(Reading::level(40)));
        // Offset 0 is the report id itself; with nothing after it the report is empty.
        let at_id = Profile { byte_offset: 0, ..scaled(0.0, 100.0) };
        assert_eq!(frame_to_reading(&[60], &at_id), None);
        assert_eq!(frame_to_reading(&[60, 1], &at_id), Some(Reading::level(60)));
        // The device says nothing about charging (JS charging: null, voltageMv: null).
        let r = frame_to_reading(&[5, 1, 80], &profile).unwrap();
        assert_eq!((r.charging, r.voltage_mv), (None, None));
    }

    // ---- test/hid-session.test.js: generic ----

    #[test]
    fn uses_the_newest_frame_broadcast_since_the_last_poll() {
        let mut fake = Fake { reads: frames(&[&[5, 1, 80], &[9, 1, 11], &[5, 1, 78]]), ..Fake::default() };
        assert_eq!(read(&mut fake, &mouse(), &input_profile()).unwrap().capacity, 78);
        assert_eq!(fake.drops, 0);
        assert!(fake.writes.is_empty());
    }

    #[test]
    fn a_rejected_trigger_write_does_not_abort_listening() {
        let mut fake = Fake { reads: frames(&[&[], &[], &[5, 1, 60]]), write_error: true, ..Fake::default() };
        let profile = Profile { trigger: Some(vec![0, 0]), ..input_profile() };
        assert_eq!(read(&mut fake, &mouse(), &profile).unwrap().capacity, 60);
        assert_eq!(fake.writes, vec![vec![0, 0]]);
    }

    #[test]
    fn an_all_zero_frame_is_not_reported_as_0_percent() {
        let mut fake = Fake { reads: frames(&[&[5, 0, 0], &[], &[5, 1, 55]]), ..Fake::default() };
        assert_eq!(read(&mut fake, &mouse(), &input_profile()).unwrap().capacity, 55);
    }

    #[test]
    fn a_feature_report_too_short_for_the_profile_gives_no_reading_not_nan() {
        let profile = feature_profile();
        let mut fake = Fake { feature: Some(Ok(vec![5, 1])), ..Fake::default() };
        assert_eq!(read(&mut fake, &mouse(), &profile), Err("waiting for device to report".into()));
        fake.feature = Some(Ok(vec![5, 1, 0, 0, 0, 0, 72]));
        assert_eq!(read(&mut fake, &mouse(), &profile).unwrap().capacity, 72);
        assert_eq!(fake.feature_calls, vec![(5, 8), (5, 8)], "report id and readLength as calibrated");
        assert!(fake.reads.is_empty() && fake.writes.is_empty());
    }

    #[test]
    fn find_channel_tells_apart_collections_on_the_same_usage_page() {
        let device = test_device(1, 2, "x", &[(1, 6), (1, 128), (1, 2)]); // keyboard, system, mouse
        let on = |usage_page, usage| {
            let mut fake = Fake { feature: Some(Ok(vec![5, 1, 0, 0, 0, 0, 50])), ..Fake::default() };
            let profile = Profile { usage_page, usage, ..feature_profile() };
            read(&mut fake, &device, &profile).map(|_| fake.acquired.concat())
        };
        assert_eq!(on(1, Some(128)), Ok("p1".into()));
        assert_eq!(on(1, None), Ok("p0".into()), "older profiles keep working");
        assert_eq!(on(2, None), Err("calibrated channel not present on this device".into()));
    }

    #[test]
    fn a_failed_feature_report_fails_the_read_and_the_next_poll_reads_again() {
        // In the JS the drop itself is session.js's; here hid.rs's get_feature_report drops the
        // handle. What the driver must do is pass the error on unchanged: the poller reads "could
        // not get feature report" as a stale path.
        let profile = feature_profile();
        let mut fake = Fake { feature: Some(Err(ERR_GET_FEATURE.into())), ..Fake::default() };
        assert_eq!(read(&mut fake, &mouse(), &profile), Err(ERR_GET_FEATURE.into()));
        fake.feature = Some(Ok(vec![5, 1, 0, 0, 0, 0, 44]));
        assert_eq!(read(&mut fake, &mouse(), &profile).unwrap().capacity, 44);
    }

    // ---- test/check-1223.test.js: two collections with the same page and usage (#466) ----

    /// A receiver with several collections: what each one's reads give (an empty frame: nothing yet).
    #[derive(Default)]
    struct Receiver {
        reads: Vec<VecDeque<Vec<u8>>>,
        no_open: Option<usize>,
        broken: Vec<usize>,
        acquired: Vec<usize>,
        written: Vec<usize>,
        clock: u64,
    }

    /// Collection "p1" is number 1.
    fn number(path: &CStr) -> usize {
        path.to_str().unwrap()[1..].parse().unwrap()
    }

    impl Ears for Receiver {
        fn acquire(&mut self, path: &CStr) -> Res<()> {
            self.acquired.push(number(path));
            if self.no_open == Some(number(path)) { Err("cannot open device".into()) } else { Ok(()) }
        }
        fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
            let frame = self.read(path, 0)?;
            Ok(if frame.is_empty() { Vec::new() } else { vec![frame] })
        }
        fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            self.clock += timeout_ms as u64;
            if self.broken.contains(&number(path)) {
                return Err(ERR_READ.into());
            }
            Ok(self.reads.get_mut(number(path)).and_then(VecDeque::pop_front).unwrap_or_default())
        }
    }

    impl Session for Receiver {
        fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.written.push(number(path));
            Ok(bytes.len())
        }
        fn get_feature_report(&mut self, _path: &CStr, _report_id: u8, _length: usize) -> Res<Vec<u8>> {
            unreachable!("an input profile")
        }
        fn drop_handle(&mut self, _path: &CStr) {}
        fn now_ms(&mut self) -> u64 {
            self.clock
        }
    }

    #[test]
    fn every_collection_with_the_profiles_page_and_usage_is_heard() {
        // #466's own scan, the mouse at 99 %
        let scanned = || vec![0xbb, 0xb0, 0x51, 0x00, 0x19, 0x01, 0x63];
        let profile = Profile { usage_page: 0xff00, usage: Some(2), report_id: 0xbb, byte_offset: 6, ..input_profile() };
        let twice = test_device(0x24ae, 0x1205, "Rapoo Gaming Device", &[(0xff00, 2), (0xff00, 2), (0xff00, 0x0e)]);
        let read = |mut r: Receiver| (read_with(&mut r, &twice, Some(&profile)).map(|x| x.capacity), r);
        let on = |reads: &[&[Vec<u8>]]| Receiver { reads: reads.iter().map(|f| f.iter().cloned().collect()).collect(), ..Receiver::default() };

        assert_eq!(read(on(&[&[], &[scanned()]])).0, Ok(99), "waiting on the second one");
        assert_eq!(read(on(&[&[], &[vec![], scanned()]])).0, Ok(99), "sent while listening");
        // one that can't be opened or read doesn't spoil the other
        assert_eq!(read(Receiver { no_open: Some(1), ..on(&[&[vec![], scanned()]]) }).0, Ok(99));
        assert_eq!(read(Receiver { broken: vec![1], ..on(&[&[vec![], scanned()]]) }).0, Ok(99));
        assert_eq!(read(Receiver { broken: vec![0], ..on(&[&[], &[vec![], scanned()]]) }).0, Ok(99));
        assert_eq!(read(Receiver { broken: vec![0, 1], ..Receiver::default() }).0, Err(ERR_READ.into()));
        // another usage isn't the profile's
        let (reading, r) = read(on(&[&[scanned()], &[], &[vec![0xbb, 0xb0, 0x51, 0, 0x19, 1, 12]]]));
        assert_eq!((reading, r.acquired), (Ok(99), vec![0, 1]));
        // the trigger goes to each of them, and silence still ends after 8 s
        let nudged = Profile { trigger: Some(vec![0; 3]), ..profile.clone() };
        let mut silent = Receiver::default();
        assert_eq!(read_with(&mut silent, &twice, Some(&nudged)), Err(TIMEOUT.into()));
        assert_eq!((silent.written, silent.clock), (vec![0, 1], INPUT_TIMEOUT_MS));
    }

    // ---- beyond the JS tests ----

    #[test]
    fn input_mode_times_out_after_8_seconds_of_silence() {
        let mut fake = Fake { reads: frames(&[&[9, 1, 50]]), ..Fake::default() }; // another report only
        let profile = Profile { trigger: Some(vec![0; 3]), ..input_profile() };
        assert_eq!(read(&mut fake, &mouse(), &profile), Err("timeout waiting for device response".into()));
        assert_eq!(fake.clock, INPUT_TIMEOUT_MS, "100 ms slices until the deadline");
        assert_eq!(fake.writes, vec![vec![0; 3]], "the trigger goes out once, after the queue is read");
    }

    #[test]
    fn a_queued_frame_answers_without_the_trigger() {
        let mut fake = Fake { reads: frames(&[&[5, 1, 64]]), ..Fake::default() };
        let profile = Profile { trigger: Some(vec![0; 3]), ..input_profile() };
        assert_eq!(read(&mut fake, &mouse(), &profile).unwrap().capacity, 64);
        assert!(fake.writes.is_empty());
    }

    #[test]
    fn read_errors_pass_through() {
        let mut fake = Fake { reads: [Err(ERR_READ.to_string())].into(), ..Fake::default() };
        assert_eq!(read(&mut fake, &mouse(), &input_profile()), Err(ERR_READ.into()));
        let mut later = Fake { reads: [Ok(vec![]), Ok(vec![]), Err(ERR_READ.to_string())].into(), ..Fake::default() };
        assert_eq!(read(&mut later, &mouse(), &input_profile()), Err(ERR_READ.into()));
    }

    #[test]
    fn a_refused_trigger_goes_out_again_on_every_poll() {
        // As in the JS: the write is node-hid's own, which keeps the handle, so nothing is lost by
        // trying again, and a device that refused once may take it later.
        let profile = Profile { trigger: Some(vec![0; 4]), ..input_profile() };
        let mut fake = Fake { reads: frames(&[&[], &[5, 1, 70]]), write_error: true, ..Fake::default() };
        assert_eq!(read(&mut fake, &mouse(), &profile).unwrap().capacity, 70);
        fake.reads = frames(&[&[], &[5, 1, 69]]);
        assert_eq!(read(&mut fake, &mouse(), &profile).unwrap().capacity, 69);
        // A timeout doesn't stop it either.
        fake.reads = VecDeque::new();
        assert_eq!(read(&mut fake, &mouse(), &profile), Err(TIMEOUT.into()));
        fake.write_error = false;
        fake.reads = frames(&[&[], &[5, 1, 68]]);
        assert_eq!(read(&mut fake, &mouse(), &profile).unwrap().capacity, 68);
        assert_eq!(fake.writes, vec![vec![0; 4]; 4], "once per poll");
        assert_eq!(fake.drops, 0, "the driver never drops the handle over a trigger");
    }

    #[test]
    fn anything_but_feature_reads_input_reports() {
        for kind in ["input", "Feature", ""] {
            let mut fake = Fake { reads: frames(&[&[5, 1, 33]]), ..Fake::default() };
            let profile = Profile { report_kind: kind.into(), ..input_profile() };
            assert_eq!(read(&mut fake, &mouse(), &profile).unwrap().capacity, 33, "{kind:?}");
            assert!(fake.feature_calls.is_empty());
        }
    }

    #[test]
    fn a_feature_profile_without_a_length_is_refused_like_node_hid() {
        let profile = Profile { read_length: 0, ..feature_profile() };
        let mut fake = Fake::default();
        assert_eq!(read(&mut fake, &mouse(), &profile), Err(ZERO_LENGTH.into()));
        assert!(fake.feature_calls.is_empty(), "nothing is asked of the device");
        assert_eq!(fake.drops, 1, "session.js drops the handle on any feature failure");
    }

    #[test]
    fn a_card_without_a_profile_fails_with_the_js_text() {
        let mut fake = Fake::default();
        assert_eq!(read_with(&mut fake, &mouse(), None), Err(NO_PROFILE.into()));
        assert!(fake.acquired.is_empty());
    }

    #[test]
    fn profiles_saved_by_the_electron_app_load() {
        let json = r#"{"usagePage":65282,"usage":2,"reportKind":"input","reportId":5,"readLength":3,
            "trigger":[0,0,0],"byteOffset":2,"scaleMin":0,"scaleMax":100}"#;
        let profile: Profile = serde_json::from_str(json).unwrap();
        let mut fake = Fake { reads: frames(&[&[5, 1, 81]]), ..Fake::default() };
        assert_eq!(read(&mut fake, &mouse(), &profile).unwrap(), Reading::level(81));
        // An older profile: no usage, a feature report, no trigger.
        let old = r#"{"usagePage":65282,"reportKind":"feature","reportId":5,"readLength":8,
            "trigger":null,"byteOffset":6,"scaleMin":0,"scaleMax":200}"#;
        let profile: Profile = serde_json::from_str(old).unwrap();
        let mut fake = Fake { feature: Some(Ok(vec![5, 1, 0, 0, 0, 0, 150])), ..Fake::default() };
        assert_eq!(read(&mut fake, &mouse(), &profile).unwrap(), Reading::level(75));
    }

    #[test]
    fn generic_is_the_fallback_driver_and_is_never_detected() {
        assert_eq!(crate::drivers::by_id("generic").id(), "generic");
        assert!(!Generic.matches(&mouse()));
    }

    /// Live check on this PC's DualSense (054c:0ce6), with a profile on its status byte: input
    /// mode, no trigger, so nothing is sent to the controller. Compare with what the playstation
    /// driver reports (`cargo run -p hub-core --example scan`): status 0x17 is 75 % and charging.
    #[test]
    #[ignore = "needs the DualSense connected"]
    fn hardware_dualsense_status_byte() {
        let mut hid = Hid::new().unwrap();
        let Some(pad) = hid.list().unwrap().into_iter().find(|d| d.vendor_id == 0x054c && d.product_id == 0x0ce6)
        else {
            eprintln!("no DualSense connected");
            return;
        };
        let bluetooth = pad.channels.iter().any(|c| c.path_str().to_ascii_lowercase().contains("00001124-0000-1000-8000-00805f9b34fb"));
        let profile = Profile {
            usage_page: 0x01,
            usage: Some(0x05),
            report_kind: "input".into(),
            report_id: if bluetooth { 0x31 } else { 0x01 },
            read_length: 0,
            trigger: None,
            byte_offset: if bluetooth { 54 } else { 53 },
            scale_min: 0.0,
            scale_max: 0.0, // degenerate: the raw byte, clamped to 100
        };
        let first = Generic.read_battery(&mut hid, &pad, Some(&profile));
        let second = Generic.read_battery(&mut hid, &pad, Some(&profile));
        println!("DualSense status byte through the generic driver: {first:?}, then {second:?}");
        assert!(first.is_ok() && second.is_ok());
    }
}
