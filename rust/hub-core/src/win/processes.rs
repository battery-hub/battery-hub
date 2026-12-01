//! The running programs, for kraken-serial's "is Razer Synapse open?" check. The Electron app ran
//! `tasklist.exe /fo csv /nh` and looked at the first column (the image name); this asks Windows
//! for the same list directly (a Toolhelp process snapshot, whose `szExeFile` is that image name).

/// The image (exe file) names of the running processes, or `None` when they can't be listed
/// (the JS treated a failed tasklist.exe the same way: nothing found).
pub fn image_names() -> Option<Vec<String>> {
    imp::image_names()
}

#[cfg(windows)]
#[allow(non_snake_case, clippy::upper_case_acronyms)]
mod imp {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};

    use crate::win::from_wide;

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const MAX_PATH: usize = 260;

    /// tlhelp32.h PROCESSENTRY32W. The crate's own binding needs the windows feature
    /// Win32_System_Diagnostics_ToolHelp, which Cargo.toml doesn't enable.
    #[repr(C)]
    pub struct PROCESSENTRY32W {
        pub dwSize: u32,
        pub cntUsage: u32,
        pub th32ProcessID: u32,
        pub th32DefaultHeapID: usize,
        pub th32ModuleID: u32,
        pub cntThreads: u32,
        pub th32ParentProcessID: u32,
        pub pcPriClassBase: i32,
        pub dwFlags: u32,
        pub szExeFile: [u16; MAX_PATH],
    }

    windows::core::link!("kernel32.dll" "system" fn CreateToolhelp32Snapshot(dwflags: u32, th32processid: u32) -> HANDLE);
    windows::core::link!("kernel32.dll" "system" fn Process32FirstW(hsnapshot: HANDLE, lppe: *mut PROCESSENTRY32W) -> windows::core::BOOL);
    windows::core::link!("kernel32.dll" "system" fn Process32NextW(hsnapshot: HANDLE, lppe: *mut PROCESSENTRY32W) -> windows::core::BOOL);

    pub fn image_names() -> Option<Vec<String>> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot.is_invalid() {
            return None;
        }
        // SAFETY: plain integers and an array; all zeros is a valid value.
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut names = Vec::new();
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.as_bool();
        while more {
            names.push(from_wide(&entry.szExeFile));
            more = unsafe { Process32NextW(snapshot, &mut entry) }.as_bool();
        }
        unsafe {
            let _ = CloseHandle(snapshot);
        }
        Some(names)
    }
}

#[cfg(not(windows))]
mod imp {
    /// Without Windows tasklist.exe never ran: nothing found.
    pub fn image_names() -> Option<Vec<String>> {
        None
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn lists_this_test_program_by_its_image_name() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_string_lossy().to_string();
        let names = image_names().expect("a process snapshot");
        assert!(names.len() > 5, "{names:?}");
        assert!(names.iter().any(|n| n.eq_ignore_ascii_case(&me)), "{me} not in {names:?}");
        assert!(names.iter().any(|n| n.eq_ignore_ascii_case("explorer.exe") || n.eq_ignore_ascii_case("svchost.exe")));
    }
}
