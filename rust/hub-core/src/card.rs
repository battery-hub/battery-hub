//! A saved device ("card"), as the Electron app keeps it in its settings file under `devices`.
//! Same JSON field names, so the Rust app reads the Electron app's file and the existing
//! dashboard shows the same objects. Keys this struct doesn't know are kept in `extra`.
//!
//! Reading is lenient: a field with an unexpected type becomes "absent" rather than failing the
//! whole file.

use serde::de::{Deserializer, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Profile, Reading};

/// One point of a card's battery history: `{ t, c, ch }`, with `off: 1` when the device was off or gone
/// since the point before (estimate.js doesn't count that time as used).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HistPoint {
    /// When, in ms since 1970.
    #[serde(deserialize_with = "de_i64")]
    pub t: i64,
    /// Capacity, 0-100.
    #[serde(deserialize_with = "de_i64")]
    pub c: i64,
    /// 1 while charging, else 0.
    #[serde(default, deserialize_with = "de_flag")]
    pub ch: u8,
    #[serde(default, deserialize_with = "de_flag", skip_serializing_if = "is_zero")]
    pub off: u8,
}

fn is_zero(flag: &u8) -> bool {
    *flag == 0
}

/// Another connection of the same physical device (cable, receiver, Bluetooth, Windows).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub id: String,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub driver_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_profile")]
    pub profile: Option<Profile>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    #[serde(default)]
    pub id: String,
    #[serde(default, deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub driver_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_profile")]
    pub profile: Option<Profile>,
    #[serde(default, deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub custom_icon: Option<String>,
    #[serde(default, deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub order: Option<f64>,
    #[serde(default, deserialize_with = "de_bool")]
    pub hidden: bool,
    /// Its own low-battery level (null = the one in Settings).
    #[serde(default, deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub alert_threshold: Option<f64>,
    /// Its own old-reading alert: null follows Settings, 0 off, 1-14 days.
    #[serde(default, deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub stale_alert_days: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub stale_alerted_for: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// The type a receiver's device reported (JS `deviceType`), saved when it is added.
    #[serde(default, deserialize_with = "de_opt_string", skip_serializing_if = "Option::is_none")]
    pub device_type: Option<String>,
    #[serde(default, deserialize_with = "de_links", skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    #[serde(default, deserialize_with = "de_opt_reading")]
    pub last_reading: Option<Reading>,
    #[serde(default, deserialize_with = "de_opt_f64", skip_serializing_if = "Option::is_none")]
    pub last_reading_at: Option<f64>,
    /// The last reading came over Bluetooth: a HID path with a Bluetooth HID service, or a Windows
    /// or Bluetooth LE battery of kind "bluetooth". Rust only (the new design's Bluetooth mark);
    /// absent means not.
    #[serde(default, deserialize_with = "de_bool", skip_serializing_if = "std::ops::Not::not")]
    pub bluetooth: bool,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub last_error: Option<String>,
    /// JS `online`: `false` means shown away; absent/true means not.
    #[serde(default, deserialize_with = "de_opt_bool", skip_serializing_if = "Option::is_none")]
    pub online: Option<bool>,
    #[serde(default, deserialize_with = "de_u32")]
    pub failed_reads: u32,
    #[serde(default, deserialize_with = "de_history", skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<HistPoint>,
    /// Keys this version doesn't know, kept as they were.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Card {
    pub fn new(id: &str) -> Self {
        Card { id: id.to_string(), ..Default::default() }
    }

    /// The name shown for it: its own name, else the product, else "Device".
    pub fn display_name(&self) -> String {
        self.custom_name
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| self.product.clone().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "Device".to_string())
    }

    /// JS `card.online === false`.
    pub fn is_offline(&self) -> bool {
        self.online == Some(false)
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// A card from any JSON value; `None` only when it isn't an object.
    pub fn from_value(v: &Value) -> Option<Card> {
        if !v.is_object() {
            return None;
        }
        serde_json::from_value(v.clone()).ok()
    }
}

// ---- lenient field readers ----

fn de_opt_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(s),
        _ => None,
    })
}

fn de_opt_f64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(Value::deserialize(d)?.as_f64())
}

fn de_i64<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    Ok(Value::deserialize(d)?.as_f64().map(|f| f.round() as i64).unwrap_or(0))
}

fn de_u32<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    Ok(Value::deserialize(d)?.as_f64().map(|f| f.max(0.0) as u32).unwrap_or(0))
}

fn de_flag<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Bool(b) => b as u8,
        Value::Number(n) => (n.as_f64().unwrap_or(0.0) != 0.0) as u8,
        _ => 0,
    })
}

fn de_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(matches!(Value::deserialize(d)?, Value::Bool(true)))
}

fn de_opt_bool<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    Ok(Value::deserialize(d)?.as_bool())
}

fn de_opt_profile<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Profile>, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
}

fn de_opt_reading<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Reading>, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(reading_from_value(&v))
}

/// A saved `lastReading`, accepting what older versions wrote (a float capacity, a missing
/// charging flag).
pub fn reading_from_value(v: &Value) -> Option<Reading> {
    let o = v.as_object()?;
    let capacity = o.get("capacity")?.as_f64()?;
    let charging = o.get("charging").and_then(Value::as_bool);
    let voltage_mv = o.get("voltageMv").and_then(Value::as_f64).map(|f| f.max(0.0) as u32);
    let parts = o.get("parts").and_then(|p| serde_json::from_value(p.clone()).ok());
    let model = o.get("model").and_then(Value::as_str).filter(|m| !m.is_empty()).map(crate::Model::new);
    Some(Reading { capacity: capacity.round().clamp(0.0, 100.0) as u8, charging, voltage_mv, parts, model })
}

fn de_links<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Link>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(items) => items.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect(),
        _ => Vec::new(),
    })
}

fn de_history<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<HistPoint>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(items) => items.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect(),
        _ => Vec::new(),
    })
}

#[allow(dead_code)]
fn ignore<'de, D: Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    IgnoredAny::deserialize(d).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bluetooth_flag_is_kept_only_when_true() {
        let card = Card::from_value(&serde_json::json!({"id": "bt:A"})).unwrap();
        assert!(!card.bluetooth);
        assert!(card.to_value().get("bluetooth").is_none());
        let card = Card::from_value(&serde_json::json!({"id": "bt:A", "bluetooth": "yes"})).unwrap();
        assert!(!card.bluetooth); // only a real true
        let card = Card::from_value(&serde_json::json!({"id": "bt:A", "bluetooth": true})).unwrap();
        assert!(card.bluetooth);
        assert_eq!(card.to_value()["bluetooth"], true);
        assert!(card.extra.get("bluetooth").is_none());
    }

    #[test]
    fn reads_what_the_electron_app_wrote() {
        let v: Value = serde_json::from_str(
            r#"{"driverId":"kysona","profile":null,"product":"VXE NordicMouse 1K Dongle","manufacturer":"Compx",
            "hidden":false,"id":"13652:62858:","lastReading":{"capacity":50,"charging":false,"voltageMv":3892},
            "lastReadingAt":1796148058975,"lastError":null,"failedReads":0,"online":true,"alertThreshold":20,"order":1,
            "history":[{"t":1796148058975,"c":50,"ch":0}],"somethingNew":{"a":1}}"#,
        )
        .unwrap();
        let card = Card::from_value(&v).unwrap();
        assert_eq!(card.driver_id.as_deref(), Some("kysona"));
        assert_eq!(card.last_reading.unwrap().voltage_mv, Some(3892));
        assert_eq!(card.alert_threshold, Some(20.0));
        assert_eq!(card.history.len(), 1);
        assert_eq!(card.extra.get("somethingNew"), Some(&serde_json::json!({"a":1})));
        // and back: the same keys come out
        let out = card.to_value();
        assert_eq!(out["lastReading"]["capacity"], 50);
        assert_eq!(out["somethingNew"]["a"], 1);
        assert_eq!(out["lastError"], Value::Null);
    }

    #[test]
    fn bad_fields_are_dropped_not_fatal() {
        let v = serde_json::json!({"id":"x","lastReading":{"capacity":"oops"},"history":[{"t":1}, {"t":2,"c":3}],"links":"no"});
        let card = Card::from_value(&v).unwrap();
        assert!(card.last_reading.is_none());
        assert_eq!(card.history.len(), 1);
        assert!(card.links.is_empty());
    }
}
