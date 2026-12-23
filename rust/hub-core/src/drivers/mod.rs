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
pub mod cosmic_byte;
pub mod corsair_nxp;
pub mod turtle_beach;
pub mod zowie;
pub mod elecom;
pub mod gearhub;
pub mod glorious_v2;
pub mod rawm;
pub mod hs6209;
pub mod hyperx_instant_pair;
pub mod generic;
pub mod hidpp;
pub mod inspector;
pub mod inzone;
pub mod inzone_serial;
pub mod kraken_serial;
pub mod kysona;
pub mod lightspeed;
pub mod listen;
pub mod logitech_f2;
pub mod logitech_g435;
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
    // ATK's 8K keyboard receivers (bytech-8k) share 373b with the Kysona mice (upgrade-electron 5b32f6e).
    &bytech_8k::Bytech8k,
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
    &glorious_v2::GloriousV2,
    &rawm::Rawm,
    &gearhub::Gearhub,
    &bytech::Bytech,
    &msi_gm41::MsiGm41,
    &bloody::Bloody,
    &darmoshark::Darmoshark,
    // upgrade-electron a06eff3
    &cosmic_byte::CosmicByte,
    &zowie::Zowie,
    &turtle_beach::TurtleBeach,
    &corsair_nxp::CorsairNxp,
    &atk_holtek::AtkHoltek,
    &rog_omni::RogOmni,
    &hs6209::Hs6209,
    &tabled::Tabled,
    &audeze::Audeze,
    &barracuda_x::BarracudaX,
    &logitech_f2::LogitechF2,
    // upgrade-electron 4304fbe
    &logitech_g435::LogitechG435,
    &hyperx_instant_pair::HyperxInstantPair,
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
mod states_1223;
#[cfg(test)]
mod devices_30;

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames a parser may be given: every length up to 70, filled with 0, 1, FF and counting up,
    /// behind each start in `heads` (cut off with the frame), as they are and after a report id.
    fn frames(heads: &[Vec<u8>], mut each: impl FnMut(&[u8])) {
        let fills: [fn(usize) -> u8; 4] = [|_| 0, |_| 1, |_| 0xff, |i| i as u8];
        for fill in fills {
            for head in heads {
                for shift in 0..2 {
                    let mut frame: Vec<u8> = (0..70).map(fill).collect();
                    let n = head.len().min(70 - shift);
                    frame[shift..shift + n].copy_from_slice(&head[..n]);
                    for length in 0..=frame.len() {
                        each(&frame[..length]);
                    }
                }
            }
        }
    }

    /// A device can send anything, so no parser in the table may panic, whatever the length.
    #[test]
    fn no_table_parser_panics_on_any_length_of_frame() {
        let nothing = table::Partial::default();
        let mut steps = 0;
        for entry in table::devices() {
            for step in entry.steps.iter().chain(entry.fallback_steps.iter().flatten()) {
                steps += 1;
                // Most answers start like the request, some with their own report id before it.
                let request = step.request.build(&nothing).unwrap_or_default();
                let answered: Vec<u8> = request.iter().enumerate().map(|(i, b)| if i == 0 { step.report_id } else { *b }).collect();
                frames(&[Vec::new(), vec![step.report_id], request, answered], |f| {
                    for id in &entry.product_ids {
                        let _ = (step.parse)(f, *id, &nothing);
                    }
                });
            }
        }
        assert!(steps >= table::devices().len(), "{steps}");
    }

    /// The same for the drivers' own parsers, with every first byte (their report ids).
    #[test]
    fn no_driver_parser_panics_on_any_length_of_frame() {
        let heads: Vec<Vec<u8>> = (0..=255u8).map(|b| vec![b]).collect();
        let ids: Vec<u16> = vec![0, 1, 2, 3, 0x5b49, 0x5b4a, 0xffff];
        frames(&heads, |f| {
            let _ = akko::parse_reply(f);
            let _ = atk_holtek::parse_reply(f, false);
            let _ = bloody::parse_status(f);
            let _ = bytech::parse_reply(f);
            let _ = bytech_8k::parse_frame(f);
            let _ = cherry::parse_online(f);
            let _ = compx::parse_frame(f);
            let _ = controllers::parse_flydigi_dock(f);
            let _ = controllers::parse_device_type(f);
            let _ = controllers::parse_ultimate2(f);
            let _ = controllers::parse_8bitdo(f);
            let _ = controllers::parse_steam_2015(f);
            let _ = controllers::parse_steam_2026(f);
            let _ = controllers::parse_shield(f, 0x7214);
            let _ = controllers::parse_shield_charger(f);
            let _ = controllers::parse_luna(f);
            let _ = controllers::parse_sinput(f);
            let _ = controllers::parse_gamesir_c2(f);
            let _ = controllers::parse_gamesir_g7(f);
            let _ = corsair_nxp::parse_battery(f);
            let _ = darmoshark::parse_reply(f, true);
            let _ = elecom::parse_report(f);
            let _ = glorious_v2::parse_push(f);
            let _ = hidpp::parse_charge(f);
            let _ = hidpp::parse_level(f);
            let _ = hidpp::parse_unified(f);
            let _ = hidpp::parse_status(f);
            let _ = hidpp::parse_voltage(f);
            let _ = hs6209::parse_frame(f);
            let _ = inzone_serial::parse_frame(f);
            let _ = kraken_serial::parse_status(f);
            let _ = kysona::parse_status(f);
            let _ = hyperx_instant_pair::parse_slots(f);
            let _ = hyperx_instant_pair::parse_battery(f, 1);
            let _ = logitech_g435::parse_voltage(f, 0);
            let _ = lightspeed::parse_pairing(f);
            let _ = lightspeed::parse_name(f);
            let _ = lightspeed::parse_bolt_pairing(f);
            let _ = lightspeed::parse_bolt_name(f);
            let _ = logitech_f2::parse_battery(f);
            let _ = mchose::parse_frame(f);
            let _ = mchose_mouse::parse_reply(f);
            let _ = nintendo::parse_report(f);
            let _ = rapoo::parse_answer(f);
            let _ = rapoo::parse_status(f);
            let _ = rog_omni::parse_mouse(f);
            let _ = rog_omni::parse_keyboard(f);
            let _ = turtle_beach::parse_battery(f);
            let _ = yjx::parse_status(f);
            let _ = yjx::parse_reply(f);
            for &id in &ids {
                let _ = beken::parse_frame(f, id);
                let _ = bitmouse::parse_reply(f, id as u8);
                let _ = cherry::parse_battery(f, id as u8);
                let _ = controllers::parse_flydigi(f, id);
                let _ = cosmic_byte::parse_push(f, id);
                let _ = gearhub::parse_reply(f, gearhub::Kind::Mouse);
                let _ = gearhub::parse_reply(f, gearhub::Kind::Keyboard);
                let _ = inzone::parse_reply(f, id);
                let _ = inzone::parse_headset(f, id);
                let _ = kysona::parse_frame_with(f, id & 1 != 0, id & 2 != 0);
                let _ = msi_gm41::parse_frame(f, id);
                let _ = playstation::parse_dualsense(f, id & 1 != 0);
                let _ = playstation::parse_dualshock4(f, id & 1 != 0, id & 2 != 0);
                let _ = razer::parse_reply(f, id as u8);
                let _ = sinowealth::parse_reply(f, id & 1 != 0, id);
            }
        });
    }

    #[test]
    fn ids_are_unique_and_match_the_js_ones() {
        let ids: Vec<&str> = KNOWN.iter().map(|d| d.id()).collect();
        assert_eq!(
            ids,
            [
                "atk-serial", "kraken-serial", "compx", "bytech-8k", "kysona", "mchose", "mchose-mouse", "sinowealth", "beken",
                "bitmouse", "yjx", "cherry", "akko", "rapoo", "glorious-v2", "rawm", "gearhub", "bytech", "msi-gm41", "bloody", "darmoshark", "cosmic-byte", "zowie", "turtle-beach", "corsair-nxp", "atkHoltek", "rog-omni",
                "hs6209", "tabled", "audeze", "barracuda-x", "logitech-f2", "logitech-g435", "hyperx-instant-pair", "pulse3d", "razer", "inzone", "inzone-serial", "playstation",
                "nintendo", "controllers", "elecom", "hidpp"
            ]
        );
        assert_eq!(by_id("nope").id(), "generic");
    }

    // test/check-1212.test.js '12-13 waiting issues: ...' (the driver parts; the table parts are in
    // table/devices3.rs) (upgrade-electron 5b32f6e)
    #[test]
    fn waiting_issues_12_13_darmoshark_mad_g_atk_8k_rapoo_187b_g_pro_2() {
        use crate::device::test_device;
        let id = |d: &LogicalDevice| detect(d).map(|x| x.id());
        assert_eq!(table::find(&test_device(0x1915, 0x0725, "", &[])).unwrap().name, "Darmoshark receiver");
        assert_eq!(id(&test_device(0x373b, 0x100f, "", &[(0xff10, 0x01)])), Some("atkHoltek"));
        assert_eq!(id(&test_device(0x373b, 0x1010, "", &[(0xff10, 0x01)])), Some("atkHoltek"));
        assert!(lightspeed::SINGLE_RECEIVER_PIDS.contains(&0xc543));
        // ATK A87 Ultra 2.4G (#341): BY Tech keyboard SDK, before kysona takes 373b
        for p in [0x1242, 0x1244, 0x1255] {
            let d = test_device(0x373b, p, "", &[(0xff60, 0x61), (0xff02, 0x02), (0xff04, 0x02)]);
            assert_eq!(id(&d), Some("bytech-8k"), "{p:04x}");
        }
        // Rapoo 187b (#404): heard on ff00:000e
        assert_eq!(id(&test_device(0x24ae, 0x187b, "", &[(0xff00, 0x0e), (0xffef, 0x01)])), Some("rapoo"));
        let ids = crate::unconfirmed::IDS;
        for i in ["352f:0414", "1919:1919", "6993:b204", "1915:0725", "373b:1242", "24ae:187b", "342d:e411"] {
            assert!(ids.contains(&i), "{i}");
        }
    }
}
