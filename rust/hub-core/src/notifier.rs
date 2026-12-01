//! When to show a notification (port of the logic in src/main/notifier.js). This decides; the app
//! shows the toast (translated) with the picture named in `Alert::icon`.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::card::Card;

/// A loose cable must not turn into a stream of alerts.
pub const CHARGING_QUIET_MS: i64 = 5 * 60_000;
/// Points above the alert level a battery must reach before it can alert again.
pub const LOW_RECOVER: f64 = 5.0;
const DAY_MS: f64 = 24.0 * 3_600_000.0;

/// One notification, in English (the app translates title and body with the same table the
/// windows use).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub body: String,
    /// "low" (assets/brand/mood-low.png), "charge" (mood-charge.png) or "app" (the app icon).
    pub icon: &'static str,
}

/// notifier.js ALERTS.
pub fn alert_low(name: &str, cap: u8) -> Alert {
    Alert { title: "Low battery".into(), body: format!("{name} is at {cap}%. Time to charge."), icon: "low" }
}
pub fn alert_charging(name: &str, cap: u8) -> Alert {
    Alert { title: "Charging".into(), body: format!("{name} is charging ({cap}%)."), icon: "charge" }
}
pub fn alert_charged(name: &str, cap: u8) -> Alert {
    Alert { title: "Fully charged".into(), body: format!("{name} is charged ({cap}%)."), icon: "app" }
}
pub fn alert_stale(name: &str, days: i64) -> Alert {
    Alert {
        title: "Old reading".into(),
        body: format!(
            "{name}: last reading {days} {} ago. Connect it in a way Battery Hub can read, like Bluetooth, to update it.",
            if days == 1 { "day" } else { "days" }
        ),
        icon: "app",
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// notifier.js `staleDaysOf(value)`: a device's own setting for the old reading alert: null
/// follows Settings, 0 is off for this device, 1 to 14 is its own number of days.
pub fn stale_days_of(value: &Value) -> Option<f64> {
    let n = match value {
        Value::Null => return None,
        Value::String(s) if s.is_empty() => return None,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        Value::Bool(b) => *b as u8 as f64,
        Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    if n <= 0.0 {
        return Some(0.0);
    }
    Some(crate::drivers::exchange::js_round(n).clamp(1.0, 14.0))
}

/// notifier.js `staleDaysFor(device, settings)`: the days that apply, or None when off.
pub fn stale_days_for(card: &Card, settings: &Map<String, Value>) -> Option<f64> {
    match card.stale_alert_days {
        Some(d) if d == 0.0 => None,
        Some(d) => Some(d),
        None => {
            if settings.get("notifyStale").and_then(Value::as_bool).unwrap_or(false) {
                settings.get("notifyStaleDays").and_then(Value::as_f64)
            } else {
                None
            }
        }
    }
}

#[derive(Default)]
pub struct Notifier {
    was_low: HashMap<String, bool>,
    was_charging: HashMap<String, bool>,
    charging_alert_at: HashMap<String, i64>,
}

impl Notifier {
    pub fn new() -> Self {
        Self::default()
    }

    /// notifier.js `check(device)`: called on every battery update; the alerts to show for this
    /// state change.
    pub fn check(&mut self, card: &Card, settings: &Map<String, Value>, now: i64) -> Vec<Alert> {
        let mut out = Vec::new();
        let Some(reading) = card.last_reading else { return out };
        if card.is_offline() {
            return out;
        }
        let s_bool = |k: &str| settings.get(k).and_then(Value::as_bool).unwrap_or(false);
        let cap = reading.capacity;
        let charging = reading.charging == Some(true);
        let name = card.display_name();

        if s_bool("notifyEnabled") {
            // A device can carry its own level; without one it follows the level in Settings.
            let threshold = card.alert_threshold.or_else(|| settings.get("notifyThreshold").and_then(Value::as_f64)).unwrap_or(20.0);
            let low = (cap as f64) <= threshold && !charging;
            if low && !self.was_low.get(&card.id).copied().unwrap_or(false) {
                out.push(alert_low(&name, cap));
            }
            // A reading that wobbles around the level must not alert each time it dips: only
            // charging or a clear rise above the level ends the low state.
            if low {
                self.was_low.insert(card.id.clone(), true);
            } else if charging || cap as f64 >= threshold + LOW_RECOVER {
                self.was_low.insert(card.id.clone(), false);
            }
        }

        // Only a real change counts: a device already charging when the app starts stays quiet.
        let was = self.was_charging.get(&card.id).copied();
        let last_alert = self.charging_alert_at.get(&card.id).copied().unwrap_or(0);
        if s_bool("notifyCharging") && was == Some(false) && charging && now - last_alert >= CHARGING_QUIET_MS {
            self.charging_alert_at.insert(card.id.clone(), now);
            out.push(alert_charging(&name, cap));
        }
        if s_bool("notifyCharged") && was == Some(true) && !charging && cap >= 95 {
            out.push(alert_charged(&name, cap));
        }
        self.was_charging.insert(card.id.clone(), charging);
        out
    }

    /// notifier.js `checkStale(device)`: the old reading alert, once per reading. Returns the
    /// alert and the `staleAlertedFor` value to store on the card.
    pub fn check_stale(&self, card: &Card, settings: &Map<String, Value>, now: i64) -> Option<(Alert, f64)> {
        let days = stale_days_for(card, settings)?;
        let read_at = card.last_reading_at.filter(|t| *t != 0.0)?;
        if card.hidden || card.stale_alerted_for == Some(read_at) {
            return None;
        }
        let age = now as f64 - read_at;
        if age < days * DAY_MS {
            return None;
        }
        Some((alert_stale(&card.display_name(), (age / DAY_MS).floor() as i64), read_at))
    }

    /// notifier.js `reset(id)`.
    pub fn reset(&mut self, id: &str) {
        self.was_low.remove(id);
        self.was_charging.remove(id);
        self.charging_alert_at.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::default_settings;
    use crate::Reading;

    fn card(cap: u8, charging: bool) -> Card {
        let mut c = Card::new("m");
        c.product = Some("Mouse".into());
        c.last_reading = Some(Reading::new(cap, charging));
        c
    }

    #[test]
    fn low_alert_once_per_crossing() {
        let s = default_settings();
        let mut n = Notifier::new();
        assert_eq!(n.check(&card(20, false), &s, 0), vec![alert_low("Mouse", 20)]);
        assert!(n.check(&card(19, false), &s, 0).is_empty());
        assert!(n.check(&card(21, false), &s, 0).is_empty()); // wobble above the level
        assert!(n.check(&card(20, false), &s, 0).is_empty());
        assert!(n.check(&card(25, false), &s, 0).is_empty()); // recovered by 5
        assert_eq!(n.check(&card(20, false), &s, 0).len(), 1);
    }

    #[test]
    fn charging_only_on_a_real_change_and_quietly() {
        let s = default_settings();
        let mut n = Notifier::new();
        assert!(n.check(&card(50, true), &s, 0).is_empty()); // already charging at start
        assert!(n.check(&card(50, false), &s, 1).is_empty());
        assert_eq!(n.check(&card(51, true), &s, CHARGING_QUIET_MS), vec![alert_charging("Mouse", 51)]);
        assert!(n.check(&card(51, false), &s, CHARGING_QUIET_MS + 1).is_empty());
        assert!(n.check(&card(52, true), &s, CHARGING_QUIET_MS + 2).is_empty()); // within 5 min
    }

    #[test]
    fn stale_days() {
        assert_eq!(stale_days_of(&Value::Null), None);
        assert_eq!(stale_days_of(&serde_json::json!(0)), Some(0.0));
        assert_eq!(stale_days_of(&serde_json::json!(40)), Some(14.0));
        assert_eq!(stale_days_of(&serde_json::json!("3")), Some(3.0));
        let mut s = default_settings();
        s.insert("notifyStale".into(), serde_json::json!(true));
        let mut c = card(50, false);
        c.last_reading_at = Some(0.0);
        assert!(Notifier::new().check_stale(&c, &s, 10 * DAY_MS as i64).is_none()); // lastReadingAt 0 = none
        c.last_reading_at = Some(1.0);
        let (a, at) = Notifier::new().check_stale(&c, &s, 3 * DAY_MS as i64).unwrap();
        assert!(a.body.contains("2 days ago"));
        assert_eq!(at, 1.0);
        c.stale_alerted_for = Some(1.0);
        assert!(Notifier::new().check_stale(&c, &s, 3 * DAY_MS as i64).is_none());
    }
}
