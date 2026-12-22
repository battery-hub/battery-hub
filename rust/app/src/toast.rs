//! Alerts as Windows toasts with their pictures (notifier.js `post`): the low-battery and charging
//! faces, else the app icon (bronze in the preview, the original in the final app). Electron passed the picture as the
//! toast's icon; tauri-plugin-notification drops it on Windows, so the toast is built here.
//!
//! A toast needs an app id Windows knows. The installer's Start menu shortcut gives it one; a copy
//! run straight from its folder registers the id under HKCU\Software\Classes\AppUserModelId (the
//! documented way for unpackaged apps), with the name and picture Windows shows on the toast. The
//! Microsoft Store's copy has its package's id, name and picture (msix.rs).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The app id is the Tauri identifier (identity.rs), which the installer also gives its shortcut;
/// the name Windows shows is the product name.
fn app_id() -> &'static str {
    crate::msix::app_id().unwrap_or(&crate::identity::get().id)
}

const PREVIEW_PNG: &[u8] = include_bytes!("../icons/icon-bronze.png");
const FINAL_PNG: &[u8] = include_bytes!("../../../assets/icon.png");
const LOW_PNG: &[u8] = include_bytes!("../../../assets/brand/mood-sleep.png");
const CHARGE_PNG: &[u8] = include_bytes!("../../../assets/brand/mood-charge.png");

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Writes the pictures into `<data dir>/toast` (toasts take files, the app is one .exe) and
/// registers the app id. In the Store's copy they go into the package's own folder, which Windows
/// finds under the same path.
pub fn init(data_dir: &Path) -> Result<(), String> {
    let dir = crate::msix::local_state().unwrap_or_else(|| data_dir.to_path_buf()).join("toast");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let app_png = if crate::identity::get().preview { PREVIEW_PNG } else { FINAL_PNG };
    for (file, bytes) in [("app.png", app_png), ("low.png", LOW_PNG), ("charge.png", CHARGE_PNG)] {
        let path = dir.join(file);
        if std::fs::read(&path).ok().as_deref() != Some(bytes) {
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
    }
    let _ = DIR.set(dir.clone());
    if crate::msix::is_store() {
        return Ok(());
    }
    register(&dir.join("app.png"))
}

/// The picture for `Alert::icon` ("low", "charge", anything else the app icon).
pub fn picture(icon: &str) -> Option<PathBuf> {
    let file = match icon {
        "low" => "low.png",
        "charge" => "charge.png",
        _ => "app.png",
    };
    DIR.get().map(|d| d.join(file))
}

/// What a click on a toast does: `None` for the toast itself, else the button's action.
pub type OnClick = Box<dyn Fn(Option<String>) + Send>;

#[cfg(windows)]
pub fn show(title: &str, body: &str, icon: &str) -> Result<(), String> {
    show_with(title, body, icon, &[], None)
}

/// A toast with `buttons` (label, action). Never takes the focus, unlike a message box.
#[cfg(windows)]
pub fn show_with(title: &str, body: &str, icon: &str, buttons: &[(String, &str)], on_click: Option<OnClick>) -> Result<(), String> {
    use tauri_winrt_notification::{IconCrop, Toast};
    let mut toast = Toast::new(app_id()).title(title).text1(body);
    if let Some(path) = picture(icon) {
        toast = toast.icon(&path, IconCrop::Square, "");
    }
    for (label, action) in buttons {
        toast = toast.add_button(label, action);
    }
    if let Some(on_click) = on_click {
        toast = toast.on_activated(move |action| {
            on_click(action);
            Ok(())
        });
    }
    toast.show().map_err(|e| format!("{e:?}"))
}

#[cfg(not(windows))]
pub fn show(_title: &str, _body: &str, _icon: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn show_with(_title: &str, _body: &str, _icon: &str, _buttons: &[(String, &str)], _on_click: Option<OnClick>) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn register(icon: &Path) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegCloseKey, RegCreateKeyW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, REG_SZ};

    let key_path = format!(r"Software\Classes\AppUserModelId\{}", app_id());
    unsafe {
        let mut key = HKEY::default();
        RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(key_path), &mut key).ok().map_err(|e| e.to_string())?;
        let mut result = Ok(());
        for (name, value) in [("DisplayName", crate::identity::get().name.clone()), ("IconUri", icon.display().to_string())] {
            let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            if let Err(e) = RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(bytes)).ok() {
                result = Err(e.to_string());
            }
        }
        let _ = RegCloseKey(key);
        result
    }
}

#[cfg(not(windows))]
fn register(_icon: &Path) -> Result<(), String> {
    Ok(())
}
