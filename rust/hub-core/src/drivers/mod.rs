//! Device drivers, ported from src/main/hid/drivers/*.js on the `upgrade-electron` branch.
//! Each one says which devices it claims and how to read them. They are checked in the same
//! order as drivers/index.js `knownDrivers`; the first `matches` wins.
//!
//! The registry below is fixed: driver ports fill in their own module files and keep the struct
//! names used here.

use crate::{Hid, LogicalDevice, Profile, Reading, Res};

pub mod exchange;

pub mod akko;
pub mod atk_holtek;
pub mod atk_serial;
pub mod audeze;
pub mod barracuda_x;
pub mod beken;
pub mod bitmouse;
pub mod bloody;
pub mod bytech;
pub mod bytech_8k;
pub mod cherry;
pub mod compx;
pub mod controllers;
pub mod darmoshark;
pub mod corsair_nxp;
pub mod turtle_beach;
pub mod zowie;
pub mod elecom;
pub mod gearhub;
pub mod generic;
pub mod hidpp;
pub mod inspector;
pub mod inzone;
pub mod inzone_serial;
pub mod kraken_serial;
pub mod kysona;
pub mod lightspeed;
pub mod logitech_f2;
pub mod mchose;
pub mod mchose_mouse;
pub mod msi_gm41;
pub mod nintendo;
pub mod playstation;
pub mod pulse3d;
pub mod rapoo;
pub mod razer;
pub mod razer_devices;
pub mod rog_omni;
pub mod sinowealth;
pub mod table;
pub mod tabled;
pub mod yjx;

/// A battery protocol. Mirrors the JS driver objects:
/// `{ id, matches, readBattery, needsIdentify?, identify?, hasWiredIdentity?, eventDriven? }`.
pub trait Driver: Sync {
    /// Same id as the Electron driver ("atk-serial", "atkHoltek", ...), so saved cards carry over.
    fn id(&self) -> &'static str;

    /// Whether this driver reads this device.
    fn matches(&self, device: &LogicalDevice) -> bool;

    /// Read the battery. Errors are the JS messages (see lib.rs). `profile` is only used by the
    /// generic (calibrated) driver.
    fn read_battery(&self, hid: &mut Hid, device: &LogicalDevice, profile: Option<&Profile>) -> Res<Reading>;

    /// JS `needsIdentify`: the poller asks `identify` for an identity the device's ids don't show.
    fn needs_identify(&self) -> bool {
        false
    }

    /// JS `identify(device)`: an identity such as "mac:<hex>" or "logi:<model>:<unit>", or
    /// `Ok(None)` when the device has none to give.
    fn identify(&self, _hid: &mut Hid, _device: &LogicalDevice) -> Res<Option<String>> {
        Err("identify is not supported".into())
    }

    /// JS `hasWiredIdentity`: the device reappears under another product id on its cable.
    fn has_wired_identity(&self) -> bool {
        false
    }

    /// JS `eventDriven`: read by a long-lived listener instead of polls (MCHOSE V9 Turbo+).
    fn event_driven(&self) -> bool {
        false
    }

    /// hid-client.js SLOW_DRIVERS: allowed 20 s per read instead of 12 s.
    fn slow(&self) -> bool {
        false
    }
}

/// drivers/index.js `knownDrivers`, in order.
pub static KNOWN: &[&dyn Driver] = &[
    &atk_serial::AtkSerial,
    &kraken_serial::KrakenSerial,
    &compx::Compx,
    &kysona::Kysona,
    &mchose::Mchose,
    &mchose_mouse::MchoseMouse,
    &sinowealth::Sinowealth,
    &beken::Beken,
    &bitmouse::Bitmouse,
    &yjx::Yjx,
    &cherry::Cherry,
    &akko::Akko,
    &rapoo::Rapoo,
    &gearhub::Gearhub,
    &bytech::Bytech,
    &bytech_8k::Bytech8k,
    &msi_gm41::MsiGm41,
    &bloody::Bloody,
    &darmoshark::Darmoshark,
    &zowie::Zowie,
    &turtle_beach::TurtleBeach,
    &corsair_nxp::CorsairNxp,
    &atk_holtek::AtkHoltek,
    &rog_omni::RogOmni,
    &tabled::Tabled,
    &audeze::Audeze,
    &barracuda_x::BarracudaX,
    &logitech_f2::LogitechF2,
    &pulse3d::Pulse3d,
    &razer::Razer,
    &inzone::Inzone,
    &inzone_serial::InzoneSerial,
    &playstation::PlayStation,
    &nintendo::Nintendo,
    &controllers::Controllers,
    &elecom::Elecom,
    &hidpp::Hidpp,
];

/// drivers/index.js `detectDriver`: the first driver that claims the device.
pub fn detect(device: &LogicalDevice) -> Option<&'static dyn Driver> {
    KNOWN.iter().copied().find(|d| d.matches(device))
}

/// drivers/index.js `driverById`: unknown ids (and "generic") get the calibrated driver.
pub fn by_id(id: &str) -> &'static dyn Driver {
    KNOWN.iter().copied().find(|d| d.id() == id).unwrap_or(&generic::Generic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_match_the_js_ones() {
        let ids: Vec<&str> = KNOWN.iter().map(|d| d.id()).collect();
        assert_eq!(
            ids,
            [
                "atk-serial", "kraken-serial", "compx", "kysona", "mchose", "mchose-mouse", "sinowealth", "beken",
                "bitmouse", "yjx", "cherry", "akko", "rapoo", "gearhub", "bytech", "bytech-8k", "msi-gm41", "bloody", "darmoshark", "zowie", "turtle-beach", "corsair-nxp", "atkHoltek", "rog-omni",
                "tabled", "audeze", "barracuda-x", "logitech-f2", "pulse3d", "razer", "inzone", "inzone-serial", "playstation",
                "nintendo", "controllers", "elecom", "hidpp"
            ]
        );
        assert_eq!(by_id("nope").id(), "generic");
    }
}
