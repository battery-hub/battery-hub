//! AirPods Max and Beats headphones (issues #452, #286) get no level in Windows and have no Battery
//! Service, but they send Apple's "proximity pairing" status (Apple data, type 07) all the time, the
//! one an iPhone's battery pop-up shows. This listens for it (passively: nothing is sent) while such
//! a headset is connected and lists it under its classic MAC. The level comes in steps of 10 %.
//! Matched to the paired headset by its model, which is the PID Windows gives it
//! (`_VID&0001004C_PID&201F`), and the strongest signal: the broadcast address is random. Read the
//! same way by AirPodsDesktop, OpenPods, LibrePods and the furiousMAC Continuity dissector. Not
//! confirmed on hardware.
//!
//! Port of the Apple part of batteries/BleBatteries.cs (upgrade-electron eef765b): `AppleTargets`,
//! `ListenApple`, `AppleLevel`, and the end of `Main` that lists them. [`read`] runs after the Battery
//! Service read in [`read_ble`](super::read_ble).

#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;

use super::ble::Failed;
use super::Found;

/// Apple's Bluetooth company id (`md.CompanyId != 0x004C`).
const APPLE: u16 = 0x004C;
/// A proximity pairing message's length: `07 19` and 25 bytes.
const MESSAGE_LEN: usize = 27;
/// Headsets with one battery field: AirPods Max (Lightning, USB-C x2), Beats Studio3, Solo3, BeatsX,
/// Powerbeats3 (`SINGLE`).
const SINGLE: [u16; 7] = [0x200A, 0x201F, 0x202D, 0x2009, 0x2006, 0x2005, 0x2003];
/// Weaker than this is left out (`rssi < -80`).
const MIN_RSSI: i16 = -80;
/// The signal strength Windows gives when it has none (`rssi == -127`).
const NO_RSSI: i16 = -127;
/// A target's signal before anything was heard (`Rssi = -999`).
const NOT_HEARD: i16 = -999;
/// How long `ListenApple` listens at most.
const LISTEN_FOR: Duration = Duration::from_secs(6);
/// Once every target has been heard, it listens this much longer for a stronger signal.
const SETTLE: Duration = Duration::from_millis(1500);
/// How often the listening loop looks.
const POLL: Duration = Duration::from_millis(50);

/// An Apple classic service node: `..._VID&0001004C_PID&<model>\...&<mac>_C...` (`AppleTargets`).
static SERVICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)_VID&0001004C_PID&([0-9A-F]{4})\\.*&([0-9A-F]{12})_C[0-9A-F]+$").expect("valid regex")
});

/// The headset address (upper case) and model (the PID Windows gives it) of an Apple classic service
/// node id, from `AppleTargets`' BTHENUM list.
fn service_model(id: &str) -> Option<(String, u16)> {
    let c = SERVICE.captures(id)?;
    let model = u16::from_str_radix(&c[1], 16).ok()?;
    Some((c[2].to_ascii_uppercase(), model))
}

/// One of the single-battery headsets (`Array.IndexOf(SINGLE, model) >= 0`).
fn is_single(model: u16) -> bool {
    SINGLE.contains(&model)
}

/// `Family(model)`: the two USB-C AirPods Max ids are one model.
fn family(model: u16) -> u16 {
    if model == 0x202D {
        0x201F
    } else {
        model
    }
}

/// The model of a proximity pairing message: `d[3] | d[4] << 8`.
fn model_of(d: &[u8]) -> u16 {
    u16::from(d[3]) | (u16::from(d[4]) << 8)
}

/// `AppleLevel(d)`: `07 19 <prefix> <model lo hi> <status> <battery nibbles> <charging bits | case> ..`:
/// the level in tenths (0 = under 10 %, 10 = full, 15 = unknown) as a percentage, and whether it
/// charges; `None` for anything else.
fn apple_level(d: &[u8]) -> Option<(u8, bool)> {
    if d.len() != MESSAGE_LEN || d[0] != 0x07 || d[1] != 0x19 {
        return None;
    }
    if !is_single(model_of(d)) {
        return None;
    }
    let (mut n, mut charging) = (d[6] & 0x0F, 0x10);
    // The other side's field, as AirPodsDesktop falls back. That field is unused (0) on these
    // headsets (the captured AirPods Max), so a 0 there is no level, not "under 10 %".
    if n == 0x0F {
        n = d[6] >> 4;
        charging = 0x20;
        if n == 0 {
            return None;
        }
    }
    if n > 10 {
        return None;
    }
    Some((if n == 0 { 5 } else { n * 10 }, (d[7] & charging) != 0))
}

/// `AppleTargets`' link check on the headset's device node: no CONNECTED property, or 0, is not
/// connected (unlike the Windows scan, where an absent one counts as connected). A present but empty
/// value made the C# throw (`connected[0]`), which ended the whole Apple read: `Err`.
fn connected(value: Option<&[u8]>) -> Result<bool, Failed> {
    match value {
        None => Ok(false),
        Some([]) => Err(Failed),
        Some([first, ..]) => Ok(*first != 0),
    }
}

/// The handler's first test (`rssi == -127 || rssi < -80` returns).
fn strong_enough(rssi: i16) -> bool {
    rssi != NO_RSSI && rssi >= MIN_RSSI
}

/// A manufacturer data entry worth reading: Apple's, 27 bytes.
fn wanted(company: u16, len: usize) -> bool {
    company == APPLE && len == MESSAGE_LEN
}

/// C# `AppleTarget`: a connected headset and the strongest message heard for its model.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    /// Its classic address, upper case: the id is `ble:<mac>`.
    mac: String,
    model: u16,
    name: String,
    best: Option<Vec<u8>>,
    rssi: i16,
}

impl Target {
    fn new(mac: String, model: u16, name: String) -> Self {
        Target { mac, model, name, best: None, rssi: NOT_HEARD }
    }
}

/// The end of `AppleTargets`: "Two connected headsets of one model can't be told apart: skip
/// both", as the C# did it: `targets.RemoveAll(t => targets.FindAll(o => Family(o.Model) ==
/// Family(t.Model)).Count > 1)`, which counts over the list while `RemoveAll` is moving the kept
/// ones down (see [`remove_all`]). So when a kept headset of another model sits between two of one
/// model, the second of those stays: AirPods Max, Studio3, AirPods Max keeps the Studio3 and the
/// second AirPods Max (checked with the Windows csc), and `ListenApple` then gives it the strongest
/// AirPods Max message, which may be the other one's. Kept as the C# does it; should
/// `AppleTargets` count the models first (as its comment means), this becomes a plain count over
/// the list as it was.
fn drop_ambiguous(mut targets: Vec<Target>) -> Vec<Target> {
    remove_all(&mut targets, |list, t| list.iter().filter(|o| family(o.model) == family(t.model)).count() > 1);
    targets
}

/// .NET `List<T>.RemoveAll(match)` step by step, for a `match` that looks at the list itself: it
/// finds the first item to remove, then copies each kept item after it down into the next free
/// slot, and only shortens the list at the end. `match` is shown the whole list as it is at that
/// moment, the copies (and the stale items they came from) included.
fn remove_all<T: Clone>(items: &mut Vec<T>, matches: impl Fn(&[T], &T) -> bool) {
    let mut free = 0;
    while free < items.len() && !matches(items, &items[free]) {
        free += 1;
    }
    if free >= items.len() {
        return;
    }
    let mut current = free + 1;
    while current < items.len() {
        while current < items.len() && matches(items, &items[current]) {
            current += 1;
        }
        if current < items.len() {
            items[free] = items[current].clone();
            free += 1;
            current += 1;
        }
    }
    items.truncate(free);
}

/// The headsets `Main` listens for: `AppleTargets`' list without two of one model
/// ([`drop_ambiguous`]), then, with `--only`, just those MACs (`apple.RemoveAll(t =>
/// !only.Contains(t.Mac))`). In that order: a headset asked for whose twin is connected too is
/// still left out.
fn chosen(targets: Vec<Target>, only: Option<&HashSet<String>>) -> Vec<Target> {
    let mut targets = drop_ambiguous(targets);
    if let Some(only) = only {
        targets.retain(|t| only.contains(&t.mac));
    }
    targets
}

/// What `ListenApple`'s `Received` handler shares with its loop (under `gate`).
#[derive(Debug, Default)]
struct Listening {
    targets: Vec<Target>,
    /// When every target had first been heard (`allSeenAt`).
    all_heard_at: Option<Instant>,
}

impl Listening {
    /// The `Received` handler for one manufacturer data entry of an advertisement heard at `rssi`:
    /// an Apple proximity pairing message with a level becomes the best of each target of its model
    /// family it is stronger than (a tie keeps the first).
    fn hear(&mut self, rssi: i16, company: u16, data: &[u8], now: Instant) {
        if !strong_enough(rssi) || !wanted(company, data.len()) || apple_level(data).is_none() {
            return;
        }
        let model = model_of(data);
        for t in &mut self.targets {
            if family(t.model) != family(model) || rssi <= t.rssi {
                continue;
            }
            t.best = Some(data.to_vec());
            t.rssi = rssi;
        }
        if self.all_heard_at.is_none() && self.targets.iter().all(|t| t.best.is_some()) {
            self.all_heard_at = Some(now);
        }
    }

    /// The loop's early end: every target heard more than 1.5 s ago.
    fn settled(&self, now: Instant) -> bool {
        self.all_heard_at.is_some_and(|at| now.saturating_duration_since(at) > SETTLE)
    }
}

/// The end of `Main`: each target heard with a level, as `ble:<classic MAC>` with whether it
/// charges, unless that address is in `seen` already (an LE device of the same address).
fn entries(targets: Vec<Target>, seen: &mut HashSet<String>) -> Vec<Found> {
    targets
        .into_iter()
        .filter_map(|t| {
            let (capacity, charging) = t.best.as_deref().and_then(apple_level)?;
            if !seen.insert(t.mac.clone()) {
                return None;
            }
            Some(Found {
                id: format!("ble:{}", t.mac),
                name: t.name,
                kind: "bluetooth".into(),
                capacity,
                connected: true,
                device_type: None,
                charging: Some(charging),
            })
        })
        .collect()
}

/// The Apple part of BleBatteries.cs `Main`, after the Battery Service read: the connected Apple
/// and Beats headsets Windows has no level for (whatever `all` says: the C# always skipped those),
/// limited to `only` (their classic MACs) when given, heard for up to 6 s. `seen` holds the LE
/// addresses already gone through; a headset's address is added once listed. Anything failing on
/// the way lists none of them, as the C#'s `try` around it did.
#[cfg(windows)]
pub(super) fn read(only: Option<&HashSet<String>>, seen: &mut HashSet<String>) -> Vec<Found> {
    let Ok(targets) = winrt::targets() else { return Vec::new() };
    let mut targets = chosen(targets, only);
    if !targets.is_empty() && winrt::listen(&mut targets).is_err() {
        return Vec::new();
    }
    entries(targets, seen)
}

#[cfg(windows)]
mod winrt {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::thread;
    use std::time::Instant;

    use windows::Devices::Bluetooth::Advertisement::{
        BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher, BluetoothLEAdvertisementWatcherStatus,
        BluetoothLEScanningMode,
    };
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::Streams::DataReader;

    use super::super::ble::{enumerator_ids, Defer, Failed};
    use super::super::devnode::{ids, locate, property, text, BATTERY, BLUETOOTH_CLASS, CONNECTED, NAME};
    use super::super::scan::classic_mac;
    use super::{connected, is_single, service_model, strong_enough, wanted, Listening, Target, LISTEN_FOR, POLL};

    fn lock(shared: &Mutex<Listening>) -> MutexGuard<'_, Listening> {
        shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `AppleTargets()` up to its `RemoveAll`: the connected Apple classic headsets (by MAC), from
    /// their service nodes' ids, with a name from their device node. Only single-battery models,
    /// only those Windows has no level for; [`chosen`](super::chosen) then drops two of one model.
    pub(super) fn targets() -> Result<Vec<Target>, Failed> {
        let mut models = HashMap::new();
        for id in enumerator_ids("BTHENUM") {
            if let Some((mac, model)) = service_model(&id) {
                models.insert(mac, model);
            }
        }
        if models.is_empty() {
            return Ok(Vec::new());
        }
        let mut targets = Vec::new();
        for id in ids(BLUETOOTH_CLASS) {
            let Some(mac) = classic_mac(&id.text) else { continue };
            let Some(&model) = models.get(&mac) else { continue };
            if !is_single(model) {
                continue;
            }
            let Some(node) = locate(&id) else { continue };
            if property(node, &BATTERY).is_some() {
                continue; // Windows has a level: read_windows lists it
            }
            if !connected(property(node, &CONNECTED).as_deref())? {
                continue;
            }
            let name = text(property(node, &NAME)).unwrap_or_else(|| "Bluetooth headset".into());
            targets.push(Target::new(mac, model, name));
        }
        Ok(targets)
    }

    /// `ListenApple(targets)`: a passive advertisement watcher (nothing is sent) for up to 6 s, or
    /// until 1.5 s after every target was heard, or until Windows aborts it; each target keeps the
    /// strongest message of its model. The C# stopped the watcher at the end and never removed its
    /// handler (its process ended right after); here the watcher is stopped and the handler removed
    /// on every path, failures included.
    pub(super) fn listen(targets: &mut Vec<Target>) -> Result<(), Failed> {
        let shared = Arc::new(Mutex::new(Listening { targets: std::mem::take(targets), all_heard_at: None }));
        let result = watch(&shared);
        *targets = std::mem::take(&mut lock(&shared).targets);
        result
    }

    fn watch(shared: &Arc<Mutex<Listening>>) -> Result<(), Failed> {
        let watcher = BluetoothLEAdvertisementWatcher::new()?;
        watcher.SetScanningMode(BluetoothLEScanningMode::Passive)?;
        let heard = Arc::clone(shared);
        let handler = TypedEventHandler::<BluetoothLEAdvertisementWatcher, BluetoothLEAdvertisementReceivedEventArgs>::new(
            move |_, args| {
                if let Some(args) = args.as_ref() {
                    received(&heard, args)?;
                }
                Ok(())
            },
        );
        let token = watcher.Received(&handler)?;
        let _remove_handler = Defer(|| {
            let _ = watcher.RemoveReceived(token);
        });
        watcher.Start()?;
        let _stop = Defer(|| {
            let _ = watcher.Stop();
        });
        let end = Instant::now() + LISTEN_FOR;
        while Instant::now() < end && watcher.Status()? != BluetoothLEAdvertisementWatcherStatus::Aborted {
            if lock(shared).settled(Instant::now()) {
                break;
            }
            thread::sleep(POLL);
        }
        Ok(())
    }

    /// The `Received` handler: Apple's 27-byte manufacturer data from a strong enough signal.
    fn received(shared: &Mutex<Listening>, args: &BluetoothLEAdvertisementReceivedEventArgs) -> windows::core::Result<()> {
        let rssi = args.RawSignalStrengthInDBm()?;
        if !strong_enough(rssi) {
            return Ok(());
        }
        let entries = args.Advertisement()?.ManufacturerData()?;
        for i in 0..entries.Size()? {
            let entry = entries.GetAt(i)?;
            let company = entry.CompanyId()?;
            let data = entry.Data()?;
            let len = data.Length()? as usize;
            if !wanted(company, len) {
                continue;
            }
            let mut d = vec![0u8; len];
            DataReader::FromBuffer(&data)?.ReadBytes(&mut d)?;
            lock(shared).hear(rssi, company, &d, Instant::now());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AIRPODS_MAX: &str = r"BTHENUM\{0000110e-0000-1000-8000-00805f9b34fb}_VID&0001004C_PID&201F\8&39064831&0&10B588990047_C00000000";

    /// A proximity pairing message of `model` with battery byte `battery` and flags byte `flags`.
    fn message(model: u16, battery: u8, flags: u8) -> Vec<u8> {
        let mut d = vec![0u8; MESSAGE_LEN];
        d[0] = 0x07;
        d[1] = 0x19;
        d[2] = 0x01;
        d[3] = model as u8;
        d[4] = (model >> 8) as u8;
        d[5] = 0x55;
        d[6] = battery;
        d[7] = flags;
        d
    }

    fn target(mac: &str, model: u16) -> Target {
        Target::new(mac.into(), model, format!("Headset {mac}"))
    }

    #[test]
    fn apple_service_nodes_give_address_and_model() {
        assert_eq!(service_model(AIRPODS_MAX), Some(("10B588990047".into(), 0x201F)));
        // any case, as RegexOptions.IgnoreCase
        let lower = r"bthenum\{0000111e-0000-1000-8000-00805f9b34fb}_vid&0001004c_pid&200a\7&2d9b7f5&0&d228599c0140_c00000000";
        assert_eq!(service_model(lower), Some(("D228599C0140".into(), 0x200A)));
        // the address is the last one before _C..., at the end
        let more = r"BTHENUM\{0000110b-0000-1000-8000-00805f9b34fb}_VID&0001004C_PID&2009\8&aa&0&112233445566&0&10B588990047_C00000000";
        assert_eq!(service_model(more), Some(("10B588990047".into(), 0x2009)));
        // other vendors, device nodes, LE nodes and a tail after _C... are not Apple service nodes
        assert_eq!(service_model(r"BTHENUM\{0000110e-0000-1000-8000-00805f9b34fb}_VID&000205AC_PID&201F\8&3&0&10B588990047_C00000000"), None);
        assert_eq!(service_model(r"BTHENUM\DEV_10B588990047\8&39064831&0&BLUETOOTHDEVICE_10B588990047"), None);
        assert_eq!(service_model(r"BTHENUM\{0000111e-0000-1000-8000-00805f9b34fb}_LOCALMFG&0002\7&2d9b7f5&0&d228599c0140_C00000000"), None);
        assert_eq!(service_model(&format!(r"{AIRPODS_MAX}\x")), None);
        assert_eq!(service_model(r"BTHENUM\{0000110e}_VID&0001004C_PID&201\8&3&0&10B588990047_C00000000"), None);
    }

    #[test]
    fn only_single_battery_models_and_their_families() {
        for model in [0x200A, 0x201F, 0x202D, 0x2009, 0x2006, 0x2005, 0x2003] {
            assert!(is_single(model), "{model:04x}");
        }
        // AirPods (two buds and a case) and anything else are not
        for model in [0x2002, 0x200E, 0x2014, 0x2013, 0x0000] {
            assert!(!is_single(model), "{model:04x}");
        }
        assert_eq!(family(0x202D), 0x201F); // the two USB-C AirPods Max
        assert_eq!(family(0x201F), 0x201F);
        assert_eq!(family(0x200A), 0x200A); // the Lightning one is its own
        assert_eq!(family(0x2009), 0x2009);
    }

    #[test]
    fn the_level_is_in_tenths_with_its_charging_bit() {
        assert_eq!(apple_level(&message(0x201F, 0x07, 0x00)), Some((70, false)));
        assert_eq!(apple_level(&message(0x201F, 0x0A, 0x10)), Some((100, true)));
        assert_eq!(apple_level(&message(0x2009, 0x03, 0x20)), Some((30, false))); // 0x20 is the other side's bit
        assert_eq!(apple_level(&message(0x200A, 0x00, 0x00)), Some((5, false))); // under 10 %
        assert_eq!(apple_level(&message(0x202D, 0xA5, 0x10)), Some((50, true))); // only the low nibble
        assert_eq!(apple_level(&message(0x201F, 0x0B, 0x00)), None); // over 10
        assert_eq!(apple_level(&message(0x201F, 0x0E, 0x00)), None);
    }

    #[test]
    fn an_unknown_level_falls_back_to_the_other_field() {
        assert_eq!(apple_level(&message(0x201F, 0x8F, 0x20)), Some((80, true)));
        assert_eq!(apple_level(&message(0x201F, 0x8F, 0x10)), Some((80, false))); // now 0x20 is the bit
        assert_eq!(apple_level(&message(0x201F, 0xAF, 0x00)), Some((100, false)));
        assert_eq!(apple_level(&message(0x201F, 0x0F, 0x30)), None); // unused there: no level, not 5 %
        assert_eq!(apple_level(&message(0x201F, 0xFF, 0x00)), None); // unknown both sides
        assert_eq!(apple_level(&message(0x201F, 0xBF, 0x00)), None); // over 10
    }

    #[test]
    fn only_proximity_pairing_messages_of_single_battery_models_count() {
        assert_eq!(apple_level(&message(0x2002, 0x07, 0x00)), None); // AirPods: buds and case
        let mut d = message(0x201F, 0x07, 0x00);
        d[0] = 0x10; // another Apple message type
        assert_eq!(apple_level(&d), None);
        let mut d = message(0x201F, 0x07, 0x00);
        d[1] = 0x18;
        assert_eq!(apple_level(&d), None);
        let d = message(0x201F, 0x07, 0x00);
        assert_eq!(apple_level(&d[..26]), None);
        assert_eq!(apple_level(&[d.as_slice(), &[0]].concat()), None);
        assert_eq!(apple_level(&[]), None);
    }

    #[test]
    fn link_state_of_the_headset() {
        assert_eq!(connected(None), Ok(false)); // no property: not connected (the scan says the opposite)
        assert_eq!(connected(Some(&[0x00])), Ok(false));
        assert_eq!(connected(Some(&[0xFF])), Ok(true));
        assert_eq!(connected(Some(&[0x01, 0x00])), Ok(true));
        assert_eq!(connected(Some(&[])), Err(Failed)); // C# threw: no Apple headsets at all
    }

    fn macs(targets: Vec<Target>) -> Vec<String> {
        targets.into_iter().map(|t| t.mac).collect()
    }

    fn kept(targets: &[(&str, u16)]) -> Vec<String> {
        macs(drop_ambiguous(targets.iter().map(|&(mac, model)| target(mac, model)).collect()))
    }

    #[test]
    fn two_connected_headsets_of_one_model_are_both_skipped() {
        // 202D counts as 201F; the Lightning AirPods Max is its own
        assert_eq!(kept(&[("A", 0x201F), ("B", 0x202D), ("C", 0x2009), ("D", 0x200A)]), ["C", "D"]);
        assert!(kept(&[("A", 0x2009), ("B", 0x2009)]).is_empty());
        assert!(kept(&[("A", 0x2009), ("B", 0x2009), ("C", 0x2009)]).is_empty());
        assert_eq!(kept(&[("A", 0x2009)]), ["A"]);
        assert_eq!(kept(&[("A", 0x2009), ("B", 0x2006)]), ["A", "B"]);
        assert!(kept(&[]).is_empty());
    }

    #[test]
    fn skipping_twins_counts_like_the_csharp_remove_all() {
        // Each list as the C#'s `targets.RemoveAll(t => targets.FindAll(..).Count > 1)` left it,
        // compiled and run with the Windows csc: a kept headset of another model moved down over
        // the first of two hides it from the count, so the second stays.
        assert_eq!(kept(&[("A", 0x201F), ("C", 0x2009), ("B", 0x202D)]), ["C", "B"]);
        assert_eq!(kept(&[("C", 0x2009), ("A", 0x201F), ("D", 0x200A), ("B", 0x201F)]), ["C", "D", "B"]);
        assert_eq!(kept(&[("A", 0x201F), ("C", 0x2009), ("D", 0x200A), ("B", 0x202D), ("E", 0x201F)]), ["C", "D"]);
        assert!(kept(&[("A", 0x201F), ("C", 0x2009), ("B", 0x202D), ("D", 0x2009)]).is_empty());
    }

    #[test]
    fn remove_all_keeps_the_order_and_stops_early_when_nothing_matches() {
        let mut items = vec![1, 2, 3, 4, 5, 6];
        remove_all(&mut items, |_, &x| x % 2 == 0);
        assert_eq!(items, [1, 3, 5]);
        let mut items = vec![1, 3];
        remove_all(&mut items, |_, _| false);
        assert_eq!(items, [1, 3]);
        let mut items = vec![1, 3];
        remove_all(&mut items, |_, _| true);
        assert!(items.is_empty());
    }

    #[test]
    fn twins_are_skipped_before_only_picks_the_asked_for_headsets() {
        let only = |macs: &[&str]| -> HashSet<String> { macs.iter().map(|m| m.to_string()).collect() };
        // A was asked for, but its twin B is connected too: neither is listed
        let twins = vec![target("A", 0x201F), target("B", 0x202D)];
        assert!(chosen(twins, Some(&only(&["A"]))).is_empty());
        let mixed = vec![target("A", 0x201F), target("C", 0x2009)];
        assert_eq!(macs(chosen(mixed.clone(), Some(&only(&["C"])))), ["C"]);
        assert_eq!(macs(chosen(mixed.clone(), None)), ["A", "C"]);
        assert!(chosen(mixed, Some(&HashSet::new())).is_empty());
    }

    #[test]
    fn weak_signals_and_other_data_are_not_heard() {
        let now = Instant::now();
        let mut l = Listening { targets: vec![target("A", 0x201F)], all_heard_at: None };
        let m = message(0x201F, 0x07, 0x00);
        l.hear(-81, APPLE, &m, now); // too far
        l.hear(NO_RSSI, APPLE, &m, now);
        l.hear(-50, 0x0006, &m, now); // not Apple's company id
        l.hear(-50, APPLE, &m[..26], now); // not 27 bytes
        l.hear(-50, APPLE, &message(0x201F, 0x0F, 0x00), now); // no level
        l.hear(-50, APPLE, &message(0x2002, 0x07, 0x00), now); // not a single-battery model
        l.hear(-50, APPLE, &message(0x2009, 0x07, 0x00), now); // another model
        assert_eq!(l.targets[0].best, None);
        assert_eq!(l.targets[0].rssi, NOT_HEARD);
        assert_eq!(l.all_heard_at, None);
        l.hear(-80, APPLE, &m, now); // -80 is still near enough
        assert_eq!(l.targets[0].best.as_deref(), Some(m.as_slice()));
        assert_eq!(l.targets[0].rssi, -80);
    }

    #[test]
    fn each_target_keeps_the_strongest_message_of_its_family() {
        let start = Instant::now();
        let mut l = Listening { targets: vec![target("MAX", 0x202D), target("STUDIO", 0x2009)], all_heard_at: None };
        let near = message(0x201F, 0x05, 0x00); // a USB-C AirPods Max (201F) nearby: counts for 202D
        let far = message(0x201F, 0x09, 0x10); // another one further away
        l.hear(-70, APPLE, &far, start);
        l.hear(-40, APPLE, &near, start);
        l.hear(-60, APPLE, &far, start); // weaker than the best: kept out
        l.hear(-40, APPLE, &far, start); // as strong: the first stays
        assert_eq!(l.targets[0].best.as_deref(), Some(near.as_slice()));
        assert_eq!(l.targets[0].rssi, -40);
        assert_eq!(l.all_heard_at, None); // the Studio3 not yet
        assert!(!l.settled(start + Duration::from_secs(5)));
        let studio = message(0x2009, 0x03, 0x10);
        let heard_at = start + Duration::from_secs(1);
        l.hear(-75, APPLE, &studio, heard_at);
        assert_eq!(l.all_heard_at, Some(heard_at));
        l.hear(-55, APPLE, &studio, heard_at + Duration::from_secs(1));
        assert_eq!(l.all_heard_at, Some(heard_at)); // set once
        assert_eq!(l.targets[1].rssi, -55);
        // listening ends 1.5 s after all were heard
        assert!(!l.settled(heard_at + Duration::from_millis(1500)));
        assert!(l.settled(heard_at + Duration::from_millis(1501)));
    }

    #[test]
    fn heard_headsets_are_listed_under_their_classic_mac() {
        let mut heard = target("10B588990047", 0x201F);
        heard.best = Some(message(0x201F, 0x06, 0x10));
        heard.name = "Alex's AirPods Max".into();
        let mut already = target("D228599C0140", 0x2009);
        already.best = Some(message(0x2009, 0x04, 0x00));
        let silent = target("112233445566", 0x2006);
        let mut seen: HashSet<String> = ["D228599C0140".to_string()].into();
        let list = entries(vec![heard, already, silent], &mut seen);
        assert_eq!(
            list,
            [Found {
                id: "ble:10B588990047".into(),
                name: "Alex's AirPods Max".into(),
                kind: "bluetooth".into(),
                capacity: 60,
                connected: true,
                device_type: None,
                charging: Some(true),
            }]
        );
        assert!(seen.contains("10B588990047"));
        assert!(!seen.contains("112233445566")); // nothing heard: not added
        assert_eq!(
            serde_json::to_string(&list[0]).unwrap(),
            r#"{"id":"ble:10B588990047","name":"Alex's AirPods Max","kind":"bluetooth","capacity":60,"connected":true,"charging":true}"#
        );
    }
}
