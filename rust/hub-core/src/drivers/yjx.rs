//! STUB: port of src/main/hid/drivers/yjx.js (upgrade-electron branch). Replace this file.

use crate::drivers::Driver;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

pub struct Yjx;

impl Driver for Yjx {
    fn id(&self) -> &'static str {
        "yjx"
    }

    fn matches(&self, _device: &LogicalDevice) -> bool {
        false
    }

    fn read_battery(&self, _hid: &mut Hid, _device: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        Err("not ported yet".into())
    }
}
