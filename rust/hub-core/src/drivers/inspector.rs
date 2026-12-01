//! Live capture used by the calibration wizard: the port of src/main/hid/inspector.js
//! (upgrade-electron branch). It watches every channel of a device for a while and returns each
//! distinct frame seen, so the user can point at the byte that holds the battery (the renderer's
//! "Pick the battery value" grid, src/renderer/app.js `renderCaptureResults`, which builds the
//! generic driver's profile from the frame: usagePage, usage, reportKind, reportId,
//! readLength = bytes.length, byteOffset).
//!
//! - Vendor-defined collections (usagePage >= 0xFF00) get the full treatment: listen for input
//!   frames AND write output pings, because that is where battery usually lives and where writing
//!   is safe.
//! - Other standard pages that carry no movement or keys are listened to too: some receivers
//!   broadcast their battery on an odd standard page (the Beken 1d57:fa60 uses 0x0A/0x0B).
//! - Mouse, keyboard, media-key and digitizer collections (pages 0x01, 0x07, 0x0C, 0x0D) are
//!   probed READ-ONLY with feature reports: no writes, and no input listening, which would flood
//!   with movement data or catch typing. This gives devices with no vendor collection, or that
//!   reject writes ("Cannot write to hid device"), a fallback path.
//!
//! Every collection is swept once over feature report ids 1-8 and lengths 8/16/32; afterwards
//! only the reports it answered are polled again, every 800 ms.
//!
//! In the JS every channel runs its own loop at the same time (node-hid works on a thread per
//! handle). Here all handles live on the one thread that owns the [`Hid`] (see lib.rs), so the
//! channels take turns: the sweep goes one id/length at a time across all channels, and each
//! round of the watch loop pings and polls every channel that is due, then reads each listening
//! channel for its share of the 100 ms slice. A round still takes about 100 ms, as one JS
//! iteration does, and input frames wait in the OS buffer of their handle meanwhile.
//!
//! Handles stay open afterwards, like session.js's. The Electron app recycles its HID worker after
//! a scan to release them (hid-client.js); this process keeps them, and the poller reuses them.

use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::exchange::sleep_ms;
use crate::{Channel, Hid, LogicalDevice, Res};

/// 30 s scan window: long enough for the user to power-cycle the device so event-driven models
/// emit their battery frame. hid-client.js gives the whole scan 45 s.
pub const CAPTURE_MS: u64 = 30000;
const FEATURE_POLL_MS: u64 = 800;
const PING_MS: u64 = 1000;
const READ_SLICE_MS: u64 = 100;
const FEATURE_IDS_TO_TRY: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
const FEATURE_LENGTHS_TO_TRY: [usize; 3] = [8, 16, 32];
const VENDOR_USAGE_PAGE_MIN: u16 = 0xFF00;
/// Pages that carry movement, keys or media keys (and digitizers). Anything else is listened to.
const INPUT_PAGES: [u16; 4] = [0x01, 0x07, 0x0c, 0x0d];
/// How often what has been seen so far is reported (hid-worker.js posts it to the main process).
const PROGRESS_MS: u64 = 1000;
/// The output ping: `Buffer.alloc(17, 0)`, report id 0.
const PING: [u8; 17] = [0; 17];

/// `'feature'` or `'input'` in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportKind {
    Feature,
    Input,
}

/// One distinct frame, as inspector.js returns it:
/// `{ usagePage, usage, reportKind, reportId, bytes, hex, count, firstSeen, lastSeen }`.
///
/// node-hid leaves `usagePage`/`usage` out when they are 0 (device.rs), so the JS frame has them
/// `undefined`; here they are left out of the JSON then, which also keeps a profile built from the
/// frame without `usage` (an "older profile" to the generic driver).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    #[serde(default, skip_serializing_if = "is_absent")]
    pub usage_page: u16,
    #[serde(default, skip_serializing_if = "is_absent")]
    pub usage: u16,
    pub report_kind: ReportKind,
    pub report_id: u8,
    /// The raw report, report id at [0].
    pub bytes: Vec<u8>,
    /// `bytes` as lowercase two-digit hex, space separated.
    pub hex: String,
    /// How many times this exact frame was seen.
    pub count: u64,
    /// `Date.now()` (ms since the epoch) when first and last seen.
    pub first_seen: u64,
    pub last_seen: u64,
}

fn is_absent(v: &u16) -> bool {
    *v == 0
}

/// inspector.js `frameKey`: channel usage page and usage (not the path), kind, report id and
/// hex. Two collections with the same page and usage share their frames, as in the JS.
type Key = (u16, u16, ReportKind, u8, String);

/// The calls the capture makes, plus the clock, so it can be tested against a scripted device.
trait Session {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize>;
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>>;
    /// JS `Date.now()`.
    fn now_ms(&mut self) -> u64;
    fn sleep(&mut self, ms: u64);
}

/// The real device: [`Hid`], and a clock that reads like `Date.now()` but cannot jump (the
/// epoch time at the start plus a monotonic elapsed time).
struct Live<'h> {
    hid: &'h mut Hid,
    epoch_ms: u64,
    started: Instant,
}

impl Session for Live<'_> {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        self.hid.acquire(path)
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
    fn now_ms(&mut self) -> u64 {
        self.epoch_ms + self.started.elapsed().as_millis() as u64
    }
    fn sleep(&mut self, ms: u64) {
        sleep_ms(ms)
    }
}

/// The frames seen so far, deduplicated (identical repeats keep the latest timestamp and a count).
#[derive(Default)]
struct Seen {
    frames: Vec<Frame>,
    index: HashMap<Key, usize>,
}

impl Seen {
    fn record(&mut self, channel: &Channel, report_kind: ReportKind, report_id: u8, bytes: Vec<u8>, now: u64) {
        let hex = bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
        let key = (channel.usage_page, channel.usage, report_kind, report_id, hex);
        if let Some(&i) = self.index.get(&key) {
            let existing = &mut self.frames[i];
            existing.count += 1;
            existing.last_seen = now;
        } else {
            self.frames.push(Frame {
                usage_page: channel.usage_page,
                usage: channel.usage,
                report_kind,
                report_id,
                bytes,
                hex: key.4.clone(),
                count: 1,
                first_seen: now,
                last_seen: now,
            });
            self.index.insert(key, self.frames.len() - 1);
        }
    }

    /// Newest first; frames last seen at the same moment keep the order they were first seen in
    /// (JS `Array.prototype.sort` is stable, and so is `sort_by`).
    fn snapshot(&self) -> Vec<Frame> {
        let mut out = self.frames.clone();
        out.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        out
    }
}

/// One channel being watched (the state of one JS `watchChannel`).
struct Watch<'d> {
    channel: &'d Channel,
    is_vendor: bool,
    listening: bool,
    /// The (id, length) pairs the sweep found.
    supported: Vec<(u8, usize)>,
    next_feature_poll: u64,
    next_ping: u64,
    /// See [`capture_with`]: false once the collection refused a ping.
    pinging: bool,
}

/// The scan's shared state: clock, deadline, cancellation and the progress reports.
struct Scan<'a, S: Session> {
    s: S,
    deadline: u64,
    cancel: &'a AtomicBool,
    seen: Seen,
    on_progress: &'a mut dyn FnMut(&[Frame]),
    next_progress: u64,
}

impl<S: Session> Scan<'_, S> {
    fn over(&mut self) -> bool {
        self.s.now_ms() >= self.deadline || self.cancel.load(Ordering::SeqCst)
    }

    /// The JS `setInterval(..., PROGRESS_MS)`: every second, what has been seen so far, if
    /// anything. If the scan dies midway, the caller still has those frames to show.
    fn tick(&mut self) {
        let now = self.s.now_ms();
        if now >= self.next_progress {
            if !self.seen.frames.is_empty() {
                (self.on_progress)(&self.seen.snapshot());
            }
            self.next_progress = now + PROGRESS_MS;
        }
    }

    /// inspector.js `readFeature`: most id/length combos are invalid for a given collection, so a
    /// failure only means "not this one".
    fn read_feature(&mut self, channel: &Channel, id: u8, len: usize) -> bool {
        let ok = match self.s.get_feature_report(channel.path.as_c_str(), id, len) {
            Ok(bytes) => {
                let now = self.s.now_ms();
                self.seen.record(channel, ReportKind::Feature, id, bytes, now);
                true
            }
            Err(_) => false,
        };
        self.tick();
        ok
    }
}

/// inspector.js `capture`: watch every channel of `device` for [`CAPTURE_MS`] and return each
/// distinct frame seen, newest first. `on_progress` gets the frames seen so far about once a
/// second (when there are any); setting `cancel` ends the scan early, and what was seen so far
/// is still returned. A channel that cannot be opened (the OS often holds standard input
/// collections exclusively) is skipped, so this never fails.
pub fn capture(hid: &mut Hid, device: &LogicalDevice, on_progress: &mut dyn FnMut(&[Frame]), cancel: &AtomicBool) -> Res<Vec<Frame>> {
    let epoch_ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let live = Live { hid, epoch_ms, started: Instant::now() };
    Ok(capture_with(live, device, true, on_progress, cancel))
}

/// The scan, on any [`Session`]. `ping_outputs` is the JS option of that name (always true in the
/// app).
///
/// One difference from the JS: a vendor collection that refuses a ping is not pinged again in
/// this scan. node-hid keeps its handle after a failed write, so the JS retries every second for
/// free; hid.rs drops the handle when a write fails, and with a read pending on it (every
/// listening channel has one) parks it until the app exits, so retrying would leave up to 30
/// handles behind per scan. The same 17 zero bytes fail the same way every time (a collection
/// that numbers its reports refuses report id 0).
fn capture_with<S: Session>(
    s: S,
    device: &LogicalDevice,
    ping_outputs: bool,
    on_progress: &mut dyn FnMut(&[Frame]),
    cancel: &AtomicBool,
) -> Vec<Frame> {
    let mut scan = Scan { s, deadline: 0, cancel, seen: Seen::default(), on_progress, next_progress: 0 };
    let start = scan.s.now_ms();
    scan.deadline = start + CAPTURE_MS;
    scan.next_progress = start + PROGRESS_MS;

    // Open every channel (JS: each watchChannel starts with this).
    let mut watches = Vec::new();
    for channel in &device.channels {
        if scan.over() {
            break; // cancelled before this channel was even opened
        }
        if scan.s.acquire(channel.path.as_c_str()).is_err() {
            continue; // OS often holds standard input channels exclusively; skip those
        }
        let is_vendor = channel.usage_page >= VENDOR_USAGE_PAGE_MIN;
        watches.push(Watch {
            channel,
            is_vendor,
            listening: is_vendor || !INPUT_PAGES.contains(&channel.usage_page),
            supported: Vec::new(),
            next_feature_poll: 0,
            next_ping: 0,
            pinging: true,
        });
    }

    // Sweep once, then only re-poll the reports each collection actually has. Some devices take a
    // second or more to refuse each one, so the sweep stops at the scan's end.
    for id in FEATURE_IDS_TO_TRY {
        for len in FEATURE_LENGTHS_TO_TRY {
            for w in watches.iter_mut() {
                if scan.over() {
                    break;
                }
                if scan.read_feature(w.channel, id, len) {
                    w.supported.push((id, len));
                }
            }
        }
    }
    let now = scan.s.now_ms();
    for w in watches.iter_mut() {
        w.next_feature_poll = now + FEATURE_POLL_MS;
    }

    // The watch loop. Its order per channel is the JS one: ping, feature poll, then listen.
    while !watches.is_empty() && !scan.over() {
        for w in watches.iter_mut() {
            if scan.over() {
                break;
            }
            let path = w.channel.path.as_c_str();
            if ping_outputs && w.is_vendor && w.pinging && scan.s.now_ms() >= w.next_ping {
                if scan.s.write(path, &PING).is_err() {
                    w.pinging = false;
                }
                w.next_ping = scan.s.now_ms() + PING_MS;
            }
            if scan.s.now_ms() >= w.next_feature_poll {
                for &(id, len) in &w.supported {
                    scan.read_feature(w.channel, id, len);
                }
                w.next_feature_poll = scan.s.now_ms() + FEATURE_POLL_MS;
            }
        }

        let listening = watches.iter().filter(|w| w.listening).count();
        if listening == 0 {
            if !scan.over() {
                scan.s.sleep(READ_SLICE_MS);
            }
            scan.tick();
            continue;
        }
        let slice = (READ_SLICE_MS / listening as u64).max(1) as i32;
        for w in watches.iter_mut().filter(|w| w.listening) {
            if scan.over() {
                break;
            }
            match scan.s.read(w.channel.path.as_c_str(), slice) {
                Ok(frame) => {
                    if let Some(&report_id) = frame.first() {
                        let now = scan.s.now_ms();
                        scan.seen.record(w.channel, ReportKind::Input, report_id, frame, now);
                    }
                }
                // Some collections have no input reports; their feature reports still work.
                Err(_) => w.listening = false,
            }
            scan.tick();
        }
    }

    scan.seen.snapshot()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::device::test_device;
    use crate::hid::{ERR_GET_FEATURE, ERR_READ, ERR_WRITE};

    type ReadFn = Box<dyn FnMut(&mut Counts) -> Res<Vec<u8>>>;
    type FeatureFn = Box<dyn FnMut(u8, usize) -> Res<Vec<u8>>>;

    #[derive(Default, Debug)]
    struct Counts {
        reads: usize,
        writes: Vec<(String, Vec<u8>)>,
        feature_calls: usize,
        reads_by_path: HashMap<String, usize>,
    }

    /// inspector.test.js `fakeDevice` with its accelerated clock: a read moves the clock on by its
    /// timeout, and so does a sleep. The clock starts at a made-up `Date.now()`.
    struct Fake<'c> {
        read: ReadFn,
        feature: FeatureFn,
        write_error: bool,
        open_error: Option<&'static str>,
        clock: u64,
        counts: Counts,
        cancel_at_read: Option<(usize, &'c AtomicBool)>,
        log: &'c Cell<usize>,
    }

    const T0: u64 = 1_764_000_000_000;

    impl<'c> Fake<'c> {
        fn new(log: &'c Cell<usize>, read: impl FnMut(&mut Counts) -> Res<Vec<u8>> + 'static, feature: impl FnMut(u8, usize) -> Res<Vec<u8>> + 'static) -> Self {
            Fake {
                read: Box::new(read),
                feature: Box::new(feature),
                write_error: false,
                open_error: None,
                clock: T0,
                counts: Counts::default(),
                cancel_at_read: None,
                log,
            }
        }
    }

    impl Session for &mut Fake<'_> {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            self.open_error.map_or(Ok(()), |e| Err(e.to_string()))
        }
        fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            self.counts.reads += 1;
            *self.counts.reads_by_path.entry(path.to_string_lossy().into_owned()).or_default() += 1;
            self.clock += timeout_ms as u64;
            if let Some((n, flag)) = self.cancel_at_read {
                if self.counts.reads == n {
                    flag.store(true, Ordering::SeqCst); // the user clicks Cancel a moment in
                }
            }
            (self.read)(&mut self.counts)
        }
        fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.counts.writes.push((path.to_string_lossy().into_owned(), bytes.to_vec()));
            if self.write_error {
                Err(ERR_WRITE.into())
            } else {
                Ok(bytes.len())
            }
        }
        fn get_feature_report(&mut self, _path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
            self.counts.feature_calls += 1;
            (self.feature)(report_id, length)
        }
        fn now_ms(&mut self) -> u64 {
            self.clock
        }
        fn sleep(&mut self, ms: u64) {
            self.log.set(self.log.get() + 1);
            self.clock += ms;
        }
    }

    fn scan(fake: &mut Fake, device: &LogicalDevice, cancel: &AtomicBool) -> Vec<Frame> {
        capture_with(fake, device, true, &mut |_| {}, cancel)
    }

    fn one(page: u16, usage: u16) -> LogicalDevice {
        test_device(1, 2, "x", &[(page, usage)])
    }

    fn invalid(_: u8, _: usize) -> Res<Vec<u8>> {
        Err(ERR_GET_FEATURE.into())
    }

    // ---- test/inspector.test.js ----

    #[test]
    fn a_collection_with_no_input_reports_keeps_having_its_feature_reports_polled() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(
            &sleeps,
            |_| Err(ERR_READ.into()),
            |id, len| if id == 3 && len == 8 { Ok(vec![3, 90, 0, 0, 0, 0, 0, 0]) } else { invalid(id, len) },
        );
        let frames = scan(&mut fake, &one(0xff04, 2), &AtomicBool::new(false));
        assert_eq!(frames.len(), 1);
        assert!(frames[0].count > 5, "expected repeated polling, saw {}", frames[0].count);
        assert_eq!(frames[0].usage, 2, "calibration needs the usage to find this collection again");
        assert_eq!(fake.counts.reads, 1, "listening stops after the first failed read");
        // About one poll every 800 ms over the 30 s.
        assert!((35..=40).contains(&frames[0].count), "{}", frames[0].count);
    }

    #[test]
    fn after_the_first_sweep_only_supported_feature_reports_are_polled() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(
            &sleeps,
            |_| Ok(vec![]),
            |id, len| if id == 2 && len == 16 { Ok(vec![7; 16]) } else { invalid(id, len) },
        );
        let frames = scan(&mut fake, &one(0xff02, 1), &AtomicBool::new(false));
        let sweep = 8 * 3;
        assert_eq!(fake.counts.feature_calls as u64 - sweep, frames[0].count - 1);
    }

    #[test]
    fn standard_collections_are_never_written_to_or_read_for_input() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(&sleeps, |_| panic!("must not read"), invalid);
        let frames = scan(&mut fake, &one(1, 6), &AtomicBool::new(false));
        assert!(fake.counts.writes.is_empty());
        assert_eq!(fake.counts.reads, 0);
        assert!(frames.is_empty());
        assert!(sleeps.get() >= 290, "the loop sleeps 100 ms per round instead");
    }

    #[test]
    fn input_frames_are_captured_from_vendor_collections() {
        let sleeps = Cell::new(0);
        let mut sent = false;
        let mut fake = Fake::new(
            &sleeps,
            move |_| {
                if sent {
                    return Ok(vec![]);
                }
                sent = true;
                Ok(vec![5, 1, 80])
            },
            invalid,
        );
        let frames = scan(&mut fake, &one(0xff00, 1), &AtomicBool::new(false));
        assert_eq!(frames[0].report_kind, ReportKind::Input);
        assert_eq!(frames[0].report_id, 5);
        assert_eq!(frames[0].bytes, vec![5, 1, 80]);
    }

    #[test]
    fn a_cancelled_scan_stops_right_away_and_keeps_what_it_saw() {
        let sleeps = Cell::new(0);
        let cancel = AtomicBool::new(false);
        let mut fake = Fake::new(&sleeps, |_| Ok(vec![1, 50, 0, 0]), invalid);
        fake.cancel_at_read = Some((5, &cancel));
        let frames = scan(&mut fake, &one(0xff00, 1), &cancel);
        // A full 30 s scan reads about 300 times; a cancelled one stops at the next read.
        assert!(fake.counts.reads <= 6, "expected the scan to stop, it read {} times", fake.counts.reads);
        assert_eq!(frames.len(), 1, "what was seen before cancelling is kept");
    }

    #[test]
    fn a_scan_cancelled_before_it_starts_reads_nothing() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(&sleeps, |_| Ok(vec![1, 50]), |_, _| Ok(vec![1]));
        let frames = scan(&mut fake, &one(0xff00, 1), &AtomicBool::new(true));
        assert_eq!(fake.counts.reads, 0);
        assert_eq!(fake.counts.feature_calls, 0);
        assert!(frames.is_empty());
    }

    // ---- beyond the JS tests ----

    #[test]
    fn a_full_scan_reads_about_300_times_and_ends_at_30_seconds() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(&sleeps, |_| Ok(vec![]), invalid);
        scan(&mut fake, &one(0xff00, 1), &AtomicBool::new(false));
        assert_eq!(fake.counts.reads, 300);
        assert_eq!(fake.clock - T0, CAPTURE_MS);
        assert_eq!(fake.counts.feature_calls, 24, "the sweep, and nothing after it");
    }

    #[test]
    fn vendor_collections_get_a_17_byte_zero_ping_every_second() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(&sleeps, |_| Ok(vec![]), invalid);
        scan(&mut fake, &one(0xff00, 1), &AtomicBool::new(false));
        assert_eq!(fake.counts.writes.len(), 30);
        assert!(fake.counts.writes.iter().all(|(_, b)| b == &vec![0u8; 17]));
    }

    #[test]
    fn a_refused_ping_is_not_sent_again_but_the_scan_goes_on() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(&sleeps, |_| Ok(vec![2, 64]), invalid);
        fake.write_error = true;
        let frames = scan(&mut fake, &one(0xff00, 1), &AtomicBool::new(false));
        assert_eq!(fake.counts.writes.len(), 1);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].count >= 290, "{}", frames[0].count);
    }

    #[test]
    fn an_odd_standard_page_is_listened_to_but_never_pinged() {
        // The Beken 1d57:fa60 broadcasts its battery on page 0x0A/0x0B.
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(&sleeps, |_| Ok(vec![3, 77]), invalid);
        let frames = scan(&mut fake, &one(0x0b, 1), &AtomicBool::new(false));
        assert!(fake.counts.writes.is_empty());
        assert_eq!(frames.len(), 1);
        assert_eq!((frames[0].usage_page, frames[0].report_kind), (0x0b, ReportKind::Input));
    }

    #[test]
    fn channels_take_turns_and_a_round_still_takes_100_ms() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(&sleeps, |_| Ok(vec![]), invalid);
        let device = test_device(1, 2, "x", &[(0xff00, 1), (0xff01, 1), (1, 2), (0x0c, 1)]);
        scan(&mut fake, &device, &AtomicBool::new(false));
        // Two listening channels share each 100 ms slice; the keyboard-ish pages are not read.
        assert_eq!(fake.counts.reads_by_path.get("p0"), Some(&300));
        assert_eq!(fake.counts.reads_by_path.get("p1"), Some(&300));
        assert_eq!(fake.counts.reads_by_path.len(), 2);
        assert_eq!(fake.counts.feature_calls, 24 * 4, "every channel is swept");
        let pinged: std::collections::HashSet<_> = fake.counts.writes.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(pinged, ["p0", "p1"].into());
    }

    #[test]
    fn a_channel_that_cannot_be_opened_is_skipped() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(&sleeps, |_| panic!("must not read"), |_, _| panic!("must not ask"));
        fake.open_error = Some("cannot open device with path p0");
        let frames = scan(&mut fake, &one(0xff00, 1), &AtomicBool::new(false));
        assert!(frames.is_empty());
        assert_eq!(fake.clock, T0, "nothing to watch, so no 30 s wait");
    }

    #[test]
    fn identical_frames_are_counted_and_the_newest_comes_first() {
        let sleeps = Cell::new(0);
        let script: Vec<Vec<u8>> = vec![vec![1, 10], vec![1, 10], vec![2, 20], vec![1, 10]];
        let mut i = 0;
        let mut fake = Fake::new(
            &sleeps,
            move |_| {
                i += 1;
                Ok(script.get(i - 1).cloned().unwrap_or_default())
            },
            invalid,
        );
        let frames = scan(&mut fake, &one(0xff00, 1), &AtomicBool::new(false));
        assert_eq!(frames.len(), 2);
        assert_eq!((frames[0].hex.as_str(), frames[0].count), ("01 0a", 3));
        assert_eq!(frames[0].first_seen, T0 + 100);
        assert_eq!(frames[0].last_seen, T0 + 400);
        assert_eq!((frames[1].hex.as_str(), frames[1].count, frames[1].report_id), ("02 14", 1, 2));
    }

    #[test]
    fn progress_is_reported_about_once_a_second_once_something_was_seen() {
        let sleeps = Cell::new(0);
        let mut fake = Fake::new(&sleeps, |c| Ok(if c.reads >= 50 { vec![4, 1] } else { vec![] }), invalid);
        let mut reports: Vec<usize> = Vec::new();
        capture_with(&mut fake, &one(0xff00, 1), true, &mut |frames| reports.push(frames.len()), &AtomicBool::new(false));
        // Nothing until the first frame at 5 s, then once a second.
        assert!((24..=26).contains(&reports.len()), "{}", reports.len());
        assert!(reports.iter().all(|&n| n == 1));
    }

    #[test]
    fn frames_serialize_to_the_js_shape() {
        let channel = Channel { path: c"p".to_owned(), usage_page: 0xff00, usage: 1, interface: 0 };
        let mut seen = Seen::default();
        seen.record(&channel, ReportKind::Feature, 3, vec![3, 0xab, 0], T0);
        let json = serde_json::to_value(&seen.snapshot()[0]).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "usagePage": 65280, "usage": 1, "reportKind": "feature", "reportId": 3,
                "bytes": [3, 171, 0], "hex": "03 ab 00", "count": 1, "firstSeen": T0, "lastSeen": T0,
            })
        );
        // node-hid's undefined usage: left out, so a profile built from it has no usage.
        let bare = Channel { usage: 0, ..channel };
        let mut seen = Seen::default();
        seen.record(&bare, ReportKind::Input, 0, vec![0, 5], T0);
        let json = serde_json::to_value(&seen.snapshot()[0]).unwrap();
        assert!(json.get("usage").is_none());
        assert_eq!(json["reportKind"], "input");
    }

    #[test]
    fn a_profile_built_from_a_frame_reads_it_back() {
        // What app.js does with the frame the user picked, then the generic driver's parsing.
        let channel = Channel { path: c"p".to_owned(), usage_page: 0xff02, usage: 2, interface: 0 };
        let mut seen = Seen::default();
        seen.record(&channel, ReportKind::Input, 5, vec![5, 1, 80], T0);
        let f = serde_json::to_value(&seen.snapshot()[0]).unwrap();
        let profile: crate::Profile = serde_json::from_value(serde_json::json!({
            "usagePage": f["usagePage"], "usage": f["usage"], "reportKind": f["reportKind"],
            "reportId": f["reportId"], "readLength": 3, "trigger": [0, 0, 0], "byteOffset": 2,
            "scaleMin": 0, "scaleMax": 100,
        }))
        .unwrap();
        let reading = super::super::generic::frame_to_reading(&[5, 1, 80], &profile).unwrap();
        assert_eq!(reading.capacity, 80);
    }

    /// Live scan of this PC's DualSense (054c:0ce6) for 30 s: its gamepad collection is page 0x01,
    /// so the scan only asks it for feature reports (nothing is written to it).
    #[test]
    #[ignore = "needs the DualSense connected; takes 30 s"]
    fn hardware_dualsense_scan() {
        let mut hid = Hid::new().unwrap();
        let Some(pad) = hid.list().unwrap().into_iter().find(|d| d.vendor_id == 0x054c && d.product_id == 0x0ce6) else {
            eprintln!("no DualSense connected");
            return;
        };
        let mut progress = 0;
        let frames = capture(&mut hid, &pad, &mut |_| progress += 1, &AtomicBool::new(false)).unwrap();
        for f in &frames {
            println!("0x{:x}/{} {:?} {} x{}: {}", f.usage_page, f.usage, f.report_kind, f.report_id, f.count, f.hex);
        }
        println!("{} frames, {} progress reports", frames.len(), progress);
    }
}
