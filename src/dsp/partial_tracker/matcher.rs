//! Greedy peak-to-track matcher with a frequency-sorted candidate window.
//!
//! Semantics (identical to the stage-1 O(peaks × tracks) loop): peaks are visited in the
//! given order (loudest first). Each peak claims the eligible, not-yet-claimed track that
//! minimises `d = |f_peak − pred|` subject to `d ≤ gate_rel · pred` (or, with per-track extra
//! gates, `d ≤ max(gate_rel · pred, extra)`); ties on `d` go to the
//! lowest track index.
//!
//! Instead of scanning every track per peak, eligible tracks are sorted by prediction once
//! per hop. The gate admits only `pred ∈ [f/(1+g), f/(1−g)]`, so each peak binary-searches
//! the lower bound and scans upward to the upper bound. The bounds are widened by a relative
//! `WINDOW_SLACK` and every candidate is still checked with the exact original test, so no
//! float-edge candidate is lost and none is wrongly admitted.
//!
//! All scratch is preallocated in `new`; `assign` never allocates.

use super::types::MAX_TRACKS;

/// "No peak" marker in the assignment output.
pub const NO_PEAK: u32 = u32::MAX;

/// Relative widening of the gate window (covers f32 rounding in the bound and gate tests).
const WINDOW_SLACK: f32 = 1.0e-6;

/// Reusable scratch for the windowed greedy matcher.
pub struct GreedyMatcher {
    /// Eligible tracks as `(pred, track index)`, sorted by `(pred, index)`.
    cand: Vec<(f32, u32)>,
}

impl Default for GreedyMatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl GreedyMatcher {
    /// Allocates scratch for `MAX_TRACKS` tracks; call off the audio thread.
    pub fn new() -> Self {
        Self { cand: Vec::with_capacity(MAX_TRACKS) }
    }

    /// Greedy assignment.
    ///
    /// - `peak_freqs`: peak frequencies (Hz) in matching order (loudest first).
    /// - `preds`, `eligible`: per-track prediction (Hz) and eligibility (not Dying). A track
    ///   is also ineligible unless `pred` is positive and finite.
    /// - `assign`: per-track output, `assign[ti]` = position in `peak_freqs` of the peak the
    ///   track claimed, or `NO_PEAK`.
    ///
    /// `preds`, `eligible` and `assign` should have equal length `≤ MAX_TRACKS`. Only the
    /// first `min(len, MAX_TRACKS)` tracks are matched (the rest stay `NO_PEAK`), so the
    /// scratch never grows past its capacity even in release builds. Never allocates.
    pub fn assign(
        &mut self,
        peak_freqs: &[f32],
        preds: &[f32],
        eligible: &[bool],
        gate_rel: f32,
        assign: &mut [u32],
    ) {
        self.assign_gated(peak_freqs, preds, eligible, gate_rel, &[], assign);
    }

    /// Like `assign`, with a per-track gate in Hz of `max(gate_rel · pred, extra_gate_hz[ti])`.
    /// `extra_gate_hz` may be empty (or shorter than the tracks); missing, non-positive and
    /// non-finite entries count as 0, which is exactly the fixed relative gate. The search
    /// window uses the widest per-track relative gate; the exact per-track test runs inside it.
    pub fn assign_gated(
        &mut self,
        peak_freqs: &[f32],
        preds: &[f32],
        eligible: &[bool],
        gate_rel: f32,
        extra_gate_hz: &[f32],
        assign: &mut [u32],
    ) {
        debug_assert_eq!(eligible.len(), preds.len());
        debug_assert_eq!(assign.len(), preds.len());
        // Clamped in every build: `cand` has capacity MAX_TRACKS and must never reallocate.
        let nt = preds.len().min(eligible.len()).min(assign.len()).min(MAX_TRACKS);
        assign.fill(NO_PEAK);

        // Eligible tracks, then insertion sort by (pred, index): the tracker keeps its
        // tracks sorted by frequency, so predictions arrive nearly sorted (≈ O(n)).
        self.cand.clear();
        for ti in 0..nt {
            let p = preds[ti];
            if eligible[ti] && p > 0.0 && p.is_finite() {
                self.cand.push((p, ti as u32));
            }
        }
        let c = &mut self.cand;
        for i in 1..c.len() {
            let x = c[i];
            let mut j = i;
            while j > 0 && (c[j - 1].0 > x.0 || (c[j - 1].0 == x.0 && c[j - 1].1 > x.1)) {
                c[j] = c[j - 1];
                j -= 1;
            }
            c[j] = x;
        }
        if c.is_empty() {
            return;
        }

        let g = gate_rel;
        if !(g >= 0.0) {
            // Negative or NaN gate: `d ≤ g·pred` can never hold (d ≥ 0, pred > 0).
            return;
        }
        // Widest per-track relative gate (the window bound). Stays exactly `g` when no track
        // has an extra gate above its relative one, so the window is the stage-1 window.
        let extra = |ti: u32| {
            let e = extra_gate_hz.get(ti as usize).copied().unwrap_or(0.0);
            if e > 0.0 && e.is_finite() { e } else { 0.0 }
        };
        let mut g_win = g;
        for &(p, ti) in c.iter() {
            let e = extra(ti);
            if e > g * p {
                g_win = g_win.max(e / p);
            }
        }
        for (pi, &fp) in peak_freqs.iter().enumerate() {
            if !fp.is_finite() {
                // Infinite/NaN d never passes the original gate test.
                continue;
            }
            // pred window admitted by |fp − pred| ≤ g·pred, widened by WINDOW_SLACK. Rounding
            // near the upper edge is amplified by 1/(1−g), so above g = 0.5 the window is left
            // open upward (still exact, just slower; the dev control limits g to ≤ 0.1).
            let lo = fp / (1.0 + g_win) * (1.0 - WINDOW_SLACK);
            let hi = if g_win <= 0.5 {
                fp / (1.0 - g_win) * (1.0 + WINDOW_SLACK)
            } else {
                f32::INFINITY
            };
            let start = c.partition_point(|&(p, _)| p < lo);
            let mut best: Option<(u32, f32)> = None;
            for &(p, ti) in &c[start..] {
                if p > hi {
                    break;
                }
                if assign[ti as usize] != NO_PEAK {
                    continue;
                }
                let d = (fp - p).abs();
                let gate = (g * p).max(extra(ti));
                if d <= gate
                    && best.map_or(true, |(bt, bd)| d < bd || (d == bd && ti < bt))
                {
                    best = Some((ti, d));
                }
            }
            if let Some((ti, _)) = best {
                assign[ti as usize] = pi as u32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_tracks_than_capacity_never_grow_scratch() {
        let mut m = GreedyMatcher::new();
        let cap = m.cand.capacity();
        let n = MAX_TRACKS + 44;
        let preds: Vec<f32> = (0..n).map(|i| 100.0 + i as f32 * 10.0).collect();
        let elig = vec![true; n];
        let mut assign = vec![0u32; n];
        // One peak exactly on the last (out-of-capacity) track and one on track 0.
        let peaks = [preds[n - 1], preds[0]];
        m.assign(&peaks, &preds, &elig, 0.001, &mut assign);
        assert_eq!(m.cand.capacity(), cap, "scratch reallocated");
        assert_eq!(assign[0], 1);
        assert!(assign[MAX_TRACKS..].iter().all(|&a| a == NO_PEAK));
    }
}
