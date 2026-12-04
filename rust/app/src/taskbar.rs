//! Whether the taskbar is light (tray.js checkTaskbarTheme, issue #377). Windows keeps the
//! taskbar's own light/dark choice apart from the apps' one: "Choose your default Windows mode" sets
//! SystemUsesLightTheme, which the apps' theme doesn't follow. Checked at start, when Windows says
//! the theme changed, and once a minute (a taskbar-only change may not reach the app otherwise).

/// The value of SystemUsesLightTheme: 1 is a light taskbar; missing (old Windows versions) is dark.
pub fn is_light(value: Option<u32>) -> bool {
    value == Some(1)
}

/// Reads HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize SystemUsesLightTheme.
#[cfg(windows)]
pub fn light() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    is_light(result.is_ok().then_some(value))
}

#[cfg(not(windows))]
pub fn light() -> bool {
    false
}
