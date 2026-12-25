//! Hears every collection a device's frame can arrive on: the port of src/main/hid/drivers/listen.js. A
//! receiver can list the same page and usage twice, and the mouse then sends on either one, so listening only
//! on the first can stay silent for good (Rapoo's 185a in HaloBattery; the VT9 PRO 4K's receiver in issue #466,
//! where a scan, which hears every channel, had the frame). (upgrade-electron ea694f7)

use std::ffi::CStr;

use super::tabled::HidPort;
use crate::{Reading, Res};

/// The calls listening makes on the HID session.
pub trait Ears {
    fn acquire(&mut self, path: &CStr) -> Res<()>;
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>>;
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>>;
}

impl<P: HidPort + ?Sized> Ears for P {
    fn acquire(&mut self, path: &CStr) -> Res<()> {
        HidPort::acquire(self, path)
    }
    fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
        HidPort::read_queued(self, path)
    }
    fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        HidPort::read(self, path, timeout_ms)
    }
}

/// Opens the collections: the first one has to open, the others are extra. Those that did are heard.
pub fn open<'a, E: Ears + ?Sized>(ears: &mut E, paths: impl IntoIterator<Item = &'a CStr>) -> Res<Vec<&'a CStr>> {
    let mut heard: Vec<&CStr> = Vec::new();
    for path in paths {
        if heard.contains(&path) {
            continue;
        }
        match ears.acquire(path) {
            Ok(()) => heard.push(path),
            Err(e) if heard.is_empty() => return Err(e),
            Err(_) => {} // the first one is enough
        }
    }
    Ok(heard)
}

/// Runs `ask` on each collection until one gives a reading. One that fails is left out from then on; when none
/// is left, its error is returned.
fn each(heard: &mut Vec<&CStr>, mut ask: impl FnMut(&CStr) -> Res<Option<Reading>>) -> Res<Option<Reading>> {
    let mut i = 0;
    while i < heard.len() {
        match ask(heard[i]) {
            Ok(Some(reading)) => return Ok(Some(reading)),
            Ok(None) => i += 1,
            Err(e) if heard.len() == 1 => return Err(e),
            Err(_) => {
                heard.remove(i);
            }
        }
    }
    Ok(None)
}

/// The newest reading among the frames waiting since the last poll. All are emptied, and the first collection
/// with a reading counts: [`next`] stops at the first one, so the other's copy can be a poll old.
/// (upgrade-electron 4931753)
pub fn queued<E: Ears + ?Sized>(ears: &mut E, heard: &mut Vec<&CStr>, parse: impl Fn(&[u8]) -> Option<Reading>) -> Res<Option<Reading>> {
    let mut latest = None;
    each(heard, |path| {
        let own = ears.read_queued(path)?.iter().rev().find_map(|f| parse(f));
        latest = latest.or(own);
        Ok(None)
    })?;
    Ok(latest)
}

/// One round over all of them, `slice_ms` in total, until one gives a reading.
pub fn next<E: Ears + ?Sized>(ears: &mut E, heard: &mut Vec<&CStr>, parse: impl Fn(&[u8]) -> Option<Reading>, slice_ms: i32) -> Res<Option<Reading>> {
    let wait = (slice_ms / i32::try_from(heard.len().max(1)).unwrap_or(1)).max(10);
    each(heard, |path| Ok(parse(&ears.read(path, wait)?)))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// Each collection's reads in order (`Err`: from then on every read of it fails).
    #[derive(Default)]
    struct Fake {
        frames: HashMap<&'static CStr, Vec<Vec<u8>>>,
        no_open: Vec<&'static CStr>,
        broken: Vec<&'static CStr>,
        waits: Vec<i32>,
    }

    impl Ears for Fake {
        fn acquire(&mut self, path: &CStr) -> Res<()> {
            if self.no_open.contains(&path) { Err("cannot open".into()) } else { Ok(()) }
        }
        fn read_queued(&mut self, path: &CStr) -> Res<Vec<Vec<u8>>> {
            if self.broken.contains(&path) {
                return Err("could not read".into());
            }
            Ok(self.frames.get_mut(path).map(std::mem::take).unwrap_or_default())
        }
        fn read(&mut self, path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
            self.waits.push(timeout_ms);
            if self.broken.contains(&path) {
                return Err("could not read".into());
            }
            Ok(self.frames.get_mut(path).filter(|f| !f.is_empty()).map(|f| f.remove(0)).unwrap_or_default())
        }
    }

    fn level(f: &[u8]) -> Option<Reading> {
        f.first().map(|&l| Reading::level(l))
    }

    #[test]
    fn the_first_collection_has_to_open_and_each_is_heard_once() {
        let mut ears = Fake { no_open: vec![c"b"], ..Fake::default() };
        assert_eq!(open(&mut ears, [c"a", c"b", c"a", c"c"]), Ok(vec![c"a", c"c"]));
        assert_eq!(open(&mut ears, [c"b", c"a"]), Err("cannot open".into()));
    }

    #[test]
    fn a_collection_that_fails_is_left_out_while_another_is_left() {
        let mut ears = Fake { broken: vec![c"a"], frames: HashMap::from([(c"b", vec![vec![], vec![70], vec![69]])]), ..Fake::default() };
        let mut heard = vec![c"a", c"b"];
        assert_eq!(next(&mut ears, &mut heard, level, 100), Ok(None));
        assert_eq!(heard, [c"b"], "not asked again");
        assert_eq!(next(&mut ears, &mut heard, level, 100), Ok(Some(Reading::level(70))));
        assert_eq!(ears.waits, [50, 50, 100], "a round takes the slice, however many there are");
        assert_eq!(queued(&mut ears, &mut heard, level), Ok(Some(Reading::level(69))));
        ears.broken = vec![c"a", c"b"];
        assert_eq!(next(&mut ears, &mut vec![c"a", c"b"], level, 100), Err("could not read".into()));
        assert_eq!(queued(&mut ears, &mut vec![c"a", c"b"], level), Err("could not read".into()));
    }

    #[test]
    fn the_newest_waiting_frame_wins_on_any_of_them() {
        let mut ears = Fake { frames: HashMap::from([(c"a", vec![vec![50], vec![49], vec![]])]), ..Fake::default() };
        assert_eq!(queued(&mut ears, &mut vec![c"a", c"b"], level), Ok(Some(Reading::level(49))));
        assert_eq!(queued(&mut ears, &mut vec![c"a", c"b"], level), Ok(None));
    }

    // test/review-1225.test.js 'two identical collections: the level just sent beats the other one's older copy'
    #[test]
    fn the_level_just_sent_beats_the_other_ones_older_copy() {
        let mut ears = Fake { frames: HashMap::from([(c"a", vec![vec![55]]), (c"b", vec![vec![60]])]), ..Fake::default() };
        assert_eq!(queued(&mut ears, &mut vec![c"a", c"b"], level), Ok(Some(Reading::level(55))));
        assert_eq!(queued(&mut ears, &mut vec![c"a", c"b"], level), Ok(None), "both were emptied");
    }
}
