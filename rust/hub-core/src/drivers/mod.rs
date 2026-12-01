//! Device drivers. Each one says which devices it claims and how to read them.
//! Ported one at a time from src/main/hid/drivers/*.js, checked in the same order.

use crate::device::{Kind, LogicalDevice};
use crate::hid::Hid;
use crate::{ReadError, Reading};

pub mod kysona;
pub mod playstation;

pub trait Driver: Sync {
    /// Same id as the Electron driver, so saved settings can carry over later.
    fn id(&self) -> &'static str;
    fn matches(&self, device: &LogicalDevice) -> bool;
    fn kind(&self, device: &LogicalDevice) -> Kind;
    fn read(&self, hid: &mut Hid, device: &LogicalDevice) -> Result<Reading, ReadError>;
}

static DRIVERS: &[&dyn Driver] = &[&kysona::Kysona, &playstation::PlayStation];

pub fn detect(device: &LogicalDevice) -> Option<&'static dyn Driver> {
    DRIVERS.iter().copied().find(|d| d.matches(device))
}
