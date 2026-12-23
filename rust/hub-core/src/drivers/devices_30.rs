//! test/devices-30a.test.js .. devices-30e.test.js: the devices new in 3.0. The frames are the ones the
//! sources named in the drivers recorded, or (where nobody recorded any) built from the maker's own frame
//! layout.

use std::collections::VecDeque;
use std::ffi::{CStr, CString};

use super::table::helpers::pad;
use super::table::{self, Entry};
use super::tabled::{self, HidPort};
use super::{barracuda_x, detect, hyperx_instant_pair, lightspeed, logitech_g435};
use crate::cable::family_of;
use crate::device::{test_device, Channel};
use crate::unconfirmed::is_unconfirmed;
use crate::{LogicalDevice, Model, Reading, Res};

/// The FakeDevice of the JS tests: what each write (or feature report) is answered with, and what was sent.
struct Fake<F: Fn(&[u8]) -> Vec<Vec<u8>>> {
    answer: F,
    queue: VecDeque<Vec<u8>>,
    feature: Vec<u8>,
    sent: Vec<Vec<u8>>,
}

impl<F: Fn(&[u8]) -> Vec<Vec<u8>>> Fake<F> {
    fn new(answer: F) -> Self {
        Fake { answer, queue: VecDeque::new(), feature: Vec::new(), sent: Vec::new() }
    }
    fn take(&mut self, timeout_ms: i32) -> Vec<u8> {
        self.queue.pop_front().unwrap_or_else(|| {
            std::thread::sleep(std::time::Duration::from_millis(timeout_ms.max(0) as u64));
            Vec::new()
        })
    }
    fn wrote(&mut self, bytes: &[u8]) -> usize {
        self.sent.push(bytes.to_vec());
        self.queue.extend((self.answer)(bytes));
        bytes.len()
    }
}

impl<F: Fn(&[u8]) -> Vec<Vec<u8>>> HidPort for Fake<F> {
    fn acquire(&mut self, _path: &CStr) -> Res<()> {
        Ok(())
    }
    fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(self.take(timeout_ms))
    }
    fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
        Ok(self.queue.drain(..).collect())
    }
    fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
        Ok(self.wrote(bytes))
    }
    fn get_feature_report(&mut self, _path: &CStr, _report_id: u8, _length: usize) -> Res<Vec<u8>> {
        Ok(self.feature.clone())
    }
    fn send_feature_report(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
        self.sent.push(bytes.to_vec());
        self.feature = (self.answer)(bytes).into_iter().next().unwrap_or_default();
        Ok(())
    }
}

impl<F: Fn(&[u8]) -> Vec<Vec<u8>>> barracuda_x::Io for Fake<F> {
    fn acquire(&mut self, _path: &CStr) -> Res<()> {
        Ok(())
    }
    fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
        Ok(self.queue.drain(..).collect())
    }
    fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
        Ok(self.wrote(bytes))
    }
    fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(self.take(timeout_ms))
    }
    fn sleep(&mut self, _ms: u64) {}
}

/// A collection: usage page, usage, interface.
type Coll = (u16, u16, i32);

fn device(vendor_id: u16, product_id: u16, channels: &[Coll]) -> LogicalDevice {
    let mut d = test_device(vendor_id, product_id, "", &[]);
    d.channels = channels
        .iter()
        .enumerate()
        .map(|(i, &(usage_page, usage, interface))| Channel { path: CString::new(format!("30-{i}")).unwrap(), usage_page, usage, interface })
        .collect();
    d
}

/// Finds the driver as the app does (the table's) and reads the device: the reading and what was sent.
fn setup(vendor_id: u16, product_id: u16, channel: Coll, answer: impl Fn(&[u8]) -> Vec<Vec<u8>>) -> (Res<Reading>, Vec<Vec<u8>>) {
    let d = device(vendor_id, product_id, &[channel]);
    assert_eq!(detect(&d).map(|x| x.id()), Some("tabled"), "{vendor_id:04x}:{product_id:04x}");
    let mut port = Fake::new(answer);
    let reading = tabled::read_battery(&mut port, &d);
    (reading, port.sent)
}

fn read(vendor_id: u16, product_id: u16, channel: Coll, answer: impl Fn(&[u8]) -> Vec<Vec<u8>>) -> Res<Reading> {
    setup(vendor_id, product_id, channel, answer).0
}

fn hx(text: &str) -> Vec<u8> {
    text.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

fn frame(text: &str) -> Vec<u8> {
    pad(&hx(text), 64)
}

fn bytes(b: &[u8]) -> Vec<u8> {
    pad(b, 64)
}

fn ok(capacity: u8, charging: bool) -> Res<Reading> {
    Ok(Reading::new(capacity, charging))
}

fn level(capacity: u8) -> Res<Reading> {
    Ok(Reading::level(capacity))
}

fn off(kind: &str) -> Res<Reading> {
    Err(format!("{kind} is off"))
}

fn entry(vendor_id: u16, product_id: u16) -> &'static Entry {
    table::find(&test_device(vendor_id, product_id, "", &[])).unwrap_or_else(|| panic!("no entry for {vendor_id:04x}:{product_id:04x}"))
}

fn family(vendor_id: u16, product_id: u16, driver: &str) -> crate::cable::Family {
    family_of(vendor_id, product_id, "", Some(driver)).unwrap_or_else(|| panic!("no family for {vendor_id:04x}:{product_id:04x}"))
}

fn asked_about(id: &str) -> bool {
    let [v, p] = [&id[..4], &id[5..]].map(|h| u16::from_str_radix(h, 16).unwrap());
    is_unconfirmed(&format!("{v}:{p}:"))
}

// ---- test/devices-30a.test.js: Logitech, Razer, SteelSeries and HyperX (upgrade-electron 4304fbe) ----

const CENTURION: Coll = (0xffa0, 1, 3);

/// A headset behind its receiver's bridge: the battery feature at `index`, then its level.
fn via_bridge(index: u8, level: &'static str) -> impl Fn(&[u8]) -> Vec<Vec<u8>> {
    move |q| {
        if q[7] == 0x05 {
            vec![frame("50 23 03 00 03 1a"), frame(&format!("50 23 0b 00 03 10 00 06 00 00 0a {index:02x} 00 03"))]
        } else if q[9] == index {
            vec![frame(&format!("50 23 0b 00 03 10 00 06 00 {index:02x} 0a {level}"))]
        } else {
            vec![]
        }
    }
}

#[test]
fn logitech_g_pro_x_3_and_astro_a20_x_through_their_receivers() {
    assert_eq!(read(0x046d, 0x0b45, CENTURION, via_bridge(5, "5c 5a 00")), ok(92, false));
    assert_eq!(read(0x046d, 0x0b35, (0xffa0, 1, 5), via_bridge(6, "4e 50 00")), ok(78, false));
    for gone in ["50 23 05 00 03 00 00 00", "50 23 05 00 ff 03 1a 05"] {
        assert_eq!(read(0x046d, 0x0b45, CENTURION, |_| vec![frame(gone)]), off("headset"));
        assert_eq!(read(0x046d, 0x0b18, CENTURION, |_| vec![frame(gone)]), off("headset"));
    }
}

#[test]
fn logitech_g522_and_astro_a20_x_on_their_cable_have_no_bridge() {
    let answer = |index: u8, level: &'static str| {
        move |q: &[u8]| {
            if q[4] == 0 {
                vec![q.to_vec(), frame(&format!("50 23 06 00 00 0a {index:02x} 00 03"))]
            } else if q[4] == index {
                vec![frame(&format!("50 23 06 00 {index:02x} {level}"))]
            } else {
                vec![]
            }
        }
    };
    assert_eq!(read(0x046d, 0x0b19, CENTURION, answer(5, "0a 43 46 02")), ok(67, true));
    assert_eq!(read(0x046d, 0x0b2e, CENTURION, answer(6, "0a 46 46 02")), ok(70, true));
    // G HUB's own answer (software id 0b) isn't ours
    let mut found = table::Partial::default();
    found.merge(&table::Fields::default().with_scratch("_battery", 5));
    assert_eq!((entry(0x046d, 0x0b19).steps[1].parse)(&frame("50 23 06 00 05 0b 43 46 02"), 0x0b19, &found), None);
    assert_eq!(family(0x046d, 0x0b19, "tabled").key, family(0x046d, 0x0b18, "tabled").key);
}

#[test]
fn logitech_g325_the_battery_index_is_looked_up() {
    assert_eq!(read(0x046d, 0x0b21, CENTURION, via_bridge(8, "b4 48 01")), ok(72, true));
}

#[test]
fn astro_a50_x_reads_like_the_a50_gen_5() {
    assert_eq!(read(0x046d, 0x0b0b, (0xff32, 0x74, -1), |_| vec![frame("02 0c 06 00 06 0c 5f 00 01")]), ok(95, true));
}

#[test]
fn logitech_receivers_with_two_devices_are_split_those_with_one_can_name_their_unit() {
    let receiver = |pid| test_device(0x046d, pid, "", &[(0xff00, 1), (0xff00, 2)]);
    for pid in [0xc54d, 0xc545] {
        assert!(lightspeed::is_target(&receiver(pid)), "{pid:04x}");
    }
    for pid in [0xc541, 0xc53d] {
        assert!(lightspeed::is_single_receiver(&receiver(pid)), "{pid:04x}");
    }
}

#[test]
fn logitech_g435_the_session_is_closed_and_a_silent_headset_is_left_alone() {
    // the CRC, against a captured report of the same framing
    assert_eq!(barracuda_x::crc16_xmodem(&frame("02 80 07 00 00 50 41 06 06 01 00 31")), 0x5df6);
    let mut d = device(0x046d, 0x0adf, &[(0xff00, 1, -1)]);
    d.id = "1133:2783:on".into();
    assert_eq!(detect(&d).map(|x| x.id()), Some("logitech-g435"));
    assert!(detect(&d).unwrap().slow());
    let mut on = Fake::new(|q: &[u8]| {
        if q[1] == 0x80 && q[7] == 0x06 && q[11] == 0x31 {
            vec![bytes(&[0x80, 0x0c, 0, 0, 0x00, 0x07, 0x00, 0x06, q[8], 0x00, 0x3c, 0x0f])]
        } else {
            vec![]
        }
    });
    assert_eq!(logitech_g435::read_battery_with(&mut on, &d), Ok(Reading::level(70).with_voltage(3900)));
    let last = on.sent.last().unwrap();
    assert_eq!((last.len(), last[1], last[2], last[5]), (65, 0x85, 0x01, 0x02));
    d.id = "1133:2783:off".into();
    let mut silent = Fake::new(|_: &[u8]| vec![]);
    assert_eq!(logitech_g435::read_battery_with(&mut silent, &d), off("headset"));
    assert_eq!(silent.sent.last().unwrap()[1..6], *last[1..6].to_vec());
    let asked = silent.sent.len();
    assert_eq!(logitech_g435::read_battery_with(&mut silent, &d), off("headset"));
    assert_eq!(silent.sent.len(), asked, "not asked again straight away");
    assert_eq!(logitech_g435::parse_voltage(&hx("00 07 00 06 05 00 72 0f"), 4), None, "another question's answer");
}

fn valkyrie(level: u8, charging: u8) -> impl Fn(&[u8]) -> Vec<Vec<u8>> {
    move |q| match q[10] {
        0x21 => vec![bytes(&[2, 2, 0x60, 0, 0, 0, 5, 0, 0, q[9], 0x21, 1, 1, level])],
        0x2a => vec![bytes(&[2, 2, 0x60, 0, 0, 0, 5, 0, 0, q[9], 0x2a, 1, 1, charging])],
        _ => vec![],
    }
}

#[test]
fn razer_headsets_on_known_frames() {
    let pids = [
        (0x0a55, 0x80),
        (0x0a58, 0x80),
        (0x101b, 0x80),
        (0x0a4e, 0),
        (0x0a51, 0),
        (0x101c, 0),
        (0x101f, 0),
        (0x0588, 0x80),
        (0x0587, 0),
    ];
    for (pid, domain) in pids {
        let (reading, sent) = setup(0x1532, pid, (0xff14, 1, 5), valkyrie(64, 1));
        assert_eq!(reading, ok(64, true), "{pid:04x}");
        assert_eq!(sent[0][9], domain, "{pid:04x}");
    }
    // the hub pushes link frames between the answers
    let answers = valkyrie(33, 0);
    let hub = |q: &[u8]| [vec![bytes(&[2, 2, 0x60, 0, 0, 0, 5, 0, 0, 0x80, 0x20, 2, 1, 1])], answers(q)].concat();
    assert_eq!(read(0x1532, 0x0568, (0xff00, 1, 4), hub), ok(33, false));
}

#[test]
fn razer_blackshark_v3_x_for_consoles_and_barracuda_v2_x() {
    let answer = |q: &[u8]| {
        let mut r = bytes(&[7, 2, 3, 0, 0, 0, 2, 7, q[8], 0, if q[8] == 0x80 { 88 } else { 1 }]);
        r[62] = r[3..61].iter().fold(0, |x, b| x ^ b);
        vec![r]
    };
    for pid in [0x0a5b, 0x0a54, 0x1021, 0x1022, 0x05b2, 0x05b3] {
        assert_eq!(read(0x1532, pid, (0xff82, 1, -1), answer), ok(88, true), "{pid:04x}");
    }
}

#[test]
fn razer_barracuda_v2_pro_airoha_class_frames() {
    let (reading, sent) = setup(0x1532, 0x0592, (0xff00, 1, 3), |q| {
        let value = match q[8] {
            0x80 => 73,
            0x84 => 4,
            _ => 1,
        };
        vec![bytes(&[2, 2, 0x60, 0, 0, 0, 2, q[7], q[8], 0, value])]
    });
    assert_eq!(reading, ok(73, true));
    assert_eq!(sent[1][..9], hx("02 00 60 00 00 00 00 07 80"));
    assert_eq!(sent[1][62], 0x87);
}

#[test]
fn razer_hammerhead_v3_earbuds_the_lower_linked_bud() {
    let buds = |link: u8, left: u8, right: u8| {
        move |q: &[u8]| {
            vec![if q[7] == 0x18 {
                bytes(&[2, 2, 2, 0, 0, 0, 3, 0x18, 0x9a, 1, link])
            } else {
                bytes(&[2, 2, 3, 0, 0, 0, 2, 7, 0x80, left, right])
            }]
        }
    };
    let channel = (0xff82, 1, 0);
    let (reading, sent) = setup(0x1532, 0x0a64, channel, buds(3, 0x5e, 0x50));
    assert_eq!(reading, level(80));
    assert_eq!((sent[0][62], sent[1][62]), (0x82, 0x87));
    assert_eq!(read(0x1532, 0x0a64, channel, buds(1, 0x5e, 0x10)), level(94));
    assert_eq!(read(0x1532, 0x0a61, channel, buds(0, 0xff, 0xff)), off("headset"));
}

#[test]
fn razer_barracuda_pro_and_2_4_remote_mode_on_level_cable_remote_mode_off() {
    let run = |pid: u16, answer: fn(&[u8]) -> Vec<Vec<u8>>| {
        let d = device(0x1532, pid, &[(0xff00, 1, 3)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("barracuda-x"), "{pid:04x}");
        let mut io = Fake::new(answer);
        (barracuda_x::read_battery_with(&mut io, &d), io.sent)
    };
    let (reading, sent) = run(0x053a, |q| {
        if q[5] != 0x08 {
            return vec![];
        }
        let value = if q[8] == 0x21 { 57 } else { 1 };
        vec![bytes(&[1, 0x80, 14, 0x50, 0x49, 8, 0, 0, 0, 0, 0, 4, 0, q[8], 1, 1, value])]
    });
    assert_eq!(reading, ok(57, true));
    assert!(sent.iter().all(|r| r.len() == 64));
    assert_eq!(sent[0][..11], hx("01 80 07 50 41 0e 08 02 e1 01 00"));
    assert_eq!(sent[2][..11], hx("01 80 08 50 41 08 08 03 21 00 00"));
    assert_eq!(sent.last().unwrap()[..11], hx("01 80 07 50 41 0e 08 02 e1 00 00"));
    for pid in [0x0583, 0x0584, 0x0a49] {
        let (reading, sent) = run(pid, |q| {
            if q[7] != 0x08 {
                return vec![];
            }
            let value = if q[10] == 0x21 { 75 } else { 0 };
            vec![bytes(&[2, 14, 0x50, 0x49, 8, 0, 0, 0, 0, 0, 4, 0, q[10], 1, 1, value])]
        });
        assert_eq!(reading, ok(75, false), "{pid:04x}");
        assert_eq!(sent[2][..11], hx("02 80 08 00 00 50 41 08 00 03 21"), "{pid:04x}");
    }
    assert_eq!(detect(&device(0x1532, 0x054e, &[(0xff00, 1, -1)])).map(|x| x.id()), Some("barracuda-x"));
}

#[test]
fn razer_mice_and_keyboards_from_synapses_manifests_pair_with_their_cable() {
    let pairs = [
        (0x02c9, 0x02cc),
        (0x02b4, 0x02b3),
        (0x02c2, 0x02c4),
        (0x027b, 0x0277),
        (0x02f5, 0x02f4),
        (0x00f0, 0x00ef),
        (0xb00b, 0xb00a),
    ];
    for (wireless, wired) in pairs {
        let (a, b) = (family(0x1532, wireless, "razer"), family(0x1532, wired, "razer"));
        assert_eq!(a.key, b.key);
        assert_eq!((a.cable, b.cable), (Some(false), Some(true)), "{wireless:04x}");
    }
    for pid in [0xb005, 0xb007] {
        assert_eq!(detect(&device(0x1532, pid, &[])).map(|x| x.id()), Some("razer"));
    }
}

#[test]
fn steelseries_arctis_pro_wireless_nova_4_and_the_new_ids_of_known_headsets() {
    let base = (0xff00, 1, 0);
    assert_eq!(read(0x1038, 0x1290, base, |q| vec![frame(if q[1] == 0x41 { "04 02" } else { "02 00" })]), level(50));
    assert_eq!(read(0x1038, 0x1290, base, |_| vec![frame("02 02")]), off("headset"));
    let nova = (0xffc0, 1, 3);
    assert_eq!(read(0x1038, 0x12f2, nova, |_| vec![frame("b0 03 03 01")]), ok(75, true));
    assert_eq!(read(0x1038, 0x12f6, nova, |_| vec![frame("b0 02 04 03")]), off("headset"));
    assert_eq!(read(0x1038, 0x2317, nova, |_| vec![frame("b0 01 01 03 03 0c 56 0a")]), ok(12, false));
    assert_eq!(read(0x1038, 0x22ab, nova, |_| vec![frame("b0 03 40 03")]), ok(64, false));
    for pid in [0x2270, 0x2246] {
        assert_eq!(read(0x1038, pid, nova, |_| vec![frame("01 b0 00 00 00 00 1f 00 00 00 00 00 00 00 08 08")]), ok(31, false));
    }
    assert_eq!(read(0x1038, 0x1626, nova, |_| vec![frame("92 8b")]), ok(50, true));
    assert_eq!(read(0x1038, 0x1882, (0xffc0, 1, 2), |_| vec![frame("92 00 4b 00 64")]), level(75));
}

#[test]
fn hyperx_headsets_stinger_3_mix_2_alpha_on_kingston_dongles() {
    let page = (0x01c0, 1, 3);
    for pid in [0x01c6, 0x03c6, 0x0dc5, 0x0fae] {
        assert_eq!(read(0x03f0, pid, page, |_| vec![frame("0c 02 03 01 00 06 2a 0e d8")]), level(42));
        assert_eq!(read(0x03f0, pid, page, |_| vec![frame("0c 02 03 01 00 06 ff ff ff")]), off("headset"));
    }
    let alpha = |q: &[u8]| {
        let value = match q[2] {
            0x0b => 66,
            0x03 => 2,
            _ => 0,
        };
        vec![pad(&[0x21, 0xbb, q[2], value], 31)]
    };
    for pid in [0x1743, 0x1765] {
        assert_eq!(read(0x0951, pid, (0xff00, 1, -1), alpha), ok(66, false));
    }
}

#[test]
fn hyperx_mice_haste_wireless_haste_2_mini_and_s_saga_pro_the_dart_under_hp() {
    let ff00 = (0xff00, 1, -1);
    assert_eq!(read(0x03f0, 0x028e, ff00, |_| vec![frame("51 00 00 09 3c 01")]), ok(60, true));
    assert_eq!(read(0x03f0, 0x028e, ff00, |_| vec![frame("51 00 02 ec 05")]), Err("mouse is not answering".into()));
    assert_eq!(read(0x03f0, 0x068e, ff00, |_| vec![frame("51 00 00 03 3c 02")]), ok(60, false));
    let universal = |linked: u8| {
        move |q: &[u8]| vec![if q[0] == 0x52 { bytes(&[0x53, 1, linked]) } else { frame("51 02 2f 00 1c 00 e8 0e") }]
    };
    for (pid, channel) in [(0x0bb8, (0xff90, 0xff00, -1)), (0x0da0, ff00), (0x06bf, ff00), (0x0299, ff00)] {
        assert_eq!(read(0x03f0, pid, channel, universal(1)), ok(47, false), "{pid:04x}");
        assert_eq!(read(0x03f0, pid, channel, universal(0)), off("mouse"), "{pid:04x}");
    }
    // on the cable there is no radio link to ask about
    for (pid, channel) in [(0x0ab8, (0xff90, 0xff00, -1)), (0x0ba0, ff00), (0x04bf, (0xff13, 1, -1)), (0x0f97, ff00)] {
        assert_eq!(read(0x03f0, pid, channel, universal(0)), ok(47, false), "{pid:04x}");
    }
}

#[test]
fn hyperx_cloud_stinger_core_ngenuitys_curves() {
    let step = &entry(0x0951, 0x170b).steps[1];
    let parse = |state: u8, mv: u16| {
        let [lo, hi] = mv.to_le_bytes();
        (step.parse)(&bytes(&[0xff, 0x12, 5, 0xfe, 0, 0, 0, 0, 0, state, 0, lo, hi]), 0x170b, &table::Partial::default())
    };
    let part = |c, charging, mv| Some(table::Fields::new(c, charging).with_voltage(mv).into());
    assert_eq!(parse(3, 3785), part(50, false, 3785));
    assert_eq!(parse(5, 3946), part(50, true, 3946));
    assert_eq!(parse(6, 4000), part(100, false, 4000));
}

#[test]
fn hyperx_instant_pair_the_connected_headset_behind_it() {
    let slots = |state: u8| {
        let records = format!("71 02 00 00 01 f0 03 bf 01 00 00 01 {state:02x} f0 03 be 05 00 00 02 00 00 00 00 00 00 00");
        frame(&records)
    };
    let d = device(0x03f0, 0x01bf, &[(0xff90, 0xff00, -1), (0xffa0, 0xff00, -1)]);
    assert_eq!(detect(&d).map(|x| x.id()), Some("hyperx-instant-pair"));
    let mut on = Fake::new(|q: &[u8]| match (q[0], q[1]) {
        (0x70, _) => vec![slots(1)],
        (_, 0x42) => vec![bytes(&[0x51, 0x42, 62, 0])],
        _ => vec![],
    });
    let expected = Reading { model: Some(Model::new("HyperX Cloud III S Wireless")), ..Reading::new(62, false) };
    assert_eq!(hyperx_instant_pair::read_battery_with(&mut on, &d), Ok(expected));
    let mut gone = Fake::new(|_: &[u8]| vec![slots(0)]);
    assert_eq!(hyperx_instant_pair::read_battery_with(&mut gone, &d), off("headset"));
}

#[test]
fn every_new_id_is_asked_about_until_an_owner_confirms_it() {
    for id in ["046d:0b45", "1532:053a", "1038:1290", "03f0:028e"] {
        assert!(asked_about(id), "{id}");
    }
}
