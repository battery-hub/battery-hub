//! STUB: port of src/main/hid/drivers/mchose.js + ../headset_reader.py + ../../monitor.js (upgrade-electron branch). Replace this file.

use crate::drivers::Driver;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

pub struct Mchose;

impl Driver for Mchose {
    fn id(&self) -> &'static str {
        "mchose"
    }

    fn matches(&self, _device: &LogicalDevice) -> bool {
        false
    }

    fn read_battery(&self, _hid: &mut Hid, _device: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        Err("not ported yet".into())
    }
}
