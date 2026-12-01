//! Razer Kraken V3 Pro on its HyperSpeed dongle 1532:052C (issue #315), ported from
//! src/main/hid/drivers/kraken-serial.js (upgrade-electron).
//!
//! The dongle's HID side is only the media keys: Razer Synapse reads the headset through the
//! dongle's USB serial port (interface 4, CDC, 9600 8N1 with DTR raised), with
//! Bluetooth-HCI-style frames:
//!
//! ```text
//! request  01 F3 FF 18 02 20 24 00 ... 00            28 bytes: vendor command FFF3, read (20), 0x24
//! reply    04 0E 1C 01 F3 FF 00 02 20 24 v0 v1 v2 v3 ...   31 bytes
//!          v0 bit 0x04 = charging (01 on battery, 05 on the charger), v3 = level % in 10 % steps
//! ```
//!
//! From razer-peripherals-protocol (immortalbob, razer-kraken-v3-pro.md, USB captures of Synapse
//! and reads on a real headset) and OmaKraken (Dankestrick, MIT); an owner confirmed level and
//! charging read this way in Wireless-Device-Battery-Monitor (its #234). A headset that is off
//! sends no reply. Only this read is sent (the headset's command set also has writes). The port
//! has one owner at a time, and Synapse loses the headset if another program takes it, so nothing
//! is opened while Synapse runs.
//!
//! The port itself is handled by win::serial (the JS ran serial-exchange.ps1 for it), and the
//! Synapse check by win::processes (the JS ran tasklist.exe).

use super::Driver;
use crate::win::processes;
use crate::win::serial::{self, Exchange, Failure};
use crate::{Hid, LogicalDevice, Profile, Reading, Res};

const VENDOR: u16 = 0x1532;
const PRODUCT: u16 = 0x052c;
const REQUEST: [u8; 7] = [0x01, 0xf3, 0xff, 0x18, 0x02, 0x20, 0x24];
const REPLY: [u8; 8] = [0x04, 0x0e, 0x1c, 0x01, 0xf3, 0xff, 0x00, 0x02];
const REPLY_LENGTH: usize = 31;
/// The request goes out as this many bytes.
const FRAME_LENGTH: usize = 28;
/// How long the port is given to answer.
const TIMEOUT_MS: u64 = 700;

pub struct KrakenSerial;

/// The reading in the bytes the port returned: the 0x24 status reply, wherever it starts (Windows
/// can hand over its leading 04 on its own), whether the dongle sent it as the answer or by itself.
/// A level over 100 isn't one; the search goes on past it.
pub fn parse_status(bytes: &[u8]) -> Option<Reading> {
    bytes.windows(REPLY_LENGTH).find_map(|r| {
        if r[..REPLY.len()] != REPLY || r[9] != 0x24 {
            return None;
        }
        let (flags, level) = (r[10], r[13]);
        (level <= 100).then(|| Reading::new(level, flags & 0x04 != 0))
    })
}

/// Whether a process image name is Razer Synapse's: the JS matched `/^"razer synapse/im` against
/// tasklist's CSV lines, whose first column is the quoted image name.
pub fn is_synapse(image: &str) -> bool {
    const NAME: &[u8] = b"razer synapse";
    image.len() >= NAME.len() && image.as_bytes()[..NAME.len()].eq_ignore_ascii_case(NAME)
}

fn synapse_running() -> bool {
    processes::image_names().is_some_and(|names| names.iter().any(|n| is_synapse(n)))
}

/// The status read over the dongle's serial port: what came back for the one request.
fn exchange() -> Res<Vec<u8>> {
    let mut x = Exchange::new(VENDOR, PRODUCT, vec![REQUEST.to_vec()]);
    x.frame_length = FRAME_LENGTH;
    x.reply_prefix = [&REPLY[..], &[0x20, 0x24]].concat();
    x.reply_length = REPLY_LENGTH;
    x.dtr = true;
    x.timeout_ms = TIMEOUT_MS;
    let answers = serial::exchange(&x).map_err(|f| {
        match f {
            Failure::NoPort => "no serial port for the headset",
            Failure::Busy => "serial port is busy (is Razer Synapse open?)",
            Failure::Failed => "headset is not answering",
        }
        .to_string()
    })?;
    Ok(answers.into_iter().next().unwrap_or_default())
}

impl Driver for KrakenSerial {
    fn id(&self) -> &'static str {
        "kraken-serial"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        d.vendor_id == VENDOR && d.product_id == PRODUCT
    }

    /// hid-client.js SLOW_DRIVERS (the drivers that fell back to a PowerShell script).
    fn slow(&self) -> bool {
        true
    }

    fn read_battery(&self, _hid: &mut Hid, _d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        if synapse_running() {
            return Err("Razer Synapse is using the headset".into());
        }
        parse_status(&exchange()?).ok_or_else(|| "headset is off".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::test_device;

    fn reply() -> Vec<u8> {
        // captured from Synapse (razer-peripherals-protocol 3.6): 30 % on battery
        let mut r = vec![0x04, 0x0e, 0x1c, 0x01, 0xf3, 0xff, 0x00, 0x02, 0x20, 0x24, 0x01, 0x0e, 0xb6, 0x1e];
        r.resize(31, 0);
        r
    }

    // test/check-1201b.test.js 'Razer Kraken V3 Pro: the 0x24 reply over the dongle serial port,
    // even split after its 04'
    #[test]
    fn status_reply_even_split_after_its_04() {
        let d = test_device(0x1532, 0x052c, "", &[(0x0c, 1)]);
        assert_eq!(crate::drivers::detect(&d).map(|x| x.id()), Some("kraken-serial"));
        assert_eq!(parse_status(&reply()), Some(Reading::new(30, false)));
        let mut charging = reply();
        charging[10] = 0x05;
        charging[13] = 0x28;
        assert_eq!(parse_status(&[&[0x04, 0xff, 0x01, 0xe8][..], &charging].concat()), Some(Reading::new(40, true)));
        assert_eq!(parse_status(&reply()[..20]), None, "a cut-off reply is not read");
        assert_eq!(parse_status(&[0x04, 0xff, 0x01, 0xe9]), None);
    }

    #[test]
    fn what_counts_as_the_status_reply() {
        // byte 8 isn't checked by the parser (the exchange's prefix has it), byte 9 is
        let mut r = reply();
        r[8] = 0x00;
        assert_eq!(parse_status(&r), Some(Reading::new(30, false)));
        let mut r = reply();
        r[9] = 0x25;
        assert_eq!(parse_status(&r), None);
        // a level over 100 is skipped and the search goes on; 0 is a level
        let mut bad = reply();
        bad[13] = 0xff;
        let mut empty = reply();
        empty[13] = 0;
        assert_eq!(parse_status(&[bad, empty].concat()), Some(Reading::new(0, false)));
        assert_eq!(parse_status(&[]), None);
        // exactly 31 bytes is enough; the request read back is not a reply
        assert_eq!(parse_status(&serial::frame(&REQUEST, 31)), None);
    }

    #[test]
    fn synapse_by_its_image_name() {
        assert!(is_synapse("Razer Synapse 3.exe"));
        assert!(is_synapse("Razer Synapse Service.exe"));
        assert!(is_synapse("RAZER SYNAPSE Service Process.exe"));
        assert!(!is_synapse("RazerAppEngine.exe"));
        assert!(!is_synapse("Razer Central.exe"));
        assert!(!is_synapse("razer"));
        assert!(!is_synapse(""));
    }

    #[test]
    fn claims_only_the_hyperspeed_dongle() {
        assert!(KrakenSerial.matches(&test_device(0x1532, 0x052c, "", &[])));
        assert!(!KrakenSerial.matches(&test_device(0x1532, 0x052d, "", &[])));
        assert!(!KrakenSerial.matches(&test_device(0x1533, 0x052c, "", &[])));
        assert!(KrakenSerial.slow());
    }
}
