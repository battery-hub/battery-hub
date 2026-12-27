//! test/devices-30a.test.js .. devices-30f.test.js: the devices new in 3.0. The frames are the ones the
//! sources named in the drivers recorded, or (where nobody recorded any) built from the maker's own frame
//! layout.

use std::collections::VecDeque;
use std::ffi::{CStr, CString};

use super::table::helpers::pad;
use super::table::{self, Entry};
use super::tabled::{self, HidPort};
use super::{akko, atk_holtek, audeze, barracuda_x, beken, controllers, detect, gearhub, hyperx_instant_pair, kysona, lightspeed, logitech_g435, mchose_mouse, rapoo, rawm};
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
    fn wrote(&mut self, bytes: &[u8]) -> Res<usize> {
        self.sent.push(bytes.to_vec());
        let frames = (self.answer)(bytes);
        if frames == refuse() {
            return Err("Cannot write to hid device".into());
        }
        self.queue.extend(frames);
        Ok(bytes.len())
    }
}

/// An answer that isn't one: Windows refuses the write, for a report id the collection lacks.
fn refuse() -> Vec<Vec<u8>> {
    vec![b"refused".to_vec()]
}

impl<F: Fn(&[u8]) -> Vec<Vec<u8>>> controllers::Port for Fake<F> {
    fn acquire(&mut self, _path: &CStr) -> Res<()> {
        Ok(())
    }
    fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
        Ok(self.queue.drain(..).collect())
    }
    fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(self.take(timeout_ms))
    }
    fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
        self.wrote(bytes)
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
        self.wrote(bytes)
    }
    fn get_feature_report(&mut self, _path: &CStr, _report_id: u8, _length: usize) -> Res<Vec<u8>> {
        Ok(self.feature.clone())
    }
    fn send_feature_report(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
        self.sent.push(bytes.to_vec());
        let frames = (self.answer)(bytes);
        if frames == refuse() {
            return Err(crate::hid::ERR_SEND_FEATURE.into());
        }
        self.feature = frames.into_iter().next().unwrap_or_default();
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
        self.wrote(bytes)
    }
    fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(self.take(timeout_ms))
    }
    fn sleep(&mut self, _ms: u64) {}
}

impl<F: Fn(&[u8]) -> Vec<Vec<u8>>> kysona::HidIo for Fake<F> {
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
        self.wrote(bytes)
    }
    fn write_keeping_handle(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
        self.wrote(bytes)
    }
    fn send_output_report(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
        self.wrote(bytes).map(|_| ())
    }
    fn get_feature_report(&mut self, path: &CStr, report_id: u8, length: usize) -> Res<Vec<u8>> {
        HidPort::get_feature_report(self, path, report_id, length)
    }
    fn send_feature_report(&mut self, path: &CStr, bytes: &[u8]) -> Res<()> {
        HidPort::send_feature_report(self, path, bytes)
    }
}

impl<F: Fn(&[u8]) -> Vec<Vec<u8>>> rawm::Io for Fake<F> {
    fn acquire(&mut self, _path: &CStr) -> Res<()> {
        Ok(())
    }
    fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
        Ok(self.queue.drain(..).collect())
    }
    fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
        self.wrote(bytes).map(|_| ())
    }
    fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(self.take(timeout_ms))
    }
}

/// ATK's Holtek receivers answer a feature report with an input report.
impl<F: Fn(&[u8]) -> Vec<Vec<u8>>> atk_holtek::Io for Fake<F> {
    fn acquire(&mut self, _path: &CStr) -> Res<()> {
        Ok(())
    }
    fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
        Ok(self.queue.drain(..).collect())
    }
    fn send_feature_report(&mut self, _path: &CStr, bytes: &[u8]) -> Res<()> {
        self.wrote(bytes).map(|_| ())
    }
    fn read(&mut self, _path: &CStr, timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(self.take(timeout_ms))
    }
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

/// The same for a controller of controllers.rs; `stream`: what the pad sends by itself.
fn read_pad(vendor_id: u16, product_id: u16, channel: Coll, stream: &[Vec<u8>], answer: impl Fn(&[u8]) -> Vec<Vec<u8>>) -> Res<Reading> {
    let d = device(vendor_id, product_id, &[channel]);
    assert_eq!(detect(&d).map(|x| x.id()), Some("controllers"), "{vendor_id:04x}:{product_id:04x}");
    let mut port = Fake::new(answer);
    port.queue.extend(stream.iter().cloned());
    controllers::read_controller(&mut port, &d)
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
    // the frame its owner's scan caught reads as the 80 % they saw (#643; upgrade-electron 198ee81)
    assert_eq!(read(0x046d, 0x0b0b, (0xff32, 0x74, -1), |_| vec![frame("02 0c 06 00 06 00 50 50 00")]), ok(80, false));
}

// test/check-1226 (#633): confirmed by an owner, the others aren't
#[test]
fn hs6209_receiver_1ea7_0066_is_confirmed() {
    assert!(!asked_about("1ea7:0066"));
    assert!(asked_about("1ea7:0064") && asked_about("1ea7:0067"));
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
    // the frames its owner's scan caught read as the 100 % they saw (#649; upgrade-electron 76ab606)
    assert_eq!(read(0x1038, 0x1290, base, |q| vec![frame(if q[1] == 0x41 { "04 02" } else { "04 00" })]), level(100));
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

// ---- test/devices-30b.test.js: Corsair, ASUS, the PC makers and controllers (upgrade-electron 45c0635) ----

const FF42: Coll = (0xff42, 1, -1);
const FF00: Coll = (0xff00, 1, -1);

#[test]
fn corsair_slipstream_v2_receiver_and_the_vanguard_keyboards_on_their_cable() {
    let receiver = |q: &[u8]| vec![frame(if q[5] == 0x0f { "01 00 01 02 00 b4 00" } else { "01 00 01 02 00 02 00" })];
    for pid in [0x2b1b, 0x2b3c] {
        assert_eq!(read(0x1b1c, pid, FF42, receiver), ok(18, false));
    }
    for (pid, session) in [(0x2b0f, 0), (0x2b21, 1)] {
        let cable = move |q: &[u8]| {
            if q[3] != session {
                return vec![];
            }
            vec![frame(if q[5] == 0x0f { "00 00 00 02 00 e8 03" } else { "00 00 00 02 00 01 00" })]
        };
        assert_eq!(read(0x1b1c, pid, FF42, cable), ok(100, true));
    }
}

#[test]
fn corsair_k57_hs80_v2_max_the_first_virtuoso_rgb_and_new_ids_of_known_devices() {
    let k57 = |q: &[u8]| vec![frame(if q[3] == 0x0f { "01 02 00 e8 03" } else { "01 02 00 03" })];
    assert_eq!(read(0x1b1c, 0x1b62, FF42, k57), ok(100, false));
    assert_eq!(family(0x1b1c, 0x1b62, "tabled").key, family(0x1b1c, 0x1b6e, "tabled").key);
    let max = |q: &[u8]| {
        vec![frame(match (q[1], q[3]) {
            (0x08, _) => "01 00 02 00",
            (_, 0x0f) => "01 01 02 00 48 03",
            (_, 0x10) => "01 01 02 00 01 00",
            _ => "01 01 02 00",
        })]
    };
    assert_eq!(read(0x1b1c, 0x2a1a, FF42, max), ok(84, true));
    for pid in [0x0a42, 0x0a44, 0x0a73] {
        assert_eq!(read(0x1b1c, pid, FF42, |_| vec![frame("01 01 02 00 f4 01")]), level(50));
    }
    for pid in [0x2b3f, 0x2b44, 0x2b40, 0x2b45, 0x2b41] {
        assert_eq!(entry(0x1b1c, pid).name, "Corsair SABRE v3 PRO (cable)");
    }
}

#[test]
fn asus_mice_new_ones_on_report_0_or_3_older_ones_in_quarters_the_strix_carry_at_byte_6() {
    let page = (0xff01, 1, 0);
    let mouse = [0x12, 0x07, 0, 0, 77, 0, 0, 0, 0, 1];
    assert_eq!(read(0x0b05, 0x1dbf, page, |q| if q[0] == 0 { vec![bytes(&mouse)] } else { refuse() }), ok(77, true));
    let on_3 = |q: &[u8]| if q[0] == 3 { vec![bytes(&[&[3][..], &mouse].concat())] } else { refuse() };
    // the other device id: which report id Windows took is remembered for each collection
    assert_eq!(read(0x0b05, 0x1e4f, page, on_3), ok(77, true));
    assert_eq!(read(0x0b05, 0x1db0, page, |_| vec![bytes(&mouse)]), ok(77, true));
    let quarters = |_: &[u8]| vec![bytes(&[0x12, 0x07, 0, 0, 3, 0, 0, 0, 0, 0])];
    for pid in [0x1960, 0x195e, 0x1a59, 0x1a57, 0x1908, 0x1906] {
        assert_eq!(read(0x0b05, pid, page, quarters).unwrap().capacity, 75, "{pid:04x}");
    }
    assert_eq!(read(0x0b05, 0x18a0, (0xff01, 1, 2), quarters).unwrap().capacity, 75);
    assert_eq!(read(0x0b05, 0x18b4, (0xff01, 1, 1), |_| vec![bytes(&[0x12, 0x07, 0, 0, 0, 0, 2])]), level(50));
    assert_eq!(read(0x0b05, 0x18b4, (0xff01, 1, 1), |_| vec![bytes(&[0xff, 0xaa])]), off("mouse"));
}

#[test]
fn asus_keyboards_receivers_on_report_0_or_2_cables_and_the_kd300_receiver() {
    let board = [0x12, 0x01, 0, 0, 0, 64, 0, 0, 1];
    let on_2 = |q: &[u8]| if q[0] == 2 { vec![bytes(&[&[2][..], &board].concat())] } else { refuse() };
    assert_eq!(read(0x0b05, 0x1da0, FF00, on_2), ok(64, true));
    assert_eq!(read(0x0b05, 0x1d6a, FF00, |q| if q[0] == 0 { vec![bytes(&board)] } else { refuse() }), ok(64, true));
    assert_eq!(read(0x0b05, 0x1c2f, FF00, |_| vec![bytes(&board)]), ok(64, true));
    assert_eq!(detect(&device(0x0b05, 0x1d54, &[FF00])).map(|d| d.id()), Some("rog-omni"));
    let key = |product_id, driver| family(0x0b05, product_id, driver).key;
    assert_eq!(key(0x1d45, "tabled"), key(0x1d54, "rog-omni"));
    assert_eq!(key(0x1c2f, "tabled"), key(0x1ad0, "rog-omni"));
    assert_eq!(key(0x1ce8, "tabled"), key(0x1ace, "rog-omni"));
}

#[test]
fn asus_headsets_delta_ii_x_asks_keys_12_and_11_pelta_v2_like_the_pelta() {
    let delta = |q: &[u8]| vec![frame(if q[2] == 0x12 { "cc 12 12 00 00 53" } else { "cc 12 11 00 00 01" })];
    assert_eq!(read(0x0b05, 0x1de5, FF00, delta), ok(83, true));
    assert_eq!(read(0x0b05, 0x1de5, FF00, |_| vec![frame("cc ff aa")]), off("headset"));
    let pelta = |q: &[u8]| vec![frame(if q[2] == 0x07 { "cc 12 07 00 00 00 35" } else { "cc 12 08 00 00 01" })];
    for pid in [0x1e1b, 0x1e1d, 0x1b82, 0x1e6b] {
        assert_eq!(read(0x0b05, pid, FF00, pelta), ok(53, true), "{pid:04x}");
    }
}

#[test]
fn msi_gm31_strike_pro_and_the_forge_keyboards() {
    assert_eq!(read(0x0db0, 0x0d3c, FF00, |_| vec![frame("0F 20 00 00 23 05 7A 91 00 00 00 00 05 80 56")]), ok(86, false));
    assert_eq!(read(0x0db0, 0x0d3b, FF00, |_| vec![frame("0F 20 00 00 23 05 7A 91 00 00 00 00 05 80 D6")]), ok(86, true));
    assert_eq!(read(0x0db0, 0x0d3c, FF00, |_| vec![frame("0F 20 00 00 23 05 7A 91 00 00 00 00 05 80 00")]), off("mouse"));
    assert_eq!(read(0x0db0, 0x1620, (0x00ff, 1, -1), |_| vec![frame("0d b0 01 00 00 00 05 00 5a 01")]), ok(90, true));
    let (reading, sent) = setup(0x0db0, 0x8a8f, (0xff60, 0x61, -1), |_| vec![pad(&hx("20 01 00 44"), 32)]);
    assert_eq!(reading, level(68));
    assert_eq!((sent[0].len(), sent[0][32]), (33, 0x21));
}

#[test]
fn alienware_mice_one_question_a_layout_for_each() {
    assert_eq!(read(0x413c, 0x302d, FF00, |_| vec![frame("C0 0A 09 00 00 46 00 00 E3 01 46 00 00")]), ok(70, false));
    assert_eq!(read(0x413c, 0x302d, FF00, |_| vec![frame("C0 0A 03 00 EC FA 0D")]), off("mouse"));
    assert_eq!(read(0x413c, 0x3029, FF00, |_| vec![frame("C0 0A 04 00 02 37")]), ok(55, true));
    let asked = std::cell::Cell::new(false); // "try again" while it wakes
    let answer = |_: &[u8]| vec![frame(if asked.replace(true) { "C0 0A 04 00 01 46 01 00 00 02 3c" } else { "C0 0A 03 00 00 FA 03" })];
    assert_eq!(read(0x0461, 0x4ec0, FF00, answer), ok(60, true));
}

#[test]
fn alienware_aw920h_the_level_moves_with_byte_8_the_sum_has_to_fit() {
    let f = |text: &str| {
        let mut r = bytes(&[&[7, 0xc0, 0x0a, 9, 0][..], &hx(text)].concat());
        r[13] = r[3..13].iter().fold(0, |x, b| x ^ b);
        r
    };
    assert_eq!(audeze::parse_aw920(&[f("00 50 01 00")]), Some(Reading::new(80, true)));
    assert_eq!(audeze::parse_aw920(&[f("00 50 00 01 00 00 2d")]), Some(Reading::new(45, false)));
    let mut bad = f("00 50 01 00");
    bad[13] ^= 1;
    assert_eq!(audeze::parse_aw920(&[bad]), None);
    for pid in [0xa529, 0xa515] {
        assert_eq!(detect(&device(0x413c, pid, &[(0xff13, 1, -1)])).map(|d| d.id()), Some("audeze"));
    }
}

#[test]
fn lenovo_legion_m410_the_receiver_and_the_cable_take_their_own_lengths() {
    for (pid, length, flag) in [(0x6198, 0x32, 0x18), (0x6197, 0x52, 0x38)] {
        let d = device(0x17ef, pid, &[(0xff1c, 0x92, -1)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("akko"));
        let reading = akko::read_with(&d, 0, |request, _| {
            if request[1] != length {
                return Err(super::exchange::TIMEOUT.into());
            }
            assert_eq!(request[4], flag);
            Ok(akko::parse_reply(&bytes(&[4, length, 0, 0x1a, flag, 0, 0, 0, 83, 1])).unwrap())
        });
        assert_eq!(reading, ok(83, true));
    }
}

#[test]
fn gigabyte_aorus_m10_feature_report_with_or_without_the_id_in_front() {
    for reply in ["30 4b 01 00", "00 30 4b 01 00"] {
        assert_eq!(read(0x0414, 0x7a68, (0xff90, 1, -1), |_| vec![pad(&hx(reply), 65)]), ok(75, false));
    }
    assert_eq!(read(0x0414, 0x7a73, (0xffa0, 1, -1), |_| vec![pad(&hx("30 4b 00 00"), 65)]), ok(75, true));
}

#[test]
fn gamesir_nova_vision_cyclone_3() {
    let page = (0xff7a, 1, -1);
    let vision = |last: &'static str| move |_: &[u8]| vec![frame(&format!("01 F7 16 D2 93 64 01 00 00 00 30 00 14 17 0B 15 04 02 {last}"))];
    assert_eq!(read(0x3537, 0x10bd, page, vision("5e")), ok(94, false));
    assert_eq!(read(0x3537, 0x1141, page, vision("de")), ok(94, true));
    let mut cyclone = frame("20 00 23");
    cyclone[21] = 66;
    cyclone[22] = 1;
    assert_eq!(read(0x3537, 0x10ed, page, |_| vec![cyclone.clone()]), ok(66, true));
}

/// What the first step of an entry makes of `f`.
fn parsed(vendor_id: u16, product_id: u16, f: &[u8]) -> Option<table::Part> {
    (entry(vendor_id, product_id).steps[0].parse)(f, product_id, &table::Partial::default())
}

#[test]
fn bigbig_won_mojhon_and_leadjoy() {
    assert_eq!(read(0x413d, 0x2104, (0xff7a, 1, -1), |_| vec![frame("A5 06 04 4F 00 FE")]), ok(79, false));
    assert_eq!(read(0xe2b7, 0x122c, (0xffab, 1, -1), |_| vec![frame("A5 06 04 24 01 D4")]), ok(36, true));
    assert_eq!(parsed(0xe2b7, 0x122c, &frame("A5 06 04 24 01 D5")), None);
    let lead = |c: u8| {
        bytes(&[
            0xa5, 0x14, 0xcc, 0x83, 0xa1, 0x63, c, 0xa1, 0x65, 0, 0xa1, 0x72, 0x83, 0xa2, 0x6d, 0x62, 26, 0xa2, 0x73, 0x62, 0, 0xa2, 0x63, 0x73, 1,
        ])
    };
    assert_eq!(read(0x4131, 0x3519, (0xff80, 1, -1), |_| vec![lead(14)]), ok(26, true));
    assert_eq!(parsed(0x4131, 0x3519, &lead(13)), None);
    assert_eq!(parsed(0x4131, 0x3519, &[0xa5, 9, 0xcc, 0x83, 0xa1]), None);
    assert_eq!(parsed(0x4131, 0x3519, &[0xa5, 9, 0xcc, 0x83, 0xa1, 0x63]), None, "cut short");
}

#[test]
fn beitong_plain_and_scrambled_frames_and_the_stream_of_the_zeus_2() {
    let page = (0x00ff, 3, -1);
    assert_eq!(read(0x20bc, 0x5159, page, |_| vec![frame("02 15 54 00 01")]), ok(84, true));
    // 02 15 54 00 01 scrambled: S[high nibble], low nibble ^ 8
    const S: [u8; 16] = [0x0, 0xa, 0x6, 0xf, 0x1, 0xc, 0x2, 0x9, 0xe, 0x3, 0x7, 0xd, 0x4, 0xb, 0x5, 0x8];
    let enc = |b: u8| (S[usize::from(b >> 4)] << 4) | ((b & 15) ^ 8);
    assert_eq!(enc(0x15), 0xad);
    assert_eq!(read(0x20bc, 0x5128, page, |_| vec![bytes(&[2, 0xad, enc(0x54), enc(0), enc(1)])]), ok(84, true));
    let zeus = |level: u8, off: u8| {
        let mut f = bytes(&[4, level]);
        f[23] = off;
        read_pad(0x20bc, 0x5073, (0xff00, 2, -1), &[f], |_| vec![])
    };
    assert_eq!(zeus(2, 0), level(80));
    assert_eq!(zeus(4, 0x50), off("controller"));
}

#[test]
fn eightbitdo_ultimate_3c_and_retro_87_lenovo_legion_go() {
    let page = (0xffa0, 1, -1);
    let mut plus = frame("02 05 00 00 c0");
    plus[21] = 47;
    assert_eq!(read_pad(0x2dc8, 0x2069, page, &[], |_| vec![plus.clone()]), level(47));
    let mut retro = frame("02 04 03 0a");
    retro[10] = 96;
    for pid in [0x202e, 0x2028] {
        assert_eq!(read_pad(0x2dc8, pid, page, &[], |_| vec![retro.clone()]), level(96));
    }
    let go = frame("04 00 74 00 00 5a 01 32 03");
    assert_eq!(read_pad(0x17ef, 0x61eb, (0xffa0, 3, -1), &[go], |_| vec![]), ok(50, true));
}

#[test]
fn a_cable_joins_the_card_of_its_receiver_and_every_new_id_is_asked_about() {
    let pairs = [
        (0x0b05, 0x1c92, 0x1c91),
        (0x0b05, 0x1e1b, 0x1e1d),
        (0x0db0, 0x0d3c, 0x0d3b),
        (0x0414, 0x7a68, 0x7a67),
        (0x413c, 0x302d, 0x302e),
        (0x3537, 0x10bd, 0x1141),
    ];
    for (vendor_id, receiver, cable) in pairs {
        let [x, y] = [receiver, cable].map(|p| family(vendor_id, p, "tabled"));
        assert_eq!(x.key, y.key);
        assert_eq!((x.cable, y.cable), (Some(false), Some(true)));
    }
    for id in ["1b1c:2b2a", "1b1c:2b1b", "0b05:1dbf", "413c:a515", "20bc:5073", "2dc8:2069"] {
        assert!(asked_about(id), "{id}");
    }
}

// ---- test/devices-30c.test.js: mice and keyboards (upgrade-electron a0ac74d) ----

fn silent(kind: &str) -> Res<Reading> {
    Err(format!("{kind} is not answering"))
}

#[test]
fn compx_frame_mice_of_pulsar_g_wolves_dareu_hator_hecate_hitscan_endorfy_and_endgame_gear() {
    let reply = |q: &[u8]| match q[1] {
        0x04 => vec![pad(&[8, 4, 0, 0, 0, 2, 50, 1, 0x0f, 0x17], 17)],
        0x03 => vec![pad(&[8, 3, 0, 0, 0, 1, 1], 17)],
        _ => vec![],
    };
    for (vid, pid) in [(0x33e4, 0x3619), (0x260d, 0x1154), (0x379a, 0x3308), (0x35bb, 0xd018), (0x3770, 0x0200), (0x3299, 0x00a7)] {
        let d = device(vid, pid, &[(0xff02, 2, 1)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("kysona"), "{vid:04x}:{pid:04x}");
        let r = kysona::read_battery(&mut Fake::new(reply), &d).unwrap();
        assert_eq!((r.capacity, r.charging), (50, Some(true)), "{vid:04x}:{pid:04x}");
    }
    // Pulsar's level comes from the voltage (pulsarLevel), as its own page shows it
    let r = kysona::read_battery(&mut Fake::new(reply), &device(0x3710, 0x5502, &[(0xff02, 2, 1)])).unwrap();
    assert_eq!((r.capacity, r.charging), (48, Some(true)));
    assert!(detect(&device(0x3710, 0x5601, &[(0xff05, 1, 1)])).is_none(), "only on its collection");
}

#[test]
fn ninjutso_sora_v2_and_sprime_pm1_0_is_full_a_sleeping_mouse_is_no_reading() {
    let page = (0xffa0, 1, 1);
    let reply = |level: u8, charging: u8, online: u8| move |_: &[u8]| vec![pad(&[5, 0x15, 0, 0, 1, 0, 0, 4, 0, level, charging, 0, online], 32)];
    assert_eq!(read(0x1915, 0xae1c, page, reply(64, 0, 1)), ok(64, false));
    assert_eq!(read(0x1915, 0xad8c, page, reply(0, 0, 1)), ok(100, false));
    assert_eq!(read(0x1915, 0xae11, page, reply(64, 1, 0)), ok(64, true));
    assert_eq!(read(0x1915, 0xae1c, page, |q| vec![q.to_vec()]), silent("mouse"));
    assert_eq!(family(0x1915, 0xae11, "tabled").key, family(0x1915, 0xae1c, "tabled").key);
}

#[test]
fn finalmouse_starlight_x_battery_charging_and_link_frames_on_report_2() {
    let answer = |frames: &'static [&'static [u8]]| move |q: &[u8]| if q[2] == 0xe0 { frames.iter().map(|f| f.to_vec()).collect() } else { vec![] };
    assert_eq!(read(0x361d, 0x0300, (0xff00, 1, 1), answer(&[&[2, 3, 0x25, 1, 1], &[2, 5, 0x26, 3, 72, 0x74, 0x0e]])), ok(72, true));
    assert_eq!(read(0x361d, 0x0301, (0xff00, 1, 1), answer(&[&[2, 3, 0x24, 1, 0]])), off("mouse"));
}

#[test]
fn scyrox_395a_level_charging_and_a_mouse_that_is_not_connected() {
    let page = (0xff00, 2, 1);
    let f = |level: u8, charging: u8, linked: u8| move |_: &[u8]| vec![bytes(&[8, 0x2e, 0, 0, level, charging, linked])];
    let (reading, sent) = setup(0x395a, 0x0004, page, f(77, 0, 1));
    assert_eq!(reading, ok(77, false));
    assert_eq!((sent[0].len(), sent[0][63]), (64, 0x36));
    assert_eq!(read(0x395a, 0x0016, page, f(77, 0, 0)), off("mouse"));
    assert_eq!(read(0x395a, 0x0004, page, |q| vec![q.to_vec()]), silent("mouse"), "the question read back");
    assert_eq!(family(0x395a, 0x0003, "tabled").cable, Some(true));
}

#[test]
fn pulsar_es_x2_v3_on_its_cable_the_chosen_x_and_vaxee_on_its_cable() {
    let vaxee = |q: &[u8]| vec![bytes(&[0x0e, 0xa5, q[2], 1, 1, if q[2] == 0x0b { 13 } else { 1 }])];
    for (vid, pid) in [(0x3710, 0x5602), (0x3710, 0x9604), (0x3057, 0x1004)] {
        assert_eq!(read(vid, pid, (0xff05, 1, 1), vaxee), ok(65, true), "{pid:04x}");
    }
    assert_eq!(family(0x3057, 0x1010, "tabled").key, family(0x3057, 0x1001, "tabled").key);
    let fusion = |q: &[u8]| vec![pad(&[0, 1, 8, q[3], 1, 0, 0, if q[3] == 0x81 { 88 } else { 1 }], 65)];
    assert_eq!(read(0x3710, 0x3402, (0xffff, 1, 1), fusion), ok(88, true));
    assert_eq!(read(0x3710, 0x5405, (1, 0, 1), |_| vec![bytes(&[0xa7]), bytes(&[0xb4, 61])]), ok(61, false));
    assert_eq!(read(0x3710, 0x5405, (1, 0, 1), |_| vec![bytes(&[0xa3])]), off("mouse"));
}

#[test]
fn g_wolves_old_protocol_on_receiver_and_cable_asleep_the_fenrirs_two_frames_and_hitscan() {
    let page = (0xffff, 1, 1);
    let old = |q: &[u8]| vec![pad(&[0xa1, 2, 0x8f, q[4], 0, 72], 65)];
    assert_eq!(read(0x33e4, 0x5807, page, old), ok(72, false));
    assert_eq!(read(0x33e4, 0x5808, page, old), ok(72, false));
    assert_eq!(read(0x33e4, 0x7913, page, |_| vec![pad(&[0xa0, 2, 0x8f], 65)]), off("mouse"));
    let newer = |q: &[u8]| if q[6] == 0x83 { vec![pad(&[0xa1, 0, 2, 2, 0, 0x83, 1, 89], 65)] } else { vec![] };
    assert_eq!(read(0x33e4, 0x3517, page, newer), ok(89, true));
    assert_eq!(read(0x3770, 0x0300, page, newer), ok(89, true));
}

#[test]
fn darmoshark_8k_waizowl_triaina_and_keychron_4k_share_the_nordic_frame() {
    let page = (0xff0a, 1, 1);
    let says = |b: &'static [u8]| move |_: &[u8]| vec![bytes(b)];
    assert_eq!(read(0x1915, 0x0801, page, |_| vec![frame("01 00 99 01 01 06 15 19 08 08 00 48")]), ok(72, false));
    assert_eq!(read(0x1915, 0x0801, page, |_| vec![frame("01 00 87 03 00")]), off("mouse"));
    assert_eq!(read(0x1915, 0x0734, page, says(&[0x41, 0, 0x8c, 1, 0, 3, 55])), ok(55, true));
    assert_eq!(read(0x1915, 0x0735, page, says(&[1, 0, 0x8c, 1, 0, 2, 100])), ok(100, false));
    for pid in [0x0735, 0x0808, 0x073c] {
        assert_eq!(family(0x1915, pid, "tabled").key, family(0x1915, 0x0723, "tabled").key);
    }
    let triaina = |awake: u8| move |_: &[u8]| vec![bytes(&[1, 0, 0x99, 1, awake, 0, 0x15, 0x19, 0, 0, 0, 61])];
    assert_eq!(read(0x1915, 0x3301, page, triaina(1)), level(61));
    assert_eq!(read(0x1915, 0x3301, page, triaina(0)), off("mouse"));
    assert_eq!(read(0x1915, 0x3302, page, triaina(1)), ok(61, true));
    assert_eq!(read(0x3434, 0xd038, page, says(&[0x41, 0, 0x8c, 1, 0, 1, 80])), ok(80, true));
    // the OGM's cable says 100 whatever the level is: charging, and the card keeps its last level
    assert_eq!(read(0x1915, 0x0726, page, says(&[1, 0, 0x8c, 1, 0, 1, 100])), Err("waiting for device to report".into()));
    assert_eq!(family(0x1915, 0x0726, "tabled").cable, Some(true));
}

#[test]
fn aula_mice_sc580se_zowie_ec_cw_hecate_g5m_pro_inzone_mouse_a_kone_pro_air_and_mi_mouse_4_pro() {
    let mut aula = bytes(&[0x0b, 0x81]);
    aula[17] = 1;
    aula[18] = 64;
    assert_eq!(read(0x38a6, 0x28f9, (0xffa8, 2, 1), |_| vec![aula.clone()]), ok(64, true));
    let se = |_: &[u8]| vec![pad(&hx("0C 01 20 00 01 01 10 00 4D 30 35 37 70 01 00 25 56 02 4C 00 FF 01"), 33)];
    assert_eq!(read(0x248d, 0x5b5f, (0xff00, 1, 1), se), ok(76, false));
    let zowie = |_: &[u8]| vec![frame("D0 0F 55 EC")];
    assert_eq!(read(0x04a5, 0x8006, (0xff01, 1, 1), zowie), Ok(Reading::level(85).with_voltage(4048)));
    assert_eq!(read(0x04a5, 0x8005, (0x00ff, 1, 1), zowie), Ok(Reading::new(85, true).with_voltage(4048)));
    assert_eq!(read(0x04a5, 0x8006, (0xff01, 1, 1), |_| vec![frame("00 00 00 EC")]), off("mouse"));
    let g5m = |level: u8, state: u8| {
        move |_: &[u8]| {
            let mut f = bytes(&[0xa1, 2]);
            f[26..34].copy_from_slice(&[2, 0x25, 1, level, 2, 0x26, 1, state]);
            vec![f]
        }
    };
    assert_eq!(read(0x35bb, 0xd3f9, (0xffa0, 2, 1), g5m(60, 1)), ok(60, true));
    // charging without a level is waiting, not away
    assert_eq!(read(0x35bb, 0xd3f9, (0xffa0, 2, 1), g5m(0xbc, 1)), Err("waiting for device to report".into()));
    let inzone = |q: &[u8]| vec![bytes(&[0xa0, q[2], 1, 1, if q[2] == 4 { 2 } else { 1 }])];
    assert_eq!(read(0x054c, 0x0faf, (0xff90, 0xff00, 1), inzone), ok(65, true));
    assert_eq!(read(0x1e7d, 0x2c8e, (0xff00, 1, 1), |_| vec![frame("90 0A 04 00 00 32 00 00 E4 0A 36")]), ok(54, false));
    assert_eq!(read(0x1e7d, 0x2c8e, (0xff00, 1, 1), |_| vec![frame("90 0A 03")]), off("mouse"));
    assert_eq!(read(0x2717, 0x50fc, (0xff03, 0, 1), |_| vec![frame("16 02 01 2A")]), level(42));
}

#[test]
fn mice_that_only_send_mchose_g3_and_rapoo_nothing_yet_means_waiting_not_a_fault() {
    let hears = |vendor_id, product_id, product: &str, channel: Coll, stream: &[&[u8]]| {
        let mut d = device(vendor_id, product_id, &[channel]);
        d.product = product.into();
        assert_eq!(detect(&d).map(|x| x.id()), Some("tabled"));
        let mut port = Fake::new(|_: &[u8]| vec![]);
        port.queue.extend(stream.iter().map(|f| f.to_vec()));
        let reading = tabled::read_battery(&mut port, &d);
        assert!(port.sent.is_empty());
        reading
    };
    let g3 = |stream: &[&[u8]]| hears(0x258a, 0x0138, "Wireless Mouse", (0xff02, 2, 1), stream);
    assert_eq!(g3(&[&[9, 0x0a, 3, 1], &[9, 0x0a, 5, 80], &[9, 0x0a, 5, 79]]), ok(79, false), "the newest");
    assert_eq!(g3(&[&[9, 0x0a, 2, 0]]), off("mouse"));
    assert_eq!(g3(&[]), Err(tabled::WAITING.into()));
    assert!(table::find(&test_device(0x258a, 0x0138, "Gaming MS", &[])).is_none());
    let mut se = pad(&[8, 0, 0, 0, 0, 0, 0, 2, 44], 32);
    se[18] = 0x80;
    assert_eq!(hears(0x24ae, 0x1a11, "", (0xff00, 0x0f, 1), &[&se]), ok(44, true));
    assert_eq!(read(0x24ae, 0x1472, (0xff1c, 0x92, 1), |_| vec![bytes(&[4, 0, 0, 0xad, 6, 0, 0, 0, 66, 1])]), ok(66, true));
    // Rapoo's own driver reads the rest
    for (pid, usage) in [(0x185a, 2), (0x1874, 0x0e), (0x1464, 2)] {
        assert_eq!(detect(&device(0x24ae, pid, &[(0xff00, usage, 1)])).map(|x| x.id()), Some("rapoo"), "{pid:04x}");
    }
    assert!(detect(&device(0x24ae, 0x1464, &[(0xff00, 0x0e, 1)])).is_none(), "a VT mouse isn't heard on the control collection");
    assert_eq!(rapoo::parse_status(&[0xbb, 0xb0, 1, 0x40, 6, 1, 0x58]).map(|r| r.capacity), Some(88));
    let vt = [7, 0x20, 3, 0x20, 3, 0x20, 3, 1, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80];
    assert_eq!(rapoo::parse_status(&vt), Some(Reading::new(25, false)));
}

#[test]
fn atk_holtek_vgn_and_mchose_mice_on_their_cable() {
    let holtek = |pid: u16| {
        let d = device(0x373b, pid, &[(0xff10, 1, 1)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("atkHoltek"));
        atk_holtek::read(&mut Fake::new(|_: &[u8]| vec![vec![0x82, 1, 1, 1, 1, 1, 1, 0, 0x80 | 45, 0]]), &d)
    };
    assert_eq!(holtek(0x10d8), ok(45, true), "no link byte on a cable");
    assert_eq!(holtek(0x1178), off("mouse"));
    let wire = family(0x373b, 0x10ec, "atkHoltek");
    assert_eq!((wire.key, wire.cable), (family(0x373b, 0x10f0, "atkHoltek").key, Some(true)));
    assert_eq!(read(0x391d, 0x1015, (0xffff, 2, 1), |_| vec![pad(&[0, 0, 71], 65)]), ok(71, true));
    assert_eq!(family(0x391d, 0x1015, "tabled").key, family(0x391d, 0x1a04, "gearhub").key);
    let d = device(0x3837, 0x4018, &[(0xff01, 1, 1)]);
    assert_eq!(detect(&d).map(|x| x.id()), Some("mchose-mouse"));
    let mut reply = vec![0x11, 0x06 ^ 0xff];
    reply.extend([0, 0, 0, 0, 0, 0, 0, 0, 0, 58, 1, 0, 0].map(|b: u8| b ^ 0xff));
    assert_eq!(mchose_mouse::read_battery(&mut Fake::new(|_: &[u8]| vec![reply.clone()]), &d), ok(58, true));
    assert!(table::find(&test_device(0x3837, 0x403c, "", &[])).is_some());
    for pid in [0x1008, 0x4012, 0x4013] {
        assert_eq!(detect(&device(0x3837, pid, &[(0xff01, 0x10, 1)])).map(|x| x.id()), Some("yjx"), "{pid:04x}");
        assert_eq!(family(0x3837, pid, "yjx").key, "yjx:3837");
    }
    assert_eq!(detect(&device(0x04a5, 0x8008, &[(0xff03, 1, 1), (0xff04, 1, 1)])).map(|x| x.id()), Some("zowie"));
}

#[test]
fn rawm_the_8k_receiver_and_a_mouse_on_its_cable_without_the_channel_byte() {
    let text = |json: &str| {
        let mut b = vec![0xff, 0xff, 0xff, 0xff, 0x02, json.len() as u8 + 3];
        b.extend(json.as_bytes());
        b.push(0);
        b
    };
    let report = |b: Vec<u8>, channel: bool| {
        let mut out = if channel { vec![0xc0] } else { vec![] };
        out.push(0x80 | b.len() as u8);
        out.extend(b);
        pad(&out, 64)
    };
    let rx = |pid| device(0x1915, pid, &[(0xff00, 1, 1)]);
    assert_eq!(detect(&rx(0x234a)).map(|x| x.id()), Some("rawm"));
    // the device sends only while the PC keeps writing: here the answer comes with the first keep-alive
    let mut wired = Fake::new(|q: &[u8]| if q[2] == 0x0e { vec![report(text(r#"{"battery":92,"chr":1}"#), false)] } else { vec![] });
    assert_eq!(rawm::read_with(&mut wired, &rx(0x234a), || 0), ok(92, true));
    assert_eq!(wired.sent[1][..5], [0x00, 0x84, 0x0e, 0x04, 0x00]);
    let mut receiver = Fake::new(|q: &[u8]| {
        if q[1] == 0xc0 {
            if q[3] & 0x0f == 1 { vec![report(text(r#"{"battery":80,"chr":0}"#), true)] } else { vec![] }
        } else if q[2] & 0x0f == 1 {
            vec![report(text(r#"{"n":"r"}"#), false)]
        } else {
            vec![]
        }
    });
    assert_eq!(rawm::read_with(&mut receiver, &rx(0x2346), || 0), ok(80, false));
    let (wire, air) = (family(0x1915, 0x234a, "rawm"), family(0x1915, 0x2346, "rawm"));
    assert_eq!((&wire.key, wire.cable, air.cable), (&air.key, Some(true), Some(false)));
}

#[test]
fn keyboards_aula_and_ajazz_on_sonix_receivers_and_cable_era75_dareu_cherry_and_the_monsgeek_m5w() {
    let info = |q: &[u8]| {
        if q[1] != 0xaa {
            return vec![];
        }
        let mut f = bytes(&[0x55, 0x10, q[3], q[4], q[5]]);
        f[25] = 63;
        f[26] = 2;
        vec![f]
    };
    let ff68 = (0xff68, 0x61, 1);
    let (reading, sent) = setup(0x0c45, 0xfefe, ff68, info);
    assert_eq!(reading, ok(63, true));
    assert!(sent.iter().all(|q| q[1] == 0xaa), "never asked 20 01 on FF68");
    for (vid, pid) in [(0x0c45, 0xfefc), (0x0c45, 0xfefa), (0x38a6, 0x2768)] {
        assert_eq!(read(vid, pid, ff68, info), ok(63, true), "{pid:04x}");
    }
    assert_eq!(family(0x38a6, 0x2768, "tabled").key, family(0x0c45, 0xfefc, "tabled").key);
    let era = |q: &[u8]| if q[1] == 0x11 { vec![pad(&[0x11, 0x16, 0, 0, 0, 1, 0, 0, 90, 1], 32)] } else { vec![] };
    assert_eq!(read(0x6d66, 0x0784, (0xff60, 0x61, 1), era), ok(90, true));
    let tg = |slot: u8| move |q: &[u8]| if q[1] == slot { vec![pad(&[q[0], 2, 4, 7, 0x80, 0, 0, 1, 55, 100], 65)] } else { vec![] };
    assert_eq!(read(0x260d, 0x0210, (0x0c, 1, 1), tg(0x10)), ok(55, true));
    assert_eq!(read(0x260d, 0x0046, (0x0c, 1, 1), tg(0x00)), ok(55, true));
    let m5w = [0x00, 0x34, 0x34, 0x00, 0x01, 0x01, 0x01, 0x00];
    assert_eq!(gearhub::parse_reply(&m5w, gearhub::Kind::Keyboard), Some(gearhub::Reply::Level(Reading::level(52))));
    assert_eq!(gearhub::parse_reply(&m5w, gearhub::Kind::Mouse), Some(gearhub::Reply::Offline));
    assert_eq!(gearhub::kind_of(&test_device(0x374a, 0xa272, "2.4G Dongle", &[])), gearhub::Kind::Keyboard);
    let mut cherry = device(0x046a, 0x01b7, &[(0xff1c, 0x92, 1)]);
    cherry.product = "CHERRY Wireless Keyboard".into();
    let reading = akko::read_with(&cherry, 0, |request, _| {
        if request[1] != 0x72 {
            return Err(super::exchange::TIMEOUT.into());
        }
        Ok(akko::parse_reply(&bytes(&[4, 0, 0, 0x1a, 3, 0, 0, 0, 81, 0])).unwrap())
    });
    assert_eq!(reading, ok(81, false));
}

#[test]
fn hecate_g3_max_dock_a_0_link_byte_with_a_level_is_a_reading_on_the_g5_max_it_is_off() {
    let f = frame("D0 35 BB 0A 00 00 49 00");
    assert_eq!(parsed(0x35bb, 0xa22b, &f), Some(table::Part::new(73, false)));
    assert_eq!(parsed(0x35bb, 0xa00b, &f), Some(table::Part::Offline));
}

#[test]
fn the_mice_and_keyboards_are_on_the_not_confirmed_list() {
    for id in ["3710:5502", "24ae:1464", "1915:2346", "38a6:28f9", "379a:3334", "0c45:fefa", "3837:4018", "260d:1074"] {
        assert!(asked_about(id), "{id}");
    }
}

// ---- test/devices-30d.test.js: headsets, earbuds, microphones and the Attack Shark cables (upgrade-electron 5bc36cd) ----

/// A device whose feature reports are read without asking: `answer` gets the report id.
struct Features<F: Fn(u8) -> Vec<u8>>(F);

impl<F: Fn(u8) -> Vec<u8>> HidPort for Features<F> {
    fn acquire(&mut self, _path: &CStr) -> Res<()> {
        Ok(())
    }
    fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(vec![])
    }
    fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
        Ok(vec![])
    }
    fn write(&mut self, _path: &CStr, bytes: &[u8]) -> Res<usize> {
        Ok(bytes.len())
    }
    fn get_feature_report(&mut self, _path: &CStr, report_id: u8, _length: usize) -> Res<Vec<u8>> {
        Ok((self.0)(report_id))
    }
    fn send_feature_report(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<()> {
        Ok(())
    }
}

/// A headset that answers a feature report with an input report (JBL).
struct Jbl {
    link: u8,
    level: u8,
    queue: VecDeque<Vec<u8>>,
}

impl HidPort for Jbl {
    fn acquire(&mut self, _path: &CStr) -> Res<()> {
        Ok(())
    }
    fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(self.queue.pop_front().unwrap_or_default())
    }
    fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
        Ok(self.queue.drain(..).collect())
    }
    fn write(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<usize> {
        panic!("asked with feature reports only")
    }
    fn get_feature_report(&mut self, _path: &CStr, _report_id: u8, _length: usize) -> Res<Vec<u8>> {
        Ok(vec![])
    }
    fn send_feature_report(&mut self, _path: &CStr, q: &[u8]) -> Res<()> {
        let value = if q[9] == 0x35 { self.link } else { self.level };
        self.queue.push_back(bytes(&[0x86, 0, 0xdd, 1, 0, 1, 0, 3, 0, 0, 0, q[9], 0, 1, 0, value]));
        Ok(())
    }
}

#[test]
fn jbl_quantum_650_and_950_link_first_then_percent_or_bars() {
    let ask = |pid, link, level| tabled::read_battery(&mut Jbl { link, level, queue: VecDeque::new() }, &device(0x0ecb, pid, &[(0xff12, 1, 1)]));
    assert_eq!(ask(0x2125, 0xff, 0x03), ok(50, false), "three bars of six");
    assert_eq!(ask(0x2127, 0x80, 0xdc), ok(92, true), "92 %, charging");
    assert_eq!(ask(0x2127, 0x80, 0x04), ok(4, false), "this model speaks percent");
    assert_eq!(ask(0x2125, 0x7f, 0x05), off("headset"));
    let cable = family(0x0ecb, 0x2126, "tabled");
    assert_eq!((cable.key.as_str(), cable.cable), ("family:JBL Quantum 650 Wireless", Some(true)));
}

#[test]
fn jbl_quantum_610_takes_only_the_report_it_asked_for() {
    let d = device(0x0ecb, 0x205c, &[(0xff13, 1, 1)]);
    let mut on = Features(|id| if id == 0x68 { vec![0x68, 1] } else { vec![0x49, 0x5a] });
    assert_eq!(tabled::read_battery(&mut on, &d), level(90));
    assert_eq!(tabled::read_battery(&mut Features(|_| vec![0x68, 0]), &d), off("headset"));
}

#[test]
fn astro_a50_gen_3_72_only_after_the_base_refused_7c_also_without_report_ids() {
    let base = |link: u8, unnumbered: bool| {
        move |q: &[u8]| {
            if unnumbered && q[0] != 0 {
                return refuse();
            }
            vec![bytes(match if unnumbered { q[2] } else { q[1] } {
                0x54 => return vec![bytes(&[2, 2, 1, link])],
                0x7c => &[2, 1, 5, 0x48, 0x49],
                _ => &[2, 2, 16, 2, 1, 5, 0, 2, 2, 5, 0, 2, 3, 5, 0, 2, 4, 0xc3, 0],
            })]
        }
    };
    let page = (0xff32, 0x74, 1);
    let (reading, sent) = setup(0x9886, 0x0015, page, base(2, false));
    assert_eq!(reading, ok(67, true));
    assert_eq!(sent.iter().map(|s| s[1]).collect::<Vec<_>>(), [0x54, 0x7c, 0x72]);
    assert_eq!(read(0x9886, 0x0015, page, base(2, true)), ok(67, true));
    assert_eq!(read(0x9886, 0x0015, page, base(0, false)), off("headset"));
    // a Gen 4 is never sent the 72
    let (reading, sent) = setup(0x9886, 0x002d, page, |q| vec![bytes(if q[1] == 0x54 { &[2, 2, 1, 2] } else { &[2, 2, 1, 0x50] })]);
    assert_eq!(reading, ok(80, false));
    assert!(!sent.iter().any(|s| s[1] == 0x72));
}

#[test]
fn poly_bt700_epos_h3pro_and_jabra() {
    let (reading, sent) = setup(0x047f, 0x02e6, (0xffa2, 3, 1), |q| {
        if q[9] == 0x0a { vec![bytes(&[7, 1, 1, 0x10, 0x0a, 2, 0, 0, 3, 0x0a, 0x1a, 8, 11, 1, 0, 90])] } else { vec![] }
    });
    assert_eq!(reading, ok(80, true));
    assert!(sent.iter().all(|s| s.len() == 504));
    // the BTD 800's captured answer with the H3PRO's nodes
    let epos = |node: u8| move |_: &[u8]| vec![bytes(&[1, 0xeb, 0xfe, 1, 0, 1, 0, node, 0, 6, 0, 0xf8, 0, 0x12, 0, 3, 0, 0x64, 0])];
    assert_eq!(read(0x1395, 0x0303, (0xffff, 1, 1), epos(4)), level(100));
    assert_eq!(read(0x1395, 0x0101, (0xffff, 1, 1), epos(0)), level(100));
    let (reading, sent) = setup(0x0b0e, 0x1142, (0xff00, 1, 1), |q| vec![bytes(&[5, 0, q[1], q[3], 0xca, 0x12, 2, 0, 0x5e])]);
    assert_eq!(reading, ok(94, false));
    assert_eq!(sent[0][1], 1);
}

#[test]
fn kone_xp_air_link_check_first_syn_max_air_in_millivolts() {
    let xp = |linked: u8| {
        move |q: &[u8]| {
            vec![pad(&if q[2] == 0x44 { hx("06 01 44 08 11 02 01 28") } else { vec![6, 0, 0, 8, 9, 0, 0, 0, 0, 0, 0, 0, 0, linked] }, 30)]
        }
    };
    let page = (0xff03, 0xff00, 1);
    assert_eq!(read(0x10f5, 0x5017, page, xp(1)), ok(40, false));
    assert_eq!(read(0x10f5, 0x5017, page, xp(0)), off("mouse"));
    assert_eq!(read(0x1e7d, 0x2cb2, page, xp(1)), ok(40, true));
    let syn = read(0x1e7d, 0x3a3f, (0xff00, 1, 1), |_| vec![bytes(&[0x8a, 0x83, 6, 2, 5, 0, 0xd8, 0x0e, 0, 0, 1])]);
    assert_eq!(syn, Ok(Reading::new(60, true).with_voltage(3800)));
}

#[test]
fn sony_pulse_explore_the_lower_earbud_and_no_level_for_another_headset_on_the_adapter() {
    let adapter = |linked: u8, name: &'static str| {
        let mut port = Features(move |id| match id {
            0x82 => vec![0x82, linked],
            0xa0 => [&[0xa0], name.as_bytes()].concat(),
            _ => {
                let mut b0 = bytes(&[0xb0]);
                b0[55] = 0xae;
                b0
            }
        });
        tabled::read_battery(&mut port, &device(0x054c, 0x0ecc, &[(0xff01, 0x20, 1)]))
    };
    assert_eq!(adapter(1, "PULSE Explore"), level(67));
    assert_eq!(adapter(0, "PULSE Explore"), off("headset"));
    assert!(adapter(1, "PULSE Elite").unwrap_err().contains(" no battery level "));
}

#[test]
fn hator_headsets_both_link_layouts_and_the_acknowledgement_skipped() {
    let hator = |link: &'static [u8]| {
        move |q: &[u8]| {
            if q[1] == 0x07 {
                vec![bytes(link)]
            } else {
                vec![
                    bytes(&[0xce, 0xea, 0x80, 0, 6, 0, 0xff, 1, 2, 0xfc, 7]),
                    bytes(&[0xce, 0xea, 0x80, 0, 8, 0, 0xff, 1, 4, 7, 0xc6, 0, 0, 0xaa]),
                ]
            }
        }
    };
    let page = (0xff05, 1, 1);
    assert_eq!(read(0x379a, 0x6008, page, hator(&[0xce, 8, 0xaa, 0xcc, 0, 2, 1, 2, 2, 1, 0])), ok(70, true));
    assert_eq!(read(0x379a, 0x6608, page, hator(&[0xce, 9, 0xaa, 0xcc, 0, 2, 0, 1, 2, 2, 1])), ok(70, true));
    assert_eq!(read(0x379a, 0x6008, page, hator(&[0xce, 8, 0xaa, 0xcc, 0, 2, 1, 2, 2, 0, 0])), off("headset"));
    // HATOR's CRC (poly A001, from 0) over <length> <command> gives the two bytes in the link question
    assert_eq!(crc16_reflected(&[0x01, 0x02], 0, 0xa001).to_le_bytes(), [0x80, 0x51]);
}

fn crc16_reflected(data: &[u8], init: u16, poly: u16) -> u16 {
    data.iter().fold(init, |crc, &b| (0..8).fold(crc ^ u16::from(b), |c, _| if c & 1 != 0 { (c >> 1) ^ poly } else { c >> 1 }))
}

#[test]
fn akko_verge_s9_ultra_the_crc_bytes_of_the_owners_captures() {
    let (reading, sent) =
        setup(0x36eb, 0x1087, (0x0c, 1, 3), |q| vec![bytes(if q[1] == 0x10 { &[2, 0x10, 1, 0, 1] } else { &[2, 0x12, 1, 0, 0x3c] })]);
    assert_eq!(reading, level(60));
    for s in sent {
        assert_eq!(crc16_reflected(&s[..62], 0xffff, 0x8005).to_be_bytes(), s[62..]);
    }
}

#[test]
fn headsets_on_the_55_65_message_atk_n9_v2_iqunix_aula_a9_dark_project() {
    let page = (0xff90, 1, 1);
    let says = |a: u8, b: u8| move |_: &[u8]| vec![bytes(&[0x55, 0x65, a, b])];
    assert_eq!(read(0x373b, 0x1262, page, says(80, 3)), ok(80, true));
    assert_eq!(read(0x3869, 0x771a, page, says(55, 2)), ok(55, false));
    assert_eq!(read(0x3869, 0x771a, page, says(0xfe, 0)), off("headset"));
    assert_eq!(read(0x38a6, 0x001d, page, says(100, 4)), ok(100, true));
    let hs5 = |product: &str| table::find(&test_device(0x10d6, 0xb011, product, &[(0xff90, 1)]));
    assert_eq!(hs5("DP-HS-1015").unwrap().name, "Dark Project HS5 V2");
    assert!(hs5("HATOR Phoenix").is_none());
    let parsed = (hs5("DP-HS-1015").unwrap().steps[0].parse)(&hx("55 65 01 1c"), 0xb011, &table::Partial::default());
    assert_eq!(parsed, Some(table::Part::level(28)));
}

#[test]
fn hecate_edifier_ikf_vgn_siren_and_fractal_on_its_cable() {
    let ff02 = (0xff02, 2, 1);
    assert_eq!(read(0x35bb, 0xa239, ff02, |_| vec![frame("d0 35 bb 0a 00 01 55 00")]), ok(85, false));
    assert_eq!(read(0x35bb, 0xa221, ff02, |_| vec![frame("d0 35 bb 0a 00 03 50 46")]), ok(70, false));
    assert_eq!(read(0x35bb, 0xa221, ff02, |_| vec![frame("d0 35 bb 0a 00 01 d0 0a")]), ok(80, true), "only the left bud");
    assert_eq!(read(0x2d99, 0xe049, (0xff14, 1, 1), |_| vec![frame("2f bb ec d0 00 01 86 fe")]), level(35));
    let ikf = |_: &[u8]| vec![frame("03 55 80 00 05 00 ff 00 01 fe aa"), frame("03 55 80 00 08 00 ff 00 04 0c 5a 00 00 aa")];
    assert_eq!(read(0x38b1, 0x3411, (0xff00, 1, 1), ikf), level(90));
    assert_eq!(read(0x391d, 0x0003, (0x8c, 1, 1), |_| vec![pad(&[2, 0x0b, 1, 0, 6], 13)]), level(70));
    let mut scape = bytes(&[2, 0xf1, 0x21, 0]);
    (scape[15], scape[23]) = (64, 1);
    assert_eq!(read(0x36bc, 0x2001, (0xff00, 1, 1), move |_| vec![scape.clone()]), ok(64, true));
}

#[test]
fn wireless_microphones_the_lower_transmitter_off_when_neither_is_there() {
    let lark = |l: u8, r: u8| {
        let mut d = device(0x3547, 0x0407, &[(0xff00, 1, 0)]);
        d.channels[0].path = CString::new("hid#vid_3547&pid_0407&mi_00&col04#x").unwrap();
        tabled::read_battery(&mut Fake::new(move |_: &[u8]| vec![bytes(&[5, 3, 0xbb, 0xdd, 0x1f, 0, 6, l, r, 80, 55])]), &d)
    };
    assert_eq!(lark(1, 1), level(55));
    assert_eq!(lark(1, 0), level(80));
    let m2 = |l: u8, r: u8| move |_: &[u8]| vec![bytes(&[0x55, 0xbb, 0xdd, 0x10, 0x80, 0, 9, l, r, 40, 30])];
    assert_eq!(read(0x3547, 0x0007, (0xff90, 1, 1), m2(1, 0)), level(40));
    assert_eq!(read(0x3547, 0x0007, (0xff90, 1, 1), m2(0, 0)), off("headset"));
    let rode = |states: [u8; 2]| {
        move |q: &[u8]| {
            let state = states[usize::from(q[1] - 0x0b)];
            let mut f = bytes(&[0x0a, q[1], if state != 0 { 0x41 } else { 0x4e }]);
            f[25] = state;
            vec![f]
        }
    };
    assert_eq!(read(0x19f7, 0x002a, (0xff00, 1, 1), rode([90, 72])), level(72));
    assert_eq!(read(0x19f7, 0x002a, (0xff00, 1, 1), rode([90, 0])), level(90));
    assert_eq!(read(0x19f7, 0x002a, (0xff00, 1, 1), rode([0, 0])), off("headset"));
    let micro = |q: &[u8]| vec![bytes(&[2, 0x55, 0x41, if q[2] == 1 { 0x31 } else { 0 }, 2, 0, 0, 0, 0x23, 0, 66, 0, q[2]])];
    assert_eq!(read(0x19f7, 0x006a, (0xff00, 1, 0), micro), level(66));
}

#[test]
fn inphic_on_the_hs6219_receiver_the_old_level_of_a_mouse_that_is_off_is_not_taken() {
    let says = |last: u8| move |_: &[u8]| vec![pad(&[0x0e, 0x20, 0, 0, 0, 0, 0, 0, 0x64, last], 32)];
    assert_eq!(read(0x32c2, 0x0027, (0xff0f, 1, 1), says(0x8c)), ok(100, false));
    assert_eq!(read(0x32c2, 0x0027, (0xff0f, 1, 1), says(0x0c)), off("mouse"));
}

#[test]
fn attack_shark_cables_of_the_1d57_mice_and_the_373e_r6_r8_and_m5_ultra() {
    assert_eq!(beken::parse_frame(&[3, 0x08, 0x40, 3, 77], 0x2126), Some(Reading::new(77, true)));
    assert_eq!(beken::parse_frame(&[3, 0x85, 0x40, 1, 7], 0x2055), Some(Reading::new(70, false)));
    for pid in [0x2126, 0xfa61, 0x22d6] {
        assert_eq!(detect(&device(0x1d57, pid, &[(0x0a, 0, 1)])).map(|x| x.id()), Some("beken"), "{pid:04x}");
        assert_eq!(family(0x1d57, pid, "beken").cable, Some(true), "{pid:04x}");
    }
    for pid in [0x0022, 0x0046, 0x0050] {
        assert_eq!(detect(&device(0x373e, pid, &[(0xffff, 0, 1)])).map(|x| x.id()), Some("sinowealth"), "{pid:04x}");
    }
    let r8 = family(0x373e, 0x003a, "sinowealth");
    assert_eq!((r8.key.as_str(), r8.cable), ("family:Attack Shark R8", Some(true)));
}

#[test]
fn switch_pads_of_other_makers() {
    let pad_of = |vid, pid| detect(&device(vid, pid, &[(1, 5, 1)])).map(|x| x.id());
    for (vid, pid) in [(0x057e, 0x2017), (0x0e6f, 0x018c), (0x0f0d, 0x00f6)] {
        assert_eq!(pad_of(vid, pid), Some("nintendo"), "{vid:04x}:{pid:04x}");
    }
    assert_ne!(pad_of(0x0e6f, 0x2009), Some("nintendo"));
}

#[test]
fn turtle_beach_tunnel_a_gsi_text_split_over_replies() {
    use audeze::{parse_tunnel, tunnel_steps, Parsed, Tunnel};
    let replies = |text: &str| -> Vec<Vec<u8>> {
        text.as_bytes().chunks(40).map(|t| pad(&[&[7, t.len() as u8, 0], t].concat(), 62)).collect()
    };
    let gsi = |kvp: &str| replies(&format!("\x05\x5b..{{\"OR\":\"GSI\",\"KVP\":{{{kvp}}}}}"));
    let says = |reading| Some(Parsed::Level(reading));
    let whole = gsi(r#""220":"Stealth Pro II","230":"1","240":"85","250":"1""#);
    assert_eq!(parse_tunnel(&whole, true), says(Reading::new(85, true)));
    assert_eq!(parse_tunnel(&gsi(r#""230":"1","240":"100","250":"0""#), false), says(Reading::level(100)));
    assert_eq!(parse_tunnel(&gsi(r#""230":"0","240":"85""#), true), Some(Parsed::Off));
    assert_eq!(parse_tunnel(&replies(r#"{"OR":"Inf","KVP":{"240":"85"}}"#), true), None, "another document");
    let cut = pad(&[&[7, 60, 0], &br#"{"OR":"GSI","KVP":{"230":"1","240":"8"#[..]].concat(), 40);
    assert_eq!(parse_tunnel(&[cut], true), None, "cut in the middle of the number");
    // Swarm II's own requests, as captured (HaloBattery TurtleBeachProvider.Tables.cs)
    let hex = |kind, i: usize| tunnel_steps(kind)[i].report.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(hex(Tunnel::ProII, 0), "061800055a140002994801c04a0100000000000000610053496e66");
    assert_eq!(hex(Tunnel::ProII, 1), "061800055a14000299480144140400000000000000610053475349");
    assert_eq!(hex(Tunnel::Stealth700, 0), "060600055a02004299");
    assert_eq!(hex(Tunnel::Stealth700, 1), "060e00055a0a00029940010001b3475349");
    let (one, two) = (hex(Tunnel::Stealth600, 0), hex(Tunnel::Stealth600, 0));
    assert_ne!(one, two);
    assert!(one.starts_with("061600055a120002994801") && one.ends_with("b3475349") && one.len() == 50, "{one}");
    assert!(tunnel_steps(Tunnel::Stealth600)[0].set_output);
    assert_eq!(detect(&device(0x10f5, 0x2251, &[(0xff13, 1, 1)])).map(|x| x.id()), Some("audeze"));
    assert!(detect(&device(0x10f5, 0x2251, &[(0x0c, 1, 1)])).is_none());
    assert_eq!(family(0x10f5, 0x2253, "audeze").cable, Some(true));
}

#[test]
fn the_headsets_and_microphones_are_on_the_not_confirmed_list() {
    for id in [
        "0ecb:2125", "9886:0015", "047f:02e6", "1395:0303", "0b0e:1142", "10f5:5017", "10f5:2251", "054c:0ecc", "379a:6008", "36eb:1087",
        "373b:1262", "35bb:a239", "38b1:3411", "3547:0407", "19f7:002a", "32c2:0027", "1d57:2126", "373e:0022", "0f0d:00f6", "3329:4b1a",
    ] {
        assert!(asked_about(id), "{id}");
    }
}

// ---- test/devices-30e.test.js: Razer controllers (razer.rs), keyboards on their cables and dongles, and mice (upgrade-electron 584ef59) ----

const VIA: Coll = (0xff60, 0x61, 1);

/// `read` for a device with several collections, or one that sends by itself (`stream`).
fn read_on(vendor_id: u16, product_id: u16, channels: &[Coll], stream: &[&[u8]], answer: impl Fn(&[u8]) -> Vec<Vec<u8>>) -> Res<Reading> {
    let d = device(vendor_id, product_id, channels);
    assert_eq!(detect(&d).map(|x| x.id()), Some("tabled"), "{vendor_id:04x}:{product_id:04x}");
    let mut port = Fake::new(answer);
    port.queue.extend(stream.iter().map(|f| f.to_vec()));
    tabled::read_battery(&mut port, &d)
}

/// A 64-byte frame with these bytes set.
fn with(set: &[(usize, u8)]) -> Vec<u8> {
    let mut f = vec![0; 64];
    for &(at, value) in set {
        f[at] = value;
    }
    f
}

#[test]
fn ajazz_keyboards_on_their_cable_one_long_packet_or_two_short_ones() {
    let info = |level: u8, charging: u8| with(&[(0, 0x55), (1, 0x10), (25, level), (26, charging)]);
    assert_eq!(read(0x0c45, 0x8039, (0xff68, 0x61, 1), |q| if q[3] == 0x30 { vec![info(83, 1)] } else { vec![] }), ok(83, true));
    let short = |q: &[u8]| {
        if q.len() > 33 {
            return refuse();
        }
        let mut f = info(40, 0);
        f.truncate(32);
        f[3] = q[4];
        vec![f]
    };
    assert_eq!(read(0x0c45, 0x8049, VIA, short), ok(40, false));
    let cable = family(0x0c45, 0x8009, "tabled");
    assert_eq!((cable.key.as_str(), cable.cable, cable.many_models), ("family:AULA keyboards (SONiX)", Some(true), true));
    assert_eq!(family(0x0c45, 0xfefa, "tabled").key, "family:AULA keyboards (SONiX)");
}

#[test]
fn ajazz_sonix_mice_a0_and_the_push() {
    assert_eq!(read(0x0c45, 0xfef8, VIA, |_| vec![with(&[(0, 0x55), (1, 0xa0), (24, 2), (25, 66)])]), ok(66, false));
    assert_eq!(read(0x0c45, 0xfb00, VIA, |_| vec![bytes(&[0x55, 0xfb, 2, 1, 71])]), ok(71, true));
}

#[test]
fn by_tech_keyboards_of_vgn_and_atk_take_the_v98pro_v4_question() {
    let kb = |q: &[u8]| if q[..2] == [9, 0x87] { vec![bytes(&[9, 0x87, 0, 0, 1, 0, 2, 55, 0x10])] } else { vec![] };
    for (vid, pid) in [(0x391d, 0x2a06), (0x391d, 0x2a08), (0x373b, 0x124b), (0x391d, 0x2015), (0x373b, 0x1247), (0x391d, 0x2a03)] {
        assert_eq!(read(vid, pid, VIA, kb), ok(55, true), "{pid:04x}");
    }
}

#[test]
fn vgn_mice_on_by_techs_sdk_hello_status_push() {
    let vgn = |status: [u8; 7]| {
        move |q: &[u8]| vec![if q[1] == 0xfd { vec![8, 0xfd, 0, 1, 2, 3, 4, 5, 6, 1, 0, 0, 0x20, 0] } else { [&status[..], &[0x80 | 61, 0]].concat() }]
    };
    let ff04 = (0xff04, 1, 1);
    let (reading, sent) = setup(0x391d, 0x1a2e, ff04, vgn([8, 2, 0, 0, 4, 1, 1]));
    assert_eq!(reading, ok(61, true));
    assert_eq!(sent, [vec![8, 0xfd, 0, 0xfa], vec![8, 2, 0, 0, 0, 0xf5]]);
    assert_eq!(read(0x391d, 0x1a4a, ff04, vgn([8, 2, 0, 0, 4, 1, 0])), off("mouse"));
    assert_eq!(read(0x391d, 0x1a44, ff04, vgn([8, 0x29, 5, 0, 2, 44, 0])), ok(44, false));
    assert_eq!(family(0x391d, 0x1033, "tabled").key, family(0x391d, 0x1a2e, "tabled").key);
}

#[test]
fn atk_yogo_75_and_the_hfd_keyboards() {
    let yogo = |q: &[u8]| {
        vec![pad(if q[2] == 0x10 { &[0xaa, 0x10, 0, 0, 0, 1, 0, 0] } else { &[0xaa, 0x30, 0, 0, 0, 2, 0, 0, 78, 2] }, 32)]
    };
    assert_eq!(read(0x373b, 0x1200, VIA, yogo), ok(78, true));
    assert_eq!(read(0x373b, 0x119c, VIA, yogo), ok(78, true));
    let hfd = |linked: u8| move |q: &[u8]| vec![pad(&if q[1] == 0xaa { vec![0x55, 0xfd, linked] } else { vec![2, 0x96, 0x24, 90, 0] }, 32)];
    assert_eq!(read(0x373b, 0x111f, VIA, hfd(1)), ok(90, false));
    assert_eq!(read(0x373b, 0x114e, VIA, hfd(2)), off("keyboard"));
    let wired = |q: &[u8]| if q[1] == 0x02 { vec![pad(&[2, 0x96, 0x24, 90, 1], 32)] } else { vec![] };
    assert_eq!(read(0x373b, 0x1151, VIA, wired), ok(90, true));
}

#[test]
fn madlions_on_the_cable_the_link_byte_is_not_looked_at() {
    let d = device(0x373b, 0x100d, &[(0xff10, 1, 1)]);
    assert_eq!(detect(&d).map(|x| x.id()), Some("atkHoltek"));
    let answer = |q: &[u8]| if q[1] == 0x82 { vec![vec![0x82, 0, 0, 0, 0, 0, 0, 0, 0x80 | 70, 0]] } else { vec![] };
    assert_eq!(atk_holtek::read(&mut Fake::new(answer), &d), ok(70, true));
}

#[test]
fn pmo_keyboards_on_their_cable_wob_rainy75_v2() {
    let (reading, sent) = setup(0x36b0, 0x3009, VIA, |q| vec![bytes(&[0xaa, q[2], 0, 0, q[5], 0, 0, 0x55, 64, 0])]);
    assert_eq!(reading, ok(64, true));
    let sent: Vec<&[u8]> = sent.iter().map(|q| &q[1..6]).collect();
    assert_eq!(sent, [[0xaa, 0x10, 0, 0, 0x38], [0xaa, 0x30, 0, 0, 0x18], [0xaa, 0x11, 0, 0, 0x38]]);
    let rainy = |state: u8| read_on(0x36b0, 0x3071, &[VIA], &[&[0xbe, 0xbb, 6, 52, state, 0xed]], |_| vec![]);
    assert_eq!(rainy(0), ok(52, false));
    assert_eq!(rainy(1), ok(52, false), "full");
    assert_eq!(rainy(2), ok(52, true));
}

#[test]
fn lofree_hyzen_is_not_taken_for_an_akko() {
    let hyzen = |there: u8| {
        move |q: &[u8]| match q[3] {
            0xaa => vec![bytes(&[4, 0, 0, 0xaa, 0, 0, 0, 0, there])],
            0x1a => vec![bytes(&[4, 0, 0, 0x1a, 0, 0, 0, 0, 88])],
            _ => vec![],
        }
    };
    let ff1c = (0xff1c, 0x92, 1); // `read` checks that the table reads it
    assert_eq!(read(0x388d, 0x0025, ff1c, hyzen(1)), level(88));
    assert_eq!(read(0x388d, 0x0025, ff1c, hyzen(0)), off("keyboard"));
    assert_eq!(read(0x388d, 0x0024, ff1c, hyzen(0)), ok(88, true));
}

#[test]
fn havit_ms966wb_02_at_byte_32_fe_and_ff_are_sleep() {
    let havit = |pid: u16, reply: [u8; 10]| {
        let d = device(0x320f, pid, &[(0xff1c, 0x92, 1)]);
        assert_eq!(detect(&d).map(|x| x.id()), Some("akko"));
        akko::read_with(&d, 0, |request, _| {
            let mine = request.get(32) == Some(&2);
            assert!(!mine || request.len() == 64);
            mine.then(|| akko::parser(request)(&bytes(&reply))).flatten().ok_or_else(|| "timeout waiting for battery response".into())
        })
    };
    assert_eq!(havit(0x2261, [4, 0, 0, 0x1a, 0, 0, 0, 0, 47, 1]), ok(47, true));
    assert_eq!(havit(0x2261, [4, 0, 0, 0xfe, 0, 0, 0, 0, 0, 0]), off("mouse"));
    assert_eq!(havit(0x222e, [4, 0, 0, 0x1a, 0, 0, 0, 0xff, 0, 0]), off("mouse"));
}

#[test]
fn nuphy_frames_the_xor_key_of_the_dongles_the_wh80_block() {
    let plain = (1, 0, 1);
    let sum = |mut f: Vec<u8>| {
        f[3] = f[4..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        f
    };
    let rk = |q: &[u8]| {
        if q[2] == 5 && q[6] != 0x60 {
            return vec![]; // mode 1 is at 60
        }
        let mut f = vec![0x5a; 64]; // key 5A at 2
        (f[0], f[1], f[4], f[5], f[6], f[7]) = (0xaa, q[2], q[5], q[6], q[7], 0);
        f[8] = 0x5a ^ if q[2] == 4 { 1 } else { 0x80 | 73 };
        vec![sum(f)]
    };
    assert_eq!(read(0x19f5, 0x8f0b, plain, rk), ok(73, true));
    let block = sum(with(&[(0, 0xaa), (1, 5), (4, 0x36), (5, 0x40), (40, 91)]));
    assert_eq!(read(0x19f5, 0x8f01, plain, |q| if q[4] == 0x76 { vec![block.clone()] } else { vec![] }), level(91));
}

/// A receiver whose feature report has one length Windows takes (`None`: any).
struct OneLength {
    takes: Option<usize>,
    asked: Vec<usize>,
}

impl HidPort for OneLength {
    fn acquire(&mut self, _path: &CStr) -> Res<()> {
        Ok(())
    }
    fn read(&mut self, _path: &CStr, _timeout_ms: i32) -> Res<Vec<u8>> {
        Ok(vec![])
    }
    fn read_queued(&mut self, _path: &CStr) -> Res<Vec<Vec<u8>>> {
        Ok(vec![])
    }
    fn write(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<usize> {
        panic!("asked with feature reports only")
    }
    fn get_feature_report(&mut self, _path: &CStr, _report_id: u8, length: usize) -> Res<Vec<u8>> {
        self.asked.push(length);
        if self.takes.is_some_and(|l| l != length) {
            return Err(crate::hid::ERR_GET_FEATURE.into());
        }
        Ok(vec![0x51, 6, 1, 0, 0x34, 0x34, 0x33, 0xd0, 0, 0, 0, 81, 1, 0, 0, 0, 0, 0, 0, 0, 0])
    }
    fn send_feature_report(&mut self, _path: &CStr, _bytes: &[u8]) -> Res<()> {
        Ok(())
    }
}

#[test]
fn keychron_1001_byte_report_first_then_the_short_one_and_a_mouse_next_to_the_nape_pro() {
    let link = device(0x3434, 0xd030, &[(0x8c, 1, 1)]);
    let mut any = OneLength { takes: None, asked: vec![] };
    assert_eq!(tabled::read_battery(&mut any, &link), ok(81, true));
    assert_eq!(any.asked, [1001]);
    let mut short = OneLength { takes: Some(21), asked: vec![] };
    assert_eq!(tabled::read_battery(&mut short, &link), ok(81, true));
    assert_eq!(short.asked, [1001, 65, 21]);
    assert_eq!(family(0x3434, 0xd033, "tabled").key, family(0x3434, 0xd030, "tabled").key);
    let mouse = |q: &[u8]| if q[0] == 0xb3 { vec![with(&[(0, 0xb4), (1, 6), (20, 57)])] } else { vec![] };
    assert_eq!(read_on(0x3434, 0xd026, &[VIA, (0xffc1, 1, 1)], &[], mouse), ok(57, false));
    assert_eq!(read(0x362d, 0xd033, (0xffc1, 1, 1), mouse), ok(57, false));
    // a Nape Pro that is paired but off, or linked but asleep, doesn't get that mouse's level
    for linked in [0, 1] {
        let nape = |q: &[u8]| if q[1] == 0xb2 { vec![bytes(&[0xb2, 0, 0x34, 0x34, 0x40, 0x04, linked])] } else { mouse(q) };
        assert_eq!(read_on(0x3434, 0xd026, &[VIA, (0xffc1, 1, 1)], &[], nape), off("mouse"), "{linked}");
    }
}

#[test]
fn aula_f68_on_its_cable_and_attack_shark_x3_air() {
    let f68 = |q: &[u8]| if q[..2] == [6, 0x87] && q.len() == 520 { vec![pad(&[6, 0x87, 0, 0, 1, 0, 2, 0, 77, 0x10], 520)] } else { vec![] };
    assert_eq!(read(0x258a, 0x019d, (0xff00, 1, 1), f68), ok(77, true));
    let shark = |pid, frame: &[u8]| read_on(0x1a86, pid, &[(0xff01, 1, 1)], &[frame], |_| vec![]);
    assert_eq!(shark(0xfa60, &[3, 0x53, 0x40, 3, 68]), ok(68, true));
    assert_eq!(shark(0xfab1, &[3, 0x10, 0x40, 3, 68]), Err(tabled::WAITING.into()), "another model byte");
}

#[test]
fn the_part_5_devices_are_on_the_not_confirmed_list() {
    for id in [
        "1532:0a4c", "0c45:8009", "0c45:fef8", "391d:2a06", "391d:1a2e", "373b:124b", "373b:111f", "36b0:3009", "36b0:3071", "388d:0025",
        "258a:019d", "258a:0233", "1a86:fa60", "19f5:8f0b", "3434:d033", "362d:d041", "3537:1050", "3837:401b", "320f:2261", "39a5:3d22",
    ] {
        assert!(asked_about(id), "{id}");
    }
    assert_eq!(entry(0x3434, 0xd077).name, "Keychron 4K mouse (cable)");
}

#[test]
fn dareu_ek75_pro_report_id_0_refused_then_0a() {
    let tg = |q: &[u8]| if q[0] == 0x0a { vec![pad(&[0x0a, 2, 4, 7, 0x80, 0, 0, 1, 55, 100], 65)] } else { refuse() };
    assert_eq!(read(0x260d, 0x0042, (0x0c, 1, 1), tg), ok(55, true));
}

#[test]
fn silent_devices_with_many_collections_give_up_inside_the_12_s_a_read_may_take() {
    let pages = [0xff68, 0xff80, 0xff60, 0xff00, 0xff01, 0xff1b].map(|page| (page, 0x61, 1));
    let xpanel = [(0xff00, 1, 1), (0xff00, 2, 1)];
    std::thread::scope(|threads| {
        for (vid, pid, channels) in [(0x0c45, 0x8009, &pages[..]), (0x0c45, 0xfef8, &pages), (0x361d, 0x0310, &xpanel), (0x361d, 0x0300, &xpanel)] {
            threads.spawn(move || {
                let start = std::time::Instant::now();
                assert!(read_on(vid, pid, channels, &[], |_| vec![]).is_err());
                assert!(start.elapsed().as_secs() < 11, "{pid:04x}: {:?}", start.elapsed());
            });
        }
    });
}

#[test]
fn corsair_void_v2_a_refused_charging_question_after_the_level_is_not_off() {
    let answer = |q: &[u8]| {
        let from = u8::from(q[1] == 0x09);
        vec![bytes(&if q[3] == 0x0f { [1, from, 2, 0, 0x20, 0x03] } else { [1, from, 2, if q[3] == 0x10 { 5 } else { 0 }, 0, 0] })]
    };
    assert_eq!(read(0x1b1c, 0x2a08, FF42, answer), level(80));
}

// ---- test/devices-30f.test.js: what an independent review found, one test for each fix (upgrade-electron 91ad1cf).
// The Stealth 600 Gen 3 and the AW920H are in audeze.rs. ----

#[test]
fn beitong_5146_answers_one_question_in_five_it_is_asked_again_inside_the_same_read() {
    let count = std::cell::Cell::new(0);
    let (reading, sent) = setup(0x20bc, 0x5146, (0x00ff, 3, 1), |_| {
        count.set(count.get() + 1);
        if count.get() % 5 == 0 { vec![bytes(&[2, 0x15, 84, 0, 1])] } else { vec![] }
    });
    assert_eq!(reading, ok(84, true));
    assert_eq!(sent.len(), 5);
}

#[test]
fn vanguard_air_99_on_its_cable_an_error_for_session_0_leads_to_session_1() {
    let answer = |q: &[u8]| {
        vec![bytes(&match (q[3], q[5]) {
            (0, _) => [0, 0, 0, 2, 3, 0, 0],
            (_, 0x0f) => [0, 0, 1, 2, 0, 0x20, 0x03],
            _ => [0, 0, 1, 2, 0, 1, 0],
        })]
    };
    assert_eq!(read(0x1b1c, 0x2b21, FF42, answer), ok(80, true));
}

#[test]
fn inzone_mouse_a_off_by_its_link() {
    let inzone = |link: u8| move |q: &[u8]| vec![bytes(&[0xa0, q[2], 0, 1, if q[2] == 3 { link } else { 2 }])];
    assert_eq!(read(0x054c, 0x0faf, (0xff90, 0xff00, 1), inzone(0xdd)), off("mouse"));
    assert_eq!(read(0x054c, 0x0faf, (0xff90, 0xff00, 1), inzone(0xcc)).map(|r| r.capacity), Ok(65));
}

#[test]
fn lofree_hyzen_the_conversation_is_ended_for_a_keyboard_that_is_off_too() {
    let (reading, sent) = setup(0x388d, 0x0025, (0xff1c, 0x92, 1), |q| vec![pad(&[4, 0, 0, q[3]], 32)]);
    assert_eq!(reading, off("keyboard"));
    assert_eq!(sent.iter().map(|q| q[3]).collect::<Vec<_>>(), [1, 0xaa, 2]);
}

#[test]
fn sonix_receivers_with_64_byte_reports_get_the_one_long_packet() {
    for pid in [0xfefa, 0xfefe] {
        let (reading, sent) =
            setup(0x0c45, pid, (0xff68, 0x61, 1), |q| if q[4] == 0x30 || q[3] == 0x30 { vec![with(&[(0, 0x55), (1, 0x10), (2, 0x30), (25, 71)])] } else { vec![] });
        assert_eq!(reading, ok(71, false), "{pid:04x}");
        assert_eq!(sent.len(), 1, "the short packets aren't needed any more");
    }
    // 32-byte reports: Windows refuses the long one
    let short = |q: &[u8]| {
        if q.len() > 33 {
            return refuse();
        }
        let mut f = with(&[(0, 0x55), (1, 0x10), (25, 40)]);
        f.truncate(32);
        f[3] = q[4];
        vec![f]
    };
    assert_eq!(read(0x0c45, 0xfefa, (0xff68, 0x61, 1), short), ok(40, false));
}

#[test]
fn other_lenovo_devices_on_ff1c_keep_the_general_questions() {
    let d = device(0x17ef, 0x6000, &[(0xff1c, 0x92, 1)]);
    assert_eq!(detect(&d).map(|x| x.id()), Some("akko"));
    let mut sent = Vec::new();
    let reading = akko::read_with(&d, 0, |request, _| {
        sent.push(request[1]);
        Err("timeout waiting for battery response".into())
    });
    assert!(reading.is_err());
    assert!(!sent.is_empty() && sent.iter().all(|q| ![0x32, 0x52].contains(q)), "{sent:02x?}");
}

#[test]
fn cables_many_models_share_and_vgn_mice_and_keyboards_are_kept_apart() {
    use crate::cable::{belongs_to_card, cable_members};
    let card = |vid: u16, pid: u16, driver: &str| {
        let mut c = crate::card::Card::new(&format!("{vid}:{pid}:"));
        c.driver_id = Some(driver.into());
        c
    };
    let live = [(test_device(0x391d, 0x1028, "", &[]), Some("gearhub"))];
    let keyboard = card(0x391d, 0x2a05, "gearhub");
    assert!(cable_members(&keyboard, std::slice::from_ref(&keyboard), &live).is_empty());
    let mouse = card(0x391d, 0x1a04, "gearhub");
    assert_eq!(cable_members(&mouse, std::slice::from_ref(&mouse), &live).len(), 1);
    // another wired keyboard can still be added, and its being there doesn't put this one on a cable
    let aula = card(0x0c45, 0xfefc, "tabled");
    assert!(!belongs_to_card(0x0c45, 0x8009, "", Some("tabled"), std::slice::from_ref(&aula)));
    let live = [(test_device(0x0c45, 0x8009, "", &[]), Some("tabled"))];
    let members = cable_members(&aula, std::slice::from_ref(&aula), &live);
    assert_eq!(members.len(), 1, "its level is still read there");
    assert!(!members[0].family.plugged_in());
    assert!(family(0x258a, 0x019d, "tabled").many_models);
}

#[test]
fn gamepower_ultima_is_asked_on_its_only_vendor_channel_as_its_own_software_does() {
    let d = device(0x0600, 0x036c, &[(0x000c, 1, 3), (0xff02, 2, 3)]); // the owner's scan
    assert_eq!(detect(&d).map(|x| x.id()), Some("tabled"));
    let ask = |answer: [u8; 4]| {
        read(0x0600, 0x036c, (0xff02, 2, 3), move |q: &[u8]| {
            assert_eq!((q.len(), &q[..4]), (64, &[0x55, 0x65, 0x01, 0x00][..]));
            vec![answer.to_vec()]
        })
    };
    assert_eq!(ask([0x55, 0x65, 80, 2]), ok(80, false));
    assert_eq!(ask([0x55, 0x65, 80, 3]), ok(80, true));
    let gone = ask([0x55, 0x0a, 0, 0]);
    assert!(gone.is_err());
    assert_eq!(ask([0x55, 0x65, 0, 0x1a]), gone, "no level yet: the same off as the headset gone");
    assert_ne!(ask([0x55, 0x6f, 1, 0]), gone, "its other answers aren't a level");
    assert!(ask([0x55, 0x6f, 1, 0]).is_err());
    assert!(crate::unconfirmed::IDS.contains(&"0600:036c"));
}

// ---- test/check-1225.test.js: Pwnage mice (#629), Keychron's 8K mice (upgrade-electron 00ad686) ----

#[test]
fn pwnage_the_question_goes_to_the_ffff_collection_without_a_usage() {
    // the channels of #629's scan
    let scan: [Coll; 4] = [(1, 6, 0), (0xffff, 1, 1), (0xffff, 0, 1), (0xffa0, 1, 1)];
    let ask = |id: u16, reply: &[u8]| {
        let d = device(0x3662, id, &scan);
        let rules = super::table::find(&d).unwrap().channel.as_deref();
        assert_eq!(tabled::channels_for(&d, rules).iter().map(|c| c.path_str()).collect::<Vec<_>>(), ["30-2"], "not FFFF:0001");
        assert_eq!(detect(&d).map(|x| x.id()), Some("tabled"));
        let mut port = Fake::new(|_: &[u8]| vec![pad(&[&[0], reply].concat(), 65)]);
        let reading = tabled::read_battery(&mut port, &d);
        assert_eq!(port.sent[0], pad(&[0, 0, 0, 2, 2, 0, 0x83], 65));
        reading
    };
    assert_eq!(ask(0x2006, &[0xa1, 0, 2, 2, 0, 0x83, 0, 0x58]), ok(88, false));
    assert_eq!(ask(0x2005, &[0xa1, 0, 2, 2, 0, 0x83, 1, 0x49]), ok(73, true));
    assert!(ask(0x2006, &[0xa0, 0, 2, 2, 0, 0x83, 0, 0]).is_err());
}

#[test]
fn pwnage_every_mouse_of_its_hub_is_unconfirmed_and_one_card_with_its_cable() {
    for (dongle, cable) in [(0x2002, 0x2001), (0x2004, 0x2003), (0x2006, 0x2005), (0x2008, 0x2007), (0x200a, 0x200b), (0x2012, 0x2011)] {
        let (driver, channel) = if dongle == 0x2012 { ("kysona", (0xff02, 2, 1)) } else { ("tabled", (0xffff, 0, 1)) };
        for id in [dongle, cable] {
            assert_eq!(detect(&device(0x3662, id, &[channel])).map(|x| x.id()), Some(driver), "{id:04x}");
            assert!(asked_about(&format!("3662:{id:04x}")), "{id:04x}");
        }
        let (on_dongle, on_cable) = (family(0x3662, dongle, driver), family(0x3662, cable, driver));
        assert_eq!(on_dongle.key, on_cable.key);
        assert!(on_dongle.cable != Some(true) && on_cable.cable == Some(true), "{cable:04x}");
    }
    let symm = [0x08, 0x04, 0, 0, 0, 0x02, 0x28, 0, 0x0e, 0xce, 0, 0, 0, 0, 0, 0, 0x43];
    assert_eq!(kysona::parse_frame(&symm, false).map(|r| (r.capacity, r.charging)), Some((40, Some(false))), "the captured answer");
}

#[test]
fn keychrons_8k_question_also_goes_to_the_other_mice_its_launcher_asks_that_way() {
    for (vendor, id) in [(0x3434, 0xd06e), (0x3434, 0xd091), (0x362d, 0xd034), (0x362d, 0xd050), (0x362d, 0xd046)] {
        let answer = |q: &[u8]| {
            assert_eq!(q[..2], [0xb3, 0x06]);
            vec![with(&[(0, 0xb4), (1, 6), (20, 0x80 | 64)])]
        };
        assert_eq!(read_on(vendor, id, &[(1, 2, 0), (0xffc1, 1, 1)], &[], answer), ok(64, true));
        assert!(asked_about(&format!("{vendor:04x}:{id:04x}")));
    }
    assert!(detect(&device(0x3434, 0xd06e, &[(1, 2, 0)])).is_none());
}

// test/check-1227.test.js 'Shinetek keyboards: AA 55 CC 33 0E on FF02, with the frames their owners recorded'
#[test]
fn shinetek_keyboards_aa_55_cc_33_0e_on_ff02_with_their_owners_frames() {
    // the receiver's collections, as an owner's report lists them
    let scan: [Coll; 3] = [(0xff02, 2, 0), (1, 6, 1), (0xff01, 0xff01, 3)];
    let ask = |id: u16, text: &str| {
        read_on(0x1a2c, id, &scan, &[], |q| {
            assert_eq!(q, pad(&[0, 0xaa, 0x55, 0xcc, 0x33, 0x0e], 65));
            vec![frame(text)]
        })
    };
    assert_eq!(ask(0x8fff, "aa 55 cc 33 0e 42 01 00"), level(66), "AK820 Max Plus");
    assert_eq!(ask(0x8fff, "aa 55 cc 33 0e 4e 01"), level(78), "LANGTU T98");
    assert_eq!(ask(0x8fff, "aa 55 cc 33 0e 57 01 01"), ok(87, true));
    assert_eq!(ask(0x8fff, "aa 55 cc 33 0e 42 00"), off("keyboard"), "no keyboard behind the receiver");
    assert_eq!(ask(0xa036, "aa 55 cc 33 0e 64 03 00"), level(100), "on its cable");
    let silent: Res<Reading> = Err("keyboard is not answering".into());
    assert_eq!(ask(0x8fff, "aa 55 cc 33 0e ff 01"), silent, "the cable going in");
    assert_eq!(ask(0x8fff, "aa 55 cc 33 0f 42 01"), silent, "another command's answer");
    // our own question read back; silence on a cable keeps the timeout's own words (read_entry)
    assert_eq!(ask(0xa036, "aa 55 cc 33 0e"), Err("timeout waiting for battery response".into()));
}

// test/check-1227.test.js 'Shinetek: the ids are not confirmed, and 7fff and 9fff are not claimed (#374, #647)'
#[test]
fn shinetek_ids_are_unconfirmed_and_7fff_and_9fff_are_not_claimed() {
    let on = |id| device(0x1a2c, id, &[(0xff02, 2, 0)]);
    for id in [0x8fff, 0xa034, 0xa036, 0xa128, 0xa143, 0xa206, 0xa207, 0xa208] {
        assert_eq!(detect(&on(id)).map(|x| x.id()), Some("tabled"), "{id:04x}");
        assert!(asked_about(&format!("1a2c:{id:04x}")), "{id:04x}");
    }
    assert!(detect(&on(0x7fff)).is_none() && detect(&on(0x9fff)).is_none());
}

// test/check-1227.test.js 'Shinetek: a keyboard on its cable joins the receiver's card, but can still be added by itself'
#[test]
fn a_shinetek_keyboard_on_its_cable_joins_the_receivers_card_but_can_still_be_added() {
    let mut card = crate::card::Card::new(&format!("{}:{}:", 0x1a2c, 0x8fff));
    card.driver_id = Some("tabled".into());
    let cards = [card];
    let live = [(test_device(0x1a2c, 0xa036, "", &[]), Some("tabled"))];
    let members: Vec<u16> = crate::cable::cable_members(&cards[0], &cards, &live).iter().map(|m| m.device.product_id).collect();
    assert_eq!(members, [0xa036]);
    assert!(!crate::cable::belongs_to_card(0x1a2c, 0xa036, "", Some("tabled"), &cards));
}
