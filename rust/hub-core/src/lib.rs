//! Battery Hub's device layer in Rust: finds HID devices, picks a driver for each, and reads
//! the battery. It has no UI; the tray app (and later the windows) sit on top of it.
//!
//! All HID handles live on the one thread that owns a [`Monitor`]. That matters on Windows:
//! hidapi's timed read leaves an overlapped read running, and closing the handle from another
//! thread frees memory the kernel still uses (see src/main/hid/session.js in the Electron app).
//! Reading and closing on the same thread avoids that.

pub mod device;
pub mod drivers;
pub mod hid;
pub mod monitor;

pub use device::{Channel, Kind, LogicalDevice};
pub use hid::Hid;
pub use monitor::{DeviceState, Monitor, Status};

/// One battery reading, as the drivers report it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// 0-100.
    pub capacity: u8,
    /// `None` when the device doesn't say.
    pub charging: Option<bool>,
    pub voltage_mv: Option<u16>,
}

impl Reading {
    pub fn new(capacity: u8, charging: bool) -> Self {
        Reading { capacity, charging: Some(charging), voltage_mv: None }
    }
}

/// Why a read gave no level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The device is there but asleep or switched off (its receiver said so, or it never answered).
    Off(String),
    /// Something went wrong talking to it.
    Failed(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Off(m) | ReadError::Failed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ReadError {}
