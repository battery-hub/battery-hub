//! The parts of src/renderer/estimate.js (and mood.js) the back end needs: how an offline card is
//! labelled, the "most urgent first" order the tray and flyout follow, and the tray face.

use std::cmp::Ordering;

use crate::card::Card;

/// estimate.js `isOffline`.
pub fn is_offline(card: &Card) -> bool {
    card.is_offline()
}

/// estimate.js `isCharging`.
pub fn is_charging(card: &Card) -> bool {
    card.last_reading.is_some_and(|r| r.charging == Some(true)) && !is_offline(card)
}

/// estimate.js `offLabel(device)`: what to call a device that is offline because its receiver
/// said it is off or got no answer. Only a headset is known to be off.
pub fn off_label(card: &Card) -> Option<&'static str> {
    if !is_offline(card) {
        return None;
    }
    let error = card.last_error.as_deref().unwrap_or("");
    let lower = error.to_lowercase();
    if !(lower.ends_with(" is off") || lower.ends_with(" is not answering")) {
        return None;
    }
    Some(if lower.starts_with("headset") && lower[7..].chars().next().is_none_or(|c| !c.is_alphanumeric() && c != '_') {
        "Turned off"
    } else {
        "Asleep or off"
    })
}

/// estimate.js `urgencyCompare(a, b)`: draining devices lowest first, then charging, then devices
/// with nothing to report; ties keep the user's own order.
pub fn urgency_compare(a: &Card, b: &Card) -> Ordering {
    let rank = |d: &Card| -> i32 {
        if is_offline(d) {
            3
        } else if d.last_reading.is_none() {
            2
        } else if is_charging(d) {
            1
        } else {
            0
        }
    };
    let level = |d: &Card| d.last_reading.map(|r| r.capacity as f64).unwrap_or(0.0);
    let order = |d: &Card| d.order.unwrap_or(1e9);
    rank(a)
        .cmp(&rank(b))
        .then(level(a).partial_cmp(&level(b)).unwrap_or(Ordering::Equal))
        .then(order(a).partial_cmp(&order(b)).unwrap_or(Ordering::Equal))
}

/// What the tray knows about one device (tray.js `info`).
#[derive(Debug, Clone, PartialEq)]
pub struct TrayInfo {
    pub capacity: Option<u8>,
    pub charging: bool,
    pub offline: bool,
}

/// icons.js `LEVEL_LOW` and `LEVEL_MID`: one set of limits for the colours everywhere.
pub const LEVEL_LOW: u8 = 20;
pub const LEVEL_MID: u8 = 45;

/// icons.js `levelTone(pct)`: "low" is red, "mid" orange, "high" green.
pub fn level_tone(level: u8) -> &'static str {
    match level {
        0..=LEVEL_LOW => "low",
        ..=LEVEL_MID => "mid",
        _ => "high",
    }
}

/// mood.js `moodFor(devices)`: the tray face for the battery that most needs attention. The red-eyed
/// face (sleep) and the orange-eyed one (low) come at the same levels as the cards' red and orange.
pub fn mood_for(devices: &[TrayInfo]) -> &'static str {
    let live: Vec<&TrayInfo> = devices.iter().filter(|d| !d.offline && d.capacity.is_some()).collect();
    let lowest = live.iter().filter(|d| !d.charging).filter_map(|d| d.capacity).min();
    match lowest {
        Some(l) if level_tone(l) == "low" => "sleep",
        Some(l) if level_tone(l) == "mid" => "low",
        _ if live.iter().any(|d| d.charging) => "charge",
        _ => "full",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reading;

    fn card(id: &str, cap: Option<u8>, charging: bool, online: Option<bool>, order: Option<f64>) -> Card {
        let mut c = Card::new(id);
        c.last_reading = cap.map(|c| Reading::new(c, charging));
        c.online = online;
        c.order = order;
        c
    }

    #[test]
    fn off_labels() {
        let mut c = card("a", Some(50), false, Some(false), None);
        c.last_error = Some("headset is off".into());
        assert_eq!(off_label(&c), Some("Turned off"));
        c.last_error = Some("mouse is not answering".into());
        assert_eq!(off_label(&c), Some("Asleep or off"));
        c.last_error = Some("not connected".into());
        assert_eq!(off_label(&c), None);
        c.online = Some(true);
        c.last_error = Some("headset is off".into());
        assert_eq!(off_label(&c), None);
    }

    #[test]
    fn urgency_order() {
        let mut v = vec![
            card("off", Some(5), false, Some(false), Some(0.0)),
            card("charging", Some(10), true, None, Some(1.0)),
            card("none", None, false, None, Some(2.0)),
            card("low", Some(30), false, None, Some(3.0)),
            card("lower", Some(20), false, None, Some(4.0)),
        ];
        v.sort_by(urgency_compare);
        let ids: Vec<&str> = v.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["lower", "low", "charging", "none", "off"]);
    }

    #[test]
    fn moods() {
        let d = |c: u8, ch: bool| TrayInfo { capacity: Some(c), charging: ch, offline: false };
        assert_eq!(mood_for(&[d(9, false), d(90, true)]), "sleep");
        assert_eq!([20, 21, 45, 46].map(|c| mood_for(&[d(80, false), d(c, false)])), ["sleep", "low", "low", "full"]);
        assert_eq!(mood_for(&[d(50, false), d(10, true)]), "charge");
        assert_eq!(mood_for(&[d(50, false)]), "full");
        assert_eq!(mood_for(&[]), "full");
    }
}
