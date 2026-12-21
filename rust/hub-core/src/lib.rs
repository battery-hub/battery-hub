//! Battery Hub's device layer in Rust: finds HID devices, picks a driver for each, and reads
//! the battery. It has no UI; the tray app and the windows sit on top of it.
//!
//! Ported from the Electron app's `src/main` on the `upgrade-electron` branch. Conventions kept
//! from there, so the poller logic ports one to one:
//! - Errors are message strings (`Res<T> = Result<T, String>`), with the same texts the JS
//!   drivers throw. The poller classifies them by text: "... is off", "... is not answering",
//!   "timeout ...", "cannot open|could not read|could not (get|send) feature report" (stale path).
//! - Frames are byte vectors with the report id at `[0]`, exactly as hidapi/node-hid return them.
//! - All HID handles live on the one thread that owns a [`Hid`] (reader.rs). hidapi's timed read leaves an
//!   overlapped read running on Windows, and closing the handle from another thread frees memory
//!   the kernel still uses (see src/main/hid/session.js). Reading and closing on one thread, and
//!   never closing a handle with a read pending, avoids that.

pub mod cable;
pub mod card;
pub mod device;
pub mod diagnostics;
pub mod drivers;
pub mod estimate;
pub mod hid;
pub mod history;
pub mod icons;
pub mod identity;
pub mod log;
pub mod monitor;
pub mod notifier;
pub mod poller;
pub mod reader;
pub mod sources;
pub mod store;
pub mod support;
pub mod system;
pub mod unconfirmed;
pub mod win;

// Declared up front for the ports that need them (see Cargo.toml).
#[cfg(windows)]
use windows as _;

pub use device::{Channel, LogicalDevice, Profile, Receiver};
pub use hid::Hid;
pub use monitor::{DeviceState, Monitor, Status};

use serde::{Deserialize, Serialize};

/// A driver result: the JS drivers throw `Error(message)`; here the message is the `Err`.
pub type Res<T> = Result<T, String>;

/// Earbud levels (INZONE Buds): left, right and the case, each when the device reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Parts {
    pub left: Option<u8>,
    pub right: Option<u8>,
    #[serde(rename = "case")]
    pub case: Option<u8>,
}

/// One battery reading, as the drivers report it (`{ capacity, charging, voltageMv?, parts?, model? }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    /// 0-100.
    pub capacity: u8,
    /// `None` when the device doesn't say (JS `charging: null`); the poller then infers it.
    pub charging: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voltage_mv: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Parts>,
    /// The device behind a dock or receiver, when its driver says which (the Razer Mouse Dock
    /// Pro's docked mouse, #336; upgrade-electron e726285). The card shows it under the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<Model>,
}

/// A device model name (`Reading::model`). Kept `Copy` like the rest of a reading: each distinct
/// name is stored once for the life of the app, and there are only a few (the mice a dock names).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model(&'static str);

impl Model {
    pub fn new(name: &str) -> Self {
        static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
        let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(known) = names.iter().find(|n| **n == name) {
            return Model(known);
        }
        let kept: &'static str = Box::leak(name.to_owned().into_boxed_str());
        names.push(kept);
        Model(kept)
    }

    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

impl Serialize for Model {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for Model {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Model::new(&String::deserialize(d)?))
    }
}

impl Reading {
    /// A level with a known charging state.
    pub fn new(capacity: u8, charging: bool) -> Self {
        Reading { capacity, charging: Some(charging), voltage_mv: None, parts: None, model: None }
    }

    /// A level from a device that doesn't say whether it charges.
    pub fn level(capacity: u8) -> Self {
        Reading { capacity, charging: None, voltage_mv: None, parts: None, model: None }
    }

    pub fn with_voltage(mut self, mv: u32) -> Self {
        self.voltage_mv = Some(mv);
        self
    }
}
