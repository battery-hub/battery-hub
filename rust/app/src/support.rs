//! The support commands behind Settings > Help and the device cards: main.js `supportDeps`, the
//! `support:*` handlers and `scheduleReplyChecks`, on hub_core::support.
//!
//! What main.js's supportDeps were, here:
//! - root / packaged: the Rust app is one .exe. Its folder is the install; it counts as installed
//!   ("packaged") when package-manifest.json sits beside the .exe (the installer writes it with
//!   hub_core::support::write_manifest), and that folder is then tested file by file. Without one
//!   the check says "Running from source", as an unpackaged Electron app does.
//! - enumerate: the live HID device list, through the poller thread (as devices_list_live).
//! - windowsSelfTest: SystemBatteries::self_test (the Rust app's own Windows battery scan).
//! - logFile / userData: battery-hub.log and the app data folder.
//! - fetcher: WinHTTP (hub_core::support::http), with the headers and time limits of the JS.
//!
//! Everything here blocks (the network, the poller, the Windows scan), so the commands run it on
//! a blocking thread.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hub_core::card::Card;
use hub_core::notifier::{now_ms, Alert};
use hub_core::support::diagnostics::{self, Deps, LiveChannel, System};
use hub_core::support::http;
use hub_core::support::js;
use hub_core::support::package::MANIFEST;
use hub_core::support::relay::{self, Relay};
use hub_core::system::SystemBatteries;
use serde_json::{json, Map, Value};
use tauri::{AppHandle, Manager};

use crate::Shared;

/// main.js scheduleReplyChecks: the first look a little after the start, then a few times a day.
const REPLY_FIRST_CHECK: Duration = Duration::from_secs(2 * 60);
const REPLY_CHECK_EVERY: Duration = Duration::from_secs(3 * 60 * 60);

/// The install folder (the .exe's) and whether it is an installed copy with a file list.
pub(crate) fn install_folder() -> (PathBuf, bool) {
    let root = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)).unwrap_or_default();
    let packaged = root.join(MANIFEST).is_file();
    (root, packaged)
}

/// The report's runtime line: what Electron's version was in the Electron app.
fn runtime() -> String {
    match tauri::webview_version() {
        Ok(v) => format!("Rust app, WebView2 {v}"),
        Err(_) => "Rust app".into(),
    }
}

/// hid-client.js `enumerate`'s timeout, from when the HID thread starts on the list.
const ENUMERATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
/// How long a support request waits for the HID thread to finish what it is doing (a poll of every
/// card, with asleep devices taking seconds each, or a calibration scan) before giving up on it.
const READER_BUSY_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

/// The device count, or the error hid-client.js gives: "enumerate timed out" when the HID thread
/// took longer than [`ENUMERATE_TIMEOUT`], else the reader is gone.
fn enumerate_result(answer: Result<usize, std::sync::mpsc::RecvTimeoutError>) -> Result<usize, String> {
    match answer {
        Ok(n) => Ok(n),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err("enumerate timed out".into()),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err("the device reader stopped".into()),
    }
}

/// Run `job` with main.js `supportDeps()`.
fn with_deps<T>(app: &AppHandle, job: impl FnOnce(&Deps) -> T) -> T {
    let (root, packaged) = install_folder();
    let data = crate::data_dir(app);
    let shared = app.state::<Shared>();
    let (devices, reported) = {
        let store = shared.store.lock().unwrap();
        (store.devices().iter().map(Card::to_value).collect(), store.setting("reportedDevices"))
    };
    // A fresh list (as Add device asks for): the cached one would leave the reader untested. Given
    // up on 20 s after the HID thread starts on it, with "enumerate timed out", as hid-client.js
    // `call('enumerate', .., 20000)` does, so a USB list Windows is slow to give shows as that
    // (issue #355) instead of a hang.
    let enumerate = || enumerate_result(crate::with_hid_within(app, true, READER_BUSY_LIMIT, ENUMERATE_TIMEOUT, |_hid, live| live.len()));
    let self_test = || SystemBatteries::global().self_test();
    let fetcher = http::fetch;
    let deps = Deps {
        root,
        packaged,
        version: env!("CARGO_PKG_VERSION").into(),
        user_data: data.clone(),
        log_file: data.join("battery-hub.log"),
        fetcher: &fetcher,
        enumerate: &enumerate,
        windows_self_test: &self_test,
        devices,
        reported,
        system: System::this_pc(&runtime()),
        home: diagnostics::home_dir(),
        now: now_ms() as f64,
    };
    job(&deps)
}

/// The collections of a connected device (main.js `live.find((d) => d.id === id)`); not connected
/// when the device list doesn't come in time (main.js `hidClient.enumerate().catch(() => [])`).
fn live_channels(app: &AppHandle, id: &str) -> Option<Vec<LiveChannel>> {
    let id = id.to_string();
    let find = move |_hid: &mut hub_core::Hid, live: &[hub_core::LogicalDevice]| live.iter().find(|d| d.id == id).map(LiveChannel::of);
    crate::with_hid_within(app, false, READER_BUSY_LIMIT, ENUMERATE_TIMEOUT, find).ok().flatten()
}

/// support:run: the whole check.
pub fn run(app: &AppHandle) -> Value {
    with_deps(app, |deps| diagnostics::run_checks(deps).to_value())
}

/// support:device-report: the check plus what happened with one device, for its request form.
pub fn device_report(app: &AppHandle, request: &Value) -> Result<Value, String> {
    if !request.is_object() {
        return Err("Nothing to report".into());
    }
    let live = live_channels(app, &js::string_of(request.get("id")));
    Ok(with_deps(app, |deps| diagnostics::device_report(deps, request, live.as_deref()).to_value()))
}

/// support:works-report: opens the filled-in form, and remembers the device so the card doesn't
/// come back.
pub fn works_report(app: &AppHandle, id: &str) -> Result<Value, String> {
    let shared = app.state::<Shared>();
    let card = shared.store.lock().unwrap().get(id).ok_or("This device is no longer saved")?;
    let live = live_channels(app, id);
    let mut request = card.to_value();
    request["capacity"] = card.last_reading.map_or(Value::Null, |r| json!(r.capacity));
    let result = diagnostics::works_report(env!("CARGO_PKG_VERSION"), &request, live.as_deref(), &diagnostics::home_dir());
    let mut store = shared.store.lock().unwrap();
    let mut confirmed = store.setting("confirmedDevices").as_object().cloned().unwrap_or_default();
    confirmed.insert(id.to_string(), json!(now_ms()));
    let mut patch = Map::new();
    patch.insert("confirmedDevices".into(), Value::Object(confirmed));
    store.set_settings(&patch);
    Ok(result.to_value())
}

// ---- reports sent without a GitHub account (relay.rs) ----

pub fn relay_available() -> bool {
    relay::available()
}

/// Run `job` with the relay (relay.js `create(store)`).
fn with_relay<T>(app: &AppHandle, job: impl FnOnce(&Relay) -> T) -> T {
    let store = app.state::<Shared>().store.clone();
    let fetcher = http::fetch;
    job(&Relay::new(&store, &fetcher))
}

/// support:send-direct.
pub fn send_direct(app: &AppHandle, form: &Value, hardware: &Value) -> Result<Value, String> {
    if !form.is_object() || !js::truthy(form.get("fields")) {
        return Err("Nothing to send".into());
    }
    with_relay(app, |relay| relay.send(form, hardware.as_str()))
}

/// support:my-reports.
pub fn my_reports(app: &AppHandle) -> Value {
    Value::Array(with_relay(app, |relay| relay.list()))
}

/// support:reply: `relay.reply(Number(number), String(text || ''))`.
pub fn reply(app: &AppHandle, number: &Value, text: &Value) -> Result<Value, String> {
    let text = if js::truthy(Some(text)) { js::string_of(Some(text)) } else { String::new() };
    with_relay(app, |relay| relay.reply(js::number_of(Some(number)), &text)).map(|()| Value::Null)
}

/// main.js scheduleReplyChecks: a reply to a report sent from here shows a notification, checked
/// 2 minutes after the start and then every 3 hours. Nothing runs while there is no relay.
///
/// In the Electron app a click on the notification opened the window on Your reports. Tauri's
/// notifications on Windows don't tell the app about a click, so here it only tells; the reports
/// are in Settings > Help > Your reports.
pub fn schedule_reply_checks(app: &AppHandle) {
    if !relay::available() {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("reply-checks".into()).spawn(move || {
        let start = Instant::now();
        let mut first = Some(start + REPLY_FIRST_CHECK);
        let mut every = start + REPLY_CHECK_EVERY;
        loop {
            let due = first.map_or(every, |f| f.min(every));
            while Instant::now() < due {
                if app.state::<Shared>().quitting.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(5).min(due.saturating_duration_since(Instant::now())));
            }
            if first == Some(due) {
                first = None;
            } else {
                every += REPLY_CHECK_EVERY;
            }
            check_replies(&app);
        }
    });
    if let Err(e) = spawned {
        crate::applog::info(&format!("relay: reply check failed: {e}"));
    }
}

fn check_replies(app: &AppHandle) {
    with_relay(app, |relay| {
        relay.check_replies(|report| {
            if !app.state::<Shared>().setting_bool("notifyEnabled") {
                return;
            }
            let body = format!("#{} {}", js::string_of(report.get("number")), js::string_of(report.get("title")));
            crate::post(app, &Alert { title: "New reply to your report".into(), body, icon: "app" });
        })
    });
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::RecvTimeoutError;

    use super::*;

    // upgrade-electron e3a9270 (#355): a device list that took too long reaches Run check as
    // "enumerate timed out", which it shows as Windows being slow, not as "reinstall".
    #[test]
    fn a_slow_device_list_reaches_run_check_as_timed_out() {
        assert_eq!(enumerate_result(Ok(7)), Ok(7));
        assert_eq!(enumerate_result(Err(RecvTimeoutError::Timeout)), Err("enumerate timed out".to_string()));
        assert_eq!(enumerate_result(Err(RecvTimeoutError::Disconnected)), Err("the device reader stopped".to_string()));
        let slow = diagnostics::check_device_reader(&|| enumerate_result(Err(RecvTimeoutError::Timeout)));
        assert_eq!(slow.detail, "Windows took too long to list your USB devices.");
        let gone = diagnostics::check_device_reader(&|| enumerate_result(Err(RecvTimeoutError::Disconnected)));
        assert_eq!(gone.detail, "The part that talks to your devices didn't start.");
        assert_eq!(ENUMERATE_TIMEOUT, std::time::Duration::from_millis(20_000));
        assert!(READER_BUSY_LIMIT > ENUMERATE_TIMEOUT);
    }
}
