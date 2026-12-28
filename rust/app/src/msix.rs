//! What differs in the Microsoft Store's copy, an MSIX package (upgrade-electron src/main/msix.js).
//! Everywhere else (the installer's copy, one run from the build folder) none of this runs.
//!
//! - The Store updates the app, so updater.rs stays off.
//! - "Start with Windows" is the package's startup task, not the Run key: a packaged app's registry
//!   writes stay inside the package, where Windows never looks (autostart.rs).
//! - Its settings are its own ones, also when the beta's are on the same PC (settings_root).
//! - Notifications go out under the package's own app id, and their pictures are kept in the package's
//!   own folder: Windows shows them from outside the package, where the app's %APPDATA% isn't what the
//!   app sees (toast.rs).
//!
//! Windows says whether a process belongs to a package; nothing is decided by folder names or when the
//! app is built, so the package holds the same .exe as the installer.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// TaskId in the package's AppxManifest.xml, the same as in the Electron app's package: an update keeps
/// what the person chose.
pub const STARTUP_TASK_ID: &str = "BatteryHubStartup";

/// What Windows says about the startup task (StartupTaskState).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Startup {
    Disabled,
    /// Switched off in Task Manager or Settings > Apps > Startup: only the person can turn it on, there.
    DisabledByUser,
    Enabled,
    DisabledByPolicy,
    EnabledByPolicy,
}

impl Startup {
    /// Windows starts the app at sign-in.
    pub fn is_on(self) -> bool {
        matches!(self, Startup::Enabled | Startup::EnabledByPolicy)
    }
}

/// Whether this process runs from a package: the Store's copy.
pub fn is_store() -> bool {
    family_name().is_some()
}

/// The package's family name ("BatteryHub.BatteryHubforWindows_<publisher>"), in a package.
fn family_name() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(imp::family_name).as_deref()
}

/// The package's app id for notifications ("<family name>!BatteryHub"), in a package.
pub fn app_id() -> Option<&'static str> {
    static ID: OnceLock<Option<String>> = OnceLock::new();
    ID.get_or_init(imp::app_id).as_deref()
}

/// The package's own data folder, under the same path inside and outside the package.
pub fn local_state() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(local).join("Packages").join(family_name()?).join("LocalState"))
}

/// Where the settings folders ("battery-hub-rust", the Electron app's "battery-hub") are. In a package
/// `roaming` (%APPDATA%) shows two folders in one: the package's private one, where Windows puts what the
/// Store's copy writes, and the person's real one. Only the names in it decide what the app gets, so
/// the beta's real "battery-hub-rust" would hide that the Store's Electron copy has devices to take over.
/// With settings in the private folder that one is used, by its real path.
pub fn settings_root(roaming: PathBuf, folders: [&str; 2]) -> PathBuf {
    let private = || Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Packages").join(family_name()?).join(r"LocalCache\Roaming"));
    match private() {
        Some(private) if has_settings(&private, folders) => private,
        _ => roaming,
    }
}

fn has_settings(root: &Path, folders: [&str; 2]) -> bool {
    folders.iter().any(|f| root.join(f).join("battery-hub.json").is_file())
}

/// Asks Windows to turn the startup task on or off; `None` only reads it. The state afterwards: asking
/// for "on" doesn't change one the person or a policy switched off.
pub fn startup_task(turn: Option<bool>) -> Result<Startup, String> {
    // On a thread of its own, given up on after a while: these calls wait for another process, and the
    // main thread mustn't wait for them inside its own COM apartment.
    let (tx, rx) = std::sync::mpsc::channel();
    let ask = move || {
        let _ = tx.send(imp::startup_task(turn));
    };
    std::thread::Builder::new().name("startup-task".into()).spawn(ask).map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(3)).map_err(|_| "Windows didn't answer".to_string())?
}

#[cfg(windows)]
mod imp {
    use super::{Startup, STARTUP_TASK_ID};
    use windows::core::{HSTRING, PWSTR};
    use windows::ApplicationModel::{StartupTask, StartupTaskState};
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, WIN32_ERROR};
    use windows::Win32::Storage::Packaging::Appx::{GetCurrentApplicationUserModelId, GetCurrentPackageFamilyName};
    use windows::Win32::System::Com::CoIncrementMTAUsage;

    /// One of the "current package" names: asked for its length, then for itself. Outside a package
    /// Windows answers with an error (APPMODEL_ERROR_NO_PACKAGE) the first time.
    fn name(ask: impl Fn(*mut u32, Option<PWSTR>) -> WIN32_ERROR) -> Option<String> {
        let mut len = 0u32;
        if ask(&mut len, None) != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if ask(&mut len, Some(PWSTR(buf.as_mut_ptr()))) != ERROR_SUCCESS {
            return None;
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end])).filter(|s| !s.is_empty())
    }

    pub fn family_name() -> Option<String> {
        name(|len, buf| unsafe { GetCurrentPackageFamilyName(len, buf) })
    }

    pub fn app_id() -> Option<String> {
        name(|len, buf| unsafe { GetCurrentApplicationUserModelId(len, buf) })
    }

    pub fn startup_task(turn: Option<bool>) -> Result<Startup, String> {
        // The multithreaded apartment is kept for the life of the process, and this thread is in it. If
        // it ended with the thread, the StartupTask factory windows-rs caches would be left pointing at
        // nothing, and the next call (the switch in Settings) would crash the app (hub-core ble.rs, too).
        static KEEP_MTA: std::sync::Once = std::sync::Once::new();
        // SAFETY: a plain COM call; the cookie is never given back.
        KEEP_MTA.call_once(|| unsafe {
            let _ = CoIncrementMTAUsage();
        });
        let run = || -> windows::core::Result<StartupTaskState> {
            let task = StartupTask::GetAsync(&HSTRING::from(STARTUP_TASK_ID))?.join()?;
            match (turn, task.State()?) {
                (Some(true), StartupTaskState::Disabled) => task.RequestEnableAsync()?.join(),
                (Some(false), StartupTaskState::Enabled) => {
                    task.Disable()?;
                    task.State()
                }
                (_, state) => Ok(state),
            }
        };
        match run().map_err(|e| e.message())? {
            StartupTaskState::Disabled => Ok(Startup::Disabled),
            StartupTaskState::DisabledByUser => Ok(Startup::DisabledByUser),
            StartupTaskState::Enabled => Ok(Startup::Enabled),
            StartupTaskState::DisabledByPolicy => Ok(Startup::DisabledByPolicy),
            StartupTaskState::EnabledByPolicy => Ok(Startup::EnabledByPolicy),
            other => Err(format!("unknown state {}", other.0)),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Startup;

    pub fn family_name() -> Option<String> {
        None
    }

    pub fn app_id() -> Option<String> {
        None
    }

    pub fn startup_task(_turn: Option<bool>) -> Result<Startup, String> {
        Err("no startup task here".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_a_package_it_is_not_the_stores_copy() {
        assert!(!is_store());
        assert_eq!(app_id(), None);
        assert_eq!(local_state(), None);
        // The real call, without a package's identity: an error, and no hang.
        assert!(startup_task(None).is_err());
    }

    #[test]
    fn a_package_keeps_to_its_own_settings_once_it_has_some() {
        let root = std::env::temp_dir().join(format!("bh-msix-test-{}", std::process::id()));
        let folders = ["battery-hub-rust", "battery-hub"];
        std::fs::create_dir_all(root.join("battery-hub")).unwrap();
        assert!(!has_settings(&root, folders), "a folder alone is no settings");
        std::fs::write(root.join("battery-hub").join("battery-hub.json"), "{}").unwrap();
        assert!(has_settings(&root, folders), "the Store's Electron copy was here");
        std::fs::remove_dir_all(&root).unwrap();
        // Outside a package it is always %APPDATA%.
        assert_eq!(settings_root(PathBuf::from("roaming"), folders), PathBuf::from("roaming"));
    }

    #[test]
    fn on_means_windows_starts_the_app() {
        assert!(Startup::Enabled.is_on() && Startup::EnabledByPolicy.is_on());
        assert!(!Startup::Disabled.is_on() && !Startup::DisabledByUser.is_on() && !Startup::DisabledByPolicy.is_on());
    }
}
