//! The check behind Settings > Help ("Check for problems"). Tests this install, this PC and the
//! user's devices, then says where a problem most likely is, so a support request starts from
//! facts. Also the reports behind "Send device report" and "It works". Port of
//! src/main/diagnostics.js.
//!
//! The report can end up in a public GitHub issue, so nothing personal goes in it: no user name,
//! no device serial or Bluetooth address, and no names the user gave their devices.
//!
//! Devices and requests are the JSON objects the JS functions got (a saved card as the store
//! keeps it, the request the window sends), read with JS rules (`x || y`, `String(x)`, ...), so
//! the window and the report behave the same as in the Electron app.
//!
//! Where the Rust app differs, on purpose:
//! - No Python check. The Electron app read the MCHOSE headset through Python, so the check
//!   tested for Python and its hid module when an MCHOSE headset was saved (`checkPython`). The
//!   Rust app reads it with its own built-in reader, so nothing needs Python any more and that
//!   check is left out of the list; the others keep their order.
//! - The Windows check runs the Rust app's own Windows battery scan (direct Windows calls, no
//!   PowerShell), so when it fails it says Windows didn't answer rather than that PowerShell
//!   couldn't run.
//! - The report's second line names the app's runtime ([`System::runtime`]): "Electron 33" in the
//!   Electron app, the Rust app and its WebView2 here.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Instant;

use regex::{NoExpand, Regex};
use serde_json::{json, Map, Value};

use super::http::{Fetcher, Request};
use super::js::{
    count, decode_uri_component, encode_uri_component, encoded_len, is_integer, number, number_of, pad_start, parse_date, radix16,
    slice_utf16, strict_eq, string_of, trim, truthy, WS_CLASS,
};
use super::package;
use crate::diagnostics::{ASLEEP, NEEDS_PYTHON, NO_ANSWER, OFF_OR_ASLEEP, TURNED_OFF_IN_SETTINGS};
use crate::drivers::exchange::js_round;
use crate::Res;

const REPO: &str = "battery-hub/battery-hub";
const LATEST_RELEASE: &str = "https://api.github.com/repos/battery-hub/battery-hub/releases/latest";
/// GitHub's API allows 60 requests an hour per network without signing in, which a shared or busy
/// network can use up. The releases page has no such limit: it redirects to /releases/tag/vX.Y.Z,
/// so the version is read from where it lands.
const LATEST_RELEASE_PAGE: &str = "https://github.com/battery-hub/battery-hub/releases/latest";
const ISSUE_SEARCH: &str = "https://api.github.com/search/issues";
const NETWORK_TIMEOUT_MS: u64 = 5000;
const GITHUB_HEADERS: [(&str, &str); 2] = [("User-Agent", "Battery-Hub"), ("Accept", "application/vnd.github+json")];
const LOG_DAYS: f64 = 7.0;
const LOG_LINES: usize = 8;
const CRASHES_WORTH_MENTIONING: usize = 3;
/// Windows can't open a link over 2081 characters.
pub const URL_LIMIT: usize = 2000;
const CUT_SHORT: &str = "(Cut short to fit a link. Paste the full report here.)";
const FRAMES_IN_REPORT: usize = 12;
const BYTES_PER_FRAME: usize = 32;
const MAX_BYTES_PER_FRAME: usize = 64;
const KEYBOARD_REPEATS: f64 = 3.0;
/// The HID-over-Bluetooth services (Classic 0x1124, LE HID 0x1812) in a collection's path.
static BLUETOOTH_PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)0000(1124|1812)-0000-1000-8000-00805f9b34fb").unwrap());
/// The lines of the check that go in a device report's notes.
static BRIEF_LINES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(Verdict|Windows|Package fingerprint|- (FAIL|WARN))").unwrap());
static LOG_ERROR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[([^\]]+)\] (ERROR|FATAL)").unwrap());
static LOG_TIME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[([^\]]+)\]").unwrap());
static TAG_IN_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/releases/tag/v?([^/?#]+)$").unwrap());
static BLUETOOTH_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(bt|ble):").unwrap());

pub const PC: &str = "pc";
pub const APP: &str = "app";
pub const DEVICE: &str = "device";

/// When the whole app is ended from outside (Task Manager, a script, Windows shutting down),
/// Electron reports every helper process as "crashed" with exit code -1 in the same instant, and
/// they land in the log as errors. That is the app being closed, not crashing, so it isn't
/// counted. A burst counts as one only when it has at least two lines, all of them helper
/// processes gone with exit code -1; a real crash has its own exit code and comes alone, or with
/// other errors that keep it counted. (The Rust app has no helper processes and never writes
/// these lines; the rule stays for logs that have them.)
const BURST_MS: f64 = 1000.0;
static ENDED_FROM_OUTSIDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\] (ERROR child|FATAL render)-process-gone: \{.*"exitCode":-1[,}]"#).unwrap());

// ---- sanitizing ----

static USERS_DIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r#"[a-zA-Z]:[\\/][uU][sS][eE][rR][sS][\\/][^\\/{WS_CLASS}"']+"#)).unwrap());
static DEVICE_PATH_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r#"\\\\\?\\[^{WS_CLASS}"']+"#)).unwrap());
/// JS `\b` is an ASCII word boundary.
static SERIAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:\b)[0-9a-fA-F]{12}(?-u:\b)").unwrap());
static MAC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:\b)[0-9a-fA-F]{2}(?::[0-9a-fA-F]{2}){5}(?-u:\b)").unwrap());

/// The user's home folder, as Node's `os.homedir()` gives it on Windows (USERPROFILE).
pub fn home_dir() -> String {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default()
}

/// Hides the user's home folder and name (`~`), device paths, and anything that looks like a
/// serial or a Bluetooth address.
pub fn sanitize(text: &str, home: &str) -> String {
    let mut out = text.to_string();
    if !home.is_empty() {
        let home_re = Regex::new(&format!("(?i){}", regex::escape(home))).expect("an escaped literal");
        out = home_re.replace_all(&out, NoExpand("~")).into_owned();
    }
    out = USERS_DIR.replace_all(&out, NoExpand("~")).into_owned();
    out = DEVICE_PATH_TEXT.replace_all(&out, NoExpand("<device path>")).into_owned();
    out = SERIAL.replace_all(&out, NoExpand("<address>")).into_owned();
    MAC.replace_all(&out, NoExpand("<address>")).into_owned()
}

// ---- small helpers ----

/// JS `x || fallback` for text: `x` as `String(x)` when truthy.
fn text_or(v: Option<&Value>, fallback: &str) -> String {
    if truthy(v) {
        string_of(v)
    } else {
        fallback.to_string()
    }
}

/// diagnostics.js `hex4(n)`: four hex digits; a value Windows didn't give (a collection without a
/// usage: undefined, null, NaN) shows as ---- rather than NaN.
pub fn hex4(n: Option<&Value>) -> String {
    match n {
        None | Some(Value::Null) => "----".into(),
        Some(v) => hex4_num(number_of(Some(v))),
    }
}

fn hex4_num(n: f64) -> String {
    if n.is_nan() {
        "----".into()
    } else {
        pad_start(&radix16(n), 4, '0')
    }
}

/// Whether `latest` is a higher version than `current` (both "1.2.3", maybe with a "v").
pub fn is_newer(latest: &str, current: &str) -> bool {
    let parts = |v: &str| -> Vec<f64> { v.strip_prefix('v').unwrap_or(v).split('.').map(number).collect() };
    let (a, b) = (parts(latest), parts(current));
    let at = |p: &[f64], i: usize| p.get(i).copied().filter(|x| !x.is_nan() && *x != 0.0).unwrap_or(0.0);
    for i in 0..3 {
        if at(&a, i) != at(&b, i) {
            return at(&a, i) > at(&b, i);
        }
    }
    false
}

/// "just now", "5 min ago", "3 h ago", "4 days ago".
fn ago(ms: f64) -> String {
    let minutes = js_round(ms / 60000.0);
    if minutes < 1.0 {
        return "just now".into();
    }
    if minutes < 60.0 {
        return format!("{} min ago", super::js::num_str(minutes));
    }
    let hours = js_round(minutes / 60.0);
    if hours < 48.0 {
        format!("{} h ago", super::js::num_str(hours))
    } else {
        format!("{} days ago", super::js::num_str(js_round(hours / 24.0)))
    }
}

// ---- checks ----

/// One line of the check: what the window shows (`id`, `title`, `status`, `detail`, `side`,
/// `fix`), plus what only the report gets.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Check {
    pub id: String,
    pub title: String,
    /// "ok", "warn" or "fail".
    pub status: &'static str,
    pub detail: String,
    /// Where the fault most likely is: [`PC`], [`APP`] or [`DEVICE`].
    pub side: Option<&'static str>,
    pub fix: Option<String>,
    // Only in the report:
    pub fingerprint: Option<String>,
    pub files: Vec<String>,
    pub error: Option<String>,
    pub device: Option<DeviceLine>,
}

/// A device's line in the report: nothing the user named, no serial.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceLine {
    pub product: String,
    pub driver: String,
    pub hardware: String,
    pub connections: f64,
    pub error: Option<String>,
}

fn check(id: &str, title: &str, status: &'static str, detail: impl Into<String>) -> Check {
    Check { id: id.into(), title: title.into(), status, detail: detail.into(), ..Default::default() }
}

impl Check {
    fn side(mut self, side: &'static str) -> Self {
        self.side = Some(side);
        self
    }

    fn fix(mut self, fix: &str) -> Self {
        self.fix = Some(fix.into());
        self
    }

    /// What the window gets: the check without the report-only parts.
    pub fn shown(&self) -> Value {
        json!({ "id": self.id, "title": self.title, "status": self.status, "detail": self.detail, "side": self.side, "fix": self.fix })
    }
}

/// The install files, against the manifest written when it was built. Running from source (no
/// manifest beside the .exe for the Rust app) there is nothing to test.
pub fn check_package(root: &Path, packaged: bool) -> Check {
    const TITLE: &str = "Install files";
    if !packaged {
        return check("package", TITLE, "ok", "Running from source, so there is nothing to test.");
    }
    let Some(result) = package::verify(root) else {
        return check("package", TITLE, "fail", "This install is missing its file list, so it can't be tested.").side(PC).fix("Reinstall Battery Hub.");
    };
    let bad = result.missing.len() + result.changed.len();
    if bad == 0 {
        let mut c = check("package", TITLE, "ok", format!("All {} files match what was shipped.", result.total));
        c.fingerprint = Some(result.fingerprint);
        return c;
    }
    let mut c = check("package", TITLE, "fail", format!("{bad} of {} files are missing or changed.", result.total))
        .side(PC)
        .fix("Reinstall Battery Hub. If it happens again, antivirus software may be changing its files.");
    c.fingerprint = Some(result.fingerprint);
    c.files = result.missing.into_iter().chain(result.changed).take(10).collect();
    c
}

/// This version against the latest release (`latest` is what [`fetch_latest_version`] found). The
/// Microsoft Store hands a new version out a few days after GitHub, once Microsoft has checked it.
pub fn check_version(current: &str, latest: Res<String>, from_store: bool) -> Check {
    match latest {
        Ok(latest) if from_store && is_newer(&latest, current) => {
            check("version", "Version", "warn", format!("You have {current}. The latest is {latest}."))
                .side(PC)
                .fix("Updates come from the Microsoft Store. Open it and check for updates.")
        }
        Ok(latest) if is_newer(&latest, current) => check("version", "Version", "fail", format!("You have {current}. The latest is {latest}."))
            .side(PC)
            .fix("Update first: this problem may already be fixed."),
        Ok(_) => check("version", "Version", "ok", format!("You have {current}, the latest version.")),
        Err(_) => check("version", "Version", "warn", format!("You have {current}. Couldn't reach GitHub to compare."))
            .side(PC)
            .fix("Check your internet connection."),
    }
}

/// Settings can be written to `folder` and read back.
pub fn check_storage(folder: &Path) -> Check {
    let probe = folder.join(format!(".write-test-{}", std::process::id()));
    let works = (|| -> std::io::Result<bool> {
        fs::write(&probe, "ok")?;
        let works = fs::read_to_string(&probe)? == "ok";
        fs::remove_file(&probe)?;
        Ok(works)
    })();
    if matches!(works, Ok(true)) {
        return check("storage", "Saved settings", "ok", "Settings can be saved and read back.");
    }
    check("storage", "Saved settings", "fail", "Settings can't be saved.")
        .side(PC)
        .fix("Check your disk has free space and that antivirus software isn't blocking Battery Hub.")
}

/// The device reader answers: `enumerate` lists the HID devices and returns how many.
pub fn check_device_reader(enumerate: &dyn Fn() -> Res<usize>) -> Check {
    let started = Instant::now();
    match enumerate() {
        Ok(n) => check("hid", "Device reader", "ok", format!("Working: found {} in {} ms.", count(n as f64, "device"), started.elapsed().as_millis())),
        Err(e) => {
            // It did start, but Windows took too long to list the USB devices (issue #355, upgrade-electron
            // e3a9270): reinstalling won't help. JS /timed out|timeout/i.
            let lower = e.to_lowercase();
            let mut c = if lower.contains("timed out") || lower.contains("timeout") {
                check("hid", "Device reader", "fail", "Windows took too long to list your USB devices.")
                    .side(PC)
                    .fix("Restart Battery Hub and press Run check again. If it keeps happening, unplug USB hubs or receivers you don't use.")
            } else {
                check("hid", "Device reader", "fail", "The part that talks to your devices didn't start.")
                    .side(PC)
                    .fix("Reinstall Battery Hub. If that doesn't help, antivirus software may be blocking it.")
            };
            c.error = Some(e);
            c
        }
    }
}

/// Windows' battery list for Bluetooth and Xbox devices can be read: `self_test` is
/// `SystemBatteries::self_test()` (how many levels Windows has, or why the scan failed).
pub fn check_windows_access(self_test: Res<usize>) -> Check {
    match self_test {
        Ok(n) => check("windows", "Windows Bluetooth access", "ok", format!("Working: Windows has a battery reading for {}.", count(n as f64, "device"))),
        Err(e) => {
            // The Electron app ran a PowerShell script here and said "PowerShell couldn't run";
            // the Rust app asks Windows directly, so the text says what failed.
            let mut c = check("windows", "Windows Bluetooth access", "warn", "Windows didn't answer, so Bluetooth and Xbox batteries can't be read.")
                .side(PC)
                .fix("Restart the PC, then run this check again.");
            c.error = Some(e);
            c
        }
    }
}

/// "vendor:product" in hex from a device id ("13652:62858:serial" is "3554:f58a"), else the
/// id's first part ("bt", "ble", "xinput").
pub fn vendor_product(id: &str) -> String {
    let mut parts = id.split(':');
    let first = parts.next().unwrap_or("");
    let vendor = number(first);
    let product = parts.next().map(number);
    match product {
        Some(p) if is_integer(vendor) && is_integer(p) => format!("{}:{}", hex4_num(vendor), hex4_num(p)),
        _ => first.to_string(),
    }
}

/// Windows shows Bluetooth devices under the name the user gave them.
fn report_name(device: &Value) -> String {
    if BLUETOOTH_ID.is_match(&string_of(device.get("id"))) {
        "Bluetooth device".into()
    } else {
        text_or(device.get("product"), "Unknown")
    }
}

/// One saved device (a card as the store keeps it). A device that is asleep, off or turned off in
/// Settings is fine; a real error or no reading at all is a warning on the device's side.
pub fn check_device(device: &Value, now: f64) -> Check {
    let name = text_or(device.get("customName").filter(|v| truthy(Some(v))).or(device.get("product")), "Device");
    let links = match device.get("links") {
        Some(Value::Array(a)) => a.len() as f64,
        Some(Value::String(s)) => s.encode_utf16().count() as f64,
        v if !truthy(v) => 0.0,
        _ => f64::NAN,
    };
    let error_value = device.get("lastError").filter(|v| truthy(Some(v)));
    let facts = DeviceLine {
        product: report_name(device),
        driver: text_or(device.get("driverId"), "generic"),
        hardware: vendor_product(&string_of(device.get("id"))),
        connections: 1.0 + links,
        error: error_value.map(|v| string_of(Some(v))),
    };
    let id = format!("device:{}", string_of(device.get("id")));
    let make = |status: &'static str, detail: String| {
        let mut c = check(&id, &name, status, detail);
        c.device = Some(facts.clone());
        c
    };
    let error = facts.error.clone();
    let last_read = if truthy(device.get("lastReadingAt")) {
        format!("Last read {}.", ago(now - number_of(device.get("lastReadingAt"))))
    } else {
        String::new()
    };
    if strict_eq(device.get("online"), Some(&Value::Bool(false))) {
        let off = OFF_OR_ASLEEP.is_match(error.as_deref().unwrap_or(""));
        return make("ok", if off { "Asleep or turned off." } else { "Not connected right now." }.into());
    }
    if let Some(error) = error {
        if ASLEEP.is_match(&error) {
            return make("ok", "Asleep or turned off.".into());
        }
        if TURNED_OFF_IN_SETTINGS.is_match(&error) {
            return make("ok", format!("{error}."));
        }
        // Only a card taken over from the Electron app can still hold this (the Rust app needs no
        // Python); the poller replaces it at its first read.
        if NEEDS_PYTHON.is_match(&error) {
            return make("warn", "Needs Python. See the fix above.".into()).side(PC);
        }
        // A device that has answered before and stops answering has usually just gone to sleep.
        if NO_ANSWER.is_match(&error) && !last_read.is_empty() {
            return make("ok", format!("Didn't answer, so it may be asleep. {last_read}"));
        }
        return make("warn", format!("Can't read it: {error}")).side(DEVICE).fix("Reconnect it. If that doesn't help, send a support request.");
    }
    if last_read.is_empty() {
        return make("warn", "No battery reading yet.".into()).side(DEVICE).fix("Turn it off and on, then run this check again.");
    }
    make("ok", last_read)
}

/// The ERROR and FATAL lines of the last week from the app's log (`[ISO time] TAG message`, as
/// main.js logLine and the Rust app's applog write them). No log: none.
pub fn read_log(file: &Path, now: f64) -> Vec<String> {
    match fs::read(file) {
        Ok(bytes) => read_log_text(&String::from_utf8_lossy(&bytes), now),
        Err(_) => Vec::new(),
    }
}

/// [`read_log`] on the log's text.
pub fn read_log_text(text: &str, now: f64) -> Vec<String> {
    let since = now - LOG_DAYS * 86_400_000.0;
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter(|line| LOG_ERROR.captures(line).and_then(|m| parse_date(&m[1])).is_some_and(|t| t >= since))
        .map(str::to_string)
        .collect()
}

fn time_of(line: &str) -> Option<f64> {
    LOG_TIME.captures(line).and_then(|m| parse_date(&m[1]))
}

/// The log's errors split into real crashes and the times the whole app was ended from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    pub crashes: Vec<String>,
    pub forced_closes: usize,
}

pub fn split_forced_closes(errors: &[String]) -> Split {
    let mut crashes = Vec::new();
    let mut forced_closes = 0;
    let mut burst: Vec<&String> = Vec::new();
    let mut flush = |burst: &mut Vec<&String>| {
        if burst.len() >= 2 && burst.iter().all(|l| ENDED_FROM_OUTSIDE.is_match(l)) {
            forced_closes += 1;
        } else {
            crashes.extend(burst.iter().map(|l| (*l).clone()));
        }
        burst.clear();
    };
    for line in errors {
        if let Some(prev) = burst.last() {
            let close = matches!((time_of(line), time_of(prev)), (Some(a), Some(b)) if (a - b).abs() <= BURST_MS);
            if !close {
                flush(&mut burst);
            }
        }
        burst.push(line);
    }
    flush(&mut burst);
    Split { crashes, forced_closes }
}

pub fn check_crashes(errors: &[String]) -> Check {
    let Split { crashes, forced_closes } = split_forced_closes(errors);
    let summary = if crashes.is_empty() { "None in the last week.".to_string() } else { format!("{} in the last week.", crashes.len()) };
    let ended = if forced_closes > 0 {
        format!(
            " The app was ended from outside {} (Windows shutting down, or ended in Task Manager), which isn't counted.",
            count(forced_closes as f64, "time")
        )
    } else {
        String::new()
    };
    if crashes.len() < CRASHES_WORTH_MENTIONING {
        return check("errors", "Recent errors", "ok", summary + &ended);
    }
    check("errors", "Recent errors", "warn", summary + &ended).side(APP)
}

/// What the whole check comes to.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// "good", "warn" or "bad".
    pub tone: &'static str,
    pub side: Option<&'static str>,
    pub title: &'static str,
    pub detail: &'static str,
}

impl Verdict {
    pub fn to_value(&self) -> Value {
        json!({ "tone": self.tone, "side": self.side, "title": self.title, "detail": self.detail })
    }
}

pub fn verdict_of(checks: &[Check]) -> Verdict {
    let on_pc = checks.iter().any(|c| c.status == "fail" && c.side == Some(PC));
    let others = checks.iter().any(|c| c.status != "ok" && c.side != Some(PC));
    let soft_pc = checks.iter().any(|c| c.status == "warn" && c.side == Some(PC));
    if on_pc {
        return Verdict {
            tone: "bad",
            side: Some(PC),
            title: "The problem looks to be on this PC",
            detail: "Try the fixes below first. They may solve it without needing support.",
        };
    }
    if others {
        return Verdict {
            tone: "warn",
            side: Some(APP),
            title: "Your install and PC look fine",
            detail: "This may be a Battery Hub problem. Send a support request and we'll take a look.",
        };
    }
    if soft_pc {
        return Verdict { tone: "warn", side: Some(PC), title: "Mostly fine", detail: "One thing on this PC needs a look. See below." };
    }
    Verdict {
        tone: "good",
        side: None,
        title: "Everything looks fine",
        detail: "If something still seems wrong, send a support request and describe it.",
    }
}

/// This PC and the app's runtime, for the report's second line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct System {
    /// Node's `os.release()`: "10.0.26300".
    pub windows: String,
    /// Node's `os.arch()`: "x64", "arm64", "ia32".
    pub arch: String,
    /// "Electron 33" in the Electron app; the Rust app and its WebView2 version here.
    pub runtime: String,
}

impl System {
    pub fn this_pc(runtime: &str) -> System {
        System { windows: windows_release(), arch: node_arch().into(), runtime: runtime.into() }
    }
}

/// Node's `os.arch()` for this build.
fn node_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "x86" => "ia32",
        "aarch64" => "arm64",
        other => other,
    }
}

/// Node's `os.release()` on Windows: "major.minor.build" (from the registry, the same numbers
/// RtlGetVersion gives).
pub fn windows_release() -> String {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let dword = |name: &str| -> Option<u32> {
            let name = wide(name);
            let (mut value, mut size) = (0u32, 4u32);
            let r = unsafe {
                RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_DWORD, None, Some((&mut value as *mut u32).cast()), Some(&mut size))
            };
            (r == ERROR_SUCCESS).then_some(value)
        };
        let build = {
            let name = wide("CurrentBuildNumber");
            let mut buf = [0u16; 64];
            let mut size = (buf.len() * 2) as u32;
            let r = unsafe {
                RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
            };
            (r == ERROR_SUCCESS).then(|| {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                String::from_utf16_lossy(&buf[..end])
            })
        };
        match (dword("CurrentMajorVersionNumber"), dword("CurrentMinorVersionNumber"), build) {
            (Some(major), Some(minor), Some(build)) => format!("{major}.{minor}.{build}"),
            _ => String::new(),
        }
    }
    #[cfg(not(windows))]
    {
        String::new()
    }
}

/// What the report starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub version: String,
    pub packaged: bool,
    /// The Microsoft Store's copy.
    pub store: bool,
    pub system: System,
}

/// The report: plain text, sanitized, with the checks, the devices and the last errors.
pub fn format_report(checks: &[Check], verdict_title: &str, facts: &Facts, errors: &[String], home: &str) -> String {
    let mut lines = vec![
        format!("Verdict: {verdict_title}"),
        String::new(),
        format!(
            "Battery Hub {}{}{}",
            facts.version,
            if facts.packaged { "" } else { " (from source)" },
            if facts.store { " (Microsoft Store)" } else { "" }
        ),
        format!("Windows {} {}, {}", facts.system.windows, facts.system.arch, facts.system.runtime),
    ];
    if let Some(fp) = checks.iter().find(|c| c.id == "package").and_then(|c| c.fingerprint.as_ref()).filter(|f| !f.is_empty()) {
        lines.push(format!("Package fingerprint: {fp}"));
    }
    lines.push(String::new());
    lines.push("Checks:".into());
    for c in checks.iter().filter(|c| c.device.is_none()) {
        lines.push(format!("- {} {}: {}", c.status.to_uppercase(), c.title, c.detail));
        for f in &c.files {
            lines.push(format!("    {f}"));
        }
        if let Some(e) = c.error.as_ref().filter(|e| !e.is_empty()) {
            lines.push(format!("    {}", e.split('\n').next().unwrap_or("")));
        }
    }
    let devices: Vec<&Check> = checks.iter().filter(|c| c.device.is_some()).collect();
    if !devices.is_empty() {
        lines.push(String::new());
        lines.push("Devices:".into());
    }
    for c in devices {
        let d = c.device.as_ref().expect("filtered");
        let error = d.error.as_ref().map(|e| format!(": {e}")).unwrap_or_default();
        lines.push(format!("- {} {} ({}, {}, {}){error}", c.status.to_uppercase(), d.product, d.hardware, d.driver, count(d.connections, "connection")));
    }
    if !errors.is_empty() {
        lines.push(String::new());
        lines.push(format!("Recent errors (last {} of {}):", errors.len().min(LOG_LINES), errors.len()));
        lines.extend(errors[errors.len().saturating_sub(LOG_LINES)..].iter().map(|e| slice_utf16(e, 200).to_string()));
    }
    sanitize(&lines.join("\n"), home)
}

// ---- links ----

/// The issue form a link fills in: `{ template, fields }`. Sent as it is without an account
/// (relay.rs), so nothing is cut there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub template: String,
    pub fields: Vec<(String, String)>,
}

impl Form {
    pub fn to_value(&self) -> Value {
        let fields: Map<String, Value> = self.fields.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
        json!({ "template": self.template, "fields": fields })
    }
}

/// A link that opens a filled-in issue, whether everything fit in it, and the whole form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub complete: bool,
    pub form: Form,
}

impl Link {
    /// Adds `url`, `complete` and `form` to a result object (the JS `...issueLink(...)`).
    fn add_to(&self, out: &mut Map<String, Value>) {
        out.insert("url".into(), json!(self.url));
        out.insert("complete".into(), json!(self.complete));
        out.insert("form".into(), self.form.to_value());
    }
}

/// A link that opens a filled-in issue. Nothing is posted until the person submits it on GitHub.
/// The last field is cut if the link gets too long, so it goes last with its most useful lines
/// first. `complete` says if everything fit.
pub fn issue_link(template: &str, fields: Vec<(String, String)>, limit: usize) -> Link {
    let base = format!("https://github.com/{REPO}/issues/new?template={template}&");
    let link = |values: &[(String, String)]| -> String {
        base.clone() + &values.iter().map(|(name, value)| format!("{name}={}", encode_uri_component(value))).collect::<Vec<_>>().join("&")
    };
    let whole = link(&fields);
    let form = Form { template: template.into(), fields: fields.clone() };
    if whole.len() <= limit || fields.is_empty() {
        return Link { url: whole, complete: true, form };
    }
    // Drop the last field's lines from the end until the link fits, counting lengths instead of
    // building every shorter link (the same result as the JS loop).
    let (last_name, last_value) = fields.last().expect("not empty");
    let lines: Vec<&str> = last_value.split('\n').collect();
    let others: usize = fields[..fields.len() - 1].iter().map(|(n, v)| n.len() + 1 + encoded_len(v) + 1).sum();
    let fixed = base.len() + others + last_name.len() + 1;
    let mut prefix = vec![0usize];
    for line in &lines {
        prefix.push(prefix.last().unwrap() + encoded_len(line));
    }
    // `${lines.join('\n')}\n${CUT_SHORT}`, encoded: each newline is 3 characters.
    let cut_len = |n: usize| if n == 0 { 3 + encoded_len(CUT_SHORT) } else { prefix[n] + 3 * n + encoded_len(CUT_SHORT) };
    let mut n = lines.len();
    while n > 0 && fixed + cut_len(n) > limit {
        n -= 1;
    }
    let mut cut = fields.clone();
    cut.last_mut().expect("not empty").1 = format!("{}\n{CUT_SHORT}", lines[..n].join("\n"));
    Link { url: link(&cut), complete: false, form }
}

/// The support request form, with the report.
pub fn request_url(report: &str, limit: usize) -> Link {
    issue_link("support-request.yml", vec![("title".into(), "Support request".into()), ("report".into(), report.into())], limit)
}

// ---- device reports ----

/// One HID collection of the live device (JS `live.channels`): its path (for telling a Bluetooth
/// link) and its usage page and usage, absent when Windows gives none (0 in hub-core's device
/// list, `undefined` from node-hid).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveChannel {
    pub path: String,
    pub usage_page: Option<u16>,
    pub usage: Option<u16>,
}

impl LiveChannel {
    /// The collections of a device in the live list.
    pub fn of(device: &crate::LogicalDevice) -> Vec<LiveChannel> {
        device
            .channels
            .iter()
            .map(|c| LiveChannel { path: c.path_str(), usage_page: (c.usage_page != 0).then_some(c.usage_page), usage: (c.usage != 0).then_some(c.usage) })
            .collect()
    }
}

fn hex4_opt(n: Option<u16>) -> String {
    n.map_or_else(|| "----".into(), |v| hex4_num(v as f64))
}

/// What a device report says about the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceFacts {
    pub product: String,
    pub manufacturer: String,
    pub hardware: String,
    pub driver: String,
    /// "Bluetooth", "USB" (connected now), or "Unknown" (gone).
    pub connection: String,
    pub has_keyboard: bool,
    /// Each distinct "page:usage".
    pub channels: Vec<String>,
}

/// `request` is the device (`id`, `product`, `manufacturer`, `driverId`); `live` its collections
/// when it is connected now.
pub fn device_facts(request: &Value, live: Option<&[LiveChannel]>) -> DeviceFacts {
    let channels = live.unwrap_or(&[]);
    let bluetooth = BLUETOOTH_ID.is_match(&string_of(request.get("id"))) || channels.iter().any(|c| BLUETOOTH_PATH.is_match(&c.path));
    let mut seen = Vec::new();
    for c in channels {
        let key = format!("{}:{}", hex4_opt(c.usage_page), hex4_opt(c.usage));
        if !seen.contains(&key) {
            seen.push(key);
        }
    }
    DeviceFacts {
        product: report_name(request),
        manufacturer: text_or(request.get("manufacturer"), ""),
        hardware: vendor_product(&string_of(request.get("id"))),
        driver: text_or(request.get("driverId"), "none"),
        connection: if bluetooth {
            "Bluetooth"
        } else if live.is_some() {
            "USB"
        } else {
            "Unknown"
        }
        .into(),
        has_keyboard: channels.iter().any(|c| c.usage_page == Some(1) && c.usage == Some(6)),
        channels: seen,
    }
}

/// A run of 6 varied, non-zero bytes looks like a Bluetooth address or a serial, so it's hidden.
/// A battery level is one byte among zeros and flags, so it survives this.
pub fn mask_ids(bytes: &[f64]) -> Vec<String> {
    let mut out: Vec<String> = bytes.iter().map(|b| pad_start(&radix16(*b), 2, '0')).collect();
    let mut i = 0;
    while i + 6 <= bytes.len() {
        let run = &bytes[i..i + 6];
        let mut distinct: Vec<f64> = Vec::new();
        for b in run {
            if !distinct.contains(b) {
                distinct.push(*b);
            }
        }
        if run.iter().all(|&b| b != 0.0 && b != 255.0) && distinct.len() >= 4 {
            for slot in &mut out[i..i + 6] {
                *slot = "xx".into();
            }
            i += 5;
        }
        i += 1;
    }
    out
}

/// JS `frameLine(frame)`: one captured message as the device report shows it.
pub fn frame_line(raw: &Value) -> String {
    Frame::of(raw).line()
}

/// A captured message as the window keeps it (the calibration scan's frames).
struct Frame<'a> {
    raw: &'a Value,
    bytes: Vec<f64>,
}

impl<'a> Frame<'a> {
    fn of(raw: &'a Value) -> Self {
        let bytes = match raw.get("bytes") {
            Some(Value::Array(a)) => a.iter().map(|b| number_of(Some(b))).collect(),
            _ => Vec::new(),
        };
        Frame { raw, bytes }
    }

    fn get(&self, key: &str) -> Option<&'a Value> {
        self.raw.get(key)
    }

    fn is_input(&self) -> bool {
        strict_eq(self.get("reportKind"), Some(&json!("input")))
    }

    fn count(&self) -> f64 {
        number_of(self.get("count"))
    }

    /// Pages that carry movement, keys or media keys. Frames from any other page are the device's own.
    fn is_own_page(&self) -> bool {
        !matches!(self.get("usagePage"), Some(Value::Number(n)) if [1.0, 7.0, 12.0, 13.0].contains(&n.as_f64().unwrap_or(f64::NAN)))
    }

    fn key(&self) -> String {
        let bytes: Vec<String> = self.bytes.iter().map(|b| super::js::num_str(*b)).collect();
        format!(
            "{}:{}:{}:{}:{}",
            string_of(self.get("usagePage")),
            string_of(self.get("usage")),
            string_of(self.get("reportKind")),
            string_of(self.get("reportId")),
            bytes.join(",")
        )
    }

    /// JS `shownLength`: the first 32 bytes, or up to the last non-zero byte within 64: a long report
    /// can carry the battery past byte 32 (the GameSir Cyclone 2's is byte 36, issue #495).
    fn shown_length(&self) -> usize {
        // JS `!bytes[last]`: 0 and NaN are both "nothing there".
        let data = self.bytes.iter().rposition(|b| *b != 0.0 && !b.is_nan()).map_or(0, |last| last + 1);
        self.bytes.len().min(BYTES_PER_FRAME.max(data.min(MAX_BYTES_PER_FRAME)))
    }

    fn line(&self) -> String {
        let shown = self.shown_length();
        let hex = mask_ids(&self.bytes[..shown]).join("");
        let more = if self.bytes.len() > shown { "..." } else { "" };
        let kind = if self.is_input() { "" } else { "feature " };
        format!(
            "{}:{} {kind}report {}, seen {}x: {hex}{more}",
            hex4(self.get("usagePage")),
            hex4(self.get("usage")),
            string_of(self.get("reportId")),
            string_of(self.get("count"))
        )
    }
}

/// What was tried and what came back, with the bytes: they're what a battery gets decoded from.
/// A scan's messages are public once sent, so:
/// - a keyboard's typing channels are left out, and of its own channels only messages seen
///   [`KEYBOARD_REPEATS`] times or more: those are status messages. Typed keys each show once,
///   and the order is lost, so nothing typed can be read back from what's kept
/// - anything that looks like an address or serial is masked ([`mask_ids`])
pub fn scan_lines(request: &Value, facts: &DeviceFacts) -> Vec<String> {
    let channels = facts.channels.join(", ");
    let mut lines = vec![format!("Channels: {}", if channels.is_empty() { "unknown" } else { &channels })];
    if truthy(request.get("failedReads")) {
        lines.push(format!("Failed reads in a row: {}", string_of(request.get("failedReads"))));
    }
    if truthy(request.get("lastError")) {
        lines.push(format!("Last error: {}", string_of(request.get("lastError"))));
    }
    let empty = Vec::new();
    let scans = match request.get("scans") {
        Some(Value::Array(a)) => a,
        _ => &empty,
    };
    for (i, scan) in scans.iter().enumerate() {
        let outcome = if truthy(scan.get("error")) {
            format!("failed ({})", string_of(scan.get("error")))
        } else if truthy(scan.get("captured")) {
            let n = scan.get("captured");
            format!("{} message{}", string_of(n), if strict_eq(n, Some(&json!(1))) { "" } else { "s" })
        } else {
            "nothing captured".into()
        };
        lines.push(format!("Scan {}: {outcome}", i + 1));
    }
    let frames: Vec<Frame> = match request.get("frames") {
        Some(Value::Array(a)) => a.iter().map(Frame::of).collect(),
        _ => Vec::new(),
    };
    let mut seen = std::collections::HashSet::new();
    let unique: Vec<&Frame> = frames.iter().filter(|f| seen.insert(f.key())).collect();
    let feature: Vec<&Frame> = unique.iter().copied().filter(|f| !f.is_input()).collect();
    let mut input: Vec<&Frame> = unique.iter().copied().filter(|f| f.is_input()).collect();
    // b.count - a.count, a stable sort (NaN counts as equal).
    input.sort_by(|a, b| b.count().partial_cmp(&a.count()).unwrap_or(std::cmp::Ordering::Equal));
    if facts.has_keyboard {
        let kept: Vec<&Frame> = input.iter().copied().filter(|f| f.is_own_page() && f.count() >= KEYBOARD_REPEATS).collect();
        if kept.len() < input.len() {
            lines.push(format!("Input messages: {} left out because this device has a keyboard", input.len() - kept.len()));
        }
        input = kept;
    }
    lines.extend(feature.into_iter().chain(input).take(FRAMES_IN_REPORT).map(|f| f.line()));
    lines
}

/// An id several products share (a table entry tells them apart by name, as on 05ac:024f) is only
/// the same hardware when the name matches too (issue #497: a GANSS board was sent to an AULA's
/// report). (upgrade-electron ec53204)
fn shared_id(vendor: &str, product: &str) -> bool {
    let (Ok(v), Ok(p)) = (u16::from_str_radix(vendor, 16), u16::from_str_radix(product, 16)) else {
        return false;
    };
    crate::drivers::table::devices().iter().any(|e| e.product.is_some() && e.vendor_id == v && e.product_ids.contains(&p))
}

/// An earlier report on the same hardware, so people add to it instead of opening another. Open
/// issues come first. GitHub search is the only lookup; if it can't be reached, nothing is
/// blocked (the caller treats an error as nothing found). `{ number, url, state }`. On a shared id
/// the device's `name` is searched for too.
pub fn find_existing_report(fetcher: &Fetcher<'_>, vendor: &str, product: &str, name: &str) -> Res<Option<Map<String, Value>>> {
    let named = if shared_id(vendor, product) { trim(&name.replace(['"', '\\'], "")).to_string() } else { String::new() };
    let named = if named.is_empty() { String::new() } else { format!(" \"{named}\"") };
    let q = format!("repo:{REPO} is:issue in:body \"VID_{vendor}\" \"PID_{product}\"{named}");
    let url = format!("{ISSUE_SEARCH}?q={}&per_page=20", encode_uri_component(&q));
    let response = fetcher(&Request::get(&url, &GITHUB_HEADERS, NETWORK_TIMEOUT_MS))?;
    if !response.ok() {
        return Ok(None);
    }
    let data = response.json()?;
    if !data.is_object() {
        return Err("Cannot read properties of the search answer".into());
    }
    let items = match data.get("items") {
        v if !truthy(v) => Vec::new(),
        Some(Value::Array(a)) => a.clone(),
        _ => return Err("items.filter is not a function".into()),
    };
    if items.iter().any(|i| i.is_null()) {
        return Err("Cannot read properties of null".into());
    }
    let items: Vec<Value> = items.into_iter().filter(|i| !truthy(i.get("pull_request"))).collect();
    let best = items.iter().find(|i| strict_eq(i.get("state"), Some(&json!("open")))).or(items.first());
    Ok(best.map(|b| {
        let mut out = Map::new();
        for (to, from) in [("number", "number"), ("url", "html_url"), ("state", "state")] {
            if let Some(v) = b.get(from) {
                out.insert(to.into(), v.clone());
            }
        }
        out
    }))
}

/// Why a new report wouldn't help yet, checked before GitHub opens:
/// - outdated: an old version, where the problem may already be fixed
/// - sent: this PC opened a report on this device before
/// - known: someone already reported this hardware
pub fn report_gate(deps: &Deps, checks: &[Check], vendor: &str, product: Option<&str>, not_sent: bool, name: &str) -> Option<Value> {
    if let Some(version) = checks.iter().find(|c| c.id == "version").filter(|c| c.status == "fail") {
        return Some(json!({ "kind": "outdated", "detail": version.detail }));
    }
    let product = product.filter(|p| !p.is_empty())?;
    let key = format!("{vendor}:{product}");
    if let Ok(Some(existing)) = find_existing_report(deps.fetcher, vendor, product, name) {
        let mut gate = Map::new();
        gate.insert("kind".into(), json!("known"));
        gate.extend(existing);
        return Some(Value::Object(gate));
    }
    let sent_at = deps.reported.get(&key);
    if truthy(sent_at) && !not_sent {
        let q = format!("\"VID_{vendor}\" \"PID_{product}\"");
        return Some(json!({
            "kind": "sent",
            "sentAt": sent_at,
            "url": format!("https://github.com/{REPO}/issues?q={}", encode_uri_component(&q)),
        }));
    }
    None
}

/// "VID_3554 / PID_F58A" style parts of the hardware: vendor and product, upper case.
fn split_hardware(hardware: &str) -> (String, Option<String>) {
    let upper = hardware.to_uppercase();
    let mut parts = upper.split(':');
    let vendor = parts.next().unwrap_or("").to_string();
    (vendor, parts.next().map(str::to_string))
}

/// The ids field: "VID_3554 / PID_F58A", or the hardware as it is (e.g. "bt").
fn ids_field(vendor: &str, product: Option<&str>, hardware: &str) -> String {
    match product.filter(|p| !p.is_empty()) {
        Some(p) => format!("VID_{vendor} / PID_{p}"),
        None => hardware.into(),
    }
}

/// "Maker Product", leaving out an empty maker.
fn device_field(facts: &DeviceFacts) -> String {
    [facts.manufacturer.as_str(), facts.product.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

/// Everything the checks need (main.js supportDeps).
pub struct Deps<'a> {
    /// The install folder (for the Rust app, the .exe's folder).
    pub root: PathBuf,
    /// Installed with a file list (for the Rust app: a manifest beside the .exe).
    pub packaged: bool,
    /// The Microsoft Store's copy.
    pub store: bool,
    pub version: String,
    /// Where settings are saved.
    pub user_data: PathBuf,
    pub log_file: PathBuf,
    pub fetcher: &'a Fetcher<'a>,
    /// Lists the HID devices; how many.
    pub enumerate: &'a dyn Fn() -> Res<usize>,
    /// `SystemBatteries::self_test()`.
    pub windows_self_test: &'a dyn Fn() -> Res<usize>,
    /// The saved cards, in order, as the store keeps them.
    pub devices: Vec<Value>,
    /// Setting `reportedDevices`: "VVVV:PPPP" -> when this PC opened a report on it.
    pub reported: Value,
    pub system: System,
    /// The folder [`sanitize`] hides: [`home_dir`].
    pub home: String,
    /// Now, in ms since 1970.
    pub now: f64,
}

/// What the check found: what the window shows, and the report with its link.
#[derive(Debug, Clone, PartialEq)]
pub struct Health {
    pub checks: Vec<Check>,
    pub verdict: Verdict,
    pub report: String,
    pub link: Link,
}

impl Health {
    /// `{ checks, verdict, report, url, complete, form }`, the checks without their report-only parts.
    pub fn to_value(&self) -> Value {
        Value::Object(self.to_map())
    }

    fn to_map(&self) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("checks".into(), Value::Array(self.checks.iter().map(Check::shown).collect()));
        out.insert("verdict".into(), self.verdict.to_value());
        out.insert("report".into(), json!(self.report));
        self.link.add_to(&mut out);
        out
    }
}

/// The latest released version, from GitHub's API, else from where the releases page lands.
pub fn fetch_latest_version(fetcher: &Fetcher<'_>) -> Res<String> {
    let api = (|| -> Res<String> {
        let response = fetcher(&Request::get(LATEST_RELEASE, &GITHUB_HEADERS, NETWORK_TIMEOUT_MS))?;
        if !response.ok() {
            return Err(format!("status {}", response.status));
        }
        match response.json()?.get("tag_name") {
            Some(Value::String(tag)) => Ok(tag.strip_prefix('v').unwrap_or(tag).to_string()),
            _ => Err("Cannot read properties of undefined (reading 'replace')".into()),
        }
    })();
    let api_error = match api {
        Ok(version) => return Ok(version),
        Err(e) => e,
    };
    let head = Request { method: "HEAD", ..Request::get(LATEST_RELEASE_PAGE, &GITHUB_HEADERS, NETWORK_TIMEOUT_MS) };
    if let Some(page) = fetcher(&head).ok().filter(|p| p.ok()) {
        if let Some(tag) = TAG_IN_URL.captures(&page.url) {
            return decode_uri_component(&tag[1]);
        }
    }
    Err(api_error)
}

/// The whole check (Settings > Help).
pub fn run_checks(deps: &Deps) -> Health {
    let devices: Vec<&Value> = deps.devices.iter().filter(|d| !truthy(d.get("hidden"))).collect();
    let errors = read_log(&deps.log_file, deps.now);
    let mut checks = vec![
        check_package(&deps.root, deps.packaged),
        check_version(&deps.version, fetch_latest_version(deps.fetcher), deps.store),
        check_storage(&deps.user_data),
        check_device_reader(deps.enumerate),
        check_windows_access((deps.windows_self_test)()),
        // checkPython was here: nothing in the Rust app needs Python (see the module docs).
        check_crashes(&errors),
    ];
    checks.extend(devices.iter().map(|d| check_device(d, deps.now)));
    let verdict = verdict_of(&checks);
    let facts = Facts { version: deps.version.clone(), packaged: deps.packaged, store: deps.store, system: deps.system.clone() };
    let report = format_report(&checks, verdict.title, &facts, &split_forced_closes(&errors).crashes, &deps.home);
    let link = request_url(&report, URL_LIMIT);
    Health { checks, verdict, report, link }
}

/// The result of [`device_report`].
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceReport {
    pub health: Health,
    /// The device report: the device, the scan and the whole check.
    pub report: String,
    pub gate: Option<Value>,
    /// "VVVV:PPPP" when the device has USB ids.
    pub hardware: Option<String>,
    pub link: Link,
}

impl DeviceReport {
    /// `{ checks, verdict, report, url, complete, form, gate, hardware }`.
    pub fn to_value(&self) -> Value {
        let mut out = self.health.to_map();
        // Replacing a key keeps its place, so the order is the JS spread's.
        out.insert("report".into(), json!(self.report));
        out.insert("gate".into(), self.gate.clone().unwrap_or(Value::Null));
        out.insert("hardware".into(), self.hardware.clone().map_or(Value::Null, Value::String));
        self.link.add_to(&mut out);
        Value::Object(out)
    }
}

/// The report behind Send device report: what happened with the device, plus the full check so a
/// fault on the sender's end shows up. Fills in the device request form. `request` is what the
/// window sends (`id`, `product`, `manufacturer`, `driverId`, `lastError`, `failedReads`,
/// `scans`, `frames`, `actual`, `notSent`); `live` the device's collections if it is connected.
pub fn device_report(deps: &Deps, request: &Value, live: Option<&[LiveChannel]>) -> DeviceReport {
    let health = run_checks(deps);
    let facts = device_facts(request, live);
    let scan = sanitize(&scan_lines(request, &facts).join("\n"), &deps.home);
    let (vendor, product) = split_hardware(&facts.hardware);
    let product = product.filter(|p| !p.is_empty());
    let actual_text = if truthy(request.get("actual")) { string_of(request.get("actual")) } else { String::new() };
    let actual = slice_utf16(trim(&actual_text), 40).to_string();
    let mut lines = vec![
        format!("Device: {}", facts.product),
        format!("Maker: {}", if facts.manufacturer.is_empty() { "Unknown" } else { &facts.manufacturer }),
        format!("Hardware: {}", facts.hardware),
        format!("Connection: {}", facts.connection),
        format!("Driver: {}", facts.driver),
    ];
    if !actual.is_empty() {
        lines.push(format!("Real battery level: {actual}"));
    }
    lines.push(scan.clone());
    lines.push(String::new());
    lines.push(health.report.clone());
    let report = sanitize(&lines.join("\n"), &deps.home);
    let gate = report_gate(deps, &health.checks, &vendor, product.as_deref(), truthy(request.get("notSent")), &facts.product);
    let mut fields = vec![
        ("title".to_string(), format!("[Device] {}", facts.product)),
        ("device".into(), device_field(&facts)),
        ("connection".into(), facts.connection.clone()),
        ("ids".into(), ids_field(&vendor, product.as_deref(), &facts.hardware)),
    ];
    if !actual.is_empty() {
        fields.push(("actual".into(), actual));
    }
    fields.push(("version".into(), deps.version.clone()));
    fields.push(("notes".into(), health.report.split('\n').filter(|l| BRIEF_LINES.is_match(l)).collect::<Vec<_>>().join("\n")));
    fields.push(("scan".into(), scan));
    let link = issue_link("device-support.yml", fields, URL_LIMIT);
    DeviceReport { health, report, gate, hardware: product.map(|p| format!("{vendor}:{p}")), link }
}

/// The result of [`works_report`].
#[derive(Debug, Clone, PartialEq)]
pub struct WorksReport {
    pub hardware: Option<String>,
    pub link: Link,
}

impl WorksReport {
    /// `{ hardware, url, complete, form }`.
    pub fn to_value(&self) -> Value {
        let mut out = Map::new();
        out.insert("hardware".into(), self.hardware.clone().map_or(Value::Null, Value::String));
        self.link.add_to(&mut out);
        Value::Object(out)
    }
}

/// "It works": a device set up with the scan reads right. The profile says exactly where its
/// battery is, so it can be built in for everyone, and the device goes on the Works with list.
/// Nothing here is checked first: the person is only confirming what they see. `request` is the
/// saved card with `capacity` (its last level, or null).
pub fn works_report(version: &str, request: &Value, live: Option<&[LiveChannel]>, home: &str) -> WorksReport {
    let facts = device_facts(request, live);
    let (vendor, product) = split_hardware(&facts.hardware);
    let product = product.filter(|p| !p.is_empty());
    let profile = request.get("profile").filter(|p| truthy(Some(p)));
    let how = match profile {
        Some(p) => {
            let usage = p.get("usage").filter(|u| !u.is_null()).cloned().unwrap_or(json!(0));
            format!(
                "{} report {} on {}:{}, byte {} of {}, {}-{} is 0-100%",
                string_of(p.get("reportKind")),
                string_of(p.get("reportId")),
                hex4(p.get("usagePage")),
                hex4(Some(&usage)),
                string_of(p.get("byteOffset")),
                string_of(p.get("readLength")),
                string_of(p.get("scaleMin")),
                string_of(p.get("scaleMax")),
            )
        }
        None => format!("driver {}", facts.driver),
    };
    let level = match request.get("capacity") {
        Some(Value::Number(n)) => format!("{}%", super::js::num_str(n.as_f64().unwrap_or(f64::NAN))),
        _ => "unknown".into(),
    };
    let fields = vec![
        ("title".to_string(), format!("[Works] {}", facts.product)),
        ("device".into(), device_field(&facts)),
        ("connection".into(), facts.connection.clone()),
        ("ids".into(), ids_field(&vendor, product.as_deref(), &facts.hardware)),
        ("how".into(), sanitize(&format!("{how}\nBattery Hub shows: {level}"), home)),
        ("version".into(), version.into()),
    ];
    WorksReport { hardware: product.map(|p| format!("{vendor}:{p}")), link: issue_link("works.yml", fields, URL_LIMIT) }
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
