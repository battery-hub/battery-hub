//! Rolling per-device battery history (port of src/main/history.js).

use crate::card::HistPoint;

pub const HISTORY_MAX_POINTS: usize = 300;
pub const HISTORY_MAX_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Keep a heartbeat point every 20 min.
pub const HISTORY_MIN_GAP_MS: i64 = 20 * 60 * 1000;

/// history.js `pushHistory`: append a sample, only when the level changed or ~20 min passed,
/// and prune points older than 7 days or beyond 300.
pub fn push_history(existing: &[HistPoint], capacity: u8, charging: bool, now: i64) -> Vec<HistPoint> {
    let mut hist = existing.to_vec();
    let c = capacity as i64;
    let add = match hist.last() {
        None => true,
        Some(last) => last.c != c || now - last.t >= HISTORY_MIN_GAP_MS,
    };
    if add {
        hist.push(HistPoint { t: now, c, ch: charging as u8 });
    }
    let cutoff = now - HISTORY_MAX_AGE_MS;
    let mut pruned: Vec<HistPoint> = hist.into_iter().filter(|p| p.t >= cutoff).collect();
    if pruned.len() > HISTORY_MAX_POINTS {
        pruned.drain(..pruned.len() - HISTORY_MAX_POINTS);
    }
    pruned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_changes_and_heartbeats_and_prunes() {
        let h = push_history(&[], 50, false, 1000);
        assert_eq!(h.len(), 1);
        let h = push_history(&h, 50, false, 2000); // flat, too soon
        assert_eq!(h.len(), 1);
        let h = push_history(&h, 49, true, 3000);
        assert_eq!(h.last().unwrap().ch, 1);
        let h = push_history(&h, 49, true, 3000 + HISTORY_MIN_GAP_MS);
        assert_eq!(h.len(), 3);
        let h = push_history(&h, 48, false, 1000 + HISTORY_MAX_AGE_MS + 1);
        assert_eq!(h.first().unwrap().t, 3000);
        let many: Vec<HistPoint> = (0..400).map(|i| HistPoint { t: i, c: i % 2, ch: 0 }).collect();
        assert_eq!(push_history(&many, 7, false, 401).len(), HISTORY_MAX_POINTS);
    }
}
