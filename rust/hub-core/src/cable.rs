//! A wireless device on its charging cable often shows up under a second identity: its own wired
//! product id, next to its receiver, which then says the device is off or keeps repeating the
//! last level it heard. This says which identities are one device, so its card can read the cable
//! and show it charging. Port of src/main/hid/cable.js.
//!
//! `family_of` -> `{ key, cable, companion, many_models }`:
//!   key        identities with the same key are the same kind of device from one maker
//!   cable      Some(true): the device on its cable; Some(false): its receiver or dongle;
//!              None: can't tell which (both ids are read by the same driver)
//!   companion  an id that comes with the receiver itself and is never read
//!   many_models  a cable id many keyboards share, wired-only ones too: that one is connected doesn't say
//!              this card's keyboard is on its cable, only a level read there does (upgrade-electron 91ad1cf)

use std::sync::LazyLock;

use regex::Regex;

use crate::card::Card;
use crate::drivers::{beken, razer_devices, sinowealth, table};
use crate::LogicalDevice;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    pub key: String,
    pub cable: Option<bool>,
    pub companion: bool,
    pub many_models: bool,
}

impl Family {
    /// Being connected is enough to know the card's device is on its cable (poller.js `readOnCable`).
    pub fn plugged_in(&self) -> bool {
        self.cable == Some(true) && !self.many_models
    }
}

fn fam(key: &str, cable: Option<bool>, companion: bool) -> Family {
    Family { key: key.to_string(), cable, companion, many_models: false }
}

/// cable.js EXPLICIT, keyed "vvvv:pppp".
fn explicit(id: &str) -> Option<Family> {
    Some(match id {
        // MCHOSE V9 Turbo+: dongle 600a (with the radio chip 6008), the headset on its cable 6009
        "3837:600a" => fam("family:MCHOSE V9 Turbo+", Some(false), false),
        "3837:6008" => fam("family:MCHOSE V9 Turbo+", Some(false), true),
        "3837:6009" => fam("family:MCHOSE V9 Turbo+", Some(true), false),
        // CHERRY MX 3.0S Wireless (akko.js): dongle 00ea, cable 00e3
        "046a:00ea" => fam("family:CHERRY MX 3.0S Wireless", Some(false), false),
        "046a:00e3" => fam("family:CHERRY MX 3.0S Wireless", Some(true), false),
        // CHERRY XTRFY 1K mouse receiver and the M64 Wireless on its cable (kysona.js)
        "046a:0330" => fam("family:CHERRY XTRFY mice", Some(false), false),
        "046a:0332" => fam("family:CHERRY XTRFY mice", Some(true), false),
        // Pwnage Symm 3 (kysona.js) (upgrade-electron 00ad686)
        "3662:2012" => fam("family:Pwnage Symm 3", Some(false), false),
        "3662:2011" => fam("family:Pwnage Symm 3", Some(true), false),
        // ATK N9 PRO and N9 Ultra (atk-serial.js): dongle, cable
        "373b:11cb" => fam("family:ATK N9 PRO", Some(false), false),
        "373b:11ca" => fam("family:ATK N9 PRO", Some(true), false),
        "373b:1204" => fam("family:ATK N9 Ultra", Some(false), false),
        "373b:1203" => fam("family:ATK N9 Ultra", Some(true), false),
        // Xenta/Beken 2.4G receivers, and the IO Nova SE and Attack Shark G3 Pro on their cables (beken.rs)
        "1d57:fa60" | "1d57:fa65" => fam("beken:1d57", Some(false), false),
        "1d57:fa61" | "1d57:2015" | "1d57:212c" => fam("beken:1d57", Some(true), false),
        // Attack Shark R5 Ultra, R6, R8 and M5 Ultra (sinowealth.rs) (upgrade-electron 5bc36cd)
        "373e:0047" => fam("family:Attack Shark R5 Ultra", Some(false), false),
        "373e:0046" => fam("family:Attack Shark R5 Ultra", Some(true), false),
        "373e:0022" => fam("family:Attack Shark R6", Some(false), false),
        "373e:0021" => fam("family:Attack Shark R6", Some(true), false),
        "373e:003b" => fam("family:Attack Shark R8", Some(false), false),
        "373e:003a" => fam("family:Attack Shark R8", Some(true), false),
        "373e:0050" => fam("family:Attack Shark M5 Ultra", Some(false), false),
        "373e:0051" => fam("family:Attack Shark M5 Ultra", Some(true), false),
        // Cosmic Byte Aether: dongle and cable (cosmic_byte.rs) (upgrade-electron a06eff3)
        "248a:5b4a" => fam("family:Cosmic Byte Aether", Some(false), false),
        "248a:5b49" => fam("family:Cosmic Byte Aether", Some(true), false),
        // ASUS ROG OMNI receiver (rog_omni.rs); the ASUS mice on their cable name it as their family in the table
        "0b05:1ace" => fam("family:ASUS ROG OMNI receiver", Some(false), false),
        // the SPEEDNOVA receiver, rog_omni.rs too
        "0b05:1ad0" => fam("family:ASUS ROG Harpe II Ace", Some(false), false),
        "1532:057d" => fam("family:Razer BlackShark V3 X HyperSpeed", Some(false), false),
        "1532:057c" => fam("family:Razer BlackShark V3 X HyperSpeed", Some(true), false),
        "1532:053a" | "1532:0583" => fam("family:Razer Barracuda Pro", Some(false), false),
        "1532:0539" => fam("family:Razer Barracuda Pro", Some(true), false),
        "1532:053c" | "1532:0584" => fam("family:Razer Barracuda", Some(false), false),
        "1532:053b" => fam("family:Razer Barracuda", Some(true), false),
        "03f0:028e" => fam("family:HyperX Pulsefire Haste Wireless", Some(false), false),
        "03f0:048e" => fam("family:HyperX Pulsefire Haste Wireless", Some(true), false),
        // Pairs that share one table entry (3.0 research, wave 1; upgrade-electron 45c0635)
        "0b05:1c92" => fam("family:ASUS ROG Raikiri II", Some(false), false),
        "0b05:1c91" => fam("family:ASUS ROG Raikiri II", Some(true), false),
        "0b05:1e1b" => fam("family:ASUS ROG Pelta v2", Some(false), false),
        "0b05:1e1d" => fam("family:ASUS ROG Pelta v2", Some(true), false),
        "0b05:1b84" => fam("family:ASUS ROG Pelta", Some(false), false),
        "0b05:1b82" => fam("family:ASUS ROG Pelta", Some(true), false),
        "0db0:0d3c" => fam("family:MSI Clutch GM31", Some(false), false),
        "0db0:0d3b" => fam("family:MSI Clutch GM31", Some(true), false),
        "0414:7a68" => fam("family:Gigabyte AORUS M10 INFINITY", Some(false), false),
        "0414:7a67" => fam("family:Gigabyte AORUS M10 INFINITY", Some(true), false),
        "0414:7a75" => fam("family:Gigabyte AORUS M10 ICE", Some(false), false),
        "0414:7a73" => fam("family:Gigabyte AORUS M10 ICE", Some(true), false),
        "413c:302d" => fam("family:Alienware AW620M", Some(false), false),
        "413c:302e" => fam("family:Alienware AW620M", Some(true), false),
        "0461:4ec0" => fam("family:Alienware AW610M", Some(false), false),
        "0461:4e9d" => fam("family:Alienware AW610M", Some(true), false),
        "3537:10bd" => fam("family:GameSir Nova Vision", Some(false), false),
        "3537:1141" => fam("family:GameSir Nova Vision", Some(true), false),
        "3537:10be" => fam("family:GameSir T3XS", Some(false), false),
        "3537:105a" => fam("family:GameSir T3XS", Some(true), false),
        "0b05:1d54" => fam("family:ASUS ProArt Keyboard KD300", Some(false), false), // its receiver, rog_omni.rs
        // ATK's Holtek mice on their cable (atk_holtek.rs), VGN's Dragonfly mice on theirs (their receivers:
        // gearhub.rs), and a MCHOSE A7e with its receiver (yjx.rs) (upgrade-electron a0ac74d)
        "373b:10d8" | "373b:10ec" | "373b:112d" | "373b:100d" | "373b:10c6" => fam("atkHoltek:373b", Some(true), false),
        "391d:1004" | "391d:1008" | "391d:1015" | "391d:1028" | "391d:102f" | "391d:1048" => fam("gearhub:391d", Some(true), false),
        // AULA F68 on its cable; its receiver is compx.rs's
        "258a:019d" => Family { many_models: true, ..fam("compx:3554", Some(true), false) },
        "3837:4012" | "3837:4013" => fam("yjx:3837", Some(true), false),
        "3329:4b18" => fam("family:Audeze Maxwell Xbox", Some(false), false),
        "3329:4b1e" => fam("family:Audeze Maxwell Xbox", Some(true), false),
        "3329:4b19" => fam("family:Audeze Maxwell", Some(false), false),
        "3329:4b1a" => fam("family:Audeze Maxwell", Some(true), false),
        // Turtle Beach transmitters, and the headset on its cable (audeze.rs)
        "10f5:2250" | "10f5:2251" | "10f5:2262" | "10f5:2267" => fam("family:Turtle Beach Stealth 700 Gen 3", Some(false), false),
        "10f5:2253" => fam("family:Turtle Beach Stealth 700 Gen 3", Some(true), false),
        "10f5:229b" | "10f5:229c" | "10f5:229d" => fam("family:Turtle Beach Stealth Pro II (white)", Some(false), false),
        "10f5:229e" => fam("family:Turtle Beach Stealth Pro II (white)", Some(true), false),
        "10f5:2283" | "10f5:2284" | "10f5:2285" => fam("family:Turtle Beach Stealth Pro II (Xbox)", Some(false), false),
        "10f5:2286" => fam("family:Turtle Beach Stealth Pro II (Xbox)", Some(true), false),
        "10f5:2287" | "10f5:2288" => fam("family:Turtle Beach Stealth Pro II (PC)", Some(false), false),
        "10f5:2289" => fam("family:Turtle Beach Stealth Pro II (PC)", Some(true), false),
        "10f5:225e" => fam("family:Turtle Beach Atlas Air", Some(false), false),
        "10f5:2260" => fam("family:Turtle Beach Atlas Air", Some(true), false),
        _ => return None,
    })
}

/// Drivers that read one maker's mice or keyboards both on the receiver and on the cable.
const SAME_DRIVER_ON_CABLE: [&str; 16] = [
    "kysona", "compx", "mchose-mouse", "sinowealth", "beken", "bitmouse", "yjx", "akko", "cherry", "rapoo", "glorious-v2", "gearhub",
    "bytech", "bloody", "atkHoltek", "controllers",
];

/// "viper ultimate wired" and "viper ultimate wireless" are one mouse.
static RAZER_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" (wired|wireless|receiver)( alt)?$").unwrap());

static SC900_PRO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^sc900 ?pro$").unwrap());

fn razer_family(product_id: u16) -> Option<Family> {
    let (_, _, row_name) = razer_devices::RAZER_DEVICES.iter().find(|(pid, _, _)| *pid == product_id)?;
    // OpenRazer calls 00e8 "naga v3 pro hyperspeed"
    let name = if product_id == 0x00e8 { "naga v3 pro wireless" } else { row_name };
    let cable = RAZER_SUFFIX.captures(name).map(|c| &c[1] == "wired");
    Some(Family { key: format!("razer:{}", RAZER_SUFFIX.replace(name, "")), cable, companion: false, many_models: false })
}

/// cable.js `familyOf(device, driverId)`.
pub fn family_of(vendor_id: u16, product_id: u16, product: &str, driver_id: Option<&str>) -> Option<Family> {
    let hex = format!("{vendor_id:04x}:{product_id:04x}");
    if let Some(f) = explicit(&hex) {
        return Some(f);
    }
    // PixArt's receiver 093a:522c and cable 622c belong to mice of several makers: only the AULA SC900 Pro is
    // known on both (cosmic_byte.rs), and only its name pairs them. (upgrade-electron 4fd998d)
    if vendor_id == 0x093a && matches!(product_id, 0x522c | 0x622c) {
        return SC900_PRO.is_match(product).then(|| fam("family:AULA SC900 Pro", Some(product_id == 0x622c), false));
    }
    // A Glorious id the model list doesn't know falls through to the same-driver rule below.
    if driver_id == Some("sinowealth") && vendor_id == sinowealth::GLORIOUS {
        if let Some(index) = sinowealth::GLORIOUS_MODELS.iter().position(|pair| pair.contains(&product_id)) {
            return Some(Family { key: format!("glorious:{index}"), cable: Some(sinowealth::GLORIOUS_MODELS[index][0] == product_id), companion: false, many_models: false });
        }
    }
    // The Attack Shark mice on their cable (beken.rs), part of cable.js EXPLICIT
    if vendor_id == 0x1d57 && beken::CABLES.contains(&product_id) {
        return Some(fam("beken:1d57", Some(true), false));
    }
    match driver_id {
        Some("tabled") => {
            let probe = crate::device::test_device(vendor_id, product_id, product, &[]);
            let entry = table::find(&probe)?;
            let key = match &entry.family {
                Some(f) => f.clone(),
                None => entry.name.strip_suffix(" (cable)").unwrap_or(&entry.name).to_string(),
            };
            Some(Family { key: format!("family:{key}"), cable: entry.wired.then_some(true), companion: false, many_models: entry.many_models })
        }
        Some("darmoshark") => Some(fam("family:Darmoshark", Some(false), false)),
        Some("rawm") => Some(fam("family:RAWM", Some(crate::drivers::rawm::CABLES.contains(&product_id)), false)),
        // the EC-DW on its cable (04a5:800d) and the DW mice's receiver
        Some("zowie") => Some(fam("family:ZOWIE DW", Some(product_id == crate::drivers::zowie::CABLE), false)),
        Some("turtle-beach") => {
            let name = crate::drivers::turtle_beach::name_of(product_id).unwrap_or("Turtle Beach");
            Some(Family { key: format!("family:{name}"), cable: Some(crate::drivers::turtle_beach::CABLES.contains(&product_id)), companion: false, many_models: false })
        }
        Some("razer") => razer_family(product_id),
        // VGN's keyboards, apart from its mice
        Some("gearhub") if vendor_id == 0x391d && product_id >> 8 == 0x2a => Some(fam("gearhub:391d keyboards", None, false)),
        Some(d) if SAME_DRIVER_ON_CABLE.contains(&d) => Some(Family { key: format!("{d}:{vendor_id:04x}"), cable: None, companion: false, many_models: false }),
        _ => None,
    }
}

pub fn family_of_live(device: &LogicalDevice, driver_id: Option<&str>) -> Option<Family> {
    family_of(device.vendor_id, device.product_id, &device.product, driver_id)
}

/// cable.js `deviceOfCard` + `familyOfCard`: a card's id is "vendor:product:serial" in decimal for
/// a device it reads directly; the product name tells apart table entries that share an id.
pub fn family_of_card(card: &Card) -> Option<Family> {
    let parts: Vec<&str> = card.id.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let vendor_id: u16 = parts[0].parse().ok()?;
    let product_id: u16 = parts[1].parse().ok()?;
    family_of(vendor_id, product_id, card.product.as_deref().unwrap_or(""), card.driver_id.as_deref())
}

/// One connected id that is (or may be) a card's device on its cable.
#[derive(Debug, Clone)]
pub struct CableMember<'a> {
    pub device: &'a LogicalDevice,
    pub driver_id: Option<&'static str>,
    pub family: Family,
}

/// cable.js `cableMembers(card, cards, live)`: the connected ids that are this card's device on its
/// cable: same family, not a route of any card, and this card the only one of its family, so two
/// devices of one kind are never mixed up. Known cable ids come first. A card made from the cable id
/// itself has none.
pub fn cable_members<'a>(card: &Card, cards: &[Card], live: &'a [(LogicalDevice, Option<&'static str>)]) -> Vec<CableMember<'a>> {
    let Some(family) = family_of_card(card).filter(|f| f.cable != Some(true)) else { return Vec::new() };
    let same_family = cards.iter().filter(|c| !c.hidden && family_of_card(c).is_some_and(|f| f.key == family.key)).count();
    if same_family != 1 {
        return Vec::new();
    }
    let claimed: Vec<&str> = cards.iter().flat_map(|c| std::iter::once(c.id.as_str()).chain(c.links.iter().map(|l| l.id.as_str()))).collect();
    let mut members: Vec<CableMember<'a>> = live
        .iter()
        .filter(|(d, _)| d.id != card.id && !claimed.contains(&d.id.as_str()))
        .filter_map(|(d, driver_id)| {
            let f = family_of_live(d, *driver_id)?;
            (f.key == family.key && !f.companion && f.cable != Some(false)).then_some(CableMember { device: d, driver_id: *driver_id, family: f })
        })
        .collect();
    members.sort_by_key(|m| m.family.cable != Some(true)); // stable: known cable ids first
    members
}

/// cable.js `belongsToCard(device, driverId, cards)`: a connected id that belongs to a card as its
/// cable identity (or comes with its receiver), so Add device can leave it out. A card that is itself a
/// cable id takes no other cable: that is a second device. (upgrade-electron 4fd998d)
pub fn belongs_to_card(vendor_id: u16, product_id: u16, product: &str, driver_id: Option<&str>, cards: &[Card]) -> bool {
    let Some(family) = family_of(vendor_id, product_id, product, driver_id) else { return false };
    if family.many_models || (family.cable != Some(true) && !family.companion) {
        return false;
    }
    let same: Vec<Family> = cards.iter().filter(|c| !c.hidden).filter_map(family_of_card).filter(|f| f.key == family.key).collect();
    matches!(&same[..], [only] if family.companion || only.cable != Some(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_and_same_driver_families() {
        let f = family_of(0x3837, 0x6009, "MCHOSE V9 Turbo+ HEADSET", None).unwrap();
        assert_eq!(f.key, "family:MCHOSE V9 Turbo+");
        assert_eq!(f.cable, Some(true));
        let f = family_of(0x3554, 0xf58a, "VXE", Some("kysona")).unwrap();
        assert_eq!(f, fam("kysona:3554", None, false));
        assert!(family_of(0x1234, 1, "", Some("playstation")).is_none());
        // test/protocols.test.js 'ASUS ROG OMNI receiver reads the mouse ...': the receiver is the
        // family the ASUS mice on their cable name
        assert_eq!(family_of(0x0b05, 0x1ace, "", Some("rog-omni")), Some(fam("family:ASUS ROG OMNI receiver", Some(false), false)));
        assert_eq!(family_of(0x0b05, 0x1b63, "", Some("tabled")).map(|f| f.key).as_deref(), Some("family:ASUS ROG OMNI receiver"));
    }

    // test/check-1222.test.js (#593, #594): the cables belong with their receivers
    #[test]
    fn cherry_xtrfy_and_yxt_cables_belong_with_their_receivers() {
        let receiver = family_of(0x046a, 0x0330, "", Some("kysona")).unwrap();
        let cable = family_of(0x046a, 0x0332, "", Some("kysona")).unwrap();
        assert_eq!((receiver.cable, cable.cable), (Some(false), Some(true)));
        assert_eq!(receiver.key, cable.key);
        let receiver = family_of(0xb6a4, 0x40a1, "", Some("tabled")).unwrap();
        let cable = family_of(0xb6a4, 0x40a0, "", Some("tabled")).unwrap();
        assert_eq!(cable.cable, Some(true));
        assert_eq!(receiver.key, cable.key);
    }

    // test/cable.test.js 'every "(cable)" entry in the table has a wireless partner in its family'
    #[test]
    fn every_cable_entry_in_the_table_has_a_wireless_partner_in_its_family() {
        let key = |e: &table::Entry| family_of(e.vendor_id, e.product_ids[0], "", Some("tabled")).map(|f| f.key);
        let darmoshark = family_of(0x1915, 0xff10, "", Some("darmoshark")).map(|f| f.key); // its receiver has a driver of its own
        let omni = family_of(0x0b05, 0x1ace, "", Some("rog-omni")).map(|f| f.key); // so has the ROG OMNI receiver
        let kd300 = family_of(0x0b05, 0x1d54, "", Some("rog-omni")).map(|f| f.key); // and the KD300's
        let f68 = family_of(0x3554, 0xfa09, "", Some("compx")).map(|f| f.key); // and AULA's F68's
        let all = table::devices();
        let lonely: Vec<&str> = all
            .iter()
            .filter(|e| e.wired)
            .filter(|e| !all.iter().any(|o| !o.wired && key(o) == key(e)))
            .filter(|e| key(e) != darmoshark && key(e) != omni && key(e) != kd300 && key(e) != f68)
            .filter(|e| !["Lemokey 8K mouse", "SKN 8K mouse"].contains(&e.name.as_str())) // which receiver is theirs isn't known: joined to none
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(lonely, Vec::<&str>::new());
    }

    #[test]
    fn cable_members_need_a_lone_card_of_the_family() {
        let mut card = Card::new("14391:24586:0123456789AB"); // 3837:600a
        card.driver_id = Some("mchose".into());
        let cable = crate::device::test_device(0x3837, 0x6009, "MCHOSE V9 Turbo+ HEADSET", &[]);
        let chip = crate::device::test_device(0x3837, 0x6008, "V9 Turbo", &[]);
        let live = vec![(cable, None), (chip, None)];
        let members = cable_members(&card, std::slice::from_ref(&card), &live);
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].device.product_id, 0x6009);
        assert!(belongs_to_card(0x3837, 0x6008, "V9 Turbo", None, std::slice::from_ref(&card)));
        let two = vec![card.clone(), { let mut c = card.clone(); c.id = "14391:24586:x".into(); c }];
        assert!(cable_members(&card, &two, &live).is_empty());
    }

    fn card_of(vendor_id: u16, product_id: u16, product: &str, driver_id: &str) -> Card {
        let mut c = Card::new(&format!("{vendor_id}:{product_id}:"));
        c.driver_id = Some(driver_id.into());
        c.product = Some(product.into());
        c
    }

    // test/check-1226.test.js 'pairing: mice of different makers on PixArt's shared ids are never one card'
    #[test]
    fn mice_of_different_makers_on_pixarts_shared_ids_are_never_one_card() {
        let on_cable = |product: &str| (crate::device::test_device(0x093a, 0x622c, product, &[]), Some("cosmic-byte"));
        let live = [on_cable("SC900PRO"), on_cable("LB-M9PRO")];
        let members = |card: &Card| cable_members(card, std::slice::from_ref(card), &live).iter().map(|m| m.device.product.clone()).collect::<Vec<_>>();
        let belongs = |card: &Card| belongs_to_card(0x093a, 0x622c, "SC900PRO", Some("cosmic-byte"), std::slice::from_ref(card));
        for other in ["Lunacy Another One", "incott 8K wireless mouse"] {
            let mine = card_of(0x093a, 0x522c, other, "cosmic-byte");
            assert!(members(&mine).is_empty() && !belongs(&mine), "{other}");
        }
        let mine = card_of(0x093a, 0x522c, "SC900PRO", "cosmic-byte");
        assert_eq!(members(&mine), ["SC900PRO"]);
        assert!(belongs(&mine));
    }

    // test/check-1226.test.js 'pairing: Keychron and Lemokey 8K mice on their cable never take each other's level'
    #[test]
    fn keychron_and_lemokey_8k_mice_on_their_cable_never_take_each_others_level() {
        let pair = |vendor: u16, card_id: u16, live_id: u16| {
            let mine = [card_of(vendor, card_id, "", "tabled")];
            let live = [(crate::device::test_device(vendor, live_id, "", &[]), Some("tabled"))];
            let members: Vec<u16> = cable_members(&mine[0], &mine, &live).iter().map(|m| m.device.product_id).collect();
            (members, belongs_to_card(vendor, live_id, "", Some("tabled"), &mine))
        };
        for (vendor, a, b) in [(0x3434, 0xd06e, 0xd091), (0x362d, 0xd034, 0xd050), (0x362d, 0xd046, 0xd047)] {
            assert_eq!(pair(vendor, a, b), (vec![], false), "the second mouse can still be added");
        }
        // Keychron's own receiver: its mouse on the cable is read there, as an M6 already was
        assert_eq!(pair(0x3434, 0xd028, 0xd06e), (vec![0xd06e], true));
    }

    // test/cable.test.js 'Attack Shark G3 Pro cable 1d57:212c pairs with the Xenta receiver 1d57:fa60'
    #[test]
    fn attack_shark_g3_pro_cable_pairs_with_the_xenta_receiver() {
        let card = |pid: u16| {
            let mut c = Card::new(&format!("{}:{pid}:", 0x1d57));
            c.driver_id = Some("beken".into());
            c
        };
        let live_of = |pids: &[u16]| -> Vec<(LogicalDevice, Option<&'static str>)> {
            pids.iter().map(|&pid| (crate::device::test_device(0x1d57, pid, "", &[]), Some("beken"))).collect()
        };
        let members = |of: &Card, cards: &[Card], live: &[(LogicalDevice, Option<&'static str>)]| {
            cable_members(of, cards, live).iter().map(|m| m.device.product_id).collect::<Vec<_>>()
        };
        let belongs = |cards: &[Card]| belongs_to_card(0x1d57, 0x212c, "", Some("beken"), cards);
        let (receiver, other, wired) = (card(0xfa60), card(0xfa61), card(0x212c));
        assert_eq!(family_of_card(&receiver), Some(fam("beken:1d57", Some(false), false)));
        assert_eq!(family_of_card(&wired), Some(fam("beken:1d57", Some(true), false)));
        let live = live_of(&[0xfa60, 0x212c]);
        assert_eq!(members(&receiver, &[receiver.clone()], &live), [0x212c]);
        assert!(belongs(&[receiver.clone()]));
        assert!(!belongs(&[]));
        // two receivers: which one's mouse is on the cable can't be told; a hidden one doesn't count
        assert!(members(&receiver, &[receiver.clone(), other.clone()], &live).is_empty());
        assert!(!belongs(&[receiver.clone(), other.clone()]));
        let mut hidden = other;
        hidden.hidden = true;
        assert_eq!(members(&receiver, &[receiver.clone(), hidden], &live), [0x212c]);
        // a card of the cable itself keeps it, and never reads the receiver as its cable
        assert!(members(&receiver, &[receiver.clone(), wired.clone()], &live).is_empty());
        assert!(members(&wired, &[wired.clone()], &live).is_empty());
        // a second receiver is no cable
        assert!(members(&receiver, &[receiver.clone()], &live_of(&[0xfa60, 0xfa65])).is_empty());
    }
}
