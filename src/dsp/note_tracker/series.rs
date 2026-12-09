//! Per-hop harmonic series finder: a pure function of one hop's partials (no history).
//!
//! Real-time safe: every buffer is allocated in `SeriesFinder::new()`; `find` only clears,
//! pushes within the preallocated capacity, and sorts in place (`sort_unstable_by` does not
//! allocate).
//!
//! # Algorithm
//!
//! 1. **Eligible partials.** Of the first `MAX_TRACKS` input partials, those that are not
//!    `Dying`, with finite `freq_hz > 0` and finite `amp > 0` (`amp` is already linear).
//! 2. **Candidates** (bounded). Only the `MAX_CAND_PARTIALS` (64) loudest eligible partials
//!    propose candidates, each `f / h` for h = 1..=`max_subharmonic` inside
//!    `[f0_min_hz, f0_max_hz]`, loudest first, at most `MAX_CANDIDATES` (512; with the default
//!    4 subharmonics at most 256 are produced, so the cap only bites for `max_subharmonic > 8`,
//!    which is clamped to 8 anyway). Candidates are sorted by frequency and clustered: a cluster
//!    spans at most `tol_cents` from its lowest member, and its trial f0 is the
//!    amplitude-weighted mean. Matching below uses *all* eligible partials, not just the 64.
//! 3. **Matching a trial f0.** For h = 1..=32 take the nearest not-yet-used partial within
//!    `tol_cents` of `h * f0` (log-frequency distance; a partial serves at most one h). Then
//!    refine f0 by amplitude-weighted least squares on the matches (`sum w h f / sum w h^2`) and
//!    match again, so a cluster mean that sits between two nearby hypotheses still lands on one.
//!    A trial whose first refinement lands within `tol_cents / 4` of an earlier trial's is skipped
//!    (one hypothesis, evaluated once). The matching walks the sorted frequencies with a moving
//!    insertion point (targets rise with h), so it costs O(partials + harmonics), not a binary
//!    search per harmonic.
//! 4. **Accept** when `count >= min_harmonics` and at least `min_low_harmonics` matches lie among
//!    h = 1..=4. A missing fundamental is fine: 55 Hz with h = 2..8 has h = 2, 3, 4 matched.
//! 5. **Score** = sum over matched members of `sqrt(amp)`
//!    + 0.5 per harmonic in the consecutive run starting at the lowest matched h
//!    - sum of `sqrt(amp)` over eligible partials that are not members, are louder than the
//!    median member (lower median for an even count) and lie strictly between the lowest and
//!    highest matched harmonic's frequencies. The penalty guards octave and fifth errors.
//! 6. **Greedy selection** by score, highest first, up to `MAX_NOTES` (re-ranked lazily by the
//!    residual score, see `select`). The first series claims
//!    its members. A later series may use a claimed partial only as *shared*, and only when the
//!    partial is within `tol_cents / 2` of that series' harmonic; otherwise that harmonic is
//!    treated as absent. Count, f0 and score are recomputed and the series must still be
//!    accepted *and* hold at least `min_harmonics` unshared members (the stricter reading of
//!    "not made only of shared members"; for the defaults 3 >= 2). Shared bits are set on both
//!    the later series and the series that first claimed the partial. A partial that no series
//!    claimed but that lies on a harmonic above the 32-harmonic cap of a selected series counts as
//!    shared too, but only for a series with at least 3 members among h = 29..32 and up to harmonic
//!    64, and then only within 5 cents of its harmonic or for an integer-ratio (2..=8) ghost
//!    (task 12: otherwise a full-band saw spawns octave ghosts; see `beyond_cap`). The result is sorted
//!    by final score, descending.

use super::types::{NoteConfig, Series, MAX_NOTES, MAX_NOTE_HARMONICS};
use crate::dsp::partial_tracker::{Partial, PartialState, MAX_TRACKS};

/// Only the loudest this-many eligible partials propose candidate fundamentals (bounds cost).
pub const MAX_CAND_PARTIALS: usize = 64;
/// Hard cap on candidate fundamentals before clustering (strongest partials first).
pub const MAX_CANDIDATES: usize = 512;
/// Highest `max_subharmonic` honoured.
const MAX_SUBHARMONIC_CAP: u32 = 8;
/// A selected series shares partials beyond its 32-harmonic cap only if at least
/// `WIDE_BAND_MIN` of its slots h = `WIDE_BAND_H`..=32 hold members (see `beyond_cap`).
const WIDE_BAND_H: usize = 29;
const WIDE_BAND_MIN: usize = 3;
/// Bonus per harmonic in the consecutive run from the lowest matched h.
const RUN_BONUS: f32 = 0.5;
/// Bound on re-judgements of queued series per hop in the greedy selection.
const MAX_RERANKS: usize = 128;

const WORDS: usize = MAX_TRACKS / 64;

#[derive(Clone, Copy)]
struct Cand {
    f: f32,
    w: f32,
}

pub struct SeriesFinder {
    /// Frequency / amplitude by original partial index (valid where `eligible`).
    fr: [f32; MAX_TRACKS],
    am: [f32; MAX_TRACKS],
    /// Eligible original indices sorted by frequency.
    by_freq: Vec<u16>,
    /// `fr` in `by_freq` order (contiguous, so the binary searches stay in cache).
    sfreq: [f32; MAX_TRACKS],
    /// Eligible original indices sorted by amplitude, loudest first.
    by_amp: Vec<u16>,
    cands: Vec<Cand>,
    trials: Vec<f32>,
    accepted: Vec<Series>,
    /// First-refine f0s of the trials evaluated this hop (for the duplicate check).
    seen: Vec<f32>,
    order: Vec<u16>,
    /// Series claiming each original partial: output index + 1 (0 = unclaimed), and its h - 1.
    owner: [u8; MAX_TRACKS],
    owner_h: [u8; MAX_TRACKS],
    out: Vec<Series>,
}

impl Default for SeriesFinder {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn bit_set(b: &mut [u64; WORDS], i: usize) {
    b[i >> 6] |= 1u64 << (i & 63);
}
#[inline]
fn bit_get(b: &[u64; WORDS], i: usize) -> bool {
    b[i >> 6] & (1u64 << (i & 63)) != 0
}

/// True when `a` and `b` (positive) differ by at most the frequency ratio `rtol` (no `log2`).
#[inline]
fn within_ratio(a: f32, b: f32, rtol: f32) -> bool {
    let r = if a > b { a / b } else { b / a };
    r <= rtol
}

#[inline]
fn abs_cents(f: f32, target: f32) -> f32 {
    1200.0 * (f / target).log2().abs()
}

impl SeriesFinder {
    pub fn new() -> Self {
        Self {
            fr: [0.0; MAX_TRACKS],
            am: [0.0; MAX_TRACKS],
            by_freq: Vec::with_capacity(MAX_TRACKS),
            sfreq: [0.0; MAX_TRACKS],
            by_amp: Vec::with_capacity(MAX_TRACKS),
            cands: Vec::with_capacity(MAX_CANDIDATES),
            trials: Vec::with_capacity(MAX_CANDIDATES),
            accepted: Vec::with_capacity(MAX_CANDIDATES),
            seen: Vec::with_capacity(MAX_CANDIDATES),
            order: Vec::with_capacity(MAX_CANDIDATES),
            owner: [0; MAX_TRACKS],
            owner_h: [0; MAX_TRACKS],
            out: Vec::with_capacity(MAX_NOTES),
        }
    }

    /// Find the harmonic series of one hop's partials, best score first (at most `MAX_NOTES`).
    /// `Series::members` index into `partials` (plus one). Does not allocate.
    pub fn find(&mut self, partials: &[Partial], cfg: &NoteConfig) -> &[Series] {
        self.out.clear();
        self.by_freq.clear();
        self.by_amp.clear();
        for (i, p) in partials.iter().take(MAX_TRACKS).enumerate() {
            if p.state != PartialState::Dying
                && p.freq_hz.is_finite()
                && p.freq_hz > 0.0
                && p.amp.is_finite()
                && p.amp > 0.0
            {
                self.fr[i] = p.freq_hz;
                self.am[i] = p.amp;
                self.by_freq.push(i as u16);
                self.by_amp.push(i as u16);
            }
        }
        if self.by_freq.len() < cfg.min_harmonics.max(1) as usize {
            return &self.out;
        }
        {
            let (fr, am) = (&self.fr, &self.am);
            self.by_freq.sort_unstable_by(|&a, &b| fr[a as usize].total_cmp(&fr[b as usize]));
            self.by_amp.sort_unstable_by(|&a, &b| am[b as usize].total_cmp(&am[a as usize]));
        }
        for (k, &i) in self.by_freq.iter().enumerate() {
            self.sfreq[k] = self.fr[i as usize];
        }
        self.build_trials(cfg);
        self.evaluate_trials(cfg);
        self.select(cfg);
        &self.out
    }

    /// Candidate f0s from the loudest partials, sorted and clustered into `self.trials`.
    fn build_trials(&mut self, cfg: &NoteConfig) {
        self.cands.clear();
        self.trials.clear();
        let hmax = cfg.max_subharmonic.clamp(1, MAX_SUBHARMONIC_CAP);
        'outer: for &pi in self.by_amp.iter().take(MAX_CAND_PARTIALS) {
            let (f, a) = (self.fr[pi as usize], self.am[pi as usize]);
            for h in 1..=hmax {
                let f0 = f / h as f32;
                if f0 < cfg.f0_min_hz {
                    break; // smaller for larger h
                }
                if f0 > cfg.f0_max_hz {
                    continue;
                }
                if self.cands.len() == MAX_CANDIDATES {
                    break 'outer;
                }
                self.cands.push(Cand { f: f0, w: a });
            }
        }
        self.cands.sort_unstable_by(|a, b| a.f.total_cmp(&b.f));
        let ratio = (cfg.tol_cents.max(0.0) / 1200.0).exp2();
        let mut i = 0;
        while i < self.cands.len() {
            let start = self.cands[i].f;
            let (mut sw, mut swf) = (0.0f32, 0.0f32);
            while i < self.cands.len() && self.cands[i].f <= start * ratio {
                sw += self.cands[i].w;
                swf += self.cands[i].w * self.cands[i].f;
                i += 1;
            }
            self.trials.push(swf / sw);
        }
    }

    /// Nearest unused eligible partial (original index) within the frequency ratio `rtol`
    /// (`2^(tol_cents / 1200)`) of `target`. No `log2` in the hot loop: closeness is
    /// `max(f / target, target / f)`, monotone in the log-frequency distance.
    fn nearest(&self, target: f32, rtol: f32, used: &[u64; WORDS]) -> Option<usize> {
        let j = self.sfreq[..self.by_freq.len()].partition_point(|&f| f < target);
        self.nearest_at(j, target, rtol, used)
    }

    /// `nearest` with the insertion point `j` (the first sorted position with frequency
    /// `>= target`) already known.
    #[inline]
    fn nearest_at(&self, j: usize, target: f32, rtol: f32, used: &[u64; WORDS]) -> Option<usize> {
        let (fr, bf) = (&self.fr, &self.by_freq);
        let mut best: Option<(f32, usize)> = None;
        for k in [j.wrapping_sub(1), j] {
            if let Some(&i) = bf.get(k) {
                let i = i as usize;
                if bit_get(used, i) {
                    continue;
                }
                let f = fr[i];
                let r = if f > target { f / target } else { target / f };
                if r <= rtol && best.map_or(true, |(br, _)| r < br) {
                    best = Some((r, i));
                }
            }
        }
        best.map(|(_, i)| i)
    }

    /// Match harmonics of `f0` into `s.members` (index + 1). Returns the match count.
    fn match_f0(&self, f0: f32, rtol: f32, s: &mut Series) -> u32 {
        let mut used = [0u64; WORDS];
        s.members = [0; MAX_NOTE_HARMONICS];
        let max_f = self.by_freq.last().map_or(0.0, |&i| self.fr[i as usize]);
        let mut count = 0;
        // Targets increase with h, so the insertion point only moves up: walk it.
        let sf = &self.sfreq[..self.by_freq.len()];
        let mut j = 0;
        for h in 1..=MAX_NOTE_HARMONICS {
            let target = h as f32 * f0;
            if target > max_f * rtol {
                break;
            }
            while j < sf.len() && sf[j] < target {
                j += 1;
            }
            if let Some(i) = self.nearest_at(j, target, rtol, &used) {
                bit_set(&mut used, i);
                s.members[h - 1] = i as u32 + 1;
                count += 1;
            }
        }
        count
    }

    /// Amplitude-weighted least-squares f0 from the members: `sum w h f / sum w h^2`.
    fn refine_f0(&self, s: &Series) -> f32 {
        let (mut num, mut den) = (0.0f32, 0.0f32);
        for h in 1..=MAX_NOTE_HARMONICS {
            let m = s.members[h - 1];
            if m != 0 {
                let i = m as usize - 1;
                let (w, hf) = (self.am[i], h as f32);
                num += w * hf * self.fr[i];
                den += w * hf * hf;
            }
        }
        if den > 0.0 {
            num / den
        } else {
            s.f0_hz
        }
    }

    fn low_count(s: &Series) -> u32 {
        s.members[..4].iter().filter(|&&m| m != 0).count() as u32
    }

    fn accepts(count: u32, low: u32, cfg: &NoteConfig) -> bool {
        count >= cfg.min_harmonics && low >= cfg.min_low_harmonics
    }

    /// Score as documented in the module header. Members whose bit is set in `skip_sum` stay
    /// members (run bonus, median, no penalty) but add nothing to the level sum.
    fn score(&self, s: &Series, skip_sum: u32) -> f32 {
        let mut amps = [0.0f32; MAX_NOTE_HARMONICS];
        let (mut n, mut sum) = (0usize, 0.0f32);
        let (mut lo_f, mut hi_f) = (f32::INFINITY, 0.0f32);
        let mut first_h = 0usize;
        let mut members = [0u64; WORDS];
        for h in 1..=MAX_NOTE_HARMONICS {
            let m = s.members[h - 1];
            if m == 0 {
                continue;
            }
            let i = m as usize - 1;
            if n == 0 {
                first_h = h;
            }
            amps[n] = self.am[i];
            n += 1;
            if skip_sum & (1 << (h - 1)) == 0 {
                sum += self.am[i].sqrt();
            }
            lo_f = lo_f.min(self.fr[i]);
            hi_f = hi_f.max(self.fr[i]);
            bit_set(&mut members, i);
        }
        if n == 0 {
            return 0.0;
        }
        let mut run = 0usize;
        for h in first_h..=MAX_NOTE_HARMONICS {
            if s.members[h - 1] == 0 {
                break;
            }
            run += 1;
        }
        amps[..n].sort_unstable_by(|a, b| a.total_cmp(b));
        let median = amps[(n - 1) / 2];
        let mut penalty = 0.0f32;
        // Start at the lowest matched frequency (`by_freq` is sorted): the partials below it
        // never count.
        let first = self.by_freq.partition_point(|&i| self.fr[i as usize] <= lo_f);
        for &i in &self.by_freq[first..] {
            let i = i as usize;
            let f = self.fr[i];
            if f <= lo_f {
                continue;
            }
            if f >= hi_f {
                break;
            }
            if !bit_get(&members, i) && self.am[i] > median {
                penalty += self.am[i].sqrt();
            }
        }
        sum + RUN_BONUS * run as f32 - penalty
    }

    fn evaluate_trials(&mut self, cfg: &NoteConfig) {
        self.accepted.clear();
        self.seen.clear();
        let rtol = (cfg.tol_cents.max(0.0) / 1200.0).exp2();
        let dedup_ratio = (0.25 * cfg.tol_cents.max(0.0) / 1200.0).exp2();
        for t in 0..self.trials.len() {
            if self.accepted.len() == MAX_CANDIDATES {
                break;
            }
            let mut s = Series::EMPTY;
            s.f0_hz = self.trials[t];
            // Match, refine, match again, refine (see module header, step 3).
            let mut count = self.match_f0(s.f0_hz, rtol, &mut s);
            if count > 0 {
                s.f0_hz = self.refine_f0(&s);
                // Trials whose first refinement lands on the same fundamental (within `tol/4`)
                // are one hypothesis: evaluate the first only. (Deduplicating the *final*
                // f0s as well changes which near-duplicate series survive, and with it the
                // task 11 sweep test result, so only this early check is applied.)
                if self.seen.iter().any(|&f| within_ratio(s.f0_hz, f, dedup_ratio)) {
                    continue;
                }
                self.seen.push(s.f0_hz);
                count = self.match_f0(s.f0_hz, rtol, &mut s);
                if count > 0 {
                    s.f0_hz = self.refine_f0(&s);
                }
            }
            if s.f0_hz < cfg.f0_min_hz || s.f0_hz > cfg.f0_max_hz {
                continue;
            }
            if !Self::accepts(count, Self::low_count(&s), cfg) {
                continue;
            }
            // The only dedup is the early one above (on the first refinement); final f0s are not
            // deduplicated, so near-duplicates that survive it are scored and compete later.
            s.count = count as u8;
            s.score = self.score(&s, 0);
            self.accepted.push(s);
        }
    }

    /// True when unclaimed partial `i` of a later series at `f0_later` is explained by a harmonic
    /// above `MAX_NOTE_HARMONICS` of an already selected series `o`, which has no slot for it.
    /// Without this a wide-band saw yields ghosts (f0 x 2, x 3, or a comb of unrelated f0s)
    /// whose upper members are the true series' harmonics 33 and up and look unshared.
    ///
    /// Corroborated by data only: `o` must itself have at least `WIDE_BAND_MIN` members among
    /// h = `WIDE_BAND_H`..=32 (it really is wide-band; a narrow bass must never share beyond the
    /// cap) and partials must sit on both neighbouring harmonics (hh - 1, hh + 1, within `tol/6`) of
    /// `o` (its comb really continues there; a bass that ends at harmonic 60 shares nothing
    /// above ~61). Above harmonic ~58 a +-`tol/2` window around every harmonic covers all
    /// frequencies, so even then a plain window test would swallow an unrelated higher voice;
    /// two narrower conditions are used:
    /// - the later series is an integer-ratio ghost of `o` (`f0_later / o.f0` within `tol/2` cents
    ///   of an integer 2..=`MAX_SUBHARMONIC_CAP`: the octave, twelfth, ...), and the partial is
    ///   within `tol/2` of a harmonic of `o`; or
    /// - the partial is within `tol/6` (about the tracker's accuracy on a stationary partial, 5
    ///   cents at the default) of a harmonic of `o`: a bass's own upper partials sit that close,
    ///   a foreign partial does so only by chance.
    fn beyond_cap(&self, i: usize, f0_later: f32, tol: f32) -> bool {
        let f = self.fr[i];
        let half_tol = 0.5 * tol;
        self.out.iter().any(|o| {
            if f < (MAX_NOTE_HARMONICS as f32 + 0.5) * o.f0_hz {
                return false; // cheap reject: not above the cap
            }
            // Genuinely wide-band: dense members right below the cap (a sparse sub-harmonic ghost
            // such as f0/4, whose members are every fourth harmonic, does not qualify).
            let dense_top = o.members[WIDE_BAND_H - 1..].iter().filter(|&&m| m != 0).count();
            let hh = (f / o.f0_hz).round();
            if dense_top < WIDE_BAND_MIN {
                return false;
            }
            // |cents| ~ 1731 |f / (hh f0) - 1| for small offsets (no log2 in this hot path).
            let rel = (f / (hh * o.f0_hz) - 1.0).abs();
            let near = rel * 1731.2 <= tol / 6.0 || {
                if rel * 1731.2 > half_tol * 1.05 {
                    return false;
                }
                let k = (f0_later / o.f0_hz).round();
                k >= 2.0
                    && k <= MAX_SUBHARMONIC_CAP as f32
                    && abs_cents(f0_later, k * o.f0_hz) <= half_tol
                    && abs_cents(f, hh * o.f0_hz) <= half_tol
            };
            // The comb must continue here: partials on both neighbouring harmonics of `o` exist
            // (within `tol/6`), so `o`'s harmonic series really reaches this frequency.
            near && {
                let rtol = (tol / 6.0 / 1200.0).exp2();
                let none = [0u64; WORDS];
                self.nearest((hh - 1.0) * o.f0_hz, rtol, &none).is_some()
                    && self.nearest((hh + 1.0) * o.f0_hz, rtol, &none).is_some()
            }
        })
    }

    /// Re-judge `accepted[ai]` against the current claims (module header, step 6). Returns the
    /// series with claimed partials dropped or marked shared, and its residual selection key, or
    /// `None` when it no longer qualifies. Claims only grow, so `None` is permanent.
    fn residual(&self, ai: usize, cfg: &NoteConfig) -> Option<(Series, f32)> {
        let half_tol = cfg.tol_cents * 0.5;
        let mut s = self.accepted[ai];
        let (mut count, mut unshared) = (0u32, 0u32);
        s.shared = 0;
        for h in 1..=MAX_NOTE_HARMONICS {
            let m = s.members[h - 1];
            if m == 0 {
                continue;
            }
            let i = m as usize - 1;
            if self.owner[i] == 0 && !self.beyond_cap(i, s.f0_hz, cfg.tol_cents) {
                count += 1;
                unshared += 1;
            } else if abs_cents(self.fr[i], h as f32 * s.f0_hz) <= half_tol {
                s.shared |= 1 << (h - 1);
                count += 1;
            } else {
                s.members[h - 1] = 0;
            }
        }
        if unshared < cfg.min_harmonics || !Self::accepts(count, Self::low_count(&s), cfg) {
            return None;
        }
        if count != s.count as u32 {
            s.f0_hz = self.refine_f0(&s);
            s.count = count as u8;
        }
        let key = self.score(&s, s.shared);
        Some((s, key))
    }

    /// Greedy selection with re-ranking (lazy greedy): the best stale key is re-judged against the
    /// claims made so far; it is taken only if its residual key still beats the next stale key,
    /// otherwise it is re-queued with the residual key. Residual key = `score` with shared
    /// members left out of the level sum, so a series that mostly re-explains partials already
    /// claimed (a sub-octave ghost of a chosen series) does not outrank the real note whose
    /// partials it covers. `MAX_RERANKS` bounds the re-judgements per hop.
    fn select(&mut self, cfg: &NoteConfig) {
        self.out.clear();
        self.order.clear();
        for i in 0..self.accepted.len() {
            self.order.push(i as u16);
        }
        {
            let acc = &self.accepted;
            self.order
                .sort_unstable_by(|&a, &b| acc[b as usize].score.total_cmp(&acc[a as usize].score));
        }
        // `accepted[i].score` doubles as the queue key.
        self.owner = [0; MAX_TRACKS];
        let mut reranks = 0usize;
        let mut head = 0usize;
        while head < self.order.len() && self.out.len() < MAX_NOTES {
            let ai = self.order[head] as usize;
            let Some((mut s, key)) = self.residual(ai, cfg) else {
                head += 1; // permanently disqualified
                continue;
            };
            let next_key = self.order.get(head + 1).map(|&n| self.accepted[n as usize].score);
            if let Some(nk) = next_key {
                if key < nk && reranks < MAX_RERANKS {
                    reranks += 1;
                    self.accepted[ai].score = key;
                    // Bubble the entry down to its place (descending keys).
                    let mut j = head;
                    while j + 1 < self.order.len()
                        && self.accepted[self.order[j + 1] as usize].score > key
                    {
                        self.order.swap(j, j + 1);
                        j += 1;
                    }
                    continue;
                }
            }
            head += 1;
            s.score = self.score(&s, 0);
            let idx = self.out.len();
            for h in 1..=MAX_NOTE_HARMONICS {
                let m = s.members[h - 1];
                if m == 0 {
                    continue;
                }
                let i = m as usize - 1;
                if s.shared & (1 << (h - 1)) == 0 {
                    self.owner[i] = idx as u8 + 1;
                    self.owner_h[i] = (h - 1) as u8;
                } else if self.owner[i] != 0 {
                    // Mark the series that claimed this partial first as sharing it too. (No
                    // owner: the partial is only explained beyond an earlier series' harmonic
                    // cap, so there is no bit to set there.)
                    let (o, oh) = (self.owner[i] as usize - 1, self.owner_h[i]);
                    self.out[o].shared |= 1 << oh;
                }
            }
            self.out.push(s);
        }
        // Insertion sort by final score, descending (<= MAX_NOTES entries; no allocation).
        for i in 1..self.out.len() {
            let mut j = i;
            while j > 0 && self.out[j].score > self.out[j - 1].score {
                self.out.swap(j, j - 1);
                j -= 1;
            }
        }
    }
}
