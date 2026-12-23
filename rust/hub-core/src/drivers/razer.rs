//! Razer wireless mice and keyboards, ported from src/main/hid/drivers/razer.js. Every Razer
//! device speaks the same 90-byte feature report, documented by OpenRazer
//! (driver/razerchromacommon.c, driver/razercommon.h):
//!
//! ```text
//! 0 status, 1 transaction id, 2-3 remaining packets, 4 protocol, 5 data size,
//! 6 command class, 7 command id, 8-87 arguments, 88 xor of bytes 2-87, 89 reserved
//! ```
//!
//! The battery is the misc class (0x07): command 0x80 is the level (argument 1, 0-255) and 0x84
//! whether it charges. The transaction id each model needs is in razer_devices.rs. The feature
//! report lives on one collection, and which one differs by model, so the collections are tried
//! in interface order and the one that answered is remembered per device.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::exchange::{js_round, sleep_ms};
use super::razer_devices::RAZER_DEVICES;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Model, Profile, Reading, Res};

const RAZER: u16 = 0x1532;
const REPORT_SIZE: usize = 90;
const REPORT_ID: u8 = 0x00;
/// Controllers take the same frame in a numbered report: 4 or 10, on interface 1 (Razer's rzDevice25Sage).
/// (upgrade-electron 584ef59)
const PADS: [(u16, u8); 9] =
    [(0x0a4c, 4), (0x1025, 4), (0x1027, 4), (0x1030, 4), (0x1032, 4), (0x0a57, 10), (0x0a59, 10), (0x0a74, 10), (0x0a78, 10)];
const PADS_ON_CABLE: [u16; 4] = [0x0a57, 0x0a74, 0x1025, 0x1030];
/// A pad counts every question as use and would never fall asleep at the app's pace, so on its dongle it is
/// asked only this often; in between its last answer stands.
const PAD_ASK: Duration = Duration::from_secs(20 * 60);
const CLASS_MISC: u8 = 0x07;
const CMD_BATTERY: u8 = 0x80;
const CMD_CHARGING: u8 = 0x84;
/// OpenRazer's RAZER_CMD_NEW: the request is there but not handled yet (read again; three in a row
/// send the request again).
const STATUS_NEW: u8 = 0x00;
const STATUS_BUSY: u8 = 0x01;
const STATUS_OK: u8 = 0x02;
/// OpenRazer's RAZER_CMD_TIMEOUT: the receiver got no answer from the device.
const STATUS_TIMEOUT: u8 = 0x04;
const ANSWER_WAIT_MS: u64 = 40;

// How Razer's own software handles a reply (Synapse Web's 90-byte HID layer, synapse.razer.com, read
// 2026-12-10, #411 #336): a reply to another command (Synapse or Chroma talking to the device at the
// same time) or a "failure" makes it send the request again; "new" and "busy" are read again; "not
// supported" and the statuses after it are final. Before this, the first such reply ended the read.
const MAX_SENDS: usize = 5;
const READS_PER_SEND: usize = 10;
const NEW_READS_BEFORE_RESEND: usize = 3;
const STATUS_FAILURE: u8 = 0x03;
const STATUS_NOT_SUPPORTED: u8 = 0x05;

/// JS `FINAL_STATUS`: the names of the final statuses after "not supported".
fn final_status(status: u8) -> Option<&'static str> {
    Some(match status {
        0x06 => "profile not supported",
        0x07 => "target id not supported",
        0x08 => "another app (Razer Synapse) has control",
        0x09 => "not supported in this device mode",
        0x0a => "broadcast",
        0x0b => "unknown command",
        _ => return None,
    })
}

pub struct Razer;

fn entry(product_id: u16) -> Option<&'static (u16, u8, &'static str)> {
    RAZER_DEVICES.iter().find(|(pid, _, _)| *pid == product_id)
}

/// JS `NO_DEVICE = /is (off|not answering)$/`: the receiver answered for a device that is away.
fn no_device(message: &str) -> bool {
    message.ends_with("is off") || message.ends_with("is not answering")
}

/// The 90-byte request for misc-class command `command_id` (the report id goes in front of it).
pub fn build_request(transaction_id: u8, command_id: u8) -> [u8; REPORT_SIZE] {
    build_request_in(transaction_id, command_id, CLASS_MISC, 0x02)
}

/// JS `buildRequest(transactionId, commandId, commandClass, dataSize)`: a command of another class.
pub fn build_request_in(transaction_id: u8, command_id: u8, command_class: u8, data_size: u8) -> [u8; REPORT_SIZE] {
    let mut report = [0u8; REPORT_SIZE];
    report[1] = transaction_id;
    report[5] = data_size;
    report[6] = command_class;
    report[7] = command_id;
    report[88] = report[2..88].iter().fold(0, |x, b| x ^ b);
    report
}

/// Arguments (bytes 8-87) of a finished reply to this command, or `None` if it isn't ready or
/// isn't ours.
pub fn parse_reply(report: &[u8], command_id: u8) -> Option<&[u8]> {
    parse_reply_in(report, command_id, CLASS_MISC)
}

/// JS `parseReply(report, commandId, commandClass)`.
pub fn parse_reply_in(report: &[u8], command_id: u8, command_class: u8) -> Option<&[u8]> {
    if report.len() < REPORT_SIZE {
        return None;
    }
    if report[0] != STATUS_OK || report[6] != command_class || report[7] != command_id {
        return None;
    }
    Some(&report[8..88])
}

/// The session.js calls this driver makes. `Hid` is the real thing; the tests answer for a device.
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

/// Send the request and read the reply every 40 ms, as Synapse does: busy is read again (10 reads
/// a send), "new" three times or a reply to another command (another program's) or a failure sends
/// it again (5 sends), the receiver timing out twice means the device is away, and "not supported"
/// and the statuses after it are final.
fn ask(io: &mut impl Io, path: &CStr, transaction_id: u8, command_id: u8) -> Res<Vec<u8>> {
    ask_in(io, path, transaction_id, command_id, CLASS_MISC, 0x02, REPORT_ID)
}

/// `ask` for a command of another class or in another report (JS `ask(path, dev, transactionId, commandId,
/// commandClass, dataSize, reportId)`).
fn ask_in(io: &mut impl Io, path: &CStr, transaction_id: u8, command_id: u8, command_class: u8, data_size: u8, report_id: u8) -> Res<Vec<u8>> {
    let mut request = Vec::with_capacity(REPORT_SIZE + 1);
    request.push(report_id);
    request.extend_from_slice(&build_request_in(transaction_id, command_id, command_class, data_size));
    let mut foreign = 0;
    let mut ours = false;
    let mut refused = false;
    let mut timeouts = 0;
    for _ in 0..MAX_SENDS {
        io.send_feature_report(path, &request)?;
        let mut fresh = 0;
        for _ in 0..READS_PER_SEND {
            io.sleep(ANSWER_WAIT_MS);
            let raw = io.get_feature_report(path, report_id, REPORT_SIZE + 1)?;
            let report = raw.get(1..).unwrap_or_default(); // hidapi puts the report id first
            let status = report.first().copied();
            if status == Some(STATUS_BUSY) {
                continue;
            }
            if status == Some(STATUS_NEW) {
                fresh += 1;
                if fresh >= NEW_READS_BEFORE_RESEND {
                    break;
                }
                continue;
            }
            if report.len() < REPORT_SIZE || report[6] != command_class || report[7] != command_id {
                foreign += 1;
                break; // another program's answer: ask again
            }
            ours = true;
            if let Some(args) = parse_reply_in(report, command_id, command_class) {
                return Ok(args.to_vec());
            }
            let status = report[0];
            if status == STATUS_TIMEOUT {
                timeouts += 1;
                if timeouts >= 2 {
                    return Err("device is not answering".into());
                }
                break;
            }
            if status == STATUS_FAILURE {
                refused = true;
                break;
            }
            if status == STATUS_NOT_SUPPORTED {
                return Err("device does not support the battery request (status 05)".into());
            }
            let name = final_status(status).map(|n| format!(", {n}")).unwrap_or_default();
            return Err(format!("device did not accept the request (status {status:02x}{name})"));
        }
    }
    if refused {
        return Err("device refused the request (status 03)".into());
    }
    if foreign > 0 && !ours {
        return Err("another app is using the device (Razer Synapse or Chroma)".into());
    }
    Err("timeout waiting for battery response".into())
}

fn read_from(io: &mut impl Io, channel: &Channel, transaction_id: u8) -> Res<Reading> {
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    // `ask` returns the 80 argument bytes of a full reply, so [1] is always there.
    let level = ask(io, path, transaction_id, CMD_BATTERY)?;
    // A sleeping mouse answers through its receiver with an empty level.
    if level[1] == 0 {
        return Err("device is off".into());
    }
    // Whether it charges is extra: any failure there leaves it unknown.
    let charging = ask(io, path, transaction_id, CMD_CHARGING).ok().map(|a| a[1] != 0);
    let capacity = js_round(f64::from(level[1]) * 100.0 / 255.0) as u8;
    Ok(Reading { capacity, charging, voltage_mv: None, parts: None, model: None })
}

/// JS `readPad`: a controller's level and charging, in its numbered report.
fn read_pad(io: &mut impl Io, channel: &Channel, transaction_id: u8, report_id: u8) -> Res<Reading> {
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    let level = ask_in(io, path, transaction_id, CMD_BATTERY, CLASS_MISC, 0x02, report_id)?;
    let charging = ask_in(io, path, transaction_id, CMD_CHARGING, CLASS_MISC, 0x02, report_id).ok().map(|a| a[1] != 0);
    // a charging pad can answer 0 as well
    if level[1] == 0 {
        return Err(if charging == Some(true) { super::tabled::WAITING } else { "device is off" }.into());
    }
    let capacity = js_round(f64::from(level[1]) * 100.0 / 255.0) as u8;
    Ok(Reading { capacity, charging, voltage_mv: None, parts: None, model: None })
}

/// JS `padReadings`: logical device id -> when a pad on its dongle was asked, and what it answered.
static PAD_READINGS: LazyLock<Mutex<HashMap<String, (Instant, Reading)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn pad_readings() -> MutexGuard<'static, HashMap<String, (Instant, Reading)>> {
    PAD_READINGS.lock().unwrap_or_else(|e| e.into_inner())
}

/// JS `working`: logical device id -> path of the collection that answered.
static WORKING: LazyLock<Mutex<HashMap<String, CString>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn working() -> MutexGuard<'static, HashMap<String, CString>> {
    WORKING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Razer's Mouse Dock Pro (1532:00a4, issue #336) says which mouse sits on it: class 00, command
/// BF, 31 data bytes, answered 02 01 00 AB 00 FF .. by a Basilisk V3 Pro (its owner's hidapi probe),
/// the docked mouse's product id in bytes 2-3. The card shows that mouse's name under its own. It is
/// asked at most every few minutes, and a failed ask never fails the battery reading.
/// (upgrade-electron e726285)
const DOCKS: [u16; 1] = [0x00a4];
const CLASS_DEVICE: u8 = 0x00;
const CMD_DOCKED: u8 = 0xbf;
const DOCKED_TTL: Duration = Duration::from_secs(5 * 60);

/// JS `docked`: logical device id -> when it was asked, and the model it gave.
type Docked = HashMap<String, (Instant, Option<Model>)>;
static DOCKED: LazyLock<Mutex<Docked>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn docked() -> MutexGuard<'static, Docked> {
    DOCKED.lock().unwrap_or_else(|e| e.into_inner())
}

/// JS `modelName`: "basilisk v3 pro wireless" -> "Basilisk V3 Pro", in the style the card names
/// Razer devices (a trailing wireless / wired / receiver / dongle dropped, each word capitalised).
pub fn model_name(product_id: u16) -> Option<String> {
    let (_, _, name) = entry(product_id)?;
    let mut name: &str = name;
    for suffix in [" wireless", " wired", " receiver", " dongle"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped;
            break;
        }
    }
    // JS /\b\w/g: a word character after a non-word one
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(name.len());
    let mut after_word = false;
    for c in name.chars() {
        out.push(if word(c) && !after_word { c.to_ascii_uppercase() } else { c });
        after_word = word(c);
    }
    Some(out)
}

/// JS `dockedModel`: the docked mouse's name from the reply's arguments; 0 and FFFF mean none.
pub fn docked_model(args: &[u8]) -> Option<String> {
    if args.len() < 4 {
        return None;
    }
    let product_id = u16::from(args[2]) << 8 | u16::from(args[3]);
    if product_id == 0 || product_id == 0xffff {
        return None;
    }
    model_name(product_id)
}

/// JS `readDocked`: the cached model while it is fresh, else ask; a failed ask keeps the model
/// known before, if any.
fn read_docked(io: &mut impl Io, d: &LogicalDevice, channel: &Channel, transaction_id: u8) -> Res<Option<Model>> {
    let cached = docked().get(&d.id).copied();
    if let Some((at, model)) = cached {
        if at.elapsed() < DOCKED_TTL {
            return Ok(model);
        }
    }
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    let model = match ask_in(io, path, transaction_id, CMD_DOCKED, CLASS_DEVICE, 0x1f, REPORT_ID) {
        Ok(args) => docked_model(&args).map(|m| Model::new(&m)),
        Err(_) => cached.and_then(|(_, m)| m),
    };
    docked().insert(d.id.clone(), (Instant::now(), model));
    Ok(model)
}

/// How much an error says about the device: a channel that took the request and answered (or that
/// says the device is away) says more than one that couldn't take a feature report at all. Several
/// collections can't, so the last error alone hid what the mouse's own channel answered (#340 #359
/// #361).
fn weight(e: &str) -> u8 {
    if no_device(e) {
        3
    } else if ["device did not accept", "device refused", "device does not support", "another app", "timeout waiting"]
        .iter()
        .any(|p| e.starts_with(p))
    {
        2
    } else {
        1
    }
}

fn is_mouse(c: &Channel) -> bool {
    c.usage_page == 0x01 && c.usage == 0x02
}

/// The collection that answered last time, else every collection by interface, the mouse
/// collection first within one. A device the receiver says is away stops the search: no other
/// collection will do better. The most telling error is kept.
fn read_battery_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let (_, transaction_id, _) = *entry(d.product_id).ok_or_else(|| "unsupported device".to_string())?;
    let pad_report = PADS.iter().find(|(pid, _)| *pid == d.product_id).map(|&(_, report_id)| report_id);
    if let Some((at, reading)) = pad_readings().get(&d.id) {
        if reading.charging != Some(true) && at.elapsed() < PAD_ASK {
            return Ok(reading.clone());
        }
    }
    let remembered = working().get(&d.id).cloned();
    let known = remembered.and_then(|path| d.channels.iter().find(|c| c.path == path));
    let channels: Vec<&Channel> = match known {
        Some(channel) => vec![channel],
        None => {
            let mut all: Vec<&Channel> = d.channels.iter().filter(|c| pad_report.is_none() || c.interface == 1).collect();
            // stable, like JS Array.prototype.sort
            all.sort_by(|a, b| a.interface.cmp(&b.interface).then(is_mouse(b).cmp(&is_mouse(a))));
            all
        }
    };
    let mut error: Option<String> = None;
    for channel in channels {
        let result = match pad_report {
            Some(report_id) => read_pad(io, channel, transaction_id, report_id),
            None => read_from(io, channel, transaction_id),
        };
        match result {
            Ok(mut reading) => {
                if pad_report.is_some() && !PADS_ON_CABLE.contains(&d.product_id) {
                    pad_readings().insert(d.id.clone(), (Instant::now(), reading.clone()));
                }
                working().insert(d.id.clone(), channel.path.clone());
                if DOCKS.contains(&d.product_id) {
                    if let Ok(Some(model)) = read_docked(io, d, channel, transaction_id) {
                        reading.model = Some(model);
                    }
                }
                return Ok(reading);
            }
            Err(e) => {
                let away = no_device(&e);
                if error.as_ref().is_none_or(|kept| weight(&e) > weight(kept)) {
                    error = Some(e);
                }
                if away {
                    break;
                }
            }
        }
    }
    working().remove(&d.id);
    pad_readings().remove(&d.id);
    Err(error.unwrap_or_else(|| "no command channel".into()))
}

impl Driver for Razer {
    fn id(&self) -> &'static str {
        "razer"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == RAZER && entry(d.product_id).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_battery_with(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::device::test_device;
    use crate::hid::{ERR_GET_FEATURE, ERR_SEND_FEATURE};

    /// A device answering feature reports from a script, per collection path. A collection with
    /// no script has no such feature report: sending to it fails, as it does on Windows.
    #[derive(Default)]
    struct Mock {
        replies: HashMap<String, VecDeque<Res<Vec<u8>>>>,
        unopenable: Vec<String>,
        opened: Vec<String>,
        sent: Vec<(String, Vec<u8>)>,
        asked: Vec<(String, u8, usize)>,
        sleeps: Vec<u64>,
    }

    impl Mock {
        fn answer(mut self, path: &str, replies: Vec<Res<Vec<u8>>>) -> Self {
            self.replies.entry(path.into()).or_default().extend(replies);
            self
        }
    }

    impl Io for Mock {
        fn acquire(&mut self, path: &CStr) -> Res<()> {
            let path = path.to_string_lossy().into_owned();
            if self.unopenable.contains(&path) {
                return Err(format!("cannot open device with path {path}"));
            }
            self.opened.push(path);
            Ok(())
        }

        fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
            let path = path.to_string_lossy().into_owned();
            let known = self.replies.contains_key(&path);
            self.sent.push((path, bytes.to_vec()));
            if known {
                Ok(())
            } else {
                Err(ERR_SEND_FEATURE.into())
            }
        }

        fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
            let path = path.to_string_lossy().into_owned();
            self.asked.push((path.clone(), report_id, length));
            self.replies.get_mut(&path).and_then(|q| q.pop_front()).unwrap_or_else(|| Err(ERR_GET_FEATURE.into()))
        }

        fn sleep(&mut self, ms: u64) {
            self.sleeps.push(ms);
        }
    }

    /// A reply as hidapi returns it: report id 0, then the 90-byte report with argument 1 set.
    fn reply(status: u8, command_id: u8, value: u8) -> Res<Vec<u8>> {
        let mut raw = vec![0u8; REPORT_SIZE + 1];
        raw[1] = status;
        raw[1 + 6] = CLASS_MISC;
        raw[1 + 7] = command_id;
        raw[1 + 9] = value;
        Ok(raw)
    }

    /// A Razer device with these (path, interface) collections. Ids are unique per test: the
    /// remembered collections are shared by every test thread.
    fn device(id: &str, product_id: u16, channels: &[(&str, i32)]) -> LogicalDevice {
        let mut d = test_device(RAZER, product_id, "Razer", &[]);
        d.id = id.into();
        d.channels = channels
            .iter()
            .map(|(path, interface)| Channel {
                path: CString::new(*path).unwrap(),
                usage_page: 0,
                usage: 0,
                interface: *interface,
            })
            .collect();
        d
    }

    /// test/check-1203 `viper`: a keyboard and a mouse collection (path, page, usage, interface).
    fn viper(id: &str, channels: &[(&str, u16, u16, i32)]) -> LogicalDevice {
        let mut d = device(id, 0x00e6, &[]);
        d.channels = channels
            .iter()
            .map(|(path, page, usage, interface)| Channel { path: CString::new(*path).unwrap(), usage_page: *page, usage: *usage, interface: *interface })
            .collect();
        d
    }

    // test/check-1203 'Razer: a "not handled yet" (0x00) reply is waited out; the mouse collection is asked first'
    #[test]
    fn a_not_handled_yet_reply_is_waited_out_and_the_mouse_collection_is_asked_first() {
        let d = viper("check1203-a", &[("kbd", 0x01, 0x06, 0), ("mouse", 0x01, 0x02, 0)]);
        let mut io = Mock::default().answer("mouse", vec![reply(0x00, 0, 0), reply(0x00, 0, 0), reply(STATUS_OK, CMD_BATTERY, 0xff)]);
        assert_eq!(read_battery_with(&mut io, &d).map(|r| r.capacity), Ok(100));
        assert_eq!(io.sent[0].0, "mouse");
    }

    // test/check-1203 'Razer: the error of the channel that answered wins over one that took no
    // feature report (#340 #359 #361)'
    #[test]
    fn the_error_of_the_channel_that_answered_wins() {
        let d = viper("check1203-b", &[("mouse", 0x01, 0x02, 0), ("kbd", 0x01, 0x06, 1)]);
        let mut io = Mock::default().answer("mouse", vec![reply(0x05, CMD_BATTERY, 0xff)]);
        assert_eq!(read_battery_with(&mut io, &d), Err("device does not support the battery request (status 05)".into()));
        assert_eq!(io.sent.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), ["mouse", "kbd"]);
    }

    fn request(transaction_id: u8, command_id: u8) -> Vec<u8> {
        [&[REPORT_ID][..], &build_request(transaction_id, command_id)[..]].concat()
    }

    fn paths(sent: &[(String, Vec<u8>)]) -> Vec<&str> {
        sent.iter().map(|(p, _)| p.as_str()).collect()
    }

    // test/check-1212.test.js 'Razer Mouse Dock Pro: the docked mouse's model from command 00/BF (#336)'
    #[test]
    fn mouse_dock_pro_the_docked_mouses_model_from_command_00_bf() {
        let req = build_request_in(0x1f, 0xbf, 0x00, 0x1f);
        assert_eq!([req[1], req[5], req[6], req[7]], [0x1f, 0x1f, 0x00, 0xbf]);
        assert_eq!(req[88], req[2..88].iter().fold(0, |x, b| x ^ b));
        assert_eq!(docked_model(&[0x02, 0x01, 0x00, 0xab, 0x00, 0xff, 0xff]).as_deref(), Some("Basilisk V3 Pro")); // the owner's answer
        assert_eq!(docked_model(&[0x02, 0x01, 0xff, 0xff]), None);
        assert_eq!(docked_model(&[0x02, 0x01, 0x00, 0x00]), None);
        assert_eq!(docked_model(&[0x02, 0x01, 0x00]), None);
        let mut reply = vec![0u8; 90];
        reply[0] = 0x02;
        reply[6] = 0x00;
        reply[7] = 0xbf;
        reply[10] = 0x00;
        reply[11] = 0xab;
        assert_eq!(parse_reply_in(&reply, 0xbf, 0x00).unwrap()[..4], [0, 0, 0, 0xab]);
        assert_eq!(parse_reply(&reply, 0xbf), None, "the battery class doesn't take it");
        // the battery request is unchanged
        assert_eq!(build_request(0x1f, 0x80)[5..8], [0x02, 0x07, 0x80]);
    }

    #[test]
    fn model_names_drop_the_connection_word_and_are_capitalised() {
        assert_eq!(model_name(0x00ab).as_deref(), Some("Basilisk V3 Pro"));
        assert_eq!(model_name(0x00a4).as_deref(), Some("Mouse Dock Pro"));
        assert_eq!(model_name(0xfffe), None);
    }

    /// A dock reply in class 00: the docked mouse's product id in arguments 2-3.
    fn dock_reply(product_id: u16) -> Res<Vec<u8>> {
        let mut raw = vec![0u8; REPORT_SIZE + 1];
        raw[1] = STATUS_OK;
        raw[1 + 6] = CLASS_DEVICE;
        raw[1 + 7] = CMD_DOCKED;
        raw[1 + 10] = (product_id >> 8) as u8;
        raw[1 + 11] = product_id as u8;
        Ok(raw)
    }

    #[test]
    fn the_dock_card_gets_the_docked_mouses_model_once_per_few_minutes_and_a_failed_ask_never_fails_the_reading() {
        let dock = device("dock-e726285", 0x00a4, &[("dock", 0)]);
        let mut io = Mock::default().answer(
            "dock",
            vec![reply(STATUS_OK, CMD_BATTERY, 0xff), reply(STATUS_OK, CMD_CHARGING, 1), dock_reply(0x00ab)],
        );
        let r = read_battery_with(&mut io, &dock).unwrap();
        assert_eq!((r.capacity, r.charging, r.model.map(|m| m.as_str())), (100, Some(true), Some("Basilisk V3 Pro")));
        let docked_ask = &io.sent[2].1;
        assert_eq!((docked_ask[1 + 5], docked_ask[1 + 6], docked_ask[1 + 7]), (0x1f, CLASS_DEVICE, CMD_DOCKED));
        // within five minutes: the cached model, no third request
        let mut io = Mock::default().answer("dock", vec![reply(STATUS_OK, CMD_BATTERY, 0x80), reply(STATUS_OK, CMD_CHARGING, 0)]);
        let r = read_battery_with(&mut io, &dock).unwrap();
        assert_eq!(r.model.map(|m| m.as_str()), Some("Basilisk V3 Pro"));
        assert_eq!(io.sent.len(), 2);
        // stale and refused: the model known before stays, the reading stands
        docked().get_mut("dock-e726285").unwrap().0 = Instant::now() - DOCKED_TTL;
        let mut io = Mock::default().answer(
            "dock",
            vec![reply(STATUS_OK, CMD_BATTERY, 0x80), reply(STATUS_OK, CMD_CHARGING, 0), reply(0x05, CMD_DOCKED, 0)],
        );
        let r = read_battery_with(&mut io, &dock).unwrap();
        assert_eq!((r.capacity, r.model.map(|m| m.as_str())), (50, Some("Basilisk V3 Pro")));
        // an empty dock: no model
        docked().get_mut("dock-e726285").unwrap().0 = Instant::now() - DOCKED_TTL;
        let mut io = Mock::default().answer("dock", vec![reply(STATUS_OK, CMD_BATTERY, 0x80), reply(STATUS_OK, CMD_CHARGING, 0), dock_reply(0)]);
        assert_eq!(read_battery_with(&mut io, &dock).unwrap().model, None);
        // other Razer devices are not asked
        let viper = device("viper-e726285", 0x00a6, &[("v", 0)]);
        let mut io = Mock::default().answer("v", vec![reply(STATUS_OK, CMD_BATTERY, 0xff), reply(STATUS_OK, CMD_CHARGING, 0)]);
        assert_eq!(read_battery_with(&mut io, &viper).unwrap().model, None);
        assert_eq!(io.sent.len(), 2);
    }

    // test/protocols.test.js 'Razer requests carry the checksum OpenRazer computes'
    #[test]
    fn requests_carry_the_openrazer_checksum() {
        let report = build_request(0x1f, 0x80);
        assert_eq!(report.len(), 90);
        assert_eq!(report[..8], [0, 0x1f, 0, 0, 0, 2, 7, 0x80]);
        assert_eq!(report[88], 2 ^ 7 ^ 0x80);
        // razer.js buildRequest(0x9f, 0x84): these bytes and nothing else (the transaction id is
        // outside the checksum)
        let set: Vec<(usize, u8)> =
            build_request(0x9f, 0x84).iter().enumerate().filter(|(_, b)| **b != 0).map(|(i, b)| (i, *b)).collect();
        assert_eq!(set, [(1, 0x9f), (5, 2), (6, 7), (7, 0x84), (88, 0x81)]);
    }

    // test/protocols.test.js 'Razer replies are checked before use'
    #[test]
    fn replies_are_checked_before_use() {
        let mut reply = vec![0u8; 90];
        reply[0] = 2;
        reply[6] = 7;
        reply[7] = 0x80;
        reply[9] = 128;
        assert_eq!(parse_reply(&reply, 0x80).unwrap()[1], 128);
        assert_eq!(parse_reply(&reply, 0x80).unwrap().len(), 80);
        assert_eq!(parse_reply(&reply, 0x84), None);
        let mut failed = reply.clone();
        failed[0] = 3;
        assert_eq!(parse_reply(&failed, 0x80), None);
        assert_eq!(parse_reply(&reply[..89], 0x80), None);
        assert_eq!(parse_reply(&[], 0x80), None);
    }

    // test/protocols.test.js 'devices are routed to the right driver, and unknown ones are left alone'
    #[test]
    fn razer_devices_in_the_list_come_here() {
        let viper = test_device(0x1532, 0x00a6, "Razer", &[(1, 2)]);
        assert!(Razer.matches(&viper));
        assert_eq!(crate::drivers::detect(&viper).map(|d| d.id()), Some("razer"));
        // any collection will do: the right one is found when reading
        assert!(Razer.matches(&test_device(0x1532, 0x02d2, "", &[])));
        // headsets and devices of other makers are not this protocol
        assert!(!Razer.matches(&test_device(0x1532, 0x0565, "", &[(0xff00, 1)])));
        assert!(!Razer.matches(&test_device(0x1532, 0x052c, "", &[(0x0c, 1)])));
        assert!(!Razer.matches(&test_device(0x1532, 0x0550, "", &[(0xff00, 1)])));
        assert!(!Razer.matches(&test_device(0x1234, 0x00a6, "", &[(1, 2)])));
    }

    // test/protocols.test.js 'a razer receiver that times out on the mouse means the mouse is off'
    #[test]
    fn a_receiver_timing_out_on_the_mouse_means_it_is_away() {
        let mut timed_out = request(0x1f, 0x80);
        timed_out[1] = STATUS_TIMEOUT;
        let d = device("razer-test-timeout", RAZER_DEVICES[0].0, &[("p", 0)]);
        // the JS test's device answers that way every time: the first one sends the request again
        let mut io = Mock::default().answer("p", vec![Ok(timed_out.clone()), Ok(timed_out)]);
        assert_eq!(read_battery_with(&mut io, &d), Err("device is not answering".into()));
        assert_eq!(io.sent.len(), 2);
    }

    #[test]
    fn reads_the_level_then_whether_it_charges() {
        let d = device("razer-test-level", 0x00a6, &[("p0", 0)]); // viper v2 pro wireless
        let mut io = Mock::default().answer(
            "p0",
            vec![reply(STATUS_BUSY, 0, 0), reply(STATUS_OK, CMD_BATTERY, 128), reply(STATUS_OK, CMD_CHARGING, 1)],
        );
        assert_eq!(read_battery_with(&mut io, &d), Ok(Reading::new(50, true)));
        // report id 0 in front of the 90 bytes, the model's transaction id 0x1f
        assert_eq!(io.sent, [("p0".to_string(), request(0x1f, CMD_BATTERY)), ("p0".to_string(), request(0x1f, CMD_CHARGING))]);
        assert_eq!(io.sent[0].1.len(), 91);
        assert_eq!(io.asked, vec![("p0".to_string(), 0, 91); 3]);
        assert_eq!(io.sleeps, [40, 40, 40]); // a wait before every look, the busy one included
        assert_eq!(io.opened, ["p0"]);

        // a keyboard with its own transaction id
        let d = device("razer-test-keyboard", 0x02d2, &[("k0", 0)]);
        let mut io = Mock::default().answer("k0", vec![reply(STATUS_OK, CMD_BATTERY, 255), reply(STATUS_OK, CMD_CHARGING, 0)]);
        assert_eq!(read_battery_with(&mut io, &d), Ok(Reading::new(100, false)));
        assert_eq!(io.sent[0].1, request(0x9f, CMD_BATTERY));
    }

    /// Math.round(level * 100 / 255), halves up.
    #[test]
    fn the_level_is_scaled_from_255() {
        for (raw, percent) in [(1, 0), (2, 1), (127, 50), (128, 50), (191, 75), (254, 100), (255, 100)] {
            let id = format!("razer-test-scale-{raw}");
            let d = device(&id, 0x00a6, &[("p0", 0)]);
            let answers = vec![reply(STATUS_OK, CMD_BATTERY, raw), reply(STATUS_OK, CMD_CHARGING, 0)];
            let mut io = Mock::default().answer("p0", answers);
            assert_eq!(read_battery_with(&mut io, &d).unwrap().capacity, percent, "{raw}");
        }
    }

    #[test]
    fn charging_is_unknown_when_its_question_fails() {
        let d = device("razer-test-charging", 0x00a6, &[("p0", 0)]);
        let mut io = Mock::default().answer("p0", vec![reply(STATUS_OK, CMD_BATTERY, 255), reply(0x05, CMD_CHARGING, 1)]);
        assert_eq!(read_battery_with(&mut io, &d), Ok(Reading::level(100)));
        // a failed feature read there doesn't lose the level either
        let d = device("razer-test-charging-hid", 0x00a6, &[("p0", 0)]);
        let mut io = Mock::default().answer("p0", vec![reply(STATUS_OK, CMD_BATTERY, 255)]);
        assert_eq!(read_battery_with(&mut io, &d), Ok(Reading::level(100)));
    }

    #[test]
    fn a_sleeping_mouse_is_off_and_no_other_collection_is_tried() {
        let d = device("razer-test-off", 0x00a6, &[("p0", 0), ("p1", 1)]);
        let mut io = Mock::default()
            .answer("p0", vec![reply(STATUS_OK, CMD_BATTERY, 0)])
            .answer("p1", vec![reply(STATUS_OK, CMD_BATTERY, 200), reply(STATUS_OK, CMD_CHARGING, 0)]);
        assert_eq!(read_battery_with(&mut io, &d), Err("device is off".into()));
        assert_eq!(paths(&io.sent), ["p0"]);
    }

    #[test]
    fn busy_is_read_again_ten_times_a_send_five_sends() {
        let d = device("razer-test-busy", 0x00a6, &[("p0", 0)]);
        let mut io = Mock::default().answer("p0", (0..60).map(|_| reply(STATUS_BUSY, 0, 0)).collect());
        assert_eq!(read_battery_with(&mut io, &d), Err("timeout waiting for battery response".into()));
        assert_eq!(io.sent.len(), 5);
        assert_eq!(io.asked.len(), 50);
        assert_eq!(io.sleeps, [40; 50]);
    }

    /// `ask` on path "p" with these replies; also the number of sends.
    fn asked(replies: Vec<Res<Vec<u8>>>) -> (Res<Vec<u8>>, usize) {
        let mut io = Mock::default().answer("p", replies);
        let result = ask(&mut io, c"p", 0xff, CMD_BATTERY);
        (result, io.sent.len())
    }

    /// test/research-1210 `make`: a reply with this status, class and command, argument 1 = level.
    fn make(status: u8, class: u8, command_id: u8, level: u8) -> Res<Vec<u8>> {
        let mut raw = vec![0u8; REPORT_SIZE + 1];
        raw[1] = status;
        raw[1 + 6] = class;
        raw[1 + 7] = command_id;
        raw[1 + 9] = level;
        Ok(raw)
    }

    // test/research-1210 'Razer: an answer to another command is asked again, the way Synapse does (#411)'
    #[test]
    fn an_answer_to_another_command_is_asked_again_the_way_synapse_does() {
        let (args, sends) = asked(vec![make(0x02, 0x0f, 0x03, 0), make(0x03, 0x07, 0x80, 0), make(0x02, 0x07, 0x80, 0xff)]);
        assert_eq!(args.unwrap()[1], 0xff);
        assert_eq!(sends, 3);
        // the JS fake answers for another command every time after its script
        let (result, sends) = asked((0..50).map(|_| make(0x02, 0x0f, 0x03, 0)).collect());
        assert_eq!(result, Err("another app is using the device (Razer Synapse or Chroma)".into()));
        assert_eq!(sends, 5);
        assert_eq!(asked(vec![make(0x08, 0x07, 0x80, 0)]).0, Err("device did not accept the request (status 08, another app (Razer Synapse) has control)".into()));
    }

    #[test]
    fn statuses_after_a_send_as_synapse_reads_them() {
        let other_timeout = make(STATUS_TIMEOUT, CLASS_MISC, CMD_CHARGING, 0); // a timeout for another command
        // short, empty and foreign replies: sent again, five times
        for raw in [Ok(vec![0u8]), Ok(vec![]), other_timeout, reply(STATUS_OK, CMD_CHARGING, 50)] {
            let (result, sends) = asked((0..5).map(|_| raw.clone()).collect());
            assert_eq!(result, Err("another app is using the device (Razer Synapse or Chroma)".into()));
            assert_eq!(sends, 5);
        }
        // a failure: sent again; still failing after five sends, it is refused
        let (result, sends) = asked((0..5).map(|_| make(0x03, CLASS_MISC, CMD_BATTERY, 50)).collect());
        assert_eq!(result, Err("device refused the request (status 03)".into()));
        assert_eq!(sends, 5);
        // a failure, then another program's answers: still refused (it was ours that failed)
        let mut replies = vec![make(0x03, CLASS_MISC, CMD_BATTERY, 0)];
        replies.extend((0..4).map(|_| make(0x02, 0x0f, 0x03, 0)));
        assert_eq!(asked(replies).0, Err("device refused the request (status 03)".into()));
        // our own receiver timeout (04) once, then another program's answers: ours, no refusal, so
        // the timeout message
        let mut replies = vec![make(STATUS_TIMEOUT, CLASS_MISC, CMD_BATTERY, 0)];
        replies.extend((0..4).map(|_| make(0x02, 0x0f, 0x03, 0)));
        assert_eq!(asked(replies).0, Err("timeout waiting for battery response".into()));
        // "new" three times: sent again, without counting as another program's
        let mut replies: Vec<_> = (0..3).map(|_| make(STATUS_NEW, 0, 0, 0)).collect();
        replies.push(reply(STATUS_OK, CMD_BATTERY, 9));
        let (args, sends) = asked(replies);
        assert_eq!((args.unwrap()[1], sends), (9, 2));
        // final statuses, at once
        let finals = [
            (0x05, "device does not support the battery request (status 05)"),
            (0x06, "device did not accept the request (status 06, profile not supported)"),
            (0x07, "device did not accept the request (status 07, target id not supported)"),
            (0x09, "device did not accept the request (status 09, not supported in this device mode)"),
            (0x0a, "device did not accept the request (status 0a, broadcast)"),
            (0x0b, "device did not accept the request (status 0b, unknown command)"),
            (0x0c, "device did not accept the request (status 0c)"),
            (0xff, "device did not accept the request (status ff)"),
        ];
        for (status, message) in finals {
            let (result, sends) = asked(vec![make(status, CLASS_MISC, CMD_BATTERY, 0)]);
            assert_eq!((result, sends), (Err(message.to_string()), 1));
        }
    }

    #[test]
    fn the_new_messages_weigh_as_an_answer() {
        for e in [
            "device refused the request (status 03)",
            "device does not support the battery request (status 05)",
            "another app is using the device (Razer Synapse or Chroma)",
            "device did not accept the request (status 08, another app (Razer Synapse) has control)",
            "timeout waiting for battery response",
        ] {
            assert_eq!(weight(e), 2, "{e}");
        }
        assert_eq!(weight("device is not answering"), 3);
        assert_eq!(weight(ERR_SEND_FEATURE), 1);
    }

    #[test]
    fn collections_are_tried_in_interface_order_and_the_one_that_answered_is_remembered() {
        let d = device("razer-test-order", 0x00a6, &[("p0", 2), ("p1", 0), ("p2", 1)]);
        // p1 (interface 0) has no such feature report, p2 (interface 1) answers
        let mut io = Mock::default().answer("p2", vec![reply(STATUS_OK, CMD_BATTERY, 128), reply(STATUS_OK, CMD_CHARGING, 0)]);
        assert_eq!(read_battery_with(&mut io, &d), Ok(Reading::new(50, false)));
        assert_eq!(paths(&io.sent), ["p1", "p2", "p2"]);

        // the next read asks p2 only
        let mut io = Mock::default().answer("p2", vec![reply(STATUS_OK, CMD_BATTERY, 255), reply(STATUS_OK, CMD_CHARGING, 1)]);
        assert_eq!(read_battery_with(&mut io, &d), Ok(Reading::new(100, true)));
        assert_eq!(paths(&io.sent), ["p2", "p2"]);

        // when p2 stops answering, that is the error, and it is forgotten
        let mut io = Mock::default();
        assert_eq!(read_battery_with(&mut io, &d), Err(ERR_SEND_FEATURE.into()));
        assert_eq!(paths(&io.sent), ["p2"]);

        // so the next read tries them all again; of equally telling errors the first is kept
        let mut io = Mock { unopenable: vec!["p0".into()], ..Mock::default() };
        assert_eq!(read_battery_with(&mut io, &d), Err(ERR_SEND_FEATURE.into()));
        assert_eq!(paths(&io.sent), ["p1", "p2"]);
    }

    #[test]
    fn a_remembered_collection_that_is_gone_is_not_used() {
        let mut d = device("razer-test-gone", 0x00a6, &[("a", 0), ("b", 1)]);
        let mut io = Mock::default().answer("b", vec![reply(STATUS_OK, CMD_BATTERY, 255), reply(STATUS_OK, CMD_CHARGING, 0)]);
        assert!(read_battery_with(&mut io, &d).is_ok());
        // replugged: the paths changed
        d.channels = device("", 0x00a6, &[("c", 0), ("d", 1)]).channels;
        let mut io = Mock::default().answer("d", vec![reply(STATUS_OK, CMD_BATTERY, 255), reply(STATUS_OK, CMD_CHARGING, 0)]);
        assert!(read_battery_with(&mut io, &d).is_ok());
        assert_eq!(paths(&io.sent), ["c", "d", "d"]);
    }

    #[test]
    fn no_collections_and_unknown_models() {
        let d = device("razer-test-none", 0x00a6, &[]);
        assert_eq!(read_battery_with(&mut Mock::default(), &d), Err("no command channel".into()));
        let d = device("razer-test-unknown", 0x0565, &[("p0", 0)]);
        let mut io = Mock::default();
        assert_eq!(read_battery_with(&mut io, &d), Err("unsupported device".into()));
        assert!(io.sent.is_empty());
    }

    // ---- test/devices-30e.test.js (upgrade-electron 584ef59) ----

    /// A Razer pad: takes the 90-byte frame after report id `report_id` only, on every collection.
    struct Pad {
        report_id: u8,
        level: u8,
        charging: u8,
        asked: Vec<u8>,
    }

    impl Io for Pad {
        fn acquire(&mut self, _path: &CStr) -> Res<()> {
            Ok(())
        }
        fn send_feature_report(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
            if bytes[0] != self.report_id {
                return Err(ERR_SEND_FEATURE.into());
            }
            self.asked.push(bytes[8]);
            Ok(())
        }
        fn get_feature_report(&mut self, _path: &CStr, report_id: u8, _length: usize) -> Res<Vec<u8>> {
            let command = *self.asked.last().unwrap();
            let mut raw = reply(STATUS_OK, command, if command == CMD_BATTERY { self.level } else { self.charging })?;
            raw[0] = report_id;
            Ok(raw)
        }
        fn sleep(&mut self, _ms: u64) {}
    }

    fn pad(report_id: u8, level: u8, charging: u8) -> Pad {
        Pad { report_id, level, charging, asked: Vec::new() }
    }

    #[test]
    fn wolverine_the_usual_frame_in_report_4_or_10_on_interface_1_only() {
        // interface 0 has no such report: it isn't even asked (it would be sent to first)
        let v3 = device("razer-pad-v3", 0x0a4c, &[("p0", 0), ("p1", 1)]);
        assert_eq!(read_battery_with(&mut pad(4, 244, 0), &v3), Ok(Reading::new(96, false)), "raw 244 on a real pad");
        assert_eq!(working().get("razer-pad-v3").map(|p| p.to_string_lossy().into_owned()).as_deref(), Some("p1"));
        let v4 = device("razer-pad-v4", 0x0a74, &[("p1", 1)]);
        assert_eq!(read_battery_with(&mut pad(10, 128, 1), &v4), Ok(Reading::new(50, true)));
        let family = |pid| crate::cable::family_of(RAZER, pid, "", Some("razer")).unwrap();
        assert_eq!(family(0x0a74).cable, Some(true));
        assert_eq!(family(0x0a78).key, family(0x0a74).key);
    }

    #[test]
    fn wolverine_on_its_dongle_is_left_to_fall_asleep_one_question_in_20_minutes() {
        let d = device("razer-pad-sleep", 0x0a4c, &[("p1", 1)]);
        let mut p = pad(4, 200, 0);
        assert_eq!(read_battery_with(&mut p, &d), Ok(Reading::new(78, false)));
        p.level = 100;
        assert_eq!(read_battery_with(&mut p, &d), Ok(Reading::new(78, false)));
        assert_eq!(p.asked, [CMD_BATTERY, CMD_CHARGING], "level and charging, once");
        // on its cable it is asked every time
        let wired = device("razer-pad-wired", 0x0a57, &[("p1", 1)]);
        let mut p = pad(10, 200, 0);
        assert!(read_battery_with(&mut p, &wired).is_ok() && read_battery_with(&mut p, &wired).is_ok());
        assert_eq!(p.asked.len(), 4);
        let zero = |id: &str, charging| read_battery_with(&mut pad(10, 0, charging), &device(id, 0x0a78, &[("p1", 1)]));
        assert_eq!(zero("razer-pad-off", 0), Err("device is off".into()));
        // 0 while it charges isn't "off"
        assert_eq!(zero("razer-pad-charging", 1), Err(crate::drivers::tabled::WAITING.into()));
    }
}
