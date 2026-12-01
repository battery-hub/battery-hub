//! Overlapped (asynchronous) reads and writes with a bounded wait, on the handles the helpers open
//! with FILE_FLAG_OVERLAPPED, as the .NET streams in the PowerShell scripts used them.
//!
//! The kernel writes into an I/O's buffer and OVERLAPPED until the I/O completes, so neither may
//! be freed before then. A wait that runs out therefore cancels the I/O and waits for the cancel to
//! finish. A driver that doesn't finish a cancelled I/O within [`CANCEL_WAIT_MS`] gets that memory
//! leaked instead of freed (the same reason hid.rs parks handles with a read pending).

use std::ptr::addr_of_mut;

use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// How long a cancelled I/O may take to finish before its memory is given up on.
const CANCEL_WAIT_MS: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Io {
    /// Finished with this many bytes.
    Done(usize),
    /// Still running when the wait ran out; it was cancelled (anything it got is dropped).
    TimedOut,
    /// The call failed.
    Failed,
}

/// One I/O in flight. Lives on the heap so it can outlive the call if a driver never finishes it.
struct Op {
    ov: OVERLAPPED,
    buf: Vec<u8>,
}

/// An owned handle opened with FILE_FLAG_OVERLAPPED, and the event its I/O signals. Dropping it
/// closes both.
pub struct OverlappedFile {
    handle: HANDLE,
    event: HANDLE,
}

impl OverlappedFile {
    /// Takes ownership of `handle`; closes it and returns `None` if the event can't be made.
    pub fn new(handle: HANDLE) -> Option<OverlappedFile> {
        // Manual reset: ReadFile and WriteFile reset it themselves when they start an I/O.
        match unsafe { CreateEventW(None, true, false, None) } {
            Ok(event) => Some(OverlappedFile { handle, event }),
            Err(_) => {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                None
            }
        }
    }

    pub fn handle(&self) -> HANDLE {
        self.handle
    }

    /// Read up to `len` bytes, waiting at most `wait_ms` for them. The bytes come with `Done`.
    pub fn read(&self, len: usize, wait_ms: u32) -> (Io, Vec<u8>) {
        self.run(vec![0; len], false, wait_ms)
    }

    /// Write `data`, waiting at most `wait_ms` for the driver to take it.
    pub fn write(&self, data: &[u8], wait_ms: u32) -> Io {
        self.run(data.to_vec(), true, wait_ms).0
    }

    fn run(&self, buf: Vec<u8>, write: bool, wait_ms: u32) -> (Io, Vec<u8>) {
        let op = Box::into_raw(Box::new(Op { ov: OVERLAPPED { hEvent: self.event, ..Default::default() }, buf }));
        // SAFETY: `op` stays allocated until Box::from_raw below, or forever when leaked. Between
        // the ReadFile/WriteFile call and the I/O's completion nothing here touches its memory.
        unsafe {
            let ov = addr_of_mut!((*op).ov);
            let (data, len) = ((*op).buf.as_mut_ptr(), (*op).buf.len());
            // The byte count comes from GetOverlappedResult: an overlapped call's own is unreliable.
            let started = if write {
                WriteFile(self.handle, Some(std::slice::from_raw_parts(data, len)), None, Some(ov))
            } else {
                ReadFile(self.handle, Some(std::slice::from_raw_parts_mut(data, len)), None, Some(ov))
            };
            if let Err(e) = started {
                if e.code() != ERROR_IO_PENDING.to_hresult() {
                    drop(Box::from_raw(op)); // nothing is pending
                    return (Io::Failed, Vec::new());
                }
                if WaitForSingleObject(self.event, wait_ms) != WAIT_OBJECT_0 {
                    let _ = CancelIoEx(self.handle, Some(ov));
                    if WaitForSingleObject(self.event, CANCEL_WAIT_MS) != WAIT_OBJECT_0 {
                        return (Io::TimedOut, Vec::new()); // `op` is leaked: the kernel may still use it
                    }
                    let mut n = 0u32;
                    let _ = GetOverlappedResult(self.handle, ov, &mut n, false);
                    drop(Box::from_raw(op));
                    return (Io::TimedOut, Vec::new());
                }
            }
            let mut n = 0u32;
            let finished = GetOverlappedResult(self.handle, ov, &mut n, false);
            let mut op = Box::from_raw(op);
            match finished {
                Ok(()) => {
                    let n = (n as usize).min(op.buf.len());
                    op.buf.truncate(n);
                    (Io::Done(n), op.buf)
                }
                Err(_) => (Io::Failed, Vec::new()),
            }
        }
    }
}

impl Drop for OverlappedFile {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.event);
            let _ = CloseHandle(self.handle);
        }
    }
}
