//! Razer devices that report a battery, ported from src/main/hid/drivers/razer-devices.js.
//! Taken from OpenRazer (github.com/openrazer/openrazer), which maps both the product id and the
//! transaction id per model.
//!
//! The names are OpenRazer's, verbatim: the cable identities (cable.js `razerFamily`) pair
//! "<model> wired" with "<model> wireless" / "<model> receiver" by them.

/// razer-devices.js rows: (product id, transaction id, OpenRazer name), in the JS order.
/// Used by razer.rs and by the cable identities (cable.js razerFamily).
pub static RAZER_DEVICES: &[(u16, u8, &str)] = &[
    (0x001f, 0xff, "naga epic"),
    (0x0024, 0xff, "mamba 2012 wired"),
    (0x0025, 0xff, "mamba 2012 wireless"),
    (0x0032, 0xff, "ouroboros"),
    (0x003e, 0xff, "naga epic chroma"),
    (0x003f, 0xff, "naga epic chroma dock"),
    (0x0044, 0xff, "mamba wired"),
    (0x0045, 0xff, "mamba wireless"),
    (0x0059, 0x3f, "lancehead wired"),
    (0x005a, 0x3f, "lancehead wireless"),
    (0x0062, 0x1f, "atheris receiver"),
    (0x006f, 0x1f, "lancehead wireless receiver"),
    (0x0070, 0x1f, "lancehead wireless wired"),
    (0x0072, 0x3f, "mamba wireless receiver"),
    (0x0073, 0x3f, "mamba wireless wired"),
    (0x0077, 0x1f, "pro click receiver"),
    (0x007a, 0xff, "viper ultimate wired"),
    (0x007b, 0xff, "viper ultimate wireless"),
    (0x007c, 0x3f, "deathadder v2 pro wired"),
    (0x007d, 0x3f, "deathadder v2 pro wireless"),
    (0x0080, 0x1f, "pro click wired"),
    (0x0083, 0xff, "basilisk x hyperspeed"),
    (0x0086, 0x1f, "basilisk ultimate wired"),
    (0x0088, 0x1f, "basilisk ultimate receiver"),
    (0x008f, 0x1f, "naga pro wired"),
    (0x0090, 0x1f, "naga pro wireless"),
    (0x0094, 0x1f, "orochi v2 receiver"),
    (0x0095, 0x1f, "orochi v2 bluetooth"),
    (0x009a, 0x1f, "pro click mini receiver"),
    (0x009c, 0x1f, "deathadder v2 x hyperspeed"),
    (0x009e, 0x1f, "viper mini se wired"),
    (0x009f, 0x1f, "viper mini se wireless"),
    // Mouse Dock Pro (issue #336): the docked mouse answers through it, tid 0x1F on interface 0 (owner's
    // hidapi probe with a Basilisk V3 Pro; openrazer PR #2817). Confirmed in Battery Hub by its owner (2.0.12).
    (0x00a4, 0x1f, "mouse dock pro"),
    (0x00a5, 0x1f, "viper v2 pro wired"),
    (0x00a6, 0x1f, "viper v2 pro wireless"),
    (0x00a7, 0x1f, "naga v2 pro wired"),
    (0x00a8, 0x1f, "naga v2 pro wireless"),
    (0x00aa, 0x1f, "basilisk v3 pro wired"),
    (0x00ab, 0x1f, "basilisk v3 pro wireless"),
    (0x00af, 0x1f, "cobra pro wired"),
    (0x00b0, 0x1f, "cobra pro wireless"),
    (0x00b3, 0x1f, "hyperpolling wireless dongle"),
    (0x00b4, 0x1f, "naga v2 hyperspeed receiver"),
    (0x00b6, 0x1f, "deathadder v3 pro wired"),
    (0x00b7, 0x1f, "deathadder v3 pro wireless"),
    (0x00b8, 0x1f, "viper v3 hyperspeed"),
    (0x00b9, 0x1f, "basilisk v3 x hyperspeed"),
    (0x00be, 0x1f, "deathadder v4 pro wired"),
    (0x00bf, 0x1f, "deathadder v4 pro wireless"),
    (0x00c0, 0x1f, "viper v3 pro wired"),
    (0x00c1, 0x1f, "viper v3 pro wireless"),
    (0x00c2, 0x1f, "deathadder v3 pro wired alt"),
    (0x00c3, 0x1f, "deathadder v3 pro wireless alt"),
    (0x00c4, 0x1f, "deathadder v3 hyperspeed wired"),
    (0x00c5, 0x1f, "deathadder v3 hyperspeed wireless"),
    (0x00c7, 0x1f, "pro click v2 vertical edition wired"),
    (0x00c8, 0x1f, "pro click v2 vertical edition wireless"),
    (0x00cc, 0x1f, "basilisk v3 pro 35k wired"),
    (0x00cd, 0x1f, "basilisk v3 pro 35k wireless"),
    (0x00d0, 0x1f, "pro click v2 wired"),
    (0x00d1, 0x1f, "pro click v2 wireless"),
    (0x00d3, 0x1f, "basilisk mobile wired"),
    (0x00d4, 0x1f, "basilisk mobile receiver"),
    (0x00d6, 0x1f, "basilisk v3 pro 35k phantom green edition wired"),
    (0x00d7, 0x1f, "basilisk v3 pro 35k phantom green edition wireless"),
    (0x00da, 0x1f, "cobra hyperspeed wired"),
    (0x00db, 0x1f, "cobra hyperspeed wireless"),
    (0x00de, 0x1f, "viper v3 pro se wired"),
    (0x00df, 0x1f, "viper v3 pro se wireless"),
    (0x00e0, 0x1f, "orochi v2 (2026) receiver"), // OpenRazer master (PR #2893)
    // From open OpenRazer PRs, each tested on the mouse by its author: Basilisk V4 Pro (#2975; HaloBattery
    // #514, 53 % = Synapse), Basilisk V4 HyperSpeed (#2959), Naga V3 Pro (#2904).
    (0x00e2, 0x1f, "basilisk v4 pro wired"),
    (0x00e3, 0x1f, "basilisk v4 pro receiver"),
    (0x00e7, 0x1f, "naga v3 pro wired"),
    (0x00e8, 0x1f, "naga v3 pro hyperspeed"),
    (0x00ea, 0x1f, "basilisk v4 hyperspeed receiver"),
    (0x00eb, 0x1f, "basilisk v4 hyperspeed wired"),
    // Not in OpenRazer yet (issue #56); the transaction id follows the Viper V3 Pro.
    (0x00e5, 0x1f, "viper v4 pro wired"),
    (0x00e6, 0x1f, "viper v4 pro wireless"),
    (0x0258, 0x1f, "blackwidow v3 mini hyperspeed wired"),
    (0x025a, 0x3f, "blackwidow v3 pro wired"), // OpenRazer's charge level uses 0x3f for this one only
    (0x025c, 0x9f, "blackwidow v3 pro wireless"),
    (0x0271, 0x9f, "blackwidow v3 mini hyperspeed wireless"),
    (0x0290, 0x9f, "deathstalker v2 pro wireless"),
    (0x0292, 0x1f, "deathstalker v2 pro wired"),
    (0x0296, 0x9f, "deathstalker v2 pro tkl wireless"),
    (0x0298, 0x1f, "deathstalker v2 pro tkl wired"),
    (0x02b9, 0x1f, "blackwidow v4 mini hyperspeed wired"),
    (0x02ba, 0x9f, "blackwidow v4 mini hyperspeed wireless"),
    (0x02cd, 0x1f, "joro"),
    (0x02d2, 0x9f, "blackwidow v4 low profile tenkeyless hyperspeed wireless"),
    (0x02d4, 0x1f, "blackwidow v4 low profile tenkeyless hyperspeed wired"),
    (0x02d5, 0x9f, "blackwidow v4 tenkeyless hyperspeed wireless"),
    (0x02d7, 0x1f, "blackwidow v4 tenkeyless hyperspeed wired"),
    // Ids and battery support from Razer's own Synapse manifests (read 2026-12-22), the transaction ids by family:
    // 1f for mice and keyboards on a cable, 9f for a keyboard behind its receiver. OpenRazer PRs name the same for
    // the BlackWidow V4 Low Profile (#2700, owners report it works) and the Pro Type Ergo and Ultra. The rest
    // nobody has confirmed. (upgrade-electron 4304fbe)
    (0x02c9, 0x9f, "blackwidow v4 low profile hyperspeed wireless"),
    (0x02cc, 0x1f, "blackwidow v4 low profile hyperspeed wired"),
    (0x02b4, 0x9f, "blackwidow v4 pro 75% wireless"),
    (0x02b3, 0x1f, "blackwidow v4 pro 75% wired"),
    (0x02c2, 0x9f, "pro type ergo wireless"),
    (0x02c4, 0x1f, "pro type ergo wired"),
    (0x027b, 0x9f, "pro type ultra wireless"),
    (0x0277, 0x1f, "pro type ultra wired"),
    (0x02f5, 0x9f, "reclusa mini wireless"),
    (0x02f4, 0x1f, "reclusa mini wired"),
    (0x00ef, 0x1f, "deathadder v4 pro carbon fiber edition wired"),
    (0x00f0, 0x1f, "deathadder v4 pro carbon fiber edition wireless"),
    (0xb005, 0x1f, "viper v4 hyperspeed"),
    (0xb007, 0x1f, "deathadder v4 hyperspeed"),
    (0xb00a, 0x1f, "basilisk v3 pro 35k xbox edition wired"),
    (0xb00b, 0x1f, "basilisk v3 pro 35k xbox edition wireless"),
    // Controllers, from Razer's own web app (products 2636, 2676, 2647, 4133, 4144); the V3 Pro was read on a real pad
    // (T13nou/wolverine-v3-pro-battery). They number the report: see PADS in razer.rs. (upgrade-electron 584ef59)
    (0x0a4c, 0x1f, "wolverine v3 pro"),
    (0x0a57, 0x1f, "wolverine v3 pro pc wired"),
    (0x0a59, 0x1f, "wolverine v3 pro pc wireless"),
    (0x0a74, 0x1f, "wolverine v4 pro wired"),
    (0x0a78, 0x1f, "wolverine v4 pro wireless"),
    (0x1025, 0x1f, "wolverine v3 pro playstation wired"),
    (0x1027, 0x1f, "wolverine v3 pro playstation wireless"),
    (0x1030, 0x1f, "raiju v3 pro signature wired"),
    (0x1032, 0x1f, "raiju v3 pro signature wireless"),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use regex::Regex;

    use super::*;

    fn tid(pid: u16) -> Option<u8> {
        RAZER_DEVICES.iter().find(|(p, _, _)| *p == pid).map(|(_, t, _)| *t)
    }

    /// cable.js `razerFamily`, for checking the names here: (family key, on its cable).
    fn family(pid: u16) -> Option<(String, Option<bool>)> {
        let (_, _, name) = RAZER_DEVICES.iter().find(|(p, _, _)| *p == pid)?;
        // RAZER_RECEIVERS: OpenRazer calls the Naga V3 Pro's receiver "naga v3 pro hyperspeed"
        let name = if pid == 0x00e8 { "naga v3 pro wireless" } else { name };
        let suffix = Regex::new(r" (wired|wireless|receiver)( alt)?$").unwrap();
        let cable = suffix.captures(name).map(|c| &c[1] == "wired");
        Some((format!("razer:{}", suffix.replace(name, "")), cable))
    }

    /// Every row of razer-devices.js, in order, names verbatim: FNV-1a over "pid,tid,name\n"
    /// (hex without padding, as JS toString(16) writes it), computed from the JS module.
    #[test]
    fn the_table_is_the_js_table() {
        assert_eq!(RAZER_DEVICES.len(), 118);
        let mut hash: u32 = 0x811c9dc5;
        for (pid, tid, name) in RAZER_DEVICES {
            for b in format!("{pid:x},{tid:x},{name}\n").bytes() {
                hash ^= b as u32;
                hash = hash.wrapping_mul(0x01000193);
            }
        }
        assert_eq!(hash, 0x5153b438);
        assert_eq!(RAZER_DEVICES[0], (0x001f, 0xff, "naga epic"));
        assert_eq!(RAZER_DEVICES[108], (0xb00b, 0x1f, "basilisk v3 pro 35k xbox edition wireless"));
        // test/check-1203 'Razer Mouse Dock Pro 1532:00a4 (#336) is read with transaction id 0x1F'
        assert_eq!(RAZER_DEVICES.iter().find(|(pid, _, _)| *pid == 0x00a4), Some(&(0x00a4, 0x1f, "mouse dock pro")));
    }

    // test/protocols.test.js 'Razer table uses the transaction id each model needs'
    #[test]
    fn transaction_id_per_model() {
        let pids: HashSet<u16> = RAZER_DEVICES.iter().map(|(p, _, _)| *p).collect();
        assert_eq!(pids.len(), RAZER_DEVICES.len());
        let viper = RAZER_DEVICES.iter().find(|(_, _, name)| *name == "viper v2 pro wireless").unwrap();
        assert_eq!(viper.1, 0x1f);
    }

    // test/keyboards-2026-11-27.test.js 'Razer: the BlackWidow V4 Low Profile TKL, the V3 Pro wired
    // transaction id, and new mice'
    #[test]
    fn blackwidow_v4_low_profile_v3_pro_wired_and_new_mice() {
        assert_eq!(tid(0x02d2), Some(0x9f));
        assert_eq!(tid(0x02d4), Some(0x1f));
        assert_eq!(tid(0x025a), Some(0x3f));
        for pid in [0x00e0, 0x00e2, 0x00e3, 0x00e7, 0x00e8, 0x00ea, 0x00eb] {
            assert_eq!(tid(pid), Some(0x1f), "{pid:04x}");
        }
        let pids: Vec<u16> = RAZER_DEVICES.iter().map(|(p, _, _)| *p).collect();
        assert_eq!(pids.iter().collect::<HashSet<_>>().len(), pids.len());
    }

    // test/cable.test.js 'Razer: "<model> wired" pairs with "<model> wireless" and "<model> receiver"'
    #[test]
    fn wired_pairs_with_wireless_and_receiver() {
        let wired = family(0x007a).unwrap(); // viper ultimate wired
        let wireless = family(0x007b).unwrap(); // viper ultimate wireless
        assert_eq!(wired.0, wireless.0);
        assert_eq!(wired.1, Some(true));
        assert_eq!(wireless.1, Some(false));
        assert_eq!(family(0x0073).unwrap().0, family(0x0072).unwrap().0); // mamba wireless wired / receiver
        assert_eq!(family(0x0070).unwrap(), ("razer:lancehead wireless".to_string(), Some(true)));
        assert_eq!(family(0x00c2).unwrap(), ("razer:deathadder v3 pro".to_string(), Some(true))); // "wired alt"
        assert_eq!(family(0x0032).unwrap(), ("razer:ouroboros".to_string(), None));
        assert_eq!(family(0x0565), None);
    }

    // test/cable.test.js 'every Razer "wired" id has a receiver or wireless id in its family'
    #[test]
    fn every_wired_id_has_a_wireless_partner() {
        let lonely: Vec<&str> = RAZER_DEVICES
            .iter()
            .filter(|(pid, _, _)| family(*pid).unwrap().1 == Some(true))
            .filter(|(pid, _, _)| {
                let key = family(*pid).unwrap().0;
                !RAZER_DEVICES.iter().any(|(other, _, _)| {
                    let f = family(*other).unwrap();
                    other != pid && f.0 == key && f.1 != Some(true)
                })
            })
            .map(|(_, _, name)| *name)
            .collect();
        assert_eq!(lonely, Vec::<&str>::new());
    }
}
