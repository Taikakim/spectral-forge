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
//! Per-track extra gates (Kalman uncertainty): tracks whose gate exceeds `gate_rel · pred` form a
//! second, frequency-sorted tier with its own relative window; best-candidate selection is the
//! same `(d, index)` rule across both tiers.
//!
//! All scratch is preallocated in `new`; `assign` never allocates.

use super::types::MAX_TRACKS;

/// "No peak" marker in the assignment output.
pub const NO_PEAK: u32 = u32::MAX;

/// Relative widening of the gate window (covers f32 rounding in the bound and gate tests).
const WINDOW_SLACK: f32 = 1.0e-6;

/// Bits dropped from an `f32` to form a monotone frequency key (exponent plus 6 mantissa
/// bits: about 1.1 % per key, finer than the gate).
const KEY_SHIFT: u32 = 17;
/// Largest key range the lookup table covers (32 octaves); wider sets use binary search.
const TABLE_KEYS: usize = 2048;

/// Lookup table from a frequency key to the first index of a pred-sorted list whose key is
/// at least that key. It replaces the per-peak binary search by one load plus a scan of at
/// most one key's worth of entries; the scan's own bound and the exact gate test keep the
/// result identical.
struct KeyIndex {
    table: Vec<u16>,
    kmin: u32,
    kmax: u32,
    ok: bool,
}

impl KeyIndex {
    fn new() -> Self {
        Self { table: Vec::with_capacity(TABLE_KEYS), kmin: 0, kmax: 0, ok: false }
    }

    /// `pred_at(i)` must be positive, finite and ascending in `i`. Never allocates.
    fn build(&mut self, n: usize, pred_at: impl Fn(usize) -> f32) {
        self.table.clear();
        self.ok = false;
        if n == 0 || n > u16::MAX as usize {
            return;
        }
        let key = |i: usize| pred_at(i).to_bits() >> KEY_SHIFT;
        let (kmin, kmax) = (key(0), key(n - 1));
        if kmax < kmin || (kmax - kmin) as usize >= TABLE_KEYS {
            return;
        }
        let mut idx = 0usize;
        for k in kmin..=kmax {
            while idx < n && key(idx) < k {
                idx += 1;
            }
            self.table.push(idx as u16);
        }
        (self.kmin, self.kmax, self.ok) = (kmin, kmax, true);
    }

    /// An index `s` such that every entry before `s` has pred `< lo`; `None` when the table
    /// cannot answer (not built, or NaN `lo`) and the caller must binary-search.
    fn start(&self, lo: f32, n: usize) -> Option<usize> {
        if !self.ok || lo.is_nan() {
            return None;
        }
        if lo <= 0.0 {
            return Some(0);
        }
        let k = lo.to_bits() >> KEY_SHIFT;
        Some(if k < self.kmin {
            0
        } else if k > self.kmax {
            n
        } else {
            self.table[(k - self.kmin) as usize] as usize
        })
    }
}

/// Reusable scratch for the windowed greedy matcher.
pub struct GreedyMatcher {
    /// Eligible tracks as `(pred, track index)`, sorted by `(pred, index)`.
    cand: Vec<(f32, u32)>,
    /// Tracks whose extra gate exceeds the relative one, as `(pred, track index, gate Hz)`,
    /// sorted like `cand`.
    wide: Vec<(f32, u32, f32)>,
    cand_idx: KeyIndex,
    wide_idx: KeyIndex,
}

impl Default for GreedyMatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl GreedyMatcher {
    /// Allocates scratch for `MAX_TRACKS` tracks; call off the audio thread.
    pub fn new() -> Self {
        Self {
            cand: Vec::with_capacity(MAX_TRACKS), wide: Vec::with_capacity(MAX_TRACKS),
            cand_idx: KeyIndex::new(),
            wide_idx: KeyIndex::new(),
        }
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
    /// non-finite entries count as 0, which is exactly the fixed relative gate. Tracks with a
    /// wider gate go to a side list searched by its own (widest relative gate) window, so the main
    /// fixed-`gate_rel` window stays narrow; every candidate gets the exact per-track test.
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
        // Two tiers. Tracks whose extra gate exceeds `g·pred` ("wide") move, in order, to the
        // side list `(pred, index, gate_hz)`; the rest stay in `cand` and are searched with the
        // fixed-`g` window, so one wide track never widens the scan for every peak.
        self.wide.clear();
        let mut keep = 0;
        let mut wide_rel = 0.0f32;
        for i in 0..c.len() {
            let (p, ti) = c[i];
            let e = extra_gate_hz.get(ti as usize).copied().unwrap_or(0.0);
            if e > g * p && e.is_finite() {
                self.wide.push((p, ti, e));
                wide_rel = wide_rel.max(e / p);
            } else {
                c[keep] = (p, ti);
                keep += 1;
            }
        }
        c.truncate(keep);
        // Window multipliers: the reciprocals are computed once per hop instead of two
        // divisions per peak; 2 × WINDOW_SLACK covers the extra rounding, and the exact test
        // below decides membership either way.
        let lo_mul = (1.0 / (1.0 + g)) * (1.0 - 2.0 * WINDOW_SLACK);
        let hi_mul = if g < 1.0 { (1.0 / (1.0 - g)) * (1.0 + 2.0 * WINDOW_SLACK) } else { 0.0 };
        let wlo_mul = (1.0 / (1.0 + wide_rel)) * (1.0 - 2.0 * WINDOW_SLACK);
        let whi_mul = if wide_rel < 1.0 { (1.0 / (1.0 - wide_rel)) * (1.0 + 2.0 * WINDOW_SLACK) } else { 0.0 };
        let w = &self.wide;
        self.cand_idx.build(c.len(), |i| c[i].0);
        self.wide_idx.build(w.len(), |i| w[i].0);
        let (cand_idx, wide_idx) = (&self.cand_idx, &self.wide_idx);
        for (pi, &fp) in peak_freqs.iter().enumerate() {
            if !fp.is_finite() {
                // Infinite/NaN d never passes the original gate test.
                continue;
            }
            // pred window admitted by |fp − pred| ≤ g·pred, widened by WINDOW_SLACK. Rounding
            // near the upper edge is amplified by 1/(1−g), so above g = 0.5 the window is left
            // open upward (still exact, just slower; the dev control limits g to ≤ 0.1).
            let lo = fp * lo_mul;
            let hi = if g <= 0.5 { fp * hi_mul } else { f32::INFINITY };
            let start = cand_idx
                .start(lo, c.len())
                .unwrap_or_else(|| c.partition_point(|&(p, _)| p < lo));
            let mut best: Option<(u32, f32)> = None;
            for &(p, ti) in &c[start..] {
                if p > hi {
                    break;
                }
                if assign[ti as usize] != NO_PEAK {
                    continue;
                }
                let d = (fp - p).abs();
                if d <= g * p
                    && best.map_or(true, |(bt, bd)| d < bd || (d == bd && ti < bt))
                {
                    best = Some((ti, d));
                }
            }
            // Wide tracks: relative window `pred ∈ [fp/(1+r), fp/(1−r)]` with r the widest wide
            // relative gate (slack-widened; open upward above 0.5), then the exact per-track
            // test. Ties still go to the lowest index.
            if !w.is_empty() {
                let wlo = fp * wlo_mul;
                let whi = if wide_rel <= 0.5 { fp * whi_mul } else { f32::INFINITY };
                let wstart = wide_idx
                    .start(wlo, w.len())
                    .unwrap_or_else(|| w.partition_point(|&(p, _, _)| p < wlo));
                for &(p, ti, e) in &w[wstart..] {
                    if p > whi {
                        break;
                    }
                    if assign[ti as usize] != NO_PEAK {
                        continue;
                    }
                    let d = (fp - p).abs();
                    if d <= (g * p).max(e)
                        && best.map_or(true, |(bt, bd)| d < bd || (d == bd && ti < bt))
                    {
                        best = Some((ti, d));
                    }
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
