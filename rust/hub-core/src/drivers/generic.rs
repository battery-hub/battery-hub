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

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Instant;

use super::exchange::js_round;
use super::Driver;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

/// How long input mode waits for the calibrated report (hid-client.js allows a generic read 12 s).
const INPUT_TIMEOUT_MS: u64 = 8000;
const READ_SLICE_MS: i32 = 100;

/// What generic.js throws for a card that has no profile: it reads `profile.usagePage` first, and
/// hid-client.js passes a missing profile as `null`. Kept word for word, as the user sees it.
const NO_PROFILE: &str = "Cannot read properties of null (reading 'usagePage')";
/// node-hid's error for a feature read of 0 bytes, which it refuses before asking the device.
const ZERO_LENGTH: &str = "Length parameter cannot be zero in getFeatureReport";

/// A trigger a collection refused: its path and the trigger's bytes.
type Refusal = (CString, Vec<u8>);

/// Triggers refused so far, for as long as the app runs (see [`send_trigger`]).
static REFUSED_TRIGGERS: LazyLock<Mutex<HashSet<Refusal>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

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
trait Session {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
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

impl Session for Live<'_> {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        self.hid.acquire(path)
    }
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        self.hid.read_queued(path)
    }
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        self.hid.read(path, timeout_ms)
    }
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        self.hid.write(path, bytes)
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

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Write the trigger, ignoring a failure: many wireless devices broadcast the frame on their own
/// and reject writes ("Cannot write to hid device"), so a failed trigger must NOT abort the read.
///
/// Unlike generic.js, a trigger the collection refused is not written to it again while the app
/// runs. The JS writes on node-hid's own handle, which a failed write leaves alone, so it can
/// retry on every poll for free. hid.rs instead drops the handle when a write fails, and since
/// `read_queued` always leaves a read pending, it parks that handle until the app exits: retrying
/// would leak an open handle on every poll (every 60 s by default). A failed write was not taken
/// by the device, and the same bytes fail the same way again: the wizard's trigger is all zeros,
/// so report id 0, which a collection that numbers its reports refuses. A trigger with other
/// bytes (a new calibration) is tried again, and so is a refused trigger once its collection has
/// failed to open or read (unplugged; see [`forget_refusals`]), since a write that failed on a
/// device going away says nothing about the trigger. This can go once hid.rs has a write that
/// keeps the handle on failure.
fn send_trigger<S: Session>(s: &mut S, path: &CStr, trigger: &[u8], refused: &Mutex<HashSet<Refusal>>) {
    let key = (path.to_owned(), trigger.to_vec());
    if lock(refused).contains(&key) {
        return;
    }
    if s.write(path, trigger).is_err() {
        lock(refused).insert(key);
    }
}

/// The collection failed to open or read (usually unplugged): its refused triggers get another
/// chance once it is back.
fn forget_refusals(path: &CStr, refused: &Mutex<HashSet<Refusal>>) {
    lock(refused).retain(|(p, _)| p.as_c_str() != path);
}

/// generic.js `readInput`.
fn read_input<S: Session>(s: &mut S, path: &CStr, profile: &Profile, refused: &Mutex<HashSet<Refusal>>) -> Res<Reading> {
    let result = listen_input(s, path, profile, refused);
    if matches!(&result, Err(e) if e != TIMEOUT) {
        forget_refusals(path, refused);
    }
    result
}

const TIMEOUT: &str = "timeout waiting for device response";

fn listen_input<S: Session>(s: &mut S, path: &CStr, profile: &Profile, refused: &Mutex<HashSet<Refusal>>) -> Res<Reading> {
    // The handle stays open between polls, so a frame broadcast since the last one is waiting.
    // The newest one counts.
    let mut latest = None;
    for frame in s.read_queued(path)? {
        if let Some(reading) = matching(&frame, profile) {
            latest = Some(reading);
        }
    }
    if let Some(reading) = latest {
        return Ok(reading);
    }

    // Optionally nudge the device, then wait.
    if let Some(trigger) = &profile.trigger {
        send_trigger(s, path, trigger, refused);
    }

    let deadline = s.now_ms() + INPUT_TIMEOUT_MS;
    while s.now_ms() < deadline {
        let frame = s.read(path, READ_SLICE_MS)?;
        if let Some(reading) = matching(&frame, profile) {
            return Ok(reading);
        }
    }
    Err(TIMEOUT.into())
}

/// generic.js `readBattery`.
fn read_with<S: Session>(
    s: &mut S,
    device: &LogicalDevice,
    profile: Option<&Profile>,
    refused: &Mutex<HashSet<Refusal>>,
) -> Res<Reading> {
    let profile = profile.ok_or_else(|| NO_PROFILE.to_string())?;
    let channel = device
        .find_channel(profile.usage_page, profile.usage)
        .ok_or_else(|| "calibrated channel not present on this device".to_string())?;
    let path = channel.path.as_c_str();
    if let Err(e) = s.acquire(path) {
        forget_refusals(path, refused);
        return Err(e);
    }
    if profile.report_kind != "feature" {
        return read_input(s, path, profile, refused);
    }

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
        read_with(&mut live, device, profile, &REFUSED_TRIGGERS)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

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

    impl Session for Fake {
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
        read_with(fake, device, Some(profile), &Mutex::new(HashSet::new()))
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
    fn a_refused_trigger_is_not_written_again_but_a_new_one_is() {
        let refused = Mutex::new(HashSet::new());
        let profile = Profile { trigger: Some(vec![0; 4]), ..input_profile() };
        let poll = |fake: &mut Fake, profile: &Profile| read_with(fake, &mouse(), Some(profile), &refused);

        let mut fake = Fake { reads: frames(&[&[], &[5, 1, 70]]), write_error: true, ..Fake::default() };
        assert_eq!(poll(&mut fake, &profile).unwrap().capacity, 70);
        fake.reads = frames(&[&[], &[5, 1, 69]]);
        assert_eq!(poll(&mut fake, &profile).unwrap().capacity, 69);
        assert_eq!(fake.writes.len(), 1, "refused once, not sent again");

        let recalibrated = Profile { trigger: Some(vec![0; 9]), ..input_profile() };
        fake.reads = frames(&[&[], &[5, 1, 68]]);
        assert_eq!(poll(&mut fake, &recalibrated).unwrap().capacity, 68);
        assert_eq!(fake.writes.len(), 2, "a different trigger is tried");

        // A trigger the device takes keeps going out on every poll, as in the JS.
        let mut ok = Fake { reads: frames(&[&[], &[5, 1, 60]]), ..Fake::default() };
        let taken = Profile { trigger: Some(vec![0; 2]), ..input_profile() };
        poll(&mut ok, &taken).unwrap();
        ok.reads = frames(&[&[], &[5, 1, 60]]);
        poll(&mut ok, &taken).unwrap();
        assert_eq!(ok.writes.len(), 2);
    }

    #[test]
    fn a_refused_trigger_is_tried_again_after_the_collection_failed() {
        let refused = Mutex::new(HashSet::new());
        let profile = Profile { trigger: Some(vec![0; 4]), ..input_profile() };
        let mut fake = Fake { reads: frames(&[&[], &[5, 1, 70]]), write_error: true, ..Fake::default() };
        read_with(&mut fake, &mouse(), Some(&profile), &refused).unwrap();
        assert_eq!(lock(&refused).len(), 1);
        // A timeout keeps the refusal: the device is there, it just said nothing.
        fake.reads = VecDeque::new();
        assert_eq!(read_with(&mut fake, &mouse(), Some(&profile), &refused), Err(TIMEOUT.into()));
        assert_eq!((fake.writes.len(), lock(&refused).len()), (1, 1));
        // Unplugged: the read fails, and the trigger goes out again on the next poll.
        fake.reads = [Err(ERR_READ.to_string())].into();
        assert_eq!(read_with(&mut fake, &mouse(), Some(&profile), &refused), Err(ERR_READ.into()));
        assert!(lock(&refused).is_empty());
        fake.reads = frames(&[&[], &[5, 1, 71]]);
        fake.write_error = false;
        assert_eq!(read_with(&mut fake, &mouse(), Some(&profile), &refused).unwrap().capacity, 71);
        assert_eq!(fake.writes.len(), 2);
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
        assert_eq!(read_with(&mut fake, &mouse(), None, &Mutex::new(HashSet::new())), Err(NO_PROFILE.into()));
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
