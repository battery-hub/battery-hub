//! STUB: port of src/main/hid/drivers/logitech-f2.js (upgrade-electron branch). Replace this file.

use crate::drivers::Driver;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

pub struct LogitechF2;

impl Driver for LogitechF2 {
    fn id(&self) -> &'static str {
        "logitech-f2"
    }

    fn matches(&self, _device: &LogicalDevice) -> bool {
        false
    }

    fn read_battery(&self, _hid: &mut Hid, _device: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        Err("not ported yet".into())
    }
}
