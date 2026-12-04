//! Bluetooth LE devices whose battery Windows doesn't show (issues #237, #240, #218): many mice
//! have the standard Battery Service (0x180F) but Windows never copies its level onto the device.
//! This reads it directly, read-only: paired devices only, no exclusive access, the way BlueGauge
//! does. Port of batteries/BleBatteries.cs, the program system-batteries.js ran.
//!
//! A device without the Battery Service, or asleep, is left out. Each WinRT call is waited for
//! with a timeout of its own (3 s, 5 s for the service lookup), and the whole run stops starting
//! new devices after 45 s: devices that are paired but away take seconds each.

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

/// `--only <MAC,MAC>` as BleBatteries.cs read it: upper case, split on commas, empty entries
/// dropped. `None` reads every device.
fn only_set(only: Option<&[String]>) -> Option<HashSet<String>> {
    only.map(|macs| {
        macs.iter().flat_map(|m| m.split(',')).filter(|m| !m.is_empty()).map(str::to_uppercase).collect()
    })
}

/// Any failure on the way to a level: BleBatteries.cs caught every exception and skipped the
/// device.
#[derive(Debug, PartialEq, Eq)]
struct Failed;

#[cfg(windows)]
impl From<windows::core::Error> for Failed {
    fn from(_: windows::core::Error) -> Self {
        Failed
    }
}

/// BleBatteries.cs `Wait(op, timeoutMs)`: checks the operation every 10 ms; past the timeout it is
/// cancelled and the read fails (TimeoutException), as does an operation that ended other than
/// Completed (InvalidOperationException).
fn wait_status(status: impl Fn() -> Result<i32, Failed>, cancel: impl Fn(), timeout_ms: u64) -> Result<(), Failed> {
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

/// One BleBatteries.cs run: the paired Bluetooth LE devices' Battery Service levels, as
/// `ble:<MAC>` entries (always connected). `only` limits it to those MACs (the app's timer asks
/// only for the devices it tracks, so a paired device nobody added isn't woken every few
/// minutes); `all` also reads devices Windows already has a level for (those are listed by
/// [`read_windows`](super::read_windows) instead, so the app never sets it).
///
/// Blocks for as long as the devices take (seconds each when asleep). Runs on a thread of its
/// own set up for WinRT, so any thread may call it. Empty when not on Windows.
#[cfg(windows)]
pub fn read_ble(only: Option<&[String]>, all: bool) -> Vec<Found> {
    let only = only.map(<[String]>::to_vec);
    thread::Builder::new()
        .name("ble-batteries".into())
        .spawn(move || read_on_this_thread(only.as_deref(), all))
        .ok()
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default()
}

/// One BleBatteries.cs run. Empty when not on Windows.
#[cfg(not(windows))]
pub fn read_ble(_only: Option<&[String]>, _all: bool) -> Vec<Found> {
    Vec::new()
}

/// [`read_ble`] on the calling thread, which this joins to the multithreaded apartment for the
/// run (WinRT needs it); for threads the system module started itself.
#[cfg(windows)]
pub(super) fn read_on_this_thread(only: Option<&[String]>, all: bool) -> Vec<Found> {
    winrt::in_mta(|| read_paired(only, all))
}

#[cfg(not(windows))]
pub(super) fn read_on_this_thread(_only: Option<&[String]>, _all: bool) -> Vec<Found> {
    Vec::new()
}

/// BleBatteries.cs `Main`: every LE device node, once per address, the ones asked for, skipping
/// those Windows has a level for unless `all`.
#[cfg(windows)]
fn read_paired(only: Option<&[String]>, all: bool) -> Vec<Found> {
    use super::devnode::{ids, locate, property, text, BATTERY, BLUETOOTH_CLASS, NAME};

    let only = only_set(only);
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let stop_at = Instant::now() + STOP_AFTER;
    for id in ids(BLUETOOTH_CLASS) {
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
        let Some(level) = winrt::level(address).ok().flatten() else { continue };
        let name = text(property(node, &NAME)).unwrap_or_else(|| "Bluetooth device".into());
        found.push(Found { id: format!("ble:{mac}"), name, kind: "bluetooth".into(), capacity: level, connected: true, device_type: None });
    }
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

    use super::{wait_status, Failed, CHARACTERISTICS_TIMEOUT_MS, DEVICE_TIMEOUT_MS, READ_TIMEOUT_MS, SERVICES_TIMEOUT_MS};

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

    /// Runs the closure when dropped: C# `using`, which closes the device and each service.
    struct Defer<F: FnMut()>(F);

    impl<F: FnMut()> Drop for Defer<F> {
        fn drop(&mut self) {
            (self.0)()
        }
    }

    /// `Wait(op, timeoutMs)` on a WinRT async operation, then its result.
    macro_rules! wait {
        ($op:expr, $timeout_ms:expr) => {{
            let op = $op?;
            let cancel = || {
                let _ = op.Cancel();
            };
            wait_status(|| Ok(op.Status()?.0), cancel, $timeout_ms)?;
            op.GetResults()?
        }};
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
