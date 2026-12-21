//! Settings and saved devices, in the same JSON file format as the Electron app's electron-store
//! file (`{ devices: { id: card }, settings: {...}, uiV2: true }`), so the Rust app can take over a
//! user's devices, names, alert levels and history. Port of src/main/store.js.
//!
//! Kept in memory and written only when something changed (atomically: a temp file, flushed to the
//! disk, then a rename). Callers get copies, so changing what they got never changes the store
//! behind its back.
//!
//! Only a missing file starts empty. One that is there but can't be read or parsed is never written
//! over: it is set aside as `<name>.corrupt-<ms>`, and the last good copy (`<name>.bak`, refreshed at
//! each start and once a day) is used instead. [`Store::recovered`] says so, for the app to tell.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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

/// How many times, and how far apart, a file that is there but can't be read is tried again (a virus
/// scanner or a backup program can hold it for a moment).
const READ_TRIES: u32 = 6;
const READ_GAP: Duration = Duration::from_millis(250);
/// How old the last good copy may get while the app runs.
const BACKUP_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// A reading that says the same as the one before is written at most this often: the whole file is
/// written each time, and with the shortest poll interval that was every 10 s, all day.
const ROUTINE_SAVE_EVERY: Duration = Duration::from_secs(60);

/// Whether two states of a card differ only in what every reading changes: when it was, the
/// history that goes with it, the exact voltage and the count of failed reads.
fn routine_change(before: &Card, after: &Card) -> bool {
    let mut same = after.clone();
    same.last_reading_at = before.last_reading_at;
    same.history.clone_from(&before.history);
    same.failed_reads = before.failed_reads;
    if let (Some(now), Some(was)) = (&mut same.last_reading, &before.last_reading) {
        now.voltage_mv = was.voltage_mv;
    }
    before.last_reading_at.is_some() && same == *before
}

/// What [`Store::open`] did about a settings file it couldn't use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovered {
    /// The last good copy is in use.
    FromBackup,
    /// There was no good copy: everything starts over.
    Empty,
}

/// A settings file that couldn't be used.
enum Unusable {
    Missing,
    /// It is there, but reading it kept failing.
    Unreadable(io::Error),
    /// It was read, but it isn't a settings file (cut off, zeros after a power loss, ...).
    Damaged(String),
}

/// The settings object in `path`.
fn read_root(path: &Path, tries: u32) -> Result<Map<String, Value>, Unusable> {
    let mut tried = 0;
    let bytes = loop {
        match fs::read(path) {
            Ok(b) => break b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Unusable::Missing),
            Err(e) => {
                tried += 1;
                if tried >= tries {
                    return Err(Unusable::Unreadable(e));
                }
                std::thread::sleep(READ_GAP);
            }
        }
    };
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    match serde_json::from_slice(text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(Unusable::Damaged("not a settings object".into())),
        Err(e) => Err(Unusable::Damaged(e.to_string())),
    }
}

/// `path` with `suffix` after its whole name ("battery-hub.json" -> "battery-hub.json.bak").
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// Write `bytes` to `path` so that it holds either the old contents or all of the new, also after a
/// power loss: a temp file, flushed to the disk, then a rename over it.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = beside(path, ".tmp");
    let written = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Copy the settings file `from` to `to` (the Electron app's into the Rust app's folder): only a
/// whole, readable one, and never half of it.
pub fn import_file(from: &Path, to: &Path) -> Result<(), String> {
    match read_root(from, READ_TRIES) {
        Ok(_) => fs::read(from).and_then(|bytes| write_whole(to, &bytes)).map_err(|e| e.to_string()),
        Err(Unusable::Missing) => Err("it isn't there".into()),
        Err(Unusable::Unreadable(e)) => Err(format!("it can't be read: {e}")),
        Err(Unusable::Damaged(e)) => Err(format!("it is damaged: {e}")),
    }
}

/// Top-level key: the app that replaces the Electron one (not the beta beside it) has used this file.
const OWNED: &str = "rustApp";

/// Whether the file at `path` is the settings of the app that replaced the Electron one, and not
/// just what a beta tried once left behind.
pub fn is_owned(path: &Path) -> bool {
    read_root(path, READ_TRIES).is_ok_and(|root| root.contains_key(OWNED))
}

/// Adds the devices the settings file `from` has and `to` hasn't; everything in `to` stays as it
/// is. Returns how many.
pub fn add_missing_devices(from: &Path, to: &Path) -> Result<usize, String> {
    let read = |p: &Path| read_root(p, READ_TRIES).map_err(|_| format!("{} can't be used", p.display()));
    let (from, mut root) = (read(from)?, read(to)?);
    let theirs = from.get("devices").and_then(Value::as_object).cloned().unwrap_or_default();
    let ours = root.entry("devices").or_insert_with(|| json!({})).as_object_mut().ok_or("no device list")?;
    let mut linked: Vec<String> = Vec::new();
    for card in ours.values() {
        let links = card.get("links").and_then(Value::as_array).into_iter().flatten();
        linked.extend(links.filter_map(|l| l.get("id")?.as_str()).map(str::to_string));
    }
    let mut added = 0;
    for (id, card) in theirs {
        if !ours.contains_key(&id) && !linked.contains(&id) {
            ours.insert(id, card);
            added += 1;
        }
    }
    if added > 0 {
        let text = serde_json::to_string_pretty(&Value::Object(root)).map_err(|e| e.to_string())?;
        write_whole(to, text.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(added)
}

pub struct Store {
    path: Option<PathBuf>,
    /// The file in `path` couldn't be used and is still there: it is set aside before anything is
    /// written, and nothing is written until that worked.
    set_aside_first: bool,
    recovered: Option<Recovered>,
    /// When the last good copy was made (or tried) by this run.
    backed_up_at: Option<Instant>,
    /// Something changed that isn't in the file yet: readings that said nothing new, or a write that
    /// failed.
    unsaved: bool,
    /// When the file was last written (or tried).
    saved_at: Option<Instant>,
    /// In the file's order (JS object insertion order).
    devices: Vec<Card>,
    settings: Map<String, Value>,
    /// Top-level keys other than devices/settings (uiV2 and anything newer), kept as they were.
    rest: Map<String, Value>,
}

impl Store {
    /// Open the store file at `path` (created on the first change). A missing file starts empty;
    /// one that can't be used is kept aside and the last good copy taken (see the module docs).
    pub fn open(path: &Path) -> Self {
        let name = path.display();
        let (root, unusable) = match read_root(path, READ_TRIES) {
            Ok(root) => (Some(root), false),
            Err(Unusable::Missing) => (None, false),
            Err(Unusable::Unreadable(e)) => {
                crate::log::error(&format!("settings: {name} can't be read: {e}"));
                (None, true)
            }
            Err(Unusable::Damaged(e)) => {
                crate::log::error(&format!("settings: {name} is damaged: {e}"));
                (None, true)
            }
        };
        let good = root.is_some();
        let backup = if unusable { read_root(&beside(path, ".bak"), READ_TRIES).ok() } else { None };
        let recovered = unusable.then_some(if backup.is_some() { Recovered::FromBackup } else { Recovered::Empty });
        let mut store = Store::from_value(root.or(backup).map(Value::Object).unwrap_or(Value::Null));
        store.path = Some(path.to_path_buf());
        store.recovered = recovered;
        store.set_aside_first = unusable;
        if good {
            store.back_up();
        }
        if store.migrate_ui_v2() || unusable {
            store.save();
        }
        store
    }

    /// Whether [`Store::open`] couldn't use the settings file, and what it used instead.
    pub fn recovered(&self) -> Option<Recovered> {
        self.recovered
    }

    /// Keep the file as it is now as the last good copy.
    fn back_up(&mut self) {
        let Some(path) = &self.path else { return };
        self.backed_up_at = Some(Instant::now());
        let copied = read_root(path, 1).is_ok().then(|| fs::read(path).and_then(|bytes| write_whole(&beside(path, ".bak"), &bytes)));
        if let Some(Err(e)) = copied {
            crate::log::error(&format!("settings: no backup copy: {e}"));
        }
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
        Store { path: None, set_aside_first: false, recovered: None, backed_up_at: None, unsaved: false, saved_at: None, devices, settings, rest }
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

    /// This is the file of the app that replaces the Electron one now ([`is_owned`]).
    pub fn own(&mut self, version: &str) {
        if self.rest.get(OWNED).and_then(Value::as_str) != Some(version) {
            self.rest.insert(OWNED.into(), json!(version));
            self.save();
        }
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

    /// Write what routine readings changed, if the last write was long enough ago. The app also
    /// calls it on a clock, for the last reading of a device that then stays silent.
    pub fn save_if_due(&mut self) {
        if self.unsaved && self.saved_at.is_none_or(|at| at.elapsed() >= ROUTINE_SAVE_EVERY) {
            self.save();
        }
    }

    /// Write anything not written yet (the app is quitting).
    pub fn flush(&mut self) {
        if self.unsaved {
            self.save();
        }
    }

    fn save(&mut self) {
        let Some(path) = self.path.clone() else { return };
        self.saved_at = Some(Instant::now());
        self.unsaved = true; // until it worked
        let text = match serde_json::to_string_pretty(&self.to_value()) {
            Ok(t) => t,
            Err(e) => return crate::log::error(&format!("settings: not saved: {e}")),
        };
        if self.set_aside_first {
            let kept = beside(&path, &format!(".corrupt-{}", crate::notifier::now_ms()));
            match fs::rename(&path, &kept) {
                Ok(()) => crate::log::info(&format!("settings: the file that couldn't be used is kept as {}", kept.display())),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                // Still held by another program: try again at the next change, and write nothing now.
                Err(e) => return crate::log::error(&format!("settings: not saved, the old file can't be set aside: {e}")),
            }
            self.set_aside_first = false;
        } else if self.backed_up_at.is_some_and(|at| at.elapsed() >= BACKUP_EVERY) {
            self.back_up();
        }
        match write_whole(&path, text.as_bytes()) {
            Ok(()) => self.unsaved = false,
            Err(e) => crate::log::error(&format!("settings: not saved: {e}")),
        }
        self.backed_up_at.get_or_insert_with(Instant::now);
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
    /// if something changed, and later when it is only another reading that says the same. Returns
    /// the card after the change.
    pub fn upsert(&mut self, id: &str, patch: impl FnOnce(&mut Card)) -> Card {
        let index = self.devices.iter().position(|c| c.id == id);
        let mut next = index.map(|i| self.devices[i].clone()).unwrap_or_else(|| Card::new(id));
        patch(&mut next);
        next.id = id.to_string();
        match index {
            Some(i) if self.devices[i] == next => {}
            Some(i) => {
                let routine = routine_change(&self.devices[i], &next);
                self.devices[i] = next.clone();
                if routine {
                    self.unsaved = true;
                    self.save_if_due();
                } else {
                    self.save();
                }
            }
            None => {
                self.devices.push(next.clone());
                self.save();
            }
        }
        next
    }

    /// [`upsert`](Self::upsert) for a card that must exist already: one removed meanwhile stays
    /// removed (`None`) instead of coming back empty.
    pub fn update(&mut self, id: &str, patch: impl FnOnce(&mut Card)) -> Option<Card> {
        self.devices.iter().any(|c| c.id == id).then(|| self.upsert(id, patch))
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
        // Anything else than 10 s to a day is a damaged file (1e300 stopped the start).
        self.setting_f64("pollIntervalSec").filter(|s| s.is_finite()).unwrap_or(60.0).clamp(10.0, 86_400.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own under the temp folder, removed at the end.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("battery-hub-store-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        fn file(&self) -> PathBuf {
            self.0.join("battery-hub.json")
        }
        /// The files set aside, by content.
        fn set_aside(&self) -> Vec<Vec<u8>> {
            let mut found: Vec<PathBuf> = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().path()).collect();
            found.retain(|p| p.file_name().unwrap().to_string_lossy().starts_with("battery-hub.json.corrupt-"));
            found.iter().map(|p| fs::read(p).unwrap()).collect()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const GOOD: &str = r#"{"devices":{"1:2:":{"id":"1:2:","customName":"Mine"}},"settings":{"notifyThreshold":35},"uiV2":true}"#;

    #[test]
    fn a_missing_file_starts_empty_and_a_good_one_gets_a_backup() {
        let dir = TempDir::new("missing");
        let mut s = Store::open(&dir.file());
        assert_eq!(s.recovered(), None);
        assert!(s.devices().is_empty());
        s.upsert("1:2:", |c| c.custom_name = Some("Mine".into()));
        let s = Store::open(&dir.file());
        assert_eq!(s.get("1:2:").unwrap().custom_name.as_deref(), Some("Mine"));
        assert_eq!(fs::read(beside(&dir.file(), ".bak")).unwrap(), fs::read(dir.file()).unwrap());
        assert!(dir.set_aside().is_empty());
    }

    #[test]
    fn readings_that_say_the_same_are_written_once_a_minute_and_at_the_end() {
        let dir = TempDir::new("routine");
        let mut s = Store::open(&dir.file());
        let read = |s: &mut Store, at: i64, level: u8| {
            s.upsert("1:2:", |c| {
                c.last_reading = Some(crate::Reading::new(level, false).with_voltage(3700 + at as u32));
                c.last_reading_at = Some(at as f64);
                c.history.push(crate::card::HistPoint { t: at, c: level.into(), ch: 0, off: 0 });
            });
        };
        let saved_at = || Store::from_value(Value::Object(read_root(&dir.file(), 1).ok().unwrap())).get("1:2:").unwrap().last_reading_at;
        read(&mut s, 1, 50);
        assert_eq!(saved_at(), Some(1.0), "a new card is written at once");
        read(&mut s, 2, 50);
        s.save_if_due();
        assert_eq!(saved_at(), Some(1.0), "nothing new: not yet");
        assert_eq!(s.get("1:2:").unwrap().last_reading_at, Some(2.0), "but known");
        read(&mut s, 3, 49);
        assert_eq!(saved_at(), Some(3.0), "another level is written at once");
        read(&mut s, 4, 49);
        s.saved_at = Instant::now().checked_sub(ROUTINE_SAVE_EVERY);
        s.save_if_due();
        assert_eq!(saved_at(), Some(4.0), "a minute later");
        read(&mut s, 5, 49);
        s.set_settings(json!({ "notifyThreshold": 30 }).as_object().unwrap());
        assert_eq!(saved_at(), Some(5.0), "any other save has it too");
        read(&mut s, 6, 49);
        s.flush();
        assert_eq!(saved_at(), Some(6.0), "nothing is lost when the app quits");
        // away, back, renamed: at once
        s.upsert("1:2:", |c| c.last_error = Some("mouse is off".into()));
        assert!(!s.unsaved);
        s.upsert("1:2:", |c| c.custom_name = Some("Mine".into()));
        assert!(!s.unsaved);
    }

    #[test]
    fn a_damaged_file_is_kept_and_the_backup_is_used() {
        // cut off, zeros after a power loss, empty, and not an object
        for (i, bad) in [&GOOD.as_bytes()[..60], &[0u8; 200], b"", b"[]"].into_iter().enumerate() {
            let dir = TempDir::new(&format!("damaged-{i}"));
            fs::write(dir.file(), GOOD).unwrap();
            drop(Store::open(&dir.file()));
            fs::write(dir.file(), bad).unwrap();
            let s = Store::open(&dir.file());
            assert_eq!(s.recovered(), Some(Recovered::FromBackup));
            assert_eq!(s.get("1:2:").unwrap().custom_name.as_deref(), Some("Mine"));
            assert_eq!(s.setting_f64("notifyThreshold"), Some(35.0));
            assert_eq!(dir.set_aside(), [bad.to_vec()], "the damaged file is kept as it was");
            // and the next start is an ordinary one
            assert_eq!(Store::open(&dir.file()).recovered(), None);
            assert_eq!(Store::open(&dir.file()).get("1:2:").unwrap().custom_name.as_deref(), Some("Mine"));
        }
    }

    #[test]
    fn with_no_backup_a_damaged_file_starts_empty_but_is_still_kept() {
        let dir = TempDir::new("no-backup");
        fs::write(dir.file(), "{oops").unwrap();
        let s = Store::open(&dir.file());
        assert_eq!(s.recovered(), Some(Recovered::Empty));
        assert!(s.devices().is_empty());
        assert_eq!(dir.set_aside(), [b"{oops".to_vec()]);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_is_never_written_over() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TempDir::new("held");
        fs::write(dir.file(), GOOD).unwrap();
        drop(Store::open(&dir.file()));
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(dir.file()).unwrap();
        let mut s = Store::open(&dir.file());
        assert_eq!(s.recovered(), Some(Recovered::FromBackup));
        s.upsert("3:4:", |_| {}); // can't be saved yet
        drop(held);
        assert_eq!(fs::read_to_string(dir.file()).unwrap(), GOOD, "left alone while it was held");
        s.upsert("5:6:", |_| {});
        assert_eq!(dir.set_aside(), [GOOD.as_bytes().to_vec()]);
        assert_eq!(Store::open(&dir.file()).devices().len(), 3);
    }

    #[test]
    fn an_import_takes_only_a_whole_file() {
        let dir = TempDir::new("import");
        let (from, to) = (dir.0.join("electron.json"), dir.0.join("new").join("battery-hub.json"));
        assert!(import_file(&from, &to).is_err());
        fs::write(&from, &GOOD[..50]).unwrap();
        assert!(import_file(&from, &to).unwrap_err().contains("damaged"));
        assert!(!to.exists());
        fs::write(&from, GOOD).unwrap();
        import_file(&from, &to).unwrap();
        assert_eq!(fs::read_to_string(&to).unwrap(), GOOD);
    }

    #[test]
    fn an_owned_file_keeps_everything_and_gets_only_the_devices_it_lacks() {
        let dir = TempDir::new("owned");
        let theirs = dir.0.join("electron.json");
        std::fs::write(&theirs, r#"{"devices":{"1:2:":{"id":"1:2:","customName":"Old"},"3:4:":{"id":"3:4:"},"5:6:":{"id":"5:6:"}},"settings":{"notifyThreshold":10}}"#).unwrap();
        std::fs::write(dir.file(), r#"{"devices":{"1:2:":{"id":"1:2:","customName":"Mine","links":[{"id":"5:6:"}]}},"settings":{"notifyThreshold":35},"uiV2":true}"#).unwrap();
        assert!(!is_owned(&dir.file()));
        Store::open(&dir.file()).own("3.0.0");
        assert!(is_owned(&dir.file()));
        assert_eq!(add_missing_devices(&theirs, &dir.file()), Ok(1), "3:4: is new, 5:6: is a link of a card already");
        let s = Store::open(&dir.file());
        assert_eq!(s.get("1:2:").unwrap().custom_name.as_deref(), Some("Mine"));
        assert!(s.get("3:4:").is_some() && s.get("5:6:").is_none());
        assert_eq!(s.setting_f64("notifyThreshold"), Some(35.0));
        assert!(is_owned(&dir.file()));
        assert_eq!(add_missing_devices(&theirs, &dir.file()), Ok(0));
        assert!(add_missing_devices(&dir.0.join("none.json"), &dir.file()).is_err());
    }

    #[test]
    fn an_update_never_brings_a_removed_card_back() {
        let dir = TempDir::new("update");
        let mut s = Store::open(&dir.file());
        s.upsert("1:2:", |c| c.product = Some("Mouse".into()));
        assert_eq!(s.update("1:2:", |c| c.failed_reads = 2).unwrap().failed_reads, 2);
        s.remove("1:2:");
        assert!(s.update("1:2:", |c| c.online = Some(false)).is_none());
        assert!(s.devices().is_empty());
    }

    #[test]
    fn defaults_migration_and_upsert() {
        let mut s = Store::in_memory(json!({ "settings": { "accent": "blue", "trayMode": "perDevice" } }));
        assert_eq!(s.setting_str("trayMode"), "list"); // uiV2 migration
        assert!(s.settings().get("accent").is_none());
        assert_eq!(s.poll_interval_sec(), 60.0);
        for (saved, used) in [(1e300, 86_400.0), (-5.0, 10.0), (0.0, 10.0), (3600.0, 3600.0)] {
            s.set_settings(json!({ "pollIntervalSec": saved }).as_object().unwrap());
            assert_eq!(s.poll_interval_sec(), used);
        }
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
