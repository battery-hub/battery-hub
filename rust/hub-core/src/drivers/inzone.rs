//! STUB: port of src/main/hid/drivers/inzone.js (upgrade-electron branch). Replace this file.

use crate::drivers::Driver;
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

pub struct Inzone;

impl Driver for Inzone {
    fn id(&self) -> &'static str {
        "inzone"
    }

    fn matches(&self, _device: &LogicalDevice) -> bool {
        false
    }

    fn read_battery(&self, _hid: &mut Hid, _device: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        Err("not ported yet".into())
    }
}
