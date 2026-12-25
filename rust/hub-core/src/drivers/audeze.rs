//! Audeze Maxwell and Maxwell 2, Skullcandy's PLYR, Crusher PLYR and SLYR Pro Wireless, and the Turtle Beach
//! Stealth 500P dongle. Port of
//! src/main/hid/drivers/audeze.js (upgrade-electron). Protocol recovered by HeadsetControl from
//! Audeze's own app.
//!
//! Reports are 62 bytes: <report id> <fragment length> <route> <fragment...>. Fragments form a
//! stream of messages: 05 <type> <length lo> <length hi> <body...>. Asking for the battery gets
//! an acknowledgement, then a result: 05 5D 05 00 D6 0C 00 00 <percent>.
//!
//! Replies only arrive through HidD_GetInputReport. The Electron app did the exchange in a
//! PowerShell script (src/main/hid/input-report.ps1) and gave it 6 s; here it is the same calls,
//! on a handle of its own like the script's (hid.rs `OwnHandle`), with the script's lengths,
//! timing and time limit: write the 62-byte request, then for 2.5 s ask for input report 7 every
//! 50 ms, keeping each report whose fragment length (byte 1) is not 0.

use std::cmp::Reverse;
use std::ffi::CStr;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;

use super::exchange::{pad, sleep_ms};
use super::Driver;
use crate::hid::{OwnFailure, OwnHandle};
use crate::{Channel, Hid, LogicalDevice, Profile, Reading, Res};

/// Maxwell and Maxwell 2, PC and Xbox; 4b1e is the Xbox Maxwell on USB-C and 4ba9 the Maxwell 2
/// ANC dongle (HeadsetControl PRs #642, #644, both checked on hardware); 4b1a is the PC / PlayStation Maxwell
/// on its cable.
const AUDEZE: u16 = 0x3329;
const AUDEZE_PRODUCTS: [u16; 7] = [0x4b19, 0x4b18, 0x4b29, 0x4b28, 0x4b1e, 0x4ba9, 0x4b1a];
/// The Maxwell itself on its USB-C cable (Xbox, PC / PlayStation), where it always charges.
const AUDEZE_CABLES: [u16; 2] = [0x4b1e, 0x4b1a];
/// Skullcandy's PLYR (34f0:3210) and Crusher PLYR 720 (34f0:5310) speak the same Airoha RACE
/// framing (HaloBattery skullcandy.py, capture of 70 % = Skull-HQ; patalbansishashank/Headroom on
/// the author's PLYR 720). Skullcandy's own Skull-HQ 3.3.1 (read 2026-12-25, issue #603) handles all its dongles
/// with one Airoha library: 5310 (Crusher PS), 5320 (Crusher Xbox, the 720X), 3210 and 3311 (PLYR), 3221 (SLYR
/// Xbox) and 3223 (SLYR PS). It opens the 0xFF13 collection, asks 0x0CD6 and takes the level after the status and
/// the role byte, as here; 5320, 3311, 3221 and 3223 are not confirmed. (upgrade-electron 66d68fe)
const SKULLCANDY: u16 = 0x34f0;
const SKULLCANDY_PRODUCTS: [u16; 6] = [0x3210, 0x5310, 0x5320, 0x3311, 0x3221, 0x3223];
/// The Turtle Beach Stealth 500P dongle (10f5:2280, issue #510) too: GhouI's tb-battery reader
/// sends these bytes on its FF13 collection and reads 05 5D 05 00 D6 0C 00 00 <percent> back from
/// input report 7; the reporter's scan has that collection and caught nothing, as a pulled reply
/// would. Swarm II itself wasn't read; its owner confirmed the level on 2.1.1. (upgrade-electron
/// cd2bc8a, ac4d166)
/// The Stealth 600 Gen 3 transmitters (issue #542): Swarm II's own device list (Device_Json 0.0.0.37)
/// puts 223c (600X Gen 3, white Xbox), 2232 (black Xbox), 2275 (purple Xbox), 224c and 225a (PC)
/// and 2238, 2242 (PlayStation) on one plugin, STEALTH_600. Jcbeleno/tb-stealth600 (tb600.py, from
/// Swarm II's STEALTH_600.dll) reads the 224c with exactly this request and takes the level only
/// when the status byte is 0. They are the same kind of Airoha dongle (AB1565_ULL2_DONGLE in Turtle
/// Beach's own firmware files, per AryanRogye/stealth600x-tx-recovery), RACE on output report 6,
/// replies on input report 7, as here. Not confirmed on hardware yet. (upgrade-electron cd9b495,
/// c414d8a)
const TURTLE_BEACH: u16 = 0x10f5;
const TURTLE_BEACH_PRODUCTS: [u16; 8] = [STEALTH_500P, 0x223c, 0x2232, 0x2275, 0x224c, 0x225a, 0x2238, 0x2242];
const STEALTH_500P: u16 = 0x2280;
/// The black and white Xbox Stealth 600 (2232, 223c) did answer the tunnel's /GSI question, in an owner's
/// capture (Wireless-Device-Battery-Monitor #243), so they are asked that first; the others get it when D6 0C
/// stays silent.
const TUNNEL_FIRST: [u16; 2] = [0x2232, 0x223c];

/// Turtle Beach headsets that Swarm II asks through a CoAP tunnel: a RACE message 99 02 carrying "GET /GSI",
/// answered by a JSON text split over the replies, {"OR":"GSI","KVP":{.. "230":"1" linked, "240":"85" percent,
/// "250":"1" charging}}. (upgrade-electron 5bc36cd; not confirmed on hardware)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tunnel {
    /// 99 42 first, which starts the tunnel; its 250 stays 0 on the cable, so charging isn't said
    /// (PaulRichez/halobattery-stealth700 docs/protocol.md, on 2251 and the cable 2253; 2262 is the PC one).
    Stealth700,
    /// Swarm II's own three requests from a capture (HaloBattery TurtleBeachProvider.Tables.cs; owners read a
    /// Stealth Pro II, 229b, 229e, 2285, and an Atlas Air, 225e). Neap's FINDINGS.md names the other ids.
    ProII,
    /// One request with a new id and token each time, sent with HidD_SetOutputReport.
    Stealth600,
}
const TUNNEL_STEALTH_700: [u16; 5] = [0x2250, 0x2251, 0x2253, 0x2262, 0x2267];
const TUNNEL_PRO_II: [u16; 13] =
    [0x229b, 0x229c, 0x229d, 0x229e, 0x2283, 0x2284, 0x2285, 0x2286, 0x2287, 0x2288, 0x2289, 0x225e, 0x2260];
/// The headset itself on its cable.
const TURTLE_BEACH_CABLES: [u16; 5] = [0x2253, 0x229e, 0x2286, 0x2289, 0x2260];

/// The Alienware Pro Wireless Headset a529: the same question, 58 % on hardware in two projects (xeno-control,
/// maxwin). The AW920H a515 has its own ([`parse_aw920`]). (upgrade-electron 45c0635)
const ALIENWARE: u16 = 0x413c;
const AW920H: u16 = 0xa515;
const ALIENWARE_PRODUCTS: [u16; 2] = [0xa529, AW920H];

const REPORT_OUT: u8 = 0x06;
const REPORT_SIZE: usize = 62;
const ROUTE_HEADSET: u8 = 0x80;
const FRAGMENT_OFFSET: usize = 3;
const MARKER: u8 = 0x05;
const TYPE_RESPONSE: u8 = 0x5b;
const TYPE_RESULT: u8 = 0x5d;
const CMD: [u8; 2] = [0xd6, 0x0c];
/// input-report.ps1 was run with input report id 7 and its default listen time.
const INPUT_REPORT_ID: u8 = 7;
const LISTEN: Duration = Duration::from_millis(2500);
/// The script's pause before each HidD_GetInputReport.
const ASK_EVERY_MS: u64 = 50;
/// The Electron app stopped input-report.ps1 after this long (SCRIPT_TIMEOUT_MS).
const SCRIPT_TIMEOUT: Duration = Duration::from_millis(6000);
/// ... and report-dialog.ps1 after this.
const DIALOG_TIMEOUT: Duration = Duration::from_millis(9000);
/// What the Electron app reported for any failure of the script (open, write or its timeout).
const COULD_NOT_READ: &str = "could not read device";

/// The collection HeadsetControl uses.
const COMMAND_PAGE: u16 = 0xff13;
const COMMAND_USAGE: u16 = 0x01;

pub struct Audeze;

fn products(vendor_id: u16) -> &'static [u16] {
    match vendor_id {
        AUDEZE => &AUDEZE_PRODUCTS,
        SKULLCANDY => &SKULLCANDY_PRODUCTS,
        TURTLE_BEACH => &TURTLE_BEACH_PRODUCTS,
        ALIENWARE => &ALIENWARE_PRODUCTS,
        _ => &[],
    }
}

/// The command collection first, then any other vendor collection in case a model differs, then
/// the rest (JS sort is stable, so ties keep Windows' order).
fn preference(c: &Channel) -> u8 {
    if c.usage_page == COMMAND_PAGE && c.usage == COMMAND_USAGE {
        2
    } else {
        u8::from(c.usage_page >= 0xff00)
    }
}

/// The collections to try, best first.
pub fn candidates(d: &LogicalDevice) -> Vec<&Channel> {
    let mut channels: Vec<&Channel> = d.channels.iter().collect();
    channels.sort_by_key(|c| Reverse(preference(c)));
    channels
}

/// The battery request: report 0x06, fragment length, route to the headset, then the message
/// 05 5A 03 00 D6 0C 00; 62 bytes.
pub fn build_request() -> Vec<u8> {
    let body = [CMD[0], CMD[1], 0x00];
    let mut message = vec![MARKER, 0x5a, body.len() as u8, 0x00];
    message.extend_from_slice(&body);
    let mut report = vec![REPORT_OUT, message.len() as u8, ROUTE_HEADSET];
    report.extend_from_slice(&message);
    pad(&report, REPORT_SIZE)
}

/// The tunnel a Turtle Beach transmitter is read through (JS `isTunnel` and `TUNNEL.get`).
fn tunnel_of(d: &LogicalDevice) -> Option<Tunnel> {
    if d.vendor_id != TURTLE_BEACH {
        None
    } else if TUNNEL_STEALTH_700.contains(&d.product_id) {
        Some(Tunnel::Stealth700)
    } else if TUNNEL_PRO_II.contains(&d.product_id) {
        Some(Tunnel::ProII)
    } else {
        None
    }
}

fn is_stealth_600(d: &LogicalDevice) -> bool {
    d.vendor_id == TURTLE_BEACH && tunnel_of(d).is_none() && d.product_id != STEALTH_500P
}

fn on_cable(d: &LogicalDevice) -> bool {
    match d.vendor_id {
        AUDEZE => AUDEZE_CABLES.contains(&d.product_id),
        TURTLE_BEACH => TURTLE_BEACH_CABLES.contains(&d.product_id),
        _ => false,
    }
}

fn tunnel_channel(d: &LogicalDevice) -> Option<&Channel> {
    d.channels.iter().find(|c| c.usage_page == COMMAND_PAGE && c.usage == COMMAND_USAGE)
}

fn is_aw920(d: &LogicalDevice) -> bool {
    d.vendor_id == ALIENWARE && d.product_id == AW920H
}

/// The AW920H's question, with HidD_SetOutputReport as both projects send it (upgrade-electron 91ad1cf).
fn aw920_ask() -> Ask {
    Ask { report: vec![REPORT_OUT, 0xc0, 0x0a], set_output: true, pause_ms: 50, reads: 10, gap_ms: 40 }
}

/// Alienware AW920H (krisgfx9 alienware.cpp, HaloBattery; on hardware): 06 C0 0A, answered in input report 7
/// by 07 C0 0A 09 00 <1 charging in 7> .. level at 6 (at 11 when byte 8 is 1), 13 = XOR of bytes 3-12.
pub fn parse_aw920(reports: &[Vec<u8>]) -> Option<Reading> {
    reports.iter().find_map(|f| {
        if f.len() < 14 || f[1] != 0xc0 || f[2] != 0x0a || f[13] != f[3..13].iter().fold(0, |x, b| x ^ b) {
            return None;
        }
        let level = if f[8] == 1 { f[11] } else { f[6] };
        (1..=100).contains(&level).then(|| Reading::new(level, f[7] == 1))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parsed {
    /// The battery result (charging unknown).
    Level(Reading),
    /// The headset refused the request, or has no level to give yet (JS `{ off: true }`).
    Off,
}

/// Walks the reports' message stream for the battery result.
pub fn parse_reports(reports: &[Vec<u8>]) -> Option<Parsed> {
    let mut stream: Vec<u8> = Vec::new();
    for report in reports {
        let length = report.get(1).copied().unwrap_or(0) as usize;
        if length > 0 {
            let fragment = report.get(FRAGMENT_OFFSET..).unwrap_or(&[]);
            stream.extend_from_slice(&fragment[..length.min(fragment.len())]);
        }
    }
    let mut i = 0;
    while i + 4 <= stream.len() {
        if stream[i] != MARKER {
            i += 1;
            continue;
        }
        let kind = stream[i + 1];
        let size = stream[i + 2] as usize | ((stream[i + 3] as usize) << 8);
        let body = &stream[i + 4..(i + 4 + size).min(stream.len())];
        if body.first() == Some(&CMD[0]) && body.get(1) == Some(&CMD[1]) {
            // The level only with status byte 0, as tb600.py takes it (upgrade-electron c414d8a).
            if kind == TYPE_RESULT && body.len() >= 5 && body[2] == 0x00 {
                // 0 % just after the headset comes on is "not measured yet" (HaloBattery, WDBM), and over
                // 100 is no level (upgrade-electron 12ef53d).
                return Some(if (1..=100).contains(&body[4]) { Parsed::Level(Reading::level(body[4])) } else { Parsed::Off });
            }
            // JS `body[2] !== 0x00` is also true when the body stops after the command.
            if kind == TYPE_RESPONSE && body.get(2) != Some(&0x00) {
                return Some(Parsed::Off);
            }
        }
        i += 4 + size;
    }
    None
}

/// One question of report-dialog.ps1 (JS `<hex>:<how to send>:<pause>:<reads>:<gap>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub report: Vec<u8>,
    /// HidD_SetOutputReport instead of WriteFile.
    pub set_output: bool,
    /// Before the first read, in ms.
    pub pause_ms: u64,
    pub reads: u32,
    /// Before each read, in ms.
    pub gap_ms: u64,
}

/// `/GSI`, as a CoAP option.
const GSI: [u8; 4] = [0xb3, 0x47, 0x53, 0x49];

/// 05 <type> <length> 00 <command> <body>, in output report 6.
fn race(kind: u8, command: [u8; 2], body: &[u8]) -> Vec<u8> {
    let mut report = vec![REPORT_OUT, body.len() as u8 + 6, 0x00, MARKER, kind, body.len() as u8 + 2, 0x00];
    report.extend(command);
    report.extend(body);
    report
}

/// The message id and token of a Stealth 600 question: a repeated one may get no answer. (JS `Math.random`:
/// std's randomly seeded hasher here.)
fn fresh_token() -> [u8; 10] {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let [a, b] = [0, 1].map(|n| {
        let mut h = RandomState::new().build_hasher();
        h.write_u8(n);
        h.finish().to_le_bytes()
    });
    let mut token = [0; 10];
    token[..8].copy_from_slice(&a);
    token[8..].copy_from_slice(&b[..2]);
    token
}

/// The questions that bring the headset's GSI text (JS `tunnelSteps`).
pub fn tunnel_steps(kind: Tunnel) -> Vec<Ask> {
    let write = |report, pause_ms, reads, gap_ms| Ask { report, set_output: false, pause_ms, reads, gap_ms };
    match kind {
        Tunnel::Stealth700 => vec![
            write(race(0x5a, [0x42, 0x99], &[]), 300, 5, 0),
            write(race(0x5a, [0x02, 0x99], &[&[0x40, 0x01, 0x00, 0x01], &GSI[..]].concat()), 0, 30, 30),
        ],
        Tunnel::Stealth600 => {
            let body = [&[0x48, 0x01], &fresh_token()[..], &GSI].concat();
            vec![Ask { report: race(0x5a, [0x02, 0x99], &body), set_output: true, pause_ms: 0, reads: 24, gap_ms: 60 }]
        }
        Tunnel::ProII => {
            let ask = |id: [u8; 3], name: &[u8; 3]| {
                race(0x5a, [0x02, 0x99], &[&[0x48, 0x01], &id[..], &[0; 7], &[0x61, 0x00, 0x53], name].concat())
            };
            vec![
                write(ask([0xc0, 0x4a, 0x01], b"Inf"), 0, 10, 60),
                write(ask([0x44, 0x14, 0x04], b"GSI"), 0, 16, 60),
                write(ask([0x44, 0x11, 0x01], b"GSI"), 0, 6, 60),
            ]
        }
    }
}

/// The text a reply carries: its fragment, a character for each byte.
fn text_of(report: &[u8]) -> String {
    let length = usize::from(report.get(1).copied().unwrap_or(0));
    report.iter().skip(FRAGMENT_OFFSET).take(length).map(|&b| char::from(b)).collect()
}

/// The newest GSI text in the replies: the level, `Off` when it says the headset isn't linked, or `None`.
pub fn parse_tunnel(reports: &[Vec<u8>], says_charging: bool) -> Option<Parsed> {
    static VALUE: LazyLock<[Regex; 3]> =
        LazyLock::new(|| ["230", "240", "250"].map(|key| Regex::new(&format!(r#""{key}"\s*:\s*"?([0-9]{{1,3}})["\s,}}]"#)).unwrap()));
    let text: String = reports.iter().filter(|r| r.first() == Some(&INPUT_REPORT_ID)).map(|r| text_of(r)).collect();
    let newest = &text[text.rfind("\"GSI\"")?..];
    let [linked, level, charging] = [0, 1, 2].map(|i: usize| VALUE[i].captures(newest).and_then(|c| c[1].parse::<u16>().ok()));
    if linked == Some(0) {
        return Some(Parsed::Off);
    }
    let level = level.filter(|v| (1..=100).contains(v))? as u8;
    Some(Parsed::Level(Reading { charging: charging.filter(|_| says_charging).map(|v| v == 1), ..Reading::level(level) }))
}

/// input-report.ps1: one request out, the input reports that came back; and report-dialog.ps1, several
/// questions on one handle. Behind a trait so the tests can script it.
trait InputExchange {
    fn exchange(&mut self, path: &CStr, request: &[u8]) -> Res<Vec<Vec<u8>>>;
    fn dialog(&mut self, path: &CStr, asks: &[Ask]) -> Res<Vec<Vec<u8>>>;
}

/// The script's report buffer is always 62 bytes (zeros past what the device filled in), and a
/// report counts when its fragment length is not 0.
fn kept(report: &[u8]) -> Option<Vec<u8>> {
    let report = pad(report, REPORT_SIZE);
    (report[1] > 0).then_some(report)
}

/// The script itself, on a handle of its own: the app's handles on the headset are left alone.
struct Live;

impl InputExchange for Live {
    fn exchange(&mut self, path: &CStr, request: &[u8]) -> Res<Vec<Vec<u8>>> {
        // The script copies the request into a 62-byte buffer and writes all of it.
        let mut out = vec![0u8; REPORT_SIZE];
        let n = request.len().min(REPORT_SIZE);
        out[..n].copy_from_slice(&request[..n]);
        // The collection can't be opened, doesn't take the request, or the time runs out.
        let mut own = OwnHandle::open(path, SCRIPT_TIMEOUT).map_err(|_| COULD_NOT_READ.to_string())?;
        own.write(&out).map_err(|_| COULD_NOT_READ.to_string())?;
        let stop_at = Instant::now() + LISTEN;
        let mut reports = Vec::new();
        while Instant::now() < stop_at {
            sleep_ms(ASK_EVERY_MS);
            match own.get_input_report(INPUT_REPORT_ID, REPORT_SIZE) {
                Ok(report) => reports.extend(kept(&report)),
                // Past its time the script was killed, and what it had printed was dropped.
                Err(OwnFailure::TimedOut) => return Err(COULD_NOT_READ.into()),
                // A failed ask is skipped, as the script does.
                Err(_) => {}
            }
        }
        Ok(reports)
    }

    /// The input reports fetched after each question, until the text holds a whole GSI answer. A question
    /// Windows refuses is skipped; an error when it refused them all.
    fn dialog(&mut self, path: &CStr, asks: &[Ask]) -> Res<Vec<Vec<u8>>> {
        static DONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i).GSI.*.240.*\}\}").unwrap());
        let failed = |_| COULD_NOT_READ.to_string();
        let mut own = OwnHandle::open(path, DIALOG_TIMEOUT).map_err(failed)?;
        let fetch = |own: &mut OwnHandle| match own.get_input_report(INPUT_REPORT_ID, REPORT_SIZE) {
            Ok(report) => Ok(kept(&report)),
            Err(OwnFailure::TimedOut) => Err(COULD_NOT_READ.to_string()),
            Err(_) => Ok(None),
        };
        for _ in 0..5 {
            fetch(&mut own)?; // answers to somebody else's question
        }
        let (mut reports, mut text, mut sent) = (Vec::new(), String::new(), false);
        for ask in asks {
            let request = pad(&ask.report, REPORT_SIZE);
            match if ask.set_output { own.send_output_report(&request) } else { own.write(&request) } {
                Ok(()) => sent = true,
                Err(OwnFailure::TimedOut) => return Err(COULD_NOT_READ.into()),
                Err(_) => continue,
            }
            sleep_ms(ask.pause_ms);
            for _ in 0..ask.reads {
                sleep_ms(ask.gap_ms);
                let Some(report) = fetch(&mut own)? else { continue };
                text.push_str(&text_of(&report));
                reports.push(report);
                if DONE.is_match(&text) {
                    return Ok(reports);
                }
            }
        }
        if sent { Ok(reports) } else { Err(COULD_NOT_READ.into()) }
    }
}

fn read(x: &mut impl InputExchange, d: &LogicalDevice) -> Res<Reading> {
    if let Some(kind) = tunnel_of(d) {
        return read_tunnel(x, d, kind);
    }
    if !is_stealth_600(d) {
        return read_race(x, d);
    }
    // Either way's silence can only mean "off" once the other one has been asked too.
    let tunnel_first = TUNNEL_FIRST.contains(&d.product_id);
    let mut way = |tunnel: bool| if tunnel { read_tunnel(x, d, Tunnel::Stealth600) } else { read_race(x, d) };
    way(tunnel_first).or_else(|first| way(!tunnel_first).map_err(|e| if first.ends_with(" is off") { first } else { e }))
}

fn read_tunnel(x: &mut impl InputExchange, d: &LogicalDevice, kind: Tunnel) -> Res<Reading> {
    let channel = tunnel_channel(d).ok_or("no command channel")?;
    match parse_tunnel(&x.dialog(channel.path.as_c_str(), &tunnel_steps(kind))?, kind != Tunnel::Stealth700) {
        Some(Parsed::Level(reading)) if on_cable(d) => Ok(Reading { charging: Some(true), ..reading }),
        Some(Parsed::Level(reading)) => Ok(reading),
        Some(Parsed::Off) => Err("headset is off".into()),
        None => Err("headset is not answering".into()),
    }
}

fn read_race(x: &mut impl InputExchange, d: &LogicalDevice) -> Res<Reading> {
    let mut last_error = "no command channel".to_string();
    for channel in candidates(d) {
        let path = channel.path.as_c_str();
        let reports = match if is_aw920(d) { x.dialog(path, &[aw920_ask()]) } else { x.exchange(path, &build_request()) } {
            Ok(reports) => reports,
            Err(e) => {
                last_error = e; // this collection doesn't take the request
                continue;
            }
        };
        let parsed = if is_aw920(d) { parse_aw920(&reports).map(Parsed::Level) } else { parse_reports(&reports) };
        return match parsed {
            Some(Parsed::Level(reading)) if on_cable(d) => Ok(Reading { charging: Some(true), ..reading }),
            Some(Parsed::Level(reading)) => Ok(reading),
            // Only the command collection takes the request, and the headset does not answer there
            // while it is switched off (HeadsetControl reads the silence the same way).
            _ => Err("headset is off".into()),
        };
    }
    Err(last_error)
}

impl Driver for Audeze {
    fn id(&self) -> &'static str {
        "audeze"
    }

    fn matches(&self, d: &LogicalDevice) -> bool {
        if tunnel_of(d).is_some() {
            return tunnel_channel(d).is_some();
        }
        products(d.vendor_id).contains(&d.product_id)
    }

    /// Two questions of several seconds, on a Stealth 600.
    fn slow(&self) -> bool {
        true
    }

    fn read_battery(&self, _hid: &mut Hid, d: &LogicalDevice, _profile: Option<&Profile>) -> Res<Reading> {
        read(&mut Live, d)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;
    use crate::device::test_device;
    use crate::drivers;

    fn device(vendor_id: u16, product_id: u16, channels: &[(&str, u16, u16)]) -> LogicalDevice {
        let mut d = test_device(vendor_id, product_id, "Audeze Maxwell", &[]);
        d.channels = channels
            .iter()
            .map(|(path, page, usage)| Channel { path: CString::new(*path).unwrap(), usage_page: *page, usage: *usage, interface: 3 })
            .collect();
        d
    }

    #[test]
    fn audeze_request_matches_the_documented_bytes() {
        let report = build_request();
        assert_eq!(report.len(), 62);
        assert_eq!(report[..10], [0x06, 7, 0x80, 0x05, 0x5a, 3, 0, 0xd6, 0x0c, 0x00]);
        assert!(report[10..].iter().all(|b| *b == 0));
    }

    #[test]
    fn audeze_finds_the_battery_in_the_message_stream_even_split_across_reports() {
        let ack = [0x07, 7, 0x80, 0x05, 0x5b, 3, 0, 0xd6, 0x0c, 0x00];
        let result = pad(&[0x07, 9, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 87], 62);
        assert_eq!(parse_reports(&[pad(&ack, 62), result]), Some(Parsed::Level(Reading::level(87))));
        assert_eq!(parse_reports(&[pad(&[0x07, 7, 0x80, 0x05, 0x5b, 3, 0, 0xd6, 0x0c, 0x05], 62)]), Some(Parsed::Off));
        assert_eq!(parse_reports(&[pad(&ack, 62)]), None);
        assert_eq!(parse_reports(&[pad(&[0x07, 0, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 87], 62)]), None);
        let split = [pad(&[0x07, 5, 0x80, 0x05, 0x5d, 5, 0, 0xd6], 62), pad(&[0x07, 4, 0x80, 0x0c, 0, 0, 42], 62)];
        assert_eq!(parse_reports(&split), Some(Parsed::Level(Reading::level(42))));
    }

    #[test]
    fn audeze_parse_edge_cases() {
        // Over 100 is no level (upgrade-electron 12ef53d).
        let high = pad(&[0x07, 9, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 120], 62);
        assert_eq!(parse_reports(&[high]), Some(Parsed::Off));
        // A result too short to hold the level is not one.
        let short = pad(&[0x07, 8, 0x80, 0x05, 0x5d, 4, 0, 0xd6, 0x0c, 0, 0], 62);
        assert_eq!(parse_reports(&[short]), None);
        // A response that stops right after the command reads as a refusal (JS undefined !== 0).
        let cut = pad(&[0x07, 6, 0x80, 0x05, 0x5b, 2, 0, 0xd6, 0x0c], 62);
        assert_eq!(parse_reports(&[cut]), Some(Parsed::Off));
        // Another command's result is skipped, and the stream goes on after it.
        let other = [0x05, 0x5d, 5, 0, 0xd7, 0x0c, 0, 0, 50, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 33];
        let mut report = vec![0x07, other.len() as u8, 0x80];
        report.extend_from_slice(&other);
        assert_eq!(parse_reports(&[pad(&report, 62)]), Some(Parsed::Level(Reading::level(33))));
        // Fragment lengths past the end of a report, and reports too short to have one.
        assert_eq!(parse_reports(&[vec![0x07, 200, 0x80, 0x05, 0x5d]]), None);
        assert_eq!(parse_reports(&[vec![], vec![0x07], vec![0x07, 3]]), None);
        assert_eq!(parse_reports(&[]), None);
    }

    #[test]
    fn devices_are_routed_to_the_audeze_driver() {
        let maxwell = device(0x3329, 0x4b19, &[("c", 0xff13, 1)]);
        assert_eq!(drivers::detect(&maxwell).map(|d| d.id()), Some("audeze"));
    }

    #[test]
    fn audeze_maxwell_variants_and_skullcandy_plyr_use_the_audeze_driver() {
        for (v, p) in [(0x3329, 0x4b1e), (0x3329, 0x4ba9), (0x34f0, 0x3210), (0x34f0, 0x5310)] {
            assert!(Audeze.matches(&device(v, p, &[])), "{v:04x}:{p:04x}");
        }
        assert!(!Audeze.matches(&device(0x34f0, 0x4b19, &[])));
        assert!(!Audeze.matches(&device(0x3329, 0x3210, &[])));
    }

    // test/check-1225.test.js 'Skullcandy (#603): every dongle of Skull-HQ is asked the same way, on 0xFF13 first'
    #[test]
    fn every_skullcandy_dongle_of_skull_hq_is_asked_the_same_way_on_ff13_first() {
        for id in [0x5320, 0x3311, 0x3221, 0x3223] {
            // the channels of #603's scan
            let d = device(0x34f0, id, &[("c", 0x0c, 1), ("v", 0xff13, 1), ("t", 0x0b, 5)]);
            assert_eq!(drivers::detect(&d).map(|d| d.id()), Some("audeze"), "{id:04x}");
            assert_eq!(candidates(&d)[0].usage_page, 0xff13);
            assert!(crate::unconfirmed::IDS.contains(&format!("34f0:{id:04x}").as_str()));
        }
        assert!(drivers::detect(&device(0x34f0, 0x5210, &[("v", 0xff13, 1)])).is_none(), "the headset itself, on its cable");
        // Skull-HQ's GetBatteryInfoCmd: 0x0CD6, then status 0, the role it asked for and the level
        assert_eq!(build_request()[..10], [0x06, 7, 0x80, 0x05, 0x5a, 3, 0, 0xd6, 0x0c, 0]);
        let reply = pad(&[0x07, 9, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 89], 62);
        assert_eq!(parse_reports(&[reply]), Some(Parsed::Level(Reading::level(89))));
    }

    // test/check-1212.test.js 'Turtle Beach Stealth 500P dongle 10f5:2280 is read like the Maxwell
    // (Airoha D6 0C on FF13) (#510)'
    #[test]
    fn turtle_beach_stealth_500p_dongle_is_read_like_the_maxwell() {
        let d = device(0x10f5, 0x2280, &[("c", 0x0c, 1), ("v", 0xff13, 1)]);
        assert_eq!(drivers::detect(&d).map(|d| d.id()), Some("audeze"));
        assert_ne!(drivers::detect(&device(0x10f5, 0x5004, &[("c", 0x0c, 1), ("v", 0xff13, 1)])).map(|d| d.id()), Some("audeze"));
        assert!(!crate::unconfirmed::IDS.contains(&"10f5:2280"), "confirmed by its owner (#510)");
    }

    // test/check-1212.test.js 'Turtle Beach Stealth 600X Gen 3 transmitter 10f5:223c / 2232 is read
    // like the 500P (Airoha D6 0C on FF13) (#542)'
    #[test]
    fn turtle_beach_stealth_600_gen_3_transmitters_are_read_like_the_500p() {
        // The reporter's channels: 000c:0001, ff13:0001.
        let d = device(0x10f5, 0x223c, &[("c", 0x0c, 1), ("v", 0xff13, 1)]);
        assert_eq!(drivers::detect(&d).map(|d| d.id()), Some("audeze"));
        for p in [0x2232, 0x2275, 0x224c, 0x225a, 0x2238, 0x2242] {
            assert_eq!(drivers::detect(&device(0x10f5, p, &[("c", 0x0c, 1), ("v", 0xff13, 1)])).map(|d| d.id()), Some("audeze"), "{p:04x}");
        }
        // tb600.py takes the level only when the status byte is 0.
        let reply = |status: u8| vec![0x07, 9, 0x80, 0x05, 0x5d, 0x05, 0x00, 0xd6, 0x0c, status, 0x00, 61];
        assert_eq!(parse_reports(&[reply(0)]), Some(Parsed::Level(Reading::level(61))));
        assert_eq!(parse_reports(&[reply(2)]), None);
        assert_eq!(candidates(&d)[0].path.to_str().unwrap(), "v");
        let report = build_request();
        assert_eq!((report.len(), &report[..10]), (62, &[0x06, 0x07, 0x80, 0x05, 0x5a, 0x03, 0x00, 0xd6, 0x0c, 0x00][..]));
        for id in ["10f5:223c", "10f5:2232", "10f5:2275", "10f5:224c", "10f5:225a", "10f5:2238", "10f5:2242"] {
            assert!(crate::unconfirmed::IDS.contains(&id), "{id}");
        }
    }

    #[test]
    fn audeze_talks_on_the_collection_headsetcontrol_uses_first() {
        let d = device(0x3329, 0x4b19, &[("consumer", 0x0c, 1), ("other", 0xff00, 1), ("command", 0xff13, 1)]);
        let order: Vec<String> = candidates(&d).iter().map(|c| c.path_str()).collect();
        assert_eq!(order, ["command", "other", "consumer"]);
        // Ties keep their order.
        let d = device(0x3329, 0x4b19, &[("a", 0x0c, 1), ("v1", 0xff00, 1), ("b", 0x01, 2), ("v2", 0xff13, 2)]);
        let order: Vec<String> = candidates(&d).iter().map(|c| c.path_str()).collect();
        assert_eq!(order, ["v1", "v2", "a", "b"]);
    }

    #[test]
    fn a_report_counts_when_its_fragment_length_is_not_zero() {
        assert_eq!(kept(&[0x07, 0, 0x80]), None);
        assert_eq!(kept(&[0x07]), None);
        let r = kept(&[0x07, 3, 0x80, 1, 2, 3]).unwrap();
        assert_eq!(r.len(), 62);
        assert_eq!(r[..6], [0x07, 3, 0x80, 1, 2, 3]);
    }

    /// Each call returns the next scripted result; the paths are recorded.
    struct Script {
        results: Vec<Res<Vec<Vec<u8>>>>,
        paths: Vec<String>,
        requests: Vec<Vec<u8>>,
        dialogs: Vec<Vec<Ask>>,
    }

    impl InputExchange for Script {
        fn exchange(&mut self, path: &CStr, request: &[u8]) -> Res<Vec<Vec<u8>>> {
            self.paths.push(path.to_string_lossy().into_owned());
            self.requests.push(request.to_vec());
            if self.results.is_empty() {
                return Ok(Vec::new());
            }
            self.results.remove(0)
        }
        fn dialog(&mut self, path: &CStr, asks: &[Ask]) -> Res<Vec<Vec<u8>>> {
            self.dialogs.push(asks.to_vec());
            self.exchange(path, &asks[0].report)
        }
    }

    fn script(results: Vec<Res<Vec<Vec<u8>>>>) -> Script {
        Script { results, paths: Vec::new(), requests: Vec::new(), dialogs: Vec::new() }
    }

    fn battery(level: u8) -> Vec<Vec<u8>> {
        vec![
            pad(&[0x07, 7, 0x80, 0x05, 0x5b, 3, 0, 0xd6, 0x0c, 0x00], 62),
            pad(&[0x07, 9, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, level], 62),
        ]
    }

    fn maxwell() -> LogicalDevice {
        device(0x3329, 0x4b19, &[("consumer", 0x0c, 1), ("command", 0xff13, 1), ("other", 0xff00, 1)])
    }

    #[test]
    fn reads_the_battery_on_the_command_collection_with_charging_unknown() {
        let mut s = script(vec![Ok(battery(64))]);
        assert_eq!(read(&mut s, &maxwell()), Ok(Reading::level(64)));
        assert_eq!(s.paths, ["command"]);
        assert_eq!(s.requests[0], build_request());
    }

    #[test]
    fn a_collection_that_refuses_the_request_hands_over_to_the_next() {
        let mut s = script(vec![Err(COULD_NOT_READ.into()), Ok(battery(30))]);
        assert_eq!(read(&mut s, &maxwell()), Ok(Reading::level(30)));
        assert_eq!(s.paths, ["command", "other"]);
    }

    #[test]
    fn silence_where_the_request_was_taken_is_the_headset_being_off() {
        let mut s = script(vec![Ok(Vec::new())]);
        assert_eq!(read(&mut s, &maxwell()), Err("headset is off".to_string()));
        assert_eq!(s.paths, ["command"], "the other collections are not tried");
        let refused = vec![pad(&[0x07, 7, 0x80, 0x05, 0x5b, 3, 0, 0xd6, 0x0c, 0x05], 62)];
        let mut s = script(vec![Ok(refused)]);
        assert_eq!(read(&mut s, &maxwell()), Err("headset is off".to_string()));
    }

    #[test]
    fn a_stealth_600_is_asked_both_ways_before_it_counts_as_off() {
        let xbox = device(0x10f5, 0x2232, &[("v", 0xff13, 1)]);
        let gsi = b"{\"OR\":\"GSI\",\"KVP\":{\"230\":\"1\",\"240\":\"64\",\"250\":\"1\"}}";
        let answer = vec![pad(&[&[0x07, gsi.len() as u8, 0], &gsi[..]].concat(), 62)];
        let mut s = script(vec![Ok(answer.clone())]);
        assert_eq!(read(&mut s, &xbox), Ok(Reading::new(64, true)));
        assert_eq!(s.requests[0][7..9], [0x02, 0x99], "the tunnel first");
        let mut s = script(vec![Ok(Vec::new()), Ok(battery(41))]);
        assert_eq!(read(&mut s, &xbox), Ok(Reading::level(41)));
        let mut s = script(vec![Ok(Vec::new()), Ok(answer.clone())]);
        assert_eq!(read(&mut s, &device(0x10f5, 0x224c, &[("v", 0xff13, 1)])), Ok(Reading::new(64, true)));
        assert_eq!(s.requests[0], build_request(), "D6 0C first");
        // devices-30f.test.js: switched off stays "off", whichever way said it
        for pid in [0x224c, 0x2232] {
            let mut s = script(vec![]);
            assert_eq!(read(&mut s, &device(0x10f5, pid, &[("v", 0xff13, 1)])), Err("headset is off".to_string()), "{pid:04x}");
            assert_eq!(s.requests.len(), 2);
        }
        // the 500P has no tunnel, and a Pro II only that
        let mut s = script(vec![Ok(Vec::new()), Ok(answer.clone())]);
        assert_eq!(read(&mut s, &device(0x10f5, 0x2280, &[("v", 0xff13, 1)])), Err("headset is off".to_string()));
        let mut s = script(vec![Ok(Vec::new())]);
        assert_eq!(read(&mut s, &device(0x10f5, 0x229b, &[("v", 0xff13, 1)])), Err("headset is not answering".to_string()));
        // the Stealth 700 doesn't say, but on its cable it charges
        for (pid, charging) in [(0x2251, None), (0x2253, Some(true))] {
            let mut s = script(vec![Ok(answer.clone())]);
            assert_eq!(read(&mut s, &device(0x10f5, pid, &[("v", 0xff13, 1)])), Ok(Reading { charging, ..Reading::level(64) }));
        }
        assert!(Audeze.slow());
    }

    // test/devices-30f.test.js
    #[test]
    fn the_aw920h_is_asked_with_set_output_report() {
        let reply: Vec<u8> = (0..14).map(|i| u8::from_str_radix(&"07c00a0900015f00001c105f0206"[i * 2..i * 2 + 2], 16).unwrap()).collect();
        let mut s = script(vec![Ok(vec![reply])]);
        let read = read(&mut s, &device(0x413c, 0xa515, &[("p", 0xff13, 1)]));
        assert_eq!(s.dialogs, [vec![aw920_ask()]]);
        assert_eq!(s.requests, [[0x06, 0xc0, 0x0a]]);
        assert_eq!(read, Ok(Reading::new(95, false)));
    }

    #[test]
    fn when_every_collection_refuses_the_last_error_is_reported() {
        let mut s = script(vec![Err(COULD_NOT_READ.into()), Err(COULD_NOT_READ.into()), Err(COULD_NOT_READ.into())]);
        assert_eq!(read(&mut s, &maxwell()), Err(COULD_NOT_READ.to_string()));
        assert_eq!(s.paths.len(), 3);
        let mut s = script(vec![]);
        assert_eq!(read(&mut s, &device(0x3329, 0x4b19, &[])), Err("no command channel".to_string()));
    }
}
