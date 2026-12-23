//! The Xenta/Beken 2.4G receivers (1d57:fa60, fa61, fa55, fa65), the IO Nova SE on its cable
//! (1d57:2015) and the Attack Shark G3 Pro on its cable (1d57:212c, PR #582), used by Attack Shark,
//! Delux, Inphic, IO and other mice (issues #20, #73, #88, #175, #260, #284). Ported from
//! src/main/hid/drivers/beken.js (upgrade-electron f58f3db).
//!
//! The battery isn't asked for: the receiver broadcasts it about every 2 seconds (4 s on the
//! G3 Pro) on its own interface:
//!
//! ```text
//! 03 <model> <event 40 or 41> <state> <level>    state 01 on battery, 02 on power (fully charged
//!                                                on fa65 / 212c), 03 charging; level 0-100
//! 03 <model> 01 00 00                            sent while the link blinks: not a reading
//! ```
//!
//! The model byte differs per mouse (E5 V3 Pro, 55 X11, 4E X3 Max, 24 V6, 47 IO Nova SE, 0E G3
//! Pro, 10 X6 / R1 ...); unknown ones are read too. The V6 and the Delux M900 Pro send event 41. The X6 / R1 (model 10)
//! counts its level in tens (03 10 40 01 09 is 90 %), and the ARDOR GAMING Fury V2 (model 00) sends
//! a quarter tier in the state byte instead (13, 33, 73, F3 or with 7 low: 25, 50, 75, 100 %).
//! Right after the link comes up a mouse may send one wrong 03 .. 40 01 64, so a lone 100 % frame
//! is not taken, except from the G3 Pro, which was seen sending real ones and sends only every 4 s
//! on battery. From Attack Shark Battery KDE (gitlab.com/gabriel17166/Attack-Shark-Battery-KDE,
//! sharktray/mouse.py) and the model table and frames gathered by TaskbarVitals and
//! Wireless-Device-Battery-Monitor (attackshark.rs, from captures on several of these mice).
//!
//! When the vendor's own app holds the collection without sharing write access, hidapi gets a
//! handle that can't read ("could not read data from device", issue #284); the frames are then
//! read through a read-only open of the collection (win::listen; the JS ran listen-input.ps1).
//! Nothing is ever sent to these receivers.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::Driver;
use crate::win::listen;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x1d57;
const RECEIVER: u16 = 0xfa60;
/// The X6 / X3 / R1 on its cable (issue #304; Attack Shark's own web driver lists it as the cable).
const RECEIVER_R1: u16 = 0xfa61;
const RECEIVER_8K: u16 = 0xfa65;
const PRODUCTS: [u16; 6] = [RECEIVER, RECEIVER_R1, 0xfa55, RECEIVER_8K, 0x2015, 0x212c];
/// Attack Shark mice on their cable, from the maker's web driver (inputdrv.com product table) and Windows
/// program: the same frame. 2125 and 2126 were read on hardware by other projects, the rest are not
/// confirmed. (upgrade-electron 5bc36cd)
pub const CABLES: [u16; 32] = [
    0x2126, 0x2125, 0x22d7, 0x2158, 0x2414, 0x2120, 0x22d9, 0x2124, 0x22d6, 0x2111, 0x201c, 0x2155, 0x2298, 0x2224, 0x22d8, 0x22da,
    0x2416, 0x22dd, 0x22a9, 0x22a6, 0x211d, 0x211f, 0x2121, 0x215a, 0x2299, 0x2297, 0x2122, 0x22db, 0x222c, 0x2412, 0x2055, 0x201b,
];
/// The ids whose models in [`TENS_MODELS`] count in tens.
const TENS_PRODUCTS: [u16; 4] = [RECEIVER, RECEIVER_R1, 0x2055, 0x201b];
/// A frame every ~2 s, 4 s on the G3 Pro; two equal ones confirm a reading.
const LISTEN_MS: u64 = 5000;
/// Frames that waited in the queue since a listen longer ago than this may be from before the
/// receiver fell silent (the mouse was on its cable meanwhile), so they are not taken.
const QUEUED_MAX_AGE: Duration = Duration::from_secs(2 * 60);
const READ_SLICE_MS: i32 = 100;
const G3_PRO_MODEL: u8 = 0x0e;
/// R1, X3 and X6 send tenths (shark-deck, from the maker's software; upgrade-electron ba2d6f5).
const TENS_MODELS: [u8; 3] = [0x10, 0x4d, 0x85];
const X3_MAX_MODEL: u8 = 0x4e;
const FURY_MODEL: u8 = 0x00;
const FURY_TIERS: [u8; 8] = [0x13, 0x33, 0x73, 0xf3, 0x17, 0x37, 0x77, 0xf7];
/// The receiver's status collection, which the broadcasts come on.
const STATUS_PAGE: u16 = 0x0a;

/// When each collection was last listened to.
static LISTENED_AT: LazyLock<Mutex<HashMap<CString, Instant>>> = LazyLock::new(Default::default);

pub struct Beken;

/// The broadcast comes on the receiver's own interface, not on its mouse (page 0x01), keyboard or
/// media keys (0x0c). A collection without a usage page counts as the receiver's.
fn is_vendor_channel(c: &Channel) -> bool {
    c.usage_page != 0x01 && c.usage_page != 0x0c
}

/// One broadcast frame to a reading, or `None` if it isn't one. `product_id` matters for the
/// R1's tens (fa60, fa61 and two cables) and the 8K receiver's "on power" state (fa65); the JS defaulted it to
/// fa60.
pub fn parse_frame(f: &[u8], product_id: u16) -> Option<Reading> {
    if f.len() < 5 || f[0] != 0x03 {
        return None;
    }
    if f[1] == FURY_MODEL && f[2] == 0x40 && FURY_TIERS.contains(&f[3]) {
        let capacity = match f[3] >> 4 {
            0x1 => 25,
            0x3 => 50,
            0x7 => 75,
            _ => 100,
        };
        return Some(Reading::new(capacity, false));
    }
    if (f[2] != 0x40 && f[2] != 0x41) || f[4] > 100 {
        return None;
    }
    let mut level = f[4];
    if TENS_PRODUCTS.contains(&product_id) && TENS_MODELS.contains(&f[1]) && level <= 10 {
        level *= 10;
    }
    if product_id == RECEIVER_8K && f[3] == 0x02 {
        return Some(Reading::new(100, false));
    }
    if level < 1 {
        return None;
    }
    // On the X3 Max 02 is its cable (HaloBattery #228); other models use that value for something else.
    Some(Reading::new(level, f[3] == 0x03 || (f[1] == X3_MAX_MODEL && f[3] == 0x02)))
}

/// The reading from one listen's frames: the first one confirmed by an equal frame right after
/// it, else the last one, unless that is the lone 100 % a mouse may send as its link comes up
/// (`lone_full`: that one is real too).
pub fn pick(frames: &[Reading], lone_full: bool) -> Option<Reading> {
    if let Some(pair) = frames.windows(2).find(|p| p[1].capacity == p[0].capacity && p[1].charging == p[0].charging) {
        return Some(pair[1]);
    }
    let last = *frames.last()?;
    if !lone_full && frames.len() == 1 && last.capacity == 100 && last.charging != Some(true) {
        return None;
    }
    Some(last)
}

/// The collections to listen on: the status one (page 0x000A). Page 0x000B beside it only has
/// feature reports, so the others are listened to only when there is no status collection.
fn channels_of(d: &LogicalDevice) -> Vec<&Channel> {
    let status: Vec<&Channel> = d.channels.iter().filter(|c| c.usage_page == STATUS_PAGE).collect();
    if status.is_empty() {
        d.channels.iter().filter(|c| is_vendor_channel(c)).collect()
    } else {
        status
    }
}

/// Notes a listen on `path` at `now`; whether what waited in its queue is recent enough to take.
fn queue_is_fresh(listened: &mut HashMap<CString, Instant>, path: &CStr, now: Instant) -> bool {
    listened.insert(path.to_owned(), now).is_none_or(|before| now.duration_since(before) <= QUEUED_MAX_AGE)
}

/// One more frame of a listen: the reading, once it is sure enough to stop there. The G3 Pro's first
/// frame is (it sends one every 4 s); the other mice's needs a second one.
fn heard(frames: &mut Vec<Reading>, raw: &[u8], product_id: u16) -> Option<Reading> {
    let reading = parse_frame(raw, product_id)?;
    if raw[1] == G3_PRO_MODEL {
        return Some(reading);
    }
    frames.push(reading);
    if frames.len() > 1 { pick(frames, false) } else { None }
}

/// Listen on one collection: frames that came in since the last poll mean the mouse is up (the
/// latest is taken), else listen up to LISTEN_MS and stop as soon as the reading is sure.
fn listen(hid: &mut Hid, channel: &Channel, product_id: u16) -> Res<Option<Reading>> {
    let path = channel.path.as_c_str();
    hid.acquire(path)?;
    let queued: Vec<Reading> = hid.read_queued(path)?.iter().filter_map(|f| parse_frame(f, product_id)).collect();
    let fresh = queue_is_fresh(&mut LISTENED_AT.lock().unwrap_or_else(PoisonError::into_inner), path, Instant::now());
    if let (Some(last), true) = (queued.last(), fresh) {
        return Ok(Some(*last)); // frames from between polls: the mouse is up
    }
    let mut frames = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(LISTEN_MS);
    while Instant::now() < deadline {
        let raw = hid.read(path, READ_SLICE_MS)?;
        if let Some(reading) = heard(&mut frames, &raw, product_id) {
            return Ok(Some(reading));
        }
    }
    Ok(pick(&frames, false))
}

/// The same listen through a read-only open (for LISTEN_MS, all of it), for a collection hidapi
/// can't read. Whatever stops it early leaves the frames that came before.
fn listen_read_only(channel: &Channel, product_id: u16) -> Option<Reading> {
    pick_raw(&listen::read_only(channel.path.as_c_str(), LISTEN_MS).unwrap_or_default(), product_id)
}

/// `pick` on the frames of a whole listen; a lone 100 % from the G3 Pro is real.
fn pick_raw(frames: &[Vec<u8>], product_id: u16) -> Option<Reading> {
    let heard: Vec<(u8, Reading)> = frames.iter().filter_map(|f| Some((*f.get(1)?, parse_frame(f, product_id)?))).collect();
    let readings: Vec<Reading> = heard.iter().map(|(_, r)| *r).collect();
    pick(&readings, heard.iter().any(|(model, _)| *model == G3_PRO_MODEL))
}

/// `/could not read/i`: the open handle can't read.
fn dead_handle(message: &str) -> bool {
    message.to_ascii_lowercase().contains("could not read")
}

/// `/could not read|cannot open/i`: hidapi couldn't open or read the collection.
fn unreadable(message: &str) -> bool {
    dead_handle(message) || message.to_ascii_lowercase().contains("cannot open")
}

impl Driver for Beken {
    fn id(&self) -> &'static str {
        "beken"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && (PRODUCTS.contains(&d.product_id) || CABLES.contains(&d.product_id)) && d.channels.iter().any(is_vendor_channel)
    }

    /// hid-client.js SLOW_DRIVERS: it listens up to 5 s per collection.
    fn slow(&self) -> bool {
        true
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        let mut last_error: Option<String> = None;
        for channel in channels_of(d) {
            let mut said = listen(hid, channel, d.product_id);
            // Plugged back into the same USB port, the handle from before is dead; the failed read
            // closed it, so once more with a new one.
            if said.as_ref().is_err_and(|e| dead_handle(e)) {
                said = listen(hid, channel, d.product_id);
            }
            match said {
                Ok(Some(reading)) => return Ok(reading),
                Ok(None) => {}
                Err(e) => {
                    let fall_back = unreadable(&e);
                    last_error = Some(e);
                    if fall_back {
                        if let Some(reading) = listen_read_only(channel, d.product_id) {
                            return Ok(reading);
                        }
                    }
                }
            }
        }
        if let Some(e) = last_error {
            if !(e.to_ascii_lowercase().contains("timeout") || unreadable(&e)) {
                return Err(e);
            }
        }
        Err("mouse is not answering".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;

    fn r(capacity: u8, charging: bool) -> Reading {
        Reading::new(capacity, charging)
    }

    fn driver_of(d: &LogicalDevice) -> Option<&'static str> {
        crate::drivers::detect(d).map(|x| x.id())
    }

    // test/protocols.test.js 'the Beken/Xenta receiver broadcast is read, and the link-blink frame
    // is not a reading'
    #[test]
    fn broadcast_is_read_and_the_link_blink_frame_is_not() {
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x40, 0x01, 77], RECEIVER), Some(r(77, false)));
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x40, 0x03, 40], RECEIVER), Some(r(40, true)));
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x01, 0x00, 0x00], RECEIVER), None);
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x40, 0x01, 0xc8], RECEIVER), None);
        // An Attack Shark X11 receiver (issue #175) sends 55 where others send e5, same layout.
        assert_eq!(parse_frame(&[0x03, 0x55, 0x40, 0x01, 100], RECEIVER), Some(r(100, false)));
        assert_eq!(parse_frame(&[0x03, 0x55, 0x01, 0x00, 0x00], RECEIVER), None);
        // The model byte isn't checked: it differs per mouse (issues #260, #284).
        assert_eq!(parse_frame(&[0x03, 0x44, 0x40, 0x01, 50], RECEIVER), Some(r(50, false)));
        let d = test_device(0x1d57, 0xfa60, "", &[(1, 2), (0x0a, 0), (0x0b, 0)]);
        assert_eq!(driver_of(&d), Some("beken"));
    }

    // test/protocols.test.js 'Beken receivers also send 03 55 40 and fa55 is listened to'
    #[test]
    fn fa55_is_listened_to() {
        assert_eq!(parse_frame(&[0x03, 0x55, 0x40, 0x01, 0x64], RECEIVER), Some(r(100, false)));
        assert_eq!(parse_frame(&[0x03, 0x56, 0x40, 0x01, 0x64], RECEIVER), Some(r(100, false)));
        assert_eq!(driver_of(&test_device(0x1d57, 0xfa55, "", &[(1, 2), (0x0a, 1)])), Some("beken"));
    }

    // test/scan-1129.test.js 'Xenta receivers: any model byte, event 41, tens, Fury tiers, the lone
    // 100 % (#284 #260)' and 'every new device goes to the driver meant for it'
    #[test]
    fn xenta_models_events_tens_fury_and_the_lone_100() {
        assert_eq!(parse_frame(&[0x03, 0x47, 0x40, 0x01, 0x40], RECEIVER), Some(r(64, false))); // IO Nova SE
        assert_eq!(parse_frame(&[0x03, 0x24, 0x41, 0x03, 0x32], RECEIVER), Some(r(50, true))); // V6
        assert_eq!(parse_frame(&[0x03, 0x10, 0x40, 0x01, 0x09], RECEIVER), Some(r(90, false))); // X6 / R1
        assert_eq!(parse_frame(&[0x03, 0x00, 0x40, 0x33, 0x0a], RECEIVER), Some(r(50, false))); // Fury V2
        assert_eq!(parse_frame(&[0x03, 0x30, 0x40, 0x02, 0x50], RECEIVER_8K), Some(r(100, false)));
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x01, 0x00, 0x00], RECEIVER), None);
        assert_eq!(pick(&[r(100, false)], false), None);
        assert_eq!(pick(&[r(100, false), r(77, false), r(77, false)], false), Some(r(77, false)));
        assert_eq!(driver_of(&test_device(0x1d57, 0xfa60, "", &[(0x01, 2), (0x0a, 0)])), Some("beken"));
    }

    // test/scan-1130.test.js 'Xenta R1 receiver 1d57:fa61 is read, with the R1 level in tens (#304)'
    #[test]
    fn r1_receiver_counts_in_tens() {
        assert_eq!(driver_of(&test_device(0x1d57, 0xfa61, "", &[(0x0a, 0)])), Some("beken"));
        assert_eq!(parse_frame(&[0x03, 0x10, 0x40, 0x03, 0x0a], RECEIVER_R1), Some(r(100, true)));
        assert_eq!(parse_frame(&[0x03, 0x10, 0x40, 0x01, 0x06], RECEIVER_R1), Some(r(60, false)));
    }

    #[test]
    fn frame_edges() {
        // short, empty, other report ids
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x40, 0x01], RECEIVER), None);
        assert_eq!(parse_frame(&[], RECEIVER), None);
        assert_eq!(parse_frame(&[0x00, 0x03, 0xe5, 0x40, 0x01, 77], RECEIVER), None);
        // longer frames are fine
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x40, 0x01, 77, 0, 0, 0], RECEIVER), Some(r(77, false)));
        // level 0 is no reading; 0x02 (on power) is not charging except as fa65's full
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x40, 0x01, 0], RECEIVER), None);
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x40, 0x02, 80], RECEIVER), Some(r(80, false)));
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x40, 0x02, 0], RECEIVER_8K), Some(r(100, false)));
        // fa65's full is checked after the level's range
        assert_eq!(parse_frame(&[0x03, 0xe5, 0x40, 0x02, 0xc8], RECEIVER_8K), None);
        // tens only for model 10 on fa60 / fa61, and only up to 10
        assert_eq!(parse_frame(&[0x03, 0x10, 0x40, 0x01, 0x09], 0xfa55), Some(r(9, false)));
        assert_eq!(parse_frame(&[0x03, 0x10, 0x40, 0x01, 11], RECEIVER), Some(r(11, false)));
        assert_eq!(parse_frame(&[0x03, 0x10, 0x40, 0x01, 0], RECEIVER), None);
        // every Fury tier; other models with a tier-like state byte read their level byte
        for (state, capacity) in [(0x13, 25), (0x17, 25), (0x33, 50), (0x37, 50), (0x73, 75), (0x77, 75), (0xf3, 100), (0xf7, 100)] {
            assert_eq!(parse_frame(&[0x03, 0x00, 0x40, state, 0xff], RECEIVER), Some(r(capacity, false)), "{state:x}");
        }
        assert_eq!(parse_frame(&[0x03, 0x00, 0x41, 0x33, 0x0a], RECEIVER), Some(r(10, false)), "tiers come with event 40 only");
        assert_eq!(parse_frame(&[0x03, 0x01, 0x40, 0x33, 0x0a], RECEIVER), Some(r(10, false)));
    }

    #[test]
    fn picking_a_reading() {
        assert_eq!(pick(&[], false), None);
        assert_eq!(pick(&[r(77, false)], false), Some(r(77, false)));
        assert_eq!(pick(&[r(100, true)], false), Some(r(100, true)), "charging at 100 is no glitch");
        // two that differ: the later one
        assert_eq!(pick(&[r(100, false), r(77, false)], false), Some(r(77, false)));
        assert_eq!(pick(&[r(77, false), r(100, false)], false), Some(r(100, false)));
        // the first confirmed pair wins over a later one
        assert_eq!(pick(&[r(60, false), r(60, false), r(61, false), r(61, false)], false), Some(r(60, false)));
        // charging counts for "equal"
        assert_eq!(pick(&[r(60, true), r(60, false), r(59, false)], false), Some(r(59, false)));
    }

    #[test]
    fn claims_receivers_with_their_own_interface() {
        for pid in [0xfa60, 0xfa61, 0xfa55, 0xfa65, 0x2015, 0x212c] {
            assert!(Beken.matches(&test_device(0x1d57, pid, "", &[(0x01, 2), (0xff00, 1)])), "{pid:x}");
        }
        // mouse, keyboard and media-key collections only: nothing to listen to
        assert!(!Beken.matches(&test_device(0x1d57, 0xfa60, "", &[(0x01, 2), (0x01, 6), (0x0c, 1)])));
        // a collection without a usage page counts
        assert!(Beken.matches(&test_device(0x1d57, 0xfa60, "", &[(0x01, 2), (0, 0)])));
        assert!(!Beken.matches(&test_device(0x1d57, 0xfa62, "", &[(0x0a, 0)])));
        assert!(!Beken.matches(&test_device(0x1d58, 0xfa60, "", &[(0x0a, 0)])));
        assert!(Beken.slow());
    }

    #[test]
    fn only_the_status_collection_is_listened_to_when_there_is_one() {
        let order = |d: &LogicalDevice| channels_of(d).iter().map(|c| c.path_str()).collect::<Vec<_>>();
        let d = test_device(0x1d57, 0xfa60, "", &[(0x01, 2), (0xff00, 1), (0x0b, 0), (0x0a, 0), (0x0c, 1), (0x0a, 1)]);
        assert_eq!(order(&d), ["p3", "p5"]);
        let d = test_device(0x1d57, 0xfa60, "", &[(0x01, 2), (0xff00, 1), (0x0b, 0), (0x0c, 1)]);
        assert_eq!(order(&d), ["p1", "p2"]);
    }

    // test/protocols.test.js 'Attack Shark G3 Pro: receiver 1d57:fa60 model 0x0e (4 s interval) and
    // cable 1d57:212c'
    #[test]
    fn attack_shark_g3_pro_on_its_receiver_and_its_cable() {
        const CABLE: u16 = 0x212c;
        assert_eq!(driver_of(&test_device(0x1d57, CABLE, "", &[(1, 2), (0x0a, 0), (0x0b, 0)])), Some("beken"));
        assert_eq!(parse_frame(&[0x03, 0x0e, 0x40, 0x01, 0x40], RECEIVER), Some(r(64, false)));
        assert_eq!(parse_frame(&[0x03, 0x0e, 0x40, 0x03, 0x60], CABLE), Some(r(96, true)));
        assert_eq!(parse_frame(&[0x03, 0x0e, 0x40, 0x03, 0x64], CABLE), Some(r(100, true)));
        assert_eq!(parse_frame(&[0x03, 0x0e, 0x40, 0x02, 0x64], CABLE), Some(r(100, false)));
        assert_eq!(parse_frame(&[0x03, 0x0e, 0x01, 0x00, 0x00], RECEIVER), None);
        assert_eq!(pick(&[r(100, false)], true), Some(r(100, false)));

        // its first frame is the reading, a lone 100 % too
        let mut frames = Vec::new();
        assert_eq!(heard(&mut frames, &[], RECEIVER), None);
        assert_eq!(heard(&mut frames, &[0x03, 0x0e, 0x40, 0x01, 0x64], RECEIVER), Some(r(100, false)));
        // another mouse's waits for a second one, and its lone 100 % is dropped
        assert_eq!(heard(&mut frames, &[0x03, 0x55, 0x40, 0x01, 0x64], RECEIVER), None);
        assert_eq!(pick(&frames, false), None);
        assert_eq!(heard(&mut frames, &[0x03, 0x55, 0x40, 0x01, 0x4d], RECEIVER), Some(r(77, false)));
        // the same through the read-only listen
        assert_eq!(pick_raw(&[vec![0x03, 0x0e, 0x40, 0x01, 0x64]], RECEIVER), Some(r(100, false)));
        assert_eq!(pick_raw(&[vec![0x03, 0x55, 0x40, 0x01, 0x64]], RECEIVER), None);
        assert_eq!(pick_raw(&[vec![], vec![0x03]], RECEIVER), None);
    }

    #[test]
    fn frames_queued_over_a_long_gap_are_not_taken() {
        let mut listened = HashMap::new();
        let (rx, other) = (c"rx", c"other");
        let start = Instant::now();
        assert!(queue_is_fresh(&mut listened, rx, start));
        assert!(queue_is_fresh(&mut listened, rx, start + Duration::from_secs(120)));
        assert!(!queue_is_fresh(&mut listened, rx, start + Duration::from_secs(300)));
        assert!(queue_is_fresh(&mut listened, rx, start + Duration::from_secs(310)), "from the last listen on");
        assert!(queue_is_fresh(&mut listened, other, start + Duration::from_secs(900)));
    }

    #[test]
    fn hidapi_failures_that_fall_back_to_a_read_only_listen() {
        assert!(unreadable("could not read data from device"));
        assert!(unreadable(r"cannot open device with path \\?\hid#vid_1d57"));
        assert!(unreadable("Could Not Read"));
        assert!(!unreadable("timeout waiting for battery response"));
        assert!(!unreadable("Cannot write to hid device"));
        // only a handle that was open and can't read any more is worth a second try
        assert!(dead_handle("could not read data from device"));
        assert!(!dead_handle(r"cannot open device with path \\?\hid#vid_1d57"));
    }
}
