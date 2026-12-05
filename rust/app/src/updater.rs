//! Updates, as main.js does them with electron-updater, on tauri-plugin-updater: a look shortly
//! after the start and then every 6 hours, the download in the background, and the page told
//! through the same "update-event" messages ({status: checking | available | downloading |
//! downloaded | not-available | error}). "Restart and install" runs the installer with its progress
//! bar and starts the app again; quitting with an update downloaded installs it on the way out
//! (electron-updater's autoInstallOnAppQuit), without starting the app again.
//!
//! Only an installed copy looks (package-manifest.json beside the .exe, as Electron's isPackaged);
//! a copy run from the build folder answers "dev", as an unpackaged Electron app does.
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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, Url};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::applog;
use hub_core::support::http::{self, Request};

const FIRST_CHECK: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const RELEASES: &str = "https://api.github.com/repos/battery-hub/battery-hub/releases?per_page=30";
pub const TEST_URL_VAR: &str = "BATTERY_HUB_UPDATE_URL";
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub struct Updates {
    checking: AtomicBool,
    /// A downloaded (and signature-checked) update, ready to install.
    ready: Mutex<Option<(Update, Vec<u8>)>>,
}

/// An installed copy: the installer wrote package-manifest.json beside the .exe.
pub fn installed() -> bool {
    crate::support::install_folder().1
}

fn send(app: &AppHandle, payload: Value) {
    let _ = app.emit("update-event", payload);
}

/// Looks shortly after the start and then every 6 hours, until an update is downloaded.
pub fn schedule(app: &AppHandle) {
    if !installed() {
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new().name("updates".into()).spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        loop {
            if app.state::<Updates>().ready.lock().unwrap().is_none() {
                tauri::async_runtime::block_on(check(&app));
            }
            std::thread::sleep(CHECK_EVERY);
        }
    });
}

/// app:check-updates. The answer comes through "update-event", as with electron-updater.
pub fn check_now(app: &AppHandle) -> Value {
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

async fn check(app: &AppHandle) {
    let state = app.state::<Updates>();
    if state.checking.swap(true, Ordering::SeqCst) {
        return; // one at a time; the one running tells the page
    }
    send(app, json!({ "status": "checking" }));
    match find_and_download(app).await {
        Ok(Some(version)) => {
            applog::info(&format!("updater: {version} downloaded"));
            send(app, json!({ "status": "downloaded", "version": version }));
        }
        Ok(None) => send(app, json!({ "status": "not-available", "version": VERSION })),
        Err(e) => {
            applog::info(&format!("updater: {e}"));
            send(app, json!({ "status": "error", "message": e }));
        }
    }
    state.checking.store(false, Ordering::SeqCst);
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
        return Err(format!("GitHub answered {}", response.status));
    }
    Ok(match newest_manifest(&response.json()?) {
        Some((_, url)) => Source::Url(Url::parse(&url).map_err(|e| e.to_string())?),
        None => Source::Nothing,
    })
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
        .installer_arg("--show")
        .on_before_exit(move || crate::shutdown(&handle))
        .build()
        .map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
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
