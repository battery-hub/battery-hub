//! 2.4G mice on HS6209-chip receivers, all with the vendor collection 0xFFB5/0x0001 and 8-byte
//! report B5, ported from src/main/hid/drivers/hs6209.js (upgrade-electron 028c888):
//! 1EA7:0064 / 0066 / 0169 (issues #48, #447, #457, #395, #399) and 0067 (#588: the same five
//! collections as 32C2:0066, no reading seen from one yet), 32C2:0018 / 0064 / 0066 (#64,
//! #47), Trust GXT 929 HELOX 145F:0326 (#302), UGREEN 2B89:0043 (#238).
//!
//! Command 01 asks for the mouse's status: B5 01 00 00 00 00 00 00 -> B5 01 01 <percent> ..
//! Two projects read it on real hardware: minghao680/mouse-battery-tray (Inphic M1 on 1ea7:0064,
//! which answers only when the request goes out with HidD_SetOutputReport) and
//! ksanjeev284/acer-popgo-companion (Acer PopGo on 32c2:0066, where a plain write works). Neither
//! has a charging flag, and PopGo notes the firmware percent can stay unchanged for a long time.
//! Bytes after the percent are left from an earlier packet.
//!
//! The receiver's own heartbeat B5 67 .. and register 0x94 (asked with B5 05) end in a link flag:
//! 0 when the mouse is off. It isn't a level (Raigor III status-page dumps, ferloom issue #904,
//! keep it at 0x40 from nearly empty to full), so it only tells "off" apart from "not answering".
//!
//! The JS ran output-report.ps1 for the control transfer while it listened; here, as in compx.rs,
//! `send_output_report` goes out first and the listening runs from when it is out.

use std::ffi::CStr;
use std::time::{Duration, Instant};

use super::kysona::HidIo;
use super::Driver;
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

pub struct Hs6209;

pub const PRODUCTS: [(u16, &[u16]); 4] =
    [(0x1ea7, &[0x0064, 0x0066, 0x0067, 0x0169]), (0x32c2, &[0x0012, 0x0018, 0x0064, 0x0066]), (0x145f, &[0x0326]), (0x2b89, &[0x0043])];
const STATUS: [u8; 8] = [0xb5, 0x01, 0, 0, 0, 0, 0, 0];
const REGISTERS: [u8; 8] = [0xb5, 0x05, 0, 0, 0, 0, 0, 0];
const PLAIN_MS: u64 = 1500;
const CONTROL_MS: u64 = 2000;
const LINK_MS: u64 = 800;
const REPOKE_MS: u64 = 500;
const READ_SLICE_MS: i32 = 100;

fn channel_of(d: &LogicalDevice) -> Option<&Channel> {
    // JS `c.usage === undefined || c.usage === 0x01`: a collection always has a usage here.
    d.channels.iter().find(|c| c.usage_page == 0xffb5 && c.usage == 0x01)
}

pub fn matches(d: &LogicalDevice) -> bool {
    PRODUCTS.iter().any(|(v, ps)| *v == d.vendor_id && ps.contains(&d.product_id)) && channel_of(d).is_some()
}

/// What a frame says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parsed {
    /// A status answer.
    Level(Reading),
    /// The heartbeat's or register 0x94's link flag (0 = the mouse is off).
    Link(u8),
}

/// A status answer, the link flag of the heartbeat or register 0x94, or `None` for anything else.
pub fn parse_frame(f: &[u8]) -> Option<Parsed> {
    if f.len() < 4 || f[0] != 0xb5 {
        return None;
    }
    if f[1] == 0x01 {
        let level = f[3] & 0x7f;
        return (1..=100).contains(&level).then(|| Parsed::Level(Reading::level(level))); // nothing in it says charging
    }
    if f.len() >= 8 && f[1] == 0x67 {
        return Some(Parsed::Link(f[7]));
    }
    if f.len() >= 7 && f[1] == 0x05 && f[2] == 0x94 {
        return Some(Parsed::Link(f[6]));
    }
    None
}

/// What the listening learns besides a level.
#[derive(Default)]
struct Heard {
    link: Option<u8>,
    write_error: Option<String>,
}

/// Read frames on `path` while `more(heard)` holds, writing `request` every 500 ms when given.
fn listen(
    io: &mut impl HidIo,
    path: &CStr,
    heard: &mut Heard,
    request: Option<&[u8]>,
    more: impl Fn(&Heard) -> bool,
) -> Res<Option<Reading>> {
    let mut next_poke = Instant::now();
    while more(heard) {
        if let Some(request) = request {
            if Instant::now() >= next_poke {
                if let Err(e) = io.write_keeping_handle(path, request) {
                    heard.write_error = Some(e);
                }
                next_poke = Instant::now() + Duration::from_millis(REPOKE_MS);
            }
        }
        match parse_frame(&io.read(path, READ_SLICE_MS)?) {
            Some(Parsed::Level(reading)) => return Ok(Some(reading)),
            Some(Parsed::Link(link)) => heard.link = Some(link),
            None => {}
        }
    }
    Ok(None)
}

/// hs6209.js `readBattery`.
pub(crate) fn read_battery(io: &mut impl HidIo, d: &LogicalDevice) -> Res<Reading> {
    let channel = channel_of(d).ok_or_else(|| "no command channel".to_string())?;
    let path = channel.path.as_c_str();
    io.acquire(path)?;
    io.read_queued(path)?; // a late answer to an old request is stale

    let mut heard = Heard::default();
    let plain_until = Instant::now() + Duration::from_millis(PLAIN_MS);
    if let Some(reading) = listen(io, path, &mut heard, Some(&STATUS), |_| Instant::now() < plain_until)? {
        return Ok(reading);
    }

    // Some of these receivers ignore a plain write (the Inphic M1's 1ea7:0064): the same request as
    // a control transfer, read back on this handle. A failed one is only a missed chance.
    let _ = io.send_output_report(path, &STATUS);
    let control_until = Instant::now() + Duration::from_millis(CONTROL_MS);
    if let Some(reading) = listen(io, path, &mut heard, None, |_| Instant::now() < control_until)? {
        return Ok(reading);
    }

    if heard.link.is_none() {
        let link_until = Instant::now() + Duration::from_millis(LINK_MS);
        listen(io, path, &mut heard, Some(&REGISTERS), |h| Instant::now() < link_until && h.link.is_none())?;
    }
    match (heard.link, heard.write_error) {
        (Some(0), _) => Err("mouse is off".into()),
        (None, Some(e)) => Err(e),
        _ => Err("mouse is not answering".into()),
    }
}

impl Driver for Hs6209 {
    fn id(&self) -> &'static str {
        "hs6209"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        matches(d)
    }

    fn read_battery(&self, hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read_battery(hid, d)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;
    use crate::device::test_device;
    use crate::drivers::kysona::fake::Fake;

    fn device(vendor_id: u16, product_id: u16, path: &str) -> LogicalDevice {
        let mut d = test_device(vendor_id, product_id, "", &[(0xffb5, 0x01), (0x01, 0x02)]);
        d.channels[0].path = CString::new(path).unwrap();
        d
    }

    // test/check-1212.test.js 'HS6209 receivers (FFB5): command 01 gives the percent at byte 3, the
    // link flag tells off'
    #[test]
    fn command_01_gives_the_percent_at_byte_3_the_link_flag_tells_off() {
        for (v, p) in [(0x1ea7, 0x0064), (0x1ea7, 0x0066), (0x1ea7, 0x0067), (0x1ea7, 0x0169), (0x32c2, 0x0012), (0x32c2, 0x0018), (0x32c2, 0x0066), (0x145f, 0x0326), (0x2b89, 0x0043)] {
            assert_eq!(crate::drivers::detect(&device(v, p, "p")).map(|x| x.id()), Some("hs6209"), "{v:04x}:{p:04x}");
        }
        assert!(!matches(&test_device(0x1ea7, 0x0064, "", &[(0x01, 0x02)])));
        assert!(!matches(&device(0x1ea7, 0x0065, "p")));
        // test/check-1222.test.js 'the 1ea7:0067 receiver is read as an HS6209 one, by its FFB5
        // collection (#588)': an unrelated nRF52 product has the same id, without that collection
        let nrf52 = test_device(0x1ea7, 0x0067, "", &[(0x01, 0x02), (0xff00, 0x50)]);
        assert_ne!(crate::drivers::detect(&nrf52).map(|x| x.id()), Some("hs6209"));
        assert!(crate::unconfirmed::IDS.contains(&"1ea7:0067"));
        assert_eq!(parse_frame(&[0xb5, 0x01, 0x01, 56, 27, 2, 14, 40]), Some(Parsed::Level(Reading::level(56)))); // PopGo sample
        assert_eq!(parse_frame(&[0xb5, 0x01, 0x01, 0, 0, 0, 0, 0]), None);
        assert_eq!(parse_frame(&[0xb5, 0x01, 0x01, 0x80 | 30, 0, 0, 0, 0]), Some(Parsed::Level(Reading::level(30))));
        assert_eq!(parse_frame(&[0xb5, 0x67, 0x8e, 0x38, 0x89, 0xff, 0x09, 0x40]), Some(Parsed::Link(0x40)));
        assert!(crate::unconfirmed::IDS.contains(&"145f:0326"));
    }

    // test/protocols.test.js 'ROG Claymore II asks 12 01; the 1EA7 receiver's register 0x94 and
    // heartbeat carry a link flag'
    #[test]
    fn register_0x94_and_the_heartbeat_carry_a_link_flag() {
        assert_eq!(parse_frame(&[0xb5, 0x05, 0x94, 0x04, 0xff, 0x09, 0x40, 0x38]), Some(Parsed::Link(0x40)));
        assert_eq!(parse_frame(&[0xb5, 0x67, 0x8e, 0x38, 0x89, 0xff, 0x09, 0x00]), Some(Parsed::Link(0)));
        assert_eq!(parse_frame(&[0xb5, 0x05, 0x93, 0x04, 0, 0, 63, 0]), None);
    }

    #[test]
    fn a_plain_write_answered_reads_the_level() {
        let mut fake = Fake::default();
        let d = device(0x32c2, 0x0066, "hs-plain");
        fake.dev("hs-plain").reads = [Ok(vec![0xb5, 0x01, 0x01, 99, 0, 0, 0, 0])].into(); // stale: dropped before asking
        fake.dev("hs-plain").on_write = Some(|_| vec![vec![0xb5, 0x67, 0, 0, 0, 0, 0, 0x40], vec![0xb5, 0x01, 0x01, 56, 27, 2, 14, 40]]);
        assert_eq!(read_battery(&mut fake, &d), Ok(Reading::level(56)));
        assert_eq!(fake.dev("hs-plain").sent[0], STATUS);
        assert!(fake.dev("hs-plain").outputs_sent.is_empty());
    }

    #[test]
    fn a_receiver_that_ignores_a_plain_write_gets_the_control_transfer() {
        let mut fake = Fake::default();
        let d = device(0x1ea7, 0x0064, "hs-control");
        fake.dev("hs-control").on_output = Some(|_| vec![vec![0xb5, 0x01, 0x01, 42, 0, 0, 0, 0]]);
        assert_eq!(read_battery(&mut fake, &d), Ok(Reading::level(42)));
        assert_eq!(fake.dev("hs-control").outputs_sent, [STATUS.to_vec()]);
    }

    #[test]
    fn a_link_flag_of_0_is_off_and_no_answer_is_not_answering() {
        let mut fake = Fake::default();
        let d = device(0x1ea7, 0x0066, "hs-off");
        fake.dev("hs-off").on_write = Some(|b| if b[1] == 0x05 { vec![vec![0xb5, 0x05, 0x94, 0x04, 0, 0, 0x00, 0]] } else { vec![] });
        assert_eq!(read_battery(&mut fake, &d), Err("mouse is off".to_string()));
        assert!(fake.dev("hs-off").sent.iter().any(|s| s[..] == REGISTERS));

        let mut fake = Fake::default();
        let d = device(0x1ea7, 0x0066, "hs-on");
        fake.dev("hs-on").on_write = Some(|b| if b[1] == 0x05 { vec![vec![0xb5, 0x05, 0x94, 0x04, 0, 0, 0x40, 0]] } else { vec![] });
        assert_eq!(read_battery(&mut fake, &d), Err("mouse is not answering".to_string()));
    }

    #[test]
    fn a_refused_write_with_no_link_heard_is_the_error() {
        let mut fake = Fake::default();
        let d = device(0x1ea7, 0x0066, "hs-refused");
        fake.dev("hs-refused").write_error = Some("cannot write to device".into());
        assert_eq!(read_battery(&mut fake, &d), Err("cannot write to device".to_string()));
    }
}
