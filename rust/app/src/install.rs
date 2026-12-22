//! One-shot runs for the installer (rust/app/installer/hooks.nsh): the app does the job and exits
//! before Tauri starts anything (no window, no tray, no single-instance lock).
//!
//! - `--migrate <new exe>`, before the files go in. In the final app only (the preview installs
//!   beside the Electron app and moves nothing): closes the Electron app and the side-by-side
//!   preview, copies the Electron settings over (when the Rust app has none, or older ones), then
//!   silently uninstalls both; the start-with-Windows entry moves to `<new exe>`; electron-updater's
//!   download folder goes. The Electron settings folder (%APPDATA%\battery-hub) stays as it was:
//!   the way back. The Microsoft Store's copy is never closed or removed.
//! - `--write-manifest`, after the files are in: package-manifest.json beside the .exe, the file
//!   list Settings > Help checks the install against; it also marks an installed copy, the only
//!   kind that looks for updates (updater.rs).
//! - `--uninstall [<installed exe>]`, run by the uninstaller once the files are gone (from a copy):
//!   the installed copy's start-with-Windows entry (when it points there) and its toast registration.
//!
//! Test switches for --migrate: `--dry-run` (says what it would do, does nothing), `--electron-dir
//! <dir>` (that folder instead of looking for the Electron app; repeatable), `--run-key <key>`,
//! `--preview-key <key>` (other registry keys under HKCU), `--data-root <dir>` (in place of
//! %APPDATA%), `--local-root <dir>` (in place of %LOCALAPPDATA%).
//!
//! Everything is written to the app log (%APPDATA%\battery-hub-rust\battery-hub.log) and printed.

use std::path::{Path, PathBuf};

use crate::electron;
use crate::identity::{self, FINAL_RUN_VALUE, PREVIEW_RUN_VALUE};
use crate::winreg;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The preview's uninstall entry: Tauri's NSIS installer names it after the product.
pub const PREVIEW_UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Battery Hub (Rust)";
/// electron-updater's download folder (%LOCALAPPDATA%\battery-hub-updater).
const ELECTRON_UPDATER_CACHE: &str = "battery-hub-updater";
/// --migrate's exit code when it uninstalled an app: their uninstallers took the Start menu and
/// desktop shortcuts named "Battery Hub" with them, so the installer has to make this app's even
/// when it runs as an update (hooks.nsh).
pub const REMOVED_AN_APP: i32 = 10;

/// Runs the task named on the command line, if there is one, and returns its exit code.
pub fn run(args: &[String]) -> Option<i32> {
    let task = args.get(1)?;
    let code = match task.as_str() {
        "--migrate" => {
            start_log();
            migrate(&Options::parse(&args[2..]))
        }
        "--write-manifest" => {
            start_log();
            write_manifest()
        }
        "--uninstall" => {
            start_log();
            uninstall(args.get(2).map(PathBuf::from))
        }
        _ => return None,
    };
    Some(code)
}

fn roaming() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

fn start_log() {
    let dir = roaming().join(crate::DATA_DIR);
    let _ = std::fs::create_dir_all(&dir);
    crate::applog::init(dir.join("battery-hub.log"));
}

fn say(msg: &str) {
    crate::applog::info(&format!("installer: {msg}"));
    println!("{msg}");
}

#[derive(Debug, Default)]
pub struct Options {
    pub new_exe: Option<PathBuf>,
    pub dry_run: bool,
    pub electron_dirs: Vec<PathBuf>,
    pub run_key: Option<String>,
    pub preview_key: Option<String>,
    pub data_root: Option<PathBuf>,
    pub local_root: Option<PathBuf>,
}

impl Options {
    pub fn parse(args: &[String]) -> Options {
        let mut o = Options::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--dry-run" => o.dry_run = true,
                "--electron-dir" => o.electron_dirs.extend(it.next().map(PathBuf::from)),
                "--run-key" => o.run_key = it.next().cloned(),
                "--preview-key" => o.preview_key = it.next().cloned(),
                "--data-root" => o.data_root = it.next().map(PathBuf::from),
                "--local-root" => o.local_root = it.next().map(PathBuf::from),
                other if !other.starts_with("--") && o.new_exe.is_none() => o.new_exe = Some(PathBuf::from(other)),
                _ => {}
            }
        }
        o
    }
}

/// The start-with-Windows command for `exe`, keeping --hidden from the entry it replaces.
pub fn run_command(exe: &Path, old: &[&str]) -> String {
    let hidden = old.iter().any(|c| c.split_whitespace().any(|a| a.trim_matches('"') == "--hidden"));
    format!("\"{}\"{}", exe.display(), if hidden { " --hidden" } else { "" })
}

/// Copies the Electron app's settings file into the Rust app's folder when that has none yet
/// (main.rs data_dir does the same on the first start; done here too so it never depends on the
/// Electron uninstaller keeping them). With `replacing` (an Electron app is being replaced) also
/// when the Electron app's file is the newer one: a beta tried once, long ago, left its copy
/// behind while the Electron app went on being used. The copy it replaces stays beside it, as
/// battery-hub.json.before-<version>. Settings this app itself has used (3.0, then back to 2.x, then
/// updated to 3.0 again) are never replaced: they only get the devices added meanwhile.
fn copy_settings(data_root: &Path, replacing: bool, dry_run: bool) {
    let from = data_root.join(crate::ELECTRON_DIR).join("battery-hub.json");
    let to = data_root.join(crate::DATA_DIR).join("battery-hub.json");
    if !from.is_file() {
        return;
    }
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let newer = to.exists() && replacing && modified(&from) > modified(&to);
    if to.exists() && !newer {
        return;
    }
    let keep = to.with_file_name(format!("battery-hub.json.before-{}", env!("CARGO_PKG_VERSION")));
    if dry_run {
        if newer && hub_core::store::is_owned(&to) {
            say("would keep this app's own settings and add the devices only the Electron app has");
            return;
        }
        say(&format!("would copy {} to {}{}", from.display(), to.display(), if newer { format!(" (newer; the old copy to {})", keep.display()) } else { String::new() }));
        return;
    }
    let _ = std::fs::create_dir_all(to.parent().unwrap());
    if newer && hub_core::store::is_owned(&to) {
        match hub_core::store::add_missing_devices(&from, &to) {
            Ok(n) => say(&format!("kept this app's own settings; {n} devices added from the Electron app's")),
            Err(e) => say(&format!("kept this app's own settings; the Electron app's devices weren't added: {e}")),
        }
        return;
    }
    if newer {
        if let Err(e) = std::fs::copy(&to, &keep) {
            say(&format!("couldn't keep the Rust app's settings ({e}), so they stay as they are"));
            return;
        }
    }
    match hub_core::store::import_file(&from, &to) {
        Ok(()) => say(&format!("copied the Electron app's settings{}", if newer { " (newer than the Rust app's, which are kept beside them)" } else { "" })),
        Err(e) => say(&format!("couldn't copy the Electron app's settings: {e}")),
    }
}

/// The preview (beta) installed beside the Electron app, from its uninstall entry: its folder and
/// uninstaller, or None (not installed, or only an entry whose uninstaller is gone).
fn preview_install(preview_key: &str) -> Option<electron::Install> {
    let (uninstaller, _) = electron::split_command(&winreg::get(preview_key, "UninstallString")?)?;
    if !uninstaller.is_file() {
        return None;
    }
    let dir = uninstaller.parent()?.to_path_buf();
    Some(electron::Install { dir, uninstaller, args: "/S".into(), registered: true })
}

pub fn migrate(o: &Options) -> i32 {
    let me = identity::get();
    if me.preview {
        say(&format!("{}: installs beside the Electron app, nothing to move", me.name));
        return 0;
    }
    let dry = o.dry_run;
    let run_key = o.run_key.as_deref().unwrap_or(RUN_KEY);
    let preview_key = o.preview_key.as_deref().unwrap_or(PREVIEW_UNINSTALL_KEY);
    let data_root = o.data_root.clone().unwrap_or_else(roaming);
    let local_root = o.local_root.clone().unwrap_or_else(local);
    say(&format!("moving to {} {}{}", me.name, env!("CARGO_PKG_VERSION"), if dry { " (dry run)" } else { "" }));

    // 1. The start-with-Windows entries, read before any uninstaller touches them.
    let electron_run = winreg::get(run_key, FINAL_RUN_VALUE);
    let preview_run = winreg::get(run_key, PREVIEW_RUN_VALUE);

    // 2. Everything that runs closes first, so no app writes its settings after they are copied.
    let installs: Vec<electron::Install> = if o.electron_dirs.is_empty() {
        electron::installs(&local_root)
    } else {
        o.electron_dirs.iter().filter(|d| electron::is_electron_dir(d)).map(|d| electron::install_at(d)).collect()
    };
    let preview = preview_install(preview_key);
    if installs.is_empty() {
        say("no Electron app installed");
    }
    for install in &installs {
        let running = electron::running_in(&install.dir);
        say(&format!(
            "Electron app in {}{}: {} running processes{}",
            install.dir.display(),
            if install.registered { "" } else { " (not listed in Windows)" },
            running.len(),
            if dry && !running.is_empty() { ", would close them" } else { "" }
        ));
        if !dry {
            electron::close(&running);
        }
    }
    // A copy started from anywhere else (not installed by its installer) would keep polling.
    if o.electron_dirs.is_empty() {
        // (In a dry run the installs above are still running: not counted again.)
        let (store, stray): (Vec<_>, Vec<_>) = electron::running()
            .into_iter()
            .filter(|p| !installs.iter().any(|i| electron::is_inside(&p.exe, &i.dir)))
            .partition(|p| electron::from_the_store(&p.exe));
        // The Microsoft Store's copy stays as it is, running too: the Store updates it to 3.0.0 itself
        // (msix.rs). While it is still the Electron app and both run, the app offers to close the other
        // one (electron.rs watch).
        if !store.is_empty() {
            say(&format!("the Microsoft Store's Battery Hub is running ({} processes): left alone", store.len()));
        }
        if !stray.is_empty() {
            say(&format!("{} more Electron app processes running{}", stray.len(), if dry { ": would close them" } else { ": closing them" }));
            if !dry {
                electron::close(&stray);
            }
        }
    }
    if let Some(preview) = &preview {
        let running = electron::running_in(&preview.dir);
        say(&format!("Rust preview in {}: {} running processes{}", preview.dir.display(), running.len(), if dry && !running.is_empty() { ", would close them" } else { "" }));
        if !dry {
            electron::close(&running);
        }
    }

    // 3. The settings.
    copy_settings(&data_root, !installs.is_empty(), dry);

    // 4. The Electron app uninstalled.
    let mut removed = false;
    for install in &installs {
        if dry {
            say(&format!("would run a copy of {} {} _?={}", install.uninstaller.display(), install.args, install.dir.display()));
            continue;
        }
        match electron::uninstall(install) {
            Ok(()) => {
                say(&format!("uninstalled the Electron app in {}", install.dir.display()));
                removed = true;
            }
            Err(e) => say(&format!("couldn't uninstall the Electron app in {}: {e}", install.dir.display())),
        }
    }
    // An uninstall entry left behind with no uninstaller and no app (it can't be removed from
    // Windows' list any other way). Never while the app is still there.
    if o.electron_dirs.is_empty() && winreg::key_exists(electron::UNINSTALL_KEY) {
        let listed = winreg::get(electron::UNINSTALL_KEY, "UninstallString").and_then(|c| electron::split_command(&c));
        let gone = listed.is_none_or(|(exe, _)| !exe.is_file() && !exe.parent().is_some_and(electron::is_electron_dir));
        if gone {
            if dry {
                say("would remove the Electron app's leftover entry in the installed apps list");
            } else {
                winreg::delete_key(electron::UNINSTALL_KEY);
                say("removed the Electron app's leftover entry in the installed apps list");
            }
        }
    }

    // 5. The side-by-side preview (beta): this app replaces it too. Its settings folder is this
    // app's, and its uninstaller, run silently, leaves it.
    match &preview {
        Some(preview) if dry => say(&format!("would run a copy of {} /S _?={}", preview.uninstaller.display(), preview.dir.display())),
        Some(preview) => match electron::uninstall(preview) {
            Ok(()) => {
                say("uninstalled the preview");
                removed = true;
                // Its uninstaller removes the entry; make sure, as the folder is gone.
                winreg::delete_key(preview_key);
            }
            Err(e) => say(&format!("couldn't uninstall the preview: {e}")),
        },
        // An entry whose uninstaller is gone can't be removed from Windows' list otherwise.
        None if winreg::key_exists(preview_key) => {
            if dry {
                say("would remove the preview's leftover entry in the installed apps list");
            } else {
                winreg::delete_key(preview_key);
                say("removed the preview's leftover entry in the installed apps list");
            }
        }
        None => {}
    }

    // 6. Start with Windows: this app takes the entry over, as it was set.
    let old: Vec<&str> = [electron_run.as_deref(), preview_run.as_deref()].into_iter().flatten().collect();
    if let (Some(new_exe), false) = (&o.new_exe, old.is_empty()) {
        let command = run_command(new_exe, &old);
        if dry {
            say(&format!("would set start with Windows to {command}"));
        } else {
            match winreg::set(run_key, FINAL_RUN_VALUE, &command) {
                Ok(()) => say(&format!("start with Windows: {command}")),
                Err(e) => say(&format!("couldn't set start with Windows: {e}")),
            }
        }
    }
    if preview_run.is_some() && !dry {
        winreg::delete_value(run_key, PREVIEW_RUN_VALUE);
    }

    // 7. electron-updater's downloads.
    let cache = local_root.join(ELECTRON_UPDATER_CACHE);
    if cache.is_dir() {
        if dry {
            say(&format!("would remove {}", cache.display()));
        } else {
            let _ = std::fs::remove_dir_all(&cache);
        }
    }
    say("done");
    if removed {
        REMOVED_AN_APP
    } else {
        0
    }
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf))
}

fn write_manifest() -> i32 {
    let Some(dir) = exe_dir() else { return 1 };
    match hub_core::support::write_manifest(&dir, env!("CARGO_PKG_VERSION")) {
        Ok(n) => {
            say(&format!("package-manifest.json lists {n} files in {}", dir.display()));
            0
        }
        Err(e) => {
            say(&format!("couldn't write package-manifest.json: {e}"));
            1
        }
    }
}

/// `installed`: the app's own path (the uninstaller runs a copy of it from elsewhere, once the
/// files are gone); this exe when not given.
fn uninstall(installed: Option<PathBuf>) -> i32 {
    let me = identity::get();
    let exe = installed.or_else(|| std::env::current_exe().ok()).unwrap_or_default();
    if let Some(command) = winreg::get(RUN_KEY, me.run_value()) {
        if electron::split_command(&command).is_some_and(|(target, _)| electron::same_path(&target, &exe)) {
            winreg::delete_value(RUN_KEY, me.run_value());
            say("removed start with Windows");
        }
    }
    winreg::delete_key(&format!(r"Software\Classes\AppUserModelId\{}", me.id));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_with_windows_keeps_hidden() {
        let exe = Path::new(r"C:\Users\a\AppData\Local\Battery Hub\Battery Hub.exe");
        assert_eq!(run_command(exe, &[r#""C:\x\Battery Hub.exe" --hidden"#]), r#""C:\Users\a\AppData\Local\Battery Hub\Battery Hub.exe" --hidden"#);
        assert_eq!(run_command(exe, &[r#""C:\x\Battery Hub.exe""#]), r#""C:\Users\a\AppData\Local\Battery Hub\Battery Hub.exe""#);
        assert_eq!(run_command(exe, &[r#""C:\x\Battery Hub.exe""#, r#""C:\y\b.exe" --hidden"#]), r#""C:\Users\a\AppData\Local\Battery Hub\Battery Hub.exe" --hidden"#);
    }

    #[test]
    fn going_back_and_forth_never_loses_this_apps_settings() {
        let root = std::env::temp_dir().join(format!("bh-copy-settings-{}", std::process::id()));
        let (theirs, ours) = (root.join(crate::ELECTRON_DIR).join("battery-hub.json"), root.join(crate::DATA_DIR).join("battery-hub.json"));
        for f in [&theirs, &ours] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        }
        let write = |f: &Path, name: &str, extra: &str| std::fs::write(f, format!(r#"{{"devices":{{"{name}":{{"id":"{name}"}}}},"settings":{{}}{extra}}}"#)).unwrap();
        let has = |name: &str| std::fs::read_to_string(&ours).unwrap().contains(name);
        // Used by this app, then 2.x again: its file is the newer one.
        write(&ours, "1:1:", r#","rustApp":"3.0.0""#);
        std::thread::sleep(std::time::Duration::from_millis(30));
        write(&theirs, "2:2:", "");
        copy_settings(&root, true, false);
        assert!(has("1:1:") && has("2:2:"));
        // A beta's leftover is replaced, and kept beside it.
        write(&ours, "3:3:", "");
        std::thread::sleep(std::time::Duration::from_millis(30));
        write(&theirs, "2:2:", "");
        copy_settings(&root, true, false);
        assert!(!has("3:3:") && has("2:2:"));
        assert!(ours.with_file_name(format!("battery-hub.json.before-{}", env!("CARGO_PKG_VERSION"))).is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn options_read_the_test_switches() {
        let args: Vec<String> = [r"C:\new\Battery Hub.exe", "--dry-run", "--electron-dir", r"C:\fake", "--run-key", r"Software\T\Run"].iter().map(|s| s.to_string()).collect();
        let o = Options::parse(&args);
        assert_eq!(o.new_exe.as_deref(), Some(Path::new(r"C:\new\Battery Hub.exe")));
        assert!(o.dry_run);
        assert_eq!(o.electron_dirs, vec![PathBuf::from(r"C:\fake")]);
        assert_eq!(o.run_key.as_deref(), Some(r"Software\T\Run"));
        assert!(o.preview_key.is_none());
    }
}
