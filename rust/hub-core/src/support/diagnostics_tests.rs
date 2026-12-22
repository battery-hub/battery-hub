//! test/diagnostics.test.js (upgrade-electron 8edc981), with the same vectors, plus the app-side
//! part of test/relay.test.js and a check that the texts the window shows are the ones the
//! translation table (src/renderer/i18n-strings.js) knows.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::*;
use crate::support::http::Response;
use crate::support::package::tests::{temp_package, TempDir};
use crate::support::package::write_manifest;

const HOME: &str = r"C:\Users\tester";

fn now() -> f64 {
    crate::notifier::now_ms() as f64
}

fn ok_json(url: &str, body: Value) -> Res<Response> {
    Ok(Response { status: 200, url: url.into(), body: body.to_string().into_bytes() })
}

/// Everything a check needs, owned (diagnostics.test.js healthyDeps).
struct Env {
    root: TempDir,
    packaged: bool,
    store: bool,
    version: String,
    user_data: Option<PathBuf>,
    log_file: Option<PathBuf>,
    fetcher: Box<Fetcher<'static>>,
    enumerate: Box<dyn Fn() -> Res<usize>>,
    self_test: Box<dyn Fn() -> Res<usize>>,
    devices: Vec<Value>,
    reported: Value,
}

impl Env {
    /// A package with its manifest for 1.3.1, GitHub saying 1.3.1 is the latest, two HID devices,
    /// one Windows battery, and a saved VXE mouse the user named plus a hidden device.
    fn healthy() -> Env {
        let root = temp_package();
        write_manifest(root.path(), "1.3.1").unwrap();
        Env {
            root,
            packaged: true,
            store: false,
            version: "1.3.1".into(),
            user_data: None,
            log_file: None,
            fetcher: Box::new(|r: &Request| ok_json(r.url, json!({ "tag_name": "v1.3.1" }))),
            enumerate: Box::new(|| -> Res<usize> { Ok(2) }),
            self_test: Box::new(|| -> Res<usize> { Ok(1) }),
            devices: vec![
                json!({ "id": "13652:62858:serial", "product": "VXE", "customName": "Alex desk mouse", "driverId": "kysona", "lastReadingAt": now() }),
                json!({ "id": "1:2:x", "product": "Hidden one", "hidden": true }),
            ],
            reported: json!({}),
        }
    }

    fn deps(&self) -> Deps<'_> {
        Deps {
            root: self.root.path().to_path_buf(),
            packaged: self.packaged,
            store: self.store,
            version: self.version.clone(),
            user_data: self.user_data.clone().unwrap_or_else(|| self.root.path().to_path_buf()),
            log_file: self.log_file.clone().unwrap_or_else(|| self.root.path().join("no-such.log")),
            fetcher: &*self.fetcher,
            enumerate: &*self.enumerate,
            windows_self_test: &*self.self_test,
            devices: self.devices.clone(),
            reported: self.reported.clone(),
            system: System { windows: "10.0.26300".into(), arch: "x64".into(), runtime: "Electron 33".into() },
            home: HOME.into(),
            now: now(),
        }
    }

    fn quarantine_main_js(&self) {
        fs::write(self.root.path().join("src").join("main.js"), "quarantined").unwrap();
    }
}

fn run(env: &Env) -> Health {
    run_checks(&env.deps())
}

/// `new URL(url).searchParams`: the query's values, decoded.
fn params(url: &str) -> Vec<(String, String)> {
    let query = url.split_once('?').map_or("", |(_, q)| q);
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let decode = |s: &str| super::super::js::decode_uri_component(&s.replace('+', " ")).unwrap();
            (decode(k), decode(v))
        })
        .collect()
}

fn param(url: &str, name: &str) -> Option<String> {
    params(url).into_iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn decoded(url: &str) -> String {
    super::super::js::decode_uri_component(url).unwrap()
}

fn statuses(h: &Health) -> Vec<&'static str> {
    h.checks.iter().map(|c| c.status).collect()
}

// ---- install files ----

#[test]
fn a_damaged_install_puts_the_fault_on_the_pc_and_says_how_to_fix_it() {
    let root = temp_package();
    write_manifest(root.path(), "1.0.0").unwrap();
    fs::write(root.path().join("src").join("main.js"), "two").unwrap();
    let result = check_package(root.path(), true);
    assert_eq!(result.status, "fail");
    assert_eq!(result.side, Some("pc"));
    assert!(result.fix.unwrap().contains("Reinstall"));
}

#[test]
fn a_copy_with_no_file_list_fails_and_running_from_source_is_not_tested() {
    let root = temp_package();
    assert_eq!(check_package(root.path(), true).status, "fail");
    assert_eq!(check_package(root.path(), false).status, "ok");
}

// ---- verdict, versions, devices ----

#[test]
fn the_verdict_says_where_the_problem_is() {
    let c = |status, side| Check { status, side, ..Default::default() };
    let ok = c("ok", None);
    assert_eq!(verdict_of(&[ok.clone()]).tone, "good");
    assert_eq!(verdict_of(&[ok.clone(), c("fail", Some("pc"))]).side, Some("pc"));
    assert_eq!(verdict_of(&[ok.clone(), c("warn", Some("device"))]).side, Some("app"));
    assert_eq!(verdict_of(&[c("fail", Some("pc")), c("warn", Some("device"))]).side, Some("pc"));
    assert_eq!(verdict_of(&[ok, c("warn", Some("pc"))]).title, "Mostly fine");
}

#[test]
fn versions_compare_as_numbers() {
    assert!(is_newer("1.3.10", "1.3.2"));
    assert!(!is_newer("v1.3.1", "1.3.1"));
    assert!(!is_newer("1.2.0", "1.3.1"));
    // Not a number counts as 0, as `Number(x) || 0` does.
    assert!(!is_newer("1.3.x", "1.3.0"));
    assert!(is_newer("2", "1.9.9"));
}

fn mouse(extra: Value) -> Value {
    let mut base = json!({ "id": "1:2:x", "product": "Mouse", "lastReadingAt": now() });
    base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    base
}

#[test]
fn a_sleeping_device_is_not_treated_as_a_problem_but_a_real_error_is() {
    assert_eq!(check_device(&mouse(json!({ "online": false })), now()).status, "ok");
    assert_eq!(check_device(&mouse(json!({ "lastError": "device is off" })), now()).status, "ok");
    assert_eq!(check_device(&mouse(json!({ "lastError": "waiting for device to report" })), now()).status, "ok");
    let failing = check_device(&mouse(json!({ "lastError": "cannot open device" })), now());
    assert_eq!(failing.status, "warn");
    assert_eq!(failing.side, Some("device"));
    assert_eq!(check_device(&json!({ "id": "1:2:x", "product": "Mouse" }), now()).status, "warn");
}

#[test]
fn every_message_a_device_can_leave_is_judged_correctly() {
    let status = |e: &str| check_device(&mouse(json!({ "lastError": e })), now()).status;
    for asleep in ["not connected", "headset is off", "keyboard is off", "waiting for headset update"] {
        assert_eq!(status(asleep), "ok", "{asleep}");
    }
    assert_eq!(status("Bluetooth reading is off in Settings"), "ok");
    for bad in ["could not read device", "no command channel", "unsupported device", "device did not accept the request"] {
        assert_eq!(status(bad), "warn", "{bad}");
    }
}

#[test]
fn a_mouse_that_has_worked_before_and_stops_answering_is_asleep_one_that_never_worked_is_not() {
    let last_error = "timeout waiting for battery response";
    let t = now();
    let read = check_device(&json!({ "id": "1:2:x", "lastError": last_error, "lastReadingAt": t - 3.0 * 3_600_000.0 }), t);
    assert_eq!(read.detail, "Didn't answer, so it may be asleep. Last read 3 h ago.");
    assert_eq!(check_device(&json!({ "id": "1:2:x", "lastError": last_error }), t).status, "warn");
}

#[test]
fn how_long_ago_reads_naturally() {
    let t = now();
    let detail = |ago_ms: f64| check_device(&json!({ "id": "1:2:x", "lastReadingAt": t - ago_ms }), t).detail;
    assert_eq!(detail(10_000.0), "Last read just now.");
    assert_eq!(detail(5.0 * 60_000.0), "Last read 5 min ago.");
    assert_eq!(detail(47.0 * 3_600_000.0), "Last read 47 h ago.");
    assert_eq!(detail(4.0 * 86_400_000.0), "Last read 4 days ago.");
}

#[test]
fn a_missing_python_install_is_put_on_the_pc_not_on_the_app() {
    let result = check_device(&json!({ "id": "1:2:x", "product": "Headset", "lastError": "needs Python + hid module" }), now());
    assert_eq!(result.side, Some("pc"));
    let fail_pc = Check { status: "fail", side: Some("pc"), ..Default::default() };
    assert_eq!(verdict_of(&[fail_pc, result]).side, Some("pc"));
}

/// diagnostics.test.js "Python is only tested for devices that need it": the Rust app reads the
/// MCHOSE headset itself, so there is no Python check at all, even with one saved.
#[test]
fn there_is_no_python_check_even_for_an_mchose_headset() {
    let mut env = Env::healthy();
    env.devices.push(json!({ "id": "14391:24586:", "product": "MCHOSE V9", "driverId": "mchose", "lastReadingAt": now() }));
    let result = run(&env);
    assert!(result.checks.iter().all(|c| c.id != "python"));
    assert_eq!(
        result.checks.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["package", "version", "storage", "hid", "windows", "errors", "device:13652:62858:serial", "device:14391:24586:"]
    );
    assert!(!result.report.contains("Python"));
}

// ---- log ----

#[test]
fn only_recent_errors_are_picked_out_of_the_log() {
    let now = 1_793_620_800_000.0; // Date.parse('2026-11-02T12:00:00Z')
    let log = [
        "[2026-11-02T10:00:00.000Z] INFO app ready",
        "[2026-11-02T11:00:00.000Z] ERROR something",
        "[2026-10-01T11:00:00.000Z] FATAL old",
    ]
    .join("\n");
    assert_eq!(read_log_text(&log, now), ["[2026-11-02T11:00:00.000Z] ERROR something"]);
    assert_eq!(read_log(&PathBuf::from("no/such/file.log"), now), Vec::<String>::new());
    // Windows line ends, and a FATAL from the Rust app's panic hook.
    let crlf = "[2026-11-02T11:00:00.000Z] FATAL panic: boom\r\n[2026-11-02T11:00:01.000Z] INFO ok\r\n";
    assert_eq!(read_log_text(crlf, now), ["[2026-11-02T11:00:00.000Z] FATAL panic: boom"]);
}

#[test]
fn the_whole_app_being_ended_at_once_is_not_counted_as_crashes() {
    // Every helper process "crashed" with exit code -1 in the same instant: the app was ended from
    // outside (Task Manager, Stop-Process, Windows shutting down). Reproduced on Windows 11 by
    // ending the app's processes; the log got exactly these lines each time.
    let ended: Vec<String> = [
        r#"[2026-11-24T17:55:31.044Z] ERROR child-process-gone: {"type":"Utility","reason":"crashed","exitCode":-1,"serviceName":"network.mojom.NetworkService","name":"Network Service"}"#,
        r#"[2026-11-24T17:55:31.046Z] ERROR child-process-gone: {"type":"Utility","reason":"crashed","exitCode":-1,"serviceName":"node.mojom.NodeService","name":"Node Utility Process"}"#,
        r#"[2026-11-24T17:55:31.049Z] ERROR child-process-gone: {"type":"GPU","reason":"crashed","exitCode":-1,"serviceName":"GPU"}"#,
    ]
    .map(String::from)
    .to_vec();
    let window: Vec<String> = [
        r#"[2026-11-24T18:10:53.800Z] ERROR child-process-gone: {"type":"Utility","reason":"crashed","exitCode":-1,"serviceName":"node.mojom.NodeService","name":"Node Utility Process"}"#,
        r#"[2026-11-24T18:10:53.803Z] FATAL render-process-gone: {"reason":"crashed","exitCode":-1}"#,
    ]
    .map(String::from)
    .to_vec();
    let gpu = r#"[2026-11-24T19:00:00.000Z] ERROR child-process-gone: {"type":"GPU","reason":"crashed","exitCode":-1073741819,"serviceName":"GPU"}"#.to_string();
    let other = "[2026-11-24T19:00:00.500Z] ERROR notifier failed: boom".to_string();

    let both: Vec<String> = ended.iter().chain(&window).cloned().collect();
    assert_eq!(split_forced_closes(&both), Split { crashes: vec![], forced_closes: 2 });
    // A real crash still counts, even right next to another error.
    assert_eq!(split_forced_closes(&[gpu.clone(), other.clone()]), Split { crashes: vec![gpu.clone(), other.clone()], forced_closes: 0 });
    // A lone helper exiting with -1 isn't the whole app being ended.
    assert_eq!(split_forced_closes(&[ended[2].clone()]), Split { crashes: vec![ended[2].clone()], forced_closes: 0 });
    // A real error inside the burst keeps the whole burst counted.
    let mixed = vec![ended[0].clone(), other.replace("19:00:00.500", "17:55:31.045")];
    assert_eq!(split_forced_closes(&mixed), Split { crashes: mixed.clone(), forced_closes: 0 });

    // The check: 11 lines from 5 forced closes are not a warning, and say what happened.
    let many: Vec<String> = ended.iter().chain(&window).cloned().chain(ended.iter().map(|l| l.replace("17:55", "14:45"))).collect();
    let result = check_crashes(&many);
    assert_eq!(result.status, "ok");
    assert!(result.detail.starts_with("None in the last week. The app was ended from outside 3 times"), "{}", result.detail);
    // Real crashes still warn.
    assert_eq!(check_crashes(&[gpu.clone(), gpu.replace("19:00", "20:00"), gpu.replace("19:00", "21:00")]).status, "warn");
}

// ---- what goes in a report ----

#[test]
fn nothing_personal_survives_sanitizing() {
    let home = r"C:\Users\alexuser";
    let text = sanitize(r"at C:\Users\alexuser\AppData\x c:\users\ALEXUSER\y serial d228599c0140 and 14:3a:9a:e2:ea:5c path \\?\HID#VID_054C&x", home);
    assert!(!text.to_lowercase().contains("alexuser"), "{text}");
    assert!(!text.contains("d228599c0140"));
    assert!(!text.contains("14:3a"));
    assert!(!text.contains("HID#VID"));
    assert!(text.contains(r"~\AppData"), "{text}");
    assert!(!sanitize("file:///C:/Users/alex/app/main.js", home).to_lowercase().contains("alex"));
}

#[test]
fn sanitizing_keeps_what_is_not_personal() {
    // A 16-digit fingerprint and hex longer than 12 digits have no word boundary after 12.
    let kept = "Package fingerprint: 5edd944934dd1738 and ff00:0001 report 5, seen 3x: 130a010004053e10";
    assert_eq!(sanitize(kept, HOME), kept);
    // JS \b is ASCII: a 12-digit run next to a letter outside ASCII still has a boundary.
    assert_eq!(sanitize("é0123456789abé", HOME), "é<address>é");
    assert_eq!(sanitize("x0123456789ab", HOME), "x0123456789ab");
}

fn facts(version: &str, runtime: &str) -> Facts {
    Facts { version: version.into(), packaged: true, store: false, system: System { windows: "10.0".into(), arch: "x64".into(), runtime: runtime.into() } }
}

#[test]
fn the_report_leaves_out_what_the_user_named_a_device_and_its_serial() {
    let device = check_device(
        &json!({ "id": "1133:45122:d228599c0140", "product": "MX Master 4", "customName": "Alex's mouse", "driverId": "hidpp", "lastReadingAt": now() }),
        now(),
    );
    assert_eq!(device.title, "Alex's mouse"); // shown on screen only
    let report = format_report(&[device], "Everything looks fine", &facts("1.3.1", "Electron 33"), &[], HOME);
    assert!(report.contains("MX Master 4 (046d:b042, hidpp, 1 connection)"), "{report}");
    assert!(!report.contains("Alex"));
    assert!(!report.contains("d228599c0140"));
    assert!(report.starts_with("Verdict: Everything looks fine\n\nBattery Hub 1.3.1\nWindows 10.0 x64, Electron 33\n\nChecks:"), "{report}");
}

#[test]
fn a_bluetooth_name_from_windows_stays_out_of_the_report() {
    let device = check_device(&json!({ "id": "bt:BTHENUM\\DEV_D228599C0140", "product": "Alex's AirPods", "driverId": "system", "lastReadingAt": now() }), now());
    let report = format_report(&[device], "x", &facts("1", "Electron 33"), &[], HOME);
    assert!(report.contains("Bluetooth device (bt, system"), "{report}");
    assert!(!report.contains("AirPods"));
}

#[test]
fn a_short_report_fits_the_link_whole() {
    let link = request_url("Verdict: fine", URL_LIMIT);
    assert!(link.complete);
    assert!(link.url.contains("template=support-request.yml"));
    assert!(decoded(&link.url).ends_with("Verdict: fine"));
}

#[test]
fn a_long_report_is_cut_to_what_windows_can_open_and_says_so() {
    let long = (0..2000).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let link = request_url(&long, URL_LIMIT);
    assert!(!link.complete);
    assert!(link.url.len() <= 2081);
    assert!(decoded(&link.url).contains("line 0\n"));
    assert!(decoded(&link.url).contains("Paste the full report here"));
    // As many lines as fit, and not one more (the JS loop drops one line at a time).
    assert!(link.url.len() <= URL_LIMIT);
    let kept = param(&link.url, "report").unwrap().lines().count() - 1;
    let one_more = (0..=kept).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
    let longer = format!("https://github.com/{REPO}/issues/new?template=support-request.yml&title=Support%20request&report={}", encode_uri_component(&format!("{one_more}\n{CUT_SHORT}")));
    assert!(longer.len() > URL_LIMIT);
}

/// The same link, character for character, as upgrade-electron's diagnostics.js makes (its
/// SHA-256 from node), with non-ASCII text and lines of different lengths.
#[test]
fn a_cut_link_is_exactly_the_one_the_js_makes() {
    let long = (0..2000).map(|i| format!("line {i} é {}", "~".repeat(i % 7))).collect::<Vec<_>>().join("\n");
    let link = request_url(&long, URL_LIMIT);
    assert_eq!((link.url.len(), link.complete), (1981, false));
    assert_eq!(super::super::sha256::sha256_hex(link.url.as_bytes()), "b81745d500c73c50fec4094f7a66600f37dd4d267266f580c804257d034fb314");
}

/// node: diagnostics.js sanitize on the same text.
#[test]
fn sanitizing_matches_the_js() {
    let text = r"at C:\Users\Alex.Name\x C:/users/bob/y \?\HID#1 ab:cd:ef:01:23:45 0123456789AB _0123456789ab é0123456789abé";
    assert_eq!(sanitize(text, r"C:\Users\Alex.Name"), r"at ~\x ~/y \?\HID#1 <address> <address> _0123456789ab é<address>é");
}

#[test]
fn a_last_field_that_cannot_fit_at_all_is_cut_to_the_note() {
    let link = issue_link("x.yml", vec![("a".into(), "y".repeat(3000)), ("b".into(), "z".repeat(10))], URL_LIMIT);
    assert!(!link.complete);
    assert_eq!(param(&link.url, "b").unwrap(), format!("\n{CUT_SHORT}"));
}

/// relay.test.js "the app sends the same form it would open on GitHub".
#[test]
fn the_app_sends_the_same_form_it_would_open_on_github() {
    let form = request_url("Checks:\n- OK Version", URL_LIMIT).form.to_value();
    assert_eq!(form["template"], "support-request.yml");
    assert_eq!(form["fields"]["report"], "Checks:\n- OK Version");
    assert_eq!(form["fields"]["title"], "Support request");
}

// ---- the whole check ----

#[test]
fn the_whole_check_on_a_healthy_pc_says_everything_is_fine() {
    let env = Env::healthy();
    let result = run(&env);
    assert_eq!(result.verdict.tone, "good");
    assert_eq!(statuses(&result), ["ok"; 7]);
    assert!(result.link.complete);
    assert!(result.report.contains("VXE (3554:f58a, kysona, 1 connection)"), "{}", result.report);
    assert!(!result.report.contains("Hidden one") && !result.report.contains("Alex"));
    // What the window gets: the JSON main.js returned.
    let v = result.to_value();
    assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["checks", "verdict", "report", "url", "complete", "form"]);
    assert_eq!(v["checks"][0], json!({ "id": "package", "title": "Install files", "status": "ok", "detail": "All 2 files match what was shipped.", "side": null, "fix": null }));
    assert_eq!(v["verdict"]["side"], Value::Null);
    assert_eq!(v["form"]["template"], "support-request.yml");
    assert!(result.report.contains("\nPackage fingerprint: "));
}

#[test]
fn the_whole_check_still_reports_when_parts_of_the_pc_are_broken() {
    let mut env = Env::healthy();
    env.quarantine_main_js();
    env.fetcher = Box::new(|_: &Request| -> Res<Response> { Err("offline".into()) });
    env.enumerate = Box::new(|| -> Res<usize> { Err("hid worker exited".into()) });
    env.self_test = Box::new(|| -> Res<usize> { Err("blocked by policy".into()) });
    let result = run(&env);
    assert_eq!(result.verdict.side, Some("pc"));
    let r = &result.report;
    let after = |a: &str, b: &str| r.find(a).is_some_and(|i| r[i..].contains(b));
    assert!(after("FAIL Install files: 1 of 2 files", "src/main.js"), "{r}");
    assert!(after("FAIL Device reader", "hid worker exited"), "{r}");
    assert!(after("WARN Windows Bluetooth access", "blocked by policy"), "{r}");
    assert!(r.contains("WARN Version: You have 1.3.1. Couldn't reach GitHub to compare."));
    for c in result.to_value()["checks"].as_array().unwrap() {
        assert!(c.get("device").is_none() && c.get("files").is_none() && c.get("error").is_none() && c.get("fingerprint").is_none());
    }
}

#[test]
fn only_the_first_line_of_a_long_error_goes_in_the_report() {
    let mut env = Env::healthy();
    env.enumerate = Box::new(|| -> Res<usize> { Err("Failed to find binding for HID\nTried paths:\n - D:\\My Stuff\\battery-hub\\HID.node".into()) });
    let result = run(&env);
    assert!(result.report.contains("Failed to find binding for HID"));
    assert!(!result.report.contains("Tried paths") && !result.report.contains("My Stuff"));
}

#[test]
fn counts_read_properly() {
    let mut env = Env::healthy();
    env.enumerate = Box::new(|| -> Res<usize> { Ok(1) });
    env.self_test = Box::new(|| -> Res<usize> { Ok(1) });
    let report = run(&env).report;
    assert!(report.contains("found 1 device in"), "{report}");
    assert!(report.contains("battery reading for 1 device."));
}

#[test]
fn settings_that_cannot_be_saved_are_a_fault_on_the_pc() {
    let mut env = Env::healthy();
    env.user_data = Some(env.root.path().join("no").join("such").join("folder"));
    let result = run(&env);
    let storage = result.checks.iter().find(|c| c.id == "storage").unwrap();
    assert_eq!((storage.status, storage.side), ("fail", Some("pc")));
    assert_eq!(result.verdict.tone, "bad");
    // The probe file is gone after a good check.
    let env = Env::healthy();
    run(&env);
    assert!(fs::read_dir(env.root.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".write-test-")));
}

#[test]
fn recent_errors_in_the_log_show_in_the_report() {
    let mut env = Env::healthy();
    let log = env.root.path().join("app.log");
    let when = |h: i64| {
        let t = crate::notifier::now_ms() - h * 3_600_000;
        // An ISO time an hour apart each, written the way applog writes it.
        let secs = t / 1000;
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", rem / 3600, rem % 3600 / 60, rem % 60)
    };
    let lines: Vec<String> = (1..=11).map(|h| format!("[{}] ERROR something broke {h} at C:\\Users\\tester\\x", when(h))).collect();
    fs::write(&log, lines.join("\n")).unwrap();
    env.log_file = Some(log);
    let result = run(&env);
    let errors = result.checks.iter().find(|c| c.id == "errors").unwrap();
    assert_eq!((errors.status, errors.detail.as_str(), errors.side), ("warn", "11 in the last week.", Some("app")));
    assert_eq!(result.verdict.title, "Your install and PC look fine");
    assert!(result.report.contains("Recent errors (last 8 of 11):"), "{}", result.report);
    assert!(result.report.contains("ERROR something broke 11 at ~\\x"));
    assert!(!result.report.contains("tester"));
}

#[test]
fn an_old_version_is_called_out() {
    let mut env = Env::healthy();
    env.fetcher = Box::new(|r: &Request| ok_json(r.url, json!({ "tag_name": "v9.0.0" })));
    let result = run(&env);
    let version = result.checks.iter().find(|c| c.id == "version").unwrap();
    assert_eq!(version.status, "fail");
    assert_eq!(version.detail, "You have 1.3.1. The latest is 9.0.0.");
    assert_eq!(result.verdict.side, Some("pc"));
}

/// msix.test.js: a Store copy behind GitHub is told to update from the Store, as a warning.
#[test]
fn the_stores_copy_is_updated_from_the_store() {
    let mut env = Env::healthy();
    env.store = true;
    let result = run(&env);
    assert!(result.report.contains("Battery Hub 1.3.1 (Microsoft Store)\n"));
    assert_eq!(result.checks.iter().find(|c| c.id == "version").unwrap().status, "ok");
    env.fetcher = Box::new(|r: &Request| ok_json(r.url, json!({ "tag_name": "v1.3.2" })));
    let result = run(&env);
    let version = result.checks.iter().find(|c| c.id == "version").unwrap();
    assert_eq!(version.status, "warn");
    assert_eq!(version.fix.as_deref(), Some("Updates come from the Microsoft Store. Open it and check for updates."));
}

#[test]
fn running_from_source_says_so_in_the_report() {
    let mut env = Env::healthy();
    env.packaged = false;
    let result = run(&env);
    assert!(result.report.contains("Battery Hub 1.3.1 (from source)\n"));
    assert!(!result.report.contains("Package fingerprint"));
    assert_eq!(result.checks[0].detail, "Running from source, so there is nothing to test.");
}

#[test]
fn only_failures_that_say_something_is_wrong_count_against_a_device() {
    use crate::diagnostics::is_expected_failure;
    assert!(is_expected_failure("mouse is off", false));
    assert!(is_expected_failure("Bluetooth reading is off in Settings", false));
    assert!(is_expected_failure("timeout waiting for battery response", true));
    assert!(!is_expected_failure("timeout waiting for battery response", false));
    assert!(!is_expected_failure("no command channel", true));
    // a sleeping VXE-type mouse is not a failed read
    assert!(is_expected_failure("mouse is asleep", true));
    assert!(is_expected_failure("mouse is asleep", false));
}

// ---- device reports ----

fn vendor_channel() -> LiveChannel {
    LiveChannel { path: r"\\?\hid#vid_3554&pid_f58a&mi_02#7&secret".into(), usage_page: Some(0xff00), usage: Some(1) }
}

fn chan(page: u16, usage: Option<u16>, path: &str) -> LiveChannel {
    LiveChannel { path: path.into(), usage_page: Some(page), usage }
}

fn input_frame(bytes: &[u8], count: u32) -> Value {
    json!({ "usagePage": 0xff00, "usage": 1, "reportKind": "input", "reportId": bytes[0], "bytes": bytes, "count": count })
}

struct Reported {
    result: DeviceReport,
}

impl Reported {
    fn form(&self, name: &str) -> String {
        param(&self.result.link.url, name).unwrap_or_default()
    }

    fn everything(&self) -> String {
        format!("{}{}", self.result.report, decoded(&self.result.link.url))
    }
}

/// diagnostics.test.js reportFor: a device report on the VXE mouse with `request` added.
fn report_for(request: Value, live: Option<Vec<LiveChannel>>, change: impl FnOnce(&mut Env)) -> Reported {
    let mut env = Env::healthy();
    change(&mut env);
    let mut req = json!({ "id": "13652:62858:secretserial", "product": "VXE Mouse", "manufacturer": "VXE" });
    req.as_object_mut().unwrap().extend(request.as_object().unwrap().clone());
    let result = device_report(&env.deps(), &req, live.as_deref());
    Reported { result }
}

#[test]
fn a_device_report_fills_in_every_required_field_of_the_request_form() {
    let r = report_for(
        json!({
            "scans": [{ "captured": 0, "error": null }, { "captured": 2, "error": null }, { "captured": 0, "error": "device not connected" }],
            "frames": [input_frame(&[5, 100, 0], 3)],
        }),
        Some(vec![vendor_channel(), vendor_channel(), chan(1, Some(2), "x")]),
        |_| {},
    );
    assert!(r.result.link.complete);
    assert_eq!(r.form("template"), "device-support.yml");
    assert_eq!(r.form("title"), "[Device] VXE Mouse");
    assert_eq!(r.form("device"), "VXE VXE Mouse");
    assert_eq!(r.form("connection"), "USB");
    assert_eq!(r.form("ids"), "VID_3554 / PID_F58A");
    assert_eq!(r.form("version"), "1.3.1");
    let scan = r.form("scan");
    let has_line = |l: &str| scan.lines().any(|x| x == l);
    assert!(has_line("Channels: ff00:0001, 0001:0002"), "{scan}");
    assert!(has_line("Scan 1: nothing captured"));
    assert!(has_line("Scan 2: 2 messages"));
    assert!(has_line("Scan 3: failed (device not connected)"));
    assert!(has_line("ff00:0001 report 5, seen 3x: 056400"));
    assert!(r.form("notes").lines().any(|l| l == "Verdict: Everything looks fine"));
    // The JSON main.js returned, in its order.
    let v = r.result.to_value();
    assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["checks", "verdict", "report", "url", "complete", "form", "gate", "hardware"]);
    assert_eq!(v["hardware"], "3554:F58A");
    assert_eq!(v["gate"], Value::Null);
    assert_eq!(v["form"]["template"], "device-support.yml");
    assert_eq!(v["url"], json!(r.result.link.url));
}

#[test]
fn a_device_report_never_holds_the_serial_or_the_device_path() {
    let r = report_for(json!({ "frames": [] }), Some(vec![vendor_channel()]), |_| {});
    assert!(!r.everything().contains("secret"));
}

#[test]
fn what_a_keyboard_sends_never_goes_in_a_report() {
    let typed = [1, 0, 0, 0x13, 0x04, 0x16, 0x16, 0x1a];
    let r = report_for(json!({ "frames": [input_frame(&typed, 1)] }), Some(vec![vendor_channel(), chan(1, Some(6), "x")]), |_| {});
    assert!(!r.everything().contains("1304161a") && !r.everything().contains("13 04 16"));
    assert!(r.form("scan").contains("Input messages: 1 left out because this device has a keyboard"));
}

#[test]
fn a_keyboards_own_status_messages_are_kept_so_its_battery_can_be_found() {
    let status = json!({ "usagePage": 0xff02, "usage": 2, "reportKind": "input", "reportId": 0x13, "bytes": [0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 0x3e, 0x10], "count": 4 });
    let once = json!({ "usagePage": 0xff02, "usage": 2, "reportKind": "input", "reportId": 0x13, "bytes": [0x13, 0, 0, 0x04], "count": 2 });
    let mut typed = input_frame(&[1, 0, 0, 0x13, 0x04], 1);
    typed["usagePage"] = json!(1);
    typed["usage"] = json!(6);
    let r = report_for(json!({ "frames": [status, once, typed] }), Some(vec![vendor_channel(), chan(1, Some(6), "x")]), |_| {});
    let scan = r.form("scan");
    assert!(scan.lines().any(|l| l == "ff02:0002 report 19, seen 4x: 130a010004053e10"), "{scan}");
    assert!(scan.contains("Input messages: 2 left out"));
    assert!(!scan.contains("13000004") && !scan.contains("0100001304"));
}

#[test]
fn a_feature_report_is_sent_with_anything_like_an_address_masked() {
    let address = [0x09, 0x5c, 0xea, 0xe2, 0x9a, 0x3a, 0x14];
    let feature = json!({ "usagePage": 0xff00, "usage": 1, "reportKind": "feature", "reportId": 9, "bytes": address, "count": 2 });
    let r = report_for(json!({ "frames": [feature, feature] }), Some(vec![vendor_channel()]), |_| {});
    let all = r.everything().to_lowercase();
    assert!(!all.contains("5cea") && !all.contains("143a"));
    assert!(r.form("scan").lines().any(|l| l == "ff00:0001 feature report 9, seen 2x: xxxxxxxxxxxx14"), "{}", r.form("scan"));
    let level = json!({ "usagePage": 0xff00, "usage": 1, "reportKind": "feature", "reportId": 9, "bytes": [0x05, 0x01, 0x00, 0x3e, 0x00, 0x00, 0x00], "count": 2 });
    let r = report_for(json!({ "frames": [level] }), Some(vec![vendor_channel()]), |_| {});
    assert!(r.form("scan").lines().any(|l| l.ends_with(": 0501003e000000")));
}

#[test]
fn a_bluetooth_device_is_called_bluetooth_on_either_kind_of_link() {
    let classic = chan(1, Some(5), "x{00001124-0000-1000-8000-00805f9b34fb}y");
    let low = chan(1, Some(2), "x{00001812-0000-1000-8000-00805f9b34fb}y");
    assert_eq!(report_for(json!({}), Some(vec![classic]), |_| {}).form("connection"), "Bluetooth");
    assert_eq!(report_for(json!({}), Some(vec![low]), |_| {}).form("connection"), "Bluetooth");
    let windows = report_for(json!({ "id": "bt:BTHENUM\\DEV_D228599C0140", "product": "Alex's AirPods", "manufacturer": "" }), None, |_| {});
    assert_eq!(windows.form("connection"), "Bluetooth");
    assert_eq!(windows.form("device"), "Bluetooth device");
    assert_eq!(windows.form("ids"), "bt");
    assert_eq!(windows.result.hardware, None);
}

#[test]
fn a_device_that_has_gone_can_still_be_reported() {
    let r = report_for(json!({ "driverId": "razer", "lastError": "no command channel", "failedReads": 4 }), None, |_| {});
    assert_eq!(r.form("connection"), "Unknown");
    let scan = r.form("scan");
    assert!(scan.lines().any(|l| l == "Failed reads in a row: 4"));
    assert!(scan.lines().any(|l| l == "Last error: no command channel"));
    assert!(r.result.report.contains("Driver: razer"));
}

#[test]
fn a_long_scan_is_cut_to_fit_the_link_and_the_full_report_keeps_the_rest() {
    let frames: Vec<Value> = (0..40u32)
        .map(|i| {
            let bytes: Vec<u8> = (0..64u32).map(|b| ((b + i) % 256) as u8).collect();
            input_frame(&bytes, 40 - i)
        })
        .collect();
    let scans: Vec<Value> = (0..40).map(|_| json!({ "captured": 0, "error": "device not connected" })).collect();
    let r = report_for(json!({ "scans": scans, "frames": frames }), Some(vec![vendor_channel()]), |_| {});
    assert!(!r.result.link.complete);
    assert!(r.result.link.url.len() <= 2081);
    assert_eq!(r.form("ids"), "VID_3554 / PID_F58A");
    assert!(r.form("scan").contains("Paste the full report here"));
    assert_eq!(r.result.report.matches(", seen ").count(), 12);
    // A 64-byte frame shows up to its last non-zero byte (509dcb6): this one, whole.
    let first = r.result.report.lines().find(|l| l.contains(", seen 40x: ")).unwrap();
    let shown = mask_ids(&(0..64).map(f64::from).collect::<Vec<_>>()).join("");
    assert_eq!(first, format!("ff00:0001 report 0, seen 40x: {shown}"));
    assert!(shown.starts_with("00xxxxxxxxxxxx"), "{shown}");
}

#[test]
fn a_fault_on_the_senders_end_shows_up_in_the_device_report() {
    let r = report_for(json!({}), None, |env| env.quarantine_main_js());
    assert_eq!(r.result.health.verdict.tone, "bad");
    assert!(r.form("notes").contains("FAIL Install files: 1 of 2 files"));
    assert!(r.result.report.contains("src/main.js"));
}

#[test]
fn a_collection_windows_gives_no_usage_for_shows_as_dashes_not_nan() {
    let r = report_for(json!({ "frames": [] }), Some(vec![chan(0xf100, None, "v"), chan(0x0c, Some(1), "c")]), |_| {});
    let scan = r.form("scan");
    assert!(scan.contains("Channels: f100:----, 000c:0001"), "{scan}");
    assert!(!scan.contains("NaN"));
    // A frame from the Rust calibration scan leaves usagePage/usage out when they are 0.
    let frame = json!({ "reportKind": "input", "reportId": 0, "bytes": [0, 50], "count": 3 });
    let r = report_for(json!({ "frames": [frame] }), Some(vec![vendor_channel()]), |_| {});
    assert!(r.form("scan").lines().any(|l| l == "----:---- report 0, seen 3x: 0032"), "{}", r.form("scan"));
}

#[test]
fn a_keyboard_receivers_broadcast_on_an_odd_standard_page_is_kept_its_typing_is_not() {
    let broadcast = json!({ "usagePage": 0x0a, "usage": 0, "reportKind": "input", "reportId": 3, "bytes": [0x03, 0xe5, 0x40, 0x01, 0x4d], "count": 12 });
    let typed = json!({ "usagePage": 0x01, "usage": 6, "reportKind": "input", "reportId": 1, "bytes": [1, 0, 0, 0x13, 0x04], "count": 5 });
    let r = report_for(json!({ "frames": [broadcast, typed] }), Some(vec![vendor_channel(), chan(1, Some(6), "x")]), |_| {});
    let scan = r.form("scan");
    assert!(scan.lines().any(|l| l == "000a:0000 report 3, seen 12x: 03e540014d"), "{scan}");
    assert!(!scan.contains("0100001304"));
}

#[test]
fn ids_are_masked_in_runs_of_six_varied_bytes_only() {
    let hex = |b: &[f64]| mask_ids(b).join("");
    assert_eq!(hex(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), "xxxxxxxxxxxx");
    assert_eq!(hex(&[1.0, 1.0, 1.0, 2.0, 2.0, 2.0]), "010101020202"); // too few distinct
    assert_eq!(hex(&[1.0, 2.0, 0.0, 4.0, 5.0, 6.0]), "010200040506"); // a zero breaks it
    assert_eq!(hex(&[0xff as f64, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]), "ffxxxxxxxxxxxx");
}

// ---- the gate before GitHub opens ----

/// A fetcher that answers the release check and the issue search separately.
fn gate_fetcher(latest: &'static str, items: Value) -> Box<Fetcher<'static>> {
    Box::new(move |r: &Request| {
        if r.url.contains("/search/issues") {
            ok_json(r.url, json!({ "items": items }))
        } else {
            ok_json(r.url, json!({ "tag_name": format!("v{latest}") }))
        }
    })
}

fn gate_for(change: impl FnOnce(&mut Env), request: Value) -> DeviceReport {
    let mut env = Env::healthy();
    change(&mut env);
    let mut req = json!({ "id": "13652:62858:serial", "product": "VXE Mouse", "scans": [] });
    req.as_object_mut().unwrap().extend(request.as_object().unwrap().clone());
    device_report(&env.deps(), &req, None)
}

#[test]
fn an_old_version_is_asked_to_update_before_reporting() {
    let r = gate_for(|e| e.fetcher = gate_fetcher("1.4.0", json!([])), json!({}));
    assert_eq!(r.gate.unwrap()["kind"], "outdated");
}

#[test]
fn hardware_someone_already_reported_points_to_that_report_open_ones_first() {
    let items = json!([
        { "number": 5, "html_url": "https://github.com/x/5", "state": "closed" },
        { "number": 9, "html_url": "https://github.com/x/9", "state": "open" },
    ]);
    let r = gate_for(|e| e.fetcher = gate_fetcher("1.3.1", items), json!({}));
    assert_eq!(r.gate.unwrap(), json!({ "kind": "known", "number": 9, "url": "https://github.com/x/9", "state": "open" }));
    assert_eq!(r.hardware.as_deref(), Some("3554:F58A"));
}

#[test]
fn a_pull_request_is_not_a_report() {
    let items = json!([
        { "number": 7, "html_url": "https://github.com/x/7", "state": "open", "pull_request": {} },
        { "number": 5, "html_url": "https://github.com/x/5", "state": "closed" },
    ]);
    let r = gate_for(|e| e.fetcher = gate_fetcher("1.3.1", items), json!({}));
    assert_eq!(r.gate.unwrap()["number"], 5);
}

#[test]
fn a_device_this_pc_already_reported_is_not_sent_again_unless_the_person_says_it_was_not_sent() {
    let setup = |e: &mut Env| {
        e.fetcher = gate_fetcher("1.3.1", json!([]));
        e.reported = json!({ "3554:F58A": 1_700_000_000_000u64 });
    };
    let gate = gate_for(setup, json!({})).gate.unwrap();
    assert_eq!(gate["kind"], "sent");
    assert_eq!(gate["sentAt"], 1_700_000_000_000u64);
    assert_eq!(gate["url"], "https://github.com/battery-hub/battery-hub/issues?q=%22VID_3554%22%20%22PID_F58A%22");
    assert_eq!(gate_for(setup, json!({ "notSent": true })).gate, None);
}

#[test]
fn a_new_device_with_nothing_blocking_it_goes_through_with_the_real_level_filled_in() {
    let r = gate_for(|e| e.fetcher = gate_fetcher("1.3.1", json!([])), json!({ "actual": " 62% " }));
    assert_eq!(r.gate, None);
    assert_eq!(param(&r.link.url, "actual").as_deref(), Some("62%"));
    assert!(r.report.lines().any(|l| l == "Real battery level: 62%"));
}

#[test]
fn if_github_search_cannot_be_reached_nothing_is_blocked() {
    let fetcher: Box<Fetcher<'static>> = Box::new(|r: &Request| {
        if r.url.contains("/search/issues") {
            Err("offline".into())
        } else {
            ok_json(r.url, json!({ "tag_name": "v1.3.1" }))
        }
    });
    assert_eq!(gate_for(|e| e.fetcher = fetcher, json!({})).gate, None);
    // A refused search (rate limit) is nothing found, too.
    let refused: Box<Fetcher<'static>> = Box::new(|r: &Request| {
        if r.url.contains("/search/issues") {
            Ok(Response { status: 403, url: r.url.into(), body: Vec::new() })
        } else {
            ok_json(r.url, json!({ "tag_name": "v1.3.1" }))
        }
    });
    assert_eq!(gate_for(|e| e.fetcher = refused, json!({})).gate, None);
}

#[test]
fn the_issue_search_asks_github_the_right_question() {
    let asked = Mutex::new(Vec::new());
    let fetcher = |r: &Request| {
        asked.lock().unwrap().push((r.url.to_string(), r.headers.to_vec().iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>(), r.timeout_ms));
        ok_json(r.url, json!({ "items": [] }))
    };
    assert_eq!(find_existing_report(&fetcher, "3554", "F58A", "").unwrap(), None);
    let (url, headers, timeout) = asked.lock().unwrap()[0].clone();
    assert_eq!(
        url,
        "https://api.github.com/search/issues?q=repo%3Abattery-hub%2Fbattery-hub%20is%3Aissue%20in%3Abody%20%22VID_3554%22%20%22PID_F58A%22&per_page=20"
    );
    assert_eq!(headers, ["User-Agent: Battery-Hub", "Accept: application/vnd.github+json"]);
    assert_eq!(timeout, 5000);
}

// test/check-1212.test.js 'a report on a shared id (05ac:024f) only counts as the same hardware when
// the name matches (#497)'
#[test]
fn a_report_on_a_shared_id_only_counts_as_the_same_hardware_when_the_name_matches() {
    let asked = Mutex::new(Vec::new());
    let fetcher = |r: &Request| {
        asked.lock().unwrap().push(r.url.to_string());
        ok_json(r.url, json!({ "items": [] }))
    };
    find_existing_report(&fetcher, "05AC", "024F", "GS3104T-PRO 2.4G").unwrap();
    find_existing_report(&fetcher, "3554", "F517", "Scyrox Turbo 8k dongle").unwrap();
    find_existing_report(&fetcher, "05AC", "024F", " \"\\ ").unwrap();
    let asked = asked.lock().unwrap();
    assert!(asked[0].contains("%22VID_05AC%22%20%22PID_024F%22%20%22GS3104T-PRO%202.4G%22&"), "{}", asked[0]);
    assert!(asked[1].contains("%22PID_F517%22&"), "{}", asked[1]);
    assert!(asked[2].contains("%22PID_024F%22&"), "nothing left of the name: {}", asked[2]);
}

// ---- It works ----

#[test]
fn an_it_works_report_says_where_the_battery_is_with_nothing_private() {
    let profile = json!({ "usagePage": 0xff00, "usage": 1, "reportKind": "input", "reportId": 5, "readLength": 8, "byteOffset": 3, "scaleMin": 0, "scaleMax": 100 });
    let request = json!({ "id": "13652:62858:secret", "product": "VXE R1 Pro", "manufacturer": "VXE", "driverId": "generic", "profile": profile, "capacity": 62 });
    let result = works_report("2.0.5", &request, None, HOME);
    let url = decoded(&result.link.url);
    assert_eq!(result.hardware.as_deref(), Some("3554:F58A"));
    assert!(url.contains("template=works.yml"));
    assert!(url.contains("title=[Works] VXE R1 Pro"));
    assert!(url.contains("input report 5 on ff00:0001, byte 3 of 8, 0-100 is 0-100%"));
    assert!(url.contains("Battery Hub shows: 62%"));
    assert!(!url.contains("secret"));
    let v = result.to_value();
    assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["hardware", "url", "complete", "form"]);
    assert_eq!(v["form"]["fields"]["version"], "2.0.5");
}

#[test]
fn an_it_works_report_from_a_saved_card_reads_its_profile() {
    // The card as the Rust store writes it (a Profile with no usage), and no level yet.
    let card = crate::card::Card::from_value(&json!({
        "id": "13652:62858:", "product": "VXE Mouse", "driverId": "generic",
        "profile": { "usagePage": 65280, "reportKind": "feature", "reportId": 8, "readLength": 17, "byteOffset": 4, "scaleMin": 0, "scaleMax": 255 }
    }))
    .unwrap();
    let mut request = card.to_value();
    request["capacity"] = Value::Null;
    let result = works_report("2.0.5", &request, Some(&[vendor_channel()]), HOME);
    let how = param(&result.link.url, "how").unwrap();
    assert_eq!(how, "feature report 8 on ff00:0000, byte 4 of 17, 0-255 is 0-100%\nBattery Hub shows: unknown");
    assert_eq!(param(&result.link.url, "connection").as_deref(), Some("USB"));
    // Without a profile the driver is named.
    let plain = works_report("2.0.5", &json!({ "id": "1356:3302:", "product": "DualSense", "driverId": "playstation", "capacity": 85 }), None, HOME);
    assert_eq!(param(&plain.link.url, "how").unwrap(), "driver playstation\nBattery Hub shows: 85%");
    assert_eq!(param(&plain.link.url, "ids").unwrap(), "VID_054C / PID_0CE6");
}

// ---- the latest version ----

#[test]
fn the_latest_version_falls_back_to_the_releases_page_when_the_api_refuses() {
    let calls = Mutex::new(Vec::new());
    let fetcher = |r: &Request| {
        calls.lock().unwrap().push((r.url.to_string(), r.method.to_string()));
        if r.url.contains("api.github.com") {
            Ok(Response { status: 403, url: r.url.into(), body: Vec::new() })
        } else {
            Ok(Response { status: 200, url: "https://github.com/battery-hub/battery-hub/releases/tag/v2.0.7".into(), body: Vec::new() })
        }
    };
    assert_eq!(fetch_latest_version(&fetcher).unwrap(), "2.0.7");
    assert_eq!(calls.lock().unwrap()[1].1, "HEAD");
    assert_eq!(calls.lock().unwrap()[1].0, "https://github.com/battery-hub/battery-hub/releases/latest");
    let api = |r: &Request| ok_json(r.url, json!({ "tag_name": "v2.0.8" }));
    assert_eq!(fetch_latest_version(&api).unwrap(), "2.0.8");
    let down = |_: &Request| -> Res<Response> { Err("offline".into()) };
    assert!(fetch_latest_version(&down).unwrap_err().contains("offline"));
    // The page landing somewhere else is no answer: the API's error stands.
    let elsewhere = |r: &Request| Ok(Response { status: if r.url.contains("api.") { 500 } else { 200 }, url: "https://github.com/login".into(), body: Vec::new() });
    assert_eq!(fetch_latest_version(&elsewhere).unwrap_err(), "status 500");
}

// ---- the texts the window shows ----

/// i18n-diagnostics.test.js runs the check in every state and makes sure the window shows no
/// English in Portuguese. The translator is JavaScript, so here: every text the check can show is
/// a key of the translation table (src/renderer/i18n-strings.js), or matches one of the
/// translator's patterns for the check (src/renderer/i18n-core.js, copied below), so it reads
/// exactly as the JS wrote it. The Windows check's failure texts are new in the Rust app (see the
/// module docs), so they aren't in the table yet.
#[test]
fn every_text_the_window_shows_is_one_the_translator_knows() {
    let table = include_str!("../../../../src/renderer/i18n-strings.js");
    let core = include_str!("../../../../src/renderer/i18n-core.js");
    let known = |t: &str| table.contains(&format!("\"{t}\"")) || table.contains(&format!("'{}'", t.replace('\'', "\\'")));
    // i18n-core.js PATTERNS for diagnostics.js, as written there.
    let patterns = [
        r"^All (\d+) files match what was shipped\.$",
        r"^(\d+) of (\d+) files are missing or changed\.$",
        r"^You have (\S+), the latest version\.$",
        r"^You have (\S+)\. The latest is (\S+)\.$",
        r"^You have (\S+)\. Couldn't reach GitHub to compare\.$",
        r"^Working: found (\d+) devices? in (\d+) ms\.$",
        r"^Working: Windows has a battery reading for (\d+) devices?\.$",
        r"^(\d+) in the last week\.$",
        r"^Last read (.+)\.$",
        r"^Didn't answer, so it may be asleep\. Last read (.+)\.$",
        r"^Can't read it: (.+)$",
    ];
    for p in patterns {
        assert!(core.contains(&format!("[/{p}/")), "i18n-core.js no longer has {p}");
    }
    let patterns: Vec<regex::Regex> = patterns.iter().map(|p| regex::Regex::new(p).unwrap()).collect();
    let ended = regex::Regex::new(r"^(.+?) The app was ended from outside (\d+) times? \(Windows shutting down, or ended in Task Manager\), which isn't counted\.$").unwrap();
    assert!(core.contains(&format!("[/{}/", ended.as_str())));
    let translated = |t: &str| known(t) || patterns.iter().any(|p| p.is_match(t)) || ended.captures(t).is_some_and(|m| known(&m[1]));
    let mut texts: Vec<String> = Vec::new();
    let mut add = |h: &Health| {
        texts.push(h.verdict.title.into());
        texts.push(h.verdict.detail.into());
        for c in &h.checks {
            if !c.id.starts_with("device:") {
                texts.push(c.title.clone());
            }
            texts.push(c.detail.clone());
            texts.extend(c.fix.clone());
        }
    };
    add(&run(&Env::healthy()));
    let mut source = Env::healthy();
    source.packaged = false;
    add(&run(&source));
    let mut bad = Env::healthy();
    bad.quarantine_main_js();
    bad.fetcher = Box::new(|r: &Request| ok_json(r.url, json!({ "tag_name": "v9.0.0" })));
    bad.enumerate = Box::new(|| -> Res<usize> { Err("worker exited".into()) });
    bad.self_test = Box::new(|| -> Res<usize> { Err("the Windows scan didn't finish in 20 s".into()) });
    bad.user_data = Some(bad.root.path().join("no").join("such"));
    bad.devices = vec![
        json!({ "id": "1:2:a", "product": "A", "online": false }),
        json!({ "id": "1:2:b", "product": "B", "lastError": "mouse is asleep" }),
        json!({ "id": "1:2:c", "product": "C", "lastError": "needs Python + hid module" }),
        json!({ "id": "1:2:d", "product": "D" }),
        json!({ "id": "1:2:e", "product": "E", "lastError": "boom" }),
    ];
    add(&run(&bad));
    let mut offline = Env::healthy();
    offline.fetcher = Box::new(|_: &Request| -> Res<Response> { Err("offline".into()) });
    add(&run(&offline));
    let mut no_manifest = Env::healthy();
    fs::remove_file(no_manifest.root.path().join(package::MANIFEST)).unwrap();
    no_manifest.devices.clear();
    add(&run(&no_manifest));
    for v in [&Check { status: "warn", side: Some("device"), ..Default::default() }, &Check { status: "warn", side: Some("pc"), ..Default::default() }] {
        let verdict = verdict_of(std::slice::from_ref(v));
        texts.push(verdict.title.into());
        texts.push(verdict.detail.into());
    }
    // Crashes, and the app ended from outside.
    texts.push(check_crashes(&[]).detail);
    let gpu = r#"[2026-11-24T19:00:00.000Z] ERROR child-process-gone: {"type":"GPU","reason":"crashed","exitCode":-1073741819}"#.to_string();
    texts.push(check_crashes(&[gpu.clone(), gpu.replace("19:00", "20:00"), gpu.replace("19:00", "21:00")]).detail);
    let ended_line = r#"[2026-11-24T17:55:31.044Z] ERROR child-process-gone: {"type":"GPU","reason":"crashed","exitCode":-1}"#.to_string();
    texts.push(check_crashes(&[ended_line.clone(), ended_line.replace("31.044", "31.046")]).detail);
    // Devices that answered before and went quiet, read long ago.
    let t = now();
    texts.push(check_device(&json!({ "id": "1:2:x", "lastError": "timeout", "lastReadingAt": t - 5.0 * 86_400_000.0 }), t).detail);
    texts.push(check_device(&json!({ "id": "1:2:x", "lastReadingAt": t }), t).detail);
    // (A device turned off in Settings shows its own message with a full stop, which the
    // translator doesn't know in the Electron app either.)

    let new_in_rust = ["Windows didn't answer, so Bluetooth and Xbox batteries can't be read.", "Restart the PC, then run this check again."];
    texts.sort();
    texts.dedup();
    for t in new_in_rust {
        assert!(texts.iter().any(|x| x == t), "{t} is no longer shown");
        assert!(!translated(t), "{t} is in the table now: drop it from new_in_rust");
    }
    let missing: Vec<&String> = texts.iter().filter(|t| !new_in_rust.contains(&t.as_str()) && !translated(t)).collect();
    assert!(missing.is_empty(), "not known to the translator: {missing:#?}");
    assert!(texts.len() > 30, "{texts:#?}");
}

// ---- this PC ----

/// The real check on this PC, printed: `cargo test -p hub-core support::diagnostics::tests::this_pc
/// -- --ignored --nocapture`. Reads the Rust app's log and saved devices (BATTERY_HUB_DATA, else
/// %APPDATA%\battery-hub-rust; read only), lists the HID devices, runs the Windows check and asks
/// GitHub for the latest release and for earlier reports (read-only GETs). Nothing is sent and
/// nothing is opened. The settings write test goes to a temp folder, not the app's.
#[test]
#[ignore = "reads this PC's devices and log, and asks GitHub"]
fn this_pc() {
    let data = std::env::var("BATTERY_HUB_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("battery-hub-rust"));
    let store_text = fs::read_to_string(data.join("battery-hub.json")).unwrap_or_default();
    let store = crate::store::Store::in_memory(serde_json::from_str(&store_text).unwrap_or(Value::Null));
    let probe_dir = TempDir::new("bh-this-pc");
    let hid = std::cell::RefCell::new(crate::Hid::new().expect("hidapi"));
    let enumerate = || -> Res<usize> { hid.borrow_mut().list().map(|l| l.len()) };
    let self_test = || crate::system::SystemBatteries::global().self_test();
    let fetcher = super::super::http::fetch;
    let exe_dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let deps = Deps {
        packaged: exe_dir.join(package::MANIFEST).is_file(),
        root: exe_dir,
        store: false,
        version: env!("CARGO_PKG_VERSION").into(),
        user_data: probe_dir.path().to_path_buf(),
        log_file: data.join("battery-hub.log"),
        fetcher: &fetcher,
        enumerate: &enumerate,
        windows_self_test: &self_test,
        devices: store.devices().iter().map(|c| c.to_value()).collect(),
        reported: store.setting("reportedDevices"),
        system: System::this_pc("Rust app (test run)"),
        home: home_dir(),
        now: now(),
    };
    println!("data folder: {}", data.display());
    let health = run_checks(&deps);
    println!("==== report ====\n{}\n==== window ====\n{}", health.report, serde_json::to_string_pretty(&health.to_value()["checks"]).unwrap());
    println!("verdict: {:?}\nlink ({} chars, complete {}): {}", health.verdict, health.link.url.len(), health.link.complete, health.link.url);
    for c in &health.checks {
        assert!(c.id != "windows" || c.status == "ok", "the Windows check failed: {c:?}");
        assert!(c.id != "hid" || c.status == "ok", "the device reader failed: {c:?}");
    }
    assert!(!health.report.contains(&home_dir()) || home_dir().is_empty());
    // A device report on the first connected device, with its live collections.
    let live = hid.borrow_mut().list().unwrap();
    if let Some(device) = live.first() {
        let request = json!({ "id": device.id, "product": device.product, "manufacturer": device.manufacturer, "scans": [], "actual": "don't know" });
        let channels = LiveChannel::of(device);
        let report = device_report(&deps, &request, Some(&channels));
        println!("==== device report ({}) ====\n{}\ngate: {:?}\nhardware: {:?}", device.product, report.report, report.gate, report.hardware);
        assert!(!report.report.contains(&device.serial) || device.serial.is_empty());
    }
}

// test/research-1210.test.js 'Run check: a device list that timed out says so, not "reinstall" (#355)'
// (upgrade-electron e3a9270)
#[test]
fn a_device_list_that_timed_out_says_so_not_reinstall() {
    let timed_out = check_device_reader(&|| Err("enumerate timed out".into()));
    let text = format!("{timed_out:?}");
    assert!(text.contains("took too long to list your USB devices"), "{text}");
    assert!(!text.contains("Reinstall"), "{text}");
    assert_eq!((timed_out.status, timed_out.error.as_deref()), ("fail", Some("enumerate timed out")));
    let other = check_device_reader(&|| Err("hid worker exited".into()));
    assert!(format!("{other:?}").contains("Reinstall Battery Hub"));
    assert!(format!("{:?}", check_device_reader(&|| Err("Timeout".into()))).contains("took too long"));
}

// test/check-1212.test.js 'scan lines show a long frame up to its last data byte within 64 (#495)'
#[test]
fn scan_lines_show_a_long_frame_up_to_its_last_data_byte_within_64() {
    let mut bytes = vec![0u8; 64];
    bytes[0] = 0x12;
    bytes[35] = 0x01;
    bytes[36] = 0x1e;
    let line = frame_line(&json!({ "usagePage": 0xfff0, "usage": 0x40, "reportKind": "input", "reportId": 18, "count": 5, "bytes": bytes }));
    assert_eq!(line, format!("fff0:0040 report 18, seen 5x: 12{}011e...", "00".repeat(34)));
    let mut short = vec![0u8; 64];
    short[0] = 0x04;
    let line = frame_line(&json!({ "usagePage": 0xffa0, "usage": 1, "reportKind": "input", "reportId": 4, "count": 1, "bytes": short }));
    assert!(line.ends_with(&format!(": 04{}...", "00".repeat(31))), "{line}");
    // data past 64 bytes is cut at 64; a frame shown whole has no "..."
    let mut long = vec![0u8; 80];
    long[70] = 9;
    let line = frame_line(&json!({ "usagePage": 0xff00, "usage": 1, "reportKind": "feature", "reportId": 0, "count": 1, "bytes": long }));
    assert!(line.ends_with(&format!(": {}...", "00".repeat(64))), "{line}");
    let line = frame_line(&json!({ "usagePage": 0xff00, "usage": 1, "reportKind": "input", "reportId": 1, "count": 1, "bytes": [1, 2, 3] }));
    assert!(line.ends_with(": 010203"), "{line}");
}
