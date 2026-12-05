//! Settings and saved devices, in the same JSON file format as the Electron app's electron-store
//! file (`{ devices: { id: card }, settings: {...}, uiV2: true }`), so the Rust app can take over a
//! user's devices, names, alert levels and history. Port of src/main/store.js.
//!
//! Kept in memory and written only when something changed (atomically: a temp file, then a
//! rename). Callers get copies, so changing what they got never changes the store behind its back.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::card::Card;

/// store.js DEFAULT_SETTINGS: also merged in on read, so a file written by an older version
/// always gains newly added keys.
pub fn default_settings() -> Map<String, Value> {
    let v = json!({
        "pollIntervalSec": 60,
        "theme": "system",
        "density": "detailed",
        "sortMode": "urgent",
        "reduceMotion": false,
        "notifyEnabled": true,
        "language": "system",
        "notifyThreshold": 20,
        "notifyCharging": true,
        "notifyCharged": false,
        "notifyStale": false,
        "notifyStaleDays": 2,
        "trayEnabled": true,
        "trayMode": "list",
        "trayShowType": true,
        "closeToTray": true,
        "launchAtLogin": false,
        "startMinimized": false,
        "confirmedDevices": {},
        "reportedDevices": {},
    });
    match v {
        Value::Object(m) => m,
        _ => unreachable!(),
    }
}

pub struct Store {
    path: Option<PathBuf>,
    /// In the file's order (JS object insertion order).
    devices: Vec<Card>,
    settings: Map<String, Value>,
    /// Top-level keys other than devices/settings (uiV2 and anything newer), kept as they were.
    rest: Map<String, Value>,
}

impl Store {
    /// Open the store file at `path` (created on the first change). A missing or unreadable
    /// file starts empty, as electron-store does.
    pub fn open(path: &Path) -> Self {
        let text = fs::read_to_string(path).unwrap_or_default();
        let root: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let mut store = Store::from_value(root);
        store.path = Some(path.to_path_buf());
        if store.migrate_ui_v2() {
            store.save();
        }
        store
    }

    /// A store that never touches the disk (tests).
    pub fn in_memory(root: Value) -> Self {
        let mut store = Store::from_value(root);
        store.migrate_ui_v2();
        store
    }

    fn from_value(root: Value) -> Self {
        let mut rest = match root {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        let devices = match rest.remove("devices") {
            Some(Value::Object(m)) => m
                .into_iter()
                .filter_map(|(id, v)| {
                    let mut card = Card::from_value(&v)?;
                    if card.id.is_empty() {
                        card.id = id;
                    }
                    Some(card)
                })
                .collect(),
            _ => Vec::new(),
        };
        let settings = match rest.remove("settings") {
            Some(Value::Object(m)) => m,
            _ => default_settings(),
        };
        Store { path: None, devices, settings, rest }
    }

    /// Settings written before the redesign hold the old defaults; move those to the new ones
    /// once (store.js uiV2). Returns whether anything changed.
    fn migrate_ui_v2(&mut self) -> bool {
        if self.rest.get("uiV2").and_then(Value::as_bool) == Some(true) {
            return false;
        }
        self.settings.remove("accent");
        self.settings.insert("trayMode".into(), json!("list"));
        self.rest.insert("uiV2".into(), json!(true));
        true
    }

    fn to_value(&self) -> Value {
        let mut root = Map::new();
        let devices: Map<String, Value> = self.devices.iter().map(|c| (c.id.clone(), c.to_value())).collect();
        root.insert("devices".into(), Value::Object(devices));
        root.insert("settings".into(), Value::Object(self.settings.clone()));
        for (k, v) in &self.rest {
            root.insert(k.clone(), v.clone());
        }
        Value::Object(root)
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let text = match serde_json::to_string_pretty(&self.to_value()) {
            Ok(t) => t,
            Err(_) => return,
        };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, text).is_ok() && fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }

    // ---- devices ----

    /// Every saved card, in order (store.js getDevices).
    pub fn devices(&self) -> Vec<Card> {
        self.devices.clone()
    }

    pub fn get(&self, id: &str) -> Option<Card> {
        self.devices.iter().find(|c| c.id == id).cloned()
    }

    /// store.js upsertDevice: change one card (created if missing) with `patch`; written only
    /// if something changed. Returns the card after the change.
    pub fn upsert(&mut self, id: &str, patch: impl FnOnce(&mut Card)) -> Card {
        let index = self.devices.iter().position(|c| c.id == id);
        let mut next = index.map(|i| self.devices[i].clone()).unwrap_or_else(|| Card::new(id));
        patch(&mut next);
        next.id = id.to_string();
        match index {
            Some(i) if self.devices[i] == next => {}
            Some(i) => {
                self.devices[i] = next.clone();
                self.save();
            }
            None => {
                self.devices.push(next.clone());
                self.save();
            }
        }
        next
    }

    /// store.js removeDevice.
    pub fn remove(&mut self, id: &str) {
        let before = self.devices.len();
        self.devices.retain(|c| c.id != id);
        if self.devices.len() != before {
            self.save();
        }
    }

    /// store.js mergeDevices: fold one card into another when they turn out to be the same device.
    pub fn merge(&mut self, keep_id: &str, drop_id: &str) {
        let (Some(keep), Some(drop)) = (self.get(keep_id), self.get(drop_id)) else { return };
        let newest = if drop.last_reading_at.unwrap_or(0.0) > keep.last_reading_at.unwrap_or(0.0) { &drop } else { &keep };
        let mut history = keep.history.clone();
        history.extend(drop.history.iter().copied());
        history.sort_by_key(|p| p.t); // stable, as JS Array.prototype.sort
        let mut links = keep.links.clone();
        links.push(crate::card::Link { id: drop.id.clone(), driver_id: drop.driver_id.clone(), profile: drop.profile.clone() });
        links.extend(drop.links.iter().cloned());
        let product = if keep.product.as_deref().unwrap_or("").contains('_') { drop.product.clone() } else { keep.product.clone() };
        let order = keep.order.unwrap_or(1e9).min(drop.order.unwrap_or(1e9));
        let merged = Card {
            custom_name: keep.custom_name.clone().filter(|s| !s.is_empty()).or_else(|| drop.custom_name.clone().filter(|s| !s.is_empty())),
            custom_icon: keep.custom_icon.clone().filter(|s| !s.is_empty()).or_else(|| drop.custom_icon.clone().filter(|s| !s.is_empty())),
            alert_threshold: keep.alert_threshold.or(drop.alert_threshold),
            product,
            identity: keep.identity.clone().filter(|s| !s.is_empty()).or_else(|| drop.identity.clone()),
            // JS `keep.deviceType || drop.deviceType || null`
            device_type: keep.device_type.clone().filter(|s| !s.is_empty()).or_else(|| drop.device_type.clone().filter(|s| !s.is_empty())),
            order: Some(order),
            hidden: keep.hidden && drop.hidden,
            last_reading: newest.last_reading,
            last_reading_at: newest.last_reading_at,
            bluetooth: newest.bluetooth,
            history,
            links,
            ..keep.clone()
        };
        if let Some(i) = self.devices.iter().position(|c| c.id == keep_id) {
            self.devices[i] = merged;
        }
        self.devices.retain(|c| c.id != drop_id);
        self.save();
    }

    /// store.js moveDevice: give a card another id, keeping everything set on it.
    pub fn move_device(&mut self, from_id: &str, to_id: &str, patch: impl FnOnce(&mut Card)) {
        if self.get(to_id).is_some() {
            return;
        }
        let Some(i) = self.devices.iter().position(|c| c.id == from_id) else { return };
        let mut card = self.devices[i].clone();
        patch(&mut card);
        card.id = to_id.to_string();
        self.devices.remove(i);
        self.devices.push(card);
        self.save();
    }

    /// store.js reorderDevices: a user-chosen order, as a per-card index.
    pub fn reorder(&mut self, ordered_ids: &[String]) -> Vec<Card> {
        for (i, id) in ordered_ids.iter().enumerate() {
            if let Some(c) = self.devices.iter_mut().find(|c| &c.id == id) {
                c.order = Some(i as f64);
            }
        }
        self.save();
        self.devices()
    }

    // ---- settings ----

    /// store.js getSettings: the saved settings over the defaults.
    pub fn settings(&self) -> Map<String, Value> {
        let mut all = default_settings();
        for (k, v) in &self.settings {
            all.insert(k.clone(), v.clone());
        }
        all
    }

    /// store.js getSetting.
    pub fn setting(&self, key: &str) -> Value {
        self.settings.get(key).cloned().or_else(|| default_settings().get(key).cloned()).unwrap_or(Value::Null)
    }

    pub fn setting_bool(&self, key: &str) -> bool {
        match self.setting(key) {
            Value::Bool(b) => b,
            Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
            Value::String(s) => !s.is_empty(),
            Value::Null => false,
            _ => true,
        }
    }

    pub fn setting_f64(&self, key: &str) -> Option<f64> {
        self.setting(key).as_f64()
    }

    pub fn setting_str(&self, key: &str) -> String {
        self.setting(key).as_str().unwrap_or("").to_string()
    }

    /// store.js setSettings: merge `patch` in; written only if something changed. Returns all
    /// settings after the change.
    pub fn set_settings(&mut self, patch: &Map<String, Value>) -> Map<String, Value> {
        let before = self.settings();
        let mut after = before.clone();
        for (k, v) in patch {
            after.insert(k.clone(), v.clone());
        }
        if after != before {
            self.settings = after.clone();
            self.save();
        }
        after
    }

    /// store.js getPollIntervalSec.
    pub fn poll_interval_sec(&self) -> f64 {
        self.setting_f64("pollIntervalSec").unwrap_or(60.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_migration_and_upsert() {
        let mut s = Store::in_memory(json!({ "settings": { "accent": "blue", "trayMode": "perDevice" } }));
        assert_eq!(s.setting_str("trayMode"), "list"); // uiV2 migration
        assert!(s.settings().get("accent").is_none());
        assert_eq!(s.poll_interval_sec(), 60.0);
        let c = s.upsert("1:2:", |c| c.product = Some("Mouse".into()));
        assert_eq!(c.id, "1:2:");
        assert_eq!(s.devices().len(), 1);
        let after = s.set_settings(json!({ "notifyThreshold": 30 }).as_object().unwrap());
        assert_eq!(after["notifyThreshold"], 30);
    }

    // test/store 'store: merging keeps the device type of either card'
    #[test]
    fn merge_keeps_the_device_type_of_either_card() {
        let mut s = Store::in_memory(json!({ "uiV2": true, "devices": {
            "cable-kb": { "id": "cable-kb", "product": "G913 TKL LIGHTSPEED Wireless RGB Mechanical Gaming Keyboard", "lastReadingAt": 2 },
            "recv-kb": { "id": "recv-kb", "product": "G913 TKL", "deviceType": "keyboard", "lastReadingAt": 1 }
        }}));
        s.merge("cable-kb", "recv-kb");
        assert_eq!(s.get("cable-kb").unwrap().device_type.as_deref(), Some("keyboard"));
        assert_eq!(s.get("cable-kb").unwrap().to_value()["deviceType"], "keyboard", "saved under the JS key");
    }

    #[test]
    fn merge_keeps_names_history_and_links() {
        let mut s = Store::in_memory(json!({ "uiV2": true, "devices": {
            "a": { "id": "a", "product": "MX_Master_4", "customName": "Mine", "order": 3, "lastReadingAt": 10,
                   "lastReading": { "capacity": 50, "charging": false }, "history": [{ "t": 5, "c": 50, "ch": 0 }] },
            "b": { "id": "b", "product": "MX Master 4", "driverId": "system", "order": 1, "lastReadingAt": 20,
                   "lastReading": { "capacity": 40, "charging": false }, "history": [{ "t": 1, "c": 60, "ch": 0 }] }
        }}));
        s.merge("a", "b");
        let a = s.get("a").unwrap();
        assert!(s.get("b").is_none());
        assert_eq!(a.custom_name.as_deref(), Some("Mine"));
        assert_eq!(a.product.as_deref(), Some("MX Master 4")); // the one without underscores
        assert_eq!(a.order, Some(1.0));
        assert_eq!(a.last_reading.unwrap().capacity, 40);
        assert_eq!(a.history.iter().map(|p| p.t).collect::<Vec<_>>(), vec![1, 5]);
        assert_eq!(a.links[0].id, "b");
        assert_eq!(a.links[0].driver_id.as_deref(), Some("system"));
    }
}
