//! The JavaScript built-ins the support code leans on, with their exact behaviour where it shows in
//! a report, a link or a saved value: `encodeURIComponent`, `decodeURIComponent`, `Number(x)`,
//! `String(x)`, number formatting, `Date.parse` (ISO forms), `String.prototype.trim`, UTF-16
//! lengths and `===`.

use std::cmp::Ordering;
use std::fmt::Write as _;

use serde_json::Value;

/// JS whitespace (WhiteSpace and LineTerminator) as the body of a regex character class: what JS
/// `\s` matches. The regex crate's `\s` (Unicode White_Space) differs at U+0085 and U+FEFF.
pub const WS_CLASS: &str = r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

/// A character JS `\s` and `trim()` count as whitespace.
pub fn is_ws(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

/// JS `s.trim()`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_ws)
}

/// JS `encodeURIComponent(s)`: everything but `A-Z a-z 0-9 - _ . ! ~ * ' ( )` as UTF-8 `%XX`
/// (upper-case hex). The result is ASCII, so its length is the JS `.length` of the link.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// The length `encode_uri_component(s)` would have, without building it.
pub fn encoded_len(s: &str) -> usize {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { 1 } else { 3 }).sum()
}

/// JS `decodeURIComponent(s)`. `Err` where JS throws URIError: a `%` not followed by two hex
/// digits, or escapes that don't make whole UTF-8 characters.
pub fn decode_uri_component(s: &str) -> Result<String, String> {
    const MALFORMED: &str = "URI malformed";
    let mut bytes = Vec::with_capacity(s.len());
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            let hex = raw.get(i + 1..i + 3).ok_or(MALFORMED)?;
            let text = std::str::from_utf8(hex).map_err(|_| MALFORMED)?;
            let b = u8::from_str_radix(text, 16).map_err(|_| MALFORMED)?;
            if !text.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(MALFORMED.into());
            }
            bytes.push(b);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    // A raw character never starts with a continuation byte, so a sequence an escape starts can
    // only be finished by escapes: whole-string UTF-8 validity is exactly the JS rule.
    String::from_utf8(bytes).map_err(|_| MALFORMED.into())
}

/// JS `Number(s)` for a string (StringToNumber): surrounding whitespace ignored, `""` is 0,
/// `0x`/`0o`/`0b` prefixes, `Infinity`, decimals with an exponent; anything else is NaN.
pub fn number(s: &str) -> f64 {
    let t = trim(s);
    if t.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = t.strip_prefix(prefix) {
            if digits.is_empty() {
                return f64::NAN;
            }
            let mut v = 0.0f64;
            for c in digits.chars() {
                match c.to_digit(radix) {
                    Some(d) => v = v * radix as f64 + d as f64,
                    None => return f64::NAN,
                }
            }
            return v;
        }
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if !is_decimal_literal(t) {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// `[+-]? (digits [. digits?] | . digits) ([eE] [+-]? digits)?`
fn is_decimal_literal(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - int_start;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        digits += i - frac_start;
    }
    if digits == 0 {
        return false;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            return false;
        }
    }
    i == b.len()
}

/// JS `Number.isInteger(n)`.
pub fn is_integer(n: f64) -> bool {
    n.is_finite() && n.trunc() == n
}

/// JS `String(n)` for a number. Integers and plain decimals come out as in JS; JS switches to
/// exponent form below 1e-6 and from 1e21, which no value here reaches.
pub fn num_str(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if n == 0.0 {
        "0".into() // also -0
    } else if is_integer(n) && n.abs() < 1e21 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    }
}

/// JS `n.toString(16)`. Integers exactly; a fraction digit by digit until it runs out (JS stops
/// at the shortest form that reads back the same, so a long fraction can differ in its last
/// digits; the values here are whole numbers).
pub fn radix16(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let sign = if n < 0.0 { "-" } else { "" };
    let a = n.abs();
    let int = a.trunc();
    let mut out = format!("{sign}{}", int_hex(int));
    let mut frac = a - int;
    if frac > 0.0 {
        out.push('.');
        for _ in 0..52 {
            frac *= 16.0;
            let d = frac.trunc();
            out.push(char::from_digit(d as u32, 16).unwrap_or('0'));
            frac -= d;
            if frac == 0.0 {
                break;
            }
        }
    }
    out
}

fn int_hex(int: f64) -> String {
    if int < 2f64.powi(64) {
        return format!("{:x}", int as u64);
    }
    // Beyond u64: digit by digit (exact, as every f64 this big is a whole number).
    let mut digits = Vec::new();
    let mut v = int;
    while v >= 1.0 {
        let d = v % 16.0;
        digits.push(char::from_digit(d as u32, 16).unwrap_or('0'));
        v = ((v - d) / 16.0).trunc();
    }
    digits.iter().rev().collect()
}

/// JS `s.padStart(len, fill)` for ASCII text.
pub fn pad_start(s: &str, len: usize, fill: char) -> String {
    let have = s.encode_utf16().count();
    if have >= len {
        return s.to_string();
    }
    let mut out: String = std::iter::repeat_n(fill, len - have).collect();
    out.push_str(s);
    out
}

/// JS `s.slice(0, n)`: the first `n` UTF-16 units, cut back to a whole character (JS can leave
/// half a surrogate pair there, which `encodeURIComponent` would then throw on).
pub fn slice_utf16(s: &str, n: usize) -> &str {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        let w = c.len_utf16();
        if units + w > n {
            return &s[..i];
        }
        units += w;
    }
    s
}

/// JS `Array.prototype.sort()` order for strings: by UTF-16 code units.
pub fn cmp_utf16(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// JS truthiness of a JSON value (`None` is `undefined`).
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// JS `String(v)` of a JSON value (`None` is `undefined`).
pub fn string_of(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => num_str(n.as_f64().unwrap_or(f64::NAN)),
        Some(Value::String(s)) => s.clone(),
        // Array.prototype.toString: the items joined by ",", null and undefined as "".
        Some(Value::Array(items)) => items
            .iter()
            .map(|x| if x.is_null() { String::new() } else { string_of(Some(x)) })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

/// JS `Number(v)` of a JSON value (`None` is `undefined`).
pub fn number_of(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => *b as u8 as f64,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => number(s),
        Some(Value::Array(_)) => number(&string_of(v)),
        Some(Value::Object(_)) => f64::NAN,
    }
}

/// JS `a === b` for JSON values (`None` is `undefined`). Two arrays or objects are never the same
/// object here, as each comes from its own parse.
pub fn strict_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(Value::Null), Some(Value::Null)) => true,
        (Some(Value::Bool(x)), Some(Value::Bool(y))) => x == y,
        (Some(Value::Number(x)), Some(Value::Number(y))) => x.as_f64() == y.as_f64(),
        (Some(Value::String(x)), Some(Value::String(y))) => x == y,
        _ => false,
    }
}

/// diagnostics.js `count(n, word)`: "1 device", "2 devices".
pub fn count(n: f64, word: &str) -> String {
    format!("{} {word}{}", num_str(n), if n == 1.0 { "" } else { "s" })
}

/// JS `Date.parse(s)` (V8) for the ISO 8601 forms the logs are written in, e.g.
/// "2026-11-02T11:00:00.000Z" (main.js logLine and the Rust app's applog both write
/// `new Date().toISOString()`). `None` where JS gives NaN. Covered: `YYYY`, `YYYY-MM`,
/// `YYYY-MM-DD` (UTC), optionally `T` (or `t` or a space) `HH:mm`, `:ss`, `.fraction`, then `Z`
/// or an offset `+HH:mm` / `+HHmm`; years as 4 digits or a sign and 6. Like V8, any day 1-31 is
/// taken and runs over into the next month ("2026-02-30" is 2 March). A date-time without an
/// offset is local time in JS; it is taken as UTC here, which neither app ever writes. JS's
/// other, legacy formats aren't parsed.
pub fn parse_date(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    let digits = |i: &mut usize, n: usize| -> Option<i64> {
        let part = b.get(*i..*i + n)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        *i += n;
        std::str::from_utf8(part).ok()?.parse().ok()
    };
    let year = match b.first()? {
        b'+' | b'-' => {
            let neg = b[0] == b'-';
            i += 1;
            let y = digits(&mut i, 6)?;
            if neg && y == 0 {
                return None; // -000000 is not allowed
            }
            if neg {
                -y
            } else {
                y
            }
        }
        _ => digits(&mut i, 4)?,
    };
    let (mut month, mut day) = (1, 1);
    if b.get(i) == Some(&b'-') {
        i += 1;
        month = digits(&mut i, 2)?;
        if b.get(i) == Some(&b'-') {
            i += 1;
            day = digits(&mut i, 2)?;
        }
    }
    let (mut hour, mut minute, mut second, mut ms) = (0, 0, 0, 0);
    let mut offset_min = 0i64;
    if matches!(b.get(i), Some(b'T' | b't' | b' ')) {
        i += 1;
        hour = digits(&mut i, 2)?;
        if b.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        minute = digits(&mut i, 2)?;
        if b.get(i) == Some(&b':') {
            i += 1;
            second = digits(&mut i, 2)?;
            if b.get(i) == Some(&b'.') {
                i += 1;
                let start = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                if i == start {
                    return None;
                }
                let frac = &s[start..i];
                let first3: String = frac.chars().chain("00".chars()).take(3).collect();
                ms = first3.parse().ok()?;
            }
        }
        match b.get(i) {
            Some(b'Z') => i += 1,
            Some(&sign @ (b'+' | b'-')) => {
                i += 1;
                let oh = digits(&mut i, 2)?;
                if b.get(i) == Some(&b':') {
                    i += 1;
                }
                let om = digits(&mut i, 2)?;
                if oh > 23 || om > 59 {
                    return None;
                }
                offset_min = (oh * 60 + om) * if sign == b'+' { 1 } else { -1 };
            }
            _ => {}
        }
    }
    if i != b.len() {
        return None;
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || minute > 59 || second > 59 {
        return None;
    }
    if hour > 24 || (hour == 24 && (minute, second, ms) != (0, 0, 0)) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let t = ((days * 24 + hour) * 60 + minute - offset_min) * 60_000 + second * 1000 + ms;
    // Beyond what a JS Date holds.
    (t.abs() <= 8_640_000_000_000_000).then_some(t as f64)
}

/// Days from 1970-01-01 to the given civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn encode_uri_component_matches_js() {
        assert_eq!(encode_uri_component("a b&c=d/é\n'()*!~._-"), "a%20b%26c%3Dd%2F%C3%A9%0A'()*!~._-");
        assert_eq!(encode_uri_component("😀"), "%F0%9F%98%80");
        assert_eq!(encoded_len("a b\né"), "a%20b%0A%C3%A9".len());
    }

    #[test]
    fn decode_uri_component_matches_js() {
        assert_eq!(decode_uri_component("2.0.7").unwrap(), "2.0.7");
        assert_eq!(decode_uri_component("a%20b%C3%A9+").unwrap(), "a bé+");
        assert!(decode_uri_component("%E0%A4%A").is_err());
        assert!(decode_uri_component("%zz").is_err());
        assert!(decode_uri_component("%C3").is_err());
        assert!(decode_uri_component("%C3a").is_err());
    }

    #[test]
    fn number_matches_js() {
        assert_eq!(number("13652"), 13652.0);
        assert_eq!(number(" 12 "), 12.0);
        assert_eq!(number(""), 0.0);
        assert_eq!(number("0x10"), 16.0);
        assert_eq!(number("1e3"), 1000.0);
        assert_eq!(number("1.5"), 1.5);
        assert_eq!(number("-2"), -2.0);
        assert_eq!(number("Infinity"), f64::INFINITY);
        for nan in ["bt", "1-beta", "inf", "nan", "infinity", "1e", "0x", ".", "+", "1 2", "0x1g"] {
            assert!(number(nan).is_nan(), "{nan}");
        }
    }

    #[test]
    fn numbers_print_as_in_js() {
        assert_eq!(num_str(100.0), "100");
        assert_eq!(num_str(-0.0), "0");
        assert_eq!(num_str(1.5), "1.5");
        assert_eq!(num_str(0.1), "0.1");
        assert_eq!(num_str(1796148058975.0), "1796148058975");
        assert_eq!(radix16(62858.0), "f58a");
        assert_eq!(radix16(-5.0), "-5");
        assert_eq!(radix16(1.5), "1.8");
        assert_eq!(pad_start(&radix16(-5.0), 4, '0'), "00-5");
        assert_eq!(pad_start("f58a1", 4, '0'), "f58a1");
    }

    #[test]
    fn slices_and_sorts_by_utf16_units() {
        assert_eq!(slice_utf16("abc", 2), "ab");
        assert_eq!(slice_utf16("a😀b", 2), "a"); // the pair doesn't fit whole
        assert_eq!(slice_utf16("a😀b", 3), "a😀");
        assert_eq!(slice_utf16("ab", 10), "ab");
        // U+FF5E sorts after U+1F600 in UTF-8 order but before it in UTF-16 order.
        assert_eq!(cmp_utf16("\u{FF5E}", "😀"), Ordering::Greater);
        assert_eq!("\u{FF5E}".cmp("😀"), Ordering::Less);
    }

    #[test]
    fn values_convert_as_in_js() {
        assert!(!truthy(None));
        assert!(!truthy(Some(&json!(0))));
        assert!(!truthy(Some(&json!(""))));
        assert!(truthy(Some(&json!("0"))));
        assert!(truthy(Some(&json!([]))));
        assert_eq!(string_of(Some(&json!(62))), "62");
        assert_eq!(string_of(Some(&json!([1, null, "a"]))), "1,,a");
        assert_eq!(string_of(None), "undefined");
        assert_eq!(number_of(Some(&json!("12"))), 12.0);
        assert_eq!(number_of(Some(&json!(null))), 0.0);
        assert!(number_of(None).is_nan());
        assert!(strict_eq(Some(&json!(1)), Some(&json!(1.0))));
        assert!(!strict_eq(None, Some(&json!(null))));
        assert!(strict_eq(None, None));
        assert_eq!(count(1.0, "device"), "1 device");
        assert_eq!(count(0.0, "device"), "0 devices");
    }

    #[test]
    fn iso_dates_parse_as_in_js() {
        assert_eq!(parse_date("2026-11-02T11:00:00.000Z"), Some(1_793_617_200_000.0));
        assert_eq!(parse_date("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(parse_date("1970-01-01"), Some(0.0));
        assert_eq!(parse_date("1970-01-01T01:00:00.5+01:00"), Some(500.0));
        assert_eq!(parse_date("2000-02-29T00:00:00.000Z"), Some(951_782_400_000.0));
        assert_eq!(parse_date("2026-12-01T22:32:19.380Z"), Some(1_796_164_339_380.0));
        // V8's leniencies (values from node):
        assert_eq!(parse_date("2026-02-30"), Some(1_772_409_600_000.0));
        assert_eq!(parse_date("2026-04-31"), Some(1_777_593_600_000.0));
        assert_eq!(parse_date("2026-11-02T24:00:00Z"), Some(1_793_664_000_000.0));
        assert_eq!(parse_date("2026-11-02T11:00:00.1234Z"), Some(1_793_617_200_123.0));
        assert_eq!(parse_date("+002026-11-02T11:00:00Z"), Some(1_793_617_200_000.0));
        assert_eq!(parse_date("2026-11-02T11:00:00+0100"), Some(1_793_613_600_000.0));
        assert_eq!(parse_date("2026-11-02t11:00:00Z"), Some(1_793_617_200_000.0));
        assert_eq!(parse_date("2026-11-02 11:00:00Z"), Some(1_793_617_200_000.0));
        assert_eq!(parse_date("2026"), Some(1_767_225_600_000.0));
        for bad in [
            "",
            "garbage",
            "2026-13-01",
            "2026-00-10",
            "2026-02-32",
            "2026-11-02T25:00:00Z",
            "2026-11-02T24:00:01Z",
            "2026-11-02T23:60:00Z",
            "2026-11-02T23:59:60Z",
            "2026-11-02T11:00:00.000Zx",
            "2026-11-02T11",
            "-000000-01-01T00:00:00Z",
        ] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
    }
}
