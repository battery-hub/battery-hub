//! Start with Windows (main.js applyLoginItem): the per-user Run key, with --hidden when the app
//! should start in the tray. The entry's name is the identity's (identity.rs): the preview has its
//! own; the final app takes over the Electron app's "Battery Hub".

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
pub fn apply(open_at_login: bool, start_minimized: bool) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, REG_SZ};

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let command = format!("\"{}\"{}", exe.display(), if start_minimized { " --hidden" } else { "" });
    unsafe {
        let mut key = HKEY::default();
        RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(RUN_KEY), &mut key).ok().map_err(|e| e.to_string())?;
        let result = if open_at_login {
            let wide: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(key, &HSTRING::from(crate::identity::get().run_value()), None, REG_SZ, Some(bytes)).ok().map_err(|e| e.to_string())
        } else {
            let _ = RegDeleteValueW(key, &HSTRING::from(crate::identity::get().run_value()));
            Ok(())
        };
        let _ = RegCloseKey(key);
        result
    }
}

#[cfg(not(windows))]
pub fn apply(_open_at_login: bool, _start_minimized: bool) -> Result<(), String> {
    Ok(())
}
