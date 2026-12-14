// SPDX-License-Identifier: GPL-3.0-only
//! Automatic lens switching for close-ups (CloseUp.kt), from what the camera reports and nothing
//! else: each lens's closest focus, whether that's in real units, and its focal length; and the
//! viewfinder's lens position and autofocus state over time.

#[derive(Clone, Debug, PartialEq)]
pub struct FocusLens {
    pub key: String,
    /// Closest focus in the lens's own units; 0 = fixed focus.
    pub min_focus: f32,
    /// Real dioptres, so lenses can be compared.
    pub calibrated: bool,
    /// 35 mm equivalent focal length; 0 when not reported.
    pub equiv_mm: i32,
}

/// Focus at or beyond this share of a lens's closest focus counts as "at its near end".
pub const NEAR: f32 = 0.9;

/// The lens to switch to when [current] can't focus close enough.
pub fn closer_lens<'a>(current: &FocusLens, others: &'a [FocusLens]) -> Option<&'a FocusLens> {
    let af: Vec<&FocusLens> = others.iter().filter(|l| l.key != current.key && l.min_focus > 0.0).collect();
    if current.calibrated && current.min_focus > 0.0 {
        if let Some(l) = af.iter().filter(|l| l.calibrated && l.min_focus > current.min_focus * 1.25).max_by(|a, b| a.min_focus.total_cmp(&b.min_focus)) {
            return Some(l);
        }
    }
    if current.equiv_mm <= 0 {
        return None;
    }
    af.into_iter().filter(|l| !(current.calibrated && l.calibrated) && l.equiv_mm > 0 && (l.equiv_mm as f32) < current.equiv_mm as f32 * 0.85).min_by_key(|l| l.equiv_mm)
}

/// On the close-up lens: the focus below which the subject is far enough to go back.
pub fn back_below(from: &FocusLens, macro_lens: Option<&FocusLens>, bounces: u32) -> f32 {
    let base = match macro_lens {
        None => from.min_focus * 0.4,
        Some(m) if m.min_focus <= 0.0 => from.min_focus * 0.4,
        Some(m) if from.calibrated && m.calibrated => from.min_focus * 0.8,
        Some(m) => m.min_focus * 0.4,
    };
    base * 0.5f32.powi(bounces.min(3) as i32)
}

/// Decides when to switch, from the viewfinder's focus over time (CloseUpTracker).
#[derive(Default)]
pub struct Tracker {
    since: Option<i64>,
    blind: bool,
    scan_base: u32,
}

impl Tracker {
    pub fn reset(&mut self) {
        self.since = None;
    }

    /// Too close for the lens in use: at its near end and not sharp for a second (three without
    /// a distance, after failed scans).
    pub fn too_close(&mut self, now_ms: i64, focus: f32, sharp: bool, unfocused: bool, failed_scans: u32, min_focus: f32) -> bool {
        let measured = focus >= 0.0;
        let cond = min_focus > 0.0 && !sharp && (!measured || focus >= min_focus * NEAR);
        if !cond {
            self.reset();
            return false;
        }
        if self.since.is_none() || self.blind == measured {
            self.since = Some(now_ms);
            self.blind = !measured;
            self.scan_base = failed_scans;
        }
        let held = now_ms - self.since.unwrap_or(now_ms);
        if !self.blind { held >= 1000 } else { held >= 3000 && (unfocused || failed_scans.saturating_sub(self.scan_base) >= 2) }
    }

    pub fn far_enough(&mut self, now_ms: i64, focus: f32, sharp: bool, below: f32) -> bool {
        self.held(now_ms, sharp && focus >= 0.0 && focus < below, 1500)
    }

    pub fn moved_away(&mut self, now_ms: i64, focus: f32, sharp: bool, min_focus: f32) -> bool {
        self.held(now_ms, sharp && (focus < 0.0 || min_focus <= 0.0 || focus < min_focus * 0.8), 1500)
    }

    fn held(&mut self, now_ms: i64, condition: bool, ms: i64) -> bool {
        if !condition {
            self.since = None;
            return false;
        }
        let s = *self.since.get_or_insert(now_ms);
        now_ms - s >= ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn l(key: &str, f: f32, cal: bool, mm: i32) -> FocusLens {
        FocusLens { key: key.into(), min_focus: f, calibrated: cal, equiv_mm: mm }
    }
    #[test]
    fn picks() {
        let main = l("0", 10.0, true, 24);
        let others = [l("1", 20.0, true, 13), l("2", 0.0, false, 13)];
        assert_eq!(closer_lens(&main, &others).map(|x| x.key.as_str()), Some("1"));
        // No real units and no focal lengths: nothing to compare.
        let a = l("a", 100.0, false, 0);
        assert_eq!(closer_lens(&a, &[l("b", 100.0, false, 0)]), None);
    }
    #[test]
    fn tracker() {
        let mut t = Tracker::default();
        assert!(!t.too_close(0, 95.0, false, false, 0, 100.0));
        assert!(t.too_close(1000, 95.0, false, false, 0, 100.0));
        assert!(!t.too_close(1100, 10.0, true, false, 0, 100.0));
    }
}
