//! Shared request/response step for vendor protocols and small helpers (port of
//! src/main/hid/drivers/exchange.js): send one report, then wait for the frame the caller
//! accepts. Devices interleave unrelated reports, so anything else is skipped.

use std::ffi::CStr;
use std::time::{Duration, Instant};

use crate::{Channel, Hid, Res};

pub const READ_SLICE_MS: i32 = 100;
pub const TIMEOUT: &str = "timeout waiting for battery response";

/// exchange.js `exchange(channel, request, accept, timeoutMs = 1500)`: drain stale reports,
/// write `request` as an output report, then read in 100 ms slices until `accept` returns
/// `Some` or `timeout_ms` passes ("timeout waiting for battery response").
pub fn exchange<T>(
    hid: &mut Hid,
    channel: &Channel,
    request: &[u8],
    mut accept: impl FnMut(&[u8]) -> Option<T>,
    timeout_ms: u64,
) -> Res<T> {
    let path = channel.path.as_c_str();
    hid.acquire(path)?;
    hid.read_queued(path)?; // a late reply to an old request is stale
    hid.write(path, request)?;
    listen(hid, path, &mut accept, timeout_ms)
}

/// Read input reports on `path` in 100 ms slices until `accept` returns `Some` or `timeout_ms`
/// passes. Empty reads (timeouts) are skipped.
pub fn listen<T>(hid: &mut Hid, path: &CStr, accept: &mut impl FnMut(&[u8]) -> Option<T>, timeout_ms: u64) -> Res<T> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        let frame = hid.read(path, READ_SLICE_MS)?;
        if frame.is_empty() {
            continue;
        }
        if let Some(result) = accept(&frame) {
            return Ok(result);
        }
    }
    Err(TIMEOUT.to_string())
}

/// exchange.js `pad(bytes, length)`: zero-fill up to `length` (never truncates).
pub fn pad(bytes: &[u8], length: usize) -> Vec<u8> {
    let mut v = bytes.to_vec();
    if v.len() < length {
        v.resize(length, 0);
    }
    v
}

/// exchange.js `scale(value, min, max)`: a raw value onto 0-100, clamped and rounded like
/// JS `Math.round` (halves round up).
pub fn scale(value: f64, min: f64, max: f64) -> u8 {
    js_round(((value - min) * 100.0 / (max - min)).clamp(0.0, 100.0)) as u8
}

/// exchange.js `fromVoltage(mv, points)`: level from a Li-ion cell voltage, interpolated between
/// `(millivolts, percent)` points given from the highest voltage down.
pub fn from_voltage(mv: f64, points: &[(f64, f64)]) -> u8 {
    if mv >= points[0].0 {
        return points[0].1 as u8;
    }
    for i in 1..points.len() {
        let (v, p) = points[i];
        if mv >= v {
            let (hi_v, hi_p) = points[i - 1];
            return js_round(p + ((mv - v) * (hi_p - p)) / (hi_v - v)) as u8;
        }
    }
    0
}

/// JS `Math.round`: halves go up (towards +infinity), unlike Rust's `round` (away from zero).
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// JS `Math.min(100, Math.max(0, v))` for a byte-sized level.
pub fn clamp_percent(v: i64) -> u8 {
    v.clamp(0, 100) as u8
}

pub fn sleep_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_match_the_js() {
        assert_eq!(pad(&[1, 2], 4), vec![1, 2, 0, 0]);
        assert_eq!(pad(&[1, 2, 3], 2), vec![1, 2, 3]);
        assert_eq!(scale(2.0, 0.0, 4.0), 50);
        assert_eq!(scale(9.0, 0.0, 4.0), 100);
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(-2.5), -2.0);
        let curve = [(4190.0, 100.0), (4060.0, 90.0), (3500.0, 0.0)];
        assert_eq!(from_voltage(4200.0, &curve), 100);
        assert_eq!(from_voltage(4125.0, &curve), 95);
        assert_eq!(from_voltage(3400.0, &curve), 0);
    }
}
