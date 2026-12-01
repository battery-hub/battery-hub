//! battery-hub.log next to the settings (main.js logLine): everything the app logs and any crash
//! leaves a trail. Past 1 MB, the newest 256 KB are kept.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static FILE: OnceLock<PathBuf> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

pub fn init(path: PathBuf) {
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 1024 * 1024 {
            if let Ok(text) = fs::read_to_string(&path) {
                let cut = text.len().saturating_sub(256 * 1024);
                let start = text[cut..].find('\n').map(|i| cut + i + 1).unwrap_or(cut);
                let _ = fs::write(&path, &text[start..]);
            }
        }
    }
    let _ = FILE.set(path);
}

pub fn line(tag: &str, msg: &str) {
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
