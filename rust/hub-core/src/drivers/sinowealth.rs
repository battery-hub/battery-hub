//! STUB: port of src/main/hid/drivers/sinowealth.js (upgrade-electron branch). Replace this file.

use crate::drivers::Driver;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

pub struct Sinowealth;

/// sinowealth.js GLORIOUS (Glorious's vendor id). Used by the cable identities (cable.js).
pub const GLORIOUS: u16 = 0;
/// sinowealth.js GLORIOUS_MODELS: each model's ids, the cable id first. Used by cable.js.
pub static GLORIOUS_MODELS: &[&[u16]] = &[];

impl Driver for Sinowealth {
    fn id(&self) -> &'static str {
        "sinowealth"
    }

    fn matches(&self, _device: &LogicalDevice) -> bool {
        false
    }

    fn read_battery(&self, _hid: &mut Hid, _device: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        Err("not ported yet".into())
    }
}
