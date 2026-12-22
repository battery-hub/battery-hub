//! The Electron Battery Hub, as the Rust app sees it: whether it is running, where it is installed,
//! closing it and uninstalling it.
//!
//! Why it matters: two apps polling the same devices can make them stop answering (main.js's
//! single-instance comment: they fight over the mouse's HID handle). The beta installs beside the
//! Electron app, so it asks to close it (watch); the final app's installer replaces it
//! (install.rs --migrate).
//!
//! What identifies the Electron app: "Battery Hub.exe" with Electron's resources\app folder beside
//! it (asar is off), installed per user by electron-builder under %LOCALAPPDATA%\Programs ("Battery
//! Hub" since 2.0, "battery-hub" before), with its uninstall entry under the GUID electron-builder
//! derives from its appId. The Rust app is never mistaken for it: no resources\app, and the final
//! app installs to %LOCALAPPDATA%\Battery Hub (no "Programs").

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\3dbe5c54-f0bc-5ecd-8ed5-c18e28514bdd";
const FOLDERS: [&str; 2] = [r"Programs\Battery Hub", r"Programs\battery-hub"];
const EXE: &str = "Battery Hub.exe";
const UNINSTALLER: &str = "Uninstall Battery Hub.exe";
/// An uninstaller that hasn't finished by then is stopped.
const UNINSTALL_TIMEOUT: Duration = Duration::from_secs(180);

/// Whether `dir` holds the Electron app.
pub fn is_electron_dir(dir: &Path) -> bool {
    dir.join(EXE).is_file() && (dir.join("resources").join("app").is_dir() || dir.join("resources").join("app.asar").is_file())
}

/// One installed copy and how to uninstall it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    pub dir: PathBuf,
    pub uninstaller: PathBuf,
    /// The uninstaller's switches, from the uninstall entry (e.g. "/currentuser /S").
    pub args: String,
    /// Whether Windows lists it (Apps > Installed apps); a copy found only by its folder isn't.
    pub registered: bool,
}

/// `"C:\path\Uninstall Battery Hub.exe" /currentuser /S` -> the program and its switches.
pub fn split_command(command: &str) -> Option<(PathBuf, String)> {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((PathBuf::from(&rest[..end]), rest[end + 1..].trim().to_string()));
    }
    let lower = command.to_ascii_lowercase();
    let end = lower.find(".exe")? + 4;
    Some((PathBuf::from(&command[..end]), command[end..].trim().to_string()))
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

/// Whether `path` is `dir` or inside it.
pub fn is_inside(path: &Path, dir: &Path) -> bool {
    let dir = dir.to_string_lossy().trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    let path = path.to_string_lossy().replace('/', "\\").to_lowercase();
    path == dir || path.starts_with(&format!("{dir}\\"))
}

/// Every installed copy of the Electron app: the one Windows lists, and any other in its usual
/// folders under `local_app_data` (%LOCALAPPDATA%).
pub fn installs(local_app_data: &Path) -> Vec<Install> {
    let mut found: Vec<Install> = Vec::new();
    let listed = crate::winreg::get(UNINSTALL_KEY, "QuietUninstallString").or_else(|| crate::winreg::get(UNINSTALL_KEY, "UninstallString"));
    if let Some((uninstaller, args)) = listed.as_deref().and_then(split_command) {
        if let Some(dir) = uninstaller.parent().map(Path::to_path_buf) {
            found.push(Install { dir, uninstaller, args, registered: true });
        }
    }
    for folder in FOLDERS {
        let dir = local_app_data.join(folder);
        let uninstaller = dir.join(UNINSTALLER);
        if uninstaller.is_file() && !found.iter().any(|i| same_path(&i.dir, &dir)) {
            found.push(Install { dir, uninstaller, args: "/currentuser /S".into(), registered: false });
        }
    }
    found
}

/// An install made from a folder given on the command line (the --electron-dir test switch).
pub fn install_at(dir: &Path) -> Install {
    Install { dir: dir.to_path_buf(), uninstaller: dir.join(UNINSTALLER), args: "/currentuser /S".into(), registered: false }
}

/// Runs the uninstaller silently and waits for it. As electron-builder's own installer does it
/// (installUtil.nsh, uninstallOldVersion), a copy outside the app's folder runs, with `_?=` naming
/// the folder: started from inside it, the uninstaller's "is the app running" check (any process
/// whose path is in the folder, itself included) stops the uninstaller itself. `_?=` also keeps it
/// from copying itself to %TEMP% and returning at once; it has to come last and unquoted. Its
/// `RMDir /r` takes the folder with the original uninstaller in it. The settings in
/// %APPDATA%\battery-hub stay: electron-builder deletes them only when asked (--delete-app-data).
/// When it fails, nothing more is removed, so the app can still be uninstalled from Windows.
pub fn uninstall(install: &Install) -> Result<(), String> {
    if !install.uninstaller.is_file() {
        return Err(format!("{} is missing", install.uninstaller.display()));
    }
    let copy = std::env::temp_dir().join(format!("battery-hub-old-uninstaller-{}.exe", std::process::id()));
    std::fs::copy(&install.uninstaller, &copy).map_err(|e| format!("couldn't copy the uninstaller: {e}"))?;
    let result = run_uninstaller(&copy, install);
    let _ = std::fs::remove_file(&copy);
    result?;
    let _ = std::fs::remove_dir(&install.dir); // empty by now; not there at all when RMDir worked
    Ok(())
}

fn run_uninstaller(program: &Path, install: &Install) -> Result<(), String> {
    let mut args = install.args.clone();
    if !args.split_whitespace().any(|a| a == "/S") {
        args.push_str(" /S");
    }
    let raw = format!("{} _?={}", args.trim(), install.dir.display());
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.raw_arg(raw);
    }
    #[cfg(not(windows))]
    command.arg(raw);
    let mut child = command.spawn().map_err(|e| format!("couldn't start the uninstaller: {e}"))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if started.elapsed() > UNINSTALL_TIMEOUT {
            let _ = child.kill();
            return Err("the uninstaller didn't finish in 3 minutes".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    if status.success() {
        Ok(())
    } else {
        Err(format!("the uninstaller ended with code {}", status.code().unwrap_or(-1)))
    }
}

// ---- processes ----

#[derive(Debug, Clone)]
pub struct Process {
    pub pid: u32,
    pub exe: PathBuf,
}

/// The running Electron app (every one of its processes), wherever it was started from.
pub fn running() -> Vec<Process> {
    processes()
        .into_iter()
        .filter(|p| p.exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case(EXE)) && p.exe.parent().is_some_and(is_electron_dir))
        .collect()
}

/// Whether `exe` belongs to an app Windows installed from the Microsoft Store (its folder is in
/// WindowsApps, on any drive). The Store's Battery Hub is the Electron app too, but the Store updates
/// it and only Windows can uninstall it, so 3.0.0's installer leaves it alone (review R7).
pub fn from_the_store(exe: &Path) -> bool {
    exe.to_string_lossy().replace('/', "\\").to_lowercase().contains("\\windowsapps\\")
}

/// The processes started from `dir` or a folder in it.
pub fn running_in(dir: &Path) -> Vec<Process> {
    processes().into_iter().filter(|p| is_inside(&p.exe, dir)).collect()
}

#[cfg(windows)]
pub fn processes() -> Vec<Process> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};

    let me = std::process::id();
    let mut out = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let pid = entry.th32ProcessID;
            if pid != 0 && pid != me {
                if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    let mut buf = [0u16; 1024];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                        out.push(Process { pid, exe: PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])) });
                    }
                    let _ = CloseHandle(handle);
                }
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

#[cfg(not(windows))]
pub fn processes() -> Vec<Process> {
    Vec::new()
}

/// Ends `list` and waits (a few seconds at most) for them to go. Returns how many ended.
#[cfg(windows)]
pub fn close(list: &[Process]) -> usize {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};

    let mut ended = 0;
    for p in list {
        unsafe {
            if let Ok(handle) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, p.pid) {
                if TerminateProcess(handle, 0).is_ok() {
                    ended += 1;
                }
                WaitForSingleObject(handle, 5000);
                let _ = CloseHandle(handle);
            }
        }
    }
    ended
}

#[cfg(not(windows))]
pub fn close(_list: &[Process]) -> usize {
    0
}

// ---- the beta beside the Electron app ----

const WATCH_EVERY: Duration = Duration::from_secs(60);

pub const TITLE: &str = "Two Battery Hub apps are running";
pub const BODY: &str = "Both read the same devices, which can make them stop answering. The other one stays installed if you close it.";
pub const CLOSE: &str = "Close the other one";
pub const KEEP: &str = "Keep both";

/// While this app runs, looks for the Electron app once a minute; the first time it is found, a
/// notification offers to close it (once per run). Not a message box: that came up over a game and
/// took the keyboard.
pub fn watch(app: tauri::AppHandle) {
    // For automated tests on a PC that runs the Electron app: no question on its screen.
    if std::env::var_os("BATTERY_HUB_NO_ELECTRON_CHECK").is_some() {
        return;
    }
    let _ = std::thread::Builder::new().name("electron-watch".into()).spawn(move || loop {
        let found = running();
        if !found.is_empty() {
            crate::applog::info(&format!("the Electron app is running too ({} processes)", found.len()));
            offer_to_close(&app);
            return;
        }
        std::thread::sleep(WATCH_EVERY);
    });
}

fn offer_to_close(app: &tauri::AppHandle) {
    let buttons = [(CLOSE, "close"), (KEEP, "keep")];
    let on_click = Box::new(|action: Option<String>| match action.as_deref() {
        // On a thread of its own: closing waits for the processes to end.
        Some("close") => {
            std::thread::spawn(|| {
                // What runs now, not what ran when the question went up.
                let ended = close(&running());
                crate::applog::info(&format!("closed the Electron app ({ended} processes)"));
            });
        }
        _ => crate::applog::info("kept the Electron app running (asked)"),
    });
    crate::tell(app, TITLE, BODY, "app", &buttons, on_click);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_commands_split_into_program_and_switches() {
        let (exe, args) = split_command(r#""C:\Users\a\AppData\Local\Programs\Battery Hub\Uninstall Battery Hub.exe" /currentuser /S"#).unwrap();
        assert_eq!(exe, PathBuf::from(r"C:\Users\a\AppData\Local\Programs\Battery Hub\Uninstall Battery Hub.exe"));
        assert_eq!(args, "/currentuser /S");
        let (exe, args) = split_command(r"C:\Apps\Uninstall Battery Hub.EXE /currentuser").unwrap();
        assert_eq!(exe, PathBuf::from(r"C:\Apps\Uninstall Battery Hub.EXE"));
        assert_eq!(args, "/currentuser");
        assert_eq!(split_command(r#""C:\Apps\uninstall.exe""#).unwrap().1, "");
        assert!(split_command("nothing here").is_none());
    }

    #[test]
    fn paths_compare_like_windows_does() {
        assert!(same_path(Path::new(r"C:\A\Battery Hub\"), Path::new(r"c:\a\battery hub")));
        assert!(is_inside(Path::new(r"C:\A\Battery Hub\Battery Hub.exe"), Path::new(r"c:\a\battery hub")));
        assert!(!is_inside(Path::new(r"C:\A\Battery Hub (Rust)\x.exe"), Path::new(r"C:\A\Battery Hub")));
        assert!(!is_inside(Path::new(r"C:\A\Battery Hubx\x.exe"), Path::new(r"C:\A\Battery Hub")));
    }

    #[test]
    fn the_stores_copy_is_told_apart_by_its_folder() {
        assert!(from_the_store(Path::new(r"C:\Program Files\WindowsApps\X.BatteryHubforWindows_2.1.3.0_x64__abc\app\Battery Hub.exe")));
        assert!(from_the_store(Path::new(r"D:\windowsapps\X.BatteryHubforWindows_2.1.3.0_x64__abc\app\Battery Hub.exe")));
        assert!(!from_the_store(Path::new(r"C:\Users\a\AppData\Local\Programs\Battery Hub\Battery Hub.exe")));
        assert!(!from_the_store(Path::new(r"C:\WindowsApps2\Battery Hub.exe")));
    }

    #[test]
    fn an_electron_folder_has_its_resources() {
        let dir = std::env::temp_dir().join(format!("bh-electron-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("resources").join("app")).unwrap();
        assert!(!is_electron_dir(&dir));
        std::fs::write(dir.join(EXE), b"").unwrap();
        assert!(is_electron_dir(&dir));
        std::fs::remove_dir_all(dir.join("resources")).unwrap();
        assert!(!is_electron_dir(&dir), "the Rust app's own folder has no resources\\app");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
