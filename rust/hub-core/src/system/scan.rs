//! One look at the batteries Windows already knows: paired Bluetooth devices and Xbox
//! controllers; and Misiom headsets, read through Misiom's own audio driver (misiom.rs). Port of
//! batteries/SystemBatteries.cs, the program system-batteries.js ran (and system-batteries.ps1,
//! which did the same before it), with the same ids, names and levels.

#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::LazyLock;

use regex::Regex;

use super::Found;

/// A Classic Bluetooth device node: `BTHENUM\DEV_<mac>\...`.
static CLASSIC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^BTHENUM\\DEV_([0-9A-F]{12})\\").expect("valid regex"));
/// The device address at the end of a Classic service node's id: `...&<mac>_C00000000`.
static SERVICE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)&([0-9A-F]{12})_C[0-9A-F]+$").expect("valid regex"));

/// XInput's four battery steps (empty, low, medium, full) as levels.
const XINPUT_LEVELS: [u8; 4] = [5, 35, 65, 100];

/// The address of a Classic device node, upper case.
pub(super) fn classic_mac(id: &str) -> Option<String> {
    CLASSIC.captures(id).map(|c| c[1].to_ascii_uppercase())
}

/// The address of the device a Classic service node belongs to, upper case.
fn service_mac(id: &str) -> Option<String> {
    SERVICE.captures(id).map(|c| c[1].to_ascii_uppercase())
}

/// `id.StartsWith(@"BTHENUM\", StringComparison.OrdinalIgnoreCase)`.
fn is_bthenum(id: &str) -> bool {
    id.get(..8).is_some_and(|start| start.eq_ignore_ascii_case("BTHENUM\\"))
}

/// The link state from the CONNECTED property: absent counts as connected. A present but empty
/// value made SystemBatteries.cs throw (`connected[0]`), which ended its Bluetooth scan there,
/// keeping what it had found so far: `None`.
fn link_state(value: Option<&[u8]>) -> Option<bool> {
    match value {
        None => Some(true),
        Some(bytes) => bytes.first().map(|&b| b != 0),
    }
}

/// XInput battery level (0 empty .. 3 full) as a percentage: `levels[Math.Min(level, 3)]`.
fn xinput_level(level: u8) -> u8 {
    XINPUT_LEVELS[usize::from(level.min(3))]
}

fn bluetooth_entry(id: &str, name: String, capacity: u8, connected: bool, device_type: Option<&'static str>) -> Found {
    Found { id: format!("bt:{id}"), name, kind: "bluetooth".into(), capacity, connected, device_type: device_type.map(str::to_string), charging: None }
}

/// SystemBatteries.cs TypeOf: only a clear answer. A gaming mouse often has a keyboard part too,
/// so both together say nothing. `kinds`: bit 1 a keyboard, bit 2 a mouse.
fn type_of_kinds(kinds: u8) -> Option<&'static str> {
    match kinds {
        1 => Some("keyboard"),
        2 => Some("mouse"),
        _ => None,
    }
}

/// One scan, exactly as SystemBatteries.cs printed it: the Bluetooth devices Windows has a
/// battery level for ("bt:<device id>"), then wireless Xbox controllers ("xinput:<slot>"), then
/// Misiom headsets read through Misiom's own audio driver ("audio:<vid>:<pid>", dddee42 and
/// eef765b; see misiom.rs). Levels are as Windows gives them (a byte);
/// [`SystemBatteries`](super::SystemBatteries) drops anything over 100, as system-batteries.js
/// `parseScan` did. Empty when not on Windows.
///
/// A Misiom headset is asked at most once a minute per thread, as the C# kept that in its
/// process's statics: the watcher's thread lists the remembered level between asks, and a scan
/// on a new thread asks at once.
#[cfg(windows)]
pub fn read_windows() -> Vec<Found> {
    let mut found = Vec::new();
    bluetooth(&mut found);
    xinput(&mut found);
    super::misiom::read(&mut found);
    found
}

/// One scan, exactly as SystemBatteries.cs printed it. Empty when not on Windows.
#[cfg(not(windows))]
pub fn read_windows() -> Vec<Found> {
    Vec::new()
}

#[cfg(windows)]
fn bluetooth(found: &mut Vec<Found>) {
    use std::collections::HashMap;

    use super::devnode::{ids, locate, property, text, BATTERY, BLUETOOTH_CLASS, CONNECTED, CONTAINER, KEYBOARD_CLASS, MOUSE_CLASS, NAME, SYSTEM_CLASS};

    // What Windows made of each physical device (one container id per device): its keyboard and
    // mouse parts (sound endpoints are left out: a speaker has them as much as a headset). A
    // Bluetooth device's name often doesn't say what it is (issue #378: "Rockfall 3 WL" is a
    // keyboard), but the devices Windows made for it do.
    let container = |node: u32| property(node, &CONTAINER).filter(|c| c.len() == 16);
    let mut kinds: HashMap<Vec<u8>, u8> = HashMap::new();
    for (class, bit) in [(KEYBOARD_CLASS, 1u8), (MOUSE_CLASS, 2u8)] {
        for id in ids(class) {
            let Some(node) = locate(&id) else { continue };
            let Some(c) = container(node) else { continue };
            *kinds.entry(c).or_default() |= bit;
        }
    }
    let type_of = |node: u32| container(node).and_then(|c| kinds.get(&c).copied()).and_then(type_of_kinds);

    // Classic Bluetooth device nodes (BTHENUM\DEV_<mac>\...), by address: their name and link
    // state. LE devices with a level Windows shows are listed from here too (BTHLE\DEV_...).
    let mut devices: HashMap<String, u32> = HashMap::new();
    for id in ids(BLUETOOTH_CLASS) {
        let Some(node) = locate(&id) else { continue };
        if let Some(mac) = classic_mac(&id.text) {
            devices.insert(mac, node);
        }
        let Some(battery) = property(node, &BATTERY).filter(|b| !b.is_empty()) else { continue };
        let Some(connected) = link_state(property(node, &CONNECTED).as_deref()) else { return };
        let name = text(property(node, &NAME)).unwrap_or_else(|| "Bluetooth device".into());
        found.push(bluetooth_entry(&id.text, name, battery[0], connected, type_of(node)));
    }
    // Classic headsets: Windows keeps the battery on the Hands-Free service node (System class),
    // whose own link state reads false. Name and link state come from the device node instead.
    for id in ids(SYSTEM_CLASS) {
        if !is_bthenum(&id.text) {
            continue;
        }
        let Some(node) = locate(&id) else { continue };
        let Some(battery) = property(node, &BATTERY).filter(|b| !b.is_empty()) else { continue };
        let Some(&device) = service_mac(&id.text).and_then(|mac| devices.get(&mac)) else { continue };
        if property(device, &BATTERY).is_some() {
            continue; // already listed from the device node
        }
        let Some(connected) = link_state(property(device, &CONNECTED).as_deref()) else { return };
        let name = text(property(device, &NAME))
            .or_else(|| text(property(node, &NAME)))
            .unwrap_or_else(|| "Bluetooth headset".into());
        found.push(bluetooth_entry(&id.text, name, battery[0], connected, type_of(device)));
    }
}

#[cfg(windows)]
mod xinput {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use windows::core::{s, w, PCSTR, PCWSTR};
    use windows::Win32::UI::Input::XboxController::{BATTERY_DEVTYPE, XINPUT_BATTERY_INFORMATION};

    pub(super) type GetBatteryInformation =
        unsafe extern "system" fn(u32, BATTERY_DEVTYPE, *mut XINPUT_BATTERY_INFORMATION) -> u32;

    /// XInputGetBatteryInformation from xinput1_4.dll, loaded on first use. SystemBatteries.cs
    /// skipped the controllers when the DLL or the function was missing (DllNotFoundException,
    /// EntryPointNotFoundException); importing it statically would instead keep the whole app from
    /// starting on such a system. Loaded from System32 only.
    pub(super) fn battery_function() -> Option<GetBatteryInformation> {
        static LOADED: OnceLock<Option<GetBatteryInformation>> = OnceLock::new();
        *LOADED.get_or_init(|| {
            windows::core::link!("kernel32.dll" "system" fn LoadLibraryExW(name: PCWSTR, file: *mut c_void, flags: u32) -> *mut c_void);
            windows::core::link!("kernel32.dll" "system" fn GetProcAddress(module: *mut c_void, name: PCSTR) -> *mut c_void);
            const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
            // SAFETY: plain Win32 calls with NUL-terminated literals; the module stays loaded for
            // the life of the process, so the function pointer stays valid.
            unsafe {
                let module = LoadLibraryExW(w!("xinput1_4.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
                if module.is_null() {
                    return None;
                }
                let function = GetProcAddress(module, s!("XInputGetBatteryInformation"));
                if function.is_null() {
                    return None;
                }
                Some(std::mem::transmute::<*mut c_void, GetBatteryInformation>(function))
            }
        })
    }
}

#[cfg(windows)]
fn xinput(found: &mut Vec<Found>) {
    use windows::Win32::UI::Input::XboxController::{BATTERY_DEVTYPE_GAMEPAD, XINPUT_BATTERY_INFORMATION};

    const ALKALINE: u8 = 2;
    const RECHARGEABLE: u8 = 3; // BATTERY_TYPE_NIMH

    let Some(get_battery) = xinput::battery_function() else { return };
    for slot in 0..4u32 {
        let mut info = XINPUT_BATTERY_INFORMATION::default();
        // SAFETY: `info` is a valid out pointer for the call.
        if unsafe { get_battery(slot, BATTERY_DEVTYPE_GAMEPAD, &mut info) } != 0 {
            continue; // no controller in this slot
        }
        // Wired pads report neither type.
        if info.BatteryType.0 != ALKALINE && info.BatteryType.0 != RECHARGEABLE {
            continue;
        }
        found.push(Found {
            id: format!("xinput:{slot}"),
            name: format!("Xbox controller {}", slot + 1),
            kind: "xinput".into(),
            capacity: xinput_level(info.BatteryLevel.0),
            connected: true,
            device_type: None,
            charging: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // SystemBatteries.cs TypeOf (issue #378): only a clear answer
    #[test]
    fn a_container_with_only_a_keyboard_or_only_a_mouse_gives_its_type() {
        assert_eq!(type_of_kinds(1), Some("keyboard"));
        assert_eq!(type_of_kinds(2), Some("mouse"));
        assert_eq!(type_of_kinds(3), None, "a gaming mouse often has a keyboard part too");
        assert_eq!(type_of_kinds(0), None);
        let d = bluetooth_entry("BTHLE-DEV_F01C8A5CEAC2", "Rockfall 3 WL".into(), 80, true, Some("keyboard"));
        assert_eq!(d.device_type.as_deref(), Some("keyboard"));
    }

    #[test]
    fn classic_device_nodes_give_their_address() {
        let id = r"BTHENUM\DEV_143A9AE2EA5C\8&39064831&0&BLUETOOTHDEVICE_143A9AE2EA5C";
        assert_eq!(classic_mac(id).as_deref(), Some("143A9AE2EA5C"));
        assert_eq!(classic_mac(r"bthenum\dev_d228599c0140\x").as_deref(), Some("D228599C0140"));
        // LE devices, services and radios are not Classic device nodes
        assert_eq!(classic_mac(r"BTHLE\Dev_d228599c0140\8&1420c792&0&d228599c0140"), None);
        assert_eq!(classic_mac(r"BTHENUM\{0000110e-0000-1000-8000-00805f9b34fb}_LOCALMFG&0002\8&3&0&28FA19BEA572_C00000000"), None);
        assert_eq!(classic_mac(r"BTHENUM\DEV_143A9AE2EA5C"), None); // the trailing backslash is part of the match
        assert_eq!(classic_mac(r"USB\VID_8087&PID_0AA7\6&5DF280E&0&17"), None);
    }

    #[test]
    fn service_nodes_give_their_device_address() {
        let hands_free = r"BTHENUM\{0000111e-0000-1000-8000-00805f9b34fb}_LOCALMFG&0002\7&2d9b7f5&0&d228599c0140_C00000000";
        assert_eq!(service_mac(hands_free).as_deref(), Some("D228599C0140"));
        let avrcp = r"BTHENUM\{0000110E-0000-1000-8000-00805F9B34FB}_VID&0001004C_PID&2014\8&39064831&0&10B588990047_C00000000";
        assert_eq!(service_mac(avrcp).as_deref(), Some("10B588990047"));
        assert_eq!(service_mac(r"BTHENUM\DEV_143A9AE2EA5C\8&39064831&0&BLUETOOTHDEVICE_143A9AE2EA5C"), None);
        assert_eq!(service_mac(r"x&10B588990047_C00000000\more"), None); // anchored at the end
    }

    #[test]
    fn service_nodes_are_found_by_prefix_in_any_case() {
        assert!(is_bthenum(r"BTHENUM\{0000111e}"));
        assert!(is_bthenum(r"bthenum\x"));
        assert!(!is_bthenum(r"BTHENUMX"));
        assert!(!is_bthenum(r"ACPI\PNP0A08"));
        assert!(!is_bthenum("BTH"));
        assert!(!is_bthenum("BTHENUM\u{e9}")); // no panic on a multi-byte character at the cut
    }

    #[test]
    fn link_state_follows_the_csharp_helper() {
        assert_eq!(link_state(None), Some(true)); // no property: connected
        assert_eq!(link_state(Some(&[0xff])), Some(true));
        assert_eq!(link_state(Some(&[0x01])), Some(true));
        assert_eq!(link_state(Some(&[0x00])), Some(false));
        assert_eq!(link_state(Some(&[])), None); // C# threw: the Bluetooth scan stops there
    }

    #[test]
    fn xinput_levels() {
        assert_eq!(xinput_level(0), 5);
        assert_eq!(xinput_level(1), 35);
        assert_eq!(xinput_level(2), 65);
        assert_eq!(xinput_level(3), 100);
        assert_eq!(xinput_level(7), 100); // Math.Min(level, 3)
    }

    #[test]
    fn bluetooth_entries_look_like_the_helpers_json() {
        let d = bluetooth_entry(r"BTHLE\Dev_d228599c0140\8&1420c792&0&d228599c0140", "MX Master 4".into(), 95, false, None);
        assert_eq!(
            serde_json::to_string(&d).unwrap(),
            r#"{"id":"bt:BTHLE\\Dev_d228599c0140\\8&1420c792&0&d228599c0140","name":"MX Master 4","kind":"bluetooth","capacity":95,"connected":false}"#
        );
    }

    /// Reads this PC's device manager and XInput (nothing is sent to any device, except the
    /// level request to a Misiom dongle with Misiom's driver, should one be there).
    #[cfg(windows)]
    #[test]
    fn a_real_scan_gives_well_formed_entries() {
        for d in read_windows() {
            let bluetooth = d.id.starts_with("bt:") && d.kind == "bluetooth";
            let xbox = d.id.starts_with("xinput:") && d.kind == "xinput" && d.connected && d.capacity <= 100;
            let misiom = d.id.starts_with("audio:") && d.kind == "misiom" && (1..=100).contains(&d.capacity);
            assert!(bluetooth || xbox || misiom, "{d:?}");
        }
    }
}
