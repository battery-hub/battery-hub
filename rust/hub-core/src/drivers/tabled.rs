//! Runs the devices described in the table (drivers/table, table.js): the port of
//! src/main/hid/drivers/tabled.js.
//!
//! A step is a request and a parser. By default the request is written as an output report and
//! the answer read from input reports (exchange). A step can say otherwise:
//! - `via: Feature` sends the request (if any) as a feature report, then reads feature report
//!   `report_id` (`length` bytes, at least 65; at `length` itself when Windows refuses the padded
//!   buffer) up to `tries` times, `wait` ms apart.
//! - `via: FeatureInput` sends the request as a feature report, then reads input reports.
//! - `via: Listen` asks nothing: the newest report the device sent by itself since the last read, else
//!   one that comes within `timeout_ms`.
//! - `optional`: the step may stay unanswered or be refused: what the other steps read still counts, and
//!   an "off" it answers after the level is known doesn't undo that level.
//! - `again_ms`: ask again that often while it waits for the answer.
//! - `silent_is_off`: no answer means the device is off, so no other collection is asked for it.
//! - `no_reply` writes the request and waits `wait` ms: a setup frame with nothing to read.
//! - `request` may be dynamic, for a frame that changes every time (a sequence number).
//! - `report_ids`: report ids to put in the request's first byte, tried in turn while Windows
//!   refuses the write ("Cannot write"): for a vendor whose own app takes the id from the
//!   collection's report descriptor, which the scans don't show. The id Windows took is tried
//!   first next time.
//!
//! An entry's `fallback_steps` run when its steps got no answer at all: a second framing for a
//! device whose sources disagree. With `fallback_on_refusal` they also run when Windows refuses the
//! request ("Cannot write", or "could not send feature report"), e.g. a report id the collection doesn't have.
//!
//! The engine talks to the device through [`HidPort`], which [`Hid`] implements, so the tests can
//! run it against a scripted device (test/tabled.test.js does the same with a fake node-hid).

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::exchange::{sleep_ms, READ_SLICE_MS, TIMEOUT};
use super::table::{self, Entry, Part, Partial, Rule, Step, UsageRule, Via};
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

/// An entry's wake goes to a collection at most once per this long (JS `WAKE_COOLDOWN_MS`).
pub const WAKE_COOLDOWN: Duration = Duration::from_secs(5 * 60);
/// exchange.js `exchange`'s default `timeoutMs`.
const EXCHANGE_TIMEOUT_MS: u64 = 1500;

pub struct Tabled;

/// The HID calls the engine makes (session.js `acquire`, `read`, `readQueued`, `write`,
/// `getFeatureReport`, `sendFeatureReport`), with [`Hid`]'s semantics and error texts.
pub trait HidPort {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    /// The next input report, or an empty vec if none came within `timeout_ms`.
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
    /// Everything that arrived since the last poll, oldest first.
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize>;
    /// The same, but a refused write leaves the handle open, with what is waiting on it.
    fn write_keeping_handle(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        self.write(path, bytes)
    }
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>>;
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()>;
}

impl HidPort for Hid {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        Hid::acquire(self, path)
    }
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Hid::read(self, path, timeout_ms)
    }
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        Hid::read_queued(self, path)
    }
    fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        Hid::write(self, path, bytes)
    }
    fn write_keeping_handle(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        Hid::write_keeping_handle(self, path, bytes)
    }
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        Hid::get_feature_report(self, path, report_id, length)
    }
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        Hid::send_feature_report(self, path, bytes)
    }
}

/// tabled.js `fits(rule, c)`. A rule's page or usage of 0 never matches: node-hid leaves a 0 out
/// of the device info, so JS compares it with `undefined` (see device.rs).
fn fits(rule: &Rule, c: &Channel) -> bool {
    rule.usage_page.is_none_or(|p| p != 0 && c.usage_page == p)
        && match rule.usage {
            UsageRule::Any => true,
            UsageRule::Absent => c.usage == 0,
            UsageRule::Is(u) => u != 0 && c.usage == u,
        }
        && rule.interface.is_none_or(|i| c.interface == i)
        && rule.path.as_ref().is_none_or(|re| re.is_match(&c.path_str()))
}

/// tabled.js `channelsFor(logicalDevice, entry)` with `entry.channel` as `rules`: the collections
/// the rules name, in the order named (a list is tried rule by rule, each collection once); with
/// no rules, every vendor collection (usage page >= 0xFF00) is a candidate. `usage: null` asks for
/// the collection Windows gives no usage for; `path`, a pattern for the Windows device path (its
/// "mi_03&col03" part), as some vendors' own apps pick their collections.
pub fn channels_for<'a>(device: &'a LogicalDevice, rules: Option<&[Rule]>) -> Vec<&'a Channel> {
    let Some(rules) = rules else {
        return device.channels.iter().filter(|c| c.usage_page >= 0xff00).collect();
    };
    let mut found: Vec<usize> = Vec::new();
    for rule in rules {
        for (i, c) in device.channels.iter().enumerate() {
            if fits(rule, c) && !found.contains(&i) {
                found.push(i);
            }
        }
    }
    found.into_iter().map(|i| &device.channels[i]).collect()
}

/// tabled.js `matches`: an entry claims the device and one of its collections is there.
pub fn matches(device: &LogicalDevice) -> bool {
    table::find(device).is_some_and(|entry| !channels_for(device, entry.channel.as_deref()).is_empty())
}

/// JS `/cannot write/i.test(message)`.
fn refused(message: &str) -> bool {
    message.to_ascii_lowercase().contains("cannot write")
}

/// JS `REFUSED`: a write or a feature report Windows didn't take, in node-hid's words.
fn refused_any(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    ["cannot write", "could not send feature report", "could not get feature report"].iter().any(|words| message.contains(words))
}

/// JS `/^timeout/.test(message)`.
fn timed_out(message: &str) -> bool {
    message.starts_with("timeout")
}

/// JS `/ is off$| no battery level /.test(message)`: the dongle answered (off, or no level to
/// give), so no other collection will do better, a wake won't help, and it isn't silence.
fn dongle_answered(message: &str) -> bool {
    message.ends_with(" is off") || message.contains(" no battery level ")
}

/// Module state survives a panic elsewhere: take the map even from a poisoned lock.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Read input reports on `path` in 100 ms slices until `accept` takes one or `timeout_ms` passes
/// (the loop of exchange.js `exchange`, and of `featureThenInput`). Empty reads are skipped.
fn listen<P: HidPort + ?Sized>(hid: &mut P, path: &CStr, accept: &mut dyn FnMut(&[u8]) -> Option<Part>, timeout_ms: u64) -> Res<Part> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        let frame = hid.read(path, READ_SLICE_MS)?;
        if frame.is_empty() {
            continue;
        }
        if let Some(result) = accept(&frame) {
            return Ok(result);
        }
    }
    Err(TIMEOUT.to_string())
}

/// exchange.js `exchange(channel, request, accept, timeoutMs, againMs)` over a [`HidPort`] (the same steps
/// as drivers/exchange.rs `exchange`): drain stale reports, write `request`, then listen, asking again
/// every `again_ms`.
fn exchange<P: HidPort + ?Sized>(
    hid: &mut P,
    path: &CStr,
    request: &[u8],
    accept: &mut dyn FnMut(&[u8]) -> Option<Part>,
    timeout_ms: u64,
    again_ms: Option<u64>,
) -> Res<Part> {
    hid.acquire(path)?;
    hid.read_queued(path)?; // a late reply to an old request is stale
    hid.write(path, request)?;
    let Some(again) = again_ms.map(Duration::from_millis) else { return listen(hid, path, accept, timeout_ms) };
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut asked = Instant::now();
    while Instant::now() < deadline {
        if asked.elapsed() >= again {
            asked = Instant::now();
            hid.write(path, request)?;
        }
        let frame = hid.read(path, READ_SLICE_MS)?;
        if frame.is_empty() {
            continue;
        }
        if let Some(result) = accept(&frame) {
            return Ok(result);
        }
    }
    Err(TIMEOUT.to_string())
}

/// tabled.js `featureRead`: send the request (if any) as a feature report, then read feature report
/// `report_id` up to `tries` times (default 4), `wait` ms (default 50) before each.
fn feature_read<P: HidPort + ?Sized>(
    hid: &mut P,
    channel: &Channel,
    step: &Step,
    request: Option<&[u8]>,
    reading: &Partial,
    accept: &mut dyn FnMut(&[u8]) -> Option<Part>,
) -> Res<Part> {
    let path = channel.path.as_c_str();
    hid.acquire(path)?;
    if let Some(request) = request {
        hid.send_feature_report(path, request)?;
    }
    let wait = step.wait_ms.unwrap_or(50); // JS `step.wait ?? 50`
    // hidapi hands the buffer size to Windows unpadded, and Windows wants at least the collection's
    // feature report length: a bigger buffer is fine for most devices and only the report's own
    // bytes come back. Some receivers refuse any buffer but their own length (the Redragon
    // M602-KS receiver 258a:002f answers a scan only at 8 bytes, issue #271), so a refused padded
    // read is asked again at the step's own length, which the remaining tries keep.
    let mut length = step.length.max(65);
    let tries = step.tries.filter(|&t| t != 0).unwrap_or(4); // JS `step.tries || 4`
    for _ in 0..tries {
        sleep_ms(wait);
        let frame = match hid.get_feature_report(path, step.report_id, length) {
            Ok(frame) => frame,
            Err(e) => {
                if step.length == 0 || length == step.length {
                    return Err(e);
                }
                length = step.length;
                hid.acquire(path)?; // the refused read dropped the handle
                if let Some(request) = request {
                    // A request made fresh each time (the Delux M800's sequence number must change,
                    // #428) is made again: JS `step.request() || request`. JS calls it without the
                    // reading; the only one on a feature step (the Delux M800's) ignores it.
                    let again = step.request.build(reading).unwrap_or_else(|| request.to_vec());
                    hid.send_feature_report(path, &again)?;
                    sleep_ms(wait);
                }
                hid.get_feature_report(path, step.report_id, length)?
            }
        };
        if let Some(result) = accept(&frame) {
            return Ok(result);
        }
    }
    Err(TIMEOUT.to_string())
}

/// tabled.js `featureThenInput`: drain stale reports, send the request as a feature report, then
/// read input reports for `timeoutMs` (default 1500).
fn feature_then_input<P: HidPort + ?Sized>(
    hid: &mut P,
    channel: &Channel,
    step: &Step,
    request: Option<&[u8]>,
    accept: &mut dyn FnMut(&[u8]) -> Option<Part>,
) -> Res<Part> {
    let path = channel.path.as_c_str();
    hid.acquire(path)?;
    hid.read_queued(path)?; // a late reply to an old request is stale
    hid.send_feature_report(path, request.unwrap_or_default())?;
    let timeout_ms = step.timeout_ms.filter(|&t| t != 0).unwrap_or(EXCHANGE_TIMEOUT_MS); // JS `step.timeoutMs || 1500`
    listen(hid, path, accept, timeout_ms)
}

/// tabled.js `takenReportId`: collection path -> the report id Windows took a write with.
static TAKEN_REPORT_ID: LazyLock<Mutex<HashMap<CString, u8>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// tabled.js `exchangeTryingIds`: the request with each of `report_ids` as its first byte (the one
/// Windows took last time first), the next one only while Windows refuses the write. An id that
/// was written but got no answer is remembered too.
fn exchange_trying_ids<P: HidPort + ?Sized>(
    hid: &mut P,
    channel: &Channel,
    step: &Step,
    report_ids: &[u8],
    request: &[u8],
    accept: &mut dyn FnMut(&[u8]) -> Option<Part>,
) -> Res<Part> {
    let path = channel.path.as_c_str();
    let known = lock(&TAKEN_REPORT_ID).get(path).copied();
    let ids: Vec<u8> = match known {
        None => report_ids.to_vec(),
        Some(known) => std::iter::once(known).chain(report_ids.iter().copied().filter(|&id| id != known)).collect(),
    };
    let tail = request.get(1..).unwrap_or_default();
    for (i, &id) in ids.iter().enumerate() {
        let framed: Vec<u8> = std::iter::once(id).chain(tail.iter().copied()).collect();
        match exchange(hid, path, &framed, accept, step.timeout_ms.unwrap_or(EXCHANGE_TIMEOUT_MS), None) {
            Ok(result) => {
                lock(&TAKEN_REPORT_ID).insert(path.to_owned(), id);
                return Ok(result);
            }
            Err(e) => {
                let was_refused = refused(&e);
                if !was_refused {
                    lock(&TAKEN_REPORT_ID).insert(path.to_owned(), id); // written, just no answer
                }
                if !was_refused || i == ids.len() - 1 {
                    return Err(e);
                }
            }
        }
    }
    Err("Cannot write: no report id was taken".into())
}

/// tabled.js `WAITING`: not a failure, the device sends its level now and then.
pub const WAITING: &str = "waiting for the device to send its level";

/// tabled.js `listen`: the newest usable report that queued up since the last read, else one that comes
/// within `timeoutMs`.
fn listen_only<P: HidPort + ?Sized>(hid: &mut P, path: &CStr, step: &Step, accept: &mut dyn FnMut(&[u8]) -> Option<Part>) -> Res<Part> {
    hid.acquire(path)?;
    let queued = hid.read_queued(path)?.iter().filter_map(|f| accept(f)).last();
    if let Some(newest) = queued {
        return Ok(newest);
    }
    let timeout_ms = step.timeout_ms.filter(|&t| t != 0).unwrap_or(EXCHANGE_TIMEOUT_MS);
    listen(hid, path, accept, timeout_ms).map_err(|e| if timed_out(&e) { WAITING.to_string() } else { e })
}

/// tabled.js `runStep`: one step on one collection. The parser sees the reading so far; the
/// request is built once per step.
pub fn run_step<P: HidPort + ?Sized>(hid: &mut P, channel: &Channel, step: &Step, product_id: u16, reading: &Partial) -> Res<Part> {
    if step.request.skips(reading) {
        return Ok(Part::empty()); // a step the earlier ones made needless
    }
    let request = step.request.build(reading);
    // What the step's parser noted from earlier frames (Fields::note) is part of what it sees next.
    let mut seen = reading.clone();
    let mut accept = |frame: &[u8]| match (step.parse)(frame, product_id, &seen) {
        Some(Part::Fields(f)) if f.keep_listening => {
            seen.merge(&f);
            None
        }
        other => other,
    };
    match step.via {
        Via::Feature => return feature_read(hid, channel, step, request.as_deref(), reading, &mut accept),
        Via::FeatureInput => return feature_then_input(hid, channel, step, request.as_deref(), &mut accept),
        Via::Listen => return listen_only(hid, channel.path.as_c_str(), step, &mut accept),
        Via::Exchange => {}
    }
    let request = request.unwrap_or_default();
    if let Some(report_ids) = &step.report_ids {
        return exchange_trying_ids(hid, channel, step, report_ids, &request, &mut accept);
    }
    let path = channel.path.as_c_str();
    if step.no_reply {
        hid.acquire(path)?;
        hid.write(path, &request)?;
        sleep_ms(step.wait_ms.unwrap_or(50));
        return Ok(Part::empty());
    }
    exchange(hid, path, &request, &mut accept, step.timeout_ms.unwrap_or(EXCHANGE_TIMEOUT_MS), step.again_ms)
}

/// tabled.js `runSteps`: the steps in order, each one's fields merged into the reading. An OFFLINE
/// answer is "<kind> is off"; steps that never gave a level are "waiting for device to report".
/// An `optional` step may stay unanswered or be refused; its "off" counts only while there is no level.
/// A step may pass something to the next (a `_` key); it isn't part of the reading.
pub fn run_steps<P: HidPort + ?Sized>(hid: &mut P, channel: &Channel, entry: &Entry, steps: &[Step], product_id: u16) -> Res<Reading> {
    let mut reading = Partial::default();
    for step in steps {
        if step.off_if.is_some_and(|key| reading.scratch_value(key).is_some()) {
            return Err(format!("{} is off", entry.kind));
        }
        let part = match run_step(hid, channel, step, product_id, &reading) {
            Err(e) if step.silent_is_off && timed_out(&e) => return Err(format!("{} is off", entry.kind)),
            Ok(Part::Fail(_)) | Err(_) if step.optional => Part::empty(),
            part => part?,
        };
        match part {
            Part::Offline if step.optional && reading.capacity.is_some() => {}
            Part::Offline => return Err(format!("{} is off", entry.kind)),
            Part::Fail(message) => return Err(message),
            Part::Fields(fields) => reading.merge(&fields),
        }
    }
    let capacity = reading.capacity.ok_or_else(|| "waiting for device to report".to_string())?;
    Ok(Reading { capacity, charging: reading.charging, voltage_mv: reading.voltage_mv, parts: None, model: None })
}

/// tabled.js `readChannel`: the steps, then the fallback steps when they got no answer at all
/// (a timeout), or with `fallback_on_refusal` when Windows refused the request.
fn read_channel<P: HidPort + ?Sized>(hid: &mut P, channel: &Channel, entry: &Entry, product_id: u16) -> Res<Reading> {
    if let Some((_, own)) = entry.steps_on.iter().find(|(page, _)| *page == channel.usage_page) {
        return run_steps(hid, channel, entry, own, product_id); // a collection the maker reads another way
    }
    match run_steps(hid, channel, entry, &entry.steps, product_id) {
        Ok(reading) => Ok(reading),
        Err(e) => {
            let was_refused = entry.fallback_on_refusal && refused_any(&e);
            match &entry.fallback_steps {
                Some(fallback) if was_refused || timed_out(&e) => run_steps(hid, channel, entry, fallback, product_id),
                _ => Err(e),
            }
        }
    }
}

/// tabled.js `lastWake`: collection path -> when its wake was last sent.
static LAST_WAKE: LazyLock<Mutex<HashMap<CString, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// tabled.js `wake`: an entry's wake is a request a silent receiver needs before it answers
/// (HECATE's ED 01), sent to its own collection when nothing answered, at most once per
/// [`WAKE_COOLDOWN`] for each collection, and then the read is tried once more. `false` when it
/// wasn't sent (no such collection, too soon, or the write failed; a failed write still counts for
/// the cooldown).
fn wake<P: HidPort + ?Sized>(hid: &mut P, device: &LogicalDevice, entry: &Entry) -> bool {
    let Some(wake) = &entry.wake else { return false };
    let channels = channels_for(device, Some(&wake.channel));
    let Some(channel) = channels.first() else { return false };
    let path = channel.path.as_c_str();
    {
        let mut last = lock(&LAST_WAKE);
        if last.get(path).is_some_and(|at| at.elapsed() < WAKE_COOLDOWN) {
            return false;
        }
        last.insert(path.to_owned(), Instant::now());
    }
    if hid.acquire(path).is_err() || hid.write(path, &wake.request).is_err() {
        return false;
    }
    sleep_ms(wake.wait_ms.unwrap_or(200));
    true
}

/// tabled.js `readBattery` for a known entry: every collection it names, until one reads. An
/// "is off" or "no battery level" answer ends it at once (the dongle answered: no other collection
/// will do better), so its message isn't replaced by another collection's timeout. When nothing
/// answered and the entry has a wake, the wake is sent and everything tried once more.
///
/// Several of these protocols have no "off" answer: the dongle just stays silent, which
/// HeadsetControl and rivalcfg both read as the device being unavailable, so silence is
/// "<kind> is not answering", except for a device on its cable (`wired`).
pub fn read_entry<P: HidPort + ?Sized>(hid: &mut P, device: &LogicalDevice, entry: &Entry) -> Res<Reading> {
    let mut last_error = "no command channel".to_string();
    let mut silent = false;
    for attempt in 0..2 {
        for channel in channels_for(device, entry.channel.as_deref()) {
            match read_channel(hid, channel, entry, device.product_id) {
                Ok(reading) => return Ok(reading),
                Err(e) => {
                    if timed_out(&e) {
                        silent = true;
                    }
                    let answered = dongle_answered(&e);
                    last_error = e;
                    if answered {
                        break;
                    }
                }
            }
        }
        if attempt > 0 || !silent || entry.wake.is_none() || dongle_answered(&last_error) {
            break;
        }
        if !wake(hid, device, entry) {
            break;
        }
    }
    if silent && !entry.wired && !dongle_answered(&last_error) {
        return Err(format!("{} is not answering", entry.kind));
    }
    Err(last_error)
}

/// tabled.js `readBattery`.
pub fn read_battery<P: HidPort + ?Sized>(hid: &mut P, device: &LogicalDevice) -> Res<Reading> {
    let entry = table::find(device).ok_or_else(|| "unsupported device".to_string())?;
    read_entry(hid, device, entry)
}

impl Driver for Tabled {
    fn id(&self) -> &'static str {
        "tabled"
    }

    fn matches(&self, device: &LogicalDevice) -> bool {
        matches(device)
    }

    fn read_battery(&self, hid: &mut Hid, device: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        // Cards for HS6209 receivers (1EA7 and others) saved while the table read them have their own
        // driver now (upgrade-electron 028c888).
        if super::hs6209::matches(device) {
            return super::hs6209::read_battery(hid, device);
        }
        // The same for ASUS's SPEEDNOVA receiver, which can hold a keyboard as well as a mouse
        // (upgrade-electron ba2d6f5).
        if super::rog_omni::RogOmni.matches(device) {
            return super::rog_omni::RogOmni.read_battery(hid, device, None);
        }
        read_battery(hid, device)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::drivers::table::helpers::*;
    use crate::drivers::table::Fields;
    use crate::hid::ERR_WRITE;

    /// A scripted HID device for every path (the FakeDevice of test/tabled.test.js): reads come
    /// from `reads` (an empty one is a read that timed out), then `answer` forever if set, else
    /// nothing; feature reads from `features`, else just the report id.
    #[derive(Default)]
    struct Fake {
        reads: VecDeque<Vec<u8>>,
        answer: Option<Vec<u8>>,
        features: VecDeque<Vec<u8>>,
        /// A write this says no to fails the way Windows refuses one.
        refuse: Option<fn(&[u8]) -> bool>,
        /// `readQueued` does nothing (test/check-1201b.test.js's fake session).
        queued_noop: bool,
        /// Only this collection answers; reads on the others come back empty.
        only_path: Option<&'static str>,
        /// Every write, refused ones too: (path, bytes).
        sent: Vec<(String, Vec<u8>)>,
        features_sent: Vec<Vec<u8>>,
        last_get: Option<(u8, usize)>,
        /// Feature reads at any other buffer length are refused, as Windows refuses them.
        feature_length_only: Option<usize>,
        acquires: usize,
        reads_done: usize,
    }

    impl HidPort for Fake {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            self.acquires += 1;
            Ok(())
        }
        fn read(&mut self, path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
            self.reads_done += 1;
            if self.only_path.is_some_and(|only| path.to_bytes() != only.as_bytes()) {
                return Ok(Vec::new());
            }
            Ok(self.reads.pop_front().or_else(|| self.answer.clone()).unwrap_or_default())
        }
        fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
            let mut frames = Vec::new();
            if self.queued_noop {
                return Ok(frames);
            }
            while frames.len() < 64 {
                let frame = self.read(path, 0)?;
                if frame.is_empty() {
                    break;
                }
                frames.push(frame);
            }
            Ok(frames)
        }
        fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
            self.sent.push((path.to_string_lossy().into_owned(), bytes.to_vec()));
            if self.refuse.is_some_and(|no| no(bytes)) {
                return Err(ERR_WRITE.to_string());
            }
            Ok(bytes.len())
        }
        fn get_feature_report(&mut self, _path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
            self.last_get = Some((report_id, length));
            if self.feature_length_only.is_some_and(|only| length != only) {
                return Err(crate::hid::ERR_GET_FEATURE.to_string());
            }
            Ok(self.features.pop_front().unwrap_or_else(|| vec![report_id]))
        }
        fn send_feature_report(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
            self.features_sent.push(bytes.to_vec());
            Ok(())
        }
    }

    impl Fake {
        fn writes(&self) -> Vec<Vec<u8>> {
            self.sent.iter().map(|(_, bytes)| bytes.clone()).collect()
        }
    }

    fn channel(path: &str, usage_page: u16, usage: u16, interface: i32) -> Channel {
        Channel { path: CString::new(path).unwrap(), usage_page, usage, interface }
    }

    /// A logical device with these collections (usage page, usage, interface, path).
    fn device(vendor_id: u16, product_id: u16, product: &str, channels: &[(u16, u16, i32, &str)]) -> LogicalDevice {
        let mut d = crate::device::test_device(vendor_id, product_id, product, &[]);
        d.channels = channels.iter().map(|&(page, usage, iface, path)| channel(path, page, usage, iface)).collect();
        d
    }

    /// test/tabled.test.js `entryOf`: `{ name: 'test', kind: 'mouse', ...fields }`.
    fn entry_of(steps: Vec<Step>) -> Entry {
        Entry { steps, ..Entry::new("test", "mouse", 0, &[]) }
    }

    fn paths(channels: &[&Channel]) -> Vec<String> {
        channels.iter().map(|c| c.path_str()).collect()
    }

    // test/tabled.test.js

    #[test]
    fn a_feature_step_sends_its_request_and_reads_the_feature_report_back() {
        let mut dev = Fake { features: VecDeque::from([vec![0xff, 0x01], vec![0xff, 0x0f, 42]]), ..Default::default() };
        let step = Step::feature(0xff, 64, |f, _, _| (f.get(1) == Some(&0x0f)).then(|| Part::level(f[2])))
            .with_request(vec![0xff, 0x0a])
            .with_wait(1);
        let entry = entry_of(vec![step]);
        let reading = run_steps(&mut dev, &channel("t-1", 0xff00, 1, 0), &entry, &entry.steps, 1).unwrap();
        assert_eq!(reading.capacity, 42);
        assert_eq!(dev.features_sent, [vec![0xff, 0x0a]]);
        assert_eq!(dev.last_get, Some((0xff, 65)), "at least 65: Windows wants the collection's full length");
    }

    #[test]
    fn a_short_feature_read_asks_with_a_buffer_of_at_least_65_bytes() {
        let mut dev = Fake { features: VecDeque::from([vec![0x49, 70]]), ..Default::default() };
        let entry = entry_of(vec![Step::feature(0x49, 2, |f, _, _| (f.first() == Some(&0x49)).then(|| Part::level(f[1]))).with_wait(1)]);
        assert_eq!(run_steps(&mut dev, &channel("t-2", 0xff00, 1, 0), &entry, &entry.steps, 1).unwrap().capacity, 70);
        assert_eq!(dev.last_get, Some((0x49, 65)));
        assert!(dev.features_sent.is_empty(), "a feature step without a request only reads");
    }

    #[test]
    fn a_receiver_that_refuses_the_padded_buffer_is_asked_again_at_its_own_length_redragon_m602_ks_271() {
        let mut dev = Fake { features: VecDeque::from([vec![0x05, 0x90, 0x11, 70, 0, 0, 0, 0]]), feature_length_only: Some(8), ..Default::default() };
        let entry = table::devices().iter().find(|e| e.name == "Redragon M602-KS").expect("the M602-KS entry");
        let reading = run_steps(&mut dev, &channel("t-271", 0xff00, 1, 1), entry, &entry.steps, 1).unwrap();
        assert_eq!(reading.capacity, 70);
        assert_eq!(dev.last_get, Some((0x05, 8)));
        assert_eq!(dev.features_sent, [pad(&[0x05, 0x90], 8), pad(&[0x05, 0x90], 8)], "the request goes again on the reopened handle");
        assert_eq!(dev.acquires, 2, "the refused read dropped the handle, so it is opened again");
    }

    #[test]
    fn the_delux_m800_retry_at_its_own_length_sends_a_new_sequence_number_428() {
        let mut answer = vec![0u8; 33];
        answer[0] = 0x0c;
        answer[2] = 0x20;
        answer[18] = 64;
        answer[19] = 1;
        let mut dev = Fake { features: VecDeque::from([answer]), feature_length_only: Some(33), ..Default::default() };
        let entry = table::devices().iter().find(|e| e.name == "Delux M800 Pro").expect("the Delux M800 entry");
        let reading = run_steps(&mut dev, &channel("t-428", 0xff00, 1, 0), entry, &entry.steps, 1).unwrap();
        assert_eq!((reading.capacity, reading.charging), (64, Some(true)));
        assert_eq!(dev.features_sent.len(), 2);
        assert_ne!(dev.features_sent[0][4], dev.features_sent[1][4], "a fresh sequence number");
        assert_eq!(dev.features_sent[1][..4], [0x0c, 0x01, 0x20, 0x00]);
        assert_eq!(dev.last_get, Some((0x0c, 33)));
    }

    // test/check-1222.test.js 'Fantech WG9RD b6a4:40a1 is asked as YXT's own web driver asks it' (#593)
    #[test]
    fn fantech_wg9rd_is_asked_as_yxts_own_web_driver_asks_it_593() {
        let d = device(0xb6a4, 0x40a1, "Fantech KANATA WIRELESS WG9RD 2.4GHz", &[
            (1, 2, 0, "p0"), (1, 6, 0, "p1"), (0x0c, 1, 0, "p2"), (1, 0x80, 0, "p3"), (0xff00, 1, 0, "p4"), (0xff01, 1, 0, "p5"),
        ]);
        assert_eq!(crate::drivers::detect(&d).map(|d| d.id()), Some("tabled"));
        let entry = table::find(&d).expect("the WG9RD entry");
        assert_eq!(paths(&channels_for(&d, entry.channel.as_deref())), ["p5"]);
        let answer = |state: [u8; 3]| pad(&[&[0x06, 0, 0, 0x81, 1, 0, 0, 0, 3][..], &state[..]].concat(), 41);
        let echo = || answer([0, 0, 0]); // our request, before the answer is there
        let read = |features: Vec<Vec<u8>>| {
            let mut dev = Fake { features: features.into(), feature_length_only: Some(41), ..Default::default() };
            let reading = read_channel(&mut dev, &channel("p5", 0xff01, 1, 0), entry, 0x40a1);
            (reading.map(|r| (r.capacity, r.charging)), dev)
        };
        let (reading, dev) = read(vec![echo(), answer([1, 68, 2])]);
        assert_eq!(reading, Ok((68, Some(false))));
        assert_eq!(dev.last_get, Some((0x06, 41)), "Windows takes only the exact size");
        assert_eq!(dev.features_sent[0].len(), 41);
        assert_eq!((&dev.features_sent[0][..4], &dev.features_sent[0][5..9]), (&[6, 0, 0, 0x81][..], &[0, 0, 0, 3][..]));
        assert_ne!(dev.features_sent[0][4], dev.features_sent[1][4], "a fresh sequence number");
        assert_eq!(read(vec![echo(), answer([1, 0x80 | 45, 2])]).0, Ok((45, Some(true))));
        assert_eq!(read(vec![answer([0, 0, 2])]).0, Err("mouse is off".to_string()));
        // Nothing but our own request in the first round (5 tries): it is asked a second time.
        let (reading, dev) = read((0..5).map(|_| echo()).chain([answer([1, 75, 2])]).collect());
        assert_eq!(reading, Ok((75, Some(false))));
        assert_eq!(dev.features_sent.len(), 4, "each round is asked again at the report's own size");
        // A keyboard id of the same maker is not read.
        assert!(table::find(&crate::device::test_device(0xb6a4, 0x4101, "", &[(0xff01, 1)])).is_none());
    }

    // test/check-1228.test.js 'YXT mice: on the cable the link byte is 0 and does not mean off (frames of a GB-WM18W)'
    // and 'YXT mice: on the receiver a link byte of 0 is still off, whatever the product id'
    #[test]
    fn yxt_mice_on_the_cable_the_link_byte_is_0_and_does_not_mean_off() {
        let entry = |id: u16| table::find(&device(0xb6a4, id, "", &[(0xff01, 1, 0, "a")])).expect("a YXT entry");
        let answer = |link: u8, level: u8| pad(&[0x06, 0, 0, 0x81, 1, 0, 0, 0, 3, link, level, 0x03], 41);
        let p = Partial::default();
        for step in [&entry(0x4000).steps[0], &entry(0x4000).fallback_steps.as_ref().unwrap()[0], &entry(0x40a0).steps[0]] {
            assert_eq!((step.parse)(&answer(0, 0xe4), 0x4000, &p), Some(Part::new(100, true)));
            assert_eq!((step.parse)(&yxt_request(0), 0x4000, &p), None, "our own question read back");
            assert_eq!((step.parse)(&pad(&[0x06], 41), 0x4000, &p), None, "asleep: an empty report");
        }
        let receiver = &entry(0x4001).steps[0];
        assert_eq!((receiver.parse)(&answer(0, 0xe4), 0x4001, &p), Some(OFFLINE));
        assert_eq!((receiver.parse)(&answer(1, 0x64), 0x4001, &p), Some(Part::new(100, false)));
        assert_eq!((receiver.parse)(&answer(1, 0xe4), 0x4001, &p), Some(Part::new(100, true)));
        // and through the app's own read
        let mut dev = Fake { features: VecDeque::from([answer(0, 0xe4)]), ..Default::default() };
        let reading = read_battery(&mut dev, &device(0xb6a4, 0x4000, "", &[(0xff01, 1, 0, "a")])).unwrap();
        assert_eq!((reading.capacity, reading.charging), (100, Some(true)));
    }

    // test/check-1226.test.js 'the CY receiver b832:0011 (FURYCUBE G11): YXT's question with 10 at byte 2 (#640)'
    #[test]
    fn the_cy_receiver_b832_0011_is_asked_yxts_question_with_10_at_byte_2_640() {
        let d = device(0xb832, 0x0011, "Wireless Receiver", &[(0xff00, 1, 0, "a"), (0xff01, 1, 0, "b")]);
        let entry = table::find(&d).expect("the CY receiver's entry");
        assert_eq!(paths(&channels_for(&d, entry.channel.as_deref())), ["b"]);
        let reply = |link: u8, level: u8, two: u8| pad(&[0x06, 0, two, 0x81, 1, 0, 0, 0, 3, link, level, 0x08], 41);
        let read = |answer: Vec<u8>| {
            let mut dev = Fake { features: VecDeque::from([answer]), ..Default::default() };
            let reading = read_battery(&mut dev, &d);
            (reading.map(|r| (r.capacity, r.charging)), dev)
        };
        let (reading, dev) = read(reply(1, 0x1f, 0x10));
        assert_eq!(reading, Ok((31, Some(false))), "the captured answer");
        let question = dev.features_sent[0].clone();
        assert_eq!((question.len(), &question[..4], &question[5..9]), (41, &[6, 0, 0x10, 0x81][..], &[0, 0, 0, 3][..]));
        assert_eq!(read(reply(1, 0x9f, 0x10)).0, Ok((31, Some(true))));
        assert_eq!(read(reply(0, 0x1f, 0x10)).0, Err("mouse is off".to_string()));
        // another selector's answer, our own question read back, and asleep: an empty report
        let parse = |f: &[u8]| (entry.steps[0].parse)(f, 0x0011, &Partial::default());
        assert_eq!(parse(&reply(1, 0x1f, 0x00)), None);
        assert_eq!(parse(&question), None);
        assert_eq!(parse(&pad(&[0x06], 41)), None);
        assert!(crate::unconfirmed::IDS.contains(&"b832:0011"));
        // YXT's own mice are still asked with 00 there: fantech_wg9rd_is_asked_as_yxts_own_web_driver_asks_it_593
    }

    /// test/check-1226.test.js's receiver 25a7:2420: what it gives back for FD and for FB (none: all zeros).
    fn read_2420(fd: &[u8], fb: &[u8]) -> (Res<(u8, Option<bool>)>, Vec<u8>) {
        struct Receiver<'a> {
            fd: &'a [u8],
            fb: &'a [u8],
            asked: Vec<u8>,
        }
        impl HidPort for Receiver<'_> {
            fn acquire(&mut self, _: &CStr) -> Res<()> {
                Ok(())
            }
            fn read(&mut self, _: &CStr, _: i32) -> Res<Vec<u8>> {
                Ok(Vec::new())
            }
            fn read_queued(&mut self, _: &CStr) -> Res<Vec<Vec<u8>>> {
                Ok(Vec::new())
            }
            fn write(&mut self, _: &CStr, bytes: &[u8]) -> Res<usize> {
                Ok(bytes.len())
            }
            fn get_feature_report(&mut self, _: &CStr, _: u8, _: usize) -> Res<Vec<u8>> {
                let answer = if self.asked.last() == Some(&0xfd) { self.fd } else { self.fb };
                Ok(pad(&[&[0], answer].concat(), 65))
            }
            fn send_feature_report(&mut self, _: &CStr, bytes: &[u8]) -> Res<()> {
                self.asked.push(bytes[1]);
                Ok(())
            }
        }
        let d = device(0x25a7, 0x2420, "2.4G Wireless Device", &[(1, 6, 0, "akko-1226")]);
        let mut port = Receiver { fd, fb, asked: Vec::new() };
        let reading = read_battery(&mut port, &d).map(|r| (r.capacity, r.charging));
        (reading, port.asked)
    }

    // test/check-1226.test.js 'ROYALAXE on 25a7:2420: FB alone when FD gets no answer, with the frames an R87 gave (#642)'
    #[test]
    fn royalaxe_on_25a7_2420_fb_alone_when_fd_gets_no_answer_642() {
        let (awake, asked) = read_2420(&[], &[0x01, 0x5a, 0x00, 0x01, 0x00, 0x01]);
        assert_eq!(awake, Ok((90, Some(false))));
        assert_eq!((asked.first(), asked.last()), (Some(&0xfd), Some(&0xfb)));
        assert_eq!(read_2420(&[], &[0x01, 0x5f, 0x01, 0x01, 0x00, 0x01]).0, Ok((95, Some(true))));
        assert_eq!(read_2420(&[], &[0x00, 0x55, 0x00, 0x00, 0x00, 0x00]).0, Err("keyboard is off".into()));
        for silent in [&[][..], &[0x01, 0x5a, 0x00, 0x01, 0x00, 0x00]] {
            // all zeros is no answer, not 0 %; and another firmware's tail
            let err = read_2420(&[], silent).0.unwrap_err();
            assert!(err.contains("not answering"), "{err}");
        }
    }

    // test/check-1226.test.js 'Akko on 25a7:2420: a resting keyboard is off or asleep, not "not answering" (measured frames)'
    #[test]
    fn akko_on_25a7_2420_a_resting_keyboard_is_off_not_silent() {
        let akko = [0xaa, 0x55, 0x01];
        assert_eq!(read_2420(&akko, &[0x01, 0x3a, 0x00, 0x01]).0, Ok((58, Some(false))));
        assert_eq!(read_2420(&akko, &[0x01, 0x3d, 0x01, 0x01]).0, Err("keyboard is off".into()));
        assert_eq!(read_2420(&akko, &[0x00, 0x3d, 0x01, 0x00]).0, Err("keyboard is off".into()));
        let err = read_2420(&akko, &[0xfb]).0.unwrap_err(); // our own question handed back
        assert!(err.contains("not answering"), "{err}");
    }

    #[test]
    fn a_fixed_request_is_sent_again_as_it_was() {
        let mut dev = Fake { features: VecDeque::from([vec![0x05, 0x90, 0x11, 40]]), feature_length_only: Some(8), ..Default::default() };
        let entry = entry_of(vec![Step::feature(0x05, 8, |f, _, _| (f.get(1) == Some(&0x90)).then(|| Part::level(f[3]))).with_request(pad(&[0x05, 0x90, 0x07], 8)).with_wait(0)]);
        assert_eq!(run_steps(&mut dev, &channel("t-429", 0xff00, 1, 0), &entry, &entry.steps, 1).unwrap().capacity, 40);
        assert_eq!(dev.features_sent, [pad(&[0x05, 0x90, 0x07], 8), pad(&[0x05, 0x90, 0x07], 8)]);
    }

    #[test]
    fn a_feature_read_refused_at_its_own_length_is_not_asked_again() {
        // Asked at 65 already (a step of 0 or 65+ bytes): the refusal is the answer.
        for length in [0, 64, 65, 100] {
            let mut dev = Fake { feature_length_only: Some(7), ..Default::default() };
            let entry = entry_of(vec![Step::feature(0x05, length, |f, _, _| Some(Part::level(f[0]))).with_request(vec![0x05, 0x90]).with_wait(0)]);
            let err = run_steps(&mut dev, &channel("t-272", 0xff00, 1, 0), &entry, &entry.steps, 1).unwrap_err();
            let asked_again = length != 0 && length < 65;
            assert!(err.contains(crate::hid::ERR_GET_FEATURE), "{length}: {err}");
            assert_eq!(dev.features_sent.len(), if asked_again { 2 } else { 1 }, "{length}");
            assert_eq!(dev.last_get, Some((0x05, if asked_again { length } else { length.max(65) })), "{length}");
        }
    }

    #[test]
    fn after_a_refused_padded_read_the_remaining_tries_keep_the_own_length() {
        let mut dev = Fake { features: VecDeque::from([vec![0x05, 0x01], vec![0x05, 0x90, 0x11, 55]]), feature_length_only: Some(8), ..Default::default() };
        let entry = entry_of(vec![Step::feature(0x05, 8, |f, _, _| (f.get(1) == Some(&0x90)).then(|| Part::level(f[3]))).with_request(pad(&[0x05, 0x90], 8)).with_wait(0)]);
        assert_eq!(run_steps(&mut dev, &channel("t-273", 0xff00, 1, 0), &entry, &entry.steps, 1).unwrap().capacity, 55);
        assert_eq!(dev.features_sent.len(), 2, "asked again once, not on every try");
        assert_eq!(dev.acquires, 2);
        assert_eq!(dev.last_get, Some((0x05, 8)));
    }

    #[test]
    fn a_feature_input_step_sends_a_feature_report_and_reads_the_answer_as_input() {
        let mut dev = Fake { reads: VecDeque::from([vec![], vec![0x27, 0x01, 0x00, 0, 0, 0, 0, 77]]), ..Default::default() };
        let step = Step::new(vec![0x24, 0x01], |f, _, _| (f.first() == Some(&0x27)).then(|| Part::level(f[7]))).with_via(Via::FeatureInput);
        let entry = entry_of(vec![step]);
        assert_eq!(run_steps(&mut dev, &channel("t-3", 0xff07, 0x0222, 0), &entry, &entry.steps, 1).unwrap().capacity, 77);
        assert_eq!(dev.features_sent, [vec![0x24, 0x01]]);
        assert!(dev.sent.is_empty(), "nothing goes out as an output report");
    }

    #[test]
    fn a_no_reply_step_only_writes_and_a_request_can_be_made_fresh_each_time() {
        let mut dev = Fake { reads: VecDeque::from([vec![], vec![0x07, 55]]), ..Default::default() }; // nothing queued, then the answer
        let seq = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
        let counter = seq.clone();
        let entry = entry_of(vec![
            Step::no_reply(vec![0x06, 0x01], 1),
            Step::dynamic(
                move |_| vec![0x07, counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1],
                |f, _, _| (f.first() == Some(&0x07)).then(|| Part::level(f[1])),
            ),
        ]);
        assert_eq!(run_steps(&mut dev, &channel("t-4", 0xff00, 1, 0), &entry, &entry.steps, 1).unwrap().capacity, 55);
        assert_eq!(dev.writes(), [vec![0x06, 0x01], vec![0x07, 1]]);
    }

    // test/protocols.test.js

    #[test]
    fn a_table_entry_only_opens_the_collection_the_protocol_lives_on() {
        let d = device(0x1038, 0x2202, "Arctis Nova 7", &[(0x0c, 1, 0, "a"), (0xffc0, 1, 3, "b")]);
        assert_eq!(paths(&channels_for(&d, Some(&[NOVA_CHANNEL]))), ["b"]);
    }

    // 'MCHOSE 2.4G keyboards read the func config block (command 5), on the collection with no usage'
    #[test]
    fn usage_null_asks_for_the_collection_with_no_usage() {
        let d = device(0x3837, 0x3033, "MCHOSE", &[(1, 6, -1, "kbd"), (1, 0, -1, "cmd"), (0xff31, 0x74, -1, "v")]);
        assert_eq!(paths(&channels_for(&d, Some(&[Rule::page(1).no_usage()]))), ["cmd"]);
    }

    // 'Logitech G535 tries the HID++ collection first, then the media-key one HeadsetControl uses'
    #[test]
    fn a_list_of_rules_is_tried_rule_by_rule() {
        let d = device(0x046d, 0x0ac4, "G535", &[(0x0c, 1, 3, "media"), (0xff43, 0x0202, 3, "hidpp")]);
        let rules = [LOGITECH_CHANNEL, Rule::page(0x0c).usage(1).interface(3)];
        assert_eq!(paths(&channels_for(&d, Some(&rules))), ["hidpp", "media"]);
    }

    #[test]
    fn without_rules_every_vendor_collection_is_a_candidate_once() {
        let d = device(1, 2, "x", &[(0x01, 2, 0, "m"), (0xff00, 1, 1, "a"), (0x0c, 1, 2, "c"), (0xffc0, 0, 3, "b")]);
        assert_eq!(paths(&channels_for(&d, None)), ["a", "b"]);
        // a collection two rules name is taken once, where the first names it
        let both = [Rule::any().interface(3), Rule::page(0xff00), Rule::page(0xffc0)];
        assert_eq!(paths(&channels_for(&d, Some(&both))), ["b", "a"]);
        assert!(channels_for(&d, Some(&[])).is_empty(), "an empty list names nothing");
        // node-hid leaves a 0 out, so a rule asking for page or usage 0 matches nothing
        assert!(channels_for(&d, Some(&[Rule { usage_page: Some(0), ..Default::default() }])).is_empty());
        assert!(channels_for(&d, Some(&[Rule::page(0xffc0).usage(0)])).is_empty());
        assert_eq!(paths(&channels_for(&d, Some(&[Rule::page(0xffc0).no_usage()]))), ["b"]);
    }

    // 'a table device whose dongle never answers is not answering, unless it is on its cable'
    // (the JS stubs exchange to time out; here the device never answers, with short timeouts)
    #[test]
    fn a_dongle_that_never_answers_is_not_answering_unless_on_its_cable() {
        let mut dev = Fake::default();
        let quick = |s: Step| s.with_timeout(20);
        let alpha = Entry {
            steps: vec![
                quick(alpha_step(0x03, |f, _| Some(if f[3] == 0x01 { OFFLINE } else { Part::empty() }))),
                quick(alpha_step(0x0c, |f, _| Some(Part::charging(f[3] == 0x01)))),
                quick(alpha_step(0x0b, |f, _| Some(Part::level(clamp_percent(f[3].into()))))),
            ],
            ..Entry::new("HyperX Cloud Alpha Wireless", "headset", HP, &[0x098d])
        };
        let d = device(0x03f0, 0x098d, "Cloud Alpha", &[(0xff00, 0, -1, "never-a"), (0xff01, 0, -1, "never-b")]);
        assert_eq!(read_entry(&mut dev, &d, &alpha), Err("headset is not answering".into()));
        assert_eq!(dev.sent.len(), 2, "the first step on each collection, no wake");
        let cable = Entry {
            wired: true,
            channel: Some(vec![Rule::any().interface(3)]),
            steps: vec![quick(Step::new(vec![0x00, 0x92], aerox_battery))],
            ..Entry::new("SteelSeries Aerox and Prime Wireless (cable)", "mouse", STEELSERIES, &[0x183a])
        };
        let c = device(0x1038, 0x183a, "Aerox", &[(0xffc0, 0, 3, "never-c")]);
        assert_eq!(read_entry(&mut dev, &c, &cable), Err(TIMEOUT.into()));
    }

    // test/check-1201b.test.js

    #[test]
    fn report_ids_are_tried_while_windows_refuses_and_the_taken_one_comes_first_next_time() {
        let mut answer = vec![0x03, 0x55, 0x01, 0x80, 0x20, 0x00, 55, 2];
        answer.extend([0u8; 40]);
        let mut dev = Fake { answer: Some(answer), queued_noop: true, refuse: Some(|req| req[0] != 3), ..Default::default() };
        let af82 = Entry {
            product: Some(table::re(r"(?i)^2\.4G$")),
            channel: Some(vec![Rule::page(0x00c0).usage(0x01), Rule::page(0xff00).usage(0x0e)]),
            steps: vec![Step::new(vec![0x00, 0x55, 0xaa, 0x80], ajazz_mkbms).with_report_ids((0..=10).collect())],
            ..Entry::new("AJAZZ AF82 (2.4G dongle)", "keyboard", 0x05ac, &[0x024f])
        };
        let d = device(0x05ac, 0x024f, "2.4G", &[(0xc0, 1, -1, "check-1201b-p1")]);
        assert_eq!(read_entry(&mut dev, &d, &af82), Ok(Reading::new(55, false)));
        let ids: Vec<u8> = dev.writes().iter().map(|w| w[0]).collect();
        assert_eq!(ids, [0, 1, 2, 3]);
        assert_eq!(dev.writes()[3], [0x03, 0x55, 0xaa, 0x80], "the rest of the request stays");
        dev.sent.clear();
        read_entry(&mut dev, &d, &af82).unwrap();
        let ids: Vec<u8> = dev.writes().iter().map(|w| w[0]).collect();
        assert_eq!(ids, [3], "the id Windows took is tried first");
    }

    #[test]
    fn a_refused_last_report_id_is_refused_and_no_ids_is_its_own_error() {
        let mut dev = Fake { refuse: Some(|_| true), ..Default::default() };
        let refusing = entry_of(vec![Step::new(vec![0x00, 0x01], |_, _, _| None).with_report_ids(vec![4, 5])]);
        let c = channel("ids-refused", 0xff00, 1, 0);
        assert_eq!(run_steps(&mut dev, &c, &refusing, &refusing.steps, 1), Err(ERR_WRITE.into()));
        assert_eq!(dev.writes(), [vec![4, 1], vec![5, 1]]);
        assert!(lock(&TAKEN_REPORT_ID).get(c.path.as_c_str()).is_none(), "nothing was taken");
        let none = entry_of(vec![Step::new(vec![0x00, 0x01], |_, _, _| None).with_report_ids(vec![])]);
        assert_eq!(run_steps(&mut dev, &c, &none, &none.steps, 1), Err("Cannot write: no report id was taken".into()));
        // an id that was written but got no answer is remembered, and tried first next time
        let mut quiet = Fake { refuse: Some(|w| w[0] == 4), ..Default::default() };
        let silent = entry_of(vec![Step::new(vec![0x00, 0x01], |_, _, _| None).with_report_ids(vec![4, 5, 6]).with_timeout(10)]);
        let q = channel("ids-silent", 0xff00, 1, 0);
        assert_eq!(run_steps(&mut quiet, &q, &silent, &silent.steps, 1), Err(TIMEOUT.into()));
        assert_eq!(quiet.writes(), [vec![4, 1], vec![5, 1]]);
        quiet.sent.clear();
        let _ = run_steps(&mut quiet, &q, &silent, &silent.steps, 1);
        assert_eq!(quiet.writes(), [vec![5, 1]]);
    }

    // test/recheck-1201.test.js

    #[test]
    fn hecate_collections_by_path_and_one_wake_per_cooldown() {
        let mut rx = hecate("HECATE G5 Max", &[0xa00b], 0xd0, "(?i)mi_03&col03", "(?i)mi_03&col04");
        rx.steps[0].timeout_ms = Some(20);
        rx.wake.as_mut().unwrap().wait_ms = Some(1);
        let d = device(
            0x35bb,
            0xa00b,
            "HECATE G5 Max",
            &[
                (0xff02, 2, -1, r"\\?\hid#vid_35bb&pid_a00b&mi_03&col04#x"),
                (0xff02, 2, -1, r"\\?\hid#vid_35bb&pid_a00b&mi_03&col03#x"),
                (0x0c, 1, -1, r"\\?\hid#vid_35bb&pid_a00b&mi_03&col02#x"),
            ],
        );
        let tail = |p: String| p[p.len() - 8..].to_string();
        let found: Vec<String> = paths(&channels_for(&d, rx.channel.as_deref())).into_iter().map(tail).collect();
        assert_eq!(found, ["&col03#x", "&col04#x"], "its own collection first, then the other 0xFF02 one");
        let mut dev = Fake::default();
        assert_eq!(read_entry(&mut dev, &d, &rx), Err("headset is not answering".into()));
        let wakes: Vec<String> = dev.sent.iter().filter(|(_, w)| w[0] == 0xed).map(|(p, _)| tail(p.clone())).collect();
        assert_eq!(wakes, ["&col04#x"], "one wake-up, to the LED collection");
        assert_eq!(dev.sent.iter().filter(|(_, w)| w[0] == 0xd0).count(), 4, "both collections, twice");
        dev.sent.clear();
        assert_eq!(read_entry(&mut dev, &d, &rx), Err("headset is not answering".into()));
        assert_eq!(dev.sent.iter().filter(|(_, w)| w[0] == 0xed).count(), 0, "not again within the cooldown");
        assert_eq!(dev.sent.len(), 2, "and no second attempt without it");
        lock(&LAST_WAKE).remove(d.channels[0].path.as_c_str());
    }

    #[test]
    fn a_wake_that_fails_to_write_still_waits_out_the_cooldown() {
        let mut entry = hecate("HECATE G5 MAX v2", &[0xa23f], 0xd0, "(?i)mi_04&col03", "(?i)mi_04&col04");
        entry.steps[0].timeout_ms = Some(10);
        entry.wake.as_mut().unwrap().wait_ms = Some(1);
        let d = device(0x35bb, 0xa23f, "v2", &[(0xff02, 2, -1, "wake-fails&mi_04&col03"), (0xff02, 2, -1, "wake-fails&mi_04&col04")]);
        let mut dev = Fake { refuse: Some(|w| w[0] == 0xed), ..Default::default() };
        assert_eq!(read_entry(&mut dev, &d, &entry), Err("headset is not answering".into()));
        assert_eq!(dev.sent.iter().filter(|(_, w)| w[0] == 0xd0).count(), 2, "no second attempt after a failed wake");
        assert!(lock(&LAST_WAKE).contains_key(d.channels[1].path.as_c_str()));
        lock(&LAST_WAKE).remove(d.channels[1].path.as_c_str());
    }

    // The rest of tabled.js

    #[test]
    fn an_off_answer_ends_the_read_at_once() {
        let mut dev = Fake { reads: VecDeque::from([vec![], vec![0x53, 0x01, 0x00]]), ..Default::default() };
        let entry = Entry { steps: hyperx_alpha2_steps(), ..Entry::new("HyperX Cloud Alpha 2 Wireless", "headset", HP, &[0x08be]) };
        let d = device(HP, 0x08be, "Alpha 2", &[(0xff13, 0xff00, -1, "off-a"), (0xff14, 1, -1, "off-b")]);
        assert_eq!(read_entry(&mut dev, &d, &entry), Err("headset is off".into()));
        assert_eq!(dev.writes(), [pad(&[0x52, 0x01], 64)], "the next collection is not asked");
    }

    #[test]
    fn steps_build_one_reading_and_scratch_keys_stay_out_of_it() {
        let mut dev = Fake { reads: VecDeque::from([vec![], vec![0xaa, 0x04, 1], vec![], vec![0xaa, 0x05, 61]]), ..Default::default() };
        let entry = entry_of(vec![
            Step::new(vec![0x04], |f, _, _| (f.get(1) == Some(&0x04)).then(|| Fields::charging(true).with_scratch(NUPHY_MODE, f[2].into()).into())),
            Step::dynamic(
                |r| vec![0x05, r.scratch_value(NUPHY_MODE).unwrap_or(-1) as u8],
                |f, pid, r| (f.get(1) == Some(&0x05) && pid == 0x2620 && r.charging == Some(true)).then(|| Part::level(f[2])),
            ),
        ]);
        let reading = run_steps(&mut dev, &channel("merge", 0xff00, 1, 0), &entry, &entry.steps, 0x2620).unwrap();
        assert_eq!(reading, Reading::new(61, true));
        assert_eq!(dev.writes(), [vec![0x04], vec![0x05, 1]], "the second request saw the first step's key");
        // a reading without a level is still waiting; charging alone doesn't do
        let mut charging = Fake { reads: VecDeque::from([vec![], vec![0x02, 0xff]]), ..Default::default() };
        let gamesir = entry_of(vec![Step::new(vec![0x00, 0x01, 0x01], |f, _, _| (f.get(1) == Some(&0xff)).then(|| Part::charging(true)))]);
        assert_eq!(run_steps(&mut charging, &channel("level-less", 0xff7a, 1, 0), &gamesir, &gamesir.steps, 1), Err("waiting for device to report".into()));
        // a voltage comes along; a reading that never said whether it charges says None
        let mut volt = Fake { reads: VecDeque::from([vec![], vec![0x11, 9]]), ..Default::default() };
        let mv = entry_of(vec![Step::new(vec![0x11], |f, _, _| (f.first() == Some(&0x11)).then(|| Fields::level(f[1]).with_voltage(3700).into()))]);
        assert_eq!(run_steps(&mut volt, &channel("volt", 0xff00, 1, 0), &mv, &mv.steps, 1), Ok(Reading::level(9).with_voltage(3700)));
    }

    // 98f7766: a parser's note (JS `reading._charging = ...; return null`) is seen by the step's later frames
    #[test]
    fn a_noted_frame_keeps_the_step_listening_and_is_seen_by_the_next() {
        let mut dev = Fake { reads: VecDeque::from([vec![0x25, 1], vec![0x26, 70]]), queued_noop: true, ..Default::default() };
        let entry = entry_of(vec![Step::new(vec![0x04], |f, _, r| match f.first() {
            Some(0x25) => Some(Fields::note("_charging", i64::from(f[1])).into()),
            Some(0x26) => Some(Part::new(f[1], r.scratch_value("_charging") == Some(1))),
            _ => None,
        })]);
        assert_eq!(run_steps(&mut dev, &channel("note", 0xff00, 1, 0), &entry, &entry.steps, 1), Ok(Reading::new(70, true)));
    }

    // test/check-1201b 'AK820 Pro: the level-0 answer on FF60 is kept, not overwritten by another
    // interface-3 collection timing out'
    #[test]
    fn ak820_pro_level_0_answer_is_kept_over_another_collections_silence() {
        let mut level_0 = vec![0x20, 0x01, 0x00, 0x00];
        level_0.resize(33, 0);
        let mut no_bars = vec![0x02, 0x00, 0x00, 0x00];
        no_bars.resize(33, 0);
        // the dongle keeps answering like this (the JS fake alternates both frames without end), so the
        // Jackrabbit RAW81 step tried first (20f20af) times out and the stock request reads the level 0
        let answer = Some(level_0.clone());
        let mut dev = Fake { reads: VecDeque::from([level_0, no_bars]), answer, queued_noop: true, only_path: Some("ff60"), ..Default::default() };
        let d = device(0x0c45, 0xfdfd, "", &[(0xff60, 0x61, 3, "ff60"), (0xff59, 0x61, 3, "other")]);
        let entry = crate::drivers::table::find(&d).expect("the AK820 Pro entry");
        assert_eq!(entry.name, "AJAZZ AK820 Pro (2.4G dongle)");
        assert_eq!(read_entry(&mut dev, &d, entry), Err("keyboard gives no battery level over its 2.4 GHz dongle".into()));
        assert!(dev.sent.iter().all(|(path, _)| path == "ff60"), "the other collection isn't asked: {:?}", dev.sent);
    }

    #[test]
    fn dongle_answered_is_the_js_pattern() {
        assert!(dongle_answered("headset is off"));
        assert!(dongle_answered("keyboard gives no battery level over its 2.4 GHz dongle"));
        assert!(!dongle_answered("headset is off now"));
        assert!(!dongle_answered("no battery level"), "the JS pattern wants a space on both sides");
        assert!(!dongle_answered("timeout waiting for battery response"));
    }

    #[test]
    fn a_request_function_that_gives_none_skips_the_step() {
        // JS runStep: `if (request === null) return {}`; nothing is written for that step.
        let mut dev = Fake { answer: Some(vec![0x05, 61]), ..Default::default() };
        let entry = entry_of(vec![
            Step::new(vec![0x05, 0x01], |f, _, _| (f.first() == Some(&0x05)).then(|| Part::level(f[1]))),
            Step::skippable(|r| r.capacity.is_none().then(|| vec![0x06]), |_, _, _| Some(Part::level(1))),
        ]);
        let d = device(0x1234, 0x5678, "S", &[(0xff00, 1, 0, "skip-a")]);
        assert_eq!(read_entry(&mut dev, &d, &entry), Ok(Reading::level(61)));
        assert_eq!(dev.writes(), [vec![0x05, 0x01]]);
    }

    #[test]
    fn a_parse_that_throws_fails_the_read_with_its_message_and_no_fallback() {
        // JS: an Error thrown in parse leaves the exchange at once; it is not a timeout, so the
        // fallback steps don't run, and readBattery reports it as it is.
        let mut dev = Fake { answer: Some(vec![0x20, 0x01, 0x00, 0x00]), ..Default::default() };
        let entry = Entry {
            steps: vec![Step::new(vec![0x20, 0x01], |f, _, _| (f.first() == Some(&0x20)).then(|| Part::fail("no level over the dongle")))],
            fallback_steps: Some(vec![Step::new(vec![0x05, 0x01], |_, _, _| Some(Part::level(1)))]),
            ..Entry::new("Thrower", "keyboard", 0x0c45, &[0xfdfd])
        };
        let d = device(0x0c45, 0xfdfd, "K", &[(0xff60, 0x61, 3, "throw-a")]);
        assert_eq!(read_entry(&mut dev, &d, &entry), Err("no level over the dongle".into()));
        assert_eq!(dev.writes(), [vec![0x20, 0x01]]);
    }

    #[test]
    fn fallback_steps_run_after_silence_and_after_a_refusal_when_asked() {
        let answer = |f: &[u8]| (f.first() == Some(&0x05)).then(|| Part::new(f[1], false));
        // the first framing times out (its parser never takes the frame), the second answers
        let mut dev = Fake { answer: Some(vec![0x05, 33]), ..Default::default() };
        let entry = Entry {
            steps: vec![Step::new(vec![0x04, 0x01], move |f, _, _| answer(f).filter(|_| false)).with_timeout(10)],
            fallback_steps: Some(vec![Step::new(vec![0x05, 0x01], move |f, _, _| answer(f))]),
            ..Entry::new("ATK X1 NearLink", "mouse", 0x373b, &[0x108b])
        };
        let d = device(0x373b, 0x108b, "X1", &[(0xffb2, 1, -1, "fallback-a")]);
        assert_eq!(read_entry(&mut dev, &d, &entry), Ok(Reading::new(33, false)));
        assert_eq!(dev.writes(), [vec![0x04, 0x01], vec![0x05, 0x01]]);
        // a refused write falls back only with fallback_on_refusal
        let mut refusing = Fake { refuse: Some(|w| w[0] == 0x04), answer: Some(vec![0x05, 44]), ..Default::default() };
        assert_eq!(read_entry(&mut refusing, &d, &entry), Err(ERR_WRITE.into()));
        assert_eq!(refusing.writes(), [vec![0x04, 0x01]]);
        let on_refusal = Entry { fallback_on_refusal: true, ..entry };
        let mut refusing = Fake { refuse: Some(|w| w[0] == 0x04), answer: Some(vec![0x05, 44]), ..Default::default() };
        assert_eq!(read_entry(&mut refusing, &d, &on_refusal), Ok(Reading::new(44, false)));
        // an off answer is not a reason to fall back
        let mut off = Fake { reads: VecDeque::from([vec![], vec![0x04, 0x00]]), ..Default::default() };
        let offline = Entry {
            steps: vec![Step::new(vec![0x04, 0x01], |f, _, _| (f.first() == Some(&0x04)).then_some(OFFLINE))],
            fallback_steps: Some(vec![Step::new(vec![0x05, 0x01], |_, _, _| Some(Part::level(1)))]),
            ..Entry::new("ATK X1 NearLink", "mouse", 0x373b, &[0x108b])
        };
        assert_eq!(read_entry(&mut off, &d, &offline), Err("mouse is off".into()));
        assert_eq!(off.writes(), [vec![0x04, 0x01]]);
    }

    #[test]
    fn errors_that_are_not_silence_pass_through_and_the_next_collection_is_tried() {
        // the first collection gives no level, the second reads
        let mut dev = Fake { reads: VecDeque::from([vec![], vec![0x01], vec![], vec![0x01, 80]]), ..Default::default() };
        let entry = Entry {
            steps: vec![Step::new(vec![0x01], |f, _, _| (f.first() == Some(&0x01)).then(|| f.get(1).map_or(Part::empty(), |&l| Part::level(l))))],
            ..Entry::new("two collections", "keyboard", 1, &[2])
        };
        let d = device(1, 2, "x", &[(0xff00, 1, -1, "next-a"), (0xff01, 1, -1, "next-b")]);
        assert_eq!(read_entry(&mut dev, &d, &entry), Ok(Reading::level(80)));
        // no collection at all
        let bare = device(1, 2, "x", &[(0x01, 2, -1, "next-mouse")]);
        assert_eq!(read_entry(&mut Fake::default(), &bare, &entry), Err("no command channel".into()));
        // a refused write is not silence: it reaches the poller as it is
        let mut refusing = Fake { refuse: Some(|_| true), ..Default::default() };
        assert_eq!(read_entry(&mut refusing, &d, &entry), Err(ERR_WRITE.into()));
        assert_eq!(refusing.sent.len(), 2);
    }

    #[test]
    fn a_feature_read_tries_four_times_by_default_and_then_times_out() {
        let mut dev = Fake::default();
        let entry = entry_of(vec![Step::feature(0x06, 8, |_, _, _| None).with_wait(0)]);
        let c = channel("feature-tries", 0xff00, 1, 0);
        assert_eq!(run_steps(&mut dev, &c, &entry, &entry.steps, 1), Err(TIMEOUT.into()));
        assert_eq!(dev.last_get, Some((0x06, 65)));
        let mut twice = Fake { features: VecDeque::from([vec![0x06, 0], vec![0x06, 0, 0, 0, 0, 64]]), ..Default::default() };
        let tries = entry_of(vec![Step::feature(0x06, 8, |f, _, _| f.get(5).map(|&l| Part::level(l))).with_wait(0).with_tries(2)]);
        assert_eq!(run_steps(&mut twice, &c, &tries, &tries.steps, 1), Ok(Reading::level(64)));
        let mut once = Fake { features: VecDeque::from([vec![0x06, 0], vec![0x06, 0, 0, 0, 0, 64]]), ..Default::default() };
        let one = entry_of(vec![Step::feature(0x06, 8, |f, _, _| f.get(5).map(|&l| Part::level(l))).with_wait(0).with_tries(1)]);
        assert_eq!(run_steps(&mut once, &c, &one, &one.steps, 1), Err(TIMEOUT.into()));
    }

    #[test]
    fn unknown_devices_are_not_claimed() {
        let d = device(0x1234, 0x5678, "Unknown", &[(0xff00, 1, 0, "unknown")]);
        assert!(!matches(&d));
        assert!(!Tabled.matches(&d));
        assert_eq!(read_battery(&mut Fake::default(), &d), Err("unsupported device".into()));
        assert_eq!(Tabled.id(), "tabled");
    }
}
