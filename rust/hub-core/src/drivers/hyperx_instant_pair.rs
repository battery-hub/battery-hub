//! HyperX Instant Pair receiver, built into OMEN PCs (03f0:01bf paired, 01c5), with up to two devices
//! behind it; port of src/main/hid/drivers/hyperx-instant-pair.js (upgrade-electron 4304fbe). From
//! ferloom, whose owner measured a Cloud III S on it (slot 1, 62 %) and confirmed the fixed build:
//!
//! ```text
//! 70 02 -> 71 02 and three 8-byte records from byte 3: +1 state (1 connected), +2 vendor id, +4 product
//!          id, both little-endian; record 0 is the receiver itself
//! 50 <02 | slot << 6> -> 51 <the same> <percent> <1 charging>
//! ```
//!
//! Both are written to FF90/FF00; the battery answer comes on FFA0/FF00, so both collections are read.
//! 70 04 and 70 07 are pairing commands and are never sent. Only the headsets are read: nobody has seen a
//! mouse answer. Not confirmed on hardware here.

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::barracuda_x::Io;
use super::exchange::pad;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Model, Profile, Reading, Res};

const HP: u16 = 0x03f0;
const HEADSETS: [(u16, &str); 2] = [(0x05be, "HyperX Cloud III S Wireless"), (0x0bc1, "HyperX Cloud Flight 2 Wireless")];
const REPLY_MS: u64 = 1500;
const READ_SLICE_MS: i32 = 50;

pub struct HyperxInstantPair;

fn channel_of(d: &LogicalDevice, page: u16) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == page && c.usage == 0xff00)
}

/// The connected headset's slot and name in a 71 02 answer; `None` when the frame is another one,
/// `Some(None)` when none is on.
pub fn parse_slots(f: &[u8]) -> Option<Option<(u8, &'static str)>> {
    if f.len() < 27 || f[0] != 0x71 || f[1] != 0x02 {
        return None;
    }
    let word = |i: usize| u16::from(f[i]) | (u16::from(f[i + 1]) << 8);
    Some((1..=2u8).find_map(|slot| {
        let o = 3 + usize::from(slot) * 8;
        let (_, name) = HEADSETS.iter().find(|(id, _)| *id == word(o + 4))?;
        (f[o + 1] == 1 && word(o + 2) == HP).then_some((slot, *name))
    }))
}

fn battery_command(slot: u8) -> u8 {
    0x02 | (slot << 6)
}

/// The level and charging flag of the headset in `slot`.
pub fn parse_battery(f: &[u8], slot: u8) -> Option<Reading> {
    if f.len() < 4 || f[0] != 0x51 || f[1] != battery_command(slot) || !(1..=100).contains(&f[2]) {
        return None;
    }
    Some(Reading::new(f[2], f[3] == 1))
}

/// Writes `request` to the first collection and reads all of them in turn until `parse` takes a frame.
fn ask<T>(io: &mut impl Io, paths: &[&CStr], request: &[u8], parse: impl Fn(&[u8]) -> Option<T>) -> Res<T> {
    for path in paths {
        io.read_queued(path)?;
    }
    io.write(paths[0], &pad(request, 64))?;
    let deadline = Instant::now() + Duration::from_millis(REPLY_MS);
    while Instant::now() < deadline {
        for path in paths {
            if let Some(result) = parse(&io.read(path, READ_SLICE_MS)?) {
                return Ok(result);
            }
        }
    }
    Err("headset is not answering".into())
}

pub(super) fn read_battery_with(io: &mut impl Io, d: &LogicalDevice) -> Res<Reading> {
    let paths: Vec<&CStr> = [0xff90, 0xffa0].iter().filter_map(|page| channel_of(d, *page)).map(|c| c.path.as_c_str()).collect();
    if paths.is_empty() {
        return Err("no command channel".into());
    }
    for path in &paths {
        io.acquire(path)?;
    }
    let Some((slot, name)) = ask(io, &paths, &[0x70, 0x02], parse_slots)? else {
        return Err("headset is off".into());
    };
    let reading = ask(io, &paths, &[0x50, battery_command(slot)], |f| parse_battery(f, slot))?;
    Ok(Reading { model: Some(Model::new(name)), ..reading })
}

impl Driver for HyperxInstantPair {
    fn id(&self) -> &'static str {
        "hyperx-instant-pair"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == HP && (d.product_id == 0x01bf || d.product_id == 0x01c5) && channel_of(d, 0xff90).is_some()
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_battery_with(hid, d)
    }
}
