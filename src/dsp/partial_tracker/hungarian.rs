//! Causal Hungarian peak-to-track matcher, solved per connected component of the gate graph
//! (stage 2; Neri & Depalle, DAFx 2018).
//!
//! The gate graph has an edge between a track and a peak when the peak lies inside the track's
//! gate, `|f_peak − pred| ≤ max(gate_rel · pred, extra)`: exactly the pairs `GreedyMatcher`
//! admits (same per-track gate, same f32 test). The test is monotone in the peak frequency, so
//! a track's admissible peaks are one contiguous run of the frequency-sorted peaks; components
//! are then runs of peaks chained by overlapping track runs (two difference arrays, O(T + P),
//! no union-find). Per component:
//! - one track with one peak: matched outright (as greedy would);
//! - more than `HUNGARIAN_COMPONENT_CAP` tracks or peaks: the greedy rule restricted to the
//!   component. Greedy decisions never cross components (a peak can only claim a track it
//!   shares an edge with), so greedy run on just the oversize components' tracks gives exactly
//!   the global greedy assignment for them;
//! - otherwise: an optimal assignment by O(n³) Kuhn–Munkres on a preallocated cap × cap
//!   matrix.
//!
//! Costs: a match costs `|f_peak − pred| / pred / gate_rel + λ · min(|amp_db_peak −
//! amp_db_track|, 76) / 20` (Neri & Depalle; `λ = HUNGARIAN_AMP_LAMBDA`, `AMP_DB_DIFF_CAP`).
//! A dummy (track left unmatched, or peak left unclaimed as a birth candidate) never beats an
//! admissible pair: the solver maximises the number of matched pairs first and minimises the
//! total cost second (weights `c − M` with `M` above any matching's cost spread, inadmissible
//! pairs 0). So every component, solved or 1×1, matches as many admissible pairs as greedy
//! could, and an uncertain (wide-gate) track can re-acquire a distant peak; the cost only
//! decides which pairs. Rows and columns without an admissible pair are pruned before solving.
//!
//! Determinism and ties: tracks enter the solver in ascending index order and peaks in
//! ascending frequency order (ties by position); the solver's scans take the first
//! (lowest-index) minimum, so equal-cost inputs always give the same result. Among equal-cost
//! optimal assignments this favours the lowest row (track) and the lowest-frequency column, not
//! the lowest peak position, and it is not a strict lexicographic tie-break.
//!
//! All scratch is preallocated in `new`; `assign` never allocates.

use super::matcher::{GreedyMatcher, NO_PEAK};
use super::types::MAX_TRACKS;
use crate::dsp::pipeline::MAX_NUM_BINS;

/// Largest component (in tracks or in peaks) solved optimally; bigger ones fall back to greedy.
pub const HUNGARIAN_COMPONENT_CAP: usize = 24;
/// Weight of the amplitude term (dB difference over 20) in the match cost.
pub const HUNGARIAN_AMP_LAMBDA: f32 = 0.25;
/// Cap on the dB difference in the amplitude term (at most `λ·76/20 = 0.95`), so one extreme
/// level mismatch cannot outweigh the frequency evidence.
pub const AMP_DB_DIFF_CAP: f32 = 76.0;
/// Peak capacity (as the tracker's peak buffer: at most one peak per 3 bins); peaks beyond it
/// are ignored.
pub const MAX_MATCH_PEAKS: usize = MAX_NUM_BINS / 2;

const CAP: usize = HUNGARIAN_COMPONENT_CAP;
/// Edge capacity of the oversize-component greedy (CSR of tracks per peak). Beyond it the
/// windowed `GreedyMatcher` runs instead (same result, slower).
const EDGE_CAP: usize = MAX_TRACKS * 64;
/// Entries around the cursor searched branch-free before a binary search (see `first_false`).
const WINDOW: usize = 16;
/// "Not in any component" marker.
const NONE: u32 = u32::MAX;

/// Reusable scratch for the component-wise Hungarian matcher.
pub struct HungarianMatcher {
    /// Greedy fallback for oversize components: its eligibility (oversize tracks only) and
    /// assignment.
    greedy: GreedyMatcher,
    greedy_elig: Vec<bool>,
    greedy_assign: Vec<u32>,
    /// Finite peaks as `(freq, position)`, ascending by `(freq, position)`.
    sorted: Vec<(f32, u32)>,
    /// Oversize-component greedy: per sorted peak, the start of its track list in `edges`
    /// (`ns + 1` entries), and the lists (ascending track index).
    edge_start: Vec<u32>,
    edges: Vec<u16>,
    /// Sorted index of each peak position (`NONE` for non-finite peaks). Invariant after
    /// `sort_peaks`: `sorted[k_of_pos[pi]].1 == pi` for every finite peak `pi < np`.
    k_of_pos: Vec<u32>,
    /// Per track: its run `run_s..run_e` of `sorted` (empty for ineligible tracks or no peak).
    run_s: Vec<u32>,
    run_e: Vec<u32>,
    /// Per track: its gate in Hz (valid where its run is non-empty), the cost's frequency unit.
    gate_hz: Vec<f32>,
    /// Difference arrays over `sorted`: coverage by some run, and links `k ↔ k+1` inside a run.
    cov: Vec<i32>,
    link: Vec<i32>,
    /// Component of each sorted peak (`NONE` if uncovered).
    comp_of_sorted: Vec<u32>,
    /// Per component: first sorted peak, peak count, track count, track list start and cursor.
    comp_p0: Vec<u32>,
    comp_np: Vec<u32>,
    comp_nt: Vec<u32>,
    comp_t0: Vec<u32>,
    cur_t: Vec<u32>,
    /// Tracks grouped by component (ascending index within a component).
    mem_t: Vec<u32>,
    /// Component of each track (`NONE` for tracks without edges).
    track_comp: Vec<u32>,
    /// Kuhn–Munkres scratch: weights (row-major, `CAP × CAP`) and the 1-indexed vectors.
    w: [f64; CAP * CAP],
    /// Compact solver matrix after pruning, and its row / column maps to local indices.
    wc: [f64; CAP * CAP],
    rows: [u8; CAP],
    cols: [u8; CAP],
    col_neg: [bool; CAP],
    best_col: [u8; CAP],
    /// Rows with a negative weight; union-find and visited flags for the block split
    /// (rows `0..CAP`, columns `CAP..2·CAP`).
    all_rows: [u8; CAP],
    sub_parent: [u8; 2 * CAP],
    sub_done: [bool; 2 * CAP],
    u: [f64; CAP + 1],
    v: [f64; CAP + 1],
    minv: [f64; CAP + 1],
    p: [usize; CAP + 1],
    way: [usize; CAP + 1],
    used: [bool; CAP + 1],
    row_matched: [bool; CAP + 1],
}

impl Default for HungarianMatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl HungarianMatcher {
    /// Allocates scratch for `MAX_TRACKS` tracks and `MAX_MATCH_PEAKS` peaks; call off the
    /// audio thread.
    pub fn new() -> Self {
        Self {
            greedy: GreedyMatcher::new(),
            greedy_elig: vec![false; MAX_TRACKS],
            greedy_assign: vec![NO_PEAK; MAX_TRACKS],
            sorted: Vec::with_capacity(MAX_MATCH_PEAKS),
            edge_start: vec![0; MAX_MATCH_PEAKS + 1],
            edges: vec![0; EDGE_CAP],
            k_of_pos: vec![NONE; MAX_MATCH_PEAKS],
            run_s: vec![0; MAX_TRACKS],
            run_e: vec![0; MAX_TRACKS],
            gate_hz: vec![0.0; MAX_TRACKS],
            cov: vec![0; MAX_MATCH_PEAKS + 1],
            link: vec![0; MAX_MATCH_PEAKS + 1],
            comp_of_sorted: vec![NONE; MAX_MATCH_PEAKS],
            comp_p0: vec![0; MAX_MATCH_PEAKS],
            comp_np: vec![0; MAX_MATCH_PEAKS],
            comp_nt: vec![0; MAX_MATCH_PEAKS],
            comp_t0: vec![0; MAX_MATCH_PEAKS],
            cur_t: vec![0; MAX_MATCH_PEAKS],
            mem_t: vec![0; MAX_TRACKS],
            track_comp: vec![NONE; MAX_TRACKS],
            w: [0.0; CAP * CAP],
            wc: [0.0; CAP * CAP],
            rows: [0; CAP],
            cols: [0; CAP],
            col_neg: [false; CAP],
            best_col: [0; CAP],
            all_rows: [0; CAP],
            sub_parent: [0; 2 * CAP],
            sub_done: [false; 2 * CAP],
            u: [0.0; CAP + 1],
            v: [0.0; CAP + 1],
            minv: [0.0; CAP + 1],
            p: [0; CAP + 1],
            way: [0; CAP + 1],
            used: [false; CAP + 1],
            row_matched: [false; CAP + 1],
        }
    }

    /// Assignment with the fixed relative gate; see `assign_gated`.
    #[allow(clippy::too_many_arguments)]
    pub fn assign(
        &mut self,
        peak_freqs: &[f32],
        peak_amp_db: &[f32],
        preds: &[f32],
        track_amp_db: &[f32],
        eligible: &[bool],
        gate_rel: f32,
        assign: &mut [u32],
    ) {
        self.assign_gated(peak_freqs, peak_amp_db, &[], preds, track_amp_db, eligible, gate_rel, &[], assign);
    }

    /// Same contract as `GreedyMatcher::assign_gated` (inputs, per-track gate, output
    /// `assign[ti]` = peak position or `NO_PEAK`, at most `MAX_TRACKS` tracks), plus:
    /// - `peak_amp_db` (in `peak_freqs` order) and `track_amp_db` (per track) for the cost.
    ///   Either may be empty or hold non-finite values, which drops the amplitude term for the
    ///   pairs concerned.
    /// - `peak_by_freq`: optional hint, the positions in `peak_freqs` in ascending frequency
    ///   order (a permutation). Saves a sort; empty, wrong-length or unsorted hints are
    ///   ignored (the peaks are then sorted here).
    ///
    /// `peak_freqs` must be in matching order (loudest first): it is the greedy order for
    /// oversize components (which keep greedy's `(d, lowest index)` ties). In solved components
    /// equal-cost ties favour the lowest track and the lowest-frequency peak, not the lowest
    /// peak position (see the module docs). Never allocates.
    #[allow(clippy::too_many_arguments)]
    pub fn assign_gated(
        &mut self,
        peak_freqs: &[f32],
        peak_amp_db: &[f32],
        peak_by_freq: &[u32],
        preds: &[f32],
        track_amp_db: &[f32],
        eligible: &[bool],
        gate_rel: f32,
        extra_gate_hz: &[f32],
        assign: &mut [u32],
    ) {
        debug_assert_eq!(eligible.len(), preds.len());
        debug_assert_eq!(assign.len(), preds.len());
        let nt = preds.len().min(eligible.len()).min(assign.len()).min(MAX_TRACKS);
        let np = peak_freqs.len().min(MAX_MATCH_PEAKS);
        let peak_freqs = &peak_freqs[..np];
        assign.fill(NO_PEAK);
        let g = gate_rel;
        if nt == 0 || np == 0 || !(g >= 0.0) {
            // Negative or NaN gate: nothing is admissible (as in greedy).
            return;
        }

        // ── Finite peaks, ascending by (freq, position) ────────────────────
        self.sort_peaks(peak_freqs, peak_by_freq);
        let ns = self.sorted.len();

        // ── Per-track runs (exact gate test, monotone in f) ────────────────
        self.cov[..=ns].fill(0);
        self.link[..=ns].fill(0);
        // Tracks arrive nearly sorted by prediction, so each search starts from the previous
        // track's run start and walks (galloping to a binary search when far).
        let (mut cursor, mut cursor_e) = (0usize, 0usize);
        for ti in 0..nt {
            let p = preds[ti];
            let (mut s, mut e) = (0usize, 0usize);
            if eligible[ti] && p > 0.0 && p.is_finite() {
                // Greedy's per-track gate: the extra gate only when it is finite and wider.
                let x = extra_gate_hz.get(ti).copied().unwrap_or(0.0);
                let gate = if x > g * p && x.is_finite() { x } else { g * p };
                self.gate_hz[ti] = gate;
                // |f − p| ≤ gate ⇔ (f < p: p − f ≤ gate) or (f ≥ p: f − p ≤ gate); `p − f` is
                // exactly `|f − p|` there, and both predicates are monotone in f.
                let below = |f: f32| f < p && p - f > gate;
                let inside = |f: f32| f <= p || f - p <= gate;
                s = first_false(&self.sorted, cursor, |&(f, _)| below(f));
                // `inside` is true below the run too (f ≤ p there), so over the whole list it
                // is true then false and its first false is the run end.
                e = first_false(&self.sorted, cursor_e.max(s), |&(f, _)| inside(f));
                (cursor, cursor_e) = (s, e);
                // Branch-free: an empty run adds nothing; a one-peak run adds no link (its
                // +1 and −1 land on the same entry).
                let x = (e > s) as i32;
                self.cov[s] += x;
                self.cov[e] -= x;
                self.link[s] += x;
                self.link[e.max(1) - 1] -= x;
            }
            self.run_s[ti] = s as u32;
            self.run_e[ti] = e as u32;
        }

        // ── Components: runs of covered peaks joined by links ──────────────
        let mut nc = 0usize;
        let (mut cov_acc, mut link_acc, mut prev_link) = (0i32, 0i32, false);
        for k in 0..ns {
            cov_acc += self.cov[k];
            if cov_acc > 0 {
                if !(k > 0 && prev_link) {
                    self.comp_p0[nc] = k as u32;
                    self.comp_np[nc] = 0;
                    self.comp_nt[nc] = 0;
                    nc += 1;
                }
                self.comp_of_sorted[k] = (nc - 1) as u32;
                self.comp_np[nc - 1] += 1;
            } else {
                self.comp_of_sorted[k] = NONE;
            }
            link_acc += self.link[k];
            prev_link = link_acc > 0;
        }
        for ti in 0..nt {
            self.track_comp[ti] = if self.run_e[ti] > self.run_s[ti] {
                let c = self.comp_of_sorted[self.run_s[ti] as usize];
                self.comp_nt[c as usize] += 1;
                c
            } else {
                NONE
            };
        }
        let mut ot = 0u32;
        for c in 0..nc {
            self.comp_t0[c] = ot;
            self.cur_t[c] = ot;
            ot += self.comp_nt[c];
        }
        for ti in 0..nt {
            let c = self.track_comp[ti];
            if c != NONE {
                let c = c as usize;
                self.mem_t[self.cur_t[c] as usize] = ti as u32;
                self.cur_t[c] += 1;
            }
        }

        // ── Solve each component ───────────────────────────────────────────
        let mut oversize = false;
        for c in 0..nc {
            let (a, b) = (self.comp_nt[c] as usize, self.comp_np[c] as usize);
            if a > CAP || b > CAP {
                oversize = true;
            } else if a == 1 && b == 1 {
                let k = self.comp_p0[c] as usize;
                assign[self.mem_t[self.comp_t0[c] as usize] as usize] = self.sorted[k].1;
            } else {
                self.solve_component(c, peak_amp_db, preds, track_amp_db, g, assign);
            }
        }
        if oversize {
            self.greedy_oversize(peak_freqs, preds, g, extra_gate_hz, nt, assign);
        }
    }

    /// The greedy rule on the oversize components only: peaks in matching order each claim
    /// the unclaimed admissible track with the smallest `(|f − pred|, index)`, as
    /// `GreedyMatcher` does (its result for these tracks is identical, since greedy never
    /// crosses components). Uses per-peak track lists over the exact runs; if they exceed
    /// `EDGE_CAP`, runs `GreedyMatcher` on just the oversize tracks instead.
    #[allow(clippy::too_many_arguments)]
    fn greedy_oversize(
        &mut self,
        peak_freqs: &[f32],
        preds: &[f32],
        g: f32,
        extra_gate_hz: &[f32],
        nt: usize,
        assign: &mut [u32],
    ) {
        let ns = self.sorted.len();
        let big = |me: &Self, c: u32| {
            c != NONE && (me.comp_nt[c as usize] as usize > CAP || me.comp_np[c as usize] as usize > CAP)
        };
        let mut total = 0usize;
        for ti in 0..nt {
            let ov = big(self, self.track_comp[ti]);
            self.greedy_elig[ti] = ov;
            if ov {
                total += (self.run_e[ti] - self.run_s[ti]) as usize;
            }
        }
        if total > EDGE_CAP {
            self.greedy.assign_gated(
                peak_freqs,
                &preds[..nt],
                &self.greedy_elig[..nt],
                g,
                extra_gate_hz,
                &mut self.greedy_assign[..nt],
            );
            for ti in 0..nt {
                if self.greedy_elig[ti] {
                    assign[ti] = self.greedy_assign[ti];
                }
            }
            return;
        }
        // CSR of tracks per sorted peak: list sizes from a difference array over the runs
        // (O(T + P)), then one fill pass (tracks ascending within a list).
        self.edge_start[..=ns].fill(0);
        for ti in 0..nt {
            if self.greedy_elig[ti] {
                let (rs, re) = (self.run_s[ti] as usize, self.run_e[ti] as usize);
                self.edge_start[rs] = self.edge_start[rs].wrapping_add(1);
                self.edge_start[re] = self.edge_start[re].wrapping_sub(1);
            }
        }
        // edge_start[k] currently holds the diff; turn it into exclusive prefix sums of the
        // per-peak counts.
        let (mut cnt, mut start) = (0i64, 0u32);
        for k in 0..=ns {
            cnt += self.edge_start[k] as i32 as i64;
            self.edge_start[k] = start;
            start += cnt.max(0) as u32;
        }
        // `cur_t` doubles as the fill cursor per sorted peak (only `ns` ≤ its length).
        for k in 0..ns {
            self.cur_t[k] = self.edge_start[k];
        }
        for ti in 0..nt {
            if self.greedy_elig[ti] {
                for k in self.run_s[ti] as usize..self.run_e[ti] as usize {
                    self.edges[self.cur_t[k] as usize] = ti as u16;
                    self.cur_t[k] += 1;
                }
            }
        }
        // Matching order = position order.
        for &k in &self.k_of_pos[..peak_freqs.len()] {
            if k == NONE {
                continue; // non-finite peak
            }
            let k = k as usize;
            let (fp, pi) = self.sorted[k];
            // Lists are ascending by track index, so a strict `<` keeps the lowest index on
            // equal d, as greedy's `(d, index)` rule.
            let (mut bt, mut bd) = (usize::MAX, f32::INFINITY);
            for &t in &self.edges[self.edge_start[k] as usize..self.edge_start[k + 1] as usize] {
                let ti = t as usize;
                let d = (fp - preds[ti]).abs();
                let take = (assign[ti] == NO_PEAK) & (d < bd);
                bd = if take { d } else { bd };
                bt = if take { ti } else { bt };
            }
            if bt != usize::MAX {
                assign[bt] = pi;
            }
        }
    }

    /// Fills `sorted` with the finite peaks ascending by `(freq, position)`, from the hint
    /// when it is a valid ascending permutation, else by sorting.
    fn sort_peaks(&mut self, peak_freqs: &[f32], hint: &[u32]) {
        let np = peak_freqs.len();
        self.sorted.clear();
        if hint.len() == np {
            let mut ok = true;
            let mut last = (f32::NEG_INFINITY, 0u32);
            for &pi in hint {
                let Some(&f) = peak_freqs.get(pi as usize) else {
                    ok = false;
                    break;
                };
                if !f.is_finite() {
                    continue;
                }
                let cur = (f, pi);
                if !self.sorted.is_empty() && (cur.0 < last.0 || (cur.0 == last.0 && cur.1 <= last.1)) {
                    ok = false;
                    break;
                }
                self.sorted.push(cur);
                last = cur;
            }
            if !ok {
                self.sorted.clear();
            }
        }
        if self.sorted.is_empty() {
            for (pi, &f) in peak_freqs.iter().enumerate() {
                if f.is_finite() {
                    self.sorted.push((f, pi as u32));
                }
            }
            self.sorted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        }
        self.k_of_pos[..np].fill(NONE);
        for (k, &(_, pi)) in self.sorted.iter().enumerate() {
            self.k_of_pos[pi as usize] = k as u32;
        }
    }

    /// Optimal assignment of component `c` (at most `CAP` tracks and peaks).
    fn solve_component(
        &mut self,
        c: usize,
        peak_amp_db: &[f32],
        preds: &[f32],
        track_amp_db: &[f32],
        g: f32,
        assign: &mut [u32],
    ) {
        let (a, b) = (self.comp_nt[c] as usize, self.comp_np[c] as usize);
        let (t0, p0) = (self.comp_t0[c] as usize, self.comp_p0[c] as usize);
        // Pass 1: match costs of the admissible pairs (NaN marks inadmissible) and their max.
        let mut cmax = 0.0f64;
        for i in 0..a {
            let ti = self.mem_t[t0 + i] as usize;
            let pred = preds[ti];
            let gate = self.gate_hz[ti];
            let ta = track_amp_db.get(ti).copied().unwrap_or(f32::NAN);
            let row = &mut self.w[i * CAP..i * CAP + b];
            row.fill(f64::NAN);
            for k in self.run_s[ti] as usize..self.run_e[ti] as usize {
                let (f, pi) = self.sorted[k];
                let d = (f - pred).abs();
                // Neri & Depalle: |Δf| / pred / gate_rel. (A zero gate_rel falls back to the
                // track's own gate; a zero gate admits only d = 0.)
                let gp = g * pred;
                let ft = if gp > 0.0 {
                    (d / gp) as f64
                } else if gate > 0.0 {
                    (d / gate) as f64
                } else {
                    0.0
                };
                let pa = peak_amp_db.get(pi as usize).copied().unwrap_or(f32::NAN);
                let at = if pa.is_finite() && ta.is_finite() {
                    (HUNGARIAN_AMP_LAMBDA * (pa - ta).abs().min(AMP_DB_DIFF_CAP) / 20.0) as f64
                } else {
                    0.0
                };
                let x = ft + at;
                row[k - p0] = x;
                cmax = cmax.max(x);
            }
        }
        // Pass 2: weights `c − M` with `M > CAP · (cmax + 1)`. Any matching with one more pair
        // then weighs less than any with one fewer (k + 1 pairs ≤ −(k + 1)·M + (k + 1)·cmax <
        // −k·M), so the solver maximises the number of matches first and the total cost second:
        // a dummy never beats an admissible pair. Inadmissible entries weigh 0 (never matched).
        let big = (CAP as f64 + 1.0) * (cmax + 1.0);
        let mut nr = 0usize;
        self.col_neg[..b].fill(false);
        for i in 0..a {
            let row = &mut self.w[i * CAP..i * CAP + b];
            let mut neg = false;
            for (j, x) in row.iter_mut().enumerate() {
                if x.is_nan() {
                    *x = 0.0;
                } else {
                    *x -= big;
                    self.col_neg[j] = true;
                    neg = true;
                }
            }
            if neg {
                self.all_rows[nr] = i as u8;
                nr += 1;
            }
        }
        if nr == 0 {
            return;
        }
        // Conflict-free component (each row's best column distinct): solved without a split.
        let mut ncol = 0usize;
        for j in 0..b {
            if self.col_neg[j] {
                self.cols[ncol] = j as u8;
                ncol += 1;
            }
        }
        self.rows[..nr].copy_from_slice(&self.all_rows[..nr]);
        if self.rows_distinct(nr, ncol) {
            self.emit_best(nr, t0, p0, assign);
            return;
        }
        // Split the negative-weight graph (rows 0..a, columns CAP + j) into connected
        // blocks: the optimum decomposes exactly over them, and small blocks are cheap.
        let nrows = nr;
        for x in 0..a {
            self.sub_parent[x] = x as u8;
        }
        for j in 0..b {
            self.sub_parent[CAP + j] = (CAP + j) as u8;
        }
        for ri in 0..nrows {
            let i = self.all_rows[ri] as usize;
            for j in 0..b {
                if self.w[i * CAP + j] < 0.0 {
                    sub_union(&mut self.sub_parent, i, CAP + j);
                }
            }
        }
        // Blocks in order of their lowest row; each block's rows and columns ascending.
        self.sub_done[..2 * CAP].fill(false);
        for r0 in 0..nrows {
            let root = sub_find(&mut self.sub_parent, self.all_rows[r0] as usize);
            if self.sub_done[root] {
                continue;
            }
            self.sub_done[root] = true;
            let mut nr = 0usize;
            for ri in r0..nrows {
                let i = self.all_rows[ri] as usize;
                if sub_find(&mut self.sub_parent, i) == root {
                    self.rows[nr] = i as u8;
                    nr += 1;
                }
            }
            let mut ncol = 0usize;
            for j in 0..b {
                if self.col_neg[j] && sub_find(&mut self.sub_parent, CAP + j) == root {
                    self.cols[ncol] = j as u8;
                    ncol += 1;
                }
            }
            self.solve_block(nr, ncol, t0, p0, assign);
        }
    }

    /// Fills `best_col[..nr]` with each row's best entry among `cols[..ncol]` (most negative,
    /// lowest index on ties); true if no two rows share a best column.
    fn rows_distinct(&mut self, nr: usize, ncol: usize) -> bool {
        let mut distinct = true;
        let mut used_cols = 0u32;
        for ri in 0..nr {
            let i = self.rows[ri] as usize;
            let (mut bx, mut bc) = (0.0f64, 0usize);
            for ci in 0..ncol {
                let x = self.w[i * CAP + self.cols[ci] as usize];
                if x < bx {
                    (bx, bc) = (x, ci);
                }
            }
            self.best_col[ri] = bc as u8;
            distinct &= used_cols & (1 << bc) == 0;
            used_cols |= 1 << bc;
        }
        distinct
    }

    /// Assigns each of `rows[..nr]` its `best_col` (after a true `rows_distinct`).
    fn emit_best(&self, nr: usize, t0: usize, p0: usize, assign: &mut [u32]) {
        for ri in 0..nr {
            let (i, j) = (self.rows[ri] as usize, self.cols[self.best_col[ri] as usize] as usize);
            assign[self.mem_t[t0 + i] as usize] = self.sorted[p0 + j].1;
        }
    }

    /// Optimal assignment of the block `rows[..nr]` × `cols[..ncol]` of `w` (local indices of
    /// the component starting at tracks `t0` / sorted peaks `p0`); every row and column has a
    /// negative entry.
    fn solve_block(&mut self, nr: usize, ncol: usize, t0: usize, p0: usize, assign: &mut [u32]) {
        let emit = |me: &Self, i: usize, j: usize, assign: &mut [u32]| {
            assign[me.mem_t[t0 + i] as usize] = me.sorted[p0 + j].1;
        };
        // Each row's best column (most negative, lowest index on ties). If they are all
        // distinct, every row gets its own minimum: that is optimal, no solve needed. This
        // covers single-row blocks; a single-column block is the best row of that column.
        if self.rows_distinct(nr, ncol) {
            self.emit_best(nr, t0, p0, assign);
            return;
        }
        if ncol == 1 {
            let j = self.cols[0] as usize;
            let (mut bx, mut bi) = (0.0f64, 0usize);
            for ri in 0..nr {
                let x = self.w[self.rows[ri] as usize * CAP + j];
                if x < bx {
                    (bx, bi) = (x, self.rows[ri] as usize);
                }
            }
            emit(self, bi, j, assign);
            return;
        }
        // Rectangular solve on the smaller side: rows of `wc` are block rows (tracks) when
        // nr ≤ ncol, else block columns (peaks), so every solver row is assigned.
        let tr = nr > ncol;
        let (n, m) = if tr { (ncol, nr) } else { (nr, ncol) };
        for r in 0..n {
            for q in 0..m {
                let (ri, ci) = if tr { (q, r) } else { (r, q) };
                self.wc[r * CAP + q] = self.w[self.rows[ri] as usize * CAP + self.cols[ci] as usize];
            }
        }
        self.kuhn_munkres(n, m);
        // p[q] = solver row (1-based) assigned to solver column q; negative = real match.
        for q in 1..=m {
            let r = self.p[q];
            if r == 0 || !(self.wc[(r - 1) * CAP + (q - 1)] < 0.0) {
                continue;
            }
            let (ri, ci) = if tr { (q - 1, r - 1) } else { (r - 1, q - 1) };
            let (i, j) = (self.rows[ri] as usize, self.cols[ci] as usize);
            emit(self, i, j, assign);
        }
    }

    /// Minimum-weight assignment of every row of the `n × m` (`n ≤ m`) top-left block of `wc`
    /// to a distinct column (O(n²·m), potentials form). Starts from a row reduction: `u[i]` =
    /// row minimum and `v = 0` is a feasible dual, and each row whose first minimising column
    /// is still free is matched on that tight edge; unmatched columns keep `v = 0`, as the
    /// rectangular optimality condition needs. Only the remaining rows run augmenting phases.
    /// Leaves the column-to-row assignment in `p[1..=m]` (0 = no row).
    fn kuhn_munkres(&mut self, n: usize, m: usize) {
        debug_assert!(n <= m && m <= CAP);
        let inf = f64::INFINITY;
        self.v[..=m].fill(0.0);
        self.p[..=m].fill(0);
        self.way[..=m].fill(0);
        self.u[0] = 0.0;
        for i in 1..=n {
            let (mut bx, mut bq) = (inf, 1usize);
            for q in 1..=m {
                let x = self.wc[(i - 1) * CAP + q - 1];
                if x < bx {
                    (bx, bq) = (x, q);
                }
            }
            self.u[i] = bx;
            self.row_matched[i] = self.p[bq] == 0;
            if self.row_matched[i] {
                self.p[bq] = i;
            }
        }
        for i in 1..=n {
            if self.row_matched[i] {
                continue;
            }
            self.p[0] = i;
            let mut j0 = 0usize;
            self.minv[..=m].fill(inf);
            self.used[..=m].fill(false);
            loop {
                self.used[j0] = true;
                let i0 = self.p[j0];
                let mut delta = inf;
                let mut j1 = 0usize;
                let ui0 = self.u[i0];
                let row = (i0 - 1) * CAP;
                // Select-style updates (no data-dependent branches): same results as the
                // textbook `if !used[j] { if cur < minv[j] {..} if minv[j] < delta {..} }`.
                for j in 1..=m {
                    let free = !self.used[j];
                    let cur = self.wc[row + j - 1] - ui0 - self.v[j];
                    let lt = free & (cur < self.minv[j]);
                    self.minv[j] = if lt { cur } else { self.minv[j] };
                    self.way[j] = if lt { j0 } else { self.way[j] };
                    let m = self.minv[j];
                    let lt2 = free & (m < delta);
                    delta = if lt2 { m } else { delta };
                    j1 = if lt2 { j } else { j1 };
                }
                for j in 0..=m {
                    if self.used[j] {
                        self.u[self.p[j]] += delta;
                        self.v[j] -= delta;
                    } else {
                        self.minv[j] -= delta;
                    }
                }
                j0 = j1;
                if self.p[j0] == 0 {
                    break;
                }
            }
            loop {
                let j1 = self.way[j0];
                self.p[j0] = self.p[j1];
                j0 = j1;
                if j0 == 0 {
                    break;
                }
            }
        }
    }
}

fn sub_find(parent: &mut [u8], mut x: usize) -> usize {
    while parent[x] as usize != x {
        let gp = parent[parent[x] as usize];
        parent[x] = gp;
        x = gp as usize;
    }
    x
}

fn sub_union(parent: &mut [u8], a: usize, b: usize) {
    let (ra, rb) = (sub_find(parent, a), sub_find(parent, b));
    if ra != rb {
        parent[ra.max(rb)] = ra.min(rb) as u8;
    }
}

/// First index in `v` whose `pred` is false, for a `pred` that is true then false along `v`
/// (same answer as `v.partition_point(pred)`). The answer is usually within a few entries of
/// `from`, so the `WINDOW` entries around `from` are tried first, branch-free: when the window
/// brackets the answer, it is the window start plus the number of entries where `pred` holds.
/// Otherwise a binary search runs. (A walk from `from` is cheaper on regular spectra but
/// mispredicts on noise, the budget-critical case.)
fn first_false<T>(v: &[T], from: usize, pred: impl Fn(&T) -> bool) -> usize {
    let n = v.len();
    let lo = from.saturating_sub(WINDOW / 2).min(n);
    let hi = (lo + WINDOW).min(n);
    let left_ok = lo == 0 || pred(&v[lo - 1]);
    let right_ok = hi == n || !pred(&v[hi]);
    if left_ok && right_ok {
        lo + v[lo..hi].iter().map(|x| pred(x) as usize).sum::<usize>()
    } else {
        v.partition_point(|x| pred(x))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kuhn_munkres_small_known_case() {
        let mut m = HungarianMatcher::new();
        // Rows (4,1,3), (2,0,5), (3,2,2): the optimum r0→c1 (1), r1→c0 (2), r2→c2 (2) = 5.
        let c = [[4.0, 1.0, 3.0], [2.0, 0.0, 5.0], [3.0, 2.0, 2.0]];
        for i in 0..3 {
            for j in 0..3 {
                m.wc[i * CAP + j] = c[i][j];
            }
        }
        m.kuhn_munkres(3, 3);
        let mut row_of_col = [0usize; 3];
        for j in 1..=3 {
            row_of_col[j - 1] = m.p[j] - 1;
        }
        assert_eq!(row_of_col, [1, 0, 2]);
    }

    #[test]
    fn first_false_equals_partition_point() {
        let v: Vec<u32> = (0..100).map(|i| i * 3).collect();
        for t in [0u32, 1, 2, 3, 50, 150, 151, 297, 298, 400] {
            let want = v.partition_point(|&x| x < t);
            for from in [0usize, 1, 5, 9, 10, 11, 20, 49, 50, 51, 60, 99, 100, 150] {
                assert_eq!(first_false(&v, from, |&x| x < t), want, "t {t} from {from}");
            }
        }
        assert_eq!(first_false::<u32>(&[], 3, |_| true), 0);
    }

    #[test]
    fn bad_hints_fall_back_to_sorting() {
        let mut m = HungarianMatcher::new();
        let peaks = [300.0f32, 100.0, f32::NAN, 200.0];
        let want = [(100.0f32, 1u32), (200.0, 3), (300.0, 0)];
        for hint in [&[][..], &[1, 3, 0, 2][..], &[0, 1, 2, 3][..], &[1, 3, 9, 0][..], &[1, 2, 3, 0][..]] {
            m.sort_peaks(&peaks, hint);
            assert_eq!(&m.sorted[..], &want[..], "hint {hint:?}");
        }
    }
}
