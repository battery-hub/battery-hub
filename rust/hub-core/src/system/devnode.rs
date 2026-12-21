//! cfgmgr32 calls shared by the Windows scan (scan.rs) and the Bluetooth LE read (ble.rs): the
//! small wrappers batteries/SystemBatteries.cs and batteries/BleBatteries.cs each declare
//! (`Ids`, `Read`, `Text`). The device manager is asked directly: the Get-PnpDevice cmdlets the
//! first PowerShell version tried take over 10 seconds.

use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_Locate_DevNodeW,
    CM_GETIDLIST_FILTER_CLASS, CM_GETIDLIST_FILTER_PRESENT, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::DEVPROPTYPE;
use windows::Win32::Foundation::DEVPROPKEY;

/// Setup class of Bluetooth device nodes: radios, Classic devices (BTHENUM\DEV_<mac>\...) and
/// LE devices (BTHLE\DEV_<mac>\...).
pub(super) const BLUETOOTH_CLASS: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
/// Setup class "System", where Windows puts the Classic Bluetooth service nodes (Hands-Free...).
pub(super) const SYSTEM_CLASS: &str = "{4d36e97d-e325-11ce-bfc1-08002be10318}";

const fn key(fmtid: u128, pid: u32) -> DEVPROPKEY {
    DEVPROPKEY { fmtid: GUID::from_u128(fmtid), pid }
}

/// The Bluetooth battery level Windows shows in Settings (one byte).
pub(super) const BATTERY: DEVPROPKEY = key(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5, 2);
/// Whether the device is connected now (a DEVPROP_BOOLEAN: 0 or 0xFF).
pub(super) const CONNECTED: DEVPROPKEY = key(0x83da6326_97a6_4088_9453_a1923f573b29, 15);
/// The name Windows shows (DEVPKEY_NAME).
pub(super) const NAME: DEVPROPKEY = key(0xb725f130_47ef_101a_a5f1_02608c9eebac, 10);
/// DEVPKEY_Device_ContainerId: one id per physical device, shared by every device node Windows
/// made for it (a GUID, 16 bytes).
pub(super) const CONTAINER: DEVPROPKEY = key(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c, 2);
/// Setup classes Keyboard and Mouse.
pub(super) const KEYBOARD_CLASS: &str = "{4d36e96b-e325-11ce-bfc1-08002be10318}";
pub(super) const MOUSE_CLASS: &str = "{4d36e96f-e325-11ce-bfc1-08002be10318}";

/// The C# helpers read every property into a 512-byte buffer; a bigger one counts as absent.
const PROPERTY_BUFFER: usize = 512;

/// A device instance id, as Windows listed it (for CM_Locate_DevNodeW) and as text.
pub(super) struct DeviceId {
    /// NUL-terminated UTF-16, exactly as the list had it.
    wide: Vec<u16>,
    pub text: String,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The ids in a REG_MULTI_SZ style list: NUL-separated, empty entries dropped (C#
/// `Split('\0', RemoveEmptyEntries)`).
fn split_list(buffer: &[u16]) -> Vec<Vec<u16>> {
    buffer.split(|&c| c == 0).filter(|id| !id.is_empty()).map(<[u16]>::to_vec).collect()
}

/// C# `Ids(classGuid)`: the present device nodes of one setup class. Empty when either call
/// fails, as there (no second try when the list grew in between; the next scan sees it).
pub(super) fn ids(class: &str) -> Vec<DeviceId> {
    let filter = wide(class);
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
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
    split_list(&buffer)
        .into_iter()
        .map(|mut id| {
            let text = String::from_utf16_lossy(&id);
            id.push(0);
            DeviceId { wide: id, text }
        })
        .collect()
}

/// The container id of a present device, by its instance id: 32 lowercase hex digits, as in the
/// registry's `ContainerID` without its dashes and braces.
pub(super) fn container_of(instance: &str) -> Option<String> {
    let node = locate(&DeviceId { wide: wide(instance), text: instance.to_string() })?;
    guid_digits(&property(node, &CONTAINER)?)
}

/// A GUID property's 16 bytes: the first three fields are little-endian, the last eight bytes are not.
fn guid_digits(bytes: &[u8]) -> Option<String> {
    let b: [u8; 16] = bytes.try_into().ok()?;
    Some([3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15].iter().map(|&i| format!("{:02x}", b[i])).collect())
}

/// CM_Locate_DevNodeW: the device node of a present device.
pub(super) fn locate(id: &DeviceId) -> Option<u32> {
    let mut node = 0u32;
    // SAFETY: `id.wide` is NUL-terminated; `node` is a valid out pointer.
    let result = unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(id.wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) };
    (result == CR_SUCCESS).then_some(node)
}

/// C# `Read(node, key)`: the property's raw bytes, `None` when the node doesn't have it (or it is
/// over 512 bytes). A present but empty property gives an empty vec, not `None`.
pub(super) fn property(node: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    let mut kind = DEVPROPTYPE(0);
    let mut buffer = vec![0u8; PROPERTY_BUFFER];
    let mut size = PROPERTY_BUFFER as u32;
    // SAFETY: `buffer` holds `size` bytes; every pointer is valid for the call.
    let result =
        unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(buffer.as_mut_ptr()), &mut size, 0) };
    if result != CR_SUCCESS {
        return None;
    }
    buffer.truncate(size as usize);
    Some(buffer)
}

/// C# `Text(value)`: a string property (UTF-16LE) without its trailing NULs; `None` when absent.
pub(super) fn text(value: Option<Vec<u8>>) -> Option<String> {
    value.map(|bytes| utf16_text(&bytes))
}

/// `Encoding.Unicode.GetString(bytes).TrimEnd('\0')`: broken surrogates and a lone last byte
/// become U+FFFD, as .NET decodes them.
fn utf16_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
    let mut text = String::from_utf16_lossy(&units);
    if bytes.len() % 2 == 1 {
        text.push('\u{fffd}');
    }
    text.trim_end_matches('\0').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16le(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn names_are_utf16_without_trailing_nuls() {
        assert_eq!(text(None), None);
        assert_eq!(text(Some(Vec::new())), Some(String::new())); // present but empty is not absent
        assert_eq!(text(Some(utf16le("MX Master 4\0"))), Some("MX Master 4".into()));
        assert_eq!(text(Some(utf16le("Alex\u{2019}s AirPods\0\0"))), Some("Alex\u{2019}s AirPods".into()));
        // only trailing NULs go
        assert_eq!(text(Some(utf16le("a\0b\0"))), Some("a\0b".into()));
        // a lone last byte and a broken surrogate decode as U+FFFD, as .NET's GetString does
        assert_eq!(text(Some(vec![0x41, 0x00, 0x42])), Some("A\u{fffd}".into()));
        assert_eq!(text(Some(vec![0x00, 0xd8, 0x41, 0x00])), Some("\u{fffd}A".into()));
    }

    #[test]
    fn container_ids_read_as_in_the_registry() {
        let bytes = [0x33, 0x22, 0x11, 0xaa, 0x55, 0x44, 0xef, 0x11, 0x90, 0xb2, 0xe8, 0x48, 0xb8, 0xc8, 0x20, 0x00];
        assert_eq!(guid_digits(&bytes).as_deref(), Some("aa112233445511ef90b2e848b8c82000")); // {aa112233-4455-11ef-90b2-e848b8c82000}
        assert_eq!(guid_digits(&bytes[..15]), None);
        assert_eq!(guid_digits(&[]), None);
        assert_eq!(container_of(r"HID\VID_FFFF&PID_FFFF\NOT_THERE"), None);
    }

    #[test]
    fn id_lists_split_on_nul() {
        let list: Vec<u16> = "BTHENUM\\DEV_1\0BTHLE\\DEV_2\0\0".encode_utf16().collect();
        let ids: Vec<String> = split_list(&list).iter().map(|id| String::from_utf16_lossy(id)).collect();
        assert_eq!(ids, ["BTHENUM\\DEV_1", "BTHLE\\DEV_2"]);
        assert!(split_list(&[0, 0]).is_empty());
        assert!(split_list(&[]).is_empty());
    }

    #[test]
    fn property_keys_are_the_csharp_ones() {
        assert_eq!(format!("{:?}", BATTERY.fmtid).to_lowercase(), "104ea319-6ee2-4701-bd47-8ddbf425bbe5");
        assert_eq!(BATTERY.pid, 2);
        assert_eq!(format!("{:?}", CONNECTED.fmtid).to_lowercase(), "83da6326-97a6-4088-9453-a1923f573b29");
        assert_eq!(CONNECTED.pid, 15);
        assert_eq!(NAME, windows::Win32::Devices::Properties::DEVPKEY_NAME);
    }
}
