//! One poll: list devices, read every supported one, remember the last good level.

use std::collections::HashMap;
use std::time::SystemTime;

use crate::device::Kind;
use crate::drivers;
use crate::hid::Hid;
use crate::{ReadError, Reading};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Read just now.
    Live(Reading),
    /// Asleep, off, or out of range. The last good reading is kept in `last`.
    Off(String),
    /// Unplugged since the last poll.
    Gone,
    /// It answered with something we couldn't use.
    Error(String),
}

#[derive(Debug, Clone)]
pub struct DeviceState {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub driver: &'static str,
    pub status: Status,
    pub last: Option<Reading>,
    pub last_at: Option<SystemTime>,
}

impl DeviceState {
    /// What the tray shows: the live level, the last level while asleep (as the vendor apps do),
    /// or nothing when it's not connected. Devices with nothing to show get no tray icon.
    pub fn shown(&self) -> Option<Reading> {
        match self.status {
            Status::Live(r) => Some(r),
            Status::Off(_) => self.last,
            _ => None,
        }
    }
}

pub struct Monitor {
    hid: Hid,
    known: HashMap<String, DeviceState>,
    order: Vec<String>,
}

impl Monitor {
    pub fn new() -> Result<Self, String> {
        Ok(Monitor { hid: Hid::new()?, known: HashMap::new(), order: Vec::new() })
    }

    /// Read every supported device once. Returns all devices seen since start, in the order
    /// they were first found.
    pub fn poll(&mut self) -> Vec<DeviceState> {
        let devices = self.hid.list();
        let mut seen = Vec::new();
        for d in &devices {
            let Some(driver) = drivers::detect(d) else { continue };
            seen.push(d.id.clone());
            let result = driver.read(&mut self.hid, d);
            let state = self.known.entry(d.id.clone()).or_insert_with(|| DeviceState {
                id: d.id.clone(),
                name: d.product.clone(),
                kind: driver.kind(d),
                driver: driver.id(),
                status: Status::Gone,
                last: None,
                last_at: None,
            });
            state.status = match result {
                Ok(r) => {
                    state.last = Some(r);
                    state.last_at = Some(SystemTime::now());
                    Status::Live(r)
                }
                Err(ReadError::Off(m)) => Status::Off(m),
                Err(ReadError::Failed(m)) => Status::Error(m),
            };
            if !self.order.contains(&d.id) {
                self.order.push(d.id.clone());
            }
        }
        for (id, state) in self.known.iter_mut() {
            if !seen.contains(id) {
                state.status = Status::Gone;
            }
        }
        self.order.iter().filter_map(|id| self.known.get(id).cloned()).collect()
    }
}
