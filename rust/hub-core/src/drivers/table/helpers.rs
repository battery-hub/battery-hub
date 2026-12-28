//! The helpers of table.js (lines 1-470, everything above `DEVICES`), for the entries in
//! devices1.rs .. devices4.rs. Names are the JS names in snake_case (`bragiStep` -> [`bragi_step`],
//! `OFFLINE` -> [`OFFLINE`]); helpers that build a step return a [`Step`], parsers take the
//! `parse(frame, productId, reading)` arguments of [`super::ParseFn`] so they can be passed as a
//! step's parser directly.
//!
//! Headset protocols come from HeadsetControl (github.com/Sapd/HeadsetControl) and SteelSeries mice
//! from rivalcfg (github.com/flozz/rivalcfg). Offsets match what hidapi returns (report id at 0).
//!
//! # Writing table entries (guide for devices1.rs .. devices4.rs)
//!
//! Each devices file returns its run of table.js `DEVICES`, one [`Entry`] per JS object, in the
//! same order (`find` takes the first match). Start the file with
//! `use super::helpers::*; use super::{re, Entry, Fields, Part, Partial, Request, Rule, Step, UsageRule, Via, Wake};`.
//!
//! **A simple entry.** Struct update syntax over [`Entry::new`] keeps every field you leave out at
//! its JS default (no family, not wired, no fallback, no wake):
//!
//! ```
//! use hub_core::drivers::table::helpers::*;
//! use hub_core::drivers::table::{Entry, Part, Partial, Rule, Step};
//!
//! // { name: 'SteelSeries Arctis 1', kind: 'headset', vendorId: STEELSERIES,
//! //   productIds: [0x12b3, 0x12b6, 0x12d5, 0x12d7],
//! //   channel: { usagePage: 0xff43, usage: 0x0202, interface: 3 },
//! //   steps: [{ request: [0x06, 0x12],
//! //     parse: (f) => (f.length < 4 ? null : f[2] === 0x01 ? OFFLINE : { capacity: clampPercent(f[3]) }) }] }
//! let arctis1 = Entry {
//!     channel: Some(vec![Rule::page(0xff43).usage(0x0202).interface(3)]),
//!     steps: vec![Step::new(vec![0x06, 0x12], |f, _, _| {
//!         if f.len() < 4 {
//!             None
//!         } else if f[2] == 0x01 {
//!             Some(OFFLINE)
//!         } else {
//!             Some(Part::level(clamp_percent(f[3].into())))
//!         }
//!     })],
//!     ..Entry::new("SteelSeries Arctis 1", "headset", STEELSERIES, &[0x12b3, 0x12b6, 0x12d5, 0x12d7])
//! };
//! let parse = &arctis1.steps[0].parse;
//! assert_eq!(parse(&[0x06, 0x12, 0x00, 77], 0x12b3, &Partial::default()), Some(Part::level(77)));
//! assert_eq!(parse(&[0x06, 0x12, 0x01, 77], 0x12b3, &Partial::default()), Some(OFFLINE));
//! ```
//!
//! **An entry built from helpers.** Step helpers take the JS arguments in the JS order; a JS
//! default argument is written out (`cloud2Step(c, p)` is `cloud2_step(c, p, 52)`,
//! `avneraStep(r, p, { wait: 100 })` is `avnera_step(r, p, 100, 5)`, `razerHeadsetRequest(c)` is
//! `razer_headset_request(c, 0x80)`). Parsers given to a helper keep the helper's JS shape
//! (`bragiStep`'s gets the 16-bit value, `vaxeeStep`'s the value byte, `alphaStep`'s the frame and
//! the reading):
//!
//! ```
//! use hub_core::drivers::table::helpers::*;
//! use hub_core::drivers::table::{Entry, Part, Partial, Rule};
//!
//! // { name: 'Corsair Slipstream receiver', family: 'Corsair wireless mice', kind: 'mouse',
//! //   vendorId: 0x1b1c, productIds: [...], channel: { usagePage: 0xff42 },
//! //   steps: [olhStep(BRAGI_HEADSET, 0x0f, bragiBattery)],
//! //   fallbackSteps: [bragiStep([0x00], BRAGI_RECEIVER, 0x12, () => ({})),
//! //                   bragiStep([0x00], BRAGI_HEADSET, 0x0f, bragiBattery)] }
//! let slipstream = Entry {
//!     family: Some("Corsair wireless mice".into()),
//!     channel: Some(vec![Rule::page(0xff42)]),
//!     steps: vec![olh_step(BRAGI_HEADSET, 0x0f, bragi_battery)],
//!     fallback_steps: Some(vec![
//!         bragi_step(&[0x00], BRAGI_RECEIVER, 0x12, |_| Some(Part::empty())),
//!         bragi_step(&[0x00], BRAGI_HEADSET, 0x0f, bragi_battery),
//!     ]),
//!     ..Entry::new("Corsair Slipstream receiver", "mouse", 0x1b1c,
//!         &[0x1bdc, 0x1b7f, 0x1ba6, 0x1b81, 0x1b66, 0x1b65, 0x2b00, 0x1b94])
//! };
//! // HaloBattery on a K65 PLUS dongle: 01 02 00 e8 03 = 100 %
//! let reply = [0x01, 0x02, 0x00, 0xe8, 0x03];
//! assert_eq!((slipstream.steps[0].parse)(&reply, 0x1bdc, &Partial::default()), Some(Part::level(100)));
//! ```
//!
//! Two helpers build whole entries: [`hecate`] (the JS `{ wired: true }` extra becomes
//! `Entry { wired: true, ..hecate(..) }`) and [`asus_mice`] (`...asusMice()` becomes
//! `v.extend(asus_mice())` at that place in the list).
//!
//! **Parse results.** `null` is `None` (keep waiting), `{}` is `Some(Part::empty())`, `OFFLINE`
//! is `Some(OFFLINE)`, `{ capacity }` is `Some(Part::level(c))`, `{ capacity, charging }` is
//! `Some(Part::new(c, ch))`, `{ charging }` is `Some(Part::charging(ch))`, with `voltageMv` it is
//! `Some(Fields::new(c, ch).with_voltage(mv).into())`, and a value for the next step
//! (`{ _nuphyMode: m }`) is `Some(Fields::default().with_scratch(NUPHY_MODE, m).into())`; keep the
//! JS key text, read it back with `reading.scratch_value(..)`. The parser's second argument is the
//! product id, the third the reading so far ([`Partial`]: `capacity`, `charging`, ...).
//!
//! **Channel rules.** `channel: { usagePage: 0xff43, usage: 0x0202, interface: 3 }` is
//! `Some(vec![Rule::page(0xff43).usage(0x0202).interface(3)])`; a JS list of rules is a `vec` of
//! them in the same order (tried rule by rule); `usage: null` is `.no_usage()`; `{ interface: 3 }`
//! is `Rule::any().interface(3)`; `{ path: /mi_03&col03/i }` is `Rule::path("(?i)mi_03&col03")`.
//! No `channel` is `None` (every vendor collection, page >= 0xFF00). The constants
//! [`NOVA_CHANNEL`], [`LOGITECH_CHANNEL`], [`LOGITECH_CENTURION`] are rules:
//! `{ ...LOGITECH_CHANNEL, interface: 3 }` is `Rule { interface: Some(3), ..LOGITECH_CHANNEL }`.
//! The struct literal (`Rule { usage_page: Some(0xff42), usage: UsageRule::Is(1), ..Default::default() }`)
//! works too.
//!
//! **Product patterns.** `product: /^2\.4G Wireless Receiver$/i` is
//! `product: Some(re(r"(?i)^2\.4G Wireless Receiver$"))` (`re` panics on a bad pattern, which the
//! tests catch). An entry with a pattern goes before same-id entries without one, as in table.js.
//!
//! **Requests.** A fixed request is the `Vec<u8>` of [`Step::new`] (`pad(&[..], 64)` for
//! `pad([..], 64)`). A JS function request is [`Step::dynamic`]: `request: () => qhwRequest()` is
//! `Step::dynamic(|_| qhw_request(), parse)`, `request: deluxRequest` is
//! `Step::dynamic(|_| delux_request(), parse)`, `request: (reading) => nuphyFuncRequest(nuphyOffset(reading))`
//! is `Step::dynamic(|r| nuphy_func_request(nuphy_offset(r)), parse)`. `reportIds: [0, 1, ..]` is
//! `.with_report_ids(vec![0, 1, ..])`.
//!
//! **Feature steps and the other modes:**
//!
//! ```
//! use hub_core::drivers::table::helpers::*;
//! use hub_core::drivers::table::{Part, Partial, Step, Via};
//!
//! // { via: 'feature', reportId: 0x68, length: 2, wait: 0, tries: 1, parse } (JBL Quantum: read only)
//! let link = Step::feature(0x68, 2, |f, _, _| {
//!     if f.first() != Some(&0x68) { None } else if f.get(1) == Some(&1) { Some(Part::empty()) } else { Some(OFFLINE) }
//! })
//! .with_wait(0)
//! .with_tries(1);
//! // { via: 'feature', request: pad([0x05, 0x80], 8), reportId: 0x05, length: 8, wait: 30, tries: 3, parse }
//! let m690 = Step::feature(0x05, 8, |f, _, _| (f.get(1) == Some(&0x80)).then(Part::empty))
//!     .with_request(pad(&[0x05, 0x80], 8))
//!     .with_wait(30)
//!     .with_tries(3);
//! // { via: 'feature-input', request: pad([0x24, 0x01], 61), parse }
//! let lenovo = Step::new(pad(&[0x24, 0x01], 61), |f, _, _| f.get(7).map(|&l| Part::level(l))).with_via(Via::FeatureInput);
//! // { noReply: true, wait: 100, request: [0x06, 0x01], parse: () => null }
//! let attach = Step::no_reply(vec![0x06, 0x01], 100);
//! // { request: () => qhwRequest(), parse }: a fresh sequence number each time
//! let qhw = Step::dynamic(|_| qhw_request(), |f, _, _| f.get(9).map(|&l| Part::level(l)));
//! // { request: [0x00, 0x55, 0xaa, 0x80], reportIds: [0, 1, ..., 10], parse: ajazzMkbms }
//! let af82 = Step::new(vec![0x00, 0x55, 0xaa, 0x80], ajazz_mkbms).with_report_ids((0..=10).collect());
//! assert_eq!((link.parse)(&[0x68, 0], 0, &Partial::default()), Some(OFFLINE));
//! assert_ne!(qhw.request.build(&Partial::default()), qhw.request.build(&Partial::default()));
//! # let _ = (m690, lenovo, attach, af82);
//! ```
//!
//! `timeoutMs` is `.with_timeout(ms)`, `length` `.with_length(n)`; or set the fields with
//! `Step { timeout_ms: Some(3000), ..helper(..) }`. `fallbackSteps` is
//! `fallback_steps: Some(vec![..])`, `fallbackOnRefusal: true` is `fallback_on_refusal: true`,
//! `wake: { channel, request, waitMs }` is `wake: Some(Wake { channel: vec![..], request, wait_ms: Some(ms) })`.
//!
//! **JS semantics to keep.** Reading past the end of a frame is `undefined` in JS: comparisons
//! with it are false and arithmetic gives NaN. Check `f.len()` before indexing, or use `f.get(i)`;
//! never index unchecked (a short frame must not panic). `!!x` is `x != 0`, `Math.min(f[8], 100)`
//! is `f[8].min(100)`, `Math.round` is [`js_round`], `clampPercent(v)` is
//! `clamp_percent(v.into())`. Sums and 16-bit values need wider integers or wrapping:
//! `reduce((a, b) => a + b, 0) & 0xff` is `fold(0u8, |a, b| a.wrapping_add(*b))`,
//! `f[4] | (f[5] << 8)` is `u16::from(f[4]) | (u16::from(f[5]) << 8)`.
//!
//! **Tests.** Port the JS vectors as `(step.parse)(&frame, product_id, &Partial::default())` and
//! `step.request.build(&Partial::default())`; `find_in(&entries, &device)` finds within your run.

use std::sync::atomic::{AtomicI16, AtomicU32, AtomicU8, Ordering};

use super::{Entry, Fields, Part, Partial, Request, Rule, Step, UsageRule, Via, Wake};
pub use crate::drivers::exchange::{clamp_percent, from_voltage, js_round, pad, scale};

/// The dongle answers but the device is off (JS `{ offline: true }`).
pub const OFFLINE: Part = Part::Offline;

/// `f[i]` as JS reads it: `None` past the end (`undefined`).
fn at(f: &[u8], i: usize) -> Option<u8> {
    f.get(i).copied()
}

/// JS `f[i] === v` (false past the end).
fn is(f: &[u8], i: usize, v: u8) -> bool {
    at(f, i) == Some(v)
}

/// A step with every field given, for the helpers below (JS object literal with `via`).
fn feature_step(
    request: Vec<u8>,
    report_id: u8,
    length: usize,
    wait_ms: u64,
    tries: u32,
    parse: impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static,
) -> Step {
    Step {
        request: Request::Bytes(request),
        parse: Box::new(parse),
        via: Via::Feature,
        report_id,
        length,
        wait_ms: Some(wait_ms),
        tries: Some(tries),
        ..Step::default()
    }
}

/// ATK's NearLink power-info request on report id `rid` (see the ATK X1 NearLink entries): the reply
/// echoes the request code, data from byte 7; byte 8 the level (capped at 100, 0 = off), 9 charging.
pub fn evision_power(rid: u8) -> Step {
    Step::new(pad(&[rid, 0x01, 0x00, 0x1a], 64), |f, _, _| {
        if f.len() < 10 || f[1] != 0x01 || f[2] != 0x00 {
            return None;
        }
        if f[8] == 0 {
            return Some(OFFLINE);
        }
        Some(Part::new(f[8].min(100), f[9] > 0))
    })
}

/// AJAZZ's GET_DEVICE_INFO (0x10), one 24-byte packet of it, as its own driver frames it
/// (ajazz.driveall.cn): report 0, AA <cmd> <length> <addr lo> <addr hi> 00 <last packet> 00,
/// zero-padded to the report.
pub fn ajazz_info_request(addr: u16, last: bool) -> Vec<u8> {
    vec![0x00, 0xaa, 0x10, 0x18, (addr & 0xff) as u8, (addr >> 8) as u8, 0x00, u8::from(last), 0x00]
}

/// SteelSeries' 00 B0 status request (Arctis 7+, Nova 3P/5, Nova 7, GameBuds).
pub const STATUS_REQUEST: [u8; 2] = [0x00, 0xb0];

/// AJAZZ's newer web driver (ajazz.mkbms.cn, which AJAZZ's site links for the AF82): GET device info
/// 55 AA 80 as an output report with the collection's own report id, answered 55 <AA on USB, else
/// 2.4G> 80 20 <flags> <percent> <mode> ..: flags bit 7 plugged in, with bit 6 full (shown as 100),
/// without it charging. 55 .. 80 FF FF FF means it couldn't reach the keyboard. Behind a report id
/// the answer starts one byte later.
pub fn ajazz_mkbms(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let o = if is(f, 1, 0x55) && is(f, 3, 0x80) {
        1
    } else if is(f, 0, 0x55) && is(f, 2, 0x80) {
        0
    } else {
        return None;
    };
    if f.len() < o + 40 {
        return None;
    }
    if f[o + 3] == 0xff && f[o + 4] == 0xff && f[o + 5] == 0xff {
        return Some(OFFLINE);
    }
    if f[o + 3] != 0x20 {
        return None;
    }
    let flags = f[o + 4];
    let plugged = flags & 0x80 != 0;
    let full = plugged && flags & 0x40 != 0;
    let level = if full { 100 } else { f[o + 5] };
    (1..=100).contains(&level).then(|| Part::new(level, plugged && !full))
}

/// ASUS ROG mice, as G-Helper reads them (AsusMouse.cs): 12 07 asks for the battery. The reply is
/// 12 07 .. .. <level> .. .. .. .. <charging>, one byte later behind a report id (3); FF AA = asleep,
/// or nothing paired to the receiver.
pub fn asus_mouse(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    let o = usize::from(is(f, 0, 0x03));
    if is(f, o, 0xff) && is(f, o + 1, 0xaa) {
        return Some(OFFLINE);
    }
    if f.len() < 10 + o || f[o] != 0x12 || f[o + 1] != 0x07 {
        return None;
    }
    let charging = f[o + 9] != 0;
    if f[o + 4] > 100 || (f[o + 4] == 0 && !charging) {
        return Some(OFFLINE);
    }
    Some(Part::new(f[o + 4], charging))
}

/// `asus_mouse` with the level as 0-4 quarters (Strix Impact II Wireless): x25, more than 4 is not
/// a level.
pub fn asus_mouse_quarters(f: &[u8], product_id: u16, reading: &Partial) -> Option<Part> {
    match asus_mouse(f, product_id, reading)? {
        Part::Fields(fields) => match fields.capacity {
            Some(q) if q > 4 => None,
            Some(q) => Some(Fields { capacity: Some(q * 25), ..fields }.into()),
            None => Some(fields.into()),
        },
        other => Some(other),
    }
}

// ---- SteelSeries Arctis ----

pub const STEELSERIES: u16 = 0x1038;
/// `{ usagePage: 0xffc0, usage: 0x01, interface: 3 }`.
pub const NOVA_CHANNEL: Rule = Rule { usage_page: Some(0xffc0), usage: UsageRule::Is(0x01), interface: Some(3), path: None };
/// Nova 7 models that report the level as 0-4 steps instead of percent.
pub const NOVA_DISCRETE_LEVELS: [u16; 6] = [0x2202, 0x2206, 0x220a, 0x223a, 0x227a, 0x22a4];

/// Nova 3P, Nova 5: byte 1 = link (3 = the headset is on), 3 = percent, 4 = charging.
///
/// The dongles also push messages of their own (B9 link, BB, B7) on some models, so an answer must
/// repeat its question. With the headset off the dongle repeats the last level.
pub fn nova_wireless(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 5 || f[0] != 0xb0 {
        return None;
    }
    if f[1] != 0x03 {
        return Some(OFFLINE);
    }
    Some(Part::new(clamp_percent(f[3].into()), f[4] == 0x01))
}

/// Nova 7: byte 2 the level (0-4 steps on [`NOVA_DISCRETE_LEVELS`], else percent), byte 3 the
/// state (0 off, 1 or 2 charging). The link byte 1 says 1 or 2 with the headset off.
pub fn nova7(f: &[u8], product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 4 || f[0] != 0xb0 {
        return None;
    }
    if f[1] == 0x01 || f[1] == 0x02 || f[3] == 0x00 {
        return Some(OFFLINE);
    }
    let capacity = if NOVA_DISCRETE_LEVELS.contains(&product_id) {
        scale(f[2].into(), 0.0, 4.0)
    } else {
        clamp_percent(f[2].into())
    };
    Some(Part::new(capacity, f[3] == 0x01 || f[3] == 0x02))
}

/// table.js `arctis7Level`: 06 18, the level at byte 2; 0 = the headset is off.
pub fn arctis7_level() -> Step {
    Step::new(vec![0x06, 0x18], |f, _, _| {
        if f.len() < 3 || f[0] != 0x06 || f[1] != 0x18 {
            None
        } else if f[2] == 0 {
            Some(OFFLINE)
        } else {
            Some(Part::level(clamp_percent(f[2].into())))
        }
    })
}

// ---- Logitech headsets: HID++ long report asking for the battery voltage ----

pub const LOGITECH: u16 = 0x046d;
/// `{ usagePage: 0xff43, usage: 0x0202 }`.
pub const LOGITECH_CHANNEL: Rule = Rule { usage_page: Some(0xff43), usage: UsageRule::Is(0x0202), interface: None, path: None };

/// table.js `curve(mv, pct)`: `(millivolts, percent)` points from the highest voltage down, for
/// [`from_voltage`].
pub fn curve(mv: &[f64], pct: &[f64]) -> Vec<(f64, f64)> {
    mv.iter().copied().zip(pct.iter().copied()).collect()
}

pub const G533_CURVE: [(f64, f64); 6] = [(4200.0, 100.0), (3850.0, 50.0), (3790.0, 30.0), (3750.0, 20.0), (3680.0, 5.0), (3330.0, 0.0)];
pub const G535_CURVE: [(f64, f64); 6] = [(4175.0, 100.0), (3817.0, 50.0), (3766.0, 30.0), (3730.0, 20.0), (3664.0, 5.0), (3310.0, 0.0)];
pub const G633_CURVE: [(f64, f64); 8] = [
    (4100.0, 100.0),
    (3950.0, 80.0),
    (3850.0, 60.0),
    (3750.0, 40.0),
    (3650.0, 20.0),
    (3500.0, 10.0),
    (3450.0, 5.0),
    (3300.0, 0.0),
];
/// table.js `G733_CURVES`: the G733's own curves, one per model, from G HUB's battery models
/// (battery_0afe.xml, battery.xml in the g733_0ab5 and g733_0b1f depots, read 2026-12-10, issue #402):
/// state of charge = 1 - the energy used down to that voltage / the total, sampled at 5 % steps
/// (within 3 points of the full tables). G HUB also averages samples and learns an offset, so it can
/// differ by a few percent. In JS key order (`Object.entries` lists integer keys ascending), which
/// is the order of the table entries.
pub const G733_CURVES: [(u16, [(f64, f64); 21]); 3] = [
    (0x0ab5, [(4175.0, 100.0), (4127.0, 95.0), (4086.0, 90.0), (4054.0, 85.0), (4001.0, 80.0), (3968.0, 75.0), (3944.0, 70.0), (3914.0, 65.0), (3875.0, 60.0), (3840.0, 55.0), (3818.0, 50.0), (3800.0, 45.0), (3783.0, 40.0), (3771.0, 35.0), (3759.0, 30.0), (3744.0, 25.0), (3725.0, 20.0), (3695.0, 15.0), (3675.0, 10.0), (3630.0, 5.0), (3341.0, 0.0)]),
    (0x0afe, [(3871.0, 100.0), (3850.0, 95.0), (3836.0, 90.0), (3825.0, 85.0), (3814.0, 80.0), (3805.0, 75.0), (3797.0, 70.0), (3790.0, 65.0), (3783.0, 60.0), (3777.0, 55.0), (3768.0, 50.0), (3755.0, 45.0), (3745.0, 40.0), (3736.0, 35.0), (3725.0, 30.0), (3709.0, 25.0), (3688.0, 20.0), (3683.0, 15.0), (3678.0, 10.0), (3626.0, 5.0), (3460.0, 0.0)]),
    (0x0b1f, [(4107.0, 100.0), (4063.0, 95.0), (4024.0, 90.0), (3978.0, 85.0), (3961.0, 80.0), (3934.0, 75.0), (3902.0, 70.0), (3860.0, 65.0), (3837.0, 60.0), (3819.0, 55.0), (3804.0, 50.0), (3791.0, 45.0), (3780.0, 40.0), (3769.0, 35.0), (3752.0, 30.0), (3734.0, 25.0), (3719.0, 20.0), (3693.0, 15.0), (3681.0, 10.0), (3640.0, 5.0), (3309.0, 0.0)]),
];
pub const GPRO_CURVE: [(f64, f64); 6] = [(4150.0, 100.0), (3830.0, 50.0), (3780.0, 30.0), (3740.0, 20.0), (3670.0, 5.0), (3320.0, 0.0)];
/// table.js `PRO_X_WIRELESS_CURVE`: the PRO X Wireless's own curve, from G HUB's battery model for it
/// (pro_x_wireless_headset_battery.xml, pid 0x0aba, in the pro_headset depot, read 2026-12-19, issue
/// #550), sampled like the G733's. GPRO_CURVE (HeadsetControl, "similar hardware to G533") read it
/// about 20 points low: 3766 mV gave 26 %, G HUB 47 %.
pub const PRO_X_WIRELESS_CURVE: [(f64, f64); 21] = [(4102.0, 100.0), (4046.0, 95.0), (3993.0, 90.0), (3950.0, 85.0), (3916.0, 80.0), (3877.0, 75.0), (3838.0, 70.0), (3809.0, 65.0), (3789.0, 60.0), (3772.0, 55.0), (3759.0, 50.0), (3747.0, 45.0), (3736.0, 40.0), (3722.0, 35.0), (3707.0, 30.0), (3687.0, 25.0), (3661.0, 20.0), (3644.0, 15.0), (3549.0, 10.0), (3427.0, 5.0), (3293.0, 0.0)];

/// HID++ 11 FF <feature index> <function> asking a Logitech headset for its voltage. HeadsetControl
/// reads an error answer as the headset being offline. Answers and errors repeat the request's
/// feature index and function, which keeps out G HUB's traffic. A voltage below the curve's last
/// point is off (no real cell reads this low).
pub fn hidpp_voltage_step(command: [u8; 2], points: &[(f64, f64)]) -> Step {
    let points = points.to_vec();
    Step::new(pad(&[0x11, 0xff, command[0], command[1]], 20), move |f, _, _| {
        if f.len() < 7 || (f[0] != 0x11 && f[0] != 0x10) || points.is_empty() {
            return None;
        }
        if f[2] == 0xff {
            return (f[3] == command[0] && f[4] == command[1]).then_some(OFFLINE);
        }
        if f[2] != command[0] || f[3] != command[1] {
            return None;
        }
        let mv = (u32::from(f[4]) << 8) | u32::from(f[5]);
        if f64::from(mv) < points[points.len() - 1].0 {
            return Some(OFFLINE);
        }
        Some(Fields::new(from_voltage(f64::from(mv), &points), f[6] == 0x03).with_voltage(mv).into())
    })
}

// ---- HyperX ----

pub const HP: u16 = 0x03f0;
pub const KINGSTON: u16 = 0x0951;
/// The Cloud Flight reports more than this while it charges.
pub const CLOUD_FLIGHT_CHARGING_MV: u32 = 0x100b;
pub const CLOUD_FLIGHT_CURVE: [(f64, f64); 6] = [(3975.0, 100.0), (3900.0, 80.0), (3800.0, 50.0), (3700.0, 25.0), (3648.0, 8.0), (0.0, 0.0)];

/// table.js `hyperxCharging`: the charging answers of HyperX's dongles, 1 charging, 2 full. A 0 looks
/// the same as our own question handed back, so it isn't taken for an answer and charging stays unknown.
pub fn hyperx_charging(state: u8) -> Option<Part> {
    match state {
        1 => Some(Part::charging(true)),
        2 => Some(Part::charging(false)),
        _ => None,
    }
}

/// table.js `hyperxCloud3Steps`, the Cloud III and Cloud II Core: 66 89 gives <mV hi> <mV lo> <level>
/// at bytes 2-4 (above 100 = off). While the headset is asleep or off the dongle answers 66 89 00 00 00
/// (issue #601), and it can send the same frame before the real answer, so it is skipped: with nothing
/// after it the headset isn't answering. 66 8A asks for charging.
pub fn hyperx_cloud3_steps() -> Vec<Step> {
    vec![
        Step::new(pad(&[0x66, 0x89], 52), |f, _, _| {
            if f.len() < 5 || f[0] != 0x66 || f[1] != 0x89 || f[2..5] == [0, 0, 0] {
                None
            } else if f[4] > 100 {
                Some(OFFLINE)
            } else {
                Some(Part::level(f[4]))
            }
        }),
        Step::new(pad(&[0x66, 0x8a], 52), |f, _, _| {
            if f.len() < 3 || f[0] != 0x66 || (f[1] != 0x8a && f[1] != 0x0c) {
                return None;
            }
            hyperx_charging(f[2])
        })
        .with_timeout(400)
        .optional(),
    ]
}

/// table.js `hyperx01c0Level`: Cloud III S, Stinger 3, MIX 2: 0c 02 03 01 00 <question> on collection
/// 0x01C0, the answer at byte 6. (upgrade-electron 4304fbe)
pub fn hyperx_01c0_level() -> Step {
    // a level of 0 with nothing behind it is our own question handed back
    Step::new(pad(&[0x0c, 0x02, 0x03, 0x01, 0x00, 0x06], 52), |f, _, _| {
        if f.len() < 7 || f[0] != 0x0c || f[5] != 0x06 || f[6..].iter().take(3).all(|&b| b == 0) {
            None
        } else if f[6] > 100 {
            Some(OFFLINE)
        } else {
            Some(Part::level(f[6]))
        }
    })
}

/// table.js `hyperx01c0Charging`.
pub fn hyperx_01c0_charging() -> Step {
    Step::new(pad(&[0x0c, 0x02, 0x03, 0x01, 0x00, 0x48], 52), |f, _, _| {
        if f.len() < 7 || f[0] != 0x0c || f[5] != 0x48 {
            return None;
        }
        hyperx_charging(f[6])
    })
    .with_timeout(400)
    .optional()
}

/// table.js `cloud2Level`: the Cloud II's level answer has the cell's millivolts at bytes 5-6; all zero
/// is no reading.
pub fn cloud2_level(f: &[u8]) -> Option<Part> {
    if f.len() < 8 || f[5..8] == [0, 0, 0] || f[7] > 100 {
        return None;
    }
    Some(Part::level(f[7]))
}

/// The Cloud II Wireless request 06 FF BB <command> 00, padded to `length` (JS default 52; the
/// Cloud Stinger 2 Wireless takes 20). The reply echoes 06 FF BB <command>; `parse` gets the frame.
pub fn cloud2_step(command: u8, parse: impl Fn(&[u8]) -> Option<Part> + Send + Sync + 'static, length: usize) -> Step {
    Step::new(pad(&[0x06, 0xff, 0xbb, command, 0x00], length), move |f, _, _| {
        if f.len() < 8 || f[0] != 0x06 || f[1] != 0xff || f[2] != 0xbb || f[3] != command {
            return None;
        }
        parse(f)
    })
}

// ---- Corsair "Bragi" headsets: properties read with GET, from HeadsetControl's corsair_void_v2w
// and corsair_virtuoso_xt. ----

/// Bragi target: the receiver (or a device on its own cable).
pub const BRAGI_RECEIVER: u8 = 0x08;
/// Bragi target: the headset (or mouse, keyboard) behind the receiver.
pub const BRAGI_HEADSET: u8 = 0x09;
pub const BRAGI_GET: u8 = 0x02;

/// A Bragi GET of `property` from `target` (HeadsetControl corsair_void_v2w, corsair_virtuoso_xt).
/// A leading 0 (`prefix` `[0x00]`, 65 bytes) is the Linux framing HeadsetControl and OpenLinkHub
/// send; on Windows the Bragi headset receivers only take report id 2 at 64 bytes (`prefix` empty,
/// issue #514), so their entries pass no prefix. Replies: [0] 0x01, [1] 0x00 receiver / 0x01 headset, [2] command echo,
/// [3] status, [4..5] the value (little-endian), which `parse` gets. Status 0x05 ("no such
/// property") is the receiver answering for a headset that isn't there.
pub fn bragi_step(prefix: &[u8], target: u8, property: u8, parse: impl Fn(u16) -> Option<Part> + Send + Sync + 'static) -> Step {
    let unnumbered = !prefix.is_empty();
    let mut request = prefix.to_vec();
    request.extend_from_slice(&[0x02, target, BRAGI_GET, property, 0x00]);
    let source = if target == BRAGI_HEADSET { 0x01 } else { 0x00 };
    Step::new(pad(&request, if unnumbered { 65 } else { 64 }), move |f, _, _| {
        if f.len() < 6 || f[0] != 0x01 || f[2] != BRAGI_GET {
            return None;
        }
        if f[1] != source {
            return (f[3] == 0x05).then_some(OFFLINE);
        }
        if f[3] == 0x05 {
            return Some(OFFLINE);
        }
        if f[3] == 0x00 {
            parse(u16::from(f[4]) | (u16::from(f[5]) << 8))
        } else {
            None
        }
    })
}

/// The battery is property 0x0f, in tenths of a percent. The reply doesn't repeat the property, so
/// a value outside 10-1000 (another program's answer, e.g. a charging state) is skipped.
pub fn bragi_battery(value: u16) -> Option<Part> {
    (10..=1000).contains(&value).then(|| Part::level(clamp_percent(js_round(f64::from(value) / 10.0) as i64)))
}

/// OpenLinkHub's framing for Corsair mouse and keyboard dongles and for those devices on their
/// cable (slipstream, k65plusWdongle and the *WU packages: transfer(), getBatterLevel()): 00 <target>
/// 02 <property>, 65 bytes; the reply is <source> 02 <error> <value lo> <value hi>. HaloBattery
/// checked it on hardware: 01 02 00 e8 03 = 100 % on a K65 PLUS dongle, 01 02 00 26 02 = 55 % on a
/// Dark Core RGB Pro SE. Error 5 = nothing behind the receiver. It differs from the headset framing
/// ([`bragi_step`]), whose replies these devices' captures don't fit, so that one stays only as a
/// fallback. The answer comes from 00 for target 0x08 (the device itself) and from 01 for target
/// 0x09 (the device behind the receiver), as HaloBattery checks it; a receiver's own answer to iCUE
/// on this channel is not taken for the mouse.
pub fn olh_step(target: u8, property: u8, parse: impl Fn(u16) -> Option<Part> + Send + Sync + 'static) -> Step {
    let source = i32::from(target) - 0x08;
    Step::new(pad(&[0x00, target, BRAGI_GET, property], 65), move |f, _, _| {
        if f.len() < 5 || i32::from(f[0]) != source || f[1] != BRAGI_GET {
            return None;
        }
        if f[2] == 0x05 {
            return Some(OFFLINE);
        }
        if f[2] == 0x00 {
            parse(u16::from(f[3]) | (u16::from(f[4]) << 8))
        } else {
            None
        }
    })
}

/// HyperX Cloud Alpha Wireless: 21 BB <command>, 31 bytes; the reply echoes 21 BB <command>.
/// `parse` gets the frame and the reading so far.
pub fn alpha_step(command: u8, parse: impl Fn(&[u8], &Partial) -> Option<Part> + Send + Sync + 'static) -> Step {
    Step::new(pad(&[0x21, 0xbb, command], 31), move |f, _, sofar| {
        if f.len() < 4 || f[0] != 0x21 || f[1] != 0xbb || f[2] != command {
            return None;
        }
        parse(f, sofar)
    })
}

/// table.js `hyperxAlphaSteps`: the Cloud Alpha Wireless's link, charging and level.
pub fn hyperx_alpha_steps() -> Vec<Step> {
    vec![
        alpha_step(0x03, |f, _| Some(if f[3] == 0x01 { OFFLINE } else { Part::empty() })),
        alpha_step(0x0c, |f, _| Some(Part::charging(f[3] == 0x01))),
        // A level of 0 is not a reading: a headset that flat can't answer. HeadsetControl skips
        // the level while charging; with the headset off the dongle answers 0 too.
        alpha_step(0x0b, |f, sofar| {
            Some(if f[3] > 0 {
                Part::level(clamp_percent(f[3].into()))
            } else if sofar.charging == Some(true) {
                Part::empty()
            } else {
                OFFLINE
            })
        }),
    ]
}

/// SteelSeries Aerox and Prime: byte 1 has the charging flag on top and the level in 5 % steps from
/// 1. rivalcfg reads a level outside 0-100 (a raw 0 from the dongle) as the mouse being off.
pub fn aerox_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 2 {
        return None;
    }
    let level = (i32::from(f[1] & 0x7f) - 1) * 5;
    if !(0..=100).contains(&level) {
        return Some(OFFLINE);
    }
    Some(Part::new(level as u8, f[1] & 0x80 != 0))
}

/// table.js `aeroxMouse`: a mouse's answer repeats its command `echo`; 40 FF is the dongle saying the
/// mouse is away (rivalcfg #187). The rest is SteelSeries GG's own traffic on the same channel: 61 ..
/// and AA .. answers, <command> 00 acks (steel-mouse issue 23, OpenMouse docs/steelseries-testing.md).
pub fn aerox_mouse(echo: u8) -> impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static {
    move |f: &[u8], product_id: u16, reading: &Partial| {
        if f.len() < 2 {
            None
        } else if f[0] == 0x40 && f[1] == 0xff {
            Some(OFFLINE)
        } else if f[0] != echo {
            None
        } else {
            aerox_battery(f, product_id, reading)
        }
    }
}

/// Razer's headset frame (report 2, 64 bytes, XOR of bytes 0-61 in byte 62). Domain 0x80 asks a
/// receiver for the headset behind it; 0x00 asks a headset on its own cable (JS default 0x80).
pub fn razer_headset_request(command: u8, domain: u8) -> Vec<u8> {
    let mut r = pad(&[0x02, 0x00, 0x60, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, domain, command], 64);
    r[62] = r[..62].iter().fold(0, |x, b| x ^ b);
    r
}

/// The same Razer frame from the BlackShark V2 HyperSpeed and Kraken V4 (HaloBattery #86 and the
/// Kraken V4 owner; arkady-emelyanov/blackshark-battery dongle.rs; OpenRGB MR 3042). Their replies
/// don't always carry the 02 at byte 1 the V3's do, so it isn't required; a cable may answer as 0x80.
/// Class 0x21 is the battery: the level at byte 13, 0 or above 100 = off.
pub fn razer_media_tek(domain: u8) -> Step {
    Step::new(razer_headset_request(0x21, domain), move |f, _, _| {
        if f.len() < 14
            || f[0] != 0x02
            || (f[2] & 0xe0) != 0x60
            || (f[9] != domain && f[9] != 0x80)
            || f[10] != 0x21
            || (f[11] != 0x01 && f[11] != 0x02)
            || f[12] != 0x01
        {
            return None;
        }
        Some(if f[13] == 0 || f[13] > 100 { OFFLINE } else { Part::level(f[13]) })
    })
}

/// table.js `razerCharging`: class 0x2A of the same frame, 1 = on the cable and charging, 0 = not.
pub fn razer_charging(domain: u8) -> Step {
    Step::new(razer_headset_request(0x2a, domain), move |f, _, _| {
        if f.len() < 14
            || f[0] != 0x02
            || (f[2] & 0xe0) != 0x60
            || (f[9] != domain && f[9] != 0x80)
            || f[10] != 0x2a
            || (f[11] != 0x01 && f[11] != 0x02)
            || f[12] != 0x01
            || f[13] > 1
        {
            return None;
        }
        Some(Part::charging(f[13] == 1))
    })
    .with_timeout(600)
    .optional()
}

/// The "Avnera" feature exchange of several headset dongles: a request sent as feature report 0xFF,
/// then feature report 0xFF read back until the answer is there (FF 01 = nothing fresh yet).
/// JS defaults: `wait_ms` 50, `tries` 5.
pub fn avnera_step(
    request: &[u8],
    parse: impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static,
    wait_ms: u64,
    tries: u32,
) -> Step {
    feature_step(pad(request, 64), 0xff, 64, wait_ms, tries, parse)
}

/// A Li-ion cell, for headsets that only report millivolts.
pub const LI_ION: [(f64, f64); 8] = [
    (4150.0, 100.0),
    (4000.0, 85.0),
    (3900.0, 70.0),
    (3800.0, 55.0),
    (3700.0, 35.0),
    (3600.0, 20.0),
    (3500.0, 8.0),
    (3320.0, 0.0),
];

/// Logitech's newer headsets answer a fixed-index battery request on 0xFFA0 (HeadsetControl #581
/// for the G325, its logitech_gpro_x2_lightspeed legacy request for the PRO X 2).
pub const LOGITECH_CENTURION: Rule = Rule { usage_page: Some(0xffa0), usage: UsageRule::Is(0x01), interface: Some(3), path: None };

/// The battery feature's index, passed from the lookup step to the battery step.
pub const CENTURION_BATTERY: &str = "_battery";

fn is_centurion(f: &[u8], length: usize) -> bool {
    f.len() >= length && f[0] == 0x50 && f[1] == 0x23
}

/// The bridge event 03 00 00 00 and the refusal FF 03 1A: the headset isn't there.
fn centurion_off(f: &[u8]) -> bool {
    f[4..8] == [0x03, 0, 0, 0] || f[4..7] == [0xff, 0x03, 0x1a]
}

fn centurion_level(level: u8, state: u8) -> Option<Part> {
    (1..=100).contains(&level).then(|| Part::new(level, state == 1 || state == 2))
}

fn centurion_index(reading: &Partial) -> Option<u8> {
    reading.scratch_value(CENTURION_BATTERY).filter(|&i| i != 0).map(|i| i as u8)
}

fn centurion_found(index: u8) -> Option<Part> {
    (index != 0).then(|| Fields::default().with_scratch(CENTURION_BATTERY, i64::from(index)).into())
}

/// Report 50 of Logitech's newer headsets: 50 23 <length> 00 <payload>. The headset is asked where its
/// battery feature 0x0104 is, then for <level> <the level in tens, as G HUB shows it> <state>: 1 and 2
/// charging, 3 full. Behind a receiver the payload goes through its bridge at index 3; on its own cable
/// there is no bridge ([`centurion_cable_steps`]). Software id 0x0a, so G HUB's own answers (0x0b, 0x0f)
/// are skipped. The JS default for `level_at` is 11. (upgrade-electron 4304fbe)
pub fn centurion_steps(level_at: usize) -> Vec<Step> {
    vec![
        Step::new(pad(&[0x50, 0x23, 0x0a, 0x00, 0x03, 0x1a, 0x00, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04], 64), |f, _, _| {
            if !is_centurion(f, 12) {
                None
            } else if centurion_off(f) {
                Some(OFFLINE)
            } else if f[4] != 0x03 || f[5] != 0x10 || f[9] != 0x00 || f[10] != 0x0a {
                None
            } else {
                centurion_found(f[11])
            }
        }),
        Step::skippable(
            |r| Some(pad(&[0x50, 0x23, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, centurion_index(r)?, 0x0a], 64)),
            move |f, _, r| {
                if !is_centurion(f, 14) {
                    None
                } else if centurion_off(f) {
                    Some(OFFLINE)
                } else if f[4] != 0x03 || f[5] != 0x10 || Some(f[9]) != centurion_index(r) || f[10] != 0x0a {
                    None
                } else {
                    centurion_level(f[level_at], f[13])
                }
            },
        ),
    ]
}

/// table.js `centurionCableSteps`: the same questions to a headset on its own cable, without the bridge.
pub fn centurion_cable_steps() -> Vec<Step> {
    vec![
        // a length of 5 is our own question handed back
        Step::new(pad(&[0x50, 0x23, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04], 64), |f, _, _| {
            if !is_centurion(f, 7) || f[2] == 0x05 || f[4] != 0x00 || f[5] != 0x0a {
                return None;
            }
            centurion_found(f[6])
        }),
        Step::skippable(
            |r| Some(pad(&[0x50, 0x23, 0x03, 0x00, centurion_index(r)?, 0x0a], 64)),
            |f, _, r| {
                if !is_centurion(f, 9) || Some(f[4]) != centurion_index(r) || f[5] != 0x0a {
                    return None;
                }
                centurion_level(f[6], f[8])
            },
        ),
    ]
}

/// The G325's old fixed question, now its fallback: the battery at index 7.
pub fn centurion_fixed_step() -> Step {
    Step::new(pad(&[0x50, 0x23, 0x0b, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x07, 0x0a], 64), |f, _, _| {
        if !is_centurion(f, 14) || f[2] != 0x0b || f[5] != 0x10 || f[9] != 0x07 {
            return None;
        }
        centurion_level(f[12], f[13])
    })
}

/// EPOS "Capricorn" datagrams (hiyufan/eposctl, MIT: decompiled from EPOS Gaming Suite, checked on
/// an H3PRO dongle): report 1 on FFFF/0001, 01 EB FE 01 00 <kind> <node> <body length> <CRC-8 of
/// the body, poly 07 init FF> 00 <group> <command> <values>, all u16 little-endian. Group 12 command
/// 03 is the battery percent; node 4 is the headset; kind 3005 means it couldn't reach the headset.
pub fn epos_crc(bytes: &[u8]) -> u8 {
    let mut c: u8 = 0xff;
    for &b in bytes {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

/// The body of EPOS's battery request: group 12, command 03.
pub const EPOS_BATTERY_BODY: [u8; 4] = [0x12, 0x00, 0x03, 0x00];

/// The answer to [`EPOS_BATTERY_BODY`] from node 4 (the headset), CRC checked; kind 3005 = the
/// dongle couldn't reach the headset.
pub fn epos_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 19 || f[0] != 0x01 || f[1] != 0xeb || f[2] != 0xfe {
        return None;
    }
    let length = usize::from(f[9]) | (usize::from(f[10]) << 8);
    if length < 4 || 13 + length > f.len() || f[13] != 0x12 || f[14] != 0 || f[15] != 0x03 || f[16] != 0 {
        return None;
    }
    if f[5] == 0x05 && f[6] == 0x30 {
        return Some(OFFLINE);
    }
    if length < 6 || f[7] != 4 || epos_crc(&f[13..13 + length]) != f[11] || f[17] > 100 {
        return None;
    }
    Some(Part::level(f[17]))
}

/// The sequence byte of [`jabra_step`]'s request, echoed in the reply.
pub const JABRA_SEQ: u8 = 0x5a;

/// Jabra's GN protocol: report 5, GET battery (0x46 = GET, 6 bytes) of 0x12 0x02. `dst` 0x04 is the
/// headset behind a Link dongle, 0x08 a headset on its own USB (HeadsetControl
/// jabra_gnp_protocol.hpp). An error reply FE F3/F4/F5 means the headset isn't there.
pub fn jabra_step(dst: u8) -> Step {
    Step::new(pad(&[0x05, dst, 0x00, JABRA_SEQ, 0x46, 0x12, 0x02], 64), |f, _, _| {
        if f.len() < 9 || f[0] != 0x05 || (f[4] >> 6) != 3 || f[3] != JABRA_SEQ {
            return None;
        }
        if f[5] == 0xfe {
            return [0xf3, 0xf4, 0xf5].contains(&f[6]).then_some(OFFLINE);
        }
        if f[5] != 0x12 || f[6] != 0x02 {
            return None;
        }
        (1..=100).contains(&f[8]).then(|| Part::new(f[8], f[7] & 0x01 != 0))
    })
}

/// The scratch key the NuPhy entry's GetBase step passes the keyboard's mode in (JS `_nuphyMode`).
pub const NUPHY_MODE: &str = "_nuphyMode";

/// NuPhy IO's GetFunc request for one byte at offset `off`: 55 05 00 <sum> 01 <off lo> <off hi> 00,
/// after the zero report id.
pub fn nuphy_func_request(off: u16) -> Vec<u8> {
    let (lo, hi) = ((off & 0xff) as u8, (off >> 8) as u8);
    vec![0x00, 0x55, 0x05, 0x00, 1u8.wrapping_add(lo).wrapping_add(hi), 0x01, lo, hi, 0x00]
}

/// The battery byte of the keyboard's current mode (NuPhy IO getBatteryState: mode x 64 + 32); mode
/// 0 when GetBase gave none.
pub fn nuphy_offset(reading: &Partial) -> u16 {
    let mode = reading.scratch_value(NUPHY_MODE).unwrap_or(0);
    mode.wrapping_mul(64).wrapping_add(32) as u16
}

/// What the NuPhy U1 dongle's refusal means (the AK820 Pro's words too).
pub const NUPHY_NO_LEVEL: &str = "keyboard gives no battery level over its 2.4 GHz dongle";

/// table.js `nuphyRefused`: the U1 dongle 19f5:2620 refuses NuPhy IO's reads: on a real Air75 V3
/// ISO Dongle it answered GetBase and GetFunc (offsets 20, 60, A0) with AA <cmd> FF <the request's
/// bytes 3-7> and no data, and pushed nothing (found by fanatic789, PR #450).
pub fn nuphy_refused(f: &[u8], cmd: u8, product_id: u16) -> bool {
    product_id == 0x2620 && f.len() >= 3 && f[0] == 0xaa && f[1] == cmd && f[2] == 0xff
}

/// table.js `nuphySum`: NuPhy's sum, over the bytes as sent.
pub fn nuphy_sum(f: &[u8]) -> bool {
    f.len() > 4 && f[4..].iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) == f[3]
}

/// NuPhy IO's GetFunc 05 reply for the battery byte at offset `off` (see the NuPhy entry):
/// AA 05 <key> <sum of bytes 4..> 01 <off lo> <off hi> 00 <value XOR key>: percent in bits 0-6, charging
/// in bit 7. The key is 0 on a cable; dongles may use one (MyFinder; upgrade-electron 584ef59). JS default `off` 0x20 (mode 0). The U1 dongle's refusal fails the read
/// ([`NUPHY_NO_LEVEL`], JS throws it).
pub fn nuphy_battery(f: &[u8], off: u16, product_id: u16) -> Option<Part> {
    if nuphy_refused(f, 0x05, product_id) {
        return Some(Part::fail(NUPHY_NO_LEVEL));
    }
    if f.len() < 9
        || f[0] != 0xaa
        || f[1] != 0x05
        || f[4] != 1
        || u16::from(f[5]) != (off & 0xff)
        || u16::from(f[6]) != (off >> 8)
        || f[7] != 0
    {
        return None;
    }
    if !nuphy_sum(f) {
        return None;
    }
    let value = f[8] ^ f[2];
    level_in(value & 0x7f, value & 0x80 != 0)
}

/// JS `qhwSeq`: the running sequence byte of [`qhw_request`] (module state, shared by all devices).
static QHW_SEQ: AtomicU8 = AtomicU8::new(0);

/// MCHOSE QHW battery request (see the K87 V3 entry): 4D 01 03 00 04 09 00 <seq> <xor of bytes 2-7>,
/// with a running sequence byte (1 on the first call).
pub fn qhw_request() -> Vec<u8> {
    let seq = QHW_SEQ.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    let mut f = vec![0x4d, 1, 3, 0, 4, 9, 0, seq];
    let check = f[2..].iter().fold(0, |x, b| x ^ b);
    f.push(check);
    f
}

/// HECATE G5 Max reply, as HECATE's own app reads it (Connecter_G5Max::TryHandleDeviceParam,
/// HECATE 1.2.0, read 2026-12-01): <report> 35 BB <length, counted from the next byte> 00 <linked>
/// <level> <charge>. On the receiver (D0) <linked> 1 is the headset on the air and anything else is
/// the headset off; on the cable (E0) it is always there. The level is <level> % 101; charging only
/// when <charge> % 3 == 1 (2 is full). A length of 1 is the request read back.
/// The G3 MAX dock says 0 there with the headset on (D0 35 BB 0A 00 00 49 00 = 73 %, EdifierGuard's
/// capture), so for the G3 MAX (`link_always_said` false) only a 0 without a level is off.
pub fn hecate_battery(f: &[u8], report: u8, link_always_said: bool) -> Option<Part> {
    if f.len() < 8 || f[0] != report || f[1] != 0x35 || f[2] != 0xbb || f[3] < 3 || f[4] != 0 {
        return None;
    }
    if report == 0xd0 && f[5] != 1 && (link_always_said || f[6] == 0) {
        return Some(OFFLINE);
    }
    let level = f[6] % 101;
    if level < 1 {
        return None;
    }
    Some(if f[3] >= 4 { Part::new(level, f[7] % 3 == 1) } else { Part::level(level) })
}

/// A HECATE G5 Max entry (issue #310): HECATE's app picks the collections by their Windows path
/// (its device JSON: hid_for_device for the request, `query`; hid_for_led for the ED 01 wake-up,
/// `wake`); 0xFF02/0x0002 stays as a fallback. One family, so the headset on its cable joins its
/// receiver's or base's card. `query` and `wake` are path patterns (`"(?i)mi_03&col03"`). The JS
/// `extra` argument (`{ wired: true }`) is struct update: `Entry { wired: true, ..hecate(..) }`.
pub fn hecate(name: &str, product_ids: &[u16], report: u8, query: &str, wake: &str) -> Entry {
    Entry {
        family: Some("HECATE G5 Max".to_string()),
        channel: Some(vec![Rule::path(query), Rule::page(0xff02).usage(0x02)]),
        steps: vec![Step::new(vec![report, 0x35, 0xbb, 0x01, 0x00], move |f, _, _| hecate_battery(f, report, true))],
        wake: Some(Wake { channel: vec![Rule::path(wake)], request: vec![0xed, 0x01], wait_ms: Some(200) }),
        ..Entry::new(name, "headset", 0x35bb, product_ids)
    }
}

/// [`hecate`] with the JS `{ family: 'HECATE G3 Max' }` extra: its own family and link byte.
pub fn hecate_g3_max(name: &str, product_ids: &[u16], report: u8, query: &str, wake: &str) -> Entry {
    Entry {
        family: Some("HECATE G3 Max".to_string()),
        steps: vec![Step::new(vec![report, 0x35, 0xbb, 0x01, 0x00], move |f, _, _| hecate_battery(f, report, false))],
        ..hecate(name, product_ids, report, query, wake)
    }
}

/// The Keychron Link-KM's answer to B2: `{}` when a Nape Pro (pid 0440 in Keychron's product list)
/// is linked in one of its slots, OFFLINE when it has a slot but isn't linked (another mouse on the same
/// receiver must not lend it its level), `None` when it has none. Each slot (at bytes 2, 7, 12): vid lo hi, pid lo hi, status
/// (Keychron Launcher: getVpid([re[3],re[2]],[re[5],re[4]])).
pub fn nape_linked(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 17 || f[0] != 0xb2 {
        return None;
    }
    [2usize, 7, 12]
        .into_iter()
        .find(|&o| u16::from_le_bytes([f[o + 2], f[o + 3]]) == 0x0440)
        .map(|slot| if f[slot + 4] == 1 { Part::empty() } else { OFFLINE })
}

/// MCHOSE's 55 65 status, as its M HUB reads it: 2 on battery, 3 charging, 4 full, 26 asleep. A
/// 55 0A frame is the dongle saying the headset is off (HeadsetControl fifine_ht6, the same protocol).
pub fn mchose_status(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 4 || f[0] != 0x55 {
        return None;
    }
    if f[1] == 0x0a {
        return Some(OFFLINE);
    }
    if f[1] != 0x65 {
        return None;
    }
    if f[3] == 26 {
        return Some(OFFLINE);
    }
    if f[3] < 2 || f[3] > 4 || f[2] < 1 {
        return None;
    }
    Some(Part::new(clamp_percent(f[2].into()), f[3] == 3))
}

/// table.js `bragiCharge`: the charging property 0x10, 1 charging, 2 on battery, 3 full.
pub fn bragi_charge(value: u16) -> Option<Part> {
    match value {
        1 => Some(Part::charging(true)),
        2 | 3 => Some(Part::charging(false)),
        _ => None,
    }
}

/// The parser of a Corsair Slipstream V2 reply from `endpoint`: <endpoint> .. 01 02 <status> <lo>
/// <hi> (status other than 0 = off); `parse` gets the value (the battery in tenths of a percent,
/// [`bragi_battery`], or [`bragi_charge`]).
pub fn slipstream_v2(endpoint: u8, parse: fn(u16) -> Option<Part>) -> impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static {
    move |f: &[u8], _product_id: u16, _reading: &Partial| {
        if f.len() < 7 || f[0] != endpoint || f[2] != 0x01 || f[3] != 0x02 {
            return None;
        }
        if f[4] != 0x00 {
            return Some(OFFLINE);
        }
        parse(u16::from(f[5]) | (u16::from(f[6]) << 8))
    }
}

/// table.js `levelIn`: a level of 1-100 with its charging state, else no answer.
pub fn level_in(level: u8, charging: bool) -> Option<Part> {
    (1..=100).contains(&level).then(|| Part::new(level, charging))
}

/// table.js `vanguardCable`: a VANGUARD keyboard on its cable, asked with session `session`; the answer has 00
/// where the receiver has 01. On its cable it can't be off: an error answer means the other session byte is the
/// right one. (upgrade-electron 45c0635, 91ad1cf)
pub fn vanguard_cable(session: u8) -> Vec<Step> {
    let step = |property: u8, parse: fn(u16) -> Option<Part>| {
        Step::new(pad(&[0x00, 0x00, 0x01, session, 0x02, property], 65), move |f, _, _| {
            if f.len() < 7 || f[0] != 0x00 || f[2] > 0x01 || f[3] != 0x02 || f[4] != 0x00 {
                return None;
            }
            parse(u16::from(f[5]) | (u16::from(f[6]) << 8))
        })
    };
    vec![step(0x0f, bragi_battery), step(0x10, bragi_charge).with_timeout(600).optional()]
}

/// What [`read_msg_pack`] reads.
#[derive(Debug, Clone, PartialEq)]
pub enum MsgPack {
    Nil,
    Bool(bool),
    Int(i64),
    Text(String),
    List(Vec<MsgPack>),
    Map(Vec<(MsgPack, MsgPack)>),
}

impl MsgPack {
    /// JS `message.key` (the last one, when a key comes twice).
    fn get(&self, key: &str) -> Option<&MsgPack> {
        match self {
            MsgPack::Map(pairs) => pairs.iter().rev().find(|(k, _)| matches!(k, MsgPack::Text(t) if t == key)).map(|(_, v)| v),
            _ => None,
        }
    }
    fn int(&self, key: &str) -> Option<i64> {
        match self.get(key) {
            Some(MsgPack::Int(v)) => Some(*v),
            _ => None,
        }
    }
    /// JS truthiness.
    fn truthy(&self) -> bool {
        match self {
            MsgPack::Nil => false,
            MsgPack::Bool(b) => *b,
            MsgPack::Int(v) => *v != 0,
            MsgPack::Text(t) => !t.is_empty(),
            MsgPack::List(_) | MsgPack::Map(_) => true,
        }
    }
}

/// LeadJoy's answers: A5 <length> CC <MessagePack> <sum of the bytes before it>. Only what they use is read:
/// small maps, short strings and small integers; `None` for anything else.
pub fn read_msg_pack(bytes: &[u8]) -> Option<MsgPack> {
    fn value(b: &mut std::slice::Iter<'_, u8>) -> Option<MsgPack> {
        let mut next = || b.next().copied();
        let first = next()?;
        Some(match first {
            0x00..=0x7f => MsgPack::Int(first.into()),
            0xe0..=0xff => MsgPack::Int(i64::from(first) - 256),
            0x80..=0x8f => MsgPack::Map((0..first & 0x0f).map(|_| Some((value(b)?, value(b)?))).collect::<Option<_>>()?),
            0x90..=0x9f => MsgPack::List((0..first & 0x0f).map(|_| value(b)).collect::<Option<_>>()?),
            0xa0..=0xbf => MsgPack::Text((0..first & 0x1f).map(|_| next().map(char::from)).collect::<Option<_>>()?),
            0xc0 => MsgPack::Nil,
            0xc2 | 0xc3 => MsgPack::Bool(first == 0xc3),
            0xcc | 0xd0 => MsgPack::Int(next()?.into()),
            0xcd | 0xd1 => MsgPack::Int((i64::from(next()?) << 8) | i64::from(next()?)),
            _ => return None,
        })
    }
    value(&mut bytes.iter())
}

/// table.js `leadjoyBattery`: {c: 14, r: {mb: <percent>, cs: <1 charging>}}, no error `e`.
pub fn leadjoy_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 6 || f[0] != 0xa5 || f[2] != 0xcc {
        return None;
    }
    let message = read_msg_pack(&f[3..])?;
    if message.int("c") != Some(14) || message.get("e").is_some_and(MsgPack::truthy) {
        return None;
    }
    let r = message.get("r")?;
    level_in(u8::try_from(r.int("mb")?).ok()?, r.int("cs") == Some(1))
}

/// table.js `mojhonStep`: 00 A5 04 04 AD -> A5 06 04 <level> <1 charging> <sum>.
pub fn mojhon_step() -> Step {
    Step::new(pad(&[0x00, 0xa5, 0x04, 0x04, 0xad], 65), |f, _, _| {
        if f.len() < 6 || f[..3] != [0xa5, 0x06, 0x04] || f[5] != f[..5].iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) {
            return None;
        }
        level_in(f[3], f[4] == 1)
    })
}

/// table.js `BEITONG_S`.
const BEITONG_S: [u8; 16] = [0x0, 0xa, 0x6, 0xf, 0x1, 0xc, 0x2, 0x9, 0xe, 0x3, 0x7, 0xd, 0x4, 0xb, 0x5, 0x8];

fn beitong_decode(b: u8) -> u8 {
    let high = BEITONG_S.iter().position(|&s| s == b >> 4).unwrap_or(0) as u8; // every nibble is in the table
    (high << 4) | ((b & 0x0f) ^ 0x08)
}

/// BEITONG's plain frame: 02 15 <percent> .. <1 = charging in the low nibble>. On newer receivers every byte
/// after the report id is scrambled: enc(x) = S[high nibble] and the low nibble ^ 8 (krisgfx9 beitong.cpp,
/// confirmed on 5128 and 5146); padding stays plain. Both forms are taken, as the ids' lists disagree. The 5146
/// answers about one question in five while awake, so it is asked again while it waits.
pub fn beitong_step(command: u8) -> Step {
    Step::new(pad(&[0x02, command], 64), |f, _, _| {
        if f.len() < 5 || f[0] != 0x02 {
            return None;
        }
        let (level, state) = match f[1] {
            0x15 => (f[2], f[4]),
            0xad => (beitong_decode(f[2]), beitong_decode(f[4])),
            _ => return None,
        };
        level_in(level, state & 0x0f == 1)
    })
    .with_timeout(3000)
    .with_again(400)
}

/// table.js `alienwareMouse`: Alienware's mice answer C0 0A <length> ..; 03 there means the mouse is asleep.
pub fn alienware_mouse(parse: fn(&[u8]) -> Option<Part>, asleep: bool) -> Step {
    Step::new(pad(&[0x00, 0xc0, 0x0a], 65), move |f, _, _| {
        if f.len() < 12 || f[0] != 0xc0 || f[1] != 0x0a {
            None
        } else if f[2] == 0x03 {
            asleep.then_some(OFFLINE)
        } else {
            parse(f)
        }
    })
}

/// table.js `msiProBattery` with its question 0D B0 01 .. 05: reply byte 6 = 05, level at 8, 9 = 01 on external
/// power.
pub fn msi_pro_step() -> Step {
    Step::new(pad(&[0x00, 0x0d, 0xb0, 0x01, 0x00, 0x00, 0x00, 0x05], 65), |f, _, _| {
        if f.len() < 10 || f[6] != 0x05 {
            return None;
        }
        level_in(f[8], f[9] == 0x01)
    })
}

/// Razer BlackShark V3 X HyperSpeed: feature report 7 (64 bytes), XOR of bytes 3-60 in byte 62, for
/// `command` (0x80 the level, 0x84 charging). The reply must say 02 (byte 1 0x01 = busy) and carry a
/// good XOR; `parse` gets the value at byte 10.
pub fn black_shark_v3x(command: u8, parse: impl Fn(u8) -> Option<Part> + Send + Sync + 'static) -> Step {
    let mut request = pad(&[0x07, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x07, command], 64);
    request[62] = request[3..61].iter().fold(0, |x, b| x ^ b);
    feature_step(request, 0x07, 64, 50, 4, move |f, _, _| {
        if f.len() < 63 || f[0] != 0x07 || f[1] != 0x02 || f[2] != 0x03 || f[7] != 0x07 || f[8] != command {
            return None;
        }
        if f[62] != f[3..61].iter().fold(0, |x, b| x ^ b) {
            return None;
        }
        parse(f[10])
    })
}

/// table.js `blackSharkV3xSteps`.
pub fn black_shark_v3x_steps() -> Vec<Step> {
    vec![
        black_shark_v3x(0x80, |v| Some(if (1..=100).contains(&v) { Part::level(v) } else { OFFLINE })),
        black_shark_v3x(0x84, |v| Some(Part::charging(v == 1))),
    ]
}

/// table.js `razerAirohaSteps` (Barracuda V2 Pro): output report 2, 02 00 60 00 00 00 <size> <class>
/// <command>, XOR of bytes 3-61 at 62; 00 87 wakes the headset, 07 80 the level, 07 84 charging (1, 4, 5).
/// (upgrade-electron 4304fbe)
pub fn razer_airoha_steps() -> Vec<Step> {
    let ask = |size: u8, class: u8, command: u8, parse: fn(&[u8]) -> Option<Part>| {
        let mut request = pad(&[0x02, 0x00, 0x60, 0x00, 0x00, 0x00, size, class, command], 64);
        request[62] = request[3..62].iter().fold(0, |x, b| x ^ b);
        Step::new(request, move |f, _, _| {
            if f.len() < 11 || f[..3] != [0x02, 0x02, 0x60] || f[7] != class || f[8] != command {
                return None;
            }
            parse(f)
        })
    };
    vec![
        ask(0, 0x00, 0x87, |_| Some(Part::empty())).with_timeout(600).optional(),
        ask(0, 0x07, 0x80, |f| Some(if f[10] == 0 { OFFLINE } else { Part::level(clamp_percent(f[10].into())) })),
        ask(2, 0x07, 0x84, |f| (f[10] <= 5).then(|| Part::charging(matches!(f[10], 1 | 4 | 5)))).with_timeout(600).optional(),
    ]
}

/// table.js `razerFeature40`: Razer's protocol 40 over feature report 2: 02 <status> <transaction id> 00 00
/// 00 <size> <class> <command> <data>, XOR of bytes 3-61 at 62. `command` = size, class, command, data.
/// (upgrade-electron 4304fbe)
pub fn razer_feature40(command: &[u8], parse: impl Fn(&[u8], &Partial) -> Option<Part> + Send + Sync + 'static, id: u8) -> Step {
    let mut request = pad(&[&[0x02, 0x00, id, 0x00, 0x00, 0x00], command].concat(), 64);
    request[62] = request[3..62].iter().fold(0, |x, b| x ^ b);
    let (class, number) = (command[1], command[2]);
    feature_step(request, 0x02, 64, 110, 4, move |f, _, reading| {
        if f.len() < 11 || f[..3] != [0x02, 0x02, id] || f[7] != class || f[8] != number {
            return None;
        }
        parse(f, reading)
    })
}

/// Millivolts outside what a Li-ion cell can read are a stray frame (HaloBattery's 2500-4500 check).
pub const MV_MIN: u32 = 2500;
pub const MV_MAX: u32 = 4500;

/// Armoury Crate's steps for the Strix Go (HaloBattery asus.py): millivolts at 11-12, about 160 mV
/// lower while charging (byte 9 0x0A); FF 00 = off, a raw 0 too.
pub fn strix_go(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 13 || f[0] != 0xff {
        return None;
    }
    if f[1] == 0x00 {
        return Some(OFFLINE);
    }
    if f[1] != 0x1b {
        return None;
    }
    let charging = f[9] == 0x0a;
    let raw = u32::from(f[11]) | (u32::from(f[12]) << 8);
    if !(MV_MIN..=MV_MAX).contains(&raw) {
        return (raw == 0).then_some(OFFLINE);
    }
    let mv = raw - if charging { 160 } else { 0 };
    let capacity = match mv {
        4100.. => 100,
        3800.. => 75,
        3700.. => 50,
        3500.. => 25,
        _ => 10,
    };
    Some(Fields::new(capacity, charging).with_voltage(mv).into())
}

/// HyperX Cloud Alpha 2 Wireless and Pulsefire Haste 2 (HeadsetControl
/// hyperx_cloud_alpha_2_wireless.hpp; NGENUITY): 52 01 asks if the device is on (53 01 <on>),
/// 50 02 for the battery (51 02 <level> <charging>).
pub fn hyperx_alpha2_steps() -> Vec<Step> {
    vec![
        Step::new(pad(&[0x52, 0x01], 64), |f, _, _| {
            if f.len() < 3 || f[0] != 0x53 || f[1] != 0x01 {
                None
            } else if f[2] != 0 {
                Some(Part::empty())
            } else {
                Some(OFFLINE)
            }
        }),
        Step::new(pad(&[0x50, 0x02], 64), |f, _, _| {
            if f.len() < 4 || f[0] != 0x51 || f[1] != 0x02 || f[2] < 1 || f[2] > 100 {
                None
            } else {
                Some(Part::new(f[2], f[3] == 1))
            }
        }),
    ]
}

/// table.js `hyperxHeartbeat`: Pulsefire Dart (kind 03) and Haste Wireless (09), the heartbeat 00 51. 51 00 02
/// EC 05 comes while the dongle has no level: not 5 %.
pub fn hyperx_heartbeat(kind: u8) -> Step {
    Step::new(pad(&[0x00, 0x51], 65), move |f, _, _| {
        if f.len() < 6 || f[..4] != [0x51, 0, 0, kind] || f[4] < 1 || f[4] > 100 {
            None
        } else {
            Some(Part::new(f[4], f[5] == 1))
        }
    })
}

/// ROG keyboards' 12 01 reply (G-Helper AsusKeyboard.cs ParseBattery): 12 01 .. .. .. <level> ..
/// .. <charging>, FF AA when asleep, at the start or where the level goes. The level is at
/// `level_at` (5; the Falchion family 10).
pub fn asus_keyboard(f: &[u8], level_at: usize) -> Option<Part> {
    if (is(f, 0, 0xff) && is(f, 1, 0xaa)) || (is(f, 0, 0x12) && is(f, 5, 0xff) && is(f, 6, 0xaa)) {
        return Some(OFFLINE);
    }
    if f.len() < 9.max(level_at + 1) || f[0] != 0x12 || f[1] != 0x01 {
        return None;
    }
    if f[level_at] < 1 || f[level_at] > 100 {
        return None;
    }
    Some(Part::new(f[level_at], f[8] == 1))
}

/// The VXE frame with the keyboard flag 0x80 at byte 5, summing to 0x55 (Lofree's Control HUB, via
/// HaloBattery lofree.py).
pub fn lofree_frame(command: u8) -> Vec<u8> {
    let mut f = vec![0u8; 17];
    f[0] = 0x08;
    f[1] = command;
    f[5] = 0x80;
    let sum = f.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    f[16] = 0x55u8.wrapping_sub(sum);
    f
}

/// Lofree Flow Lite84: 08 03 asks if the keyboard is on (byte 6 = 1), 08 04 for the level (6) and
/// charging (7).
pub fn lofree_steps() -> Vec<Step> {
    vec![
        Step::new(lofree_frame(0x03), |f, _, _| {
            if f.len() < 7 || f[0] != 0x08 || f[1] != 0x03 {
                None
            } else if f[6] == 1 {
                Some(Part::empty())
            } else {
                Some(OFFLINE)
            }
        }),
        Step::new(lofree_frame(0x04), |f, _, _| {
            if f.len() < 8 || f[0] != 0x08 || f[1] != 0x04 || f[6] < 1 || f[6] > 100 {
                None
            } else {
                Some(Part::new(f[6], f[7] != 0))
            }
        }),
    ]
}

/// The Nordic framing of Darmoshark's N5 and the OGM: a request sums to 0xA1. `kind` is the JS
/// `type` (0x41 base info on the receiver, 0x01 on the cable), `last` the byte that makes the sum.
pub fn nordic_request(kind: u8, last: u8) -> Vec<u8> {
    let mut r = pad(&[0x00, kind, 0x00, 0x81, 0x01], 64);
    r.push(last);
    r
}

/// The base-info reply of the Nordic framing: the level at byte 6, or at 11 when bytes 6-7 are 15 19.
/// An answer doesn't have to sum to 0xA1 (41 00 8c 01 00 00 1d .. at 29 %, HaloBattery PR #613; the
/// maker's hub never checks it), and byte 3 is 1 or 3. The charge state is at 5, or at 10 in the second
/// form: 1 and 3 charging, 2 full (darmoshark.cc, Keychron Launcher); anything else isn't one.
pub fn nordic_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 64 || (f[0] & 0x3f) != 0x01 || (f[3] != 0x01 && f[3] != 0x03) {
        return None;
    }
    let (level, state) = if f[6] == 0x15 && f[7] == 0x19 { (f[11], f[10]) } else { (f[6], f[5]) };
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(if state <= 3 { Part::new(level, state == 1 || state == 3) } else { Part::level(level) })
}

/// SteelSeries Aerox 3 Wireless Gen 2 (rivalcfg branch device_aerox3_wireless_gen2): the reply to
/// `opcode` (D2 on the dongle, 92 on the cable) has the plain percent at byte 2 (0xFF = not known
/// yet, 0 = off) and charging at 1.
pub fn aerox3_gen2(opcode: u8) -> impl Fn(&[u8], u16, &Partial) -> Option<Part> + Send + Sync + 'static {
    move |f: &[u8], _product_id: u16, _reading: &Partial| {
        if f.len() < 3 || f[0] != opcode || f[2] == 0xff || f[2] > 100 {
            return None;
        }
        Some(if f[2] == 0 { OFFLINE } else { Part::new(f[2], f[1] == 1) })
    }
}

/// VAXEE wireless dongles (ryanlewis/mousebatt protocol.rs, stuffz/mouse-battery-monitor;
/// HaloBattery vaxee.py): feature report 0E A5 <command> 01 01; `parse` gets the value at byte 5. 03 at
/// byte 3 acknowledges a write.
pub fn vaxee_step(command: u8, parse: impl Fn(u8) -> Option<Part> + Send + Sync + 'static) -> Step {
    feature_step(pad(&[0x0e, 0xa5, command, 0x01, 0x01], 64), 0x0e, 64, 100, 3, move |f, _, _| {
        if f.len() < 6 || f[0] != 0x0e || f[1] != 0xa5 || f[2] != command || f[3] == 0x03 {
            None
        } else {
            parse(f[5])
        }
    })
}

/// Ninjutso Sora V3 (OpenMouse's ninjutso codecs): feature report 6, 16 bytes, 06 <command>;
/// `parse` gets the value at byte 8.
pub fn ninjutso_step(command: u8, parse: impl Fn(u8) -> Option<Part> + Send + Sync + 'static) -> Step {
    feature_step(pad(&[0x06, command, 0x00, 0x00, 0x01], 16), 0x06, 16, 30, 4, move |f, _, _| {
        if f.len() < 9 || f[0] != 0x06 || f[1] != command {
            None
        } else {
            parse(f[8])
        }
    })
}

/// table.js `NINJUTSO_CHANNELS`: report 6 on 0xFF01, then 0xFF00, then 0xFF02 (Windows refused it
/// on a receiver's 0xFF01, #379).
pub fn ninjutso_channels() -> Vec<Rule> {
    vec![Rule::page(0xff01), Rule::page(0xff00), Rule::page(0xff02)]
}

/// table.js `NINJUTSO_STEPS`: 06 12 the level, 06 11 charging (NinjaForce: any non-zero value is
/// charging).
pub fn ninjutso_steps() -> Vec<Step> {
    vec![
        ninjutso_step(0x12, |v| (1..=100).contains(&v).then(|| Part::level(v))),
        ninjutso_step(0x11, |v| Some(Part::charging(v != 0))),
    ]
}

/// table.js `NINJUTSO_ONLINE`: receivers first ask 06 13 whether the mouse is online (1).
pub fn ninjutso_online() -> Step {
    ninjutso_step(0x13, |v| Some(if v == 1 { Part::empty() } else { OFFLINE }))
}

/// table.js `[NINJUTSO_ONLINE, ...NINJUTSO_STEPS]`.
pub fn ninjutso_receiver_steps() -> Vec<Step> {
    let mut steps = vec![ninjutso_online()];
    steps.extend(ninjutso_steps());
    steps
}

/// JS `deluxSeq`: the sequence byte of [`delux_request`] (module state).
static DELUX_SEQ: AtomicU8 = AtomicU8::new(0);

/// Delux M800 Pro / Kmart receiver: feature report 0C 01 20 00 <sequence>, 33 bytes; the sequence
/// must change every time (fuyue521 misc_mice.cpp; OpenMouse's kmart).
pub fn delux_request() -> Vec<u8> {
    let seq = DELUX_SEQ.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    pad(&[0x0c, 0x01, 0x20, 0x00, seq], 33)
}

/// JS `deluxLevel`: the last level before the charger, -1 for none yet (module state).
static DELUX_LEVEL: AtomicI16 = AtomicI16::new(-1);

/// table.js `deluxBattery`: the level at 18, the state at 19 (1 charging, 2 full). On the charger these
/// mice say 100 whatever the level is (53 % -> 100 a minute later, HaloBattery #792), so the last level
/// from before the cable stays until the mouse says it is full.
pub fn delux_battery(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    if f.len() < 20 || f[0] != 0x0c || f[2] != 0x20 || f[18] < 1 || f[18] > 100 {
        return None;
    }
    if f[19] == 1 && f[18] == 100 {
        if let Ok(level) = u8::try_from(DELUX_LEVEL.load(Ordering::Relaxed)) {
            return Some(Part::new(level, true));
        }
    }
    DELUX_LEVEL.store(f[18].into(), Ordering::Relaxed);
    Some(Part::new(f[18], f[19] == 1))
}

/// table.js `deluxStep`.
pub fn delux_step() -> Step {
    Step {
        request: Request::Dynamic(Box::new(|_| delux_request())),
        via: Via::Feature,
        report_id: 0x0c,
        length: 33,
        wait_ms: Some(50),
        tries: Some(4),
        parse: Box::new(delux_battery),
        ..Step::default()
    }
}

/// JS `yxtSeq`: the sequence byte of [`yxt_request`] (module state).
static YXT_SEQ: AtomicU32 = AtomicU32::new(0);

/// table.js `yxtRequest`: YXT mice (vendor b6a4), as YXT's own web driver reads them
/// (device.yxt-tech.com, ReadConnStaBatLev, read 2026-12-22; issue #593): feature report 6, 41 bytes
/// with the id, on FF01/0001. Byte 3 = 81 (read CONNSTA_BATLEV), 4 a sequence number (1-255), 8 = 3
/// (bytes wanted). Byte 2 is `selector`: 0 for YXT's own mice. (upgrade-electron ac4b0b5)
pub fn yxt_request(selector: u8) -> Vec<u8> {
    let seq = (YXT_SEQ.fetch_add(1, Ordering::Relaxed) % 255 + 1) as u8;
    pad(&[0x06, 0x00, selector, 0x81, seq, 0x00, 0x00, 0x00, 0x03], 41)
}

/// table.js `yxtBattery`: 81 at 3, 0 at 5, 8 not 0, then 9 = the mouse is linked, 10 = level with bit 7
/// for charging, 11 = the chip. MarcoVilera/peripheral-battery reads the WG9RD the same way;
/// wushuai0802/myfinder-device-battery checked 40c1 on hardware (75 %).
///
/// On the cable byte 9 is 0 and says nothing: a GB-WM18W on b6a4:4000 sent 06 00 00 81 01 00 00 00 03 00 E4 03
/// while it charged, and its maker's app ignores the byte there (krisgfx9/Wireless-Device-Battery-Monitor,
/// gamebooster.cpp, #4261). (upgrade-electron 497f742)
pub fn yxt_battery(f: &[u8], on_cable: bool) -> Option<Part> {
    if f.len() < 12 || f[0] != 0x06 || f[3] != 0x81 || f[5] != 0x00 || f[8] == 0x00 {
        return None;
    }
    if f[9..12] == [0, 0, 0] {
        return None; // our own request read back, no answer yet
    }
    if f[9] == 0 && !on_cable {
        return Some(OFFLINE);
    }
    let level = f[10] & 0x7f;
    (1..=100).contains(&level).then(|| Part::new(level, f[10] & 0x80 != 0))
}

/// table.js `yxtSteps`.
pub fn yxt_steps(on_cable: bool) -> Vec<Step> {
    vec![Step {
        request: Request::Dynamic(Box::new(|_| yxt_request(0x00))),
        via: Via::Feature,
        report_id: 0x06,
        length: 41,
        wait_ms: Some(120),
        tries: Some(5),
        parse: Box::new(move |f, _, _| yxt_battery(f, on_cable)),
        ..Step::default()
    }]
}

/// table.js `CY_STEPS`: the CY receiver b832:0011 (issue #640) answers the same question with 10 at byte 2:
/// an owner's USB capture of FURYCUBE's own app on a G11 (krisgfx9/Wireless-Device-Battery-Monitor issue
/// #4588, gamebooster.cpp) has 06 00 10 81 01 00 00 00 03 -> 06 00 10 81 01 00 00 00 03 01 1F 08 (linked,
/// 31 %), read about 310 ms later. (upgrade-electron b1dd8c9)
pub fn cy_steps() -> Vec<Step> {
    vec![Step {
        request: Request::Dynamic(Box::new(|_| yxt_request(0x10))),
        via: Via::Feature,
        report_id: 0x06,
        length: 41,
        wait_ms: Some(310),
        tries: Some(3),
        parse: Box::new(|f, _, _| if f.get(2) == Some(&0x10) { yxt_battery(f, false) } else { None }),
        ..Step::default()
    }]
}

/// table.js `YXT_MICE`: `(cable, receiver, name)`, the mice in that driver's list. Its keyboards
/// (4100/4101) are left out.
pub const YXT_MICE: [(u16, u16, &str); 8] = [
    (0x40a0, 0x40a1, "Fantech KANATA WIRELESS WG9RD"),
    (0x4000, 0x4001, "YXT M100"),
    (0x4002, 0x4003, "YXT M120"),
    (0x4080, 0x4081, "YXT M200"),
    (0x4090, 0x4091, "YXT M210"),
    (0x40a2, 0x40a3, "YXT M320"),
    (0x40b0, 0x40b1, "YXT M400"),
    (0x40c0, 0x40c1, "YXT M450"),
];

/// The entries for [`YXT_MICE`]: receiver, then cable, per row. Asked a second time when nothing
/// came: the 40c1 only answers after a first read of the report. Not confirmed on hardware.
pub fn yxt_mice() -> Vec<Entry> {
    let entry = |name: &str, family: &str, id: u16, wired: bool| Entry {
        family: Some(family.to_string()),
        wired,
        channel: Some(vec![Rule::page(0xff01).usage(0x01)]),
        steps: yxt_steps(wired),
        fallback_steps: Some(yxt_steps(wired)),
        ..Entry::new(name, "mouse", 0xb6a4, &[id])
    };
    YXT_MICE
        .iter()
        .flat_map(|&(cable, receiver, name)| [entry(name, name, receiver, false), entry(&format!("{name} (cable)"), name, cable, true)])
        .collect()
}

/// One [`ASUS_MICE`] row: `(wireless, cable, name, interface, 64-byte cable report, level in quarters)`.
pub type AsusMouseRow = (Option<u16>, Option<u16>, &'static str, i32, bool, bool);

/// ASUS ROG and TUF mice in G-Helper's lists (AsusMouse.cs, Models/*.cs) with a percent-level
/// battery, read like the Gladius III AimPoint: 12 07 on interface N, page 0xFF01 when Windows shows
/// it, else the interface's collection. Some take a 64-byte report on the cable (+ in G-Helper).
/// `(wireless, cable, name, interface, 64-byte cable report, level in quarters)`.
pub const ASUS_MICE: &[AsusMouseRow] = &[
    (Some(0x1a1a), Some(0x1a18), "ROG Chakram X", 0, false, false),
    // The first ROG Chakram (G-Helper Chakram.cs, #437): receiver 18e5, cable 18e3; level in quarters.
    (Some(0x18e5), Some(0x18e3), "ROG Chakram", 0, false, true),
    (Some(0x197f), Some(0x197d), "ROG Gladius III Wireless", 0, false, false),
    (None, Some(0x1a70), "ROG Gladius III AimPoint", 0, false, false),
    (Some(0x1b0c), Some(0x1b0a), "ROG Gladius III AimPoint EVA-02", 0, false, false),
    (Some(0x1a94), Some(0x1a92), "ROG Harpe Ace Aim Lab Edition", 0, false, false),
    (None, Some(0x1b67), "ROG Harpe Ace Extreme", 0, false, false),
    (None, Some(0x1b63), "ROG Harpe Ace Mini", 0, true, false),
    (None, Some(0x1c69), "ROG Harpe II Ace", 0, true, false),
    (None, Some(0x1b16), "ROG Keris II Ace", 0, false, false),
    (None, Some(0x1c0c), "ROG Keris II Origin", 0, true, false),
    (None, Some(0x1d4c), "ROG Keris II Origin", 0, true, false),
    (Some(0x1a68), Some(0x1a66), "ROG Keris Wireless AimPoint", 0, false, false),
    (Some(0x1a24), None, "MD200", 2, false, false),
    (Some(0x1cd3), Some(0x1cd5), "ProArt MD301", 3, false, false),
    (Some(0x1979), Some(0x1977), "ROG Spatha X", 0, false, false),
    (Some(0x19f4), None, "TUF Gaming M4 Wireless", 0, false, false),
    (Some(0x1a8d), None, "TX Gaming Mouse", 0, false, false),
    (Some(0x1af5), Some(0x1af3), "TX Gaming Mouse Mini", 0, false, false),
    (Some(0x1c57), Some(0x1c56), "TUF Gaming Mini Miku Edition", 0, false, false),
    // These count in quarters (G-Helper KerisWireless.cs, PugioII.cs, GladiusIIWireless.cs; three more projects).
    // (upgrade-electron 45c0635)
    (Some(0x1960), Some(0x195e), "ROG Keris Wireless", 0, false, true),
    (Some(0x1a59), Some(0x1a57), "ROG Keris Wireless EVA Edition", 0, false, true),
    (Some(0x1908), Some(0x1906), "ROG Pugio II", 0, false, true),
    (Some(0x18a0), None, "ROG Gladius II Wireless", 2, false, true),
];

/// table.js `ASUS_NEW_MICE`, `(wireless, cable, name)`: newer mice from ASUS's own web driver (Gear Link, read
/// 2026-12-22), which has their ids and this layout but not the report id a receiver takes: 0, or 3 as on the
/// shared receivers. Not confirmed on hardware. (upgrade-electron 45c0635)
pub const ASUS_NEW_MICE: &[(Option<u16>, u16, &str)] = &[
    (Some(0x1dbf), 0x1db0, "ROG Gladius IV Ace"),
    (Some(0x1e4f), 0x1e4e, "ROG Gladius IV Ace Max"),
    (Some(0x1e32), 0x1e2f, "ROG Harpe II Ace Mini"),
    (Some(0x1e52), 0x1e51, "ROG Harpe II Ace Mini Demon1 Edition"),
    (Some(0x1de0), 0x1dde, "ROG Spatha X 65K"),
    (Some(0x1e4b), 0x1e4a, "ROG Harpe II Ace PBZ Edition"),
    (Some(0x1dc2), 0x1dc0, "ROG Chakram II"),
    (None, 0x1d7a, "ROG Harpe II Extreme Edition 20"),
];

/// One [`ASUS_NEW_KEYBOARDS`] row: `(wireless, cables, name, family)`.
pub type AsusKeyboardRow = (&'static [u16], &'static [u16], &'static str, Option<&'static str>);

const OMNI_FAMILY: &str = "ASUS ROG OMNI receiver";
const SPEEDNOVA_FAMILY: &str = "ASUS ROG Harpe II Ace";

/// table.js `ASUS_NEW_KEYBOARDS`: the same for keyboards: 0, or 2 as on the shared receivers. Those with a
/// family are read through ASUS's shared receivers (rog_omni.rs), so only their cable is here.
pub const ASUS_NEW_KEYBOARDS: &[AsusKeyboardRow] = &[
    (&[0x1df1, 0x1e3d], &[0x1def, 0x1e3b], "ROG Falchion Ace HE", None),
    (&[0x1e05, 0x1e41], &[0x1e03, 0x1e3f], "ROG Falchion Ace TKL HE", None),
    (&[], &[0x1c2f], "ROG Falcata", Some(SPEEDNOVA_FAMILY)),
    (&[], &[0x1ce8, 0x1e0a, 0x1e5b], "ROG Strix Morph 96", Some(OMNI_FAMILY)),
    (&[0x1da0], &[0x1d9e], "ROG Azoth II", None),
    (&[], &[0x1da2], "ROG Azoth Extreme Edition 20", Some(OMNI_FAMILY)),
    (&[], &[0x1c10], "ROG Azoth 96 HE", Some(OMNI_FAMILY)),
    (&[0x1d6a], &[0x1d68], "TX75 Analog", None),
    (&[], &[0x1d45], "ProArt Keyboard KD300", Some("ASUS ProArt Keyboard KD300")),
];

/// [`asus_keyboard`] with or without the shared receivers' report id 2 in front.
fn asus_keyboard_shifted(f: &[u8], _product_id: u16, _reading: &Partial) -> Option<Part> {
    asus_keyboard(if f.first() == Some(&0x02) { &f[1..] } else { f }, 5)
}

/// The part of table.js `asusMice()` made from [`ASUS_NEW_MICE`] and [`ASUS_NEW_KEYBOARDS`], and the ROG Strix
/// Carry.
fn asus_new_devices() -> Vec<Entry> {
    let mut entries = Vec::new();
    for &(wireless, cable, name) in ASUS_NEW_MICE {
        let channel = Some(vec![Rule::page(0xff01)]);
        if let Some(wireless) = wireless {
            entries.push(Entry {
                channel: channel.clone(),
                steps: vec![Step::new(pad(&[0x00, 0x12, 0x07], 64), asus_mouse).with_report_ids(vec![0x00, 0x03])],
                ..Entry::new(&format!("ASUS {name}"), "mouse", 0x0b05, &[wireless])
            });
        }
        entries.push(Entry {
            family: wireless.is_none().then(|| SPEEDNOVA_FAMILY.to_string()),
            wired: true,
            channel,
            steps: vec![Step::new(pad(&[0x00, 0x12, 0x07], 64), asus_mouse)],
            ..Entry::new(&format!("ASUS {name} (cable)"), "mouse", 0x0b05, &[cable])
        });
    }
    for &(wireless, cables, name, family) in ASUS_NEW_KEYBOARDS {
        let channel = Some(vec![Rule::page(0xff00).usage(0x01)]);
        if !wireless.is_empty() {
            entries.push(Entry {
                channel: channel.clone(),
                steps: vec![Step::new(pad(&[0x00, 0x12, 0x01], 64), asus_keyboard_shifted).with_report_ids(vec![0x00, 0x02])],
                ..Entry::new(&format!("ASUS {name}"), "keyboard", 0x0b05, wireless)
            });
        }
        entries.push(Entry {
            family: family.map(str::to_string),
            wired: true,
            channel,
            steps: vec![Step::new(pad(&[0x00, 0x12, 0x01], 64), asus_keyboard_shifted)],
            ..Entry::new(&format!("ASUS {name} (cable)"), "keyboard", 0x0b05, cables)
        });
    }
    // ROG Strix Carry (AA cells): level in quarters at byte 6 on interface 1, no charging (G-Helper StrixCarry.cs).
    entries.push(Entry {
        channel: Some(vec![Rule::any().interface(1)]),
        steps: vec![Step::new(pad(&[0x00, 0x12, 0x07], 65), |f, _, _| {
            if is(f, 0, 0xff) && is(f, 1, 0xaa) {
                return Some(OFFLINE);
            }
            (f.len() >= 7 && f[0] == 0x12 && f[1] == 0x07 && (1..=4).contains(&f[6])).then(|| Part::level(f[6] * 25))
        })],
        ..Entry::new("ASUS ROG Strix Carry", "mouse", 0x0b05, &[0x18b4])
    });
    entries
}

/// table.js `asusMice()`: the entries for [`ASUS_MICE`] (wireless, then cable, per row), then the
/// Harpe II Ace's SPEEDNOVA 8K receiver. On their cable, the mice without a receiver of their own
/// here belong with the ROG OMNI receiver, the Harpe II Ace with its SPEEDNOVA receiver (cable.js
/// pairs them by family). The receiver takes 12 07 as report 3, like the OMNI receiver
/// (HaloBattery: 03 12 07 00 00 35 02 14 fd 0e = 53 %).
pub fn asus_mice() -> Vec<Entry> {
    let mut entries = Vec::new();
    for &(wireless, cable, name, iface, short, quarters) in ASUS_MICE {
        let channel = vec![Rule::page(0xff01).interface(iface), Rule::any().interface(iface)];
        let parse = if quarters { asus_mouse_quarters } else { asus_mouse };
        if let Some(wireless) = wireless {
            entries.push(Entry {
                channel: Some(channel.clone()),
                steps: vec![Step::new(pad(&[0x00, 0x12, 0x07], 65), parse)],
                ..Entry::new(&format!("ASUS {name}"), "mouse", 0x0b05, &[wireless])
            });
        }
        let family = if wireless.is_some() || name == "ROG Gladius III AimPoint" {
            None
        } else if name == "ROG Harpe II Ace" {
            Some("ASUS ROG Harpe II Ace".to_string())
        } else {
            Some("ASUS ROG OMNI receiver".to_string())
        };
        if let Some(cable) = cable {
            entries.push(Entry {
                family,
                wired: true,
                channel: Some(channel),
                steps: vec![Step::new(pad(&[0x00, 0x12, 0x07], if short { 64 } else { 65 }), parse)],
                ..Entry::new(&format!("ASUS {name} (cable)"), "mouse", 0x0b05, &[cable])
            });
        }
    }
    entries.extend(asus_new_devices());
    // The ROG Strix Impact II Wireless (0x1949, issue #343) answers the same 12 07 with its level in
    // quarters: G-Helper's StrixImpactIIWireless reads packet[5] * 25 (on mi_00). Not confirmed yet.
    entries.push(Entry {
        channel: Some(vec![Rule::page(0xff01).interface(0), Rule::any().interface(0)]),
        steps: vec![Step::new(pad(&[0x00, 0x12, 0x07], 65), asus_mouse_quarters)],
        ..Entry::new("ASUS ROG Strix Impact II Wireless", "mouse", 0x0b05, &[0x1949])
    });
    entries.push(Entry {
        family: Some("ASUS ROG Harpe II Ace".to_string()),
        channel: Some(vec![Rule::page(0xff01)]),
        steps: vec![Step::new(pad(&[0x03, 0x12, 0x07], 64), asus_mouse)],
        ..Entry::new("ASUS ROG Harpe II Ace (receiver)", "mouse", 0x0b05, &[0x1ad0])
    });
    // ROG Raikiri II Xbox Wireless controller on its dongle (0b05:1c92, issue #565): the same ROG 12 query as
    // report B0 with 04, on FF03/0001: B0 12 04 00 00 <level> .. <charging at 10>. HaloBattery's Raikiri build
    // (its issue #269) read 65 % on a real dongle while Armoury Crate showed 65 %; the owner's scan here has
    // B0 12 04 00 00 60 .. (96 %, near the 99 % they saw) and B0 FF AA, ROG's "nothing answered". The
    // charging byte is ASUS GearLink's label, seen changing with the cable in HaloBattery's #269. Not confirmed
    // here yet. 1c91 is the pad on its cable, in the same Gear Link table. (upgrade-electron 87aa25c, 45c0635)
    entries.push(Entry {
        channel: Some(vec![Rule::page(0xff03).usage(0x01)]),
        steps: vec![Step::new(pad(&[0xb0, 0x12, 0x04], 64), |f, _, _| {
            if f.len() >= 3 && f[0] == 0xb0 && f[1] == 0xff && f[2] == 0xaa {
                return Some(OFFLINE);
            }
            if f.len() < 11 || f[0] != 0xb0 || f[1] != 0x12 || f[2] != 0x04 || !(1..=100).contains(&f[5]) {
                return None;
            }
            Some(Part::new(f[5], f[10] == 1))
        })],
        ..Entry::new("ASUS ROG Raikiri II", "controller", 0x0b05, &[0x1c92, 0x1c91])
    });
    entries
}

/// VGN "king" mice (VGN's web driver, class Zd): report 0x20 with the user-config read 08; the reply
/// echoes 08 at byte 8, the level at 17.
pub fn vgn_king() -> Step {
    Step::new(pad(&[0x20, 0x11, 0x00, 0x28, 0x01, 0x00, 0x01, 0x00, 0x08], 64), |f, _, _| {
        if f.len() < 18 || f[0] != 0x20 || f[8] != 0x08 || f[17] < 1 || f[17] > 100 {
            None
        } else {
            Some(Part::level(f[17]))
        }
    })
}

/// table.js `PULSAR_FUSION2_STEPS`: register 81 the level (FF = the dongle has no mouse), 83 charging.
pub fn pulsar_fusion2_steps() -> Vec<Step> {
    vec![
        pulsar_fusion2(0x81, |v| if v == 0xff { Some(OFFLINE) } else { (1..=100).contains(&v).then(|| Part::level(v)) }),
        pulsar_fusion2(0x83, |v| Some(Part::charging(v == 1))).optional(),
    ]
}

/// Pulsar's Sonix "Fusion2" dongles and mice (pulsar-mouse-linux): feature report 0, register
/// `register` read (08 <register> 01) with a 16-bit sum of bytes 1-62 at the end; the reply's status
/// byte 1 is 01 when ready, 05 with the request echoed when the dongle has no mouse (_transact).
/// `parse` gets the value at byte 7.
pub fn pulsar_fusion2(register: u8, parse: impl Fn(u8) -> Option<Part> + Send + Sync + 'static) -> Step {
    let mut request = vec![0u8; 65];
    request[2] = 0x08;
    request[3] = register;
    request[4] = 0x01;
    let sum: u32 = request[1..63].iter().map(|&b| u32::from(b)).sum();
    request[63] = (sum & 0xff) as u8;
    request[64] = (sum >> 8) as u8;
    feature_step(request, 0x00, 65, 20, 50, move |f, _, _| {
        if f.len() < 8 || f[2] != 0x08 || f[3] != register {
            return None;
        }
        if f[1] == 0x05 {
            return Some(OFFLINE);
        }
        if f[1] != 0x01 {
            return None;
        }
        parse(f[7])
    })
}

#[cfg(test)]
mod tests {
    use super::super::find_in;
    use super::*;
    use crate::device::test_device;

    /// test/*.test.js `frame(bytes)`: zero-padded to 64.
    fn frame(bytes: &[u8]) -> Vec<u8> {
        pad(bytes, 64)
    }

    fn none() -> Partial {
        Partial::default()
    }

    /// `step.parse(f, productId, reading)` with no reading so far.
    fn run(step: &Step, f: &[u8]) -> Option<Part> {
        (step.parse)(f, 0, &none())
    }

    fn request(step: &Step) -> Vec<u8> {
        step.request.build(&none()).expect("a request")
    }

    fn with_mode(mode: i64) -> Partial {
        let mut r = Partial::default();
        r.merge(&Fields::default().with_scratch(NUPHY_MODE, mode));
        r
    }

    fn volt(capacity: u8, charging: bool, mv: u32) -> Option<Part> {
        Some(Fields::new(capacity, charging).with_voltage(mv).into())
    }

    // test/protocols.test.js 'ATK NearLink asks for power info on the report id ATK's hub uses ...'
    #[test]
    fn evision_power_asks_on_the_report_id_and_matches_the_request_code() {
        assert_eq!(request(&evision_power(0x05))[..4], [0x05, 0x01, 0x00, 0x1a]);
        assert_eq!(request(&evision_power(0x04))[..4], [0x04, 0x01, 0x00, 0x1a]);
        assert_eq!(request(&evision_power(0x04)).len(), 64);
        let x1 = evision_power(0x04);
        assert_eq!(run(&x1, &frame(&[0x04, 0x01, 0x00, 0x1a, 0, 0, 0, 0, 71, 1])), Some(Part::new(71, true)));
        assert_eq!(run(&x1, &frame(&[0x04, 0x01, 0x00, 0x1a, 0, 0, 0, 0, 101, 0])), Some(Part::new(100, false)));
        assert_eq!(run(&x1, &frame(&[0x04, 0x02, 0x00, 0x1a, 0, 0, 0, 0, 71, 1])), None);
        assert_eq!(run(&x1, &frame(&[0x04, 0x01, 0x00, 0x1a, 0, 0, 0, 0, 0, 0])), Some(OFFLINE));
        assert_eq!(run(&x1, &[0x04, 0x01, 0x00, 0x1a, 0, 0, 0, 0, 71]), None, "short");
    }

    // test/scan-1130.test.js 'AK820 MAX dongle 0c45:fefc: asked exactly as AJAZZ's own driver asks'
    #[test]
    fn ajazz_info_request_frames_two_packets() {
        assert_eq!(ajazz_info_request(0, false), [0x00, 0xaa, 0x10, 0x18, 0, 0, 0, 0, 0]);
        assert_eq!(ajazz_info_request(24, true), [0x00, 0xaa, 0x10, 0x18, 24, 0, 0, 1, 0]);
        assert_eq!(ajazz_info_request(0x1234, false)[4..6], [0x34, 0x12]);
    }

    // test/check-1201b.test.js 'AJAZZ AF82 on 05ac:024f reads 55 AA 80 as AJAZZ mkbms driver does'
    #[test]
    fn ajazz_mkbms_reads_55_aa_80_with_or_without_a_report_id() {
        let reply = |flags: u8, pct: u8, id: Option<u8>| {
            let mut d = vec![0x55, 0x01, 0x80, 0x20, flags, pct, 0x02];
            d.extend([0u8; 40]);
            match id {
                Some(id) => [vec![id], d].concat(),
                None => d,
            }
        };
        let parse = |f: &[u8]| ajazz_mkbms(f, 0x024f, &none());
        assert_eq!(parse(&reply(0x00, 76, None)), Some(Part::new(76, false)));
        assert_eq!(parse(&reply(0x80, 40, Some(6))), Some(Part::new(40, true)));
        assert_eq!(parse(&reply(0xc0, 97, Some(6))), Some(Part::new(100, false)), "full shows 100");
        let mut off = vec![0x55, 0x01, 0x80, 0xff, 0xff, 0xff, 0x00];
        off.extend([0u8; 40]);
        assert_eq!(parse(&off), Some(OFFLINE));
        let mut other = vec![0x55, 0x01, 0x81, 0x11, 0, 50];
        other.extend([0u8; 40]);
        assert_eq!(parse(&other), None);
        assert_eq!(parse(&reply(0x00, 76, None)[..39]), None, "shorter than the answer");
        assert_eq!(parse(&[0x55]), None);
        assert_eq!(parse(&[]), None);
    }

    // test/protocols.test.js 'ASUS ROG mice, MSI VERSA 300, ...' and test/mice-2026-11-27.test.js
    #[test]
    fn asus_mouse_reads_12_07_and_ff_aa_is_asleep() {
        let gladius = Step::new(pad(&[0x00, 0x12, 0x07], 65), asus_mouse);
        assert_eq!(request(&gladius)[..3], [0x00, 0x12, 0x07]);
        assert_eq!(run(&gladius, &frame(&[0x12, 0x07, 0, 0, 66, 0, 0, 0, 0, 1])), Some(Part::new(66, true)));
        assert_eq!(run(&gladius, &frame(&[0xff, 0xaa, 0, 0, 0, 0, 0, 0, 0, 0])), Some(OFFLINE));
        assert_eq!(run(&gladius, &frame(&[0x12, 0x07, 0, 0, 0, 0, 0, 0, 0, 0])), Some(OFFLINE));
        // the ROG OMNI receiver answers as report 3
        assert_eq!(run(&gladius, &frame(&[0x03, 0xff, 0xaa, 0, 0, 0, 0, 0, 0, 0, 0])), Some(OFFLINE));
        assert_eq!(run(&gladius, &frame(&[0x03, 0x12, 0x07, 0, 0, 40, 0, 0, 0, 0, 0])), Some(Part::new(40, false)));
        assert_eq!(run(&gladius, &frame(&[0x12, 0x07, 0, 0, 64, 0, 0, 0, 0, 1])), Some(Part::new(64, true)));
        // HaloBattery's SPEEDNOVA receiver frame: 53 %
        assert_eq!(
            run(&gladius, &frame(&[0x03, 0x12, 0x07, 0x00, 0x00, 0x35, 0x02, 0x14, 0xfd, 0x0e, 0x00])),
            Some(Part::new(53, false))
        );
        assert_eq!(run(&gladius, &frame(&[0x12, 0x07, 0, 0, 101, 0, 0, 0, 0, 1])), Some(OFFLINE), "above 100");
        assert_eq!(run(&gladius, &[0x12, 0x07, 0, 0, 66]), None, "short");
        assert_eq!(run(&gladius, &[0x03]), None);
    }

    // test/protocols.test.js 'Arctis Nova 7 reads levels and percent by model, ...'
    #[test]
    fn nova7_reads_levels_or_percent_by_model() {
        let parse = |f: &[u8], pid| nova7(f, pid, &none());
        assert_eq!(parse(&frame(&[0xb0, 3, 3, 3]), 0x2202), Some(Part::new(75, false)));
        assert_eq!(parse(&frame(&[0xb0, 3, 0x64, 1]), 0x227e), Some(Part::new(100, true)));
        assert_eq!(parse(&frame(&[0xb0, 3, 41, 3]), 0x227e), Some(Part::new(41, false)));
        assert_eq!(parse(&frame(&[0xb0, 0, 0, 0]), 0x2202), Some(OFFLINE));
        assert_eq!(parse(&frame(&[0xb0, 3, 4, 2]), 0x22a4), Some(Part::new(100, true)));
        assert_eq!(parse(&[0xb0, 3, 3], 0x2202), None);
    }

    #[test]
    fn nova_wireless_reads_link_percent_and_charging() {
        let parse = |f: &[u8]| nova_wireless(f, 0x2269, &none());
        assert_eq!(parse(&frame(&[0xb0, 0x02, 0, 80, 1])), Some(OFFLINE));
        assert_eq!(parse(&frame(&[0xb0, 0x03, 0, 80, 1])), Some(Part::new(80, true)));
        assert_eq!(parse(&frame(&[0xb0, 0x03, 0, 180, 0])), Some(Part::new(100, false)));
        assert_eq!(parse(&[0xb0, 0x03, 0, 80]), None);
    }

    // test/protocols.test.js 'Logitech headsets convert voltage through the model curve' and
    // 'switched-off devices read as off instead of a made-up level'
    #[test]
    fn hidpp_voltage_step_uses_the_curve_and_knows_off() {
        let g733 = hidpp_voltage_step([0x08, 0x0a], &G633_CURVE);
        assert_eq!(request(&g733), pad(&[0x11, 0xff, 0x08, 0x0a], 20));
        let at = |mv: u16, state: u8| run(&g733, &pad(&[0x11, 0xff, 8, 0x0a, (mv >> 8) as u8, (mv & 0xff) as u8, state], 20));
        assert_eq!(at(4100, 1), volt(100, false, 4100));
        assert_eq!(at(3750, 1), volt(40, false, 3750));
        assert_eq!(at(3750, 3), volt(40, true, 3750));
        assert_eq!(at(3000, 1), Some(OFFLINE));
        assert_eq!(run(&g733, &pad(&[0x11, 0xff, 0xff, 0x08, 0x0a, 0x05], 20)), Some(OFFLINE));
        // answers to other software's requests are not this headset's battery
        assert_eq!(run(&g733, &pad(&[0x11, 0xff, 0xff, 0x08, 0x1c, 0x05], 20)), None);
        assert_eq!(run(&g733, &pad(&[0x11, 0xff, 0x04, 0x0a, 0x0f, 0xa0, 1], 20)), None);
        assert_eq!(run(&g733, &pad(&[0x11, 0xff, 0x08, 0x1a, 0x0f, 0xa0, 1], 20)), None);
        assert_eq!(run(&g733, &[0x11, 0xff, 0x08, 0x0a, 0x0f, 0xa0]), None, "short");
        let g533 = hidpp_voltage_step([0x07, 0x01], &G533_CURVE);
        assert_eq!(run(&g533, &pad(&[0x11, 0xff, 0x07, 0x01, 0x0f, 0x0a, 0x01], 20)), volt(50, false, 3850));
    }

    // test/protocols.test.js 'HyperX Cloud III, Cloud II Core and Cloud III S ...' (#206 Stinger 2)
    #[test]
    fn cloud2_step_echoes_the_command_and_takes_its_length() {
        let stinger = cloud2_step(0x02, |f| Some(Part::level(clamp_percent(f[7].into()))), 20);
        assert_eq!(request(&stinger).len(), 20);
        assert_eq!(request(&stinger)[..5], [0x06, 0xff, 0xbb, 0x02, 0x00]);
        let reply = [0x06, 0xff, 0xbb, 0x02, 0, 0, 0, 87, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(run(&stinger, &reply), Some(Part::level(87)));
        let charge = cloud2_step(0x03, |f| Some(Part::charging(f[4] == 1)), 52);
        assert_eq!(request(&charge).len(), 52);
        assert_eq!(run(&charge, &reply), None, "another command's answer");
        assert_eq!(run(&charge, &frame(&[0x06, 0xff, 0xbb, 0x03, 1])), Some(Part::charging(true)));
    }

    // test/protocols.test.js 'Corsair Bragi headsets read the battery in tenths, and know a missing headset'
    #[test]
    fn bragi_step_reads_tenths_and_knows_a_missing_headset() {
        let steps = [
            bragi_step(&[0x00], BRAGI_RECEIVER, 0x13, |_| Some(Part::empty())),
            bragi_step(&[0x00], BRAGI_RECEIVER, 0x12, |_| Some(Part::empty())),
            bragi_step(&[0x00], BRAGI_HEADSET, 0x12, |_| Some(Part::empty())),
            bragi_step(&[0x00], BRAGI_HEADSET, 0x0f, bragi_battery),
        ];
        let battery = &steps[3];
        assert_eq!(request(battery)[..6], [0x00, 0x02, 0x09, 0x02, 0x0f, 0x00]);
        assert_eq!(request(battery).len(), 65);
        assert_eq!(run(battery, &frame(&[0x01, 0x01, 0x02, 0x00, 0x52, 0x03])), Some(Part::level(85)));
        assert_eq!(run(battery, &frame(&[0x01, 0x01, 0x02, 0x00, 0x1c, 0x1b])), None, "someone else's answer");
        assert_eq!(run(battery, &frame(&[0x01, 0x00, 0x02, 0x05, 0x00, 0x00])), Some(OFFLINE));
        assert_eq!(run(battery, &frame(&[0x01, 0x01, 0x06, 0x00, 0x00, 0x00])), None, "a status push");
        // the wake-up asks the receiver first, so a receiver reply counts there and not for the headset
        assert_eq!(run(&steps[0], &frame(&[0x01, 0x00, 0x02, 0x00, 0x13, 0x01])), Some(Part::empty()));
        assert_eq!(run(&steps[2], &frame(&[0x01, 0x00, 0x02, 0x00, 0x13, 0x01])), None);
        let se = bragi_step(&[], BRAGI_HEADSET, 0x0f, bragi_battery);
        assert_eq!(request(&se)[..5], [0x02, 0x09, 0x02, 0x0f, 0x00]);
        assert_eq!(request(&se).len(), 64);
        assert_eq!(run(&se, &frame(&[0x01, 0x01, 0x02, 0x00, 0x5a, 0x00])), Some(Part::level(9)));
        assert_eq!(run(&se, &frame(&[0x01, 0x01, 0x02, 0x01, 0x5a, 0x00])), None, "another status");
        assert_eq!(run(&se, &[0x01, 0x01, 0x02, 0x00, 0x5a]), None, "short");
    }

    #[test]
    fn bragi_battery_rounds_tenths_like_math_round() {
        assert_eq!(bragi_battery(0), None);
        assert_eq!(bragi_battery(1001), None);
        assert_eq!(bragi_battery(9), None, "a charging answer meant for iCUE");
        assert_eq!(bragi_battery(10), Some(Part::level(1)));
        assert_eq!(bragi_battery(15), Some(Part::level(2)), "1.5 rounds up");
        assert_eq!(bragi_battery(995), Some(Part::level(100)));
        assert_eq!(bragi_battery(1000), Some(Part::level(100)));
    }

    // test/tabled.test.js 'Corsair dongles read the OpenLinkHub frame, and fall back to the headset frame'
    #[test]
    fn olh_step_reads_the_openlinkhub_frame_from_the_right_source() {
        let slip = olh_step(BRAGI_HEADSET, 0x0f, bragi_battery);
        assert_eq!(request(&slip)[..5], [0x00, 0x09, 0x02, 0x0f, 0x00]);
        assert_eq!(request(&slip).len(), 65);
        assert_eq!(run(&slip, &[0x01, 0x02, 0x00, 0xe8, 0x03]), Some(Part::level(100)));
        assert_eq!(run(&slip, &[0x01, 0x02, 0x00, 0x26, 0x02]), Some(Part::level(55)));
        assert_eq!(run(&slip, &[0x01, 0x02, 0x05, 0, 0]), Some(OFFLINE));
        assert_eq!(run(&slip, &[0x01, 0x01, 0x02, 0x00, 0xe8, 0x03]), None, "the headset framing's reply");
        let cable = olh_step(BRAGI_RECEIVER, 0x0f, bragi_battery);
        assert_eq!(request(&cable)[..4], [0x00, 0x08, 0x02, 0x0f]);
        // the answer's source byte must fit the target: 00 for the device itself, 01 behind the receiver
        assert_eq!(run(&cable, &[0x00, 0x02, 0x00, 0x3e, 0x03]), Some(Part::level(83)));
        assert_eq!(run(&cable, &[0x01, 0x02, 0x00, 0x3e, 0x03]), None);
        assert_eq!(run(&slip, &[0x00, 0x02, 0x00, 0xe8, 0x03]), None, "the receiver answering iCUE for itself");
        assert_eq!(run(&slip, &[0x01, 0x02, 0x00, 0xe8]), None, "short");
    }

    // test/tabled.test.js 'NIGHTSWORD v2 on its cable speaks Slipstream V2' and
    // test/headsets-2026-11-27.test.js 'Corsair SABRE v3 PRO: Slipstream V2 frame'
    #[test]
    fn slipstream_v2_reads_tenths_from_its_endpoint() {
        let cable = slipstream_v2(0x00, bragi_battery);
        assert_eq!(cable(&[0x00, 0x00, 0x01, 0x02, 0x00, 0xe8, 0x03], 0x2b1c, &none()), Some(Part::level(100)));
        let receiver = slipstream_v2(0x01, bragi_battery);
        assert_eq!(receiver(&[0x01, 0x00, 0x01, 0x02, 0x00, 0xac, 0x03], 0x2b42, &none()), Some(Part::level(94)));
        assert_eq!(receiver(&[0x00, 0x00, 0x04, 0x0d, 0, 0, 0], 0x2b42, &none()), None);
        assert_eq!(receiver(&[0x01, 0x00, 0x01, 0x02, 0x05, 0xac, 0x03], 0x2b42, &none()), Some(OFFLINE));
        assert_eq!(receiver(&[0x01, 0x00, 0x01, 0x02, 0x00, 0xac], 0x2b42, &none()), None, "short");
        // the entries' requests, padded as the JS pads them
        let sabre = Step::new(pad(&[0x00, 0x01, 0x01, 0x01, 0x02, 0x0f], 513), slipstream_v2(0x01, bragi_battery));
        assert_eq!(request(&sabre).len(), 513);
    }

    // test/protocols.test.js 'HyperX Cloud Alpha Wireless needs all three answers' and
    // 'HyperX Cloud Alpha Wireless: a level of 0 is not a reading'
    #[test]
    fn alpha_step_echoes_the_command_and_sees_the_reading_so_far() {
        let link = alpha_step(0x03, |f, _| Some(if f[3] == 0x01 { OFFLINE } else { Part::empty() }));
        let charge = alpha_step(0x0c, |f, _| Some(Part::charging(f[3] == 0x01)));
        let level = alpha_step(0x0b, |f, sofar| {
            Some(if f[3] > 0 {
                Part::level(clamp_percent(f[3].into()))
            } else if sofar.charging == Some(true) {
                Part::empty()
            } else {
                OFFLINE
            })
        });
        assert_eq!(request(&level), pad(&[0x21, 0xbb, 0x0b], 31));
        assert_eq!(run(&link, &frame(&[0x21, 0xbb, 0x03, 0x01])), Some(OFFLINE));
        assert_eq!(run(&charge, &frame(&[0x21, 0xbb, 0x0c, 0x01])), Some(Part::charging(true)));
        assert_eq!(run(&level, &frame(&[0x21, 0xbb, 0x0b, 66])), Some(Part::level(66)));
        assert_eq!(run(&level, &frame(&[0x21, 0xbb, 0x0c, 66])), None);
        let charging = Partial { charging: Some(true), ..Default::default() };
        let on_battery = Partial { charging: Some(false), ..Default::default() };
        assert_eq!((level.parse)(&frame(&[0x21, 0xbb, 0x0b, 0]), 0x098d, &on_battery), Some(OFFLINE));
        assert_eq!((level.parse)(&frame(&[0x21, 0xbb, 0x0b, 0]), 0x098d, &charging), Some(Part::empty()));
        assert_eq!(run(&level, &[0x21, 0xbb, 0x0b]), None, "short");
    }

    // test/protocols.test.js 'SteelSeries wireless mice decode the level and charge flag', 'switched-off
    // devices read as off', and test/keyboards-2026-11-27.test.js (Apex Pro)
    #[test]
    fn aerox_battery_reads_5_percent_steps() {
        let parse = |f: &[u8]| aerox_battery(f, 0x1838, &none());
        assert_eq!(parse(&[0xd2, 15]), Some(Part::new(70, false)));
        assert_eq!(parse(&[0xd2, 0x80 | 21]), Some(Part::new(100, true)));
        assert_eq!(parse(&[0xd2, 0]), Some(OFFLINE), "rivalcfg: level -5");
        assert_eq!(parse(&[0xd2, 0x7f]), Some(OFFLINE));
        assert_eq!(parse(&[0xd2, 0x14]), Some(Part::new(95, false)));
        assert_eq!(parse(&[0x92, 0x80 | 0x15]), Some(Part::new(100, true)));
        assert_eq!(parse(&[0xd2]), None);
        let aerox = Step::new(vec![0x00, 0xd2], aerox_battery);
        assert_eq!(request(&aerox), [0x00, 0xd2]);
    }

    // test/protocols.test.js 'Razer BlackShark V3 asks class 0x21 with the XOR byte' and
    // test/headsets-2026-11-27.test.js 'Razer V2 HyperSpeed and Kraken V4: the V3 frame by domain'
    #[test]
    fn razer_frames_carry_the_xor_and_media_tek_reads_by_domain() {
        let v3 = razer_headset_request(0x21, 0x80);
        assert_eq!(v3[..11], [0x02, 0x00, 0x60, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x80, 0x21]);
        assert_eq!(v3[62], 0xc7, "as Joule logs it");
        assert_eq!(v3.len(), 64);
        let rx = razer_media_tek(0x80);
        assert_eq!(request(&rx)[9], 0x80);
        assert_eq!(request(&rx)[62], 0xc7);
        let cable = razer_media_tek(0x00);
        assert_eq!(request(&cable)[9], 0x00);
        assert_eq!(request(&cable)[62], 0x47);
        let reply = frame(&[0x02, 0x00, 0x61, 0, 0, 0, 5, 0, 0, 0x80, 0x21, 0x01, 0x01, 87]);
        assert_eq!(run(&rx, &reply), Some(Part::level(87)));
        assert_eq!(run(&cable, &reply), Some(Part::level(87)), "a cable may answer as 0x80");
        assert_eq!(run(&rx, &frame(&[0x02, 0x00, 0x61, 0, 0, 0, 5, 0, 0, 0x80, 0x21, 0x01, 0x01, 0xff])), Some(OFFLINE));
        assert_eq!(run(&rx, &frame(&[0x02, 0x00, 0x61, 0, 0, 0, 5, 0, 0, 0x00, 0x21, 0x01, 0x01, 50])), None, "another domain");
        assert_eq!(run(&rx, &frame(&[0x02, 0x02, 0x60, 0, 0, 0, 0x0a, 0, 0, 0x80, 0x60, 0x01, 0x06, 0x08])), None);
        assert_eq!(run(&rx, &reply[..13]), None, "short");
    }

    // test/headsets-2026-11-27.test.js 'Razer BlackShark V2 Pro 2020 and Nari: Avnera feature read in millivolts'
    #[test]
    fn avnera_step_is_a_feature_exchange_on_report_ff() {
        let s = avnera_step(
            &[0xff, 0x0a, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x02, 0x05],
            |f, _, _| {
                if f.len() < 14 || f[0] != 0xff || f[1] != 0x0f || f[3] != 0xfe {
                    return None;
                }
                let mv = (u32::from(f[12]) << 8) | u32::from(f[13]);
                if mv == 0 {
                    return Some(OFFLINE);
                }
                if f[11] == 0x06 {
                    return Some(Fields::new(100, false).with_voltage(mv).into());
                }
                Some(Fields::new(from_voltage(f64::from(mv), &LI_ION), f[11] == 0x09).with_voltage(mv).into())
            },
            100,
            5,
        );
        assert_eq!((s.via, s.report_id, s.length, s.wait_ms, s.tries), (Via::Feature, 0xff, 64, Some(100), Some(5)));
        assert_eq!(request(&s)[..9], [0xff, 0x0a, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x02, 0x05]);
        assert_eq!(request(&s).len(), 64);
        let reply = |state: u8, mv: u16| frame(&[0xff, 0x0f, 0x05, 0xfe, 0x12, 0x04, 0x1f, 0x08, 0x05, 0, 0, state, (mv >> 8) as u8, (mv & 0xff) as u8]);
        assert_eq!(run(&s, &reply(0x01, 4150)), volt(100, false, 4150));
        assert_eq!(run(&s, &reply(0x09, 3900)), volt(70, true, 3900));
        assert_eq!(run(&s, &reply(0x01, 0)), Some(OFFLINE));
        assert_eq!(run(&s, &frame(&[0xff, 0x01, 0x00, 0xfe])), None);
    }

    // test/check-1201b.test.js 'Barracuda X (2021) 0536 takes the Avnera read; EPOS BTD 800 ...'
    #[test]
    fn epos_reads_the_capricorn_battery_datagram() {
        let mut req = vec![0x01, 0xeb, 0xfe, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00, 0x04, 0x00, epos_crc(&EPOS_BATTERY_BODY), 0x00];
        req.extend(EPOS_BATTERY_BODY);
        assert_eq!(req, [0x01, 0xeb, 0xfe, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00, 0x04, 0x00, 0xa5, 0x00, 0x12, 0x00, 0x03, 0x00]);
        let parse = |f: &[u8]| epos_battery(f, 0x0382, &none());
        // captured on the owner's BTD 800 (issue #324) at 100 %
        let seen = frame(&[0x01, 0xeb, 0xfe, 0x01, 0x00, 0x01, 0x00, 0x04, 0x00, 0x06, 0x00, 0xf8, 0x00, 0x12, 0x00, 0x03, 0x00, 0x64, 0x00]);
        assert_eq!(parse(&seen), Some(Part::level(100)));
        let mut bad = seen.clone();
        bad[11] = 0x00;
        assert_eq!(parse(&bad), None, "a wrong CRC is not read");
        let other = frame(&[0x01, 0xeb, 0xfe, 0x01, 0x00, 0x01, 0x00, 0x04, 0x00, 0x06, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x0c, 0x00, 0x06, 0x00]);
        assert_eq!(parse(&other), None);
        let unreached = frame(&[0x01, 0xeb, 0xfe, 0x01, 0x00, 0x05, 0x30, 0x01, 0x00, 0x04, 0x00, 0xa5, 0x00, 0x12, 0x00, 0x03, 0x00]);
        assert_eq!(parse(&unreached), Some(OFFLINE));
        assert_eq!(parse(&seen[..18]), None, "short");
        let mut long = seen.clone();
        long[9] = 0xff; // a body longer than the frame
        assert_eq!(parse(&long), None);
    }

    // test/headsets-2026-11-27.test.js 'Jabra GN battery, Lenovo VoIP, Poly BT600 and JBL Quantum'
    #[test]
    fn jabra_step_gets_the_battery_of_the_right_destination() {
        let link = jabra_step(0x04);
        assert_eq!(request(&link)[..7], [0x05, 0x04, 0x00, 0x5a, 0x46, 0x12, 0x02]);
        assert_eq!(run(&link, &frame(&[0x05, 0x01, 0x04, 0x5a, 0xc6, 0x12, 0x02, 0x01, 66])), Some(Part::new(66, true)));
        assert_eq!(run(&link, &frame(&[0x05, 0x01, 0x04, 0x5a, 0xc6, 0xfe, 0xf4])), Some(OFFLINE));
        assert_eq!(run(&link, &frame(&[0x05, 0x01, 0x04, 0x5a, 0xc6, 0xfe, 0x01])), None, "another error");
        assert_eq!(run(&link, &frame(&[0x05, 0x01, 0x04, 0x5b, 0xc6, 0x12, 0x02, 0x01, 66])), None, "another sequence");
        assert_eq!(request(&jabra_step(0x08))[1], 0x08);
    }

    // test/scan-1129.test.js 'table parsers: AK820 MAX, NuPhy, AJ200, Nape Pro, GameSir Nova'
    #[test]
    fn nuphy_reads_the_battery_byte_of_the_current_mode() {
        let mut nu = vec![0u8; 64];
        nu[..9].copy_from_slice(&[0xaa, 0x05, 0x00, 0, 0x01, 0x20, 0x00, 0x00, 0x80 | 50]);
        nu[3] = nu[4..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        assert_eq!(nuphy_battery(&nu, 0x20, 0x2620), Some(Part::new(50, true)));
        assert_eq!(nuphy_battery(&nu, nuphy_offset(&with_mode(0)), 0x2620), Some(Part::new(50, true)));
        // another offset's reply is not this one's
        assert_eq!(nuphy_battery(&nu, 0x60, 0x2620), None);
        let mut bad = nu.clone();
        bad[3] ^= 1;
        assert_eq!(nuphy_battery(&bad, 0x20, 0x2620), None);
        // NuPhy IO reads the battery of the current mode: mode 1 (Windows on a WH80) at offset 96
        assert_eq!(nuphy_func_request(nuphy_offset(&with_mode(1))), [0x00, 0x55, 0x05, 0x00, 0x61, 0x01, 0x60, 0x00, 0x00]);
        assert_eq!(nuphy_func_request(nuphy_offset(&none())), [0x00, 0x55, 0x05, 0x00, 0x21, 0x01, 0x20, 0x00, 0x00]);
        assert_eq!(nuphy_func_request(0x1e0)[4..8], [0xe2, 0x01, 0xe0, 0x01]);
        let mut m1 = vec![0u8; 64];
        m1[..9].copy_from_slice(&[0xaa, 0x05, 0x00, 0, 0x01, 0x60, 0x00, 0x00, 77]);
        m1[3] = m1[4..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        assert_eq!(nuphy_battery(&m1, nuphy_offset(&with_mode(1)), 0x2620), Some(Part::new(77, false)));
        assert_eq!(nuphy_battery(&m1, nuphy_offset(&with_mode(0)), 0x2620), None, "another mode's byte");
        assert_eq!(nuphy_battery(&m1[..8], 0x60, 0x2620), None, "short");
    }

    // test/scan-1130.test.js 'MCHOSE K87 V3: QHW request and reply (#305)'
    #[test]
    fn qhw_request_runs_a_sequence_and_xors_bytes_2_to_7() {
        let r = qhw_request();
        assert_eq!(r[..7], [0x4d, 1, 3, 0, 4, 9, 0]);
        assert_eq!(r[8], r[2..8].iter().fold(0, |x, b| x ^ b));
        assert_eq!(r.len(), 9);
        let next = qhw_request();
        assert_ne!(next[7], r[7], "a fresh sequence number");
    }

    // test/recheck-1201.test.js 'HECATE G5 Max: read as HECATE's own app reads it' and
    // test/scan-1130.test.js 'HECATE G5 Max: receiver, dock base and cable replies (#310)'
    #[test]
    fn hecate_reads_like_hecates_app() {
        let entries = vec![
            hecate("HECATE G5 Max", &[0xa00b], 0xd0, "(?i)mi_03&col03", "(?i)mi_03&col04"),
            hecate("HECATE G5 Max (dock base)", &[0xa228], 0xd0, "(?i)mi_04&col03", "(?i)mi_04&col04"),
            hecate("HECATE G5 MAX v2", &[0xa23f], 0xd0, "(?i)mi_04&col03", "(?i)mi_04&col04"),
            Entry { wired: true, ..hecate("HECATE G5 Max (cable)", &[0xa211, 0xa229, 0xa23e], 0xe0, "(?i)mi_03&col02", "(?i)mi_03&col03") },
        ];
        let find = |pid| find_in(&entries, &test_device(0x35bb, pid, "HECATE G5 MAX", &[])).unwrap();
        let rx = find(0xa00b);
        assert_eq!((rx.kind, rx.family.as_deref()), ("headset", Some("HECATE G5 Max")));
        assert_eq!(request(&rx.steps[0]), [0xd0, 0x35, 0xbb, 0x01, 0x00]);
        let wake = rx.wake.as_ref().unwrap();
        assert_eq!((wake.request.as_slice(), wake.wait_ms), (&[0xed, 0x01][..], Some(200)));
        let step = &rx.steps[0];
        assert_eq!(run(step, &frame(&[0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x01, 64, 0])), Some(Part::new(64, false)));
        assert_eq!(run(step, &frame(&[0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x00, 64, 1])), Some(OFFLINE), "headset not on the air");
        assert_eq!(run(step, &frame(&[0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x01, 100, 2])), Some(Part::new(100, false)), "2 is full");
        assert_eq!(run(step, &frame(&[0xd0, 0x35, 0xbb, 0x01, 0x00, 0x01, 64, 0])), None, "the echo of the request");
        assert_eq!(run(step, &[0xd0, 0x35, 0xbb, 0x0a, 0, 1, 73, 0]), Some(Part::new(73, false)));
        assert_eq!(run(step, &[0x4a, 0x4c, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(run(step, &[0xd0, 0x35, 0xbb, 0x03, 0, 1, 73, 1]), Some(Part::level(73)), "a length of 3: no charge byte");
        assert_eq!(run(&find(0xa228).steps[0], &[0xd0, 0x35, 0xbb, 0x0a, 0, 1, 73, 1]), Some(Part::new(73, true)));
        let cable = find(0xa211);
        assert!(cable.wired);
        assert_eq!(run(&cable.steps[0], &frame(&[0xe0, 0x35, 0xbb, 0x07, 0x00, 0x00, 55, 1])), Some(Part::new(55, true)), "always there on the cable");
        assert_eq!(run(&cable.steps[0], &[0xe0, 0x35, 0xbb, 0x07, 0, 1, 40, 1]), Some(Part::new(40, true)));
        for pid in [0xa229, 0xa23e] {
            assert_eq!(find(pid).name, "HECATE G5 Max (cable)");
        }
        assert_eq!(request(&find(0xa23f).steps[0])[0], 0xd0);
        assert_eq!(hecate_battery(&[0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x01, 101, 0], 0xd0, true), None, "101 % 101 is no level");
    }

    // test/recheck-1201.test.js 'Keychron Nape Pro: the receiver slot holds the pid little-endian (0440)'
    // and test/scan-1129.test.js
    #[test]
    fn nape_linked_finds_a_nape_pro_in_any_slot() {
        let parse = |f: &[u8]| nape_linked(f, 0xd027, &none());
        assert_eq!(parse(&frame(&[0xb2, 0, 0x34, 0x34, 0x40, 0x04, 0x01])), Some(Part::empty()));
        assert_eq!(parse(&frame(&[0xb2, 0, 0x34, 0x34, 0x40, 0x04, 0x00])), Some(OFFLINE), "slot not connected");
        assert_eq!(parse(&frame(&[0xb2, 0, 0x34, 0x34, 0x60, 0x08, 0x01])), None, "another mouse");
        let mut b2 = vec![0u8; 32];
        b2[0] = 0xb2;
        b2[7..12].copy_from_slice(&[0x34, 0x34, 0x40, 0x04, 1]);
        assert_eq!(parse(&b2), Some(Part::empty()));
        b2[11] = 0;
        assert_eq!(parse(&b2), Some(OFFLINE));
        let mut third = vec![0u8; 17];
        third[0] = 0xb2;
        third[12..17].copy_from_slice(&[0x34, 0x34, 0x40, 0x04, 1]);
        assert_eq!(parse(&third), Some(Part::empty()));
        assert_eq!(parse(&third[..16]), None, "short");
    }

    // test/protocols.test.js 'MCHOSE V9 PRO reads like the X9', 'MCHOSE V9 Pro 2 ... the X9 reads charging,
    // full and asleep', and test/headsets-2026-11-27.test.js 'FIFINE HT6 reads like the X9'
    #[test]
    fn mchose_status_reads_level_state_and_asleep() {
        let v9 = Step::new(pad(&[0x55, 0x65, 0x01], 64), mchose_status);
        assert_eq!(request(&v9)[..3], [0x55, 0x65, 0x01]);
        assert_eq!(run(&v9, &frame(&[0x55, 0x65, 0x32, 0x02])), Some(Part::new(50, false)));
        assert_eq!(run(&v9, &frame(&[0x55, 0x65, 0x64, 0x04])), Some(Part::new(100, false)), "#43's scan");
        assert_eq!(run(&v9, &frame(&[0x55, 0x65, 0x32, 26])), Some(OFFLINE));
        assert_eq!(run(&v9, &frame(&[0x55, 0x0a])), Some(OFFLINE));
        assert_eq!(run(&v9, &frame(&[0x55, 0x65, 0x32, 0x05])), None);
        assert_eq!(run(&v9, &frame(&[0x55, 0x65, 0x32, 0x03])), Some(Part::new(50, true)));
        assert_eq!(run(&v9, &frame(&[0x55, 0x65, 80, 3])), Some(Part::new(80, true)));
        assert_eq!(run(&v9, &frame(&[0x55, 0x65, 80, 0x1a])), Some(OFFLINE));
        assert_eq!(run(&v9, &frame(&[0x55, 0x65, 0xc8, 0x02])), Some(Part::new(100, false)), "clamped");
        assert_eq!(run(&v9, &[0x55, 0x65, 0x32]), None, "short");
    }

    // test/headsets-2026-11-27.test.js 'Razer BlackShark V3 X: feature report 7, checksum over bytes 3-60'
    #[test]
    fn black_shark_v3x_checks_its_xor() {
        let level = black_shark_v3x(0x80, |v| Some(if (1..=100).contains(&v) { Part::level(v) } else { OFFLINE }));
        let charge = black_shark_v3x(0x84, |v| Some(Part::charging(v == 1)));
        assert_eq!((level.via, level.report_id, level.length, level.wait_ms, level.tries), (Via::Feature, 0x07, 64, Some(50), Some(4)));
        assert_eq!(request(&level)[62], 0x85);
        assert_eq!(request(&charge)[62], 0x81);
        let reply = |cmd: u8, value: u8| {
            let mut f = frame(&[0x07, 0x02, 0x03, 0, 0, 0, 0x02, 0x07, cmd, 0, value]);
            f[62] = f[3..61].iter().fold(0, |x, b| x ^ b);
            f
        };
        assert_eq!(run(&level, &reply(0x80, 49)), Some(Part::level(49)));
        assert_eq!(run(&charge, &reply(0x84, 1)), Some(Part::charging(true)));
        let mut busy = reply(0x80, 49);
        busy[1] = 0x01;
        assert_eq!(run(&level, &busy), None);
        let mut bad = reply(0x80, 49);
        bad[62] ^= 1;
        assert_eq!(run(&level, &bad), None);
        assert_eq!(run(&level, &reply(0x80, 49)[..62]), None, "short");
    }

    // test/headsets-2026-11-27.test.js 'ASUS Strix Go and TUF H3, HyperX Cloud Core: Avnera millivolts to levels'
    #[test]
    fn strix_go_reads_millivolts_in_armoury_crate_steps() {
        let go = avnera_step(&[0xff, 0x08, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x03, 0x52, 0x01], strix_go, 35, 3);
        assert_eq!((go.wait_ms, go.tries), (Some(35), Some(3)));
        let reply = |chg: u8, mv: u16| frame(&[0xff, 0x1b, 0, 0, 0, 0, 0, 0, 0, chg, 0, (mv & 0xff) as u8, (mv >> 8) as u8]);
        assert_eq!(run(&go, &reply(0x03, 3850)), volt(75, false, 3850));
        assert_eq!(run(&go, &reply(0x0a, 4300)), volt(100, true, 4140), "160 mV lower while charging");
        assert_eq!(run(&go, &frame(&[0xff, 0x00])), Some(OFFLINE));
        assert_eq!(run(&go, &reply(0x03, 900)), None, "no cell reads 900 mV: a stray frame");
        assert_eq!(run(&go, &reply(0x03, 0)), Some(OFFLINE));
        assert_eq!(run(&go, &reply(0x03, 3600)), volt(25, false, 3600));
        assert_eq!(run(&go, &reply(0x03, 3400)), volt(10, false, 3400));
        assert_eq!(run(&go, &reply(0x03, 3850)[..12]), None, "short");
    }

    // test/headsets-2026-11-27.test.js 'HyperX Cloud Alpha 2: on/off first, then level and charging' and
    // test/mice-2026-11-27.test.js (Haste 2)
    #[test]
    fn hyperx_alpha2_steps_check_on_then_read() {
        let steps = hyperx_alpha2_steps();
        let (on, level) = (&steps[0], &steps[1]);
        assert_eq!(request(on), pad(&[0x52, 0x01], 64));
        assert_eq!(request(level), pad(&[0x50, 0x02], 64));
        assert_eq!(run(on, &frame(&[0x53, 0x01, 0])), Some(OFFLINE));
        assert_eq!(run(on, &frame(&[0x53, 0x01, 1])), Some(Part::empty()));
        assert_eq!(run(level, &frame(&[0x51, 0x02, 91, 1])), Some(Part::new(91, true)));
        assert_eq!(run(level, &frame(&[0x51, 0x02, 80, 0])), Some(Part::new(80, false)));
        assert_eq!(run(level, &frame(&[0x51, 0x02, 0, 0])), None);
        assert_eq!(run(level, &[0x51, 0x02, 80]), None, "short");
    }

    // test/protocols.test.js 'ROG Claymore II asks 12 01' and test/keyboards-2026-11-27.test.js
    // 'ASUS ROG keyboards: 12 01, level at 5 (Falchion family at 10), FF AA asleep'
    #[test]
    fn asus_keyboard_reads_the_level_where_the_family_puts_it() {
        assert_eq!(asus_keyboard(&frame(&[0x12, 0x01, 0, 0, 0, 0x4d, 0, 0, 1]), 5), Some(Part::new(77, true)));
        assert_eq!(asus_keyboard(&frame(&[0x12, 0x01, 0, 0, 0, 0xff, 0xaa, 0, 0]), 5), Some(OFFLINE));
        assert_eq!(asus_keyboard(&frame(&[0x12, 0x02, 0, 0, 0, 50, 0, 0, 0]), 5), None);
        assert_eq!(asus_keyboard(&frame(&[0xff, 0xaa, 0, 0, 0, 0, 0, 0, 0]), 5), Some(OFFLINE));
        assert_eq!(asus_keyboard(&frame(&[0xff, 0xaa]), 5), Some(OFFLINE));
        assert_eq!(asus_keyboard(&frame(&[0x12, 0x01, 0, 0, 0, 8, 0, 0, 0, 0, 82]), 10), Some(Part::new(82, false)));
        assert_eq!(asus_keyboard(&[0x12, 0x01, 0, 0, 0, 77, 0, 0], 5), None, "short");
        assert_eq!(asus_keyboard(&[0x12, 0x01, 0, 0, 0, 8, 0, 0, 0, 0], 10), None, "the Falchion's level not there");
        assert_eq!(asus_keyboard(&[0xff], 5), None);
    }

    // test/keyboards-2026-11-27.test.js 'Lofree on its Compx receiver: the keyboard flag, and only by name'
    #[test]
    fn lofree_frames_sum_to_55_and_check_the_keyboard_is_on() {
        let steps = lofree_steps();
        let (status, battery) = (&steps[0], &steps[1]);
        assert_eq!(request(status), [0x08, 0x03, 0, 0, 0, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xca]);
        assert_eq!(request(battery)[16], 0xc9);
        assert_eq!(run(status, &frame(&[0x08, 0x03, 0, 0, 0, 0, 0])), Some(OFFLINE));
        assert_eq!(run(status, &frame(&[0x08, 0x03, 0, 0, 0, 0, 1])), Some(Part::empty()));
        assert_eq!(run(battery, &frame(&[0x08, 0x04, 0, 0, 0, 0, 66, 1])), Some(Part::new(66, true)));
        assert_eq!(run(battery, &frame(&[0x08, 0x04, 0, 0, 0, 0, 0, 1])), None);
    }

    // test/mice-2026-11-27.test.js 'Darmoshark N5 receiver and cable: the Nordic frame sums to 0xA1' (an answer's needn't)
    #[test]
    fn nordic_frames_sum_to_a1() {
        let cable = nordic_request(0x01, 0x1e);
        assert_eq!(cable.len(), 65);
        assert_eq!(cable[1..].iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0xa1);
        let mut reply = vec![0u8; 64];
        reply[0] = 0x01;
        reply[3] = 0x01;
        reply[6] = 63;
        reply[63] = 0xa1u8.wrapping_sub(reply[..63].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        assert_eq!(nordic_battery(&reply, 0x073c, &none()), Some(Part::new(63, false)));
        reply[63] = reply[63].wrapping_add(1);
        assert_eq!(nordic_battery(&reply, 0x073c, &none()), Some(Part::new(63, false)));
        reply[5] = 0x32; // no charge state
        assert_eq!(nordic_battery(&reply, 0x073c, &none()), Some(Part::level(63)));
        // the level at 11 when bytes 6-7 are 15 19
        let mut b = vec![0u8; 64];
        b[0] = 0x41;
        b[3] = 0x01;
        b[6] = 0x15;
        b[7] = 0x19;
        b[11] = 72;
        b[63] = 0xa1u8.wrapping_sub(b[..63].iter().fold(0u8, |a, x| a.wrapping_add(*x)));
        assert_eq!(nordic_battery(&b, 0x0728, &none()), Some(Part::new(72, false)));
        assert_eq!(nordic_battery(&b[..63], 0x0728, &none()), None, "short");
        assert_eq!(nordic_request(0x41, 0xde)[1..5], [0x41, 0x00, 0x81, 0x01]);
    }

    // test/mice-2026-11-27.test.js 'SteelSeries Aerox 3 Gen 2, Rival 650 and Rival Pro'
    #[test]
    fn aerox3_gen2_reads_plain_percent() {
        let dongle = aerox3_gen2(0xd2);
        let cable = aerox3_gen2(0x92);
        assert_eq!(dongle(&[0xd2, 0x00, 0x61, 0x00], 0x1890, &none()), Some(Part::new(97, false)));
        assert_eq!(cable(&[0x92, 0x01, 0x64, 0x00], 0x1892, &none()), Some(Part::new(100, true)));
        assert_eq!(dongle(&[0xd2, 0x00, 0xff, 0x00], 0x1890, &none()), None);
        assert_eq!(dongle(&[0xd2, 0x00, 0x00, 0x00], 0x1890, &none()), Some(OFFLINE));
        assert_eq!(dongle(&[0x92, 0x00, 0x61, 0x00], 0x1890, &none()), None, "the other opcode");
        assert_eq!(dongle(&[0xd2, 0x00], 0x1890, &none()), None);
    }

    // test/mice-2026-11-27.test.js 'VAXEE, CROCIRIS, DARKRIM, Ninjutso, Delux and Redragon M690 PRO'
    #[test]
    fn vaxee_ninjutso_and_delux_feature_steps() {
        let vax_level = vaxee_step(0x0b, |v| (1..=20).contains(&v).then(|| Part::level(v * 5)));
        let vax_charge = vaxee_step(0x10, |v| Some(Part::charging(v != 0)));
        assert_eq!((vax_level.via, vax_level.report_id, vax_level.length, vax_level.wait_ms, vax_level.tries), (Via::Feature, 0x0e, 64, Some(100), Some(3)));
        assert_eq!(request(&vax_level)[..5], [0x0e, 0xa5, 0x0b, 0x01, 0x01]);
        assert_eq!(run(&vax_level, &frame(&[0x0e, 0xa5, 0x0b, 0, 0, 17])), Some(Part::level(85)));
        assert_eq!(run(&vax_charge, &frame(&[0x0e, 0xa5, 0x10, 0, 0, 1])), Some(Part::charging(true)));
        assert_eq!(run(&vax_charge, &frame(&[0x0e, 0xa5, 0x0b, 0, 0, 1])), None, "the other command");
        let nin_level = ninjutso_step(0x12, |v| (1..=100).contains(&v).then(|| Part::level(v)));
        assert_eq!((nin_level.report_id, nin_level.length, nin_level.wait_ms, nin_level.tries), (0x06, 16, Some(30), Some(4)));
        assert_eq!(request(&nin_level), pad(&[0x06, 0x12, 0x00, 0x00, 0x01], 16));
        assert_eq!(run(&nin_level, &[0x06, 0x12, 0, 0, 0, 0, 0, 0, 90, 0, 0, 0, 0, 0, 0, 0]), Some(Part::level(90)));
        assert_eq!(run(&nin_level, &[0x06, 0x12, 0, 0, 0, 0, 0, 0]), None, "short");
        let (a, b) = (delux_request(), delux_request());
        assert_ne!(a[4], b[4]);
        assert_eq!(a.len(), 33);
        assert_eq!(a[..4], [0x0c, 0x01, 0x20, 0x00]);
    }

    // test/mice-2026-11-27.test.js 'ASUS ROG and TUF mice: 12 07 by interface, report 3 for the SPEEDNOVA receiver'
    // test/check-1203 'ASUS ROG Strix Impact II Wireless (#343): 12 07, level in quarters as G-Helper reads it'
    #[test]
    fn asus_strix_impact_ii_reads_quarters() {
        let dev = crate::LogicalDevice {
            channels: vec![crate::Channel { path: std::ffi::CString::new("a").unwrap(), usage_page: 0xff01, usage: 1, interface: 0 }],
            ..test_device(0x0b05, 0x1949, "", &[])
        };
        let e = super::super::find(&dev).unwrap();
        assert_eq!(e.name, "ASUS ROG Strix Impact II Wireless");
        let request = e.steps[0].request.build(&Partial::default()).unwrap();
        assert_eq!(request[..3], [0x00, 0x12, 0x07]);
        let reply = |level: u8, charging: u8| vec![0x12, 0x07, 0, 0, level, 0, 0, 0, 0, charging, 0, 0];
        let parse = |f: &[u8]| (e.steps[0].parse)(f, 0x1949, &Partial::default());
        assert_eq!(parse(&reply(4, 0)), Some(Part::new(100, false)));
        assert_eq!(parse(&reply(1, 1)), Some(Part::new(25, true)));
        assert_eq!(parse(&reply(60, 0)), None, "not a quarter count");
        assert_eq!(parse(&[0xff, 0xaa, 0, 0]), Some(OFFLINE));
        assert_eq!(crate::drivers::detect(&dev).map(|d| d.id()), Some("tabled"));
    }

    // test/check-1203 'HyperX Cloud II Wireless (HP) 03f0:018b (#87): matched on FF90/0303 off interface 0, 20-byte 06 FF BB 02'
    #[test]
    fn hyperx_cloud_ii_hp_dongle_off_interface_0_20_bytes() {
        let ch = |path: &str, page, usage, interface| crate::Channel { path: std::ffi::CString::new(path).unwrap(), usage_page: page, usage, interface };
        let dev = crate::LogicalDevice {
            channels: vec![ch("a", 0xff90, 0x0303, 3), ch("b", 0xffc0, 1, 3)],
            ..test_device(0x03f0, 0x018b, "", &[])
        };
        let e = super::super::find(&dev).unwrap();
        assert_eq!(e.name, "HyperX Cloud II Wireless (HP)");
        let request = e.steps[0].request.build(&Partial::default()).unwrap();
        assert_eq!(request.len(), 20);
        assert_eq!(request[..4], [0x06, 0xff, 0xbb, 0x02]);
        let mut level = vec![0x06, 0xff, 0xbb, 0x02, 0, 0, 0, 91];
        level.resize(20, 0);
        assert_eq!((e.steps[0].parse)(&level, 0x018b, &Partial::default()), Some(Part::level(91)));
        assert_eq!((e.steps[0].parse)(&[0x06, 0xff, 0xbb, 0x20, 0x00, 0x01, 0, 0, 0, 0], 0x018b, &Partial::default()), None, "the mute message from the scan");
        let old = crate::LogicalDevice { product_id: 0x0696, channels: vec![ch("a", 0xff90, 0x0303, 0)], ..dev };
        assert_eq!(super::super::find(&old).unwrap().name, "HyperX Cloud II Wireless");
    }

    #[test]
    fn asus_mice_build_wireless_cable_and_receiver_entries() {
        let entries = asus_mice();
        let find = |pid| find_in(&entries, &test_device(0x0b05, pid, "ASUS mouse", &[]));
        let chakram = find(0x1a1a).unwrap();
        assert_eq!(chakram.name, "ASUS ROG Chakram X");
        assert_eq!(request(&chakram.steps[0])[..3], [0x00, 0x12, 0x07]);
        assert_eq!(request(&chakram.steps[0]).len(), 65);
        assert_eq!(run(&chakram.steps[0], &frame(&[0x12, 0x07, 0, 0, 64, 0, 0, 0, 0, 1])), Some(Part::new(64, true)));
        assert!(!chakram.wired && chakram.family.is_none());
        let cable = find(0x1a18).unwrap();
        assert_eq!((cable.name.as_str(), cable.wired, cable.family.as_deref()), ("ASUS ROG Chakram X (cable)", true, None));
        assert_eq!(request(&find(0x1b63).unwrap().steps[0]).len(), 64);
        assert_eq!(find(0x1b63).unwrap().family.as_deref(), Some("ASUS ROG OMNI receiver"));
        assert_eq!(find(0x1a70).unwrap().family, None, "the Gladius III AimPoint has its own receiver entry");
        assert_eq!(find(0x1c69).unwrap().family.as_deref(), Some("ASUS ROG Harpe II Ace"));
        let rx = find(0x1ad0).unwrap();
        assert_eq!((rx.name.as_str(), rx.family.as_deref(), rx.wired), ("ASUS ROG Harpe II Ace (receiver)", Some("ASUS ROG Harpe II Ace"), false));
        assert_eq!(request(&rx.steps[0]), pad(&[0x03, 0x12, 0x07], 64));
        assert_eq!(
            run(&rx.steps[0], &frame(&[0x03, 0x12, 0x07, 0x00, 0x00, 0x35, 0x02, 0x14, 0xfd, 0x0e, 0x00])),
            Some(Part::new(53, false))
        );
        let md200 = find(0x1a24).unwrap();
        assert_eq!(md200.name, "ASUS MD200");
        let rules = md200.channel.as_ref().unwrap();
        assert_eq!((rules[0].usage_page, rules[0].interface, rules[1].usage_page, rules[1].interface), (Some(0xff01), Some(2), None, Some(2)));
        // one entry per id, wireless before cable per row, the receiver last
        assert_eq!(entries.len(), 69, "as many as asusMice() in table.js (45c0635)");
        assert_eq!(entries.last().unwrap().product_ids, [0x1c92, 0x1c91]);
        assert_eq!(entries[entries.len() - 2].product_ids, [0x1ad0]);
        assert!(find(0x1a72).is_none(), "the Gladius III AimPoint's own receiver entry is elsewhere");
    }

    // test/check-1208-evening.test.js 'ASUS ROG Chakram (#437): 12 07 like the other ROG mice, level in
    // quarters'
    #[test]
    fn asus_rog_chakram_reads_12_07_level_in_quarters() {
        let rx = super::super::find(&test_device(0x0b05, 0x18e5, "ROG CHAKRAM", &[])).unwrap();
        let cable = super::super::find(&test_device(0x0b05, 0x18e3, "ROG CHAKRAM", &[])).unwrap();
        assert_eq!((rx.name.as_str(), cable.name.as_str()), ("ASUS ROG Chakram", "ASUS ROG Chakram (cable)"));
        assert!(cable.wired && !rx.wired);
        assert_eq!((rx.family.as_deref(), cable.family.as_deref()), (None, None), "it has a receiver of its own");
        assert!(crate::unconfirmed::IDS.contains(&"0b05:18e5") && crate::unconfirmed::IDS.contains(&"0b05:18e3"));
        assert_eq!(request(&rx.steps[0])[..3], [0x00, 0x12, 0x07]);
        assert_eq!((request(&rx.steps[0]).len(), request(&cable.steps[0]).len()), (65, 65));
        // The reporter's mouse was at 50 %: level 2 of 4.
        assert_eq!(run(&rx.steps[0], &frame(&[0x12, 0x07, 0, 0, 2, 0, 0, 0, 0, 0])), Some(Part::new(50, false)));
        assert_eq!(run(&cable.steps[0], &frame(&[0x12, 0x07, 0, 0, 4, 0, 0, 0, 0, 1])), Some(Part::new(100, true)));
        assert_eq!(run(&rx.steps[0], &frame(&[0x12, 0x07, 0, 0, 50, 0, 0, 0, 0, 0])), None);
        // The Chakram X still reads percent.
        let x = super::super::find(&test_device(0x0b05, 0x1a1a, "ROG CHAKRAM X", &[])).unwrap();
        assert_eq!(run(&x.steps[0], &frame(&[0x12, 0x07, 0, 0, 64, 0, 0, 0, 0, 0])), Some(Part::new(64, false)));
        let mut d = test_device(0x0b05, 0x18e5, "", &[(0x000c, 1), (0x0001, 0x80), (0xff00, 1), (0xff01, 1), (0x0001, 5), (0x0001, 6)]);
        d.channels.iter_mut().for_each(|c| c.interface = 0);
        assert_eq!(crate::drivers::detect(&d).map(|drv| drv.id()), Some("tabled"));
    }

    // test/webdrivers-2026-11-27.test.js 'MCHOSE 0x4D, VGN ldMs and king, Pulsar Fusion2'
    #[test]
    fn vgn_king_and_pulsar_fusion2() {
        let king = vgn_king();
        assert_eq!(request(&king)[..9], [0x20, 0x11, 0x00, 0x28, 0x01, 0x00, 0x01, 0x00, 0x08]);
        let mut reply = frame(&[0x20]);
        reply[8] = 0x08;
        reply[17] = 55;
        assert_eq!(run(&king, &reply), Some(Part::level(55)));
        reply[8] = 0x07;
        assert_eq!(run(&king, &reply), None);
        let level = pulsar_fusion2(0x81, |v| if v == 0xff { Some(OFFLINE) } else { (1..=100).contains(&v).then(|| Part::level(v)) });
        let charge = pulsar_fusion2(0x83, |v| Some(Part::charging(v == 1)));
        assert_eq!((level.via, level.report_id, level.length, level.wait_ms, level.tries), (Via::Feature, 0x00, 65, Some(20), Some(50)));
        assert_eq!(request(&level).len(), 65);
        assert_eq!(request(&level)[1..5], [0x00, 0x08, 0x81, 0x01]);
        assert_eq!(request(&level)[63..], [0x8a, 0x00]);
        assert_eq!(request(&charge)[63..], [0x8c, 0x00]);
        let mut ready = vec![0u8; 65];
        ready[1] = 0x01;
        ready[2] = 0x08;
        ready[3] = 0x81;
        ready[7] = 88;
        assert_eq!(run(&level, &ready), Some(Part::level(88)));
        ready[7] = 0xff;
        assert_eq!(run(&level, &ready), Some(OFFLINE));
        let mut busy = ready.clone();
        busy[1] = 0x02;
        assert_eq!(run(&level, &busy), None);
        let mut no_mouse = ready.clone();
        no_mouse[1] = 0x05; // status 05, the request echoed: no mouse on the dongle
        assert_eq!(run(&level, &no_mouse), Some(OFFLINE));
        assert_eq!(run(&charge, &ready), None, "the other register");
    }

    #[test]
    fn curves_and_constants_are_the_js_ones() {
        assert_eq!(curve(&[4000.0, 3500.0], &[100.0, 0.0]), [(4000.0, 100.0), (3500.0, 0.0)]);
        assert_eq!(from_voltage(4150.0, &LI_ION), 100);
        assert_eq!(from_voltage(3900.0, &LI_ION), 70);
        assert_eq!(from_voltage(3750.0, &G633_CURVE), 40);
        assert_eq!(from_voltage(3700.0, &CLOUD_FLIGHT_CURVE), 25);
        assert_eq!(from_voltage(4175.0, &G535_CURVE), 100);
        assert_eq!(from_voltage(3740.0, &GPRO_CURVE), 20);
        assert_eq!(STATUS_REQUEST, [0x00, 0xb0]);
        assert_eq!((NOVA_CHANNEL.usage_page, NOVA_CHANNEL.usage, NOVA_CHANNEL.interface), (Some(0xffc0), UsageRule::Is(1), Some(3)));
        let g533 = Rule { interface: Some(3), ..LOGITECH_CHANNEL };
        assert_eq!((g533.usage_page, g533.usage, g533.interface), (Some(0xff43), UsageRule::Is(0x0202), Some(3)));
        assert_eq!((LOGITECH_CENTURION.usage_page, LOGITECH_CENTURION.interface), (Some(0xffa0), Some(3)));
        assert_eq!((STEELSERIES, LOGITECH, HP, KINGSTON), (0x1038, 0x046d, 0x03f0, 0x0951));
    }
}
