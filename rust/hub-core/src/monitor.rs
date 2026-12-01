//! A simple poll for the tray preview: list devices, read every supported one, remember the last
//! good level. The full poller (saved cards, routes, naps, cable identities, Windows batteries)
//! replaces this when it is ported from src/main/poller.js.

use std::collections::HashMap;
use std::time::SystemTime;

use crate::drivers;
use crate::hid::Hid;
use crate::icons;
use crate::Reading;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Read just now.
    Live(Reading),
    /// Asleep, off, or out of range (the message says which). The last good reading stays in `last`.
    Off(String),
    /// Unplugged since the last poll.
    Gone,
    /// It answered with something we couldn't use, or not at all.
    Error(String),
}

#[derive(Debug, Clone)]
pub struct DeviceState {
    pub id: String,
    pub name: String,
    /// Icon name (icons.rs), which picks the tray picture.
    pub kind: String,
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

/// poller.js TURNED_OFF / NOT_ANSWERING, plus the drivers' "asleep" answers.
fn is_away(message: &str) -> bool {
    message.ends_with(" is off") || message.ends_with(" is not answering") || message.ends_with(" is asleep")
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
        let devices = match self.hid.list() {
            Ok(list) => drivers::lightspeed::expand_receivers(&mut self.hid, list, false),
            Err(e) => {
                eprintln!("{e}");
                Vec::new()
            }
        };
        let mut seen = Vec::new();
        for d in &devices {
            let Some(driver) = drivers::detect(d) else { continue };
            if driver.event_driven() {
                continue; // read by its own listener once the full poller is ported
            }
            seen.push(d.id.clone());
            let result = driver.read_battery(&mut self.hid, d, None);
            let state = self.known.entry(d.id.clone()).or_insert_with(|| DeviceState {
                id: d.id.clone(),
                name: d.product.clone(),
                kind: icons::icon_for(&d.product, driver.id()).to_string(),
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
                Err(m) if is_away(&m) || m.starts_with("timeout") => Status::Off(m),
                Err(m) => Status::Error(m),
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
