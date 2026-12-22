//! Note tracker: links the per-hop harmonic series from `SeriesFinder` into notes over time.
//! Analysis only (no separation, resynthesis or editing; design §8).
//!
//! One `process_hop` per STFT frame, per channel. Everything is preallocated (fixed arrays,
//! sized by `MAX_NOTES` / `MAX_NOTE_HARMONICS`); `reset` and `process_hop` never allocate.
//!
//! Per hop, in order:
//! 1. `SeriesFinder::find` on the tracker's partials (copied into a fixed array);
//! 2. every note's Kalman filter predicts one hop (Hz domain, the same filter and noise
//!    defaults the partial tracker uses; its process noise scales with f², so it behaves the
//!    same in cents at every pitch). The prediction is the pitch-gate centre and, for an
//!    unmatched note, the coasting f0;
//! 3. **membership**: a series continues note N when its members whose partial ids were among
//!    N's members carry at least half of N's previous power (`mem_pow`, the member powers as of
//!    N's last update) and its f0 is inside N's pitch gate (otherwise a legato step to a fifth
//!    would continue the old note: the tracker hands the coincident partials, 1/3 of the old
//!    note's harmonics, to the new one while the rest coast away). Pairs are taken greedily by
//!    largest overlap power, so when several series qualify for one note the larger overlap
//!    wins, and the other falls through;
//! 4. **pitch and timbre** for what is left: candidates have f0 within `pitch_gate_cents` of
//!    the note's prediction and profile distance ≤ `timbre_max_db`; cost =
//!    `cents/pitch_gate + dist/timbre_max`, taken greedily lowest first;
//! 5. matched notes update (Kalman, member ids and powers, profile one-pole); unmatched notes
//!    coast (`coast_ms`), then report `Dying` (`fade_ms`), then are removed. An unmatched note
//!    keeps reporting the f0 it had when last matched (the Kalman prediction still runs, and still gates
//!    linking, but it is not shown: a coasting note must not drift away from its pitch);
//! 6. series that matched no note (and are neither ghosts of a matched note nor more than
//!    `birth_range_db` below the loudest series) are candidates: one that is seen again on the next hop
//!    (pitch gate + timbre rule against the previous hop's candidate) becomes a note.
//!
//! Profile: harmonics h = 1..=16, dB relative to the strongest of those 16 (clamped to
//! `[-120, 0]`); a harmonic that is not present is `PROFILE_ABSENT_DB` (-200, finite, so the
//! output never holds NaN). The timbre distance is the mean absolute dB difference over the
//! bins present in both; with no bin in common it is `timbre_max_db` (not an automatic match,
//! not an automatic reject: the pair's cost is then `pitch_cost + 1`).
//!
//! **Finder throttling** (`NoteConfig::finder_every`, default 2): the series finder is the costly
//! part, so steps 1, 3, 4 and 6 run only on every `finder_every`-th hop (the first hop after a
//! `reset` included). On the hops in between (`coast_hop`) every note's Kalman filter predicts one
//! hop; a Born or Active note reports the prediction as its f0, a Coasting or Dying one holds
//! the f0 it had when last matched; state, members, profile, level and `harmonic_count` are held,
//! `age` still counts hops, and the candidates wait. Ids are untouched
//! (a note only ever starts or ends on a finder hop), and the finder hops are exactly the hops a
//! `finder_every = 1` tracker would see, so the linking logic is unchanged: only its clock is
//! slower. The coast and fade phases and the `BIRTH_HOPS` confirmation therefore count finder
//! hops. The coast and fade counts are derived from time: `NoteConfig::coast_ms` / `fade_ms`
//! become `ceil(ms / 1000 / (hop_s * finder_every))` finder hops (at least 1), so a dead note is
//! reported for about the same time at every FFT size. At 2048 / 48 kHz and the default 40 ms
//! that is 2 + 2 finder hops = 8 hops (85 ms); at 8192 it is 1 + 1 finder hops = 4 hops (171 ms).
//! At 8192 `fade_n` is 1 and a note starts at age 2, so it is Active from its first hop (never
//! `Born`); `Born` is reached only where `fade_n` >= 2.
//! A new note is born two finder hops = 3 hops after its series first appears.
//! `finder_every = 1` is exactly the unthrottled behaviour (with `ms` giving more hops).
//!
//! Partial ids: the partial tracker numbers its partials from 0, so `Note::members` stores
//! `Partial::id + 1` (0 = absent).

use super::series::SeriesFinder;
use super::types::{Note, NoteConfig, Series, MAX_NOTES, MAX_NOTE_HARMONICS, NOTE_PROFILE_LEN, PROFILE_ABSENT_DB};
use crate::dsp::partial_tracker::{Kalman2, Partial, PartialState};

/// Open-addressing table over partial ids (at most `MAX_NOTES * MAX_NOTE_HARMONICS` = 512 keys,
/// load <= 0.5); duplicate keys (a partial shared by two owners) are separate entries.
const HASH_BITS: u32 = 10;
const HASH_SIZE: usize = 1 << HASH_BITS;
/// A series continues a note when it carries at least this fraction of the note's last power.
const MEMBER_FRACTION: f32 = 0.5;
/// A series is a ghost (neither candidate nor birth) when the partials it shares with notes that
/// matched this hop carry at least this fraction of its power: an octave, fifth or half-integer
/// ghost of a tracked note re-explains that note's partials.
const GHOST_FRACTION: f32 = 0.5;
/// Hops a series must be seen before it becomes a note.
const BIRTH_HOPS: u32 = 2;
/// Lower clamp of a real profile bin (dB relative to the strongest harmonic).
const PROFILE_FLOOR_DB: f32 = -120.0;
/// Cap on one member's power (amp^2, +120 dB re full scale) so a huge amplitude cannot make the
/// power sum, and with it `level_db`, infinite.
const MAX_POWER: f32 = 1.0e12;
const NONE: u8 = u8::MAX;
const INF: f32 = f32::INFINITY;

type CostMatrix = [[f32; MAX_NOTES]; MAX_NOTES];
type Profile = [f32; NOTE_PROFILE_LEN];

#[derive(Clone, Copy)]
struct HashEnt {
    /// `Partial::id + 1`; 0 = empty.
    key: u32,
    owner: u8,
    pow: f32,
}

struct IdTable {
    ents: [HashEnt; HASH_SIZE],
    /// Slots written since the last `clear`, so clearing costs O(keys), not O(table).
    touched: [u16; MAX_NOTES * MAX_NOTE_HARMONICS],
    n_touched: usize,
}

impl IdTable {
    fn new() -> Self {
        Self {
            ents: [HashEnt { key: 0, owner: 0, pow: 0.0 }; HASH_SIZE],
            touched: [0; MAX_NOTES * MAX_NOTE_HARMONICS],
            n_touched: 0,
        }
    }

    fn insert(&mut self, key: u32, owner: u8, pow: f32) {
        if key == 0 || self.n_touched == self.touched.len() {
            return;
        }
        let mut i = hash(key);
        while self.ents[i].key != 0 {
            i = (i + 1) & (HASH_SIZE - 1);
        }
        self.ents[i] = HashEnt { key, owner, pow };
        self.touched[self.n_touched] = i as u16;
        self.n_touched += 1;
    }

    /// Calls `f(owner, pow)` for every entry with `key`; returns whether any matched.
    fn lookup(&self, key: u32, mut f: impl FnMut(usize, f32)) -> bool {
        let mut found = false;
        if key != 0 {
            let mut i = hash(key);
            while self.ents[i].key != 0 {
                if self.ents[i].key == key {
                    f(self.ents[i].owner as usize, self.ents[i].pow);
                    found = true;
                }
                i = (i + 1) & (HASH_SIZE - 1);
            }
        }
        found
    }

    fn clear(&mut self) {
        for k in 0..self.n_touched {
            self.ents[self.touched[k] as usize].key = 0;
        }
        self.n_touched = 0;
    }
}

#[derive(Clone, Copy)]
struct Slot {
    note: Note,
    kf: Kalman2,
    /// Kalman prediction for the current hop.
    pred: f32,
    /// Member power (amp²) at the note's last update, per harmonic.
    mem_pow: [f32; MAX_NOTE_HARMONICS],
    /// Sum of `mem_pow`.
    total_pow: f32,
    /// Score of the series that last matched.
    score: f32,
    /// The f0 the note had when a series last matched it (Kalman posterior). An unmatched note
    /// reports this, not the prediction.
    f0_matched: f32,
    /// Hops in the current Coasting / Dying state (1 on entry).
    state_hops: u32,
}

/// A series seen last hop that matched no note.
#[derive(Clone, Copy)]
struct Candidate {
    f0: f32,
    profile: Profile,
    /// Member partial ids + 1 (0 = absent) and their powers.
    members: [u32; MAX_NOTE_HARMONICS],
    mem_pow: [f32; MAX_NOTE_HARMONICS],
    total_pow: f32,
}

pub struct NoteTracker {
    sample_rate: f32,
    hop_s: f32,
    next_id: u32,
    finder: SeriesFinder,
    series: [Series; MAX_NOTES],
    sprof: [Profile; MAX_NOTES],
    notes: [Slot; MAX_NOTES],
    n_notes: usize,
    cands: [Candidate; MAX_NOTES],
    n_cands: usize,
    next_cands: [Candidate; MAX_NOTES],
    table: IdTable,
    out: [Note; MAX_NOTES],
    n_out: usize,
    /// Hops since `reset` (wrapping); the finder runs when it is a multiple of `finder_every`.
    hop_counter: u32,
}

impl Default for NoteTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl NoteTracker {
    /// Everything is allocated inline here; call off the audio thread. Call `reset` before use.
    pub fn new() -> Self {
        let slot = Slot {
            note: Note::EMPTY,
            kf: Kalman2::new(100.0),
            pred: 0.0,
            mem_pow: [0.0; MAX_NOTE_HARMONICS],
            total_pow: 0.0,
            score: 0.0,
            f0_matched: 0.0,
            state_hops: 0,
        };
        let cand = Candidate {
            f0: 0.0,
            profile: [PROFILE_ABSENT_DB; NOTE_PROFILE_LEN],
            members: [0; MAX_NOTE_HARMONICS],
            mem_pow: [0.0; MAX_NOTE_HARMONICS],
            total_pow: 0.0,
        };
        let mut t = Self {
            sample_rate: 48_000.0,
            hop_s: 512.0 / 48_000.0,
            next_id: 0,
            finder: SeriesFinder::new(),
            series: [Series::EMPTY; MAX_NOTES],
            sprof: [[PROFILE_ABSENT_DB; NOTE_PROFILE_LEN]; MAX_NOTES],
            notes: [slot; MAX_NOTES],
            n_notes: 0,
            cands: [cand; MAX_NOTES],
            n_cands: 0,
            next_cands: [cand; MAX_NOTES],
            table: IdTable::new(),
            out: [Note::EMPTY; MAX_NOTES],
            n_out: 0,
            hop_counter: 0,
        };
        t.reset(48_000.0, 2048);
        t
    }

    /// Drops all notes and candidates, restarts the ids at 0 and recomputes the hop time
    /// (`fft_size / 4 / sample_rate`). Never allocates.
    pub fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.hop_s = (fft_size / 4) as f32 / sample_rate;
        self.next_id = 0;
        self.n_notes = 0;
        self.n_cands = 0;
        self.n_out = 0;
        self.hop_counter = 0;
        self.table.clear();
    }

    /// The notes of the last `process_hop`, ordered by id ascending.
    pub fn notes(&self) -> &[Note] {
        &self.out[..self.n_out]
    }

    /// Process one hop of the partial tracker's output. Returns the live notes (including
    /// coasting and dying ones, see `Note::state`) ordered by id ascending. The series finder
    /// runs every `cfg.finder_every`-th hop, the hops in between only predict (module doc).
    /// Never allocates.
    pub fn process_hop(&mut self, partials: &[Partial], cfg: &NoteConfig) -> &[Note] {
        let run_finder = self.hop_counter % cfg.finder_every.max(1) == 0;
        self.hop_counter = self.hop_counter.wrapping_add(1);
        if !run_finder {
            return self.coast_hop();
        }
        let dt = self.hop_s;
        let nyq = 0.5 * self.sample_rate;
        let gate = cfg.pitch_gate_cents.max(1e-3);
        let tmax = cfg.timbre_max_db.max(1e-3);
        let every = cfg.finder_every.max(1);
        let coast_n = finder_hops(cfg.coast_ms, dt, every);
        let fade_n = finder_hops(cfg.fade_ms, dt, every);

        // ── 1. Series and their profiles ───────────────────────────────────
        let ns = {
            let found = self.finder.find(partials, cfg);
            let n = found.len().min(MAX_NOTES);
            self.series[..n].copy_from_slice(&found[..n]);
            n
        };
        for s in 0..ns {
            self.sprof[s] = series_profile(&self.series[s], partials);
        }

        // ── 2. Predict ─────────────────────────────────────────────────────
        let nn = self.n_notes;
        for sl in self.notes[..nn].iter_mut() {
            sl.pred = sl.kf.predict(dt);
        }

        let mut note_match = [NONE; MAX_NOTES];
        let mut series_match = [NONE; MAX_NOTES];

        // ── 3. Membership overlap ──────────────────────────────────────────
        if nn > 0 && ns > 0 {
            for n in 0..nn {
                let sl = &self.notes[n];
                for h in 0..MAX_NOTE_HARMONICS {
                    self.table.insert(sl.note.members[h], n as u8, sl.mem_pow[h]);
                }
            }
            let mut cost: CostMatrix = [[INF; MAX_NOTES]; MAX_NOTES];
            let mut ov: CostMatrix = [[0.0; MAX_NOTES]; MAX_NOTES];
            for s in 0..ns {
                for &m in self.series[s].members.iter().filter(|&&m| m != 0) {
                    let key = partials[m as usize - 1].id.wrapping_add(1);
                    self.table.lookup(key, |o, pow| ov[o][s] += pow);
                }
            }
            for n in 0..nn {
                let need = MEMBER_FRACTION * self.notes[n].total_pow;
                for s in 0..ns {
                    // A legato step (f0 outside the pitch gate) is a new note even when the
                    // partial tracker hands the old note's coincident partials to the new one.
                    if ov[n][s] > 0.0
                        && ov[n][s] >= need
                        && within_gate(self.series[s].f0_hz, self.notes[n].pred, gate)
                    {
                        cost[n][s] = -ov[n][s]; // larger overlap first
                    }
                }
            }
            greedy(&cost, nn, ns, &mut note_match, &mut series_match);
            self.table.clear();
        }

        // ── 4. Pitch and timbre ────────────────────────────────────────────
        if nn > 0 && ns > 0 {
            let mut cost: CostMatrix = [[INF; MAX_NOTES]; MAX_NOTES];
            let mut any = false;
            for n in 0..nn {
                if note_match[n] != NONE {
                    continue;
                }
                for s in 0..ns {
                    if series_match[s] != NONE {
                        continue;
                    }
                    let c = link_cost(
                        self.series[s].f0_hz,
                        self.notes[n].pred,
                        &self.sprof[s],
                        &self.notes[n].note.profile,
                        gate,
                        tmax,
                    );
                    if c < INF {
                        cost[n][s] = c;
                        any = true;
                    }
                }
            }
            if any {
                greedy(&cost, nn, ns, &mut note_match, &mut series_match);
            }
        }

        // ── 5. Update matched notes, age the others ────────────────────────
        let alpha = if cfg.profile_tau_s > 0.0 { 1.0 - (-dt / cfg.profile_tau_s).exp() } else { 1.0 };
        let mut remove = [false; MAX_NOTES];
        for n in 0..nn {
            let sl = &mut self.notes[n];
            sl.note.age = sl.note.age.saturating_add(1);
            let s = note_match[n];
            if s != NONE {
                let (series, sprof) = (&self.series[s as usize], &self.sprof[s as usize]);
                sl.kf.update(series.f0_hz.clamp(0.5, nyq), dt);
                sl.note.f0_hz = sl.kf.freq().clamp(0.0, nyq);
                sl.f0_matched = sl.note.f0_hz;
                set_members(sl, series, partials);
                sl.note.harmonic_count = series.count;
                sl.score = series.score;
                for b in 0..NOTE_PROFILE_LEN {
                    let v = sprof[b];
                    if v <= PROFILE_ABSENT_DB {
                        continue;
                    }
                    let p = sl.note.profile[b];
                    sl.note.profile[b] = if p <= PROFILE_ABSENT_DB { v } else { p + alpha * (v - p) };
                }
                sl.state_hops = 0;
                sl.note.state = state_for_age(sl.note.age, fade_n);
            } else {
                // Unmatched: hold the level and the f0 it had when last matched (`pred` still
                // gates linking, but is not shown: the rate would carry the note off its pitch).
                sl.note.f0_hz = sl.f0_matched;
                sl.note.harmonic_count = 0;
                if !(sl.pred.is_finite() && sl.pred > 0.0 && sl.pred < nyq) {
                    remove[n] = true;
                    continue;
                }
                match sl.note.state {
                    PartialState::Born | PartialState::Active => {
                        if coast_n > 0 {
                            sl.note.state = PartialState::Coasting;
                            sl.state_hops = 1;
                        } else if fade_n > 0 {
                            sl.note.state = PartialState::Dying;
                            sl.state_hops = 1;
                        } else {
                            remove[n] = true;
                        }
                    }
                    PartialState::Coasting => {
                        sl.state_hops += 1;
                        if sl.state_hops > coast_n {
                            if fade_n > 0 {
                                sl.note.state = PartialState::Dying;
                                sl.state_hops = 1;
                            } else {
                                remove[n] = true;
                            }
                        }
                    }
                    PartialState::Dying => {
                        sl.state_hops += 1;
                        if sl.state_hops > fade_n {
                            remove[n] = true;
                        }
                    }
                }
            }
        }
        // Series whose power is mostly the partials of notes that matched this hop are ghosts.
        let mut ghost = [false; MAX_NOTES];
        if ns > 0 && nn > 0 {
            for n in 0..nn {
                if note_match[n] != NONE {
                    let sl = &self.notes[n];
                    for h in 0..MAX_NOTE_HARMONICS {
                        self.table.insert(sl.note.members[h], n as u8, 0.0);
                    }
                }
            }
            for s in 0..ns {
                if series_match[s] != NONE {
                    continue;
                }
                let (mut tot, mut shared) = (0.0f32, 0.0f32);
                for &m in self.series[s].members.iter().filter(|&&m| m != 0) {
                    let p = &partials[m as usize - 1];
                    let pow = p.amp * p.amp;
                    tot += pow;
                    if self.table.lookup(p.id.wrapping_add(1), |_, _| {}) {
                        shared += pow;
                    }
                }
                ghost[s] = shared >= GHOST_FRACTION * tot;
            }
            self.table.clear();
        }
        // Compact, keeping id order.
        let mut w = 0;
        for r in 0..nn {
            if !remove[r] {
                if w != r {
                    self.notes[w] = self.notes[r];
                }
                w += 1;
            }
        }
        self.n_notes = w;

        // ── 6. Candidates and births ───────────────────────────────────────
        // Births need a series within `birth_range_db` of the loudest series of this hop.
        let mut too_quiet = [false; MAX_NOTES];
        if ns > 0 {
            let mut spow = [0.0f32; MAX_NOTES];
            let mut max_pow = 0.0f32;
            for s in 0..ns {
                for &m in self.series[s].members.iter().filter(|&&m| m != 0) {
                    let a = partials[m as usize - 1].amp;
                    spow[s] += a * a;
                }
                max_pow = max_pow.max(spow[s]);
            }
            let floor = max_pow * 10.0f32.powf(-cfg.birth_range_db.max(0.0) / 10.0);
            for s in 0..ns {
                too_quiet[s] = spow[s] < floor;
            }
        }
        let mut n_next = 0;
        if ns > 0 {
            let mut cost: CostMatrix = [[INF; MAX_NOTES]; MAX_NOTES];
            let mut any = false;
            if self.n_cands > 0 {
                // Seen again = pitch gate and timbre rule, and the candidate's partial ids still
                // carry at least `MEMBER_FRACTION` of its power in the series. (Series made of
                // short-lived junk partials, e.g. while the tracker smears a glide, change ids
                // every hop and so never confirm.)
                for c in 0..self.n_cands {
                    let cd = &self.cands[c];
                    for h in 0..MAX_NOTE_HARMONICS {
                        self.table.insert(cd.members[h], c as u8, cd.mem_pow[h]);
                    }
                }
                let mut ov: CostMatrix = [[0.0; MAX_NOTES]; MAX_NOTES];
                for s in 0..ns {
                    if series_match[s] != NONE || ghost[s] || too_quiet[s] {
                        continue;
                    }
                    for &m in self.series[s].members.iter().filter(|&&m| m != 0) {
                        let key = partials[m as usize - 1].id.wrapping_add(1);
                        self.table.lookup(key, |o, pow| ov[o][s] += pow);
                    }
                }
                self.table.clear();
                for c in 0..self.n_cands {
                    let need = MEMBER_FRACTION * self.cands[c].total_pow;
                    for s in 0..ns {
                        if series_match[s] != NONE
                            || ghost[s]
                            || too_quiet[s]
                            || !(ov[c][s] > 0.0 && ov[c][s] >= need)
                        {
                            continue;
                        }
                        let k = link_cost(
                            self.series[s].f0_hz,
                            self.cands[c].f0,
                            &self.sprof[s],
                            &self.cands[c].profile,
                            gate,
                            tmax,
                        );
                        if k < INF {
                            cost[c][s] = k;
                            any = true;
                        }
                    }
                }
            }
            // `cand_match[c]` = series index, `series_cand[s]` = candidate index.
            let mut cand_match = [NONE; MAX_NOTES];
            let mut series_cand = [NONE; MAX_NOTES];
            if any {
                greedy(&cost, self.n_cands, ns, &mut cand_match, &mut series_cand);
            }
            for s in 0..ns {
                if series_match[s] != NONE || ghost[s] || too_quiet[s] {
                    continue;
                }
                if series_cand[s] != NONE {
                    // Seen on `BIRTH_HOPS` consecutive hops: becomes a note (if there is room).
                    if self.n_notes < MAX_NOTES {
                        self.birth(s, partials, fade_n);
                    }
                } else if n_next < MAX_NOTES {
                    let cd = &mut self.next_cands[n_next];
                    cd.f0 = self.series[s].f0_hz;
                    cd.profile = self.sprof[s];
                    let mut total = 0.0;
                    for h in 0..MAX_NOTE_HARMONICS {
                        let m = self.series[s].members[h];
                        if m == 0 {
                            cd.members[h] = 0;
                            cd.mem_pow[h] = 0.0;
                        } else {
                            let p = &partials[m as usize - 1];
                            cd.members[h] = p.id.wrapping_add(1);
                            cd.mem_pow[h] = (p.amp * p.amp).min(MAX_POWER);
                            total += cd.mem_pow[h];
                        }
                    }
                    cd.total_pow = total;
                    n_next += 1;
                }
            }
        }
        std::mem::swap(&mut self.cands, &mut self.next_cands);
        self.n_cands = n_next;

        self.emit()
    }

    /// A hop without the series finder: every note predicts one hop; a Born or Active note
    /// reports the prediction, a Coasting or Dying one holds its f0; everything else is held
    /// (module doc). A note whose prediction leaves `(0, nyquist)` is
    /// dropped, as in the unmatched case.
    fn coast_hop(&mut self) -> &[Note] {
        let dt = self.hop_s;
        let nyq = 0.5 * self.sample_rate;
        let mut w = 0;
        for r in 0..self.n_notes {
            let mut sl = self.notes[r];
            sl.pred = sl.kf.predict(dt);
            if !(sl.pred.is_finite() && sl.pred > 0.0 && sl.pred < nyq) {
                continue;
            }
            // Born / Active notes report the prediction; Coasting / Dying ones hold their f0.
            if matches!(sl.note.state, PartialState::Born | PartialState::Active) {
                sl.note.f0_hz = sl.pred;
            }
            sl.note.age = sl.note.age.saturating_add(1);
            self.notes[w] = sl;
            w += 1;
        }
        self.n_notes = w;
        self.emit()
    }

    /// Fills `out` from the live notes (level, confidence) and returns it.
    fn emit(&mut self) -> &[Note] {
        // ── 7. Output ──────────────────────────────────────────────────────
        for i in 0..self.n_notes {
            let sl = &mut self.notes[i];
            sl.note.level_db = 10.0 * (sl.total_pow.min(MAX_POWER * MAX_NOTE_HARMONICS as f32) + 1e-12).log10();
            let q = if sl.score > 0.0 { sl.score / (sl.score + 4.0) } else { 0.0 };
            sl.note.confidence = (q * (sl.note.age as f32 / 8.0).min(1.0)).clamp(0.0, 1.0);
            self.out[i] = sl.note;
        }
        self.n_out = self.n_notes;
        &self.out[..self.n_out]
    }

    /// Creates a note from series `s`; its age starts at the hops it has been seen.
    fn birth(&mut self, s: usize, partials: &[Partial], fade_n: u32) {
        let series = self.series[s];
        let mut note = Note::EMPTY;
        note.id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        note.f0_hz = series.f0_hz;
        note.harmonic_count = series.count;
        note.profile = self.sprof[s];
        note.age = BIRTH_HOPS;
        note.state = state_for_age(note.age, fade_n);
        let mut sl = Slot {
            note,
            kf: Kalman2::new(series.f0_hz),
            pred: series.f0_hz,
            mem_pow: [0.0; MAX_NOTE_HARMONICS],
            total_pow: 0.0,
            score: series.score,
            f0_matched: series.f0_hz,
            state_hops: 0,
        };
        set_members(&mut sl, &series, partials);
        self.notes[self.n_notes] = sl;
        self.n_notes += 1;
    }
}

#[inline]
fn hash(key: u32) -> usize {
    (key.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// Finder hops that span `ms` milliseconds: `ceil(ms / 1000 / (hop_s * finder_every))`, at least
/// 1; 0 for `ms <= 0` (no such phase) or a non-finite `ms`.
#[inline]
fn finder_hops(ms: f32, hop_s: f32, finder_every: u32) -> u32 {
    if !(ms > 0.0 && ms.is_finite()) {
        return 0;
    }
    let n = (ms * 1e-3 / (hop_s * finder_every as f32)).ceil();
    (n.min(u16::MAX as f32) as u32).max(1)
}

/// Born while the note is younger than `fade_n + 1` hops (the partial tracker's fade-in
/// length, `fade_n` = the fade time in finder hops), Active after.
#[inline]
fn state_for_age(age: u32, fade_n: u32) -> PartialState {
    if age <= fade_n {
        PartialState::Born
    } else {
        PartialState::Active
    }
}

/// Copies the series' members into the slot as partial id + 1, with their powers.
fn set_members(sl: &mut Slot, series: &Series, partials: &[Partial]) {
    let mut total = 0.0;
    for h in 0..MAX_NOTE_HARMONICS {
        let m = series.members[h];
        if m == 0 {
            sl.note.members[h] = 0;
            sl.mem_pow[h] = 0.0;
        } else {
            let p = &partials[m as usize - 1];
            let pow = (p.amp * p.amp).min(MAX_POWER);
            sl.note.members[h] = p.id.wrapping_add(1);
            sl.mem_pow[h] = pow;
            total += pow;
        }
    }
    sl.total_pow = total;
}

/// Harmonic profile of a series: dB relative to the strongest of h = 1..=16, absent bins
/// `PROFILE_ABSENT_DB`.
fn series_profile(series: &Series, partials: &[Partial]) -> Profile {
    let mut amps = [0.0f32; NOTE_PROFILE_LEN];
    let mut max = 0.0f32;
    for h in 0..NOTE_PROFILE_LEN {
        let m = series.members[h];
        if m != 0 {
            let a = partials[m as usize - 1].amp;
            if a > 0.0 && a.is_finite() {
                amps[h] = a;
                max = max.max(a);
            }
        }
    }
    let mut out = [PROFILE_ABSENT_DB; NOTE_PROFILE_LEN];
    if max > 0.0 {
        // 20·log10(x) = (20 / ln 10)·ln(x)
        const DB_PER_NEPER: f32 = 8.685_89;
        let inv = 1.0 / max;
        for h in 0..NOTE_PROFILE_LEN {
            if amps[h] > 0.0 {
                out[h] = (DB_PER_NEPER * (amps[h] * inv).ln()).clamp(PROFILE_FLOOR_DB, 0.0);
            }
        }
    }
    out
}

/// Mean absolute dB difference over the bins present in both profiles; `fallback` when they
/// share none.
fn profile_distance(a: &Profile, b: &Profile, fallback: f32) -> f32 {
    let (mut sum, mut n) = (0.0f32, 0u32);
    for i in 0..NOTE_PROFILE_LEN {
        if a[i] > PROFILE_ABSENT_DB && b[i] > PROFILE_ABSENT_DB {
            sum += (a[i] - b[i]).abs();
            n += 1;
        }
    }
    if n == 0 {
        fallback
    } else {
        sum / n as f32
    }
}

/// True when `f0` is within `gate` cents of `pred` (both positive and finite).
fn within_gate(f0: f32, pred: f32, gate: f32) -> bool {
    f0 > 0.0 && pred > 0.0 && f0.is_finite() && pred.is_finite() && (1200.0 * (f0 / pred).log2()).abs() <= gate
}

/// Link cost of a series at `f0` to a note (or candidate) predicted at `pred` with `profile`:
/// `cents/gate + dist/tmax`, or `INF` when outside the pitch gate or the timbre limit.
fn link_cost(f0: f32, pred: f32, sprof: &Profile, nprof: &Profile, gate: f32, tmax: f32) -> f32 {
    if !(f0 > 0.0 && pred > 0.0 && f0.is_finite() && pred.is_finite()) {
        return INF;
    }
    let cents = (1200.0 * (f0 / pred).log2()).abs();
    if !(cents <= gate) {
        return INF;
    }
    let dist = profile_distance(sprof, nprof, tmax);
    if !(dist <= tmax) {
        return INF;
    }
    cents / gate + dist / tmax
}

/// Greedy assignment, lowest cost first, over the rows and columns not yet assigned; entries of
/// `INF` are not candidates. Bounded: at most `min(rows, cols)` scans of the matrix.
fn greedy(cost: &CostMatrix, rows: usize, cols: usize, row_match: &mut [u8; MAX_NOTES], col_match: &mut [u8; MAX_NOTES]) {
    loop {
        let (mut best, mut br, mut bc) = (INF, usize::MAX, usize::MAX);
        for r in 0..rows {
            if row_match[r] != NONE {
                continue;
            }
            for c in 0..cols {
                if col_match[c] == NONE && cost[r][c] < best {
                    best = cost[r][c];
                    br = r;
                    bc = c;
                }
            }
        }
        if br == usize::MAX {
            return;
        }
        row_match[br] = bc as u8;
        col_match[bc] = br as u8;
    }
}
