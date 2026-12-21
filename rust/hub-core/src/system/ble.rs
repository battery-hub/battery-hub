//! Bluetooth LE devices whose battery Windows doesn't show (issues #237, #240, #218): many mice
//! have the standard Battery Service (0x180F) but Windows never copies its level onto the device.
//! This reads it directly, read-only: paired devices only, no exclusive access, the way BlueGauge
//! does. Port of batteries/BleBatteries.cs, the program system-batteries.js ran.
//!
//! A device without the Battery Service, or asleep, is left out. Each WinRT call is waited for
//! with a timeout of its own (3 s, 5 s for the service lookup), and the whole run stops starting
//! new devices after 45 s: devices that are paired but away take seconds each.
//!
//! Two more readers run in the same pass, as in the C#: an XP-Pen tablet (issue #329) whose
//! Battery Service gave nothing is asked through XP-Pen's own service ([`xppen`](super::xppen),
//! 7ec2315), and after the LE devices, connected AirPods Max and Beats headphones (issues #452,
//! #286) are heard from Apple's proximity pairing broadcast ([`apple`](super::apple), eef765b).
//! Both list a charging state as well.

#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashSet;
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

use regex::Regex;

use super::Found;

/// The app gave the helper 60 s; it stopped at 45 s so what was read still got printed.
const STOP_AFTER: Duration = Duration::from_secs(45);
/// How often a pending WinRT operation is checked.
const POLL: Duration = Duration::from_millis(10);
const DEVICE_TIMEOUT_MS: u64 = 3000;
const SERVICES_TIMEOUT_MS: u64 = 5000;
const CHARACTERISTICS_TIMEOUT_MS: u64 = 3000;
const READ_TIMEOUT_MS: u64 = 3000;

/// `Windows.Foundation.AsyncStatus` values.
const STARTED: i32 = 0;
const COMPLETED: i32 = 1;

/// An LE device node: `BTHLE\DEV_<mac>\...`.
static LE_DEVICE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^BTHLE\\DEV_([0-9A-F]{12})\\").expect("valid regex"));

/// The address of an LE device node, upper case.
fn le_mac(id: &str) -> Option<String> {
    LE_DEVICE.captures(id).map(|c| c[1].to_ascii_uppercase())
}

/// BleBatteries.cs `IsXpPen`: an LE device node of an XP-Pen tablet (its address in `xppen`).
fn is_xppen(id: &str, xppen: &HashSet<String>) -> bool {
    le_mac(id).is_some_and(|mac| xppen.contains(&mac))
}

/// XP-Pen tablets first, the rest in their order, so a list of paired devices that are away can't
/// push them past the 45 s stop (issue #329, upgrade-electron c6788cd).
fn xppen_first<T>(ids: &mut [T], text: impl Fn(&T) -> &str, xppen: &HashSet<String>) {
    ids.sort_by_key(|id| !is_xppen(text(id), xppen));
}

/// `--only <MAC,MAC>` as BleBatteries.cs read it: upper case, split on commas, empty entries
/// dropped. `None` reads every device.
fn only_set(only: Option<&[String]>) -> Option<HashSet<String>> {
    only.map(|macs| {
        macs.iter().flat_map(|m| m.split(',')).filter(|m| !m.is_empty()).map(str::to_uppercase).collect()
    })
}

/// What `Main` lists for one LE device, from its Battery Service level (`battery`; `None` for no
/// level or a failed read, the C#'s -1): that level with no charging state; or, when there is none
/// and the address is an XP-Pen tablet's (`is_xppen`), XP-Pen's own reading (`pen`, asked only
/// then; `None` when it failed or gave nothing) with whether it charges (`charging` was printed
/// only for those); else nothing.
fn le_reading(battery: Option<u8>, is_xppen: bool, pen: impl FnOnce() -> Option<(u8, bool)>) -> Option<(u8, Option<bool>)> {
    match battery {
        Some(level) => Some((level, None)),
        None if is_xppen => pen().map(|(level, charging)| (level, Some(charging))),
        None => None,
    }
}

/// Any failure on the way to a level: BleBatteries.cs caught every exception and skipped the
/// device (or, around the Apple part, all of it).
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Failed;

#[cfg(windows)]
impl From<windows::core::Error> for Failed {
    fn from(_: windows::core::Error) -> Self {
        Failed
    }
}

/// Runs the closure when dropped: C# `using`, which closes the device and each service, and the
/// clean-up of the Apple and XP-Pen listeners on every path.
pub(super) struct Defer<F: FnMut()>(pub(super) F);

impl<F: FnMut()> Drop for Defer<F> {
    fn drop(&mut self) {
        (self.0)()
    }
}

/// BleBatteries.cs `Wait(op, timeoutMs)`: checks the operation every 10 ms; past the timeout it is
/// cancelled and the read fails (TimeoutException), as does an operation that ended other than
/// Completed (InvalidOperationException).
pub(super) fn wait_status(status: impl Fn() -> Result<i32, Failed>, cancel: impl Fn(), timeout_ms: u64) -> Result<(), Failed> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while status()? == STARTED {
        if Instant::now() > deadline {
            cancel();
            return Err(Failed);
        }
        thread::sleep(POLL);
    }
    if status()? != COMPLETED {
        return Err(Failed);
    }
    Ok(())
}

/// `Wait(op, timeoutMs)` on a WinRT async operation, then its result; `Err(Failed)` (returned from
/// the calling function) when the call failed, took too long or ended other than Completed. A
/// macro because the operation's type (windows-future's IAsyncOperation) can't be named here.
#[cfg(windows)]
macro_rules! wait {
    ($op:expr, $timeout_ms:expr) => {{
        let op = $op?;
        let cancel = || {
            let _ = op.Cancel();
        };
        $crate::system::ble::wait_status(|| Ok(op.Status()?.0), cancel, $timeout_ms)?;
        op.GetResults()?
    }};
}
#[cfg(windows)]
pub(super) use wait;

/// The ids of a device list by enumerator, as BleBatteries.cs read `BTHENUM` (`AppleTargets`) and
/// `HID` (`XpPenMacs`): `CM_Get_Device_ID_ListW(enumerator, FILTER_ENUMERATOR | FILTER_PRESENT)`.
/// Empty when either call fails, as there.
#[cfg(windows)]
pub(super) fn enumerator_ids(enumerator: &str) -> Vec<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT,
        CR_SUCCESS,
    };

    let filter: Vec<u16> = enumerator.encode_utf16().chain(std::iter::once(0)).collect();
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut length = 0u32;
    // SAFETY: `filter` is NUL-terminated and outlives the call; `length` is a valid out pointer.
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut length, PCWSTR(filter.as_ptr()), flags) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut buffer = vec![0u16; length as usize];
    // SAFETY: the wrapper passes the slice's own pointer and length.
    if unsafe { CM_Get_Device_ID_ListW(PCWSTR(filter.as_ptr()), &mut buffer, flags) } != CR_SUCCESS {
        return Vec::new();
    }
    split_ids(&buffer)
}

/// A NUL-separated id list as text, empty entries dropped (C# `Split('\0', RemoveEmptyEntries)`).
fn split_ids(buffer: &[u16]) -> Vec<String> {
    buffer.split(|&c| c == 0).filter(|id| !id.is_empty()).map(String::from_utf16_lossy).collect()
}

/// One BleBatteries.cs run: the paired Bluetooth LE devices' Battery Service levels, as
/// `ble:<MAC>` entries (always connected); an XP-Pen tablet's level from XP-Pen's own service
/// when the Battery Service gave none; then the connected Apple and Beats headsets heard from
/// their proximity pairing broadcast, under their classic MAC. `only` limits all of it to those
/// MACs (the app's timer asks only for the devices it tracks, so a paired device nobody added
/// isn't woken every few minutes); `all` also reads LE devices Windows already has a level for
/// (those are listed by [`read_windows`](super::read_windows) instead, so the app never sets it;
/// the Apple part skips those whatever it says, as the C# did).
///
/// Blocks for as long as the devices take (seconds each when asleep, up to 6 s more listening
/// for Apple headsets). Runs on a thread of its own set up for WinRT, so any thread may call it.
/// Empty when not on Windows.
#[cfg(windows)]
pub fn read_ble(only: Option<&[String]>, all: bool) -> Vec<Found> {
    let only = only.map(<[String]>::to_vec);
    thread::Builder::new()
        .name("ble-batteries".into())
        .spawn(move || crate::reader::guard(|| read_on_this_thread(only.as_deref(), all, &|_| {})))
        .ok()
        .and_then(|reader| reader.join().ok().flatten())
        .unwrap_or_default()
}

/// One BleBatteries.cs run. Empty when not on Windows.
#[cfg(not(windows))]
pub fn read_ble(_only: Option<&[String]>, _all: bool) -> Vec<Found> {
    Vec::new()
}

/// [`read_ble`] on the calling thread, which this joins to the multithreaded apartment for the
/// run (WinRT needs it); for threads the system module started itself. `so_far` gets the list
/// read so far after each device found (the C# printed it then, issue #329), so a run given up at
/// the timeout still gives what it read.
#[cfg(windows)]
pub(super) fn read_on_this_thread(only: Option<&[String]>, all: bool, so_far: &dyn Fn(&[Found])) -> Vec<Found> {
    winrt::in_mta(|| read_paired(only, all, so_far))
}

#[cfg(not(windows))]
pub(super) fn read_on_this_thread(_only: Option<&[String]>, _all: bool, _so_far: &dyn Fn(&[Found])) -> Vec<Found> {
    Vec::new()
}

/// BleBatteries.cs `Main`: every LE device node, XP-Pen tablets first, once per address, the ones
/// asked for, skipping those Windows has a level for unless `all`; for an XP-Pen tablet (its
/// address in an XP-Pen HID id) whose Battery Service gave nothing, XP-Pen's own request. Each
/// find goes to `so_far` with the list so far. Then the Apple headsets, also when the 45 s limit
/// stopped the LE devices early, skipping an address the LE loop already went through.
#[cfg(windows)]
fn read_paired(only: Option<&[String]>, all: bool, so_far: &dyn Fn(&[Found])) -> Vec<Found> {
    use super::devnode::{ids, locate, property, text, BATTERY, BLUETOOTH_CLASS, NAME};

    let only = only_set(only);
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let stop_at = Instant::now() + STOP_AFTER;
    let xppen = super::xppen::macs();
    let mut le_ids = ids(BLUETOOTH_CLASS);
    xppen_first(&mut le_ids, |id| id.text.as_str(), &xppen);
    for id in le_ids {
        if Instant::now() > stop_at {
            break;
        }
        let Some(mac) = le_mac(&id.text) else { continue };
        if !seen.insert(mac.clone()) {
            continue;
        }
        if only.as_ref().is_some_and(|only| !only.contains(&mac)) {
            continue;
        }
        let Some(node) = locate(&id) else { continue };
        if !all && property(node, &BATTERY).is_some() {
            continue; // Windows already has it: read_windows lists it
        }
        let Ok(address) = u64::from_str_radix(&mac, 16) else { continue };
        let battery = winrt::level(address).ok().flatten();
        let pen = || super::xppen::level(address).ok().flatten();
        let Some((level, charging)) = le_reading(battery, xppen.contains(&mac), pen) else { continue };
        let name = text(property(node, &NAME)).unwrap_or_else(|| "Bluetooth device".into());
        found.push(Found { id: format!("ble:{mac}"), name, kind: "bluetooth".into(), capacity: level, connected: true, device_type: None, charging });
        so_far(&found);
    }
    found.extend(super::apple::read(only.as_ref(), &mut seen));
    found
}

#[cfg(windows)]
mod winrt {
    use std::sync::Once;

    use windows::Devices::Bluetooth::GenericAttributeProfile::{
        GattCharacteristicUuids, GattCommunicationStatus, GattServiceUuids,
    };
    use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothLEDevice};
    use windows::Storage::Streams::DataReader;
    use windows::Win32::System::Com::CoIncrementMTAUsage;
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

    use super::{Defer, Failed, CHARACTERISTICS_TIMEOUT_MS, DEVICE_TIMEOUT_MS, READ_TIMEOUT_MS, SERVICES_TIMEOUT_MS};

    /// Runs `f` with this thread in the multithreaded apartment (as the C# helper's main thread
    /// was), then leaves it. The apartment itself is kept for the life of the process
    /// (CoIncrementMTAUsage), so the WinRT factories windows-rs caches outlive each reader thread.
    pub(super) fn in_mta<R>(f: impl FnOnce() -> R) -> R {
        static KEEP_MTA: Once = Once::new();
        // SAFETY: plain COM calls; the cookie is never given back, which keeps the MTA alive.
        KEEP_MTA.call_once(|| unsafe {
            let _ = CoIncrementMTAUsage();
        });
        // SAFETY: balanced below when it succeeded (S_OK or S_FALSE).
        let joined = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
        let result = f();
        if joined {
            // SAFETY: every WinRT object `f` made is gone by now.
            unsafe { RoUninitialize() };
        }
        result
    }

    /// BleBatteries.cs `Level(address)`: the first Battery Level characteristic that reads 0-100,
    /// uncached (from the device, not Windows' copy). `Ok(None)` when the device has no Battery
    /// Service or no level; `Err` for anything that failed or took too long (C# threw).
    pub(super) fn level(address: u64) -> Result<Option<u8>, Failed> {
        let device = wait!(BluetoothLEDevice::FromBluetoothAddressAsync(address), DEVICE_TIMEOUT_MS);
        let _close_device = Defer(|| {
            let _ = device.Close();
        });
        let services = wait!(
            device.GetGattServicesForUuidWithCacheModeAsync(GattServiceUuids::Battery()?, BluetoothCacheMode::Uncached),
            SERVICES_TIMEOUT_MS
        );
        if services.Status()? != GattCommunicationStatus::Success {
            return Ok(None);
        }
        let services = services.Services()?;
        for i in 0..services.Size()? {
            let service = services.GetAt(i)?;
            let _close_service = Defer(|| {
                let _ = service.Close();
            });
            let characteristics = wait!(
                service.GetCharacteristicsForUuidWithCacheModeAsync(
                    GattCharacteristicUuids::BatteryLevel()?,
                    BluetoothCacheMode::Uncached
                ),
                CHARACTERISTICS_TIMEOUT_MS
            );
            if characteristics.Status()? != GattCommunicationStatus::Success {
                continue;
            }
            let characteristics = characteristics.Characteristics()?;
            for j in 0..characteristics.Size()? {
                let characteristic = characteristics.GetAt(j)?;
                let value = wait!(characteristic.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached), READ_TIMEOUT_MS);
                if value.Status()? != GattCommunicationStatus::Success || value.Value()?.Length()? < 1 {
                    continue;
                }
                let level = DataReader::FromBuffer(&value.Value()?)?.ReadByte()?;
                if level <= 100 {
                    return Ok(Some(level));
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    // BleBatteries.cs (upgrade-electron c6788cd, issue #329): XP-Pen tablets are read first
    #[test]
    fn xppen_tablets_are_read_first() {
        let xppen: HashSet<String> = ["D228599C0140".to_string()].into();
        let mut ids = vec![
            r"BTHLE\DEV_AABBCCDDEEFF\8&1&0&AABBCCDDEEFF".to_string(),
            r"BTHLEDEVICE\{0000180F-0000-1000-8000-00805F9B34FB}_DEV_VID&02046D_PID&B042_REV&0019_D228599C0140\9&1".to_string(),
            r"BTHLE\Dev_d228599c0140\8&1420c792&0&d228599c0140".to_string(),
            r"BTHLE\DEV_112233445566\8&2&0&112233445566".to_string(),
        ];
        let before = ids.clone();
        xppen_first(&mut ids, String::as_str, &xppen);
        assert_eq!(ids, [before[2].clone(), before[0].clone(), before[1].clone(), before[3].clone()]);
        assert!(is_xppen(&before[2], &xppen));
        assert!(!is_xppen(&before[1], &xppen), "an LE service node isn't a device node");
        assert!(!is_xppen(&before[0], &xppen));
    }

    #[test]
    fn le_device_nodes_give_their_address() {
        assert_eq!(le_mac(r"BTHLE\Dev_d228599c0140\8&1420c792&0&d228599c0140").as_deref(), Some("D228599C0140"));
        assert_eq!(le_mac(r"BTHLE\DEV_D228599C0140\8&1420C792&0&D228599C0140").as_deref(), Some("D228599C0140"));
        // the LE services under it, and Classic devices, are not LE device nodes
        assert_eq!(le_mac(r"BTHLEDEVICE\{0000180F-0000-1000-8000-00805F9B34FB}_DEV_VID&02046D_PID&B042_REV&0019_D228599C0140\9&61CB69D&0&001B"), None);
        assert_eq!(le_mac(r"BTHENUM\DEV_143A9AE2EA5C\8&39064831&0&BLUETOOTHDEVICE_143A9AE2EA5C"), None);
        assert_eq!(le_mac(r"BTH\MS_BTHLE\7&29FCB5CD&0&3"), None);
    }

    #[test]
    fn enumerator_id_lists_split_on_nul() {
        let list: Vec<u16> = "BTHENUM\\DEV_1\0HID\\VID&0228BD_PID&0937\\9&1\0\0".encode_utf16().collect();
        assert_eq!(split_ids(&list), ["BTHENUM\\DEV_1", "HID\\VID&0228BD_PID&0937\\9&1"]);
        assert!(split_ids(&[0, 0]).is_empty());
        assert!(split_ids(&[]).is_empty());
    }

    /// An XP-Pen read giving `reading`, counting how often it is asked.
    fn pen(asked: &Cell<u32>, reading: Option<(u8, bool)>) -> impl FnOnce() -> Option<(u8, bool)> + '_ {
        move || {
            asked.set(asked.get() + 1);
            reading
        }
    }

    #[test]
    fn xp_pen_is_asked_only_when_the_battery_service_gave_nothing() {
        let asked = Cell::new(0);
        // a Battery Service level: the pen is never asked and there is no charging state
        assert_eq!(le_reading(Some(64), true, pen(&asked, Some((30, true)))), Some((64, None)));
        assert_eq!(le_reading(Some(0), false, pen(&asked, Some((30, true)))), Some((0, None)));
        assert_eq!(asked.get(), 0);
        // none, and not an XP-Pen tablet: skipped, the pen not asked
        assert_eq!(le_reading(None, false, pen(&asked, Some((30, true)))), None);
        assert_eq!(asked.get(), 0);
        // none, on an XP-Pen tablet: its own reading, with whether it charges
        assert_eq!(le_reading(None, true, pen(&asked, Some((30, true)))), Some((30, Some(true))));
        assert_eq!(le_reading(None, true, pen(&asked, Some((85, false)))), Some((85, Some(false))));
        assert_eq!(asked.get(), 2);
        // and when that gave nothing (or failed): skipped
        assert_eq!(le_reading(None, true, pen(&asked, None)), None);
        assert_eq!(asked.get(), 3);
    }

    #[test]
    fn defer_runs_when_dropped() {
        let ran = Cell::new(0);
        {
            let _guard = Defer(|| ran.set(ran.get() + 1));
            assert_eq!(ran.get(), 0);
        }
        assert_eq!(ran.get(), 1);
    }

    #[test]
    fn only_is_read_like_the_helpers_argument() {
        assert_eq!(only_set(None), None);
        let only = only_set(Some(&["d228599c0140".into(), "AABBCCDDEEFF,112233445566".into(), String::new()])).unwrap();
        let mut only: Vec<_> = only.into_iter().collect();
        only.sort();
        assert_eq!(only, ["112233445566", "AABBCCDDEEFF", "D228599C0140"]);
        // an empty list (or only empty entries) reads nothing, as `--only ""` did
        assert_eq!(only_set(Some(&[])), Some(HashSet::new()));
        assert_eq!(only_set(Some(&[",".into()])), Some(HashSet::new()));
    }

    #[test]
    fn waits_until_the_operation_completes() {
        let polls = Cell::new(0);
        let status = || {
            polls.set(polls.get() + 1);
            Ok(if polls.get() < 3 { STARTED } else { COMPLETED })
        };
        assert_eq!(wait_status(status, || panic!("not cancelled"), 1000), Ok(()));
    }

    #[test]
    fn a_slow_operation_is_cancelled_and_fails() {
        let cancelled = Cell::new(false);
        let started = Instant::now();
        assert_eq!(wait_status(|| Ok(STARTED), || cancelled.set(true), 50), Err(Failed));
        assert!(cancelled.get());
        assert!(started.elapsed() >= Duration::from_millis(50));
    }

    #[test]
    fn an_operation_that_failed_or_was_cancelled_fails() {
        const CANCELED: i32 = 2;
        const ERROR: i32 = 3;
        assert_eq!(wait_status(|| Ok(ERROR), || panic!("not cancelled"), 1000), Err(Failed));
        assert_eq!(wait_status(|| Ok(CANCELED), || panic!("not cancelled"), 1000), Err(Failed));
        assert_eq!(wait_status(|| Err(Failed), || panic!("not cancelled"), 1000), Err(Failed));
    }
}
