//! A physical product shows up as several HID "collections" (interfaces). They are grouped by
//! vendor + product + serial (or Windows container, see [`group`]) so the rest of the app deals
//! with one logical device that has several usage-page channels underneath it. Port of src/main/hid/catalog.js.
//!
//! node-hid leaves `usagePage` and `usage` out of a device's info when they are 0, so in JS they
//! are `undefined` then. Here they are plain numbers and **0 means absent**:
//! - JS `c.usage === undefined` / `c.usage == null`  ->  `c.usage == 0`
//! - JS `c.usagePage >= 0xff00` is false for an absent page, and so is `0 >= 0xff00` here.

use std::collections::HashSet;
use std::ffi::{CStr, CString};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub path: CString,
    /// 0 = absent (see the module docs).
    pub usage_page: u16,
    /// 0 = absent (see the module docs).
    pub usage: u16,
    pub interface: i32,
}

/// The Bluetooth HID services in a Windows HID path: Classic HID (1124) and HID over GATT (1812).
/// playstation.js tests the first; support/diagnostics.js both.
pub const BLUETOOTH_HID_SERVICES: [&str; 2] = ["00001124-0000-1000-8000-00805f9b34fb", "00001812-0000-1000-8000-00805f9b34fb"];

impl Channel {
    pub fn path_str(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    /// This collection is reached over Bluetooth: its path names a Bluetooth HID service.
    pub fn is_bluetooth(&self) -> bool {
        let path = self.path_str().to_ascii_lowercase();
        BLUETOOTH_HID_SERVICES.iter().any(|service| path.contains(service))
    }
}

/// A device paired to a Logitech Lightspeed receiver, split out of the receiver by
/// drivers::lightspeed::expand_receivers (JS `device.receiver`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receiver {
    pub slot: u8,
    pub wpid: u16,
    pub kind: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalDevice {
    /// "vendor:product:serial", in decimal like the Electron app's store keys; without a serial
    /// "vendor:product:~<container>" (see [`group`]). A receiver child adds ":<wpid hex4>".
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    /// The HID product string, trimmed, with `_` turned into spaces; with none, [`fallback_name`]
    /// ("Razer <name>" for Razer ids, else "Unknown device").
    pub product: String,
    pub manufacturer: String,
    /// The HID serial number, or "".
    pub serial: String,
    pub channels: Vec<Channel>,
    /// Set on a receiver child (JS `device.receiver`).
    pub receiver: Option<Receiver>,
    /// Set on a receiver whose children were listed (JS `device.expanded`).
    pub expanded: bool,
    /// The card id this device is read for, when it is another card's device on its cable
    /// (JS `device.savedAs`, see poller.js attemptRead).
    pub saved_as: Option<String>,
    /// What the device itself says it is, for its icon: a Logitech receiver's pairing kind
    /// ("keyboard", "mouse"; JS `device.deviceType`), since a short name like "G913 TKL" can't tell.
    pub device_type: Option<&'static str>,
}

impl LogicalDevice {
    /// catalog.js `findChannel(device, usagePage, usage)`: among the collections on the page, the
    /// one with this usage, else the first on the page. `usage: None` is JS `undefined`, which
    /// matches a collection whose usage is absent (0) first.
    pub fn find_channel(&self, usage_page: u16, usage: Option<u16>) -> Option<&Channel> {
        let target = usage.unwrap_or(0);
        let mut on_page = self.channels.iter().filter(|c| c.usage_page == usage_page).peekable();
        let first = on_page.peek().copied();
        self.channels
            .iter()
            .find(|c| c.usage_page == usage_page && c.usage == target)
            .or(first)
    }

    pub fn has_collection(&self, usage_page: u16, usage: u16) -> bool {
        self.channels.iter().any(|c| c.usage_page == usage_page && c.usage == usage)
    }

    /// Every collection of it is reached over Bluetooth (all, not any: collections of two units
    /// with the same serial can be grouped together, and one of them may be on USB).
    pub fn is_bluetooth(&self) -> bool {
        !self.channels.is_empty() && self.channels.iter().all(Channel::is_bluetooth)
    }

    /// "vvvv:pppp" in lowercase hex, as several drivers key their id lists.
    pub fn id_hex(&self) -> String {
        format!("{:04x}:{:04x}", self.vendor_id, self.product_id)
    }
}

/// A calibration profile for the generic driver, as the calibration wizard saves it
/// (see src/main/hid/drivers/generic.js). Field names match the saved JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub usage_page: u16,
    /// Absent in older profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<u16>,
    /// "feature" or "input".
    pub report_kind: String,
    pub report_id: u8,
    /// Bytes to request for feature reads.
    #[serde(default)]
    pub read_length: usize,
    /// Bytes to write before reading (input mode only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<Vec<u8>>,
    /// Index into the raw report (report id at 0).
    pub byte_offset: usize,
    /// Raw value meaning 0%.
    pub scale_min: f64,
    /// Raw value meaning 100%.
    pub scale_max: f64,
}

/// One hidapi enumeration entry, copied out so grouping can be tested without hardware.
#[derive(Debug, Clone)]
pub struct RawInfo {
    pub path: CString,
    pub vendor_id: u16,
    pub product_id: u16,
    pub serial: String,
    pub product: String,
    pub manufacturer: String,
    pub usage_page: u16,
    pub usage: u16,
    pub interface: i32,
}

/// catalog.js `fallbackName`: some devices give Windows no product name (Razer's Mouse Dock Pro and
/// DeathAdder V3 Pro dongle, #336 #259). For Razer ids the name comes from the list the Razer driver
/// reads them by, each word capitalised (JS `/\b\w/g`); anything else is "Unknown device".
pub fn fallback_name(vendor_id: u16, product_id: u16) -> String {
    let razer = if vendor_id == 0x1532 {
        crate::drivers::razer_devices::RAZER_DEVICES.iter().find(|(pid, _, _)| *pid == product_id)
    } else {
        None
    };
    let Some((_, _, name)) = razer else {
        return "Unknown device".to_string();
    };
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::from("Razer ");
    let mut previous_word = false;
    for c in name.chars() {
        out.push(if word(c) && !previous_word { c.to_ascii_uppercase() } else { c });
        previous_word = word(c);
    }
    out
}

/// catalog.js `instanceOfPath`: the Windows instance id of the device behind a HID path.
///
/// ```text
/// path      \\?\hid#vid_1234&pid_5678&mi_02&col01#8&2a3b4c5d&0&0000#{4d1e55b2-...}
/// instance  HID\VID_1234&PID_5678&MI_02&COL01\8&2A3B4C5D&0&0000
/// ```
pub fn instance_of_path(path: &str) -> Option<String> {
    let mut parts = path.split('#');
    let (root, device, instance) = (parts.next()?, parts.next()?, parts.next()?);
    root.to_ascii_lowercase().ends_with("hid").then(|| format!(r"HID\{device}\{instance}").to_uppercase())
}

/// catalog.js `groupDevices`: group raw hidapi entries into logical devices, keeping first-seen
/// order. `container_of` gives the Windows container id of a path (32 hex digits).
///
/// Windows gives every physical device a container id, shared by all its collections. Many dongles
/// report no serial number, so two of the same model (two identical mice, each on its own dongle)
/// would be one device here and only one of them would ever be read (PR #551). So a device without a
/// serial is "vendor:product:~<first 12 digits of its container>", or "vendor:product:" when Windows
/// has none. A serialless collection of a model that also has collections with a serial is the case
/// of issue #536 (Windows lost the serial on one collection): it keeps "vendor:product:", which
/// [`share_serialless`] and the cards made from it rely on.
pub fn group(raw: impl IntoIterator<Item = RawInfo>, mut container_of: impl FnMut(&CStr) -> Option<String>) -> Vec<LogicalDevice> {
    let raw: Vec<RawInfo> = raw.into_iter().collect();
    let with_serial: HashSet<(u16, u16)> = raw.iter().filter(|i| !i.serial.is_empty()).map(|i| (i.vendor_id, i.product_id)).collect();
    let mut out: Vec<LogicalDevice> = Vec::new();
    for info in raw {
        let mut id = format!("{}:{}:{}", info.vendor_id, info.product_id, info.serial);
        if info.serial.is_empty() && !with_serial.contains(&(info.vendor_id, info.product_id)) {
            if let Some(container) = container_of(&info.path) {
                id.push('~');
                id.extend(container.chars().take(12));
            }
        }
        let channel = Channel { path: info.path, usage_page: info.usage_page, usage: info.usage, interface: info.interface };
        if let Some(d) = out.iter_mut().find(|d| d.id == id) {
            d.channels.push(channel);
        } else {
            // JS `(info.product || '').trim() || fallbackName(info)` (JS's whitespace set exactly)
            let trimmed = crate::support::js::trim(&info.product);
            let product = if trimmed.is_empty() { fallback_name(info.vendor_id, info.product_id) } else { trimmed.to_string() };
            out.push(LogicalDevice {
                id,
                vendor_id: info.vendor_id,
                product_id: info.product_id,
                product: product.replace('_', " "),
                manufacturer: info.manufacturer,
                serial: info.serial,
                channels: vec![channel],
                receiver: None,
                expanded: false,
                saved_as: None,
                device_type: None,
            });
        }
    }
    share_serialless(&mut out);
    out
}

/// catalog.js `shareSerialless` (upgrade-electron 1dde599): Windows sometimes fails to read the
/// serial number on one collection of a device and not on the others, so that collection lands in
/// a group of its own, with no serial. Issue #536: a Razer DeathAdder V2 X HyperSpeed's group had
/// every collection but the mouse one, the only one Razer's request goes to. When exactly one group
/// of the same device has a serial, it gets the serialless group's collections too. The serialless
/// group stays, so a card made from it keeps working.
pub fn share_serialless(groups: &mut [LogicalDevice]) {
    for bare in 0..groups.len() {
        if !groups[bare].serial.is_empty() {
            continue;
        }
        let (vendor_id, product_id) = (groups[bare].vendor_id, groups[bare].product_id);
        let named: Vec<usize> = (0..groups.len())
            .filter(|&i| i != bare && !groups[i].serial.is_empty() && groups[i].vendor_id == vendor_id && groups[i].product_id == product_id)
            .collect();
        let [into] = named[..] else { continue };
        for c in groups[bare].channels.clone() {
            let has = groups[into].channels.iter().any(|o| {
                o.path == c.path || (o.usage_page == c.usage_page && o.usage == c.usage && o.interface == c.interface)
            });
            if !has {
                groups[into].channels.push(c);
            }
        }
    }
}

/// A logical device for tests: `channels` as (usage_page, usage) pairs, paths "p0", "p1", ...
pub fn test_device(vendor_id: u16, product_id: u16, product: &str, channels: &[(u16, u16)]) -> LogicalDevice {
    LogicalDevice {
        id: format!("{vendor_id}:{product_id}:"),
        vendor_id,
        product_id,
        product: product.to_string(),
        manufacturer: String::new(),
        serial: String::new(),
        channels: channels
            .iter()
            .enumerate()
            .map(|(i, (page, usage))| Channel { path: CString::new(format!("p{i}")).unwrap(), usage_page: *page, usage: *usage, interface: -1 })
            .collect(),
        receiver: None,
        expanded: false,
        saved_as: None,
        device_type: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(path: &str, serial: &str, page: u16, usage: u16) -> RawInfo {
        RawInfo {
            path: CString::new(path).unwrap(),
            vendor_id: 0x3554,
            product_id: 0xf58a,
            serial: serial.into(),
            product: "VXE_NordicMouse".into(),
            manufacturer: "Compx".into(),
            usage_page: page,
            usage,
            interface: 1,
        }
    }

    #[test]
    fn bluetooth_is_read_from_the_hid_path() {
        let classic = r"\\?\HID#{00001124-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0CE6&Col01#9&1a2b3c&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let le = r"\\?\HID#{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&02045e_PID&0b13_REV&0509_aabbccddeeff#a&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let usb = r"\\?\HID#VID_054C&PID_0CE6&MI_03&Col01#8&2c3d4e&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let one = |paths: &[&str]| group(paths.iter().map(|p| raw(p, "aa:bb", 0x01, 0x05)).collect::<Vec<_>>(), |_| None).remove(0);
        assert!(one(&[classic]).is_bluetooth());
        assert!(one(&[le]).is_bluetooth());
        assert!(!one(&[usb]).is_bluetooth());
        // Two units grouped under one serial, one of them on USB: not said to be Bluetooth.
        assert!(!one(&[classic, usb]).is_bluetooth());
        let mut empty = one(&[classic]);
        empty.channels.clear();
        assert!(!empty.is_bluetooth());
    }

    #[test]
    fn collections_of_one_product_become_one_device() {
        let devices = group(vec![raw("a", "", 0x01, 0x02), raw("b", "", 0xff02, 0x02), raw("c", "X", 0x01, 0x02)], |_| None);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].id, "13652:62858:");
        assert_eq!(devices[0].channels.len(), 2);
        assert_eq!(devices[0].product, "VXE NordicMouse");
        assert_eq!(devices[0].find_channel(0xff02, None).unwrap().path_str(), "b");
    }

    // test/catalog.test.js 'a HID path maps to its registry instance id'
    #[test]
    fn a_hid_path_maps_to_its_instance_id() {
        let path = r"\\?\hid#vid_3554&pid_f58a&mi_02&col01#8&2222aaaa&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(instance_of_path(path).as_deref(), Some(r"HID\VID_3554&PID_F58A&MI_02&COL01\8&2222AAAA&0&0000"));
        for other in ["/dev/hidraw0", "", "a#b", r"\\?\usb#vid_1#2#{3}"] {
            assert_eq!(instance_of_path(other), None, "{other}");
        }
    }

    // test/catalog.test.js 'two identical dongles without a serial become two devices, each with all
    // its collections'
    #[test]
    fn two_identical_dongles_without_a_serial_become_two_devices() {
        let two = vec![raw("a0", "", 0x01, 1), raw("a2", "", 0xff00, 1), raw("b0", "", 0x01, 1), raw("b2", "", 0xff00, 1)];
        let devices = group(two, |p| Some(format!("{}000011ef90b2e848b8c82000", if p.to_bytes()[0] == b'a' { "aaaaaaaa" } else { "bbbbbbbb" })));
        assert_eq!(devices.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["13652:62858:~aaaaaaaa0000", "13652:62858:~bbbbbbbb0000"]);
        for d in &devices {
            assert_eq!(d.channels.iter().map(|c| c.usage_page).collect::<Vec<_>>(), [0x01, 0xff00]);
            assert_eq!(d.serial, "");
            // the container part is no Bluetooth address
            assert_eq!(crate::identity::identity_of_live(d), None);
            assert_eq!(crate::identity::identity_of(None, &d.id, None), None);
        }
    }

    // test/catalog.test.js 'a serial still decides, and without a container id the old id stays'
    #[test]
    fn a_serial_still_decides_and_without_a_container_the_old_id_stays() {
        let container = |_: &CStr| Some("aaaaaaaa000011ef90b2e848b8c82000".to_string());
        let ids = |d: &[LogicalDevice]| d.iter().map(|d| d.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&group(vec![raw("x", "ABC", 1, 1), raw("y", "ABC", 0xff00, 1)], container)), ["13652:62858:ABC"]);
        assert_eq!(ids(&group(vec![raw("x", "", 1, 1), raw("y", "", 0xff00, 1)], |_| None)), ["13652:62858:"]);
        // 'a collection that lost its serial (#536) keeps the serialless id and still joins its device'
        let lost = group(vec![raw("a", "SER1", 0x01, 1), raw("b", "SER1", 0xff00, 1), raw("c", "", 0x0c, 1)], container);
        assert_eq!(ids(&lost), ["13652:62858:SER1", "13652:62858:"]);
        assert_eq!(lost[0].channels.len(), 3);
        // another model's serial says nothing about this one
        let other = RawInfo { product_id: 1, ..raw("o", "S", 1, 1) };
        assert_eq!(ids(&group(vec![other, raw("x", "", 1, 1)], container)), ["13652:1:S", "13652:62858:~aaaaaaaa0000"]);
    }

    // test/research-1210 'Razer devices with no product name get their name from the Razer list (#336 #259)'
    #[test]
    fn razer_devices_with_no_product_name_get_their_name_from_the_razer_list() {
        assert_eq!(fallback_name(0x1532, 0x00a4), "Razer Mouse Dock Pro");
        assert_eq!(fallback_name(0x1234, 0x00a4), "Unknown device");
        assert_eq!(fallback_name(0x1532, 0xfffe), "Unknown device");
        let named = |vendor_id: u16, product_id: u16, product: &str| {
            group(vec![RawInfo { vendor_id, product_id, product: product.into(), ..raw("a", "", 1, 2) }], |_| None).remove(0).product
        };
        assert_eq!(named(0x1532, 0x00a4, ""), "Razer Mouse Dock Pro");
        assert_eq!(named(0x1532, 0x00a4, "  "), "Razer Mouse Dock Pro"); // blank is no name
        assert_eq!(named(0x1532, 0x00a4, " Razer_Dock "), "Razer Dock"); // a name is trimmed, then _ -> space
        // JS String.prototype.trim's set: U+FEFF and U+3000 go, U+0085 (NEL) stays
        assert_eq!(named(0x1532, 0x00a4, "\u{feff}\u{3000}Dock\u{a0}"), "Dock");
        assert_eq!(named(0x1532, 0x00a4, "\u{85}"), "\u{85}");
        assert_eq!(named(0x1532, 0x00a4, "\u{85}x\u{85}"), "\u{85}x\u{85}");
        assert_eq!(named(0x3554, 0xf58a, ""), "Unknown device");
        let orochi = crate::drivers::razer_devices::RAZER_DEVICES.iter().find(|d| d.2 == "orochi v2 (2026) receiver").unwrap();
        assert_eq!(fallback_name(0x1532, orochi.0), "Razer Orochi V2 (2026) Receiver"); // node's answer
        // every Razer name: capitalised word by word, as JS /\b\w/g does
        for (pid, _, name) in crate::drivers::razer_devices::RAZER_DEVICES {
            let js: String = name
                .split(' ')
                .map(|w| {
                    let mut c = w.chars();
                    c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" ");
            if name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') {
                assert_eq!(fallback_name(0x1532, *pid), format!("Razer {js}"), "{pid:04x}");
            }
        }
    }

    #[test]
    fn find_channel_follows_catalog_js() {
        let d = test_device(1, 2, "x", &[(0xff00, 0x01), (0xff00, 0x00), (0xff00, 0x02)]);
        // usage given: that one
        assert_eq!(d.find_channel(0xff00, Some(0x02)).unwrap().path_str(), "p2");
        // usage given but missing: the first on the page
        assert_eq!(d.find_channel(0xff00, Some(0x07)).unwrap().path_str(), "p0");
        // JS undefined matches the collection with no usage first
        assert_eq!(d.find_channel(0xff00, None).unwrap().path_str(), "p1");
        assert!(d.find_channel(0xff01, None).is_none());
    }

    // test/check-1217.test.js 'a collection Windows gave no serial joins the one group of that
    // device that has one (#536)'
    #[test]
    fn a_serialless_collection_joins_the_one_group_of_that_device_with_a_serial() {
        let ch = |path: &str, usage_page: u16, usage: u16, interface: i32| Channel { path: CString::new(path).unwrap(), usage_page, usage, interface };
        let g = |serial: &str, channels: Vec<Channel>| LogicalDevice {
            id: format!("1532:156:{serial}"),
            serial: serial.into(),
            channels,
            ..test_device(0x1532, 0x009c, "", &[])
        };
        let paths = |d: &LogicalDevice| d.channels.iter().map(|c| c.path.to_str().unwrap().to_string()).collect::<Vec<_>>();
        let mut groups = vec![g("ABC", vec![ch("i1", 0x01, 0x06, 1), ch("i2", 0x0c, 0x01, 2)]), g("", vec![ch("i0", 0x01, 0x02, 0)])];
        share_serialless(&mut groups);
        assert_eq!(paths(&groups[0]), ["i1", "i2", "i0"]);
        assert_eq!(paths(&groups[1]), ["i0"], "kept for cards made from it");
        // two dongles of one model, each with a serial: a serialless collection can't tell which, so neither gets it
        let mut two = vec![g("A", vec![]), g("B", vec![]), g("", vec![ch("x", 1, 2, 0)])];
        share_serialless(&mut two);
        assert_eq!(two[0].channels.len() + two[1].channels.len(), 0);
        // a collection already there (same path, or same page, usage and interface) isn't added twice
        let mut dup = vec![g("S", vec![ch("a", 1, 2, 0)]), g("", vec![ch("b", 1, 2, 0), ch("a", 9, 9, 9)])];
        share_serialless(&mut dup);
        assert_eq!(paths(&dup[0]), ["a"]);
    }
}
