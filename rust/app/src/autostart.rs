//! Start with Windows (main.js applyLoginItem): the per-user Run key, with --hidden when the app
//! should start in the tray. The entry's name is the identity's (identity.rs): the preview has its
//! own; the final app takes over the Electron app's "Battery Hub".

//!
//! Task Manager and Windows Settings switch an entry off without removing it (StartupApproved). A start
//! leaves that alone and lets the app's own switch follow what Windows will really do (login-item.js);
//! turning the switch on in the app allows it again.
//!
//! The Microsoft Store's copy has a startup task instead of the Run key (msix.rs). There Windows has the
//! last word: one switched off in Task Manager can only be switched on again there.

use crate::msix::{self, Startup};
use crate::winreg;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// The two registry keys and the entry's name; the tests use their own.
struct Entry<'a> {
    run: &'a str,
    approved: &'a str,
    name: &'a str,
}

fn entry() -> Entry<'static> {
    Entry { run: RUN_KEY, approved: APPROVED_KEY, name: crate::identity::get().run_value() }
}

fn command(start_minimized: bool) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(format!("\"{}\"{}", exe.display(), if start_minimized { " --hidden" } else { "" }))
}

/// The switch in Settings was changed. Returns what it should say now: in the Store's copy Windows may
/// have refused to turn startup on.
pub fn apply(open_at_login: bool, start_minimized: bool) -> Result<bool, String> {
    if msix::is_store() {
        return msix::startup_task(Some(open_at_login)).map(Startup::is_on);
    }
    write(&entry(), open_at_login, &command(start_minimized)?).map(|()| open_at_login)
}

/// At a start. Returns what the app's own switch should say. The Store's copy only reads its task.
pub fn sync(wanted: bool, start_minimized: bool) -> Result<bool, String> {
    if msix::is_store() {
        return msix::startup_task(None).map(Startup::is_on);
    }
    follow(&entry(), wanted, &command(start_minimized)?)
}

/// Whether this start shows no window. Start minimized is about the start with Windows, which passes
/// --hidden: opening the app by hand shows the window. The Store's startup task can't pass anything, so
/// in the Store's copy every start is a hidden one while that setting is on. The installer passes --show;
/// without tray icons a hidden start would leave nothing to open the window from.
pub fn starts_hidden(args: &[String], tray_enabled: bool, start_minimized: bool, store: bool) -> bool {
    let has = |arg: &str| args.iter().any(|a| a == arg);
    !has("--show") && tray_enabled && (has("--hidden") || (store && start_minimized))
}

fn write(e: &Entry, open_at_login: bool, command: &str) -> Result<(), String> {
    if !open_at_login {
        winreg::delete_value(e.run, e.name);
        return Ok(());
    }
    winreg::set(e.run, e.name, command)?;
    winreg::delete_value(e.approved, e.name);
    Ok(())
}

fn follow(e: &Entry, wanted: bool, command: &str) -> Result<bool, String> {
    match winreg::get(e.run, e.name) {
        None => {
            if wanted {
                write(e, true, command)?;
            }
            Ok(wanted)
        }
        Some(_) if switched_off(winreg::get_binary(e.approved, e.name).as_deref()) => Ok(false),
        // The app moved, or Start minimized changed.
        Some(now) => {
            if now != command {
                winreg::set(e.run, e.name, command)?;
            }
            Ok(true)
        }
    }
}

/// StartupApproved: 12 bytes, the first one odd when the entry is switched off (then the time it was).
fn switched_off(approved: Option<&[u8]>) -> bool {
    approved.and_then(<[u8]>::first).is_some_and(|b| b & 1 == 1)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn only_the_stores_copy_hides_without_being_told_on_the_command_line() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let plain = args(&["app.exe"]);
        let hidden = args(&["app.exe", "--hidden"]);
        assert!(!starts_hidden(&plain, true, true, false), "opened by hand");
        assert!(starts_hidden(&hidden, true, true, false), "with Windows");
        assert!(starts_hidden(&plain, true, true, true), "the Store's startup task passes nothing");
        assert!(!starts_hidden(&plain, true, false, true));
        assert!(!starts_hidden(&hidden, false, true, true), "no tray icon to open it from");
        assert!(!starts_hidden(&args(&["app.exe", "--hidden", "--show"]), true, true, true));
    }

    #[test]
    fn an_entry_switched_off_in_windows_stays_off_until_the_app_turns_it_on() {
        let root = format!(r"Software\BatteryHubTest-{}", std::process::id());
        let (run, approved) = (format!(r"{root}\Run"), format!(r"{root}\Approved"));
        let e = Entry { run: &run, approved: &approved, name: "Battery Hub" };
        assert_eq!(follow(&e, false, "a"), Ok(false));
        assert_eq!(winreg::get(&run, e.name), None);
        assert_eq!(follow(&e, true, "a"), Ok(true));
        assert_eq!(follow(&e, true, "a --hidden"), Ok(true));
        assert_eq!(winreg::get(&run, e.name).as_deref(), Some("a --hidden"));
        winreg::set_binary(&approved, e.name, &[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        assert_eq!(follow(&e, true, "a"), Ok(false), "switched off in Task Manager");
        assert_eq!(winreg::get(&run, e.name).as_deref(), Some("a --hidden"), "and left alone");
        write(&e, true, "a").unwrap();
        assert_eq!(follow(&e, true, "a"), Ok(true));
        winreg::set_binary(&approved, e.name, &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!(follow(&e, false, "a"), Ok(true), "on in Windows: the switch follows");
        write(&e, false, "a").unwrap();
        assert_eq!(winreg::get(&run, e.name), None);
        winreg::delete_key(&root);
    }
}
