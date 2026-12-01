//! Long-lived HID handles, one per collection path, the Rust side of src/main/hid/session.js.
//!
//! Handles stay open across polls. A handle is closed only after a call on it fails (usually an
//! unplugged device), and always on the thread that owns this struct, so a timed-out read that
//! hidapi left running is cancelled by the same thread that started it.

use std::collections::HashMap;
use std::ffi::{CStr, CString};

use hidapi::{HidApi, HidDevice};

use crate::device::{self, LogicalDevice, RawInfo};
use crate::ReadError;

/// More than the OS input buffer holds.
const MAX_QUEUED_FRAMES: usize = 64;
/// The longest input report any supported device sends, with room to spare.
const READ_BUFFER: usize = 1024;

pub struct Hid {
    api: HidApi,
    open: HashMap<CString, HidDevice>,
}

impl Hid {
    pub fn new() -> Result<Self, String> {
        let api = HidApi::new().map_err(|e| format!("HID unavailable: {e}"))?;
        Ok(Hid { api, open: HashMap::new() })
    }

    /// Every HID device connected now, grouped into logical devices.
    pub fn list(&mut self) -> Vec<LogicalDevice> {
        if let Err(e) = self.api.refresh_devices() {
            eprintln!("HID enumeration failed: {e}");
            return Vec::new();
        }
        let raw = self.api.device_list().map(|i| RawInfo {
            path: i.path().to_owned(),
            vendor_id: i.vendor_id(),
            product_id: i.product_id(),
            serial: i.serial_number().unwrap_or("").to_string(),
            product: i.product_string().unwrap_or("").to_string(),
            manufacturer: i.manufacturer_string().unwrap_or("").to_string(),
            usage_page: i.usage_page(),
            usage: i.usage(),
            interface: i.interface_number(),
        });
        let devices = device::group(raw.collect::<Vec<_>>());
        // Forget handles of collections that are gone.
        self.open.retain(|path, _| devices.iter().any(|d| d.channels.iter().any(|c| &c.path == path)));
        devices
    }

    fn handle(&mut self, path: &CStr) -> Result<&HidDevice, ReadError> {
        if !self.open.contains_key(path) {
            let dev = self
                .api
                .open_path(path)
                .map_err(|e| ReadError::Failed(format!("cannot open: {e}")))?;
            self.open.insert(path.to_owned(), dev);
        }
        Ok(&self.open[path])
    }

    fn drop_handle(&mut self, path: &CStr) {
        self.open.remove(path);
    }

    /// The next input report (report id first), or an empty vec if none came within `timeout_ms`.
    pub fn read(&mut self, path: &CStr, timeout_ms: i32) -> Result<Vec<u8>, ReadError> {
        let mut buf = [0u8; READ_BUFFER];
        let result = self.handle(path)?.read_timeout(&mut buf, timeout_ms);
        match result {
            Ok(n) => Ok(buf[..n].to_vec()),
            Err(e) => {
                self.drop_handle(path);
                Err(ReadError::Failed(format!("could not read: {e}")))
            }
        }
    }

    /// Empty the queue of reports that arrived since the last poll; a late answer to an old
    /// request is stale.
    pub fn drain(&mut self, path: &CStr) -> Result<(), ReadError> {
        for _ in 0..MAX_QUEUED_FRAMES {
            if self.read(path, 0)?.is_empty() {
                break;
            }
        }
        Ok(())
    }

    /// Send an output report. `bytes[0]` is the report id.
    pub fn write(&mut self, path: &CStr, bytes: &[u8]) -> Result<(), ReadError> {
        let result = self.handle(path)?.write(bytes);
        result.map(|_| ()).map_err(|e| {
            self.drop_handle(path);
            ReadError::Failed(format!("cannot write: {e}"))
        })
    }

    /// Read feature report `id`, `len` bytes including the id byte.
    pub fn get_feature(&mut self, path: &CStr, id: u8, len: usize) -> Result<Vec<u8>, ReadError> {
        let mut buf = vec![0u8; len];
        buf[0] = id;
        let result = self.handle(path)?.get_feature_report(&mut buf);
        match result {
            Ok(n) => {
                buf.truncate(n);
                Ok(buf)
            }
            Err(e) => {
                self.drop_handle(path);
                Err(ReadError::Failed(format!("feature report failed: {e}")))
            }
        }
    }
}
