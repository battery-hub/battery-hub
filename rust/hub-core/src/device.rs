//! A physical product shows up as several HID "collections" (interfaces). They are grouped by
//! vendor + product + serial so the rest of the app deals with one logical device that has
//! several usage-page channels underneath it. Same rule as src/main/hid/catalog.js.

use std::ffi::CString;

#[derive(Debug, Clone)]
pub struct Channel {
    pub path: CString,
    pub usage_page: u16,
    pub usage: u16,
    pub interface: i32,
}

impl Channel {
    pub fn path_str(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

#[derive(Debug, Clone)]
pub struct LogicalDevice {
    /// "vendor:product:serial", in decimal like the Electron app's store keys.
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub product: String,
    pub manufacturer: String,
    pub serial: String,
    pub channels: Vec<Channel>,
}

impl LogicalDevice {
    /// Several collections can share a usage page, so match on usage too when one is given;
    /// otherwise (or when nothing has that usage) the first collection on the page.
    pub fn find_channel(&self, usage_page: u16, usage: Option<u16>) -> Option<&Channel> {
        let mut on_page = self.channels.iter().filter(|c| c.usage_page == usage_page);
        match usage {
            Some(u) => self
                .channels
                .iter()
                .find(|c| c.usage_page == usage_page && c.usage == u)
                .or_else(|| on_page.next()),
            None => on_page.next(),
        }
    }

    pub fn has_collection(&self, usage_page: u16, usage: u16) -> bool {
        self.channels.iter().any(|c| c.usage_page == usage_page && c.usage == usage)
    }
}

/// The device type, which picks the tray picture (assets/tray/tray-<kind>-<level>.png).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Mouse,
    Keyboard,
    Headset,
    Controller,
    Other,
}

impl Kind {
    /// The name used in the tray picture files, or `None` for the plain battery.
    pub fn tray_name(self) -> Option<&'static str> {
        match self {
            Kind::Mouse => Some("mouse"),
            Kind::Keyboard => Some("keyboard"),
            Kind::Headset => Some("headset"),
            Kind::Controller => Some("controller"),
            Kind::Other => None,
        }
    }
}

/// Group raw hidapi entries into logical devices, keeping first-seen order.
pub fn group(raw: impl IntoIterator<Item = RawInfo>) -> Vec<LogicalDevice> {
    let mut out: Vec<LogicalDevice> = Vec::new();
    for info in raw {
        let id = format!("{}:{}:{}", info.vendor_id, info.product_id, info.serial);
        let channel = Channel {
            path: info.path,
            usage_page: info.usage_page,
            usage: info.usage,
            interface: info.interface,
        };
        if let Some(d) = out.iter_mut().find(|d| d.id == id) {
            d.channels.push(channel);
        } else {
            out.push(LogicalDevice {
                id,
                vendor_id: info.vendor_id,
                product_id: info.product_id,
                product: if info.product.is_empty() { "Unknown device".into() } else { info.product.replace('_', " ") },
                manufacturer: info.manufacturer,
                serial: info.serial,
                channels: vec![channel],
            });
        }
    }
    out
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
    fn collections_of_one_product_become_one_device() {
        let devices = group(vec![raw("a", "", 0x01, 0x02), raw("b", "", 0xff02, 0x02), raw("c", "X", 0x01, 0x02)]);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].id, "13652:62858:");
        assert_eq!(devices[0].channels.len(), 2);
        assert_eq!(devices[0].product, "VXE NordicMouse");
        assert_eq!(devices[0].find_channel(0xff02, None).unwrap().path_str(), "b");
    }
}
