//! XP-Pen tablets over Bluetooth LE (issue #329). XP-Pen's own driver (XPPenWin 4.0.22:
//! HuBleLib.dll, XPPenTablet.exe CBleTabletV2; read 2026-12-10) doesn't use the Battery Service:
//! it writes `02 B8 04` to characteristic ..0001 of service FFE0 and takes the F2 frame from its
//! notify characteristics ..0002 / ..0003 (..0003 sends two frames in one value):
//! `<x> F2 <x> <percent> <1 = charging>`. Linux reads the same F2 frame from XP-Pen's USB
//! dongles. Confirmed by its owner on a Deco mini7W V2 (issue #329, upgrade-electron 4b74364).
//!
//! Port of the XP-Pen part of batteries/BleBatteries.cs (upgrade-electron 7ec2315): `XpPenMacs`,
//! `XpPenFrame`, `ShortUuid` and `XpPenLevel`. [`read_ble`](super::read_ble) asks only the paired
//! LE devices whose address is in an XP-Pen HID id, and only after their Battery Service gave
//! nothing.

#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashSet;
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

use regex::Regex;

#[cfg(windows)]
use super::ble::Failed;

/// An XP-Pen HID device over Bluetooth LE: `..VID&0228BD_PID&<pid>_REV&<rev>_<mac>..` (XP-Pen's
/// USB vendor id 28BD; `XpPenMacs`, not anchored, any case).
static HID_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)VID&0228BD_PID&[0-9A-F]{4}_REV&[0-9A-F]{4}_([0-9A-F]{12})").expect("valid regex")
});

/// XP-Pen's battery request, written to ..0001: `02 B8 04`, padded to 10 bytes.
const REQUEST: [u8; 10] = [0x02, 0xB8, 0x04, 0, 0, 0, 0, 0, 0, 0];
/// The request is written at most twice; after each, a frame is waited for this long (3 s, then
/// 2 s).
const ATTEMPTS: [Duration; 2] = [Duration::from_millis(3000), Duration::from_millis(2000)];
/// How often the wait looks for a frame.
const POLL: Duration = Duration::from_millis(50);
/// A value from ..0003 this long or longer holds two frames, one in each half.
const TWO_FRAMES_FROM: usize = 16;
/// `Wait`'s time limits in `XpPenLevel`: opening the device, finding the service, listing its
/// characteristics, turning notifications on, writing the request.
const DEVICE_TIMEOUT_MS: u64 = 3000;
const SERVICES_TIMEOUT_MS: u64 = 5000;
const CHARACTERISTICS_TIMEOUT_MS: u64 = 3000;
const SUBSCRIBE_TIMEOUT_MS: u64 = 3000;
const WRITE_TIMEOUT_MS: u64 = 3000;

/// The device address in an XP-Pen HID id, upper case.
fn hid_mac(id: &str) -> Option<String> {
    HID_ID.captures(id).map(|c| c[1].to_ascii_uppercase())
}

/// `XpPenMacs()` over a list of HID ids: the addresses of the XP-Pen devices among them.
fn macs_in<'a>(ids: impl IntoIterator<Item = &'a str>) -> HashSet<String> {
    ids.into_iter().filter_map(hid_mac).collect()
}

/// `XpPenFrame(f)`: `<x> F2 <x> <percent> <charging>`: the level (1-100) and whether it charges
/// (`f[4] == 1`), or `None`.
fn frame(f: &[u8]) -> Option<(u8, bool)> {
    if f.len() < 5 || f[1] != 0xF2 || !(1..=100).contains(&f[3]) {
        return None;
    }
    Some((f[3], f[4] == 1))
}

/// The `ValueChanged` handler's frames: a value from ..0003 (`split`) of 16 bytes or more is two
/// frames, its two halves (`v.Length / 2` each: an odd last byte is left out); anything else is
/// one.
fn frames(v: &[u8], split: bool) -> Vec<&[u8]> {
    if split && v.len() >= TWO_FRAMES_FROM {
        let half = v.len() / 2;
        vec![&v[..half], &v[half..2 * half]]
    } else {
        vec![v]
    }
}

/// What one notification gives: each frame that counts replaces the reading in turn, so the last
/// one.
fn reading(v: &[u8], split: bool) -> Option<(u8, bool)> {
    frames(v, split).into_iter().rev().find_map(frame)
}

/// `ShortUuid(g)`: the low 16 bits of a UUID, `g.ToByteArray()[0] | [1] << 8`, which is the low
/// half of its first field (Data1): 1 for `00000001-...` or `6e400001-...`.
fn short_uuid(data1: u32) -> u16 {
    (data1 & 0xFFFF) as u16
}

/// What `XpPenLevel` uses a characteristic of the FFE0 service for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// ..0001: the request goes here.
    Write,
    /// ..0002 and ..0003: frames come from here; ..0003's values are `split` in two.
    Notify { split: bool },
}

/// A characteristic's role by its short UUID; `None` for the others.
fn role(short: u16) -> Option<Role> {
    match short {
        1 => Some(Role::Write),
        2 => Some(Role::Notify { split: false }),
        3 => Some(Role::Notify { split: true }),
        _ => None,
    }
}

/// The wait after one request: the reading as soon as `latest` has one (checked every 50 ms),
/// `None` once `wait` has passed without.
fn await_reading(latest: impl Fn() -> Option<(u8, bool)>, wait: Duration) -> Option<(u8, bool)> {
    let end = Instant::now() + wait;
    while Instant::now() < end {
        if let Some(reading) = latest() {
            return Some(reading);
        }
        thread::sleep(POLL);
    }
    None
}

/// `XpPenMacs()`: the addresses (upper case) of the present XP-Pen HID devices over Bluetooth LE,
/// from the `HID` enumerator's ids.
#[cfg(windows)]
pub(super) fn macs() -> HashSet<String> {
    let ids = super::ble::enumerator_ids("HID");
    macs_in(ids.iter().map(String::as_str))
}

/// `XpPenLevel(address)`: the level and whether it charges, through XP-Pen's FFE0 service.
/// `Ok(None)` when the device has no such service or sent no frame in time; `Err` for anything
/// that failed or took too long (C# threw, and the device was skipped).
#[cfg(windows)]
pub(super) fn level(address: u64) -> Result<Option<(u8, bool)>, Failed> {
    winrt::level(address)
}

#[cfg(windows)]
mod winrt {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use windows::core::GUID;
    use windows::Devices::Bluetooth::GenericAttributeProfile::{
        GattCharacteristic, GattClientCharacteristicConfigurationDescriptorValue, GattCommunicationStatus,
        GattValueChangedEventArgs,
    };
    use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothLEDevice};
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::Streams::{DataReader, DataWriter};

    use super::super::ble::{wait, Defer, Failed};
    use super::{
        await_reading, reading, role, short_uuid, Role, ATTEMPTS, CHARACTERISTICS_TIMEOUT_MS, DEVICE_TIMEOUT_MS, REQUEST,
        SERVICES_TIMEOUT_MS, SUBSCRIBE_TIMEOUT_MS, WRITE_TIMEOUT_MS,
    };

    /// XP-Pen's service, FFE0 (`XPPEN_SERVICE`).
    pub(super) const SERVICE: GUID = GUID::from_u128(0x0000ffe0_0000_1000_8000_00805f9b34fb);

    /// The latest reading the notifications gave (C# `result` under `gate`).
    type Latest = Arc<Mutex<Option<(u8, bool)>>>;

    fn lock(latest: &Mutex<Option<(u8, bool)>>) -> MutexGuard<'_, Option<(u8, bool)>> {
        latest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The `ValueChanged` handlers added, removed when dropped, on every path. The C# never
    /// removed them (its process ended right after); the notifications themselves are left on, as
    /// there.
    struct Handlers(Vec<(GattCharacteristic, i64)>);

    impl Drop for Handlers {
        fn drop(&mut self) {
            for (characteristic, token) in &self.0 {
                let _ = characteristic.RemoveValueChanged(*token);
            }
        }
    }

    /// `XpPenLevel(address)`: each FFE0 service of the device (uncached) with a ..0001 and a
    /// ..0002 or ..0003 characteristic is asked in turn; the first reading is the answer.
    pub(super) fn level(address: u64) -> Result<Option<(u8, bool)>, Failed> {
        let device = wait!(BluetoothLEDevice::FromBluetoothAddressAsync(address), DEVICE_TIMEOUT_MS);
        let _close_device = Defer(|| {
            let _ = device.Close();
        });
        let services = wait!(
            device.GetGattServicesForUuidWithCacheModeAsync(SERVICE, BluetoothCacheMode::Uncached),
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
                service.GetCharacteristicsWithCacheModeAsync(BluetoothCacheMode::Uncached),
                CHARACTERISTICS_TIMEOUT_MS
            );
            if characteristics.Status()? != GattCommunicationStatus::Success {
                continue;
            }
            let characteristics = characteristics.Characteristics()?;
            let mut write = None;
            let mut notify = Vec::new();
            for j in 0..characteristics.Size()? {
                let characteristic = characteristics.GetAt(j)?;
                match role(short_uuid(characteristic.Uuid()?.data1)) {
                    Some(Role::Write) => write = Some(characteristic),
                    Some(Role::Notify { split }) => notify.push((characteristic, split)),
                    None => {}
                }
            }
            let Some(write) = write else { continue };
            if notify.is_empty() {
                continue;
            }
            if let Some(found) = ask(&write, &notify)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// One service's turn: listen on ..0002 / ..0003, write the request to ..0001, wait 3 s; if
    /// no frame came, write it again and wait 2 s.
    fn ask(write: &GattCharacteristic, notify: &[(GattCharacteristic, bool)]) -> Result<Option<(u8, bool)>, Failed> {
        let latest: Latest = Arc::new(Mutex::new(None));
        let mut handlers = Handlers(Vec::new());
        for (characteristic, split) in notify {
            let split = *split;
            let heard = Arc::clone(&latest);
            let handler = TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(move |_, args| {
                if let Some(args) = args.as_ref() {
                    let value = args.CharacteristicValue()?;
                    let mut v = vec![0u8; value.Length()? as usize];
                    DataReader::FromBuffer(&value)?.ReadBytes(&mut v)?;
                    if let Some(found) = reading(&v, split) {
                        *lock(&heard) = Some(found);
                    }
                }
                Ok(())
            });
            handlers.0.push((characteristic.clone(), characteristic.ValueChanged(&handler)?));
            // Shared: XP-Pen's driver keeps its own subscription. Left on afterwards for the same
            // reason (the C#'s comment). Whether Windows took it isn't checked, as there. One that
            // fails (XP-Pen's driver reconnecting, say) doesn't stop the others (issue #329,
            // upgrade-electron c6788cd).
            let subscribe = || -> Result<(), Failed> {
                let _ = wait!(
                    characteristic.WriteClientCharacteristicConfigurationDescriptorAsync(
                        GattClientCharacteristicConfigurationDescriptorValue::Notify
                    ),
                    SUBSCRIBE_TIMEOUT_MS
                );
                Ok(())
            };
            let _ = subscribe();
        }
        let writer = DataWriter::new()?;
        writer.WriteBytes(&REQUEST)?;
        let request = writer.DetachBuffer()?;
        for wait_for in ATTEMPTS {
            let _ = wait!(write.WriteValueAsync(&request), WRITE_TIMEOUT_MS);
            if let Some(found) = await_reading(|| *lock(&latest), wait_for) {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// An XP-Pen tablet's HID collection over Bluetooth LE (HOGP), as Windows names it.
    const TABLET: &str = r"HID\{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&0228bd_PID&0937_REV&0001_c8478c0a1b2c&Col01\a&2c66c3f5&0&0000";

    #[test]
    fn xppen_hid_ids_give_the_tablets_address() {
        assert_eq!(hid_mac(TABLET).as_deref(), Some("C8478C0A1B2C"));
        assert_eq!(
            hid_mac(r"HID\{00001812-0000-1000-8000-00805F9B34FB}_DEV_VID&0228BD_PID&ABCD_REV&01A0_D228599C0140&COL02\A&1").as_deref(),
            Some("D228599C0140")
        );
        // not anchored: anywhere in the id
        assert_eq!(hid_mac("xVID&0228BD_PID&0937_REV&0001_C8478C0A1B2C").as_deref(), Some("C8478C0A1B2C"));
        // other vendors, the USB tablet, a Classic Bluetooth id (8-digit VID) and short fields are not
        assert_eq!(hid_mac(r"HID\{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&02046d_PID&b023_REV&0006_d228599c0140&Col01\a&1"), None);
        assert_eq!(hid_mac(r"HID\VID_28BD&PID_0937&MI_00\8&1d1b5d0f&0&0000"), None);
        assert_eq!(hid_mac(r"HID\{00001124-0000-1000-8000-00805f9b34fb}_VID&000228bd_PID&0937&Col01\9&1"), None);
        assert_eq!(hid_mac("VID&0228BD_PID&937_REV&0001_C8478C0A1B2C"), None);
        assert_eq!(hid_mac("VID&0228BD_PID&0937_REV&0001_C8478C0A1B2"), None);
    }

    #[test]
    fn each_tablet_is_listed_once() {
        let second = TABLET.replace("Col01", "Col02");
        let macs = macs_in([TABLET, second.as_str(), r"HID\VID_046D&PID_C52B&MI_00\x"]);
        assert_eq!(macs, HashSet::from(["C8478C0A1B2C".to_string()]));
        assert!(macs_in([]).is_empty());
    }

    #[test]
    fn an_f2_frame_gives_the_level_and_charging() {
        assert_eq!(frame(&[0x02, 0xF2, 0x00, 55, 1]), Some((55, true)));
        assert_eq!(frame(&[0x02, 0xF2, 0x00, 55, 0]), Some((55, false)));
        assert_eq!(frame(&[0x02, 0xF2, 0x00, 55, 2]), Some((55, false))); // only 1 is charging
        assert_eq!(frame(&[0x00, 0xF2, 0xAA, 1, 0, 9, 9, 9]), Some((1, false))); // longer is fine
        assert_eq!(frame(&[0x00, 0xF2, 0xAA, 100, 1]), Some((100, true)));
    }

    #[test]
    fn other_frames_give_nothing() {
        assert_eq!(frame(&[0x02, 0xF2, 0x00, 0, 1]), None); // 0 %
        assert_eq!(frame(&[0x02, 0xF2, 0x00, 101, 1]), None);
        assert_eq!(frame(&[0x02, 0xF2, 0x00, 0xFF, 1]), None);
        assert_eq!(frame(&[0x02, 0xF1, 0x00, 55, 1]), None); // not an F2 frame
        assert_eq!(frame(&[0xF2, 0x02, 0x00, 55, 1]), None); // F2 must be the second byte
        assert_eq!(frame(&[0x02, 0xF2, 0x00, 55]), None); // too short
        assert_eq!(frame(&[]), None);
    }

    #[test]
    fn a_long_value_of_0003_is_two_frames() {
        let mut v = [0u8; 16];
        v[..5].copy_from_slice(&[0x02, 0xF2, 0x00, 40, 0]);
        v[8..13].copy_from_slice(&[0x02, 0xF2, 0x00, 41, 1]);
        assert_eq!(frames(&v, true), [&v[..8], &v[8..]]);
        assert_eq!(reading(&v, true), Some((41, true))); // the later frame wins
        // only the first half counts
        let mut first = v;
        first[9] = 0x00;
        assert_eq!(reading(&first, true), Some((40, false)));
        // an odd length: two halves of 8, the last byte left out
        let odd = [v.as_slice(), &[0xEE]].concat();
        assert_eq!(frames(&odd, true), [&odd[..8], &odd[8..16]]);
        // the same value from 0002 is one frame (its start)
        assert_eq!(frames(&v, false), [&v[..]]);
        assert_eq!(reading(&v, false), Some((40, false)));
    }

    #[test]
    fn a_short_value_of_0003_is_one_frame() {
        let mut v = [0u8; 15];
        v[..5].copy_from_slice(&[0x02, 0xF2, 0x00, 70, 1]);
        v[8..13].copy_from_slice(&[0x02, 0xF2, 0x00, 71, 0]); // not split: never looked at
        assert_eq!(frames(&v, true), [&v[..]]);
        assert_eq!(reading(&v, true), Some((70, true)));
        assert_eq!(reading(&[0x02, 0xF2, 0x00, 70, 1], true), Some((70, true)));
        assert_eq!(reading(&[], true), None);
    }

    #[test]
    fn characteristics_are_picked_by_their_short_uuid() {
        assert_eq!(short_uuid(0x0000_0001), 1);
        assert_eq!(short_uuid(0x6E40_0002), 2); // a 128-bit base: the low half of the first field
        assert_eq!(short_uuid(0x0000_FFE1), 0xFFE1);
        assert_eq!(short_uuid(0x0001_0003), 3);
        assert_eq!(role(1), Some(Role::Write));
        assert_eq!(role(2), Some(Role::Notify { split: false }));
        assert_eq!(role(3), Some(Role::Notify { split: true }));
        assert_eq!(role(0), None);
        assert_eq!(role(4), None);
        assert_eq!(role(0xFFE1), None);
    }

    #[test]
    fn the_request_is_02_b8_04_in_ten_bytes() {
        assert_eq!(REQUEST, [0x02, 0xB8, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(ATTEMPTS, [Duration::from_secs(3), Duration::from_secs(2)]);
    }

    #[test]
    fn the_wait_ends_at_the_first_reading() {
        let started = Instant::now();
        assert_eq!(await_reading(|| Some((80, true)), Duration::from_secs(5)), Some((80, true)));
        assert!(started.elapsed() < Duration::from_secs(1));
        let looks = Cell::new(0);
        let later = || {
            looks.set(looks.get() + 1);
            (looks.get() >= 3).then_some((35, false))
        };
        assert_eq!(await_reading(later, Duration::from_secs(5)), Some((35, false)));
        assert_eq!(looks.get(), 3);
    }

    #[test]
    fn the_wait_gives_up_after_its_time() {
        let started = Instant::now();
        assert_eq!(await_reading(|| None, Duration::from_millis(120)), None);
        assert!(started.elapsed() >= Duration::from_millis(120));
    }

    #[cfg(windows)]
    #[test]
    fn the_service_is_xppens_ffe0() {
        assert_eq!(format!("{:?}", winrt::SERVICE).to_lowercase(), "0000ffe0-0000-1000-8000-00805f9b34fb");
        assert_eq!(short_uuid(winrt::SERVICE.data1), 0xFFE0);
    }
}
