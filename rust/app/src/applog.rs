//! battery-hub.log next to the settings (main.js logLine): everything the app logs and any crash
//! leaves a trail. Past 1 MB, the newest 256 KB are kept.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

static FILE: OnceLock<PathBuf> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

pub fn init(path: PathBuf) {
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 1024 * 1024 {
            if let Ok(bytes) = fs::read(&path) {
                let _ = fs::write(&path, newest(&bytes, 256 * 1024));
            }
        }
    }
    let _ = FILE.set(path);
}

/// The last `keep` bytes, from the start of a line. On bytes: a name in the log can put a character
/// of several bytes right at the cut.
fn newest(log: &[u8], keep: usize) -> &[u8] {
    let tail = &log[log.len().saturating_sub(keep)..];
    match tail.iter().position(|b| *b == b'\n') {
        Some(i) if tail.len() < log.len() => &tail[i + 1..],
        _ => tail,
    }
}

/// A problem that comes back at every poll is written once in ten minutes, so it can't fill the file.
const SAME_ERROR: Duration = Duration::from_secs(600);

fn is_repeat(seen: &mut HashMap<String, Instant>, msg: &str, now: Instant) -> bool {
    if seen.get(msg).is_some_and(|at| now.saturating_duration_since(*at) < SAME_ERROR) {
        return true;
    }
    if seen.len() > 200 {
        seen.clear();
    }
    seen.insert(msg.to_string(), now);
    false
}

pub fn line(tag: &str, msg: &str) {
    static SEEN: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Default::default);
    if tag == "ERROR" && SEEN.try_lock().is_ok_and(|mut seen| is_repeat(&mut seen, msg, Instant::now())) {
        return;
    }
    let now = time_iso();
    let text = format!("[{now}] {tag} {msg}\n");
    if tag == "ERROR" || tag == "FATAL" {
        eprint!("{text}");
    }
    let _guard = LOCK.lock();
    if let Some(path) = FILE.get() {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = f.write_all(text.as_bytes());
        }
    }
}

pub fn info(msg: &str) {
    line("INFO", msg);
}

pub fn error(msg: &str) {
    line("ERROR", msg);
}

/// An ISO-8601 UTC timestamp like JS `new Date().toISOString()`.
fn time_iso() -> String {
    let ms = hub_core::notifier::now_ms();
    let secs = ms.div_euclid(1000);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3600, rem % 3600 / 60, rem % 60, ms.rem_euclid(1000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_error_is_written_once_in_ten_minutes() {
        let (mut seen, now) = (HashMap::new(), Instant::now());
        assert!(!is_repeat(&mut seen, "a", now));
        assert!(is_repeat(&mut seen, "a", now + Duration::from_secs(599)));
        assert!(!is_repeat(&mut seen, "b", now));
        assert!(!is_repeat(&mut seen, "a", now + Duration::from_secs(601)));
    }

    #[test]
    fn a_long_log_is_cut_between_lines_in_any_language() {
        let line = "[2026-12-21] INFO מיקרופון 鼠标 déjà\n";
        let log = line.repeat(50);
        // every place the cut can fall, inside characters too
        for keep in 1..line.len() * 3 {
            let kept = std::str::from_utf8(newest(log.as_bytes(), keep)).unwrap_or_else(|e| panic!("{keep}: {e}"));
            assert_eq!(kept, line.repeat((keep - 1) / line.len()), "{keep}");
        }
        assert_eq!(newest(log.as_bytes(), log.len()), log.as_bytes());
        assert_eq!(newest(b"no line end", 100), b"no line end");
        assert_eq!(newest(b"", 100), b"");
    }
}
