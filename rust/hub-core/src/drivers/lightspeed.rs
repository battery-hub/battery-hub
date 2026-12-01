//! STUB: port of src/main/hid/drivers/lightspeed.js (upgrade-electron branch). Replace this file.

use crate::{Hid, LogicalDevice};

/// lightspeed.js `expandReceivers(devices, { fresh })`: split each Lightspeed receiver into one
/// logical device per paired device (children get `receiver: Some(..)`, the parent `expanded`).
/// Called by the poller after `Hid::list()`.
pub fn expand_receivers(_hid: &mut Hid, devices: Vec<LogicalDevice>, _fresh: bool) -> Vec<LogicalDevice> {
    devices
}
