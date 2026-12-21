//! Device identities (port of src/main/identity.js).
//!
//! One physical device can show up several ways: a DualSense on its cable and over Bluetooth, or
//! a Bluetooth mouse both as a HID device and through Windows. Each is a "route" to the same card.
//! The Bluetooth address is the proof they are the same device. It is in the HID serial number on
//! Bluetooth and in the Windows device id, and PlayStation controllers report it over USB too.

use std::sync::LazyLock;

use regex::Regex;

use crate::card::{Card, Link};
use crate::LogicalDevice;

/// identity.js `address(text)`: "mac:<12 lowercase hex>" for a bare 12-digit lowercase hex
/// address, otherwise `None`.
pub fn address(text: &str) -> Option<String> {
    let ok = text.len() == 12 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (ok && !is_placeholder(text)).then(|| format!("mac:{text}"))
}

/// A serial some makers put on every unit instead of a real one: one digit twelve times over. It
/// has an address's shape but says nothing about which device it is.
fn is_placeholder(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 12 && b.iter().all(|c| *c == b[0])
}

/// The USB vendor in a card's or device's id, or `None` (Windows' own entries have none).
fn vendor_of(id: &str) -> Option<&str> {
    static USB_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+):\d+:").unwrap());
    USB_ID.captures(id).map(|m| m.get(1).unwrap().as_str())
}

/// identity.js `sameMaker(a, b)`, by id. False when both name their maker and it isn't the same
/// one: two such devices are never one, whatever their serials say.
pub fn same_maker(a: &str, b: &str) -> bool {
    match (vendor_of(a), vendor_of(b)) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    }
}

/// Receiver id + wireless PID.
static RECEIVER_CHILD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[^:]*:[^:]*:[^:]*:[0-9a-f]{4}$").unwrap());
static WINDOWS_DEV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"dev_([0-9a-f]{12})").unwrap());
static BLE_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ble:([0-9a-f]{12})$").unwrap());
/// identity.js `isWindowsRoute`; `audio:` is a device read through its maker's audio driver (Misiom, dddee42).
static WINDOWS_ROUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(bt|ble|xinput|audio):").unwrap());

/// identity.js `identityOf(device)`. `serial` is the live device's HID serial (JS `serialNumber`),
/// or `None` for a card, whose serial is the third part of its id.
pub fn identity_of(identity: Option<&str>, id: &str, serial: Option<&str>) -> Option<String> {
    // One saved before placeholders were left out counts as none.
    if let Some(i) = identity.filter(|s| !s.is_empty() && !is_placeholder(s.strip_prefix("mac:").unwrap_or(s))) {
        return Some(i.to_string());
    }
    let id = id.to_lowercase();
    // A device on a Lightspeed receiver shares the receiver's serial with its neighbours.
    if RECEIVER_CHILD.is_match(&id) {
        return None;
    }
    if let Some(m) = WINDOWS_DEV.captures(&id).or_else(|| BLE_ID.captures(&id)) {
        return Some(format!("mac:{}", &m[1]));
    }
    let serial = match serial {
        Some(s) => s.to_lowercase(),
        None => id.split(':').nth(2).unwrap_or("").to_string(),
    };
    address(&serial)
}

pub fn identity_of_card(card: &Card) -> Option<String> {
    identity_of(card.identity.as_deref(), &card.id, None)
}

pub fn identity_of_live(device: &LogicalDevice) -> Option<String> {
    identity_of(None, &device.id, Some(&device.serial))
}

/// identity.js `isWindowsRoute`: ids the poller reads through Windows (bt:, ble:, xinput:, audio:).
pub fn is_windows_route(id: &str) -> bool {
    WINDOWS_ROUTE.is_match(id)
}

/// identity.js `routesOf(card)`: ways to read a card, best first: a direct read beats what
/// Windows last remembered.
pub fn routes_of(card: &Card) -> Vec<Link> {
    let mut routes = vec![Link { id: card.id.clone(), driver_id: card.driver_id.clone(), profile: card.profile.clone() }];
    routes.extend(card.links.iter().cloned());
    routes.sort_by_key(|r| is_windows_route(&r.id)); // stable, like Array.prototype.sort
    routes
}

/// identity.js `keeperOf(cards)`: the card that survives a merge keeps the user's name, then the
/// longest history (the first of equals).
pub fn keeper_of(cards: &[Card]) -> &Card {
    let score = |c: &Card| (if c.custom_name.as_deref().is_some_and(|s| !s.is_empty()) { 1e6 } else { 0.0 }) + c.history.len() as f64;
    let mut best = &cards[0];
    for c in &cards[1..] {
        if score(c) > score(best) {
            best = c;
        }
    }
    best
}

/// identity.js `planMerges(devices)`: cards that are really one device, as (keep, drop) id lists.
pub fn plan_merges(cards: &[Card]) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<Card>)> = Vec::new();
    for card in cards {
        let Some(identity) = identity_of_card(card) else { continue };
        match groups.iter_mut().find(|(i, _)| *i == identity) {
            Some((_, g)) => g.push(card.clone()),
            None => groups.push((identity, vec![card.clone()])),
        }
    }
    groups
        .into_iter()
        .flat_map(|(_, g)| {
            // Two makers on one address: that address isn't proof of anything, so only cards of
            // one maker join.
            let mut makers: Vec<String> = Vec::new();
            for v in g.iter().filter_map(|c| vendor_of(&c.id)) {
                if !makers.iter().any(|m| m == v) {
                    makers.push(v.to_string());
                }
            }
            if makers.len() < 2 {
                return vec![g];
            }
            makers.iter().map(|m| g.iter().filter(|c| vendor_of(&c.id) == Some(m)).cloned().collect()).collect()
        })
        .filter(|g: &Vec<Card>| g.len() >= 2)
        .map(|g| {
            let keep = keeper_of(&g).id.clone();
            let drop = g.iter().filter(|c| c.id != keep).map(|c| c.id.clone()).collect();
            (keep, drop)
        })
        .collect()
}

/// identity.js `planReceiverMoves(devices, live)`: a Lightspeed receiver's card from before its
/// devices got cards of their own goes to the device it was reading, the one in the lowest slot.
/// Returns (card id, live child).
pub fn plan_receiver_moves<'a>(cards: &[Card], live: &'a [LogicalDevice]) -> Vec<(String, &'a LogicalDevice)> {
    let mut moves = Vec::new();
    for parent in live.iter().filter(|d| d.expanded) {
        let Some(card) = cards.iter().find(|c| c.id == parent.id) else { continue };
        if card.driver_id.as_deref() != Some("hidpp") {
            continue;
        }
        let prefix = format!("{}:", parent.id);
        let children: Vec<&LogicalDevice> = live.iter().filter(|d| d.receiver.is_some() && d.id.starts_with(&prefix)).collect();
        let Some(first) = children.iter().copied().reduce(|a, b| if b.receiver.unwrap().slot < a.receiver.unwrap().slot { b } else { a }) else {
            continue;
        };
        if cards.iter().any(|c| routes_of(c).iter().any(|r| r.id == first.id)) {
            continue; // it has a card already
        }
        moves.push((card.id.clone(), first));
    }
    moves
}

/// A saved USB card id: vendor:product:serial in decimal (no receiver slot, no Windows route).
static USB_CARD_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+:\d+:[^:]*$").unwrap());

/// identity.js `planSerialMoves(devices, live)` (upgrade-electron 4b74364). A card's id is
/// vendor:product:serial. Some devices come back under another serial (issue #424: a ROG OMNI
/// RECEIVER card said "not connected" while the same receiver showed up in Add device as new, and
/// adding it again made a second card, over and over). Only the serial differs, so the card moves
/// to the connected device when it is the only one of that vendor and product, no card has it, and
/// no other card of that model is missing too (then which is which can't be told). Devices told
/// apart by an identity (a Bluetooth address, a receiver slot) never move this way.
///
/// A receiver without a serial is told apart by its Windows container id (~..., device.rs), which it
/// didn't have before and which changes with the USB port. Its devices' ids start with the
/// receiver's, so their cards follow it by the same rules, for the same wireless PID (23b50ad).
/// Returns (card id, live device).
pub fn plan_serial_moves<'a>(cards: &[Card], live: &'a [LogicalDevice]) -> Vec<(String, &'a LogicalDevice)> {
    let mut claimed: Vec<String> = cards.iter().flat_map(|c| routes_of(c).into_iter().map(|r| r.id)).collect();
    let missing: Vec<&Card> = cards
        .iter()
        .filter(|c| !c.hidden && !live.iter().any(|d| d.id == c.id) && USB_CARD_ID.is_match(&c.id) && identity_of_card(c).is_none())
        .collect();
    let mut moves = Vec::new();
    for card in &missing {
        let mut parts = card.id.split(':');
        let (Some(Ok(vendor)), Some(Ok(product))) = (parts.next().map(str::parse::<u32>), parts.next().map(str::parse::<u32>)) else {
            continue;
        };
        let prefix = format!("{vendor}:{product}:");
        if missing.iter().any(|c| c.id != card.id && c.id.starts_with(&prefix)) {
            continue;
        }
        let same: Vec<&LogicalDevice> =
            live.iter().filter(|d| u32::from(d.vendor_id) == vendor && u32::from(d.product_id) == product && d.receiver.is_none()).collect();
        let [to] = same[..] else { continue };
        if claimed.contains(&to.id) || identity_of_live(to).is_some() {
            continue;
        }
        moves.push((card.id.clone(), to));
        claimed.push(to.id.clone());
    }
    let children: Vec<(&Card, String)> = cards
        .iter()
        .filter(|c| !c.hidden && !live.iter().any(|d| d.id == c.id) && identity_of_card(c).is_none())
        .filter_map(|c| Some((c, serialless_child(&c.id)?)))
        .collect();
    for (card, key) in &children {
        if children.iter().any(|(c, k)| c.id != card.id && k == key) {
            continue;
        }
        let same: Vec<&LogicalDevice> =
            live.iter().filter(|d| d.receiver.is_some() && serialless_child(&d.id).as_ref() == Some(key)).collect();
        let [to] = same[..] else { continue };
        if claimed.contains(&to.id) {
            continue;
        }
        moves.push((card.id.clone(), to));
        claimed.push(to.id.clone());
    }
    moves
}

/// identity.js `childKey`: "vendor:product:wpid" of a device on a receiver without a serial, whose id
/// is "vendor:product::wpid" or "vendor:product:~container:wpid".
fn serialless_child(id: &str) -> Option<String> {
    static CHILD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([0-9]+:[0-9]+):(?:~[0-9a-f]+)?:([0-9a-f]{4})$").unwrap());
    CHILD.captures(id).map(|m| format!("{}:{}", &m[1], &m[2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    // identity.js isWindowsRoute: /^(bt|ble|xinput|audio):/ (audio: added in dddee42 for Misiom)
    #[test]
    fn windows_routes() {
        for id in ["bt:X", "ble:D228599C0140", "xinput:0", "audio:39a5:3ff1"] {
            assert!(is_windows_route(id), "{id}");
        }
        for id in ["1:2:abc", "audio", "AUDIO:39a5:3ff1", "usb:1"] {
            assert!(!is_windows_route(id), "{id}");
        }
    }

    fn card_with(id: &str, identity: Option<&str>) -> Card {
        let mut c = Card::new(id);
        c.identity = identity.map(str::to_string);
        c
    }

    // test/review-1221 'R17: a placeholder serial never makes two devices one'
    #[test]
    fn a_placeholder_serial_never_makes_two_devices_one() {
        for serial in ["000000000000", "ffffffffffff", "111111111111"] {
            assert_eq!(identity_of(None, &format!("1133:1:{serial}"), None), None, "{serial}");
            assert_eq!(identity_of(None, "1133:1:x", Some(serial)), None, "{serial}");
        }
        // saved by an older version
        let a = card_with("1133:1:000000000000", Some("mac:000000000000"));
        let b = card_with("5426:2:000000000000", Some("mac:000000000000"));
        assert!(plan_merges(&[a, b]).is_empty());
        assert_eq!(identity_of(None, "1356:3302:d228599c0140", None), Some("mac:d228599c0140".into()));
    }

    // test/review-1221 'R17: one address on two makers' devices joins neither, one maker's cards still join'
    #[test]
    fn one_address_on_two_makers_devices_joins_neither() {
        let one = card_with("1133:1:d228599c0140", None);
        let two = card_with("5426:2:d228599c0140", None);
        let bt = card_with(r"bt:BTHLE\Dev_d228599c0140\8&1", None);
        assert!(plan_merges(&[one.clone(), two, bt.clone()]).is_empty());
        assert_eq!(plan_merges(&[one.clone(), bt]).len(), 1, "USB and Bluetooth of one device");
        assert_eq!(plan_merges(&[one, card_with("1133:9:d228599c0140", None)]).len(), 1);
        assert!(!same_maker("1133:1:a", "5426:2:a") && same_maker("1133:1:a", "1133:2:b") && same_maker("bt:x", "5426:2:a"));
    }

    #[test]
    fn addresses() {
        assert_eq!(address("143a9ae2ea5c"), Some("mac:143a9ae2ea5c".into()));
        assert_eq!(address("143A9AE2EA5C"), None); // JS /^[0-9a-f]{12}$/ is case-sensitive
        assert_eq!(address("0123456789"), None);
    }

    #[test]
    fn identities_like_identity_js() {
        assert_eq!(identity_of(None, "1356:3302:143a9ae2ea5c", None), Some("mac:143a9ae2ea5c".into()));
        assert_eq!(identity_of(None, "1356:3302:", Some("143A9AE2EA5C")), Some("mac:143a9ae2ea5c".into()));
        assert_eq!(identity_of(None, r"bt:BTHLE\Dev_d228599c0140\8&1420c792&0&d228599c0140", None), Some("mac:d228599c0140".into()));
        assert_eq!(identity_of(None, "ble:D228599C0140", None), Some("mac:d228599c0140".into()));
        assert_eq!(identity_of(None, "1133:50503:ABCDEF012345:405f", None), None); // receiver child
        assert_eq!(identity_of(Some("logi:1:2"), "x", None), Some("logi:1:2".into()));
        assert_eq!(identity_of(None, "14391:24586:0123456789AB", None), Some("mac:0123456789ab".into()));
    }

    #[test]
    fn routes_put_windows_last_and_merges_keep_names() {
        let mut card = Card::new("bt:BTHLE\\Dev_x");
        card.links.push(Link { id: "1133:45122:d228599c0140".into(), driver_id: Some("hidpp".into()), profile: None });
        let r = routes_of(&card);
        assert_eq!(r[0].id, "1133:45122:d228599c0140");
        let mut a = Card::new("1356:3302:143a9ae2ea5c");
        let mut b = Card::new("1356:3302:");
        b.identity = Some("mac:143a9ae2ea5c".into());
        b.custom_name = Some("Pad".into());
        a.history = vec![crate::card::HistPoint { t: 1, c: 1, ch: 0, off: 0 }];
        let plans = plan_merges(&[a, b]);
        assert_eq!(plans, vec![("1356:3302:".to_string(), vec!["1356:3302:143a9ae2ea5c".to_string()])]);
    }

    // test/check-1212.test.js on upgrade-electron (4b74364).
    fn usb(vendor: u16, product: u16, serial: &str) -> LogicalDevice {
        let mut d = crate::device::test_device(vendor, product, "", &[]);
        d.id = format!("{vendor}:{product}:{serial}");
        d.serial = serial.to_string();
        d
    }
    // ROG OMNI RECEIVER 0b05:1ace in decimal: 2821:6862.
    fn omni(serial: &str) -> LogicalDevice {
        usb(0x0b05, 0x1ace, serial)
    }
    fn card(id: &str) -> Card {
        let mut c = Card::new(id);
        c.driver_id = Some("rog-omni".into());
        c
    }
    fn targets(moves: Vec<(String, &LogicalDevice)>) -> Vec<(String, String)> {
        moves.into_iter().map(|(from, to)| (from, to.id.clone())).collect()
    }

    #[test]
    fn a_card_whose_device_came_back_under_another_serial_moves_to_it() {
        let c = card("2821:6862:AAA");
        assert_eq!(targets(plan_serial_moves(&[c.clone()], &[omni("BBB")])), vec![("2821:6862:AAA".to_string(), "2821:6862:BBB".to_string())]);
        // and an empty serial (Windows failed to read it) the same way
        assert_eq!(plan_serial_moves(&[c], &[omni("")]).len(), 1);
    }

    // test/catalog.test.js 'a card saved under the old serial-less id moves to the one connected
    // device of that model'
    #[test]
    fn a_card_from_before_the_container_id_moves_to_the_one_device_of_that_model() {
        let mut live = omni("");
        live.id = "2821:6862:~aaaaaaaa0000".into();
        assert_eq!(targets(plan_serial_moves(&[card("2821:6862:")], &[live.clone()])), vec![("2821:6862:".to_string(), live.id.clone())]);
        let mut second = live.clone();
        second.id = "2821:6862:~bbbbbbbb0000".into();
        assert!(plan_serial_moves(&[card("2821:6862:")], &[live, second]).is_empty(), "two of them: which one can't be told");
    }

    // test/receiver-moves.test.js (23b50ad). Logitech receiver 046d:c547 in decimal: 1133:50503.
    #[test]
    fn cards_on_a_receiver_without_a_serial_follow_its_container_id() {
        let child = |receiver: &str, wpid: &str| {
            let mut d = usb(1133, 50503, "");
            d.id = format!("1133:50503:{receiver}:{wpid}");
            d.receiver = Some(crate::device::Receiver { slot: 1, wpid: 0, kind: 0 });
            d
        };
        let on = |receiver: &str, wpid: &str| {
            let mut c = Card::new(&format!("1133:50503:{receiver}:{wpid}"));
            c.driver_id = Some("hidpp".into());
            c
        };
        let (a, b) = ("~3e68e8561842", "~82ec72f8cda6");
        let moved = |from: String, to: &str| (from, to.to_string());
        // from before the container id
        assert_eq!(
            targets(plan_serial_moves(&[on("", "40a9"), on("", "4099")], &[child(a, "40a9"), child(a, "4099")])),
            vec![moved("1133:50503::40a9".into(), "1133:50503:~3e68e8561842:40a9"), moved("1133:50503::4099".into(), "1133:50503:~3e68e8561842:4099")]
        );
        // to another USB port
        assert_eq!(
            targets(plan_serial_moves(&[on(a, "40a9")], &[child(b, "40a9")])),
            vec![moved("1133:50503:~3e68e8561842:40a9".into(), "1133:50503:~82ec72f8cda6:40a9")]
        );
        // which is which can't be told, or something else tells them apart
        let none = |cards: &[Card], live: &[LogicalDevice]| assert!(plan_serial_moves(cards, live).is_empty(), "{:?}", cards[0].id);
        let live = child(a, "40a9");
        none(&[on("", "40a9")], &[live.clone(), child(b, "40a9")]); // two of one model
        none(&[on("", "40a9"), on("~111111111111", "40a9")], &[live.clone()]); // two cards missing
        none(&[on("", "40a9"), on(a, "40a9")], &[live.clone()]); // it has a card
        none(&[on("", "40a9")], &[child(a, "4099")]); // another model
        none(&[on("XYZ", "40a9")], &[live.clone()]); // a real serial
        let mut joined = on("", "40a9");
        joined.identity = Some("logi:1:2".into());
        none(&[joined], &[live.clone()]); // joined by its own id instead
        let mut hidden = on("", "40a9");
        hidden.hidden = true;
        none(&[hidden], &[live]);
    }

    #[test]
    fn no_serial_move_when_connected_claimed_or_ambiguous() {
        let c = card("2821:6862:AAA");
        assert!(plan_serial_moves(&[c.clone()], &[omni("AAA")]).is_empty());
        assert!(plan_serial_moves(&[c.clone(), card("2821:6862:BBB")], &[omni("BBB")]).is_empty());
        assert!(plan_serial_moves(&[c.clone()], &[omni("BBB"), omni("CCC")]).is_empty());
        assert!(plan_serial_moves(&[c.clone(), card("2821:6862:CCC")], &[omni("BBB")]).is_empty());
        let mut hidden = c;
        hidden.hidden = true;
        assert!(plan_serial_moves(&[hidden], &[omni("BBB")]).is_empty());
    }

    #[test]
    fn devices_told_apart_by_an_address_or_a_receiver_slot_never_move_by_serial() {
        let mut pad = Card::new("1356:2508:aabbccddeeff");
        pad.driver_id = Some("playstation".into());
        assert!(plan_serial_moves(&[pad], &[usb(1356, 2508, "112233445566")]).is_empty());
        let mut child = Card::new("1133:50475:XYZ:4099");
        child.driver_id = Some("hidpp".into());
        let mut live = usb(1133, 50475, "QQQ");
        live.id = "1133:50475:QQQ:4099".into();
        live.receiver = Some(crate::device::Receiver { slot: 1, wpid: 0x4099, kind: 0 });
        assert!(plan_serial_moves(&[child], &[live]).is_empty());
    }
}
