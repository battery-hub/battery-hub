//! test/states-1223.test.js: the check of 2026-12-23 (upgrade-electron 6a35aab), what each device answers
//! while asleep, off, charging or to somebody else's question (it started with issue #601: a sleeping
//! HyperX Cloud III shown at 0 %). The bytes come from owners' scans and the projects named in the table.

use std::collections::VecDeque;
use std::ffi::{CStr, CString};

use super::table::helpers::{pad, OFFLINE};
use super::table::{self, Entry, Part, Partial, Step};
use super::tabled::{self, HidPort};
use crate::cable::family_of;
use crate::device::{test_device, Channel};
use crate::{Reading, Res};

/// The FakeDevice of the JS test: what each write is answered with.
struct Fake<F: Fn(&[u8]) -> Vec<Vec<u8>>> {
    answer: F,
    queue: VecDeque<Vec<u8>>,
}

impl<F: Fn(&[u8]) -> Vec<Vec<u8>>> HidPort for Fake<F> {
    fn acquire(&mut self, _path: &CStr) -> Res<()> {
        Ok(())
    }
    fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(self.queue.pop_front().unwrap_or_else(|| {
            std::thread::sleep(std::time::Duration::from_millis(timeout_ms.max(0) as u64));
            Vec::new()
        }))
    }
    fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
        Ok(self.queue.drain(..).collect())
    }
    fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
        self.queue.extend((self.answer)(bytes));
        Ok(bytes.len())
    }
    fn get_feature_report(&mut self, _path: &CStr, report_id: u8, _length: usize) -> Res<Vec<u8>> {
        Ok(vec![report_id])
    }
    fn send_feature_report(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<()> {
        Ok(())
    }
}

fn fake<F: Fn(&[u8]) -> Vec<Vec<u8>>>(answer: F) -> Fake<F> {
    Fake { answer, queue: VecDeque::new() }
}

fn channel(usage_page: u16, usage: u16, interface: i32) -> Channel {
    Channel { path: CString::new("states").unwrap(), usage_page, usage, interface }
}

fn read(vendor_id: u16, product_id: u16, channel: Channel, answer: impl Fn(&[u8]) -> Vec<Vec<u8>>) -> Res<Reading> {
    let mut d = test_device(vendor_id, product_id, "", &[]);
    d.channels = vec![channel];
    tabled::read_battery(&mut fake(answer), &d)
}

fn entry(vendor_id: u16, product_id: u16) -> &'static Entry {
    table::find(&test_device(vendor_id, product_id, "", &[])).unwrap_or_else(|| panic!("no entry for {vendor_id:04x}:{product_id:04x}"))
}

/// Step `i` of a device's entry reading `bytes`, padded to 64.
fn step(vendor_id: u16, product_id: u16, i: usize, bytes: &[u8]) -> Option<Part> {
    (entry(vendor_id, product_id).steps[i].parse)(&pad(bytes, 64), product_id, &Partial::default())
}

fn level(c: u8) -> Option<Part> {
    Some(Part::level(c))
}

fn both(c: u8, charging: bool) -> Option<Part> {
    Some(Part::new(c, charging))
}

fn charging(on: bool) -> Option<Part> {
    Some(Part::charging(on))
}

const OFF: Option<Part> = Some(OFFLINE);

#[test]
fn hyperx_cloud_iii_the_zeros_of_a_sleeping_headset_are_no_reading_and_charging_is_asked() {
    for pid in [0x05b7, 0x0c9d, 0x0fcc, 0x0995, 0x0795, 0x069f] {
        assert_eq!(step(0x03f0, pid, 0, &[0x66, 0x89, 0, 0, 0]), None);
        assert_eq!(step(0x03f0, pid, 0, &[0x66, 0x89, 0x0f, 0xcf, 0x5a]), level(90));
        assert_eq!(step(0x03f0, pid, 0, &[0x66, 0x89, 0x0e, 0xd7, 0x30]), level(48));
        assert_eq!(step(0x03f0, pid, 1, &[0x66, 0x8a, 1]), charging(true));
        assert_eq!(step(0x03f0, pid, 1, &[0x66, 0x8a, 2]), charging(false));
        assert_eq!(step(0x03f0, pid, 1, &[0x66, 0x8a, 0]), None, "the same bytes as our own question");
    }
    let zeros = vec![0x66, 0x89, 0, 0, 0];
    let real = vec![0x66, 0x89, 0x0f, 0xcf, 0x5a];
    let ask = |level: Vec<Vec<u8>>, charge: Vec<Vec<u8>>| {
        read(0x03f0, 0x0c9d, channel(0xff13, 1, 0), move |q| if q[1] == 0x89 { level.clone() } else { charge.clone() }).map(|r| (r.capacity, r.charging))
    };
    assert_eq!(ask(vec![zeros.clone()], vec![]), Err("headset is not answering".to_string()));
    // zeros first, then the real answer; the charging question stays unanswered
    assert_eq!(ask(vec![zeros, real.clone()], vec![]), Ok((90, None)));
    assert_eq!(ask(vec![real], vec![vec![0x66, 0x8a, 1]]), Ok((90, Some(true))));
}

#[test]
fn other_hyperx_headsets_zeros_are_no_reading_and_charging_is_asked() {
    for pid in [0x0696, 0x018b, 0x0d93] {
        assert_eq!(step(0x03f0, pid, 0, &[0x06, 0xff, 0xbb, 0x02, 0, 0, 0, 0]), None);
        assert_eq!(step(0x03f0, pid, 0, &[0x06, 0xff, 0xbb, 0x02, 0, 0, 0, 0xff]), None);
        assert_eq!(step(0x03f0, pid, 0, &[0x06, 0xff, 0xbb, 0x02, 0, 0x0f, 0x12, 0x3e]), level(62));
    }
    assert_eq!(step(0x03f0, 0x06be, 0, &[0x0c, 0x02, 0x03, 0x01, 0x00, 0x06, 0, 0]), None);
    assert_eq!(step(0x03f0, 0x06be, 0, &[0x0c, 0x02, 0x03, 0x01, 0x00, 0x06, 89]), level(89));
    assert_eq!(step(0x03f0, 0x06be, 0, &[0x0c, 0x02, 0x03, 0x01, 0x00, 0x06, 0xff]), OFF);
    assert_eq!(step(0x03f0, 0x06be, 1, &[0x0c, 0x02, 0x03, 0x01, 0x00, 0x48, 1]), charging(true));
    assert_eq!(step(0x0951, 0x16ea, 1, &[0x0b, 0x00, 0xbb, 0x03, 1]), charging(true));
    assert_eq!(step(0x0951, 0x16ea, 1, &[0x0b, 0x00, 0xbb, 0x03, 0]), None);
    for (vid, pid) in [(0x0951, 0x16c4), (0x03f0, 0x0e90)] {
        let flight = |b: &[u8]| (entry(vid, pid).steps[0].parse)(&pad(b, 20), pid, &Partial::default());
        assert_eq!(flight(&[]), None);
        assert_eq!(flight(&[0x0b, 0x00, 0xbb, 0x01, 0x03]), None);
        assert!(flight(&[0, 0, 0, 0x0f, 0x3c]).unwrap().fields().unwrap().capacity.is_some());
    }
    // Cloud Core and Stinger Core: 1 on, 3 off
    assert_eq!(step(0x0951, 0x170b, 0, &[0xff, 0x0c, 0x05, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0x0e]), OFF);
    assert_eq!(step(0x0951, 0x170b, 0, &[0xff, 0x0c, 0x05, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0x0e]), Some(Part::empty()));
    assert!(entry(0x0951, 0x170b).steps[0].optional);
}

#[test]
fn hyperx_mice_the_haste_2_on_its_cable_is_not_off_and_the_dart_has_no_5_percent() {
    let cable = entry(0x03f0, 0x0d97);
    assert_eq!((cable.wired, cable.steps.len()), (true, 1));
    assert_eq!(step(0x03f0, 0x0d97, 0, &[0x51, 0x02, 80, 1]), both(80, true));
    let family = |pid| family_of(0x03f0, pid, "", Some("tabled")).unwrap().key;
    assert_eq!(family(0x0d97), family(0x0f98));
    assert_eq!(step(0x03f0, 0x0f98, 0, &[0x53, 0x01, 0]), OFF);
    assert_eq!(step(0x0951, 0x16e1, 0, &[0x51, 0x00, 0x02, 0xec, 0x05]), None);
    assert_eq!(step(0x0951, 0x16e1, 0, &[0x51, 0x00, 0x00, 0x03, 0x45, 0x00, 0x0f]), both(69, false));
}

#[test]
fn steelseries_arctis_off_and_answers_to_another_question() {
    assert_eq!(step(0x1038, 0x12c2, 0, &[0xaa, 0x03, 0x01, 0x9c]), OFF);
    assert_eq!(step(0x1038, 0x12c2, 0, &[0x55, 0, 0, 0, 0]), OFF);
    assert_eq!(step(0x1038, 0x12c2, 0, &[0xaa, 0x01, 0x01, 0x77, 0x00]), both(35, false));
    assert_eq!(step(0x1038, 0x12c2, 0, &[0x20, 0, 0, 0x77, 0]), None);
    assert_eq!(step(0x1038, 0x12ad, 0, &[0x06, 0x14, 0x03]), Some(Part::empty()));
    assert_eq!(step(0x1038, 0x12ad, 0, &[0x06, 0x14, 0x01]), OFF);
    assert_eq!(step(0x1038, 0x12ad, 1, &[0x06, 0x14, 0x03]), None);
    assert_eq!(step(0x1038, 0x12ad, 1, &[0x06, 0x18, 0x4c]), level(76));
    assert_eq!(step(0x1038, 0x12ad, 1, &[0x06, 0x18, 0x00]), OFF);
    assert_eq!(entry(0x1038, 0x1260).steps.len(), 1);
    assert_eq!(step(0x1038, 0x12b3, 0, &[0x06, 0x14, 0x03]), None);
    assert_eq!(step(0x1038, 0x12b3, 0, &[0x06, 0x12, 0x03, 0x40]), level(64));
    // a dongle that doesn't answer the link question is read as before
    let r = read(0x1038, 0x12ad, channel(0xff43, 0x0202, 5), |q| if q[1] == 0x18 { vec![vec![0x06, 0x18, 0x4c]] } else { vec![] }).unwrap();
    assert_eq!((r.capacity, r.charging), (76, None));
}

#[test]
fn steelseries_nova_repeats_the_last_level_with_the_headset_off_and_pushes_messages_of_its_own() {
    assert_eq!(step(0x1038, 0x22a1, 0, &[0xb0, 0x02, 0x50, 0x03]), OFF);
    assert_eq!(step(0x1038, 0x22a1, 0, &[0xb0, 0x03, 0x50, 0x03]), both(80, false));
    assert_eq!(step(0x1038, 0x22a1, 0, &[0xb9, 0x03]), None);
    assert_eq!(step(0x1038, 0x2232, 0, &[0xb9, 0x03]), None);
    assert_eq!(step(0x1038, 0x2232, 0, &[0xb0, 0x01, 0, 0, 0]), OFF);
    assert_eq!(step(0x1038, 0x2269, 0, &[0xb0, 0x02, 0x00, 0x40, 0x00]), OFF);
    assert_eq!(step(0x1038, 0x2269, 0, &[0xb0, 0x03, 0x00, 0x1b, 0x00]), both(27, false));
    assert_eq!(step(0x1038, 0x220e, 0, &[0xb9, 0x03]), None);
    assert_eq!(step(0x1038, 0x220e, 0, &[0xb0, 0x02, 0x03, 0x03]), OFF);
    assert_eq!(step(0x1038, 0x12e0, 0, &[0x06, 0xb0]), None);
    // Nova Pro Omni: 8 linked, 4 paired but off
    let mut omni = [0x01, 0xb0, 0, 0x02, 0x01, 0, 0x11, 0x64, 0x08, 0x01, 0x02, 0x01, 0x02, 0, 0x08, 0x08, 0x03];
    assert_eq!(step(0x1038, 0x2290, 0, &omni), both(17, false));
    omni[14] = 0x04;
    assert_eq!(step(0x1038, 0x2290, 0, &omni), OFF);
    assert_eq!(step(0x1038, 0x2244, 0, &omni), both(17, false));
}

#[test]
fn steelseries_mice_only_the_answer_to_our_own_question_counts() {
    for other in [&[0xaa, 0x01, 0, 0, 0, 0, 0x02][..], &[0x61, 0, 0x31, 0x31], &[0x69, 0, 0x01], &[0x11, 0]] {
        assert_eq!(step(0x1038, 0x1838, 0, other), None);
        assert_eq!(step(0x1038, 0x183a, 0, other), None);
    }
    assert_eq!(step(0x1038, 0x1838, 0, &[0x40, 0xff, 0x01]), OFF, "40 FF is the mouse being away");
    assert_eq!(step(0x1038, 0x1838, 0, &[0xd2, 0x15]), both(100, false));
    assert_eq!(step(0x1038, 0x1838, 0, &[0xd2, 0x04]), both(15, false));
    assert_eq!(step(0x1038, 0x183a, 0, &[0x92, 0x95]), both(100, true));
    assert_eq!(step(0x1038, 0x1830, 0, &[]), None);
    assert_eq!(step(0x1038, 0x1830, 0, &[0x61, 0x00, 0x31]), None);
    assert_eq!(step(0x1038, 0x1830, 0, &[0x40, 0xff, 0x01]), OFF);
    assert_eq!(step(0x1038, 0x1830, 0, &[0x19, 0, 0]), both(25, false));
    assert_eq!(step(0x1038, 0x1726, 0, &[0x40, 0xff, 0x01]), OFF);
    assert_eq!(step(0x1038, 0x172b, 0, &[0x40, 0xff, 0x01]), None);
}

#[test]
fn corsair_a_charging_answer_meant_for_icue_is_no_level() {
    let last = entry(0x1b1c, 0x2a02).steps.len() - 2; // before the charging question
    assert_eq!(step(0x1b1c, 0x2a02, last, &[0x01, 0x01, 0x02, 0x00, 0x02, 0x00]), None);
    assert_eq!(step(0x1b1c, 0x2a02, last, &[0x01, 0x01, 0x02, 0x00, 0x70, 0x03]), level(88));
    assert_eq!(step(0x1b1c, 0x2b42, 0, &[0x01, 0, 0x01, 0x02, 0, 0x02, 0]), None);
    assert_eq!(step(0x1b1c, 0x2b42, 0, &[0x01, 0, 0x01, 0x02, 0, 0xac, 0x03]), level(94));
    // the SABRE v3 PRO is asked for charging
    assert_eq!(step(0x1b1c, 0x2b43, 1, &[0, 0, 0x01, 0x02, 0, 0x01, 0]), charging(true));
    assert_eq!(step(0x1b1c, 0x2b42, 1, &[0x01, 0, 0x01, 0x02, 0, 0x02, 0]), charging(false));
}

#[test]
fn razer_headsets_charging_is_asked_and_the_cable_belongs_to_the_dongles_card() {
    let charge = |domain: u8, value: u8| [0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0, domain, 0x2a, 0x01, 0x01, value];
    for pid in [0x0577, 0x057a, 0x0576, 0x0579, 0x101e, 0x0565, 0x056c] {
        assert_eq!(step(0x1532, pid, 1, &charge(0x80, 1)), charging(true));
        assert_eq!(step(0x1532, pid, 1, &charge(0x80, 0)), charging(false));
        assert!(entry(0x1532, pid).steps[1].optional);
    }
    assert_eq!(step(0x1532, 0x056e, 1, &charge(0x00, 1)), charging(true));
    for (dongle, cable) in [(0x0577, 0x0576), (0x0565, 0x056e)] {
        let family = |pid| family_of(0x1532, pid, "", Some("tabled")).unwrap();
        assert_eq!(family(dongle).key, family(cable).key);
        assert_eq!(family(cable).cable, Some(true));
    }
    let wired = &entry(0x1532, 0x0576).fallback_steps.as_ref().unwrap()[0];
    assert_eq!(wired.request.build(&Partial::default()).unwrap()[9], 0x00);
    let f = pad(&[0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0, 0x00, 0x21, 0x01, 0x01, 0x23], 64);
    assert_eq!((wired.parse)(&f, 0x0576, &Partial::default()), level(35));
}

#[test]
fn asus_cetra_speednova_shows_the_lower_earbud_and_either_one_charging() {
    assert_eq!(step(0x0b05, 0x1ad3, 0, &[0xcc, 0x12, 0x07, 0, 0, 0, 0x50, 0x0a, 0x64]), level(10));
    assert_eq!(step(0x0b05, 0x1ad3, 0, &[0xcc, 0xff, 0xaa]), OFF);
    for bits in [1, 2, 3] {
        assert_eq!(step(0x0b05, 0x1ad3, 1, &[0xcc, 0x12, 0x08, 0, 0, bits]), charging(true));
    }
    assert_eq!(step(0x0b05, 0x1ad3, 1, &[0xcc, 0x12, 0x08, 0, 0, 0]), charging(false));
    // the Delta II: an unknown charging state keeps the level
    assert_eq!(step(0x0b05, 0x1afa, 1, &[0xcc, 0x12, 0x08, 0, 0, 0xff]), Some(Part::empty()));
    assert_eq!(step(0x0b05, 0x1afa, 1, &[0xcc, 0xff, 0xaa]), Some(Part::empty()));
}

#[test]
fn sonix_keyboards_charging_state_2_is_charging_too() {
    let info = |state: u8| {
        let mut f = pad(&[0x55, 0x10, 0x18], 64);
        (f[25], f[26]) = (50, state);
        f
    };
    for (state, on) in [(1, true), (2, true), (0, false)] {
        assert_eq!(step(0x0c45, 0xfefc, 0, &info(state)), both(50, on));
    }
}

#[test]
fn waizowl_ogm_8k_an_answer_whose_bytes_do_not_add_up_is_still_the_level() {
    let mut f = pad(&[0x41, 0x00, 0x8c, 0x01, 0, 0, 0x1d, 0, 0x01, 0x03, 0x06], 64);
    f[63] = 0x2c;
    assert_eq!(step(0x1915, 0x0728, 0, &f), both(29, false));
    f[3] = 0x03;
    assert_eq!(step(0x1915, 0x0728, 0, &f), both(29, false));
    let own = entry(0x1915, 0x0728).steps[0].request.build(&Partial::default()).unwrap();
    assert_eq!(step(0x1915, 0x0728, 0, &own[1..]), None, "our own question");
}

#[test]
fn astro_a50_gen_5_and_vaxee_our_own_question_and_a_write_notice_are_not_a_level() {
    assert_eq!(step(0x046d, 0x0b1c, 0, &[0x02, 0x0c, 0x03, 0x00, 0x06, 0x0c]), None);
    assert_eq!(step(0x3057, 0x1001, 0, &[0x0e, 0xa5, 0x0b, 0x03, 0x01, 0x01]), None);
    assert_eq!(step(0x3057, 0x1001, 0, &[0x0e, 0xa5, 0x0b, 0x01, 0x01, 0x07]), level(35));
    assert_eq!(entry(0x3654, 0x6901).kind, "headset");
}

#[test]
fn a_step_that_may_stay_unanswered_or_be_refused_does_not_lose_the_level() {
    let level = |part: Option<Part>| Step::new(vec![1], move |f, _, _| if f[0] == 7 { part.clone() } else { None }).with_timeout(40);
    let silent = || Step::new(vec![2], |_, _, _| None).with_timeout(40);
    let run = |steps: Vec<Step>| {
        let entry = Entry { steps, ..Entry::new("test", "headset", 0, &[]) };
        let mut port = fake(|q: &[u8]| if q[0] == 1 { vec![vec![7]] } else { vec![] });
        tabled::run_steps(&mut port, &channel(0xff00, 1, 0), &entry, &entry.steps, 0).map(|r| (r.capacity, r.charging))
    };
    let half = || Some(Part::level(50));
    assert_eq!(run(vec![level(half()), silent().optional()]), Ok((50, None)));
    assert!(run(vec![level(half()), silent()]).unwrap_err().contains("timeout"));
    assert_eq!(run(vec![level(None).optional()]), Err("waiting for device to report".to_string()));
    assert_eq!(run(vec![level(Some(OFFLINE)).optional(), level(half())]), Err("headset is off".to_string()));
    // test/check-1223.test.js 'an "off" from an optional question after the level keeps the level; before it, it is off'
    assert_eq!(run(vec![level(half()), level(Some(OFFLINE)).optional()]), Ok((50, None)));
    assert_eq!(run(vec![level(half()), level(Some(OFFLINE))]), Err("headset is off".to_string()));
}

// ---- brand drivers (test/states-1223-brands.test.js, upgrade-electron 12ef53d) ----

#[test]
fn receiver_and_cable_pairs_blackshark_v3_x_hyperspeed_and_audeze_maxwell_xbox() {
    for (vendor_id, dongle, cable, driver) in [(0x1532, 0x057d, 0x057c, "tabled"), (0x3329, 0x4b18, 0x4b1e, "audeze")] {
        let a = family_of(vendor_id, dongle, "", Some(driver)).unwrap();
        let b = family_of(vendor_id, cable, "", Some(driver)).unwrap();
        assert_eq!(a.key, b.key);
        assert_eq!((a.cable, b.cable), (Some(false), Some(true)));
    }
}

#[test]
fn razer_nari_byte_9_says_charging_and_full_the_blackshark_v2_pro_keeps_byte_11() {
    let reply = |nine: u8, eleven: u8| pad(&[0xff, 0x0f, 0x05, 0xfe, 0x12, 0x04, 0x1f, 0x08, 0x05, nine, 0x00, eleven, 0x0f, 0x3c, 0x50], 64);
    let read = |pid, nine, eleven| step(0x1532, pid, 0, &reply(nine, eleven)).unwrap().fields().unwrap().clone();
    for pid in [0x051c, 0x051e] {
        assert_eq!(read(pid, 0x05, 0x01).charging, Some(true));
        assert_eq!(read(pid, 0x03, 0x01).charging, Some(false));
        assert_eq!(read(pid, 0x06, 0x01).capacity, Some(100));
    }
    assert_eq!(read(0x0528, 0x05, 0x01).charging, Some(false));
    assert_eq!(read(0x0528, 0x05, 0x09).charging, Some(true));
}

#[test]
fn a_copy_of_a_dualshock_4_on_usb_with_an_empty_status_byte_gives_no_level() {
    use super::playstation::{parse_dualshock4, Parsed};
    let frame = |status: u8| {
        let mut f = [0u8; 64];
        (f[0], f[30]) = (0x01, status);
        f
    };
    assert_eq!(parse_dualshock4(&frame(0x00), false, false), Some(Parsed::NoLevel));
    assert_eq!(parse_dualshock4(&frame(0x15), false, false), Some(Parsed::Level(Reading::new(55, true))));
    assert_eq!(parse_dualshock4(&frame(0x05), false, false), Some(Parsed::Level(Reading::new(55, false))));
    assert_eq!(parse_dualshock4(&frame(0x00), false, true), Some(Parsed::Level(Reading::new(5, false))), "Sony's own adapter");
}

#[test]
fn audeze_maxwell_0_percent_just_after_power_on_is_not_measured_yet() {
    use super::audeze::{parse_reports, Parsed};
    let answer = |level: u8| parse_reports(&[vec![0x07, 0x0b, 0x00, 0x05, 0x5d, 0x05, 0x00, 0xd6, 0x0c, 0x00, 0x00, level, 0, 0]]);
    assert_eq!(answer(0x44), Some(Parsed::Level(Reading::level(68))));
    assert_eq!(answer(0x64), Some(Parsed::Level(Reading::level(100))));
    assert_eq!(answer(0x00), Some(Parsed::Off));
    assert_eq!(answer(0xff), Some(Parsed::Off));
}

// ---- mouse and keyboard receivers shared by many brands (upgrade-electron ba2d6f5) ----

#[test]
fn attack_shark_x6_and_x3_send_tenths_the_x3_max_says_02_on_its_cable() {
    let parse = |f: [u8; 5]| super::beken::parse_frame(&f, 0xfa60);
    assert_eq!(parse([0x03, 0x85, 0x40, 0x01, 0x09]), Some(Reading::new(90, false)));
    assert_eq!(parse([0x03, 0x4d, 0x40, 0x01, 0x09]), Some(Reading::new(90, false)));
    assert_eq!(parse([0x03, 0x85, 0x40, 0x01, 0x2d]), Some(Reading::new(45, false)));
    assert_eq!(parse([0x03, 0x4e, 0x40, 0x02, 0x43]), Some(Reading::new(67, true)));
    assert_eq!(parse([0x03, 0x10, 0x40, 0x02, 0x43]), Some(Reading::new(67, false)));
}

#[test]
fn lamzu_level_0_is_the_mouse_away_glorious_level_0_is_an_empty_battery() {
    use super::sinowealth::{parse_reply, Reply};
    let reply = |level: u8| [0, 0xa1, 0, 2, 2, 0, 0x83, 0, level];
    assert_eq!(parse_reply(&reply(0), false, 0x373e), Some(Reply::Offline));
    assert_eq!(parse_reply(&reply(0), false, 0x258a), Some(Reply::Level(Reading::new(1, false))));
    assert_eq!(parse_reply(&reply(255), false, 0x373e), None);
}

#[test]
fn fantech_helios_xd3_counts_in_tenths_by_tech_does_not_read_its_own_question() {
    for pid in [0xfa55, 0xfa56] {
        assert!(super::kysona::reads_tenths(&test_device(0x25a7, pid, "", &[])));
    }
    assert_eq!(super::bytech::parse_reply(&super::bytech::REQUEST), None);
}
