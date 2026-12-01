//! Long-lived HID handles, one per collection path: the Rust side of src/main/hid/session.js plus
//! the node-hid calls the drivers make. Error texts are node-hid's, so the poller and the drivers
//! can classify them the way the JS does (e.g. `/cannot write/i`, `/could not read/i`).
//!
//! Handles stay open across polls. A handle is closed only after a call on it fails (usually an
//! unplugged device), and never while a timed-out read is still pending on it: hidapi leaves that
//! overlapped read running, and freeing its buffer under the kernel corrupts the heap. Such a
//! handle is parked until the process ends, as the JS worker does.
//!
//! Everything here runs on the thread that owns the `Hid` (the poller thread).

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};

use hidapi::{HidApi, HidDevice};

use crate::device::{self, LogicalDevice, RawInfo};
use crate::Res;

/// More than the OS input buffer holds (session.js MAX_QUEUED_FRAMES).
const MAX_QUEUED_FRAMES: usize = 64;
/// Bigger than any input report a supported device sends.
const READ_BUFFER: usize = 4096;

pub const ERR_READ: &str = "could not read data from device";
pub const ERR_WRITE: &str = "Cannot write to hid device";
pub const ERR_GET_FEATURE: &str = "could not get feature report from device";
pub const ERR_SEND_FEATURE: &str = "could not send feature report to device";
/// HidD_SetOutputReport failed (the Electron app did this through PowerShell).
pub const ERR_SEND_OUTPUT: &str = "could not send output report to device";
/// HidD_GetInputReport failed (the Electron app did this through PowerShell).
pub const ERR_GET_INPUT: &str = "could not get input report from device";

pub struct Hid {
    api: HidApi,
    open: HashMap<CString, HidDevice>,
    /// Paths whose last read timed out: hidapi left that read running.
    pending: HashSet<CString>,
    /// Handles that failed with a read pending; closed only when the process ends.
    parked: Vec<HidDevice>,
}

impl Hid {
    pub fn new() -> Res<Self> {
        let api = HidApi::new().map_err(|e| format!("HID unavailable: {e}"))?;
        Ok(Hid { api, open: HashMap::new(), pending: HashSet::new(), parked: Vec::new() })
    }

    /// Every HID device connected now, grouped into logical devices (catalog.js
    /// listLogicalDevices). Lightspeed receivers are split by drivers::lightspeed afterwards.
    pub fn list(&mut self) -> Res<Vec<LogicalDevice>> {
        self.api.refresh_devices().map_err(|e| format!("could not list HID devices: {e}"))?;
        let raw: Vec<RawInfo> = self
            .api
            .device_list()
            .map(|i| RawInfo {
                path: i.path().to_owned(),
                vendor_id: i.vendor_id(),
                product_id: i.product_id(),
                serial: i.serial_number().unwrap_or("").to_string(),
                product: i.product_string().unwrap_or("").to_string(),
                manufacturer: i.manufacturer_string().unwrap_or("").to_string(),
                usage_page: i.usage_page(),
                usage: i.usage(),
                interface: i.interface_number(),
            })
            .collect();
        Ok(device::group(raw))
    }

    /// Open the collection if it isn't open yet (session.js acquire).
    pub fn acquire(&mut self, path: &CStr) -> Res<()> {
        if !self.open.contains_key(path) {
            let dev = self
                .api
                .open_path(path)
                .map_err(|_| format!("cannot open device with path {}", path.to_string_lossy()))?;
            self.open.insert(path.to_owned(), dev);
        }
        Ok(())
    }

    fn handle(&mut self, path: &CStr) -> Res<&HidDevice> {
        self.acquire(path)?;
        Ok(&self.open[path])
    }

    /// session.js drop(): forget the handle so the next call opens a fresh one; close it unless a
    /// read is pending on it.
    pub fn drop_handle(&mut self, path: &CStr) {
        if let Some(dev) = self.open.remove(path) {
            if self.pending.contains(path) {
                self.parked.push(dev);
            }
        }
    }

    /// The next input report (report id first), or an empty vec if none came within `timeout_ms`
    /// (session.js read). A failed read closes the handle (nothing is pending after a failure).
    pub fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        let mut buf = vec![0u8; READ_BUFFER];
        let result = self.handle(path)?.read_timeout(&mut buf, timeout_ms);
        match result {
            Ok(0) => {
                self.pending.insert(path.to_owned());
                Ok(Vec::new())
            }
            Ok(n) => {
                self.pending.remove(path);
                buf.truncate(n);
                Ok(buf)
            }
            Err(_) => {
                self.pending.remove(path);
                self.open.remove(path);
                Err(ERR_READ.to_string())
            }
        }
    }

    /// Everything that arrived since the last poll, oldest first (session.js readQueued).
    pub fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        let mut frames = Vec::new();
        while frames.len() < MAX_QUEUED_FRAMES {
            let frame = self.read(path, 0)?;
            if frame.is_empty() {
                break;
            }
            frames.push(frame);
        }
        Ok(frames)
    }

    /// Write an output report; `bytes[0]` is the report id (0 for unnumbered). hidapi pads a
    /// short write to the collection's report length; a longer one is refused by Windows.
    pub fn write(&mut self, path: &CStr, bytes: &[u8]) -> Res<usize> {
        let result = self.handle(path)?.write(bytes);
        result.map_err(|_| {
            self.drop_handle(path);
            ERR_WRITE.to_string()
        })
    }

    /// Read feature report `report_id` into a `length`-byte buffer; returns what hidapi returned
    /// (report id at [0]), like node-hid getFeatureReport.
    pub fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        let mut buf = vec![0u8; length.max(1)];
        buf[0] = report_id;
        let result = self.handle(path)?.get_feature_report(&mut buf);
        match result {
            Ok(n) => {
                buf.truncate(n);
                Ok(buf)
            }
            Err(_) => {
                self.drop_handle(path);
                Err(ERR_GET_FEATURE.to_string())
            }
        }
    }

    /// Send a feature report; `bytes[0]` is the report id.
    pub fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        let result = self.handle(path)?.send_feature_report(bytes);
        result.map_err(|_| {
            self.drop_handle(path);
            ERR_SEND_FEATURE.to_string()
        })
    }

    /// HidD_SetOutputReport: an output report sent as a control transfer, which some receivers
    /// need when they ignore a plain write. `bytes[0]` is the report id.
    pub fn send_output_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        let result = self.handle(path)?.send_output_report(bytes);
        result.map_err(|_| {
            self.drop_handle(path);
            ERR_SEND_OUTPUT.to_string()
        })
    }

    /// HidD_GetInputReport: ask the device for input report `report_id` now, into a
    /// `length`-byte buffer. Returns what came back (report id at [0]).
    pub fn get_input_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        let mut buf = vec![0u8; length.max(1)];
        buf[0] = report_id;
        let result = self.handle(path)?.get_input_report(&mut buf);
        match result {
            Ok(n) => {
                buf.truncate(n);
                Ok(buf)
            }
            Err(_) => {
                self.drop_handle(path);
                Err(ERR_GET_INPUT.to_string())
            }
        }
    }
}
