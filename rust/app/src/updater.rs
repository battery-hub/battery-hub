//! Updates, as main.js does them with electron-updater, on tauri-plugin-updater: a look shortly
//! after the start and then every 6 hours (sooner again after a look that failed, see
//! [`next_wait`]), the download in the background, and the page told
//! through the same "update-event" messages ({status: checking | available | downloading |
//! downloaded | not-available | error}). "Restart and install" runs the installer with its progress
//! bar and starts the app again; quitting with an update downloaded installs it on the way out
//! (electron-updater's autoInstallOnAppQuit), without starting the app again.
//!
//! Only an installed copy looks (package-manifest.json beside the .exe, as Electron's isPackaged);
//! a copy run from the build folder answers "dev", as an unpackaged Electron app does. The Microsoft
//! Store's copy never looks: the Store updates it (msix.rs), and the page is told "store".
//!
//! Where it looks:
//! - the final app: the newest release's latest.json (tauri.final.conf.json), the same release
//!   electron-updater reads latest.yml from;
//! - the preview / beta: the newest 3.x release on GitHub that has a latest.json, pre-releases
//!   included, so a beta moves to the next beta and in the end to 3.0.0 itself;
//! - BATTERY_HUB_UPDATE_URL, when set: that address instead (for testing).
//!
//! Every download is checked against the public key in tauri.conf.json before it can run; the
//! private key that signs releases is kept by the maintainer (GitHub secret TAURI_SIGNING_PRIVATE_KEY).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, Url};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::applog;
use hub_core::support::http::{self, Request};

const FIRST_CHECK: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// After a look that failed, the next one comes after this, doubling with each failure in a row
/// (15 min, 30 min, 1 h, 2 h, 4 h) up to [`CHECK_EVERY`].
const RETRY_FIRST: Duration = Duration::from_secs(15 * 60);
/// GitHub lets an address without a token ask its API 60 times an hour, counted over the hour: when
/// it says that is used up (403 or 429), no look (scheduled, the page's own, or the button) asks it
/// again for this long.
const RATE_LIMIT_WAIT: Duration = Duration::from_secs(60 * 60);
/// While another look is running, the scheduled one waits for it in steps of this.
const BUSY_POLL: Duration = Duration::from_secs(5);
const RELEASES: &str = "https://api.github.com/repos/battery-hub/battery-hub/releases?per_page=30";
/// The public feed of the same releases (the last ten), which GitHub doesn't count against the
/// address: used when its API says the hour's requests are used up. Many share one address, and the
/// API then refused most days.
const RELEASES_FEED: &str = "https://github.com/battery-hub/battery-hub/releases.atom";
const DOWNLOADS: &str = "https://github.com/battery-hub/battery-hub/releases/download";
/// A look without an answer after this long has failed (it said "Checking..." for ever).
const CHECK_LIMIT: Duration = Duration::from_secs(30);
/// And a download, on a slow line.
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(30 * 60);
/// A downloaded update is told again after this long, while it waits and no window is open.
const REMIND_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
pub const READY_TITLE: &str = "Update ready";
pub const READY_BODY: &str = "A new version of Battery Hub is downloaded. It is installed when you quit the app, or now.";
pub const INSTALL: &str = "Restart and install";
pub const TEST_URL_VAR: &str = "BATTERY_HUB_UPDATE_URL";
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub struct Updates {
    checking: AtomicBool,
    /// Looks that failed in a row (0 after one that worked).
    failures: AtomicU32,
    /// Until when GitHub said its request limit was used up.
    limited_until: Mutex<Option<Instant>>,
    /// A downloaded (and signature-checked) update, ready to install.
    ready: Mutex<Option<(Update, Vec<u8>)>>,
    /// When a notification last told about it.
    told_at: Mutex<Option<Instant>>,
}

/// An installed copy: the installer wrote package-manifest.json beside the .exe.
pub fn installed() -> bool {
    crate::support::install_folder().1
}

fn send(app: &AppHandle, payload: Value) {
    let _ = app.emit("update-event", payload);
}

/// The wait before the next scheduled look: 6 hours after one that worked; after `failures` failed
/// looks in a row 15 min, doubling up to 6 hours; and never before GitHub's limit is over
/// (`limit_left`). A few extra requests a day at most, well inside GitHub's 60 an hour.
pub fn next_wait(failures: u32, limit_left: Option<Duration>) -> Duration {
    let wait = if failures == 0 { CHECK_EVERY } else { RETRY_FIRST.saturating_mul(1 << (failures - 1).min(16)).min(CHECK_EVERY) };
    limit_left.map_or(wait, |left| wait.max(left))
}

impl Updates {
    /// Notes how a look went: one that worked (an update or none) clears the failures and the
    /// limit; one that failed counts, and GitHub's limit answer holds every look back an hour.
    fn record(&self, outcome: Result<(), &str>, now: Instant) {
        let mut limited = self.limited_until.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match outcome {
            Ok(()) => {
                self.failures.store(0, Ordering::SeqCst);
                *limited = None;
            }
            Err(e) => {
                // under the lock above, so two looks ending at once both count
                self.failures.store(self.failures.load(Ordering::SeqCst).saturating_add(1), Ordering::SeqCst);
                if is_rate_limited(e) {
                    *limited = Some(now + RATE_LIMIT_WAIT);
                }
            }
        }
    }

    /// How long GitHub's limit still holds at `now`, if it does.
    fn limit_left(&self, now: Instant) -> Option<Duration> {
        let limited = self.limited_until.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        limited.and_then(|until| until.checked_duration_since(now)).filter(|left| !left.is_zero())
    }

    /// The wait before the next scheduled look, from how the looks so far went ([`next_wait`]).
    fn scheduled_wait(&self, now: Instant) -> Duration {
        next_wait(self.failures.load(Ordering::SeqCst), self.limit_left(now))
    }
}

/// What a look held back by GitHub's limit tells the page (shown only after the button).
fn held_back(left: Duration) -> String {
    format!("GitHub asked to wait before the next look for updates. Try again in {} min.", left.as_secs().div_ceil(60).max(1))
}

/// GitHub's answer when an address has used up its requests for the hour.
fn is_rate_limited(error: &str) -> bool {
    error == github_error(403) || error == github_error(429)
}

/// The error a GitHub answer other than 2xx gives.
fn github_error(status: u16) -> String {
    format!("GitHub answered {status}")
}

/// Looks shortly after the start and then every 6 hours (sooner after a failed look, [`next_wait`]),
/// until an update is downloaded. A look that finds another one (the page's or the button's)
/// running waits for it and goes by how that one went.
pub fn schedule(app: &AppHandle) {
    if !installed() || crate::msix::is_store() {
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new().name("updates".into()).spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        loop {
            let state = app.state::<Updates>();
            if state.ready.lock().unwrap().is_none() && !tauri::async_runtime::block_on(check(&app)) {
                while state.checking.load(Ordering::SeqCst) {
                    std::thread::sleep(BUSY_POLL);
                }
            }
            remind(&app);
            let wait = state.scheduled_wait(Instant::now());
            if state.failures.load(Ordering::SeqCst) > 0 {
                applog::info(&format!("updater: looking again in {} min", wait.as_secs().div_ceil(60)));
            }
            std::thread::sleep(wait);
        }
    });
}

/// An update is downloaded: the tray menus offer it, and a notification tells those who only use the
/// tray (the window says it itself), again after a day.
fn remind(app: &AppHandle) {
    let state = app.state::<Updates>();
    if state.ready.lock().unwrap().is_none() {
        return;
    }
    let h = app.clone();
    let _ = app.run_on_main_thread(move || h.state::<crate::Shared>().tray.lock().unwrap().set_update_ready(&h));
    let window_open = app.get_webview_window(crate::MAIN).is_some_and(|w| w.is_visible().unwrap_or(false));
    let mut told = state.told_at.lock().unwrap();
    if window_open || told.is_some_and(|at| at.elapsed() < REMIND_EVERY) {
        return;
    }
    *told = Some(Instant::now());
    let h = app.clone();
    let on_click = Box::new(move |action: Option<String>| match action.as_deref() {
        Some("install") => {
            // On the main thread, as from the tray menu: it takes the tray icons away.
            let h2 = h.clone();
            let _ = h.run_on_main_thread(move || install_now(&h2));
        }
        _ => crate::show_window(&h),
    });
    crate::tell(app, READY_TITLE, READY_BODY, "app", &[(INSTALL, "install")], on_click);
}

/// app:check-updates. The answer comes through "update-event", as with electron-updater.
pub fn check_now(app: &AppHandle) -> Value {
    if crate::msix::is_store() {
        return json!({ "status": "store", "version": VERSION });
    }
    if !installed() {
        return json!({ "status": "dev", "version": VERSION });
    }
    let ready = app.state::<Updates>().ready.lock().unwrap().as_ref().map(|(u, _)| u.version.clone());
    let app = app.clone();
    match ready {
        // A window opened after the download: tell it again (its listener is being set up now).
        Some(version) => {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(500));
                send(&app, json!({ "status": "downloaded", "version": version }));
            });
        }
        None => {
            tauri::async_runtime::spawn(async move { check(&app).await });
        }
    }
    json!({ "status": "checking", "version": VERSION })
}

/// One look. False when another look was already running (that one tells the page).
async fn check(app: &AppHandle) -> bool {
    let state = app.state::<Updates>();
    if state.checking.swap(true, Ordering::SeqCst) {
        return false;
    }
    if let Some(left) = state.limit_left(Instant::now()) {
        // GitHub said its limit is used up: nothing is asked until the hour is over.
        send(app, json!({ "status": "error", "message": held_back(left) }));
        state.checking.store(false, Ordering::SeqCst);
        return true;
    }
    send(app, json!({ "status": "checking" }));
    let outcome = find_and_download(app).await;
    state.record(outcome.as_ref().map(|_| ()).map_err(String::as_str), Instant::now());
    match outcome {
        Ok(Some(version)) => {
            applog::info(&format!("updater: {version} downloaded"));
            send(app, json!({ "status": "downloaded", "version": version }));
            remind(app);
        }
        Ok(None) => send(app, json!({ "status": "not-available", "version": VERSION })),
        Err(e) => {
            applog::info(&format!("updater: {e}"));
            send(app, json!({ "status": "error", "message": e }));
        }
    }
    state.checking.store(false, Ordering::SeqCst);
    true
}

enum Source {
    /// tauri.final.conf.json's endpoint.
    Config,
    Url(Url),
    /// No release to update from yet.
    Nothing,
}

fn source() -> Result<Source, String> {
    if let Ok(url) = std::env::var(TEST_URL_VAR) {
        return Url::parse(&url).map(Source::Url).map_err(|e| format!("{TEST_URL_VAR}: {e}"));
    }
    if !crate::identity::get().preview {
        return Ok(Source::Config);
    }
    let headers = [("User-Agent", "Battery-Hub"), ("Accept", "application/vnd.github+json")];
    let response = http::fetch(&Request::get(RELEASES, &headers, 20_000))?;
    if !response.ok() {
        let refused = github_error(response.status);
        if is_rate_limited(&refused) {
            if let Some(url) = from_feed() {
                return Url::parse(&url).map(Source::Url).map_err(|e| e.to_string());
            }
        }
        return Err(refused);
    }
    Ok(match newest_manifest(&response.json()?) {
        Some((_, url)) => Source::Url(Url::parse(&url).map_err(|e| e.to_string())?),
        None => Source::Nothing,
    })
}

/// The latest.json of the newest 3.x release in the public feed that has one.
fn from_feed() -> Option<String> {
    let headers = [("User-Agent", "Battery-Hub")];
    let feed = http::fetch(&Request::get(RELEASES_FEED, &headers, 20_000)).ok().filter(|r| r.ok())?;
    versions_in_feed(&String::from_utf8_lossy(&feed.body)).into_iter().take(3).map(|v| format!("{DOWNLOADS}/v{v}/latest.json")).find(|url| {
        http::fetch(&Request::get(url, &headers, 20_000)).is_ok_and(|r| r.ok() && r.json().is_ok())
    })
}

/// The 3.x (or later) versions in the feed of releases, newest first. Drafts aren't in it.
pub fn versions_in_feed(feed: &str) -> Vec<semver::Version> {
    let mut found: Vec<semver::Version> = feed
        .split("/releases/tag/v")
        .skip(1)
        .filter_map(|rest| semver::Version::parse(rest.split(['"', '<', '&', '\'']).next()?).ok())
        .filter(|v| v.major >= 3)
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.dedup();
    found
}

/// From GitHub's release list: the latest.json of the highest 3.x (or later) version, pre-releases
/// included, drafts not.
pub fn newest_manifest(releases: &Value) -> Option<(semver::Version, String)> {
    releases
        .as_array()?
        .iter()
        .filter(|r| r.get("draft").and_then(Value::as_bool) != Some(true))
        .filter_map(|r| {
            let tag = r.get("tag_name")?.as_str()?;
            let version = semver::Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
            if version.major < 3 {
                return None;
            }
            let url = r.get("assets")?.as_array()?.iter().find(|a| a.get("name").and_then(Value::as_str) == Some("latest.json"))?.get("browser_download_url")?.as_str()?;
            Some((version, url.to_string()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
}

async fn find_and_download(app: &AppHandle) -> Result<Option<String>, String> {
    let source = tauri::async_runtime::spawn_blocking(source).await.map_err(|e| e.to_string())??;
    let mut builder = app.updater_builder();
    match source {
        Source::Config => {}
        Source::Url(url) => builder = builder.endpoints(vec![url]).map_err(|e| e.to_string())?,
        Source::Nothing => return Ok(None),
    }
    let handle = app.clone();
    // After "Restart and install" the app comes back with its window (it goes after the
    // installer's /ARGS, which hands the app's own start arguments back to it); quitting doesn't
    // restart it, so there this is ignored.
    let updater = builder
        .timeout(CHECK_LIMIT)
        .installer_arg("--show")
        .on_before_exit(move || crate::shutdown(&handle))
        .build()
        .map_err(|e| e.to_string())?;
    let Some(mut update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    update.timeout = Some(DOWNLOAD_LIMIT);
    let version = update.version.clone();
    applog::info(&format!("updater: {version} available"));
    send(app, json!({ "status": "available", "version": version }));
    let progress = app.clone();
    let mut got: u64 = 0;
    let mut last: i64 = -1;
    let bytes = update
        .download(
            move |chunk, total| {
                got += chunk as u64;
                if let Some(total) = total.filter(|t| *t > 0) {
                    let percent = (got * 100 / total).min(100) as i64;
                    if percent != last {
                        last = percent;
                        send(&progress, json!({ "status": "downloading", "percent": percent }));
                    }
                }
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    *app.state::<Updates>().ready.lock().unwrap() = Some((update, bytes));
    Ok(Some(version))
}

/// "Restart and install": the installer shows its progress and starts the app again. Doesn't
/// return when it works (the plugin ends the app to let the installer replace it).
pub fn install_now(app: &AppHandle) {
    install(app, true);
}

/// Quitting with an update downloaded: install it on the way out, no restart. Returns false when
/// there is nothing to install (or it couldn't start), so the app quits as usual.
pub fn install_on_quit(app: &AppHandle) -> bool {
    install(app, false)
}

fn install(app: &AppHandle, restart: bool) -> bool {
    let Some((update, bytes)) = app.state::<Updates>().ready.lock().unwrap().clone() else {
        return false;
    };
    applog::info(&format!("updater: installing {}{}", update.version, if restart { "" } else { " on quit" }));
    match update.restart_after_install(restart).install(bytes) {
        Ok(()) => true,
        Err(e) => {
            applog::error(&format!("updater: couldn't install: {e}"));
            // The plugin may already have shut the app down for the installer (no tray icons, no
            // device reading): start it again rather than leave it like that. Quitting quits anyway.
            if restart && app.state::<crate::Shared>().quitting.load(Ordering::SeqCst) {
                app.request_restart();
            }
            send(app, json!({ "status": "error", "message": e.to_string() }));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_look_is_tried_again_sooner_but_politely() {
        let min = |m: u64| Duration::from_secs(m * 60);
        assert_eq!(next_wait(0, None), CHECK_EVERY);
        let waits: Vec<Duration> = (1..=7).map(|n| next_wait(n, None)).collect();
        assert_eq!(waits, [min(15), min(30), min(60), min(120), min(240), min(360), min(360)]);
        assert_eq!(next_wait(u32::MAX, None), CHECK_EVERY, "no overflow");
        // GitHub's hourly limit used up: never before it is over
        assert_eq!(next_wait(1, Some(min(60))), min(60));
        assert_eq!(next_wait(4, Some(min(60))), min(120));
        assert_eq!(next_wait(0, Some(min(60))), CHECK_EVERY);
        assert!(is_rate_limited("GitHub answered 403") && is_rate_limited("GitHub answered 429"));
        assert!(is_rate_limited(&github_error(403)) && is_rate_limited(&github_error(429)));
        assert!(!is_rate_limited("GitHub answered 500") && !is_rate_limited("timed out"));
        // a day of failures: 8 looks (at 0, 15, 45, 105, 225, 465, 825 and 1185 min), far inside
        // GitHub's 60 requests an hour
        let mut spent = Duration::ZERO;
        let mut looks = 0;
        while spent < Duration::from_secs(24 * 3600) {
            looks += 1;
            spent += next_wait(looks, None);
        }
        assert_eq!(looks, 8);
    }

    #[test]
    fn how_the_looks_went_sets_the_next_scheduled_one() {
        let min = |m: u64| Duration::from_secs(m * 60);
        let state = Updates::default();
        let t0 = Instant::now();
        assert_eq!(state.scheduled_wait(t0), CHECK_EVERY);
        state.record(Err("error sending request: operation timed out"), t0);
        state.record(Err("error sending request: operation timed out"), t0);
        assert_eq!((state.scheduled_wait(t0), state.limit_left(t0)), (min(30), None));
        // GitHub's limit, here seen by the page's own look: every look is held back for the hour
        state.record(Err("GitHub answered 403"), t0 + min(5));
        assert_eq!(state.limit_left(t0 + min(5)), Some(min(60)));
        assert_eq!(state.scheduled_wait(t0 + min(5)), min(60), "3 failures: 60 min, and the limit");
        assert_eq!(state.limit_left(t0 + min(50)), Some(min(15)));
        assert_eq!(state.scheduled_wait(t0 + min(50)), min(60), "the backoff is longer than what is left");
        assert_eq!(state.limit_left(t0 + min(65)), None, "over");
        assert_eq!(held_back(min(15)), "GitHub asked to wait before the next look for updates. Try again in 15 min.");
        assert_eq!(held_back(Duration::from_secs(61)), "GitHub asked to wait before the next look for updates. Try again in 2 min.");
        assert_eq!(held_back(Duration::from_millis(10)), "GitHub asked to wait before the next look for updates. Try again in 1 min.");
        // a look that works (an update or none) clears both
        state.record(Ok(()), t0 + min(70));
        assert_eq!((state.scheduled_wait(t0 + min(70)), state.limit_left(t0 + min(70))), (CHECK_EVERY, None));
        state.record(Err("GitHub answered 429"), t0 + min(80));
        state.record(Ok(()), t0 + min(81));
        assert_eq!(state.limit_left(t0 + min(81)), None);
    }

    #[test]
    fn the_newest_3x_release_with_a_manifest_wins() {
        let list = json!([
            { "tag_name": "v3.0.0-beta.2", "draft": true, "assets": [{ "name": "latest.json", "browser_download_url": "https://x/draft" }] },
            { "tag_name": "v3.0.0-beta.1", "prerelease": true, "assets": [{ "name": "latest.json", "browser_download_url": "https://x/b1" }] },
            { "tag_name": "v2.0.13", "assets": [{ "name": "latest.json", "browser_download_url": "https://x/old" }, { "name": "latest.yml" }] },
            { "tag_name": "v3.0.0-beta.10", "prerelease": true, "assets": [{ "name": "latest.json", "browser_download_url": "https://x/b10" }] },
            { "tag_name": "v3.0.0-beta.11", "prerelease": true, "assets": [{ "name": "Battery-Hub-3.0.0-beta.11.exe" }] },
        ]);
        let (version, url) = newest_manifest(&list).unwrap();
        assert_eq!(version.to_string(), "3.0.0-beta.10");
        assert_eq!(url, "https://x/b10");
    }

    #[test]
    fn the_public_feed_names_the_same_releases() {
        let link = |v: &str| format!(r#"<link rel="alternate" type="text/html" href="https://github.com/battery-hub/battery-hub/releases/tag/{v}"/>"#);
        let feed = ["v2.1.2", "v3.0.0-beta.2", "v3.0.0-beta.10", "v2.0.13", "v3.0.0-beta.2", "vnext"].map(link).join("\n");
        let found: Vec<String> = versions_in_feed(&feed).iter().map(|v| v.to_string()).collect();
        assert_eq!(found, ["3.0.0-beta.10", "3.0.0-beta.2"]);
        assert!(versions_in_feed("<html>something else</html>").is_empty());
    }

    #[test]
    fn the_release_itself_beats_its_betas() {
        let list = json!([
            { "tag_name": "v3.0.0-beta.3", "prerelease": true, "assets": [{ "name": "latest.json", "browser_download_url": "https://x/b3" }] },
            { "tag_name": "v3.0.0", "assets": [{ "name": "latest.json", "browser_download_url": "https://x/final" }] },
        ]);
        assert_eq!(newest_manifest(&list).unwrap().1, "https://x/final");
        assert!(newest_manifest(&json!([])).is_none());
        assert!(newest_manifest(&json!({ "message": "rate limited" })).is_none());
    }
}
