//! Rolling per-device battery history (port of src/main/history.js).

use crate::card::HistPoint;

pub const HISTORY_MAX_POINTS: usize = 600;
pub const HISTORY_MAX_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Keep a heartbeat point every 20 min.
pub const HISTORY_MIN_GAP_MS: i64 = 20 * 60 * 1000;

/// history.js `pushHistory`: append a sample, only when the level changed or ~20 min passed,
/// and prune points older than 7 days or beyond 600. A level that flips between 50 and 51 on every
/// read would fill the week's points within hours, so a one point change waits for the 20 minutes;
/// two points, or a new level with a change of charging, doesn't. `away`: the device was off or gone
/// since the last point.
pub fn push_history(existing: &[HistPoint], capacity: u8, charging: bool, now: i64, away: bool) -> Vec<HistPoint> {
    let mut hist = existing.to_vec();
    let (c, ch) = (capacity as i64, charging as u8);
    let add = match hist.last() {
        None => true,
        Some(last) => (last.c - c).abs() > 1 || last.c != c && last.ch != ch || now - last.t >= HISTORY_MIN_GAP_MS,
    };
    if add {
        let off = (away && !hist.is_empty()) as u8;
        hist.push(HistPoint { t: now, c, ch, off });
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
        let h = push_history(&[], 50, false, 1000, true);
        assert_eq!((h.len(), h[0].off), (1, 0), "nothing before the first point");
        let h = push_history(&h, 50, false, 2000, false); // flat, too soon
        assert_eq!(h.len(), 1);
        let h = push_history(&h, 49, true, 3000, false);
        assert_eq!(h.last().unwrap().ch, 1);
        let h = push_history(&h, 49, true, 3000 + HISTORY_MIN_GAP_MS, false);
        assert_eq!(h.len(), 3);
        let h = push_history(&h, 48, false, 1000 + HISTORY_MAX_AGE_MS + 1, false);
        assert_eq!(h.first().unwrap().t, 3000);
        let many: Vec<HistPoint> = (0..700).map(|i| HistPoint { t: i, c: i % 2, ch: 0, off: 0 }).collect();
        assert_eq!(push_history(&many, 7, false, 701, false).len(), HISTORY_MAX_POINTS);
    }

    #[test]
    fn a_level_flickering_by_one_point_still_leaves_room_for_a_week() {
        let mut h = Vec::new();
        for i in 0..=HISTORY_MAX_AGE_MS / 10_000 {
            h = push_history(&h, 50 + (i % 2) as u8, false, i * 10_000, false);
        }
        assert!(h[0].t <= 30 * 60_000, "the first day is still there");
        assert!(h.len() <= HISTORY_MAX_POINTS);
        let one = |c, ch, after| push_history(&[HistPoint { t: 0, c: 80, ch: 0, off: 0 }], c, ch, after, false).len();
        assert_eq!([one(79, false, 1000), one(78, false, 1000), one(79, true, 1000), one(80, true, 1000), one(79, false, HISTORY_MIN_GAP_MS)], [1, 2, 2, 1, 2]);
    }

    #[test]
    fn a_point_after_the_device_was_off_says_so() {
        let h = push_history(&[HistPoint { t: 0, c: 80, ch: 0, off: 0 }], 70, false, 1000, true);
        assert_eq!(serde_json::to_string(&h).unwrap(), r#"[{"t":0,"c":80,"ch":0},{"t":1000,"c":70,"ch":0,"off":1}]"#);
        let back: Vec<HistPoint> = serde_json::from_str(r#"[{"t":1,"c":2},{"t":3,"c":4,"ch":1,"off":1}]"#).unwrap();
        assert_eq!(back.iter().map(|p| p.off).collect::<Vec<_>>(), [0, 1]);
    }
}
