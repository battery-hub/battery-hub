//! STUB: port of src/main/hid/drivers/mchose-mouse.js (upgrade-electron branch). Replace this file.

use crate::drivers::Driver;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

pub struct MchoseMouse;

impl Driver for MchoseMouse {
    fn id(&self) -> &'static str {
        "mchose-mouse"
    }

    fn matches(&self, _device: &LogicalDevice) -> bool {
        false
    }

    fn read_battery(&self, _hid: &mut Hid, _device: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        Err("not ported yet".into())
    }
}
