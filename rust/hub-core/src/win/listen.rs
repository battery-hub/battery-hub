//! A HID collection opened read-only: port of src/main/hid/listen-input.ps1 (upgrade-electron),
//! which drivers::beken ran through PowerShell.
//!
//! For receivers that only broadcast, when a vendor app holds the collection without sharing write
//! access: hidapi then falls back to a handle that can't read ("could not read data from device",
//! issue #284), but a read-only open still works. Nothing is ever sent to the device.
//!
//! The script opened the path with GENERIC_READ, sharing read and write, overlapped; read reports
//! of the collection's input report length (HidP_GetCaps, 65 bytes when that can't be read) until
//! the time was up; and printed each one as Windows handed it over. So, unlike hidapi, a collection
//! without report ids keeps its leading 0 here.

use std::ffi::CStr;

/// Why nothing could be listened to: the script's exit codes. Its caller (beken) read whatever the
/// script printed and ignored the code, so to it both mean "no frames".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Exit 2: the collection couldn't be opened for reading.
    CannotOpen,
    /// Exit 3: the collection has no input report.
    NoInputReport,
}

/// The input reports that arrive on `path` within `listen_ms`, oldest first, each exactly as
/// Windows hands it over (report id first). A read that fails ends the listen early with the
/// reports that came before it, as the script's output had them.
pub fn read_only(path: &CStr, listen_ms: u64) -> Result<Vec<Vec<u8>>, Failure> {
    imp::read_only(path, listen_ms)
}

#[cfg(windows)]
mod imp {
    use std::ffi::CStr;
    use std::time::{Duration, Instant};

    use windows::core::PCWSTR;
    use windows::Win32::Devices::HumanInterfaceDevice::{
        HidD_FreePreparsedData, HidD_GetPreparsedData, HidP_GetCaps, HIDP_CAPS, HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
    };
    use windows::Win32::Foundation::{GENERIC_READ, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    use super::Failure;
    use crate::win::overlapped::{Io, OverlappedFile};
    use crate::win::wide;

    /// The script's read size when the collection's caps can't be read.
    const DEFAULT_SIZE: usize = 65;

    pub fn read_only(path: &CStr, listen_ms: u64) -> Result<Vec<Vec<u8>>, Failure> {
        let name = wide(&path.to_string_lossy());
        // GENERIC_READ, share read and write, OPEN_EXISTING, FILE_FLAG_OVERLAPPED
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(|_| Failure::CannotOpen)?;
        let file = OverlappedFile::new(handle).ok_or(Failure::CannotOpen)?;
        let size = input_report_length(file.handle()).unwrap_or(DEFAULT_SIZE);
        if size < 1 {
            return Err(Failure::NoInputReport);
        }
        let stop_at = Instant::now() + Duration::from_millis(listen_ms);
        let mut frames = Vec::new();
        loop {
            let left = stop_at.saturating_duration_since(Instant::now()).as_millis();
            if left == 0 {
                break;
            }
            match file.read(size, u32::try_from(left).unwrap_or(u32::MAX)) {
                (Io::Done(n), report) => {
                    if n > 0 {
                        frames.push(report);
                    }
                }
                // the time ran out with a read pending (the script's task.Wait), or it failed
                (Io::TimedOut | Io::Failed, _) => break,
            }
        }
        Ok(frames)
    }

    /// The collection's input report length (HidP_GetCaps), or `None` if it can't be read.
    fn input_report_length(handle: HANDLE) -> Option<usize> {
        let mut data = PHIDP_PREPARSED_DATA::default();
        if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
            return None;
        }
        let mut caps = HIDP_CAPS::default();
        let status = unsafe { HidP_GetCaps(data, &mut caps) };
        unsafe {
            let _ = HidD_FreePreparsedData(data);
        }
        (status == HIDP_STATUS_SUCCESS).then_some(caps.InputReportByteLength as usize)
    }
}

#[cfg(not(windows))]
mod imp {
    use std::ffi::CStr;

    use super::Failure;

    /// Without Windows the script never ran: no frames.
    pub fn read_only(_path: &CStr, _listen_ms: u64) -> Result<Vec<Vec<u8>>, Failure> {
        Err(Failure::CannotOpen)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::ffi::CString;
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_path_that_does_not_open_gives_no_frames_at_once() {
        let started = Instant::now();
        let path = CString::new(r"\\?\hid#vid_0000&pid_0000#0&00000000&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}").unwrap();
        assert_eq!(read_only(&path, 2000), Err(Failure::CannotOpen));
        assert!(started.elapsed().as_millis() < 1000);
    }

    /// Listens read-only to the first HID collection on this PC that streams input reports
    /// (a Sony DualSense or DualShock 4 does, all the time). Nothing is sent to it.
    /// Run with `cargo test -p hub-core -- --ignored`.
    #[test]
    #[ignore = "needs a connected Sony controller"]
    fn listens_to_a_streaming_controller() {
        let mut hid = crate::Hid::new().unwrap();
        let devices = hid.list().unwrap();
        let Some(channel) = devices
            .iter()
            .filter(|d| d.vendor_id == 0x054c)
            .flat_map(|d| d.channels.iter())
            .find(|c| c.usage_page == 0x01 && c.usage == 0x05)
        else {
            eprintln!("no Sony controller connected");
            return;
        };
        let started = Instant::now();
        let frames = read_only(&channel.path, 600).unwrap();
        let took = started.elapsed().as_millis();
        assert!((550..1500).contains(&took), "listened {took} ms");
        assert!(frames.len() > 5, "only {} reports", frames.len());
        assert!(frames.iter().all(|f| matches!(f[0], 0x01 | 0x31 | 0x11)), "report ids {:x?}", frames.iter().map(|f| f[0]).collect::<Vec<_>>());
        eprintln!("{} reports of {} bytes in {took} ms", frames.len(), frames[0].len());
    }
}
