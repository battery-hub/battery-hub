//! Windows-only helpers the drivers need beyond hidapi. The Electron app ran these as PowerShell
//! scripts (upgrade-electron branch); here they are direct Win32 calls:
//! - [`serial`]: src/main/hid/serial-exchange.ps1, a USB dongle's virtual COM port
//!   (drivers::atk_serial, drivers::kraken_serial).
//! - [`listen`]: src/main/hid/listen-input.ps1, a HID collection opened read-only, for receivers
//!   that only broadcast while their vendor's app holds the collection (drivers::beken's fallback).
//! - [`processes`]: the `tasklist.exe /fo csv /nh` check kraken-serial makes for Razer Synapse.
//!
//! The pure parts (frames, reply detection, port choice) build and are tested on every platform.
//! The I/O is `#[cfg(windows)]`; elsewhere it fails the way the JS did when it could not start
//! powershell.exe or tasklist.exe (no frames, no processes, "not answering").
//!
//! Everything runs on the calling thread (the poller's), and every handle opened here is closed
//! before the call returns, never with an I/O still pending on it (see [`overlapped`]).

pub mod listen;
pub mod processes;
pub mod serial;

#[cfg(windows)]
mod overlapped;

/// A NUL-terminated UTF-16 copy of `s`, for the `W` functions.
#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// UTF-16 up to the first NUL (or the whole slice) as a String.
#[cfg(windows)]
fn from_wide(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}
