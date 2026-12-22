//! Partial overlay: the causal partial tracker's live tracks drawn over the curve display
//! (outline markers, a scrolling trail strip, a controls row and marker hover).
//!
//! Spec: docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §10 (authoritative),
//! with the x/y mappings of §3 / §3.5 and the scaling rules of §4. Everything here runs on
//! the GUI thread; the audio side only pushes `OverlayFrame`s into the ring.

use nih_plug_egui::egui::{self, pos2, Painter, Pos2, Rect, Stroke};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering::Relaxed;

use super::curve::db_inner_rect;
use super::partial_colors::{oklch_to_color32, partial_color, HueMode};
use super::spectrum_display::db_y;
use super::theme as th;
use crate::bridge::OverlayGuiHandles;
use crate::dsp::note_tracker::harmony::{missing_tones, ChordReading, CHORD_MIN_STRENGTH};
use crate::dsp::note_tracker::memory::{
    evidence_weight, freq_of_midi, midi_of_freq, MEMORY_BINS, MEMORY_MIDI_MAX, MEMORY_MIDI_MIN, TAU_BARS_S, TAU_CENTRE_S, TAU_CHORD_S,
    TAU_KEY_S,
};
use crate::dsp::note_tracker::{
    rank_chords, ChordReadings, ChordStabilizer, KeyReading, KeyTracker, MemoryTaus, NoteMemory, MAX_NOTES,
};
use crate::dsp::partial_tracker::{
    note_tol_from_live, CompactNote, CompactPartial, OverlayFrame, OverlayItem, OverlayNoteFrame, OverlaySource,
    PartialState, TrackerConfig, MAX_TRACKS,
};
use crate::params::StereoLink;

// ─── Persisted settings ──────────────────────────────────────────────────────

/// Overlay toggle, hue, source and dev tune values, saved with the editor state under
/// `"partials_overlay"` (UI spec §10.5). Not host parameters. Missing fields (and a
/// missing key in old saves) fall back to the defaults: overlay off, threshold -60 dB,
/// gate 3 %, coast 2 hops, Mono sidechain. The Notes view layers default to bars on
/// (`show_bars`), note-name line on (`show_note_line`) and harmony readout off
/// (`show_harmony`); a save from before they existed loads those defaults.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PartialsOverlaySettings {
    pub enabled: bool,
    /// 0 = ID hue, 1 = Pitch hue.
    pub hue_mode: u8,
    /// `OverlaySource as u8`.
    pub source: u8,
    /// Peak threshold, dB below the tracker's threshold reference (-100 .. -20). The reference
    /// is release-limited: it rises instantly to the frame's loudest peak and falls at most
    /// `ref_release_db_s` (60 dB/s), so it is not the instantaneous loudest peak. Under
    /// Pruning = Mask it has no effect on tracking (detection runs at the absolute floor and the
    /// SMR rules decide which partials live), but the overlay still derives Calm's evidence
    /// threshold from it.
    pub rel_threshold_db: f32,
    /// Relative frequency gate (0.005 .. 0.1).
    pub gate_rel: f32,
    /// Coast length in hops (0 .. 8).
    pub coast_hops: u32,
    /// Sidechain tracking: 0 = Mono, 1 = Stereo.
    pub sc_mode: u8,
    /// Calm: the note-value denominator of the minimum marker display time
    /// (`1/calm_div` note; one of `CALM_DIVS`). Default 32.
    pub calm_div: u16,
    /// Peak matcher: 0 = Simple (greedy), 1 = Full (Hungarian). A missing field loads as 0.
    pub matcher: u8,
    /// Pruning rule: 0 = Level (threshold), 1 = Mask (Bark signal-to-mask). A missing field
    /// loads as 0.
    pub pruning: u8,
    /// Overlay view: 0 = Partials, 1 = Notes. Any other saved value loads as 0.
    #[serde(deserialize_with = "view_from_saved")]
    pub view: u8,
    /// Notes view `Note tol`: how close (cents) a partial must be to a harmonic of a note's
    /// f0 to count as a member. 10..=60, default 30. A missing field loads as 30.
    pub note_tol_cents: f32,
    /// Notes view layer: the pitch-memory bars (the aurora). A missing field loads as true.
    pub show_bars: bool,
    /// Notes view layer: the note-name line. A missing field loads as true.
    pub show_note_line: bool,
    /// Notes view layer: the chord label and key readout. A missing field loads as false.
    pub show_harmony: bool,
    /// How much of the semitone spacing an aurora bar fills, gradient included
    /// (`BAR_FILL_RANGE`, default 0.8; at 1.0 neighbouring gradients just touch).
    #[serde(deserialize_with = "bar_fill_from_saved")]
    pub bar_fill: f32,
    /// Time constant of the bar memory, seconds (`BAR_DECAY_RANGE`, default 3).
    #[serde(deserialize_with = "bar_decay_from_saved")]
    pub bar_decay_s: f32,
    /// Time constant of the key histogram, seconds (`KEY_WINDOW_RANGE`, default 60).
    #[serde(deserialize_with = "key_window_from_saved")]
    pub key_window_s: f32,
    /// Time constant of the fast "now" memory (the chord accumulator), seconds
    /// (`NOW_WINDOW_RANGE`, default 0.5).
    #[serde(deserialize_with = "now_window_from_saved")]
    pub now_window_s: f32,
    /// Time constant of the bass-weighted centre histogram, seconds (`CENTRE_WINDOW_RANGE`,
    /// default 12): how fast the key readout's centre follows the bass.
    #[serde(deserialize_with = "centre_window_from_saved")]
    pub centre_window_s: f32,
}

/// Allowed range and default of `PartialsOverlaySettings::bar_fill`. At most 1.0, so bars of
/// adjacent semitones never overlap.
pub const BAR_FILL_RANGE: std::ops::RangeInclusive<f32> = 0.3..=1.0;
pub const BAR_FILL_DEFAULT: f32 = 0.8;
/// Allowed range of `bar_decay_s` (the default is `TAU_BARS_S`).
pub const BAR_DECAY_RANGE: std::ops::RangeInclusive<f32> = 1.0..=12.0;
/// Allowed range of `key_window_s` (the default is `TAU_KEY_S`).
pub const KEY_WINDOW_RANGE: std::ops::RangeInclusive<f32> = 10.0..=600.0;
/// Allowed range of `centre_window_s` (the default is `TAU_CENTRE_S`).
pub const CENTRE_WINDOW_RANGE: std::ops::RangeInclusive<f32> = 3.0..=60.0;
/// Allowed range of `now_window_s` (the default is `TAU_CHORD_S`). Below 0.4 s notes of evidence
/// weight 0.5 never reach the chord threshold (`tests/note_memory.rs`, the minimum-window test).
pub const NOW_WINDOW_RANGE: std::ops::RangeInclusive<f32> = 0.4..=2.0;

/// `v` clamped into `range`; `default` for a non-finite `v`.
fn clamp_setting(v: f32, range: &std::ops::RangeInclusive<f32>, default: f32) -> f32 {
    if v.is_finite() { v.clamp(*range.start(), *range.end()) } else { default }
}

/// Serde helpers: a saved value outside its range loads clamped, a non-finite one as the default.
fn bar_fill_from_saved<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(clamp_setting(f32::deserialize(d)?, &BAR_FILL_RANGE, BAR_FILL_DEFAULT))
}
fn bar_decay_from_saved<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(clamp_setting(f32::deserialize(d)?, &BAR_DECAY_RANGE, TAU_BARS_S))
}
fn key_window_from_saved<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(clamp_setting(f32::deserialize(d)?, &KEY_WINDOW_RANGE, TAU_KEY_S))
}
fn centre_window_from_saved<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(clamp_setting(f32::deserialize(d)?, &CENTRE_WINDOW_RANGE, TAU_CENTRE_S))
}
fn now_window_from_saved<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(clamp_setting(f32::deserialize(d)?, &NOW_WINDOW_RANGE, TAU_CHORD_S))
}

/// Serde helper: a saved `view` other than 0 / 1 loads as 0 (Partials).
fn view_from_saved<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok((u8::deserialize(d)? == 1) as u8)
}

impl Default for PartialsOverlaySettings {
    fn default() -> Self {
        let d = TrackerConfig::default();
        Self {
            enabled: false,
            hue_mode: 0,
            source: OverlaySource::Main0 as u8,
            rel_threshold_db: d.rel_threshold_db,
            gate_rel: d.gate_rel,
            coast_hops: d.coast_hops,
            sc_mode: 0,
            calm_div: 32,
            matcher: d.matcher as u8,
            pruning: d.pruning as u8,
            view: 0,
            note_tol_cents: crate::dsp::note_tracker::NoteConfig::default().tol_cents,
            show_bars: true,
            show_note_line: true,
            show_harmony: false,
            bar_fill: BAR_FILL_DEFAULT,
            bar_decay_s: TAU_BARS_S,
            key_window_s: TAU_KEY_S,
            now_window_s: TAU_CHORD_S,
            centre_window_s: TAU_CENTRE_S,
        }
    }
}

/// Calm note values offered by the controls row, shortest first.
pub const CALM_DIVS: [u16; 6] = [128, 64, 32, 16, 8, 4];

/// BPM used when the host reports none (or an implausible value).
const CALM_FALLBACK_BPM: f32 = 120.0;

fn calm_bpm_valid(bpm: f32) -> bool {
    bpm.is_finite() && (20.0..=999.0).contains(&bpm)
}

/// The `CALM_DIVS` entry nearest `calm_div` in log terms (0 counts as 1; first minimum wins).
fn calm_snap(calm_div: u16) -> u16 {
    let target = (calm_div.max(1) as f32).ln();
    let mut best = CALM_DIVS[0];
    let mut best_d = f32::INFINITY;
    for &d in CALM_DIVS.iter() {
        let dist = ((d as f32).ln() - target).abs();
        if dist < best_d {
            best_d = dist;
            best = d;
        }
    }
    best
}

/// Length in seconds of one `1/calm_div` note (a whole note is 4 beats). `calm_div` snaps to
/// the nearest `CALM_DIVS` entry; a bpm that is not finite or outside 20..=999 uses 120.
pub fn calm_seconds(calm_div: u16, bpm: f32) -> f32 {
    let bpm = if calm_bpm_valid(bpm) { bpm } else { CALM_FALLBACK_BPM };
    4.0 * (60.0 / bpm) / calm_snap(calm_div) as f32
}

/// Controls-row text for Calm: `"1/32"` when the host tempo is valid, otherwise the
/// fallback-tempo length in milliseconds (`"62 ms"`).
pub fn calm_label(calm_div: u16, bpm: f32) -> String {
    if calm_bpm_valid(bpm) {
        format!("1/{}", calm_snap(calm_div))
    } else {
        format!("{} ms", (calm_seconds(calm_div, bpm) * 1000.0).round_ties_even() as i64)
    }
}

impl PartialsOverlaySettings {
    pub fn hue(&self) -> HueMode {
        if self.hue_mode == 1 { HueMode::PitchClass } else { HueMode::TrackId }
    }
}

/// The source actually used for a saved `source` in the current sidechain mode. A source
/// the controls row does not offer falls back to the nearest button: `SC R` in Mono
/// sidechain mode becomes `SC` (= `ScL`, which is what Mono publishes on channel 0).
/// Unknown values become `Main0`. UI spec §10.5.
pub fn effective_source(saved: u8, sc_mode: u8) -> OverlaySource {
    let s = OverlaySource::from_u8(saved);
    if s == OverlaySource::ScR && sc_mode != 1 { OverlaySource::ScL } else { s }
}

// ─── Trail history ───────────────────────────────────────────────────────────

/// Upper bound on stored hops (2.5 s at 192 kHz with a 512-point FFT is ~3750).
const MAX_TRAIL_FRAMES: usize = 4096;

/// Position of a track inside a run of consecutive Born (or Dying) frames.
#[derive(Clone, Copy, Default)]
struct Run {
    idx: u16,
    /// Run length; provisional (at least the tracker's default fade) while the run is open.
    len: u16,
}

/// What `TrailRing` needs of a frame type: the format stamp and an id-sorted list of entries
/// that each carry an id and a state (partials for `OverlayFrame`, notes for
/// `OverlayNoteFrame`).
pub trait TrailFrame: Copy {
    const EMPTY: Self;
    fn hop(&self) -> u64;
    fn sample_rate(&self) -> f32;
    fn fft_size(&self) -> u32;
    /// Valid entries (already clamped to the array size).
    fn entries(&self) -> usize;
    /// Clamps the entry count and sorts the entries by id, so `entry_by_id` can bisect.
    fn normalise(&mut self);
    /// (id, state) of entry `i < entries()`.
    fn entry(&self, i: usize) -> (u32, PartialState);
    /// Index of the entry with this id (entries are sorted by id after `normalise`).
    fn find_id(&self, id: u32) -> Option<usize>;
    /// Entry `i < entries()` as a partial-shaped point: id, state and the plotted frequency and
    /// level (a partial's own, or a note's f0 and level), so the trail code is shared.
    fn point(&self, i: usize) -> CompactPartial;
}

impl TrailFrame for OverlayFrame {
    const EMPTY: Self = OverlayFrame::EMPTY;
    fn hop(&self) -> u64 {
        self.hop
    }
    fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
    fn fft_size(&self) -> u32 {
        self.fft_size
    }
    fn entries(&self) -> usize {
        (self.count as usize).min(MAX_TRACKS)
    }
    fn normalise(&mut self) {
        let n = self.entries();
        self.count = n as u16;
        self.tracks[..n].sort_unstable_by_key(|p| p.id);
    }
    fn entry(&self, i: usize) -> (u32, PartialState) {
        (self.tracks[i].id, self.tracks[i].state)
    }
    fn find_id(&self, id: u32) -> Option<usize> {
        self.tracks[..self.entries()].binary_search_by_key(&id, |p| p.id).ok()
    }
    fn point(&self, i: usize) -> CompactPartial {
        self.tracks[i]
    }
}

impl TrailFrame for OverlayNoteFrame {
    const EMPTY: Self = OverlayNoteFrame::EMPTY;
    fn hop(&self) -> u64 {
        self.hop
    }
    fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
    fn fft_size(&self) -> u32 {
        self.fft_size
    }
    fn entries(&self) -> usize {
        (self.count as usize).min(MAX_NOTES)
    }
    fn normalise(&mut self) {
        let n = self.entries();
        self.count = n as u16;
        self.notes[..n].sort_unstable_by_key(|p| p.id);
    }
    fn entry(&self, i: usize) -> (u32, PartialState) {
        (self.notes[i].id, self.notes[i].state)
    }
    fn find_id(&self, id: u32) -> Option<usize> {
        self.notes[..self.entries()].binary_search_by_key(&id, |p| p.id).ok()
    }
    fn point(&self, i: usize) -> CompactPartial {
        let n = &self.notes[i];
        CompactPartial { id: n.id, freq_hz: n.f0_hz, amp_db: n.level_db, state: n.state }
    }
}

/// GUI-side ring of recent overlay frames for the trail strip (UI spec §10.2). `N` is the
/// frame's entry capacity (`MAX_TRACKS` for partial frames, `MAX_NOTES` for note frames).
///
/// Storage is sized for the trail span at the current sample rate and FFT size and only
/// grows when a format with more hops per span arrives (which clears the trail anyway).
/// In steady state `push` never allocates. Each stored frame has its entries sorted by id
/// so consecutive frames join in one linear pass.
pub struct TrailRing<F: TrailFrame, const N: usize> {
    frames: Vec<F>,
    runs: Vec<[Run; N]>,
    /// Active ring size (`<= frames.len()`).
    cap: usize,
    /// Ring index of the oldest frame.
    head: usize,
    len: usize,
    span_s: f32,
}

/// The partial trail.
pub type TrailHistory = TrailRing<OverlayFrame, MAX_TRACKS>;
/// The note trail (Notes view): the same ring over `OverlayNoteFrame`s, one line per note.
pub type NoteTrail = TrailRing<OverlayNoteFrame, MAX_NOTES>;

impl<F: TrailFrame, const N: usize> Default for TrailRing<F, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F: TrailFrame, const N: usize> TrailRing<F, N> {
    /// Span `theme::PARTIAL_TRAIL_SPAN_S`. Storage is allocated by the first `push`.
    pub fn new() -> Self {
        Self {
            frames: Vec::new(),
            runs: Vec::new(),
            cap: 0,
            head: 0,
            len: 0,
            span_s: th::PARTIAL_TRAIL_SPAN_S,
        }
    }

    /// Number of frames the storage holds (for tests: constant in steady state).
    pub fn capacity(&self) -> usize {
        self.frames.len()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Drops all history; the strip refills from the next pushed hop.
    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    /// The newest frame.
    pub fn latest(&self) -> Option<&F> {
        if self.len == 0 { None } else { Some(&self.frames[self.slot(self.len - 1)]) }
    }

    /// Frames no older than `span_s` relative to the newest, oldest first.
    pub fn frames_within(&self, span_s: f32) -> impl Iterator<Item = &F> + '_ {
        let latest = self.latest().map(|f| f.hop()).unwrap_or(0);
        (0..self.len)
            .map(move |i| &self.frames[self.slot(i)])
            .filter(move |f| age_s(*f, latest) <= span_s)
    }

    /// Appends one hop. Clears first when the FFT size or sample rate changed, or when the
    /// hop counter did not advance (frames from a different counter). Never allocates
    /// unless the trail is empty and the new format needs more storage.
    pub fn push(&mut self, f: &F) {
        if let Some(last) = self.latest() {
            if last.fft_size() != f.fft_size() || last.sample_rate() != f.sample_rate() || f.hop() <= last.hop() {
                self.clear();
            }
        }
        if self.len == 0 {
            let need = frames_for_span(self.span_s, f.sample_rate(), f.fft_size());
            if self.frames.len() < need {
                self.frames.resize(need, F::EMPTY);
                self.runs.resize(need, [Run::default(); N]);
            }
            self.cap = need;
            self.head = 0;
        }
        let prev = if self.len > 0 { Some(self.slot(self.len - 1)) } else { None };
        let cur = if self.len < self.cap {
            let s = self.slot(self.len);
            self.len += 1;
            s
        } else {
            let s = self.head;
            self.head = (self.head + 1) % self.cap;
            s
        };
        let dst = &mut self.frames[cur];
        *dst = *f;
        dst.normalise();
        self.update_runs(prev, cur);
    }

    #[inline]
    fn slot(&self, i: usize) -> usize {
        (self.head + i) % self.cap.max(1)
    }

    fn find(&self, slot: usize, id: u32) -> Option<usize> {
        self.frames[slot].find_id(id)
    }

    /// Born/Dying run bookkeeping for the alpha ramps (UI spec §10.2): continue runs from
    /// the previous frame, and when a run ends write its final length back over its frames.
    fn update_runs(&mut self, prev: Option<usize>, cur: usize) {
        let fade = TrackerConfig::default().fade_hops.max(1) as u16;
        // A hop gap (frames dropped on a full ring, or a tracker reset) is not
        // "consecutive": runs restart. Runs open in the frame before the gap still end there
        // and are finalised below.
        let consecutive = prev.filter(|&ps| self.frames[ps].hop() + 1 == self.frames[cur].hop());
        let n = self.frames[cur].entries();
        for i in 0..n {
            let (id, state) = self.frames[cur].entry(i);
            let mut run = Run::default();
            if is_ramp(state) {
                if let Some(ps) = consecutive {
                    if let Some(j) = self.find(ps, id) {
                        if self.frames[ps].entry(j).1 == state {
                            run.idx = self.runs[ps][j].idx.saturating_add(1);
                        }
                    }
                }
                run.len = run.idx.saturating_add(1).max(fade);
            }
            self.runs[cur][i] = run;
        }
        let Some(ps) = prev else { return };
        let pn = self.frames[ps].entries();
        for j in 0..pn {
            let (pid, pstate) = self.frames[ps].entry(j);
            if !is_ramp(pstate) {
                continue;
            }
            let continues = consecutive.is_some()
                && self
                    .find(cur, pid)
                    .map(|i| self.frames[cur].entry(i).1 == pstate)
                    .unwrap_or(false);
            if continues {
                continue;
            }
            let run_idx = self.runs[ps][j].idx as usize;
            let final_len = (run_idx + 1) as u16;
            // `prev` sits at ring position len - 2 (the new frame is at len - 1).
            for k in 0..=run_idx {
                let Some(pos) = (self.len as isize - 2 - k as isize).try_into().ok() else { break };
                let s = self.slot(pos);
                match self.find(s, pid) {
                    Some(t) if self.frames[s].entry(t).1 == pstate => self.runs[s][t].len = final_len,
                    _ => break,
                }
            }
        }
    }
}

#[inline]
fn is_ramp(s: PartialState) -> bool {
    matches!(s, PartialState::Born | PartialState::Dying)
}

/// Ring size for `span_s` at this format, with two hops of slack.
fn frames_for_span(span_s: f32, sr: f32, fft_size: u32) -> usize {
    let hop = (fft_size / 4).max(1) as f32;
    let n = (span_s * sr / hop).ceil();
    if n.is_finite() && n > 0.0 { (n as usize + 2).clamp(4, MAX_TRAIL_FRAMES) } else { 4 }
}

/// Age of `f` in seconds relative to hop `latest_hop`: `(latest - hop) * (fft / 4) / sr`.
#[inline]
fn age_s<F: TrailFrame>(f: &F, latest_hop: u64) -> f32 {
    latest_hop.saturating_sub(f.hop()) as f32 * (f.fft_size() / 4).max(1) as f32 / f.sample_rate().max(1.0)
}

/// Born ramps up and Dying ramps down linearly across the run, strictly inside (0, 1);
/// Active and Coasting are full. UI spec §10.2.
#[inline]
fn point_alpha(state: PartialState, run: Run) -> f32 {
    let len = run.len.max(run.idx + 1) as f32;
    match state {
        PartialState::Born => (run.idx as f32 + 1.0) / (len + 1.0),
        PartialState::Dying => (len - run.idx as f32) / (len + 1.0),
        _ => 1.0,
    }
}

// ─── Mapping ─────────────────────────────────────────────────────────────────

/// Axis maximum for a sample rate: `max(nyquist, 20 001)`, as `bin_x` / `freq_to_x_max`.
#[inline]
pub fn axis_max_hz(sample_rate: f32) -> f32 {
    (sample_rate / 2.0).max(20_001.0)
}

/// The §3 log x mapping for a fractional frequency. `None` below 20 Hz, above the axis
/// maximum (`max(nyquist, 20 001)`), or for NaN: markers are omitted there, not pinned.
/// Matches `spectrum_display::bin_x` for the same frequency. UI spec §10.1.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn freq_to_x(freq_hz: f32, rect: Rect, axis_max_hz: f32) -> Option<f32> {
    let max_hz = axis_max_hz.max(20_001.0);
    if !(freq_hz >= 20.0 && freq_hz <= max_hz) {
        return None;
    }
    let t = (freq_hz / 20.0).log10() / (max_hz / 20.0).log10();
    Some(rect.left() + t * rect.width())
}

/// Marker position: x from `freq_to_x` on the full rect, y from `db_y` on the
/// headroom-aware inner rect (no top clamp). `None` when off-axis or below `db_min`.
/// UI spec §10.1.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn marker_pos(p: &CompactPartial, rect: Rect, inner: Rect, axis_max: f32, db_min: f32, db_max: f32) -> Option<Pos2> {
    point_pos(p.freq_hz, p.amp_db, rect, inner, axis_max, db_min, db_max)
}

/// `marker_pos` for a bare (frequency, level): a note's f0 / level or a member partial.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn point_pos(freq_hz: f32, level_db: f32, rect: Rect, inner: Rect, axis_max: f32, db_min: f32, db_max: f32) -> Option<Pos2> {
    if !(level_db >= db_min) {
        return None;
    }
    let x = freq_to_x(freq_hz, rect, axis_max)?;
    Some(pos2(x, db_y(level_db, db_min, db_max, inner)))
}

/// Fills `out` (cleared first, capacity reused) with the drawn markers of `markers`
/// (Calm-filtered, held ones included) that land on the axes. The partial carries the
/// drawn (smoothed) frequency and level. UI spec §10.1, §10.4.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_markers(
    rect: Rect,
    markers: &CalmMarkers,
    db_min: f32,
    db_max: f32,
    scale: f32,
    out: &mut Vec<(Pos2, CompactPartial)>,
) {
    out.clear();
    let Some(sr) = markers.sample_rate() else { return };
    let inner = db_inner_rect(rect, scale);
    let axis_max = axis_max_hz(sr);
    for m in markers.visible() {
        if let Some(pos) = marker_pos(&m.partial, rect, inner, axis_max, db_min, db_max) {
            out.push((pos, m.partial));
        }
    }
}

// ─── Calm filter ─────────────────────────────────────────────────────────────

/// A marker as drawn by `CalmMarkers`: smoothed frequency and level, the newest id and
/// state, and an opacity (1 while live or held, then fading to 0).
#[derive(Clone, Copy, Debug)]
pub struct DrawnMarker {
    pub partial: CompactPartial,
    pub alpha: f32,
}

/// A note as drawn by `CalmMarkers::visible_notes`: the newest `CompactNote` (id, state,
/// confidence, harmonic count and member partials of the newest hop) with `f0_hz` and
/// `level_db` replaced by the smoothed values, and an opacity (1 while live or held, then
/// fading to 0). Members are NOT smoothed or held: for a held note they are the last seen.
/// `live` is true while the note is in the newest frame, false once it is only held / fading
/// (its members are then stale and must not be drawn).
#[derive(Clone, Copy, Debug)]
pub struct DrawnNote {
    pub note: CompactNote,
    pub alpha: f32,
    pub live: bool,
}

/// The tracker's base threshold for a frame: the loudest partial's level plus
/// `rel_threshold_db`, floored at -100 dBFS + 4 dB. An empty frame gives -96 dBFS.
pub fn frame_threshold_db(f: &OverlayFrame, rel_threshold_db: f32) -> f32 {
    let mut max_db = f32::NEG_INFINITY;
    for p in &f.tracks[..(f.count as usize).min(MAX_TRACKS)] {
        if p.amp_db.is_finite() && p.amp_db > max_db {
            max_db = p.amp_db;
        }
    }
    threshold_from_max(max_db, rel_threshold_db)
}

/// Calm's threshold for a note frame. A note frame carries only the member partials of its
/// notes (non-member partials are not sent), so the loudest MEMBER level over all notes stands
/// in for the loudest partial: same formula as `frame_threshold_db` (`max + rel_threshold_db`,
/// floored at -96 dBFS; no members gives -96 dBFS). In tonal material the loudest partial
/// belongs to a note, and a note's `level_db` (a power sum of its members) is at or above its
/// loudest member, so notes get full or near-full evidence weight at the same threshold.
pub fn note_frame_threshold_db(f: &OverlayNoteFrame, rel_threshold_db: f32) -> f32 {
    let mut max_db = f32::NEG_INFINITY;
    for n in &f.notes[..(f.count as usize).min(MAX_NOTES)] {
        for &(freq, amp_db) in n.members.iter() {
            if freq > 0.0 && amp_db.is_finite() && amp_db > max_db {
                max_db = amp_db;
            }
        }
    }
    threshold_from_max(max_db, rel_threshold_db)
}

fn threshold_from_max(max_db: f32, rel_threshold_db: f32) -> f32 {
    const FLOOR_DB: f32 = -100.0 + 4.0;
    if max_db == f32::NEG_INFINITY {
        return FLOOR_DB;
    }
    (max_db + rel_threshold_db).max(FLOOR_DB)
}

/// One track's calm state. `x` / `dx` are the 1-euro filter outputs and filtered
/// derivatives for `[log2(freq_hz), level_db]`.
#[derive(Clone, Copy)]
struct CalmEntry<T: Copy> {
    id: u32,
    /// Newest item (id, state, ...); its frequency / level fields are unused (see `x`).
    item: T,
    x: [f32; 2],
    dx: [f32; 2],
    /// The last `PARTIAL_CALM_MEDIAN_HOPS` samples of `log2(freq_hz)` (circular; the median of
    /// the filled part feeds the frequency filter, levels are not medianed).
    ring: [f32; th::PARTIAL_CALM_MEDIAN_HOPS],
    /// Filled slots of `ring`.
    ring_len: u8,
    /// Next slot of `ring` to write.
    ring_pos: u8,
    /// Weighted seconds of evidence collected.
    evidence: f32,
    /// Sticky: set once `evidence` reaches the calm time.
    drawn: bool,
    /// Seconds since the id vanished (held entries only).
    held_s: f32,
    /// Alpha the entry had when a take-over gave it to a new id (1.0 if never taken over, and
    /// always 1.0 in a core without `fade_s`).
    relight_from: f32,
    /// Seconds since that take-over (advances while live; only matters while `relight_from < 1`).
    relight_t: f32,
    /// Alpha the entry was drawn with when it went from live to held (notes only; 1.0 otherwise
    /// and after a take-over), so a note that vanishes while still relighting starts its fade
    /// from that alpha instead of popping up to 1.
    held_from: f32,
    /// Scratch flag for the current push.
    seen: bool,
}

/// One input of a push: the id the filter is keyed by, the frequency and level it smooths,
/// and the item kept as the newest.
#[derive(Clone, Copy)]
struct CalmInput<T: Copy> {
    id: u32,
    freq_hz: f32,
    level_db: f32,
    item: T,
}

impl<T: Copy> CalmEntry<T> {
    /// Adds a `log2(freq)` sample to the ring (overwriting the oldest once full).
    fn ring_push(&mut self, v: f32) {
        self.ring[self.ring_pos as usize] = v;
        self.ring_pos = ((self.ring_pos as usize + 1) % th::PARTIAL_CALM_MEDIAN_HOPS) as u8;
        self.ring_len = (self.ring_len + 1).min(th::PARTIAL_CALM_MEDIAN_HOPS as u8);
    }
}

/// Median of the first `len` values of `ring`: a single value passes unchanged, an even count
/// takes the lower-middle value. Insertion sort on a stack copy, no allocation. `len` is
/// clamped to `1..=ring.len()`.
fn median_of(ring: &[f32; th::PARTIAL_CALM_MEDIAN_HOPS], len: u8) -> f32 {
    let n = (len as usize).clamp(1, th::PARTIAL_CALM_MEDIAN_HOPS);
    let mut v = *ring;
    for i in 1..n {
        let x = v[i];
        let mut j = i;
        while j > 0 && v[j - 1] > x {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
    v[(n - 1) / 2]
}

/// One step of a 1-euro filter: derivative `dx = (raw - x)/dt` low-passed with `a_d`,
/// cutoff `fc_min + beta * |dx|`, output one-pole with `a = 1 / (1 + 1/(2 pi fc dt))`.
fn one_euro_step(x: &mut f32, dx: &mut f32, raw: f32, dt: f32, a_d: f32, fc_min: f32, beta: f32) {
    let d = (raw - *x) / dt;
    *dx += a_d * (d - *dx);
    let fc = fc_min + beta * dx.abs();
    let a = 1.0 / (1.0 + 1.0 / (std::f32::consts::TAU * fc * dt));
    *x += a * (raw - *x);
}

/// Evidence weight for a partial `db_above` dB over the tracker threshold.
/// The pure function lives in `dsp::note_tracker` (the pitch hub uses it too); the theme
/// constants `PARTIAL_CALM_W_MIN` / `PARTIAL_CALM_W_FULL_DB` are its parameters.
fn calm_weight(db_above: f32) -> f32 {
    evidence_weight(db_above)
}

/// The Calm filter proper, generic over the item kept per id (`CompactPartial` for partials,
/// `CompactNote` for notes), so partials and notes run the very same evidence, glide, hold,
/// fade and take-over maths. `cap` bounds every list (`MAX_TRACKS` / `MAX_NOTES`).
struct CalmCore<T: Copy> {
    /// Ids present in the newest frame, sorted by id.
    live: Vec<CalmEntry<T>>,
    next: Vec<CalmEntry<T>>,
    /// Drawn ids that vanished and are holding / fading (unordered).
    held: Vec<CalmEntry<T>>,
    /// Scratch: this frame's ids not yet known.
    fresh: Vec<CalmInput<T>>,
    /// (hop, sample_rate, fft_size) of the newest frame.
    meta: Option<(u64, f32, u32)>,
    calm_s: f32,
    cap: usize,
    /// `None`: a vanished entry holds for `calm_s`, then fades over another `calm_s` (partials).
    /// `Some(s)`: it fades linearly from alpha 1 to 0 over `s` seconds, and a take-over relights
    /// it from its faded alpha over `PARTIAL_NOTE_RELIGHT_S` (notes).
    fade_s: Option<f32>,
}

impl<T: Copy> CalmCore<T> {
    fn new(cap: usize, fade_s: Option<f32>) -> Self {
        Self {
            live: Vec::with_capacity(cap),
            next: Vec::with_capacity(cap),
            held: Vec::with_capacity(cap),
            fresh: Vec::with_capacity(cap),
            meta: None,
            calm_s: 0.0,
            cap,
            fade_s,
        }
    }

    fn clear(&mut self) {
        self.live.clear();
        self.held.clear();
        self.meta = None;
    }

    /// Steps every track by one hop. Inputs with a non-positive or non-finite frequency or a
    /// non-finite level are skipped. Never allocates (lists are sized for `cap` entries and
    /// bounded by it).
    fn push(
        &mut self,
        hop: u64,
        sample_rate: f32,
        fft_size: u32,
        calm_s: f32,
        threshold_db: f32,
        inputs: impl Iterator<Item = CalmInput<T>>,
    ) {
        let continues = self
            .meta
            .is_some_and(|(h, sr, fft)| sr == sample_rate && fft == fft_size && hop == h.wrapping_add(1));
        if !continues {
            self.live.clear();
            self.held.clear();
        }
        self.meta = Some((hop, sample_rate, fft_size));
        let calm_s = if calm_s.is_finite() { calm_s.max(1e-3) } else { 0.0625 };
        self.calm_s = calm_s;
        let dt = (fft_size / 4).max(1) as f32 / sample_rate.max(1.0);
        let fc_min = 3.0 / (std::f32::consts::TAU * calm_s);
        let a_d = 1.0 / (1.0 + 1.0 / (std::f32::consts::TAU * th::PARTIAL_CALM_DCUTOFF_HZ * dt));

        // Held entries age; the expired ones go.
        for e in self.held.iter_mut() {
            e.held_s += dt;
        }
        let keep_s = self.fade_s.unwrap_or(2.0 * calm_s);
        self.held.retain(|e| e.held_s < keep_s);

        // Update ids we already track; collect the rest.
        for e in self.live.iter_mut() {
            e.seen = false;
        }
        self.fresh.clear();
        for p in inputs {
            if !(p.freq_hz > 0.0 && p.freq_hz.is_finite() && p.level_db.is_finite()) {
                continue;
            }
            match self.live.binary_search_by_key(&p.id, |e| e.id) {
                Ok(i) => {
                    let e = &mut self.live[i];
                    if e.seen {
                        continue; // duplicate id in one frame
                    }
                    e.seen = true;
                    e.relight_t += dt;
                    e.ring_push(p.freq_hz.log2());
                    let raw = median_of(&e.ring, e.ring_len);
                    one_euro_step(&mut e.x[0], &mut e.dx[0], raw, dt, a_d, fc_min, th::PARTIAL_CALM_BETA_OCT);
                    one_euro_step(&mut e.x[1], &mut e.dx[1], p.level_db, dt, a_d, fc_min, th::PARTIAL_CALM_BETA_DB);
                    e.evidence += dt * calm_weight(p.level_db - threshold_db);
                    if e.evidence >= calm_s {
                        e.drawn = true;
                    }
                    e.item = p.item;
                }
                Err(_) => {
                    if self.fresh.len() < self.cap {
                        self.fresh.push(p);
                    }
                }
            }
        }

        // Ids that vanished: drawn ones start holding, undrawn ones go at once.
        self.next.clear();
        for e in self.live.iter() {
            if e.seen {
                self.next.push(*e);
            } else if e.drawn && self.held.len() < self.cap {
                let mut h = *e;
                h.held_s = dt;
                h.held_from = if self.fade_s.is_some() { Self::live_alpha(e) } else { 1.0 };
                self.held.push(h);
            }
        }

        // New ids: take over the nearest held marker within range, else start fresh.
        for p in self.fresh.iter() {
            let lf = p.freq_hz.log2();
            let mut best: Option<(usize, f32)> = None;
            for (i, h) in self.held.iter().enumerate() {
                let cents = (h.x[0] - lf).abs() * 1200.0;
                if cents <= th::PARTIAL_CALM_TAKEOVER_CENTS && best.map_or(true, |(_, c)| cents < c) {
                    best = Some((i, cents));
                }
            }
            if self.next.len() >= self.cap {
                break;
            }
            let e = match best {
                Some((i, _)) => {
                    let mut h = self.held.swap_remove(i);
                    h.id = p.id;
                    h.item = p.item;
                    // The ring travels with the entry; the new id's first sample joins it.
                    h.ring_push(lf);
                    if self.fade_s.is_some() {
                        // Relight from the alpha the held entry has now, not from 1.
                        h.relight_from = Self::held_alpha(&h, calm_s, self.fade_s);
                        h.relight_t = 0.0;
                    }
                    h.held_s = 0.0;
                    h.held_from = 1.0;
                    h.seen = true;
                    h
                }
                None => {
                    let w = calm_weight(p.level_db - threshold_db);
                    let evidence = dt * w;
                    CalmEntry {
                        id: p.id,
                        item: p.item,
                        x: [lf, p.level_db],
                        dx: [0.0, 0.0],
                        ring: [lf; th::PARTIAL_CALM_MEDIAN_HOPS],
                        ring_len: 1,
                        ring_pos: 1,
                        evidence,
                        drawn: evidence >= calm_s,
                        held_s: 0.0,
                        relight_from: 1.0,
                        relight_t: 0.0,
                        held_from: 1.0,
                        seen: true,
                    }
                }
            };
            self.next.push(e);
        }
        self.next.sort_unstable_by_key(|e| e.id);
        std::mem::swap(&mut self.live, &mut self.next);
    }

    /// Alpha of a live entry: 1, or the relight ramp from `relight_from` after a take-over.
    fn live_alpha(e: &CalmEntry<T>) -> f32 {
        let k = (e.relight_t / th::PARTIAL_NOTE_RELIGHT_S).min(1.0);
        e.relight_from + (1.0 - e.relight_from) * k
    }

    /// Alpha of a held entry: `held_from * (1 - held_s / fade)` with a fade time, else alpha 1
    /// while `held < calm`, then fading linearly to 0 over another `calm`. May be <= 0 (expired).
    fn held_alpha(e: &CalmEntry<T>, calm_s: f32, fade_s: Option<f32>) -> f32 {
        let a = match fade_s {
            Some(s) => e.held_from * (1.0 - e.held_s / s),
            None if e.held_s < calm_s => 1.0,
            None => 1.0 - (e.held_s - calm_s) / calm_s,
        };
        a.min(1.0)
    }

    /// The entries to draw with their alpha and whether they are live (in the newest frame):
    /// live ones with enough evidence (alpha 1, or relighting after a take-over), then held
    /// ones (see `held_alpha`).
    fn visible(&self) -> impl Iterator<Item = (&CalmEntry<T>, f32, bool)> + '_ {
        let (calm_s, fade_s) = (self.calm_s, self.fade_s);
        let live = self.live.iter().filter(|e| e.drawn).map(|e| (e, Self::live_alpha(e), true));
        let held = self.held.iter().filter_map(move |e| {
            let alpha = Self::held_alpha(e, calm_s, fade_s);
            (alpha > 0.0).then(|| (e, alpha, false))
        });
        live.chain(held)
    }
}

/// GUI-side adaptive display filter (design §4.2): a 1-euro glide per track id, evidence
/// before a marker is shown, hold then fade when an id vanishes, and take-over of a held
/// marker by a new id within `PARTIAL_CALM_TAKEOVER_CENTS`. A hop gap or a sample-rate /
/// FFT-size change clears everything. Display only: the tracker, `ctx.partials` and the
/// trail never see these values.
///
/// One instance filters either partial frames (`push` / `visible`) or note frames
/// (`push_notes` / `visible_notes`), keyed by partial id or note id; both run the same
/// `CalmCore`. An instance is fed one kind at a time (the overlay clears it on a view switch).
pub struct CalmMarkers {
    partials: CalmCore<CompactPartial>,
    notes: CalmCore<CompactNote>,
}

impl Default for CalmMarkers {
    fn default() -> Self {
        Self::new()
    }
}

impl CalmMarkers {
    pub fn new() -> Self {
        Self { partials: CalmCore::new(MAX_TRACKS, None),
            notes: CalmCore::new(MAX_NOTES, Some(th::PARTIAL_NOTE_FADE_S)),
        }
    }

    pub fn clear(&mut self) {
        self.partials.clear();
        self.notes.clear();
    }

    /// Sample rate of the newest frame, `None` when empty.
    pub fn sample_rate(&self) -> Option<f32> {
        self.partials.meta.or(self.notes.meta).map(|m| m.1)
    }

    /// The hop of the newest frame (for Born/Dying ramp lookups).
    pub fn hop(&self) -> Option<u64> {
        self.partials.meta.or(self.notes.meta).map(|m| m.0)
    }

    /// Steps every track by one hop. `calm_s` is `calm_seconds(..)`; `threshold_db` is the
    /// tracker's base threshold for this frame (see `frame_threshold_db`). Partials with a
    /// non-positive or non-finite frequency or a non-finite level are skipped.
    pub fn push(&mut self, f: &OverlayFrame, calm_s: f32, threshold_db: f32) {
        let n = (f.count as usize).min(MAX_TRACKS);
        let inputs = f.tracks[..n]
            .iter()
            .map(|p| CalmInput { id: p.id, freq_hz: p.freq_hz, level_db: p.amp_db, item: *p });
        self.partials.push(f.hop, f.sample_rate, f.fft_size, calm_s, threshold_db, inputs);
    }

    /// `push` for a note frame: keyed by note id, smoothing `f0_hz` and `level_db`. Same
    /// filter as partials; `threshold_db` from `note_frame_threshold_db`.
    pub fn push_notes(&mut self, f: &OverlayNoteFrame, calm_s: f32, threshold_db: f32) {
        let n = (f.count as usize).min(MAX_NOTES);
        let inputs = f.notes[..n]
            .iter()
            .map(|p| CalmInput { id: p.id, freq_hz: p.f0_hz, level_db: p.level_db, item: *p });
        self.notes.push(f.hop, f.sample_rate, f.fft_size, calm_s, threshold_db, inputs);
    }

    /// The markers to draw: live ones with enough evidence (alpha 1), then held ones
    /// (alpha 1 while `held < calm`, then fading linearly to 0 over another `calm`).
    pub fn visible(&self) -> impl Iterator<Item = DrawnMarker> + '_ {
        self.partials.visible().map(|(e, alpha, _)| DrawnMarker {
            partial: CompactPartial { freq_hz: e.x[0].exp2(), amp_db: e.x[1], ..e.item },
            alpha,
        })
    }

    /// `visible` for notes fed with `push_notes`: a vanished note fades linearly over
    /// `PARTIAL_NOTE_FADE_S` and a take-over relights it over `PARTIAL_NOTE_RELIGHT_S`.
    pub fn visible_notes(&self) -> impl Iterator<Item = DrawnNote> + '_ {
        self.notes.visible().map(|(e, alpha, live)| DrawnNote {
            note: CompactNote { f0_hz: e.x[0].exp2(), level_db: e.x[1], ..e.item },
            alpha,
            live,
        })
    }
}

// ─── Hover ───────────────────────────────────────────────────────────────────

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// One-line marker hover text (UI spec §10.4):
/// `"{freq:.1} Hz · {note}{oct} {cents:+} c · {amp:.1} dBFS · id {id} · {state}"`, nearest
/// equal-tempered semitone with sharps, A4 = 440 Hz, ASCII minus signs.
pub fn format_partial_hover(p: &CompactPartial) -> String {
    format!("{:.1} Hz · {} · {:.1} dBFS · id {} · {}", p.freq_hz, pitch_text(p.freq_hz), p.amp_db, p.id, state_text(p.state))
}

/// One-line note hover text (UI spec §10.8):
/// `"{note}{oct} {cents:+} c · {f0:.1} Hz · {level:.1} dBFS · {n} harmonics · id {id} · {state}"`.
/// Note name, octave and cents come from the same helper as the partial hover; `n` is the
/// note's harmonic count.
pub fn format_note_hover(n: &CompactNote) -> String {
    format!(
        "{} · {:.1} Hz · {:.1} dBFS · {} harmonics · id {} · {}",
        pitch_text(n.f0_hz),
        n.f0_hz,
        n.level_db,
        n.harmonic_count,
        n.id,
        state_text(n.state)
    )
}

/// `"{note}{oct} {cents:+} c"` for the nearest equal-tempered semitone (sharps, A4 = 440 Hz,
/// scientific octave numbering, ASCII minus); `"- c"` for a non-positive or non-finite frequency.
fn pitch_text(freq_hz: f32) -> String {
    if freq_hz.is_finite() && freq_hz > 0.0 {
        let midi = 69.0 + 12.0 * (freq_hz as f64 / 440.0).log2();
        let n = midi.round();
        let cents = ((midi - n) * 100.0).round() as i32;
        let ni = n as i64;
        format!("{}{} {:+} c", NOTE_NAMES[ni.rem_euclid(12) as usize], ni.div_euclid(12) - 1, cents)
    } else {
        "- c".to_string()
    }
}

fn state_text(state: PartialState) -> &'static str {
    match state {
        PartialState::Born => "born",
        PartialState::Active => "active",
        PartialState::Coasting => "coasting",
        PartialState::Dying => "dying",
    }
}

/// Nearest marker within `radius` of `cursor`, if any. UI spec §10.4.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn hit_test_marker(cursor: Pos2, markers: &[(Pos2, CompactPartial)], radius: f32) -> Option<CompactPartial> {
    let r2 = radius * radius;
    let mut best: Option<(f32, CompactPartial)> = None;
    for (pos, p) in markers {
        let d2 = (*pos - cursor).length_sq();
        if d2 <= r2 && best.map_or(true, |(bd, _)| d2 < bd) {
            best = Some((d2, *p));
        }
    }
    best.map(|(_, p)| p)
}

/// Fills `out` (cleared first) with the drawn notes of `calm` (held and fading ones included)
/// whose outline position (f0, level) lands on the axes: the Notes view's hover targets.
/// UI spec §10.8.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_note_markers(
    rect: Rect,
    calm: &CalmMarkers,
    db_min: f32,
    db_max: f32,
    scale: f32,
    out: &mut Vec<(Pos2, CompactNote)>,
) {
    out.clear();
    let Some(sr) = calm.sample_rate() else { return };
    let inner = db_inner_rect(rect, scale);
    let axis_max = axis_max_hz(sr);
    for d in calm.visible_notes() {
        if let Some(pos) = point_pos(d.note.f0_hz, d.note.level_db, rect, inner, axis_max, db_min, db_max) {
            out.push((pos, d.note));
        }
    }
}

/// Nearest note marker within `radius` of `cursor`, if any. UI spec §10.8.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn hit_test_note(cursor: Pos2, markers: &[(Pos2, CompactNote)], radius: f32) -> Option<CompactNote> {
    let r2 = radius * radius;
    let mut best: Option<(f32, CompactNote)> = None;
    for (pos, n) in markers {
        let d2 = (*pos - cursor).length_sq();
        if d2 <= r2 && best.map_or(true, |(bd, _)| d2 < bd) {
            best = Some((d2, *n));
        }
    }
    best.map(|(_, n)| n)
}

/// One-line aurora bar hover text (design §5.6): `"{note}{oct} · {cents:+} c · strength {s:.2}"`
/// (`"{note}{oct} · strength {s:.2}"` without a live note). Note name from `NOTE_NAMES` (sharps),
/// octave `midi / 12 - 1`, cents rounded to whole cents, ASCII minus.
pub fn format_bar_hover(midi: i32, live_cents: Option<f32>, strength: f32) -> String {
    let name = NOTE_NAMES[midi.rem_euclid(12) as usize];
    let oct = midi.div_euclid(12) - 1;
    match live_cents {
        Some(c) if c.is_finite() => format!("{name}{oct} · {:+} c · strength {strength:.2}", c.round() as i32),
        _ => format!("{name}{oct} · strength {strength:.2}"),
    }
}

/// The bar under `cursor`, if any: the bar whose rectangle `[x ± half_w] × [y_centre ±
/// half_len]` contains the cursor, `half_w` being the drawn total half-width (so a hover never
/// reaches over a neighbouring semitone's bar), over the bar's whole length. The cursor must also
/// be inside `rect`. The nearest bar by horizontal distance wins when several qualify. Returns the
/// index into `bars`. Bars the painter skips (`bar_is_drawn`) are never hit. Design §5.6.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn hit_test_bar(cursor: Pos2, bars: &[AuroraBar], rect: Rect) -> Option<usize> {
    if !rect.contains(cursor) {
        return None;
    }
    let mut best: Option<(f32, usize)> = None;
    for (i, b) in bars.iter().enumerate() {
        // Same skip rule as the painter: no hit on a bar that is not drawn.
        if !bar_is_drawn(b) {
            continue;
        }
        let dx = (cursor.x - b.x).abs();
        if dx <= b.half_w && (cursor.y - b.y_centre).abs() <= b.half_len && best.map_or(true, |(bd, _)| dx < bd) {
            best = Some((dx, i));
        }
    }
    best.map(|(_, i)| i)
}

// ─── Painting ────────────────────────────────────────────────────────────────

/// Paints the overlay for `settings.view`: Partials (0) or Notes (1). The other view's buffers
/// are never drawn, so a stale partial buffer cannot show in the Notes view or the reverse.
///
/// Partials: the trail strip (bottom `PARTIAL_TRAIL_FRAC` of `rect`) and one outline marker per
/// drawn (Calm-filtered, possibly held and fading) track of `markers`. Notes: the note trail,
/// one outline per drawn note and a dot per member partial of each live note (§10.8), over the
/// aurora bars of the pitch memory in `layers` (when `settings.show_bars`; `layers.bar_scratch` is
/// the reusable bar buffer). `cursor` is the
/// pointer position (the chord label's hover effects, Harmony layer; `OverlayGui::paint` drops
/// a cursor that is over the controls). Draws no background, border or
/// axis. UI spec §10.1-§10.3, §10.8.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn paint_partial_overlay(
    painter: &Painter,
    rect: Rect,
    trail: &TrailHistory,
    markers: &CalmMarkers,
    note_trail: &NoteTrail,
    note_calm: &CalmMarkers,
    layers: &mut NotesLayers,
    cursor: Option<Pos2>,
    settings: &PartialsOverlaySettings,
    db_min: f32,
    db_max: f32,
) {
    if settings.view == 1 {
        paint_notes_view(painter, rect, note_trail, note_calm, layers, cursor, settings, db_min, db_max);
    } else {
        // The bar and chord label hovers read `bar_scratch` / `chord_label`: they must hold
        // only what was drawn this frame.
        layers.bar_scratch.clear();
        layers.chord_label = None;
        layers.key_hit = None;
        paint_partials_view(painter, rect, trail, markers, settings, db_min, db_max);
    }
}

/// The Partials view: trail strip and Calm-filtered outline markers. UI spec §10.1-§10.3.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn paint_partials_view(
    painter: &Painter,
    rect: Rect,
    trail: &TrailHistory,
    markers: &CalmMarkers,
    settings: &PartialsOverlaySettings,
    db_min: f32,
    db_max: f32,
) {
    let scale = painter.ctx().pixels_per_point();
    let hue = settings.hue();
    paint_trail(painter, rect, trail, hue, db_min, db_max, scale);
    let (Some(hop), Some(sr)) = (markers.hop(), markers.sample_rate()) else { return };
    let inner = db_inner_rect(rect, scale);
    let axis_max = axis_max_hz(sr);
    let radius = th::scaled(th::PARTIAL_MARKER_RADIUS, scale);
    let width = th::scaled_stroke(th::PARTIAL_LINE_WIDTH, scale);
    // Markers share their trail's colour, including the Born/Dying ramp of the newest hop;
    // the final alpha is that ramp times the marker's Calm alpha (1 live, fading once held).
    // Held markers have no id in the newest frame, so they get the Calm alpha alone.
    let newest = trail
        .latest()
        .filter(|l| l.hop == hop && l.sample_rate == sr)
        .map(|_| trail.slot(trail.len - 1));
    for m in markers.visible() {
        let p = m.partial;
        let Some(pos) = marker_pos(&p, rect, inner, axis_max, db_min, db_max) else { continue };
        let ramp = newest
            .and_then(|s| trail.find(s, p.id).map(|i| point_alpha(p.state, trail.runs[s][i])))
            .unwrap_or(1.0);
        let col = partial_color(p.amp_db, db_min, db_max, hue.hue(p.id, p.freq_hz), ramp * m.alpha);
        painter.circle_stroke(pos, radius, Stroke::new(width, col));
    }
}

/// A note outline of the Notes view: position (f0, level), the drawn note (smoothed f0 and
/// level), the final alpha (Born / Dying ramp of the newest hop times the Calm alpha) and
/// whether the note is in the newest frame.
#[derive(Clone, Copy, Debug)]
pub struct NoteOutline {
    pub pos: Pos2,
    pub note: CompactNote,
    pub alpha: f32,
    pub live: bool,
}

/// A member-partial dot of a live note: its position (member frequency, member level) and the
/// owning note's id, drawn f0 and level (for the note's colour) and final alpha.
#[derive(Clone, Copy, Debug)]
pub struct NoteDot {
    pub pos: Pos2,
    pub id: u32,
    pub f0_hz: f32,
    pub level_db: f32,
    pub alpha: f32,
}

/// Everything the Notes view draws, as data: note outlines, member dots and trail segments
/// (one line per note id at f0). There is nothing else: non-member partials are not in it.
#[derive(Clone, Debug, Default)]
pub struct NotePrimitives {
    pub outlines: Vec<NoteOutline>,
    pub dots: Vec<NoteDot>,
    pub trail: Vec<TrailSegment>,
}

/// Collects the Notes view primitives (UI spec §10.8) for the note trail and Calm state.
///
/// An outline per drawn (Calm-filtered, held and fading included) note at (f0, level), under
/// the §10.1 omit rules (off-axis or below `db_min` is omitted). A dot per member partial at
/// its own (frequency, level), skipping absent members (`NOTE_MEMBER_ABSENT`: frequency <= 0
/// or level <= -199 dBFS) and off-axis ones, for LIVE notes only: a held note keeps the member
/// data of its last frame, which is stale, so only its fading outline is drawn. The trail is
/// `trail_segments` over the note trail, decimated to one physical pixel.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_note_primitives(
    rect: Rect,
    trail: &NoteTrail,
    calm: &CalmMarkers,
    db_min: f32,
    db_max: f32,
    scale: f32,
) -> NotePrimitives {
    collect_note_primitives_in(rect, rect, trail, calm, db_min, db_max, scale)
}

/// `collect_note_primitives` with the trail strip laid out in `trail_rect` (the curve area with
/// the note-name line and chord row cut off its bottom) while markers and dots use `rect`.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_note_primitives_in(
    rect: Rect,
    trail_rect: Rect,
    trail: &NoteTrail,
    calm: &CalmMarkers,
    db_min: f32,
    db_max: f32,
    scale: f32,
) -> NotePrimitives {
    let mut out = NotePrimitives::default();
    trail_segments(trail, trail_rect, db_min, 1.0 / scale.max(1e-3), |seg| out.trail.push(seg));
    let (Some(hop), Some(sr)) = (calm.hop(), calm.sample_rate()) else { return out };
    let inner = db_inner_rect(rect, scale);
    let axis_max = axis_max_hz(sr);
    let newest = trail
        .latest()
        .filter(|l| l.hop == hop && l.sample_rate == sr)
        .map(|_| trail.slot(trail.len - 1));
    for d in calm.visible_notes() {
        let n = d.note;
        let ramp = newest
            .and_then(|s| trail.find(s, n.id).map(|i| point_alpha(n.state, trail.runs[s][i])))
            .unwrap_or(1.0);
        let alpha = ramp * d.alpha;
        if let Some(pos) = point_pos(n.f0_hz, n.level_db, rect, inner, axis_max, db_min, db_max) {
            out.outlines.push(NoteOutline { pos, note: n, alpha, live: d.live });
        }
        if !d.live {
            continue;
        }
        for &(freq, amp_db) in n.members.iter() {
            if !(freq > 0.0 && amp_db > -199.0) {
                continue;
            }
            if let Some(pos) = point_pos(freq, amp_db, rect, inner, axis_max, db_min, db_max) {
                out.dots.push(NoteDot { pos, id: n.id, f0_hz: n.f0_hz, level_db: n.level_db, alpha });
            }
        }
    }
    out
}

// ─── Aurora bars (pitch memory) ──────────────────────────────────────────────

/// One aurora bar: a vertical, soft-edged bar at a semitone's x, centred on the y of the
/// semitone's (smoothed) pitch and level.
#[derive(Clone, Copy, Debug)]
pub struct AuroraBar {
    /// The semitone (MIDI note number).
    pub midi: i32,
    /// Semitone centre x.
    pub x: f32,
    /// Vertical centre: the y of the live note's smoothed (f0, level), else of the bin's last level.
    pub y_centre: f32,
    /// Half the bar's length, capped so the bar stays inside the rect.
    pub half_len: f32,
    /// Half the bar's total width, gradient included (`bar_half_width`).
    pub half_w: f32,
    /// Memory strength of the semitone, 0..1.
    pub strength: f32,
    /// Display brightness, `PARTIAL_BAR_BRIGHT_MIN..=1`.
    pub brightness: f32,
    /// Cents of the live note's smoothed f0 from the semitone centre; `None` when no live note.
    pub live_cents: Option<f32>,
    /// Pitch-class hue of the semitone in degrees.
    pub hue_deg: f32,
    /// Level (dBFS) behind the bar's y and colour.
    pub level_db: f32,
}

/// True when the painter draws `b` (and so the hover may hit it): positive finite half-length
/// and half-width at a finite position.
fn bar_is_drawn(b: &AuroraBar) -> bool {
    b.x.is_finite()
        && b.y_centre.is_finite()
        && b.half_len.is_finite()
        && b.half_len > 0.0
        && b.half_w.is_finite()
        && b.half_w > 0.0
}

/// Total half-width (core and gradient) of the aurora bar of semitone `midi`: `bar_fill` (clamped
/// to `BAR_FILL_RANGE`) times half the x distance between adjacent semitones there, measured with
/// `freq_to_x` at `midi - 0.5` and `midi + 0.5`. So neighbouring bars never overlap: at 1.0 their
/// gradients touch, below it a gap of `1 - bar_fill` of the spacing stays. 0 on a rect of no width.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn bar_half_width(midi: i32, rect: Rect, axis_max_hz: f32, bar_fill: f32) -> f32 {
    let x_at = |m: f32| freq_to_x(440.0 * 2f32.powf((m - 69.0) / 12.0), rect, axis_max_hz);
    let spacing_at = |m: f32| Some(x_at(m + 0.5)? - x_at(m - 0.5)?);
    // A semitone with an edge off the axis: on a log axis all are equally wide, so take A4's.
    let spacing = spacing_at(midi as f32).or_else(|| spacing_at(69.0)).unwrap_or(0.0);
    0.5 * spacing * clamp_setting(bar_fill, &BAR_FILL_RANGE, BAR_FILL_DEFAULT)
}

/// Fills `out` (cleared first) with one bar per semitone of `memory` whose strength exceeds
/// `PARTIAL_BAR_S_MIN` and whose frequency is on the axis (`freq_to_x`; the sample rate comes
/// from `calm`, else from the memory). Bars are placed at the semitone centre; the y is that of
/// the live note's smoothed (f0, level) when a live note of `calm` maps to the semitone, else of
/// the bin's last level (`point_pos`, so a level below `db_min` omits the bar). The half-length
/// is `rect.height() * (L0 + L1 * strength) * (0.5 + 0.5 * conf)`, capped to the rect; the
/// half-width is `bar_half_width` for `bar_fill` (a bar without width, on a rect of none, is
/// omitted). At most `MEMORY_BINS` (120) bars.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_aurora_bars(
    rect: Rect,
    memory: &NoteMemory,
    calm: &CalmMarkers,
    db_min: f32,
    db_max: f32,
    scale: f32,
    bar_fill: f32,
    out: &mut Vec<AuroraBar>,
) {
    out.clear();
    let Some(sr) = calm.sample_rate().or_else(|| memory.sample_rate()) else { return };
    let inner = db_inner_rect(rect, scale);
    let axis_max = axis_max_hz(sr);
    // Live notes by semitone: (smoothed f0, smoothed level).
    let mut live = [None::<(f32, f32)>; MEMORY_BINS];
    for d in calm.visible_notes().filter(|d| d.live) {
        if let Some(m) = midi_of_freq(d.note.f0_hz) {
            live[(m - MEMORY_MIDI_MIN) as usize] = Some((d.note.f0_hz, d.note.level_db));
        }
    }
    for i in 0..MEMORY_BINS {
        let midi = MEMORY_MIDI_MIN + i as i32;
        let strength = memory.strength(midi);
        if !(strength > th::PARTIAL_BAR_S_MIN) {
            continue;
        }
        let Some(bin) = memory.bin(midi) else { continue };
        let centre_hz = freq_of_midi(midi);
        let (pos_hz, level_db, live_cents) = match live[i] {
            Some((f0, level)) => (f0, level, Some(1200.0 * (f0 / centre_hz).log2())),
            None => (centre_hz, bin.level_db, None),
        };
        let Some(x) = freq_to_x(centre_hz, rect, axis_max) else { continue };
        let Some(p) = point_pos(pos_hz, level_db, rect, inner, axis_max, db_min, db_max) else { continue };
        let y_centre = p.y.clamp(rect.top(), rect.bottom());
        let conf = if bin.conf.is_finite() { bin.conf.clamp(0.0, 1.0) } else { 0.0 };
        let want = rect.height() * (th::PARTIAL_BAR_L0 + th::PARTIAL_BAR_L1 * strength) * (0.5 + 0.5 * conf);
        let half_len = want.min(y_centre - rect.top()).min(rect.bottom() - y_centre).max(0.0);
        let half_w = bar_half_width(midi, rect, axis_max, bar_fill);
        if !(half_w > 0.0) {
            continue;
        }
        out.push(AuroraBar {
            midi,
            x,
            y_centre,
            half_len,
            half_w,
            strength,
            brightness: th::PARTIAL_BAR_BRIGHT_MIN + (1.0 - th::PARTIAL_BAR_BRIGHT_MIN) * strength,
            live_cents,
            hue_deg: HueMode::PitchClass.hue(0, centre_hz),
            level_db,
        });
    }
}

/// Mesh grid of one aurora bar: vertex columns across the width, vertex rows along the length.
const BAR_COLS: usize = 9;
const BAR_ROWS: usize = 12;

#[inline]
fn smoothstep01(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Horizontal weight at `u` = how far into the falloff (0 at the core edge, 1 at its end):
/// Gaussian-like, exactly 0 at `u = 1`.
fn bar_falloff(u: f32) -> f32 {
    let g = |u: f32| (-4.5 * u * u).exp();
    let edge = g(1.0);
    ((g(u.clamp(0.0, 1.0)) - edge) / (1.0 - edge)).max(0.0)
}

/// Paints `bars` as one `egui::Mesh` each, clipped to `rect`: a grid with per-vertex alpha, a
/// smoothstep from 0 at the tips to full at the centre along the length; across, a flat core of
/// `PARTIAL_BAR_CORE_FRAC` of the bar's `half_w` then a Gaussian-like falloff to zero alpha at
/// `half_w`, narrowing toward the tips (soft rounded ends). The colour is the overlay colour of the bar's
/// level with the bar's pitch-class hue; alpha is the overlay alpha times the bar's brightness.
/// `dim` (indexed by `midi.rem_euclid(12)`) multiplies the alpha by `PARTIAL_BAR_DIM` for classes
/// that are `false`. Draws no background, border or axis.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn paint_aurora_bars(
    painter: &Painter,
    bars: &[AuroraBar],
    rect: Rect,
    db_min: f32,
    db_max: f32,
    dim: Option<&[bool; 12]>,
) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    // Column offsets in units of the half-width: core edge, then Gaussian samples.
    let core = th::PARTIAL_BAR_CORE_FRAC;
    let fall = 1.0 - core;
    let cols: [f32; BAR_COLS] = {
        let at = |f: f32| core + fall * f;
        [-1.0, -at(0.6), -at(0.3), -core, 0.0, core, at(0.3), at(0.6), 1.0]
    };
    for bar in bars {
        if !bar_is_drawn(bar) {
            continue;
        }
        let base = partial_color(bar.level_db, db_min, db_max, bar.hue_deg, 1.0);
        let [r, g, b, a0] = base.to_srgba_unmultiplied();
        let dimmed = dim.map_or(false, |d| !d[bar.midi.rem_euclid(12) as usize]);
        let peak = (a0 as f32 / 255.0) * bar.brightness.clamp(0.0, 1.0) * if dimmed { th::PARTIAL_BAR_DIM } else { 1.0 };
        let mut mesh = egui::Mesh::default();
        mesh.reserve_vertices(BAR_COLS * BAR_ROWS);
        mesh.reserve_triangles((BAR_COLS - 1) * (BAR_ROWS - 1) * 2);
        for row in 0..BAR_ROWS {
            let t = -1.0 + 2.0 * row as f32 / (BAR_ROWS - 1) as f32;
            let v = t.abs();
            let along = smoothstep01(1.0 - v);
            let narrow = (1.0 - v * v).max(0.0).sqrt();
            let y = bar.y_centre + t * bar.half_len;
            for &c in cols.iter() {
                let dx = c * bar.half_w * narrow;
                let u = if c.abs() <= core { 0.0 } else { (c.abs() - core) / fall };
                let alpha = peak * along * bar_falloff(u);
                let col = egui::Color32::from_rgba_unmultiplied(r, g, b, (alpha * 255.0).round().clamp(0.0, 255.0) as u8);
                mesh.colored_vertex(pos2(bar.x + dx, y), col);
            }
        }
        for row in 0..BAR_ROWS - 1 {
            for col in 0..BAR_COLS - 1 {
                let i = (row * BAR_COLS + col) as u32;
                let j = i + BAR_COLS as u32;
                mesh.add_triangle(i, i + 1, j);
                mesh.add_triangle(i + 1, j + 1, j);
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

// ─── Note-name line (pitch memory) ───────────────────────────────────────────

/// Where the Notes view's bottom furniture sits inside the curve area (design §5.5): from the
/// bottom up, the chord row (Harmony layer), the note-name line, then the rest of the curve area
/// for the trail strip. A hidden part has zero height.
#[derive(Clone, Copy, Debug)]
pub struct NoteLineLayout {
    /// The note-name line: ticks, `C{oct}` labels, the names of the sounding notes.
    pub line: Rect,
    /// The chord row, directly under `line` (the chord label of the Harmony layer).
    pub chord_row: Rect,
    /// `rect` with its bottom raised by `line` and `chord_row`: the trail strip keeps
    /// `PARTIAL_TRAIL_FRAC` of this rect.
    pub trail_rect: Rect,
}

/// The stacked layout of the Notes view's bottom rows inside `rect` (the curve area):
/// `chord_row` is the bottom `PARTIAL_CHORD_ROW_PX * scale` (zero when `!show_chord_row`), `line`
/// the `PARTIAL_NOTE_LINE_PX * scale` above it (zero when `!show_note_line`), `trail_rect` the rest.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn note_line_layout(rect: Rect, scale: f32, show_note_line: bool, show_chord_row: bool) -> NoteLineLayout {
    let chord_h = if show_chord_row { th::scaled(th::PARTIAL_CHORD_ROW_PX, scale) } else { 0.0 };
    let line_h = if show_note_line { th::scaled(th::PARTIAL_NOTE_LINE_PX, scale) } else { 0.0 };
    let (l, r) = (rect.left(), rect.right());
    let chord_top = rect.bottom() - chord_h;
    let line_top = chord_top - line_h;
    NoteLineLayout {
        line: Rect::from_min_max(pos2(l, line_top), pos2(r, chord_top)),
        chord_row: Rect::from_min_max(pos2(l, chord_top), pos2(r, rect.bottom())),
        trail_rect: Rect::from_min_max(rect.min, pos2(r, line_top)),
    }
}

/// The `NoteBlock::now` value for a fast-memory strength: the strength itself from
/// `PARTIAL_NOW_MIN` up, else 0 (not playing now).
fn now_strength(chord_strength: f32) -> f32 {
    if chord_strength.is_finite() && chord_strength >= th::PARTIAL_NOW_MIN { chord_strength.min(1.0) } else { 0.0 }
}

/// A sounding note's name block on the note-name line.
#[derive(Clone, Copy, Debug)]
pub struct NoteBlock {
    pub midi: i32,
    /// Block rectangle on the line, centred on the semitone's x (same x as the aurora bar).
    pub rect: Rect,
    /// Pitch-class hue in degrees.
    pub hue_deg: f32,
    /// Memory strength of the semitone, 0..1.
    pub strength: f32,
    /// Pitch-class name without the octave (`NOTE_NAMES`, sharps).
    pub name: &'static str,
    /// Strength of the semitone in the fast "now" memory (`NoteMemory::chord_strength`), or 0
    /// when below `PARTIAL_NOW_MIN`: the note is playing now and gets the brighter outline.
    pub now: f32,
}

/// `C0` ..= `C10` for the labels under the C ticks (index = octave, midi `12 * (oct + 1)`;
/// the memory's C's run from C1 (midi 24) to C10 (midi 132)).
const C_LABELS: [&str; 11] = ["C0", "C1", "C2", "C3", "C4", "C5", "C6", "C7", "C8", "C9", "C10"];

/// The name block of a note at semitone x `x`: `2 * PARTIAL_NOTE_BLOCK_HALF_PX` wide, from just
/// below the C-tick length to the bottom of the note-name line.
fn note_block_rect(layout: &NoteLineLayout, x: f32, scale: f32) -> Rect {
    let half = th::scaled(th::PARTIAL_NOTE_BLOCK_HALF_PX, scale);
    let top = layout.line.top() + th::scaled(th::PARTIAL_NOTE_TICK_C_PX, scale);
    Rect::from_min_max(pos2(x - half, top), pos2(x + half, layout.line.bottom()))
}

/// Fills `out_ticks` with one `(x, is_c)` per semitone whose frequency is on the axis (the same
/// `freq_to_x` mapping as the aurora bars; fixed whatever the notes) and `out_blocks` with one
/// name block per semitone of `memory` whose strength exceeds `PARTIAL_BAR_S_MIN`, in ascending
/// midi order. Both are cleared first; both stay empty when `layout.line` is hidden (zero height).
/// The scale is read back from the line height (`PARTIAL_NOTE_LINE_PX * scale`). Blocks may
/// overlap each other; `resolve_block_overlaps` thins them before painting.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_note_line(
    layout: &NoteLineLayout,
    memory: &NoteMemory,
    rect: Rect,
    sample_rate: f32,
    out_blocks: &mut Vec<NoteBlock>,
    out_ticks: &mut Vec<(f32, bool)>,
) {
    out_blocks.clear();
    out_ticks.clear();
    if !(layout.line.height() > 0.0) {
        return;
    }
    let scale = layout.line.height() / th::PARTIAL_NOTE_LINE_PX;
    let axis_max = axis_max_hz(sample_rate);
    for midi in MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX {
        let freq = freq_of_midi(midi);
        let Some(x) = freq_to_x(freq, rect, axis_max) else { continue };
        out_ticks.push((x, midi.rem_euclid(12) == 0));
        let strength = memory.strength(midi);
        if strength > th::PARTIAL_BAR_S_MIN {
            out_blocks.push(NoteBlock {
                midi,
                rect: note_block_rect(layout, x, scale),
                hue_deg: HueMode::PitchClass.hue(0, freq),
                strength,
                name: NOTE_NAMES[midi.rem_euclid(12) as usize],
                now: now_strength(memory.chord_strength(midi)),
            });
        }
    }
}

/// Thins `blocks` (ascending x) so that no two overlap: of two overlapping neighbours the
/// stronger stays (the earlier one on a tie). In place, no allocation. No memory of earlier
/// frames; the painted line uses `resolve_block_overlaps_with`.
pub fn resolve_block_overlaps(blocks: &mut Vec<NoteBlock>) {
    let mut none = [false; MEMORY_BINS];
    resolve_block_overlaps_with(blocks, &mut none);
}

/// `resolve_block_overlaps` with hysteresis: `shown` holds one flag per semitone bin (index
/// `midi - MEMORY_MIDI_MIN`) for the names shown last frame; an overlapping rival replaces a
/// block that was shown only if its strength exceeds the shown one's by the relative margin
/// `PARTIAL_NOTE_NAME_HYSTERESIS`, so two near-equal neighbours keep their name instead of
/// flipping. Afterwards `shown` flags exactly the blocks that remain. In place, no allocation.
pub fn resolve_block_overlaps_with(blocks: &mut Vec<NoteBlock>, shown: &mut [bool; MEMORY_BINS]) {
    let bin = |b: &NoteBlock| (b.midi - MEMORY_MIDI_MIN) as usize;
    let eff = |b: &NoteBlock, was: &[bool; MEMORY_BINS]| {
        if was.get(bin(b)).copied().unwrap_or(false) {
            b.strength * (1.0 + th::PARTIAL_NOTE_NAME_HYSTERESIS)
        } else {
            b.strength
        }
    };
    let mut kept = 0;
    for i in 0..blocks.len() {
        let b = blocks[i];
        if kept > 0 && b.rect.left() < blocks[kept - 1].rect.right() {
            if eff(&b, shown) > eff(&blocks[kept - 1], shown) {
                blocks[kept - 1] = b;
            }
        } else {
            blocks[kept] = b;
            kept += 1;
        }
    }
    blocks.truncate(kept);
    shown.fill(false);
    for b in blocks.iter() {
        if let Some(f) = shown.get_mut(bin(b)) {
            *f = true;
        }
    }
}

/// Alpha multiplier of a Notes-view trail point at `y`: 1.0 at the strip's top (newest) down to
/// `PARTIAL_TRAIL_AGE_MIN_ALPHA` at its bottom (oldest), linear in `age_frac = (y - strip_top) / strip_h`.
pub fn trail_age_factor(y: f32, strip_top: f32, strip_h: f32) -> f32 {
    let age = if strip_h > 0.0 { ((y - strip_top) / strip_h).clamp(0.0, 1.0) } else { 0.0 };
    1.0 + (th::PARTIAL_TRAIL_AGE_MIN_ALPHA - 1.0) * age
}

/// Paints the note-name line from `collect_note_line` output: ticks (taller on C), a `C{oct}`
/// label under every C tick, then a coloured block with the pitch-class name per sounding note
/// (brightness `0.4 + 0.6 * strength`; a block hides a C label under it). `dim` (indexed by
/// `midi.rem_euclid(12)`) multiplies the alpha of the blocks of classes that are `false` by
/// `PARTIAL_BAR_DIM`; a block with `now > 0` also gets a `PARTIAL_NOW_OUTLINE_PX` rounded outline
/// (inside the block rect, so inside the clip) in its hue at `PARTIAL_NOW_OUTLINE_L` /
/// `PARTIAL_NOW_OUTLINE_C`, alpha `now` clamped to 0.35..=1, dimmed like the block;
/// `missing` are dashed outline blocks (no fill) drawn after the blocks, for
/// the chord hover; the whole line is clipped to `layout.line`. Static strings only; the few text shapes (C labels plus names of blocks) are
/// the only per-frame allocations (plus the dashes of the hover).
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn paint_note_line(
    painter: &Painter,
    layout: &NoteLineLayout,
    blocks: &[NoteBlock],
    ticks: &[(f32, bool)],
    scale: f32,
    dim: Option<&[bool; 12]>,
    missing: &[NoteBlock],
) {
    if !(layout.line.height() > 0.0) {
        return;
    }
    // Everything of the line stays inside it: the lowest and highest names do not overhang the
    // curve area at the axis ends.
    let painter = &painter.with_clip_rect(layout.line);
    let top = layout.line.top();
    let stroke = Stroke::new(th::scaled_stroke(1.0, scale), th::GRID_TEXT);
    let (tick_len, tick_c_len) = (th::scaled(th::PARTIAL_NOTE_TICK_PX, scale), th::scaled(th::PARTIAL_NOTE_TICK_C_PX, scale));
    let label_font = egui::FontId::proportional(th::scaled(th::PARTIAL_NOTE_FONT_PX, scale));
    // Octave of the C at tick k: the ticks run over ascending midi, C ticks are the C's.
    let first_c = (MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX).find(|m| m.rem_euclid(12) == 0).unwrap_or(0);
    let mut c_midi = first_c;
    for &(x, is_c) in ticks {
        painter.line_segment([pos2(x, top), pos2(x, top + if is_c { tick_c_len } else { tick_len })], stroke);
        if is_c {
            let oct = (c_midi / 12 - 1).max(0) as usize;
            if let Some(label) = C_LABELS.get(oct) {
                painter.text(pos2(x, top + tick_c_len), egui::Align2::CENTER_TOP, *label, label_font.clone(), th::GRID_TEXT);
            }
            c_midi += 12;
        }
    }
    let rounding = th::scaled(2.0, scale);
    for b in blocks {
        let k = 0.4 + 0.6 * b.strength.clamp(0.0, 1.0);
        let f = if is_dimmed(dim, b.midi.rem_euclid(12) as usize) { th::PARTIAL_BAR_DIM } else { 1.0 };
        let fill = oklch_to_color32(th::PARTIAL_NOTE_BLOCK_L * k, th::PARTIAL_NOTE_BLOCK_C * k, b.hue_deg, f);
        painter.rect_filled(b.rect, rounding, fill);
        painter.text(b.rect.center(), egui::Align2::CENTER_CENTER, b.name, label_font.clone(), th::PARTIAL_NOTE_BLOCK_TEXT.gamma_multiply(f));
        if b.now > 0.0 {
            let a = b.now.clamp(0.35, 1.0) * f;
            let col = oklch_to_color32(th::PARTIAL_NOW_OUTLINE_L, th::PARTIAL_NOW_OUTLINE_C, b.hue_deg, a);
            painter.rect_stroke(
                b.rect,
                rounding,
                Stroke::new(th::scaled_stroke(th::PARTIAL_NOW_OUTLINE_PX, scale), col),
                egui::StrokeKind::Inside,
            );
        }
    }
    let stroke_w = th::scaled_stroke(1.0, scale);
    let (on, off) = (th::scaled(th::PARTIAL_DASH_ON_PX, scale), th::scaled(th::PARTIAL_DASH_OFF_PX, scale));
    for b in missing {
        let col = oklch_to_color32(th::PARTIAL_CHORD_TEXT_L, th::PARTIAL_CHORD_TEXT_C, b.hue_deg, th::PARTIAL_MISSING_ALPHA);
        let r = b.rect;
        let path = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        painter.extend(egui::Shape::dashed_line(&path, Stroke::new(stroke_w, col), on, off));
        painter.text(r.center(), egui::Align2::CENTER_CENTER, b.name, label_font.clone(), col);
    }
}

/// Whether pitch class `pc` is dimmed under the mask `dim` (`true` entries are the kept classes).
#[inline]
fn is_dimmed(dim: Option<&[bool; 12]>, pc: usize) -> bool {
    dim.map_or(false, |d| !d[pc % 12])
}

/// Pitch class (C = 0) of the nearest semitone of `freq_hz`, `None` for a non-finite or
/// non-positive frequency. Unlike `midi_of_freq` not limited to the memory's range.
fn pitch_class_of_freq(freq_hz: f32) -> Option<usize> {
    if !(freq_hz.is_finite() && freq_hz > 0.0) {
        return None;
    }
    let midi = (69.0 + 12.0 * (freq_hz / 440.0).log2()).round();
    midi.is_finite().then(|| (midi as i64).rem_euclid(12) as usize)
}

// ─── Chord label (Harmony layer) ─────────────────────────────────────────────

/// The chord label of the Harmony layer: the abbreviated quality of the shown chord, centred
/// under the root's name block of the note-name line (design §5.6).
#[derive(Clone, Copy, Debug)]
pub struct ChordLabel {
    /// `Quality::suffix` of the shown chord (empty for a major triad).
    pub text: &'static str,
    /// Centre of the label in the chord row, at the root semitone's x.
    pub pos: Pos2,
    /// Hover target: the label's text rectangle united with the root's name block.
    pub hit: Rect,
    /// The semitone the label sits under: the lowest sounding one of the root's pitch class.
    pub root_midi: i32,
    /// The shown (best) reading.
    pub reading: ChordReading,
}

/// The chord label for the best shown chord of `layers.chord`, or `None` when the layout has no
/// chord row (Harmony layer off), no chord is shown, or the root has no sounding semitone
/// (`strength > PARTIAL_BAR_S_MIN`) on the axis. The label sits under the **lowest** such
/// semitone of the root's pitch class, centred on its note-line block (same x as the bar). The
/// text rectangle is estimated from the character count (at least a block wide, so a major
/// triad's empty label still has a hit target).
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_chord_label(layout: &NoteLineLayout, layers: &NotesLayers, rect: Rect, sample_rate: f32, scale: f32) -> Option<ChordLabel> {
    if !(layout.chord_row.height() > 0.0) {
        return None;
    }
    let reading = *layers.chord.best()?;
    let root = (reading.root_pc % 12) as i32;
    let axis_max = axis_max_hz(sample_rate);
    let (root_midi, x) = (MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX)
        .filter(|m| m.rem_euclid(12) == root && layers.memory.strength(*m) > th::PARTIAL_BAR_S_MIN)
        .find_map(|m| freq_to_x(freq_of_midi(m), rect, axis_max).map(|x| (m, x)))?;
    let text = reading.quality.suffix();
    let half_block = th::scaled(th::PARTIAL_NOTE_BLOCK_HALF_PX, scale);
    let glyph_w = th::PARTIAL_CHORD_GLYPH_W_FRAC * th::scaled(th::FONT_SIZE_TINY, scale);
    let half_w = (0.5 * glyph_w * text.chars().count() as f32).max(half_block);
    let row = layout.chord_row;
    let text_rect = Rect::from_min_max(pos2(x - half_w, row.top()), pos2(x + half_w, row.bottom()));
    let hit = if layout.line.height() > 0.0 {
        text_rect.union(note_block_rect(layout, x, scale))
    } else {
        text_rect
    };
    Some(ChordLabel { text, pos: pos2(x, row.center().y), hit, root_midi, reading })
}

/// Whether `cursor` is on the chord label (its `hit` rectangle). Separate from the bar hit test:
/// the hover priority is note outline, then chord label, then aurora bar.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn hit_test_chord_label(cursor: Pos2, label: &ChordLabel) -> bool {
    label.hit.contains(cursor)
}

/// The pitch classes (C = 0) the label's chord explains; every other sounding class is dimmed
/// while the label is hovered. Doubles as the `dim` mask of the painters (`true` = kept).
pub fn chord_hover_tones(label: &ChordLabel) -> [bool; 12] {
    label.reading.tone_pcs()
}

/// Tooltip of the chord label: the best reading's full name (`Am7/C`), then
/// `" · also reads as C, Am"` with the other readings' names (omitted when there are none).
pub fn format_chord_hover(readings: &ChordReadings) -> String {
    let mut s = readings.best().map(ChordReading::name).unwrap_or_default();
    for (i, r) in readings.list.iter().skip(1).flatten().enumerate() {
        s.push_str(if i == 0 { " · also reads as " } else { ", " });
        s.push_str(&r.name());
    }
    s
}

/// Fills `out` (cleared first) with a dashed-outline block per chord tone of `reading` that is
/// not sounding (`missing_tones` of `sounding_midis`), in the note-name line at the tone's
/// semitone x. Tones off the axis, or all of them with the line hidden, are skipped. At most 12.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_missing_blocks(
    layout: &NoteLineLayout,
    rect: Rect,
    sample_rate: f32,
    reading: &ChordReading,
    sounding_midis: &[i32],
    out: &mut Vec<NoteBlock>,
) {
    out.clear();
    if !(layout.line.height() > 0.0) {
        return;
    }
    let scale = layout.line.height() / th::PARTIAL_NOTE_LINE_PX;
    let axis_max = axis_max_hz(sample_rate);
    for (pc, midi) in missing_tones(reading, sounding_midis) {
        let freq = freq_of_midi(midi);
        let Some(x) = freq_to_x(freq, rect, axis_max) else { continue };
        out.push(NoteBlock {
            midi,
            rect: note_block_rect(layout, x, scale),
            hue_deg: HueMode::PitchClass.hue(0, freq),
            strength: 1.0,
            name: NOTE_NAMES[pc as usize % 12],
            now: 0.0,
        });
    }
}

/// The chord hover's dashed blocks: `collect_missing_blocks` for the chord tones of `reading`
/// that do not sound now, judged from the fast chord memory. Only semitones with chord-memory
/// strength `>= CHORD_MIN_STRENGTH` whose pitch class is a chord tone count as sounding (and
/// place the blocks, via `midi_scratch`), so a far out-of-chord note cannot move a dashed block.
/// A chord tone whose pitch class still has a name block on the line (slow memory above
/// `PARTIAL_BAR_S_MIN`, but too faint for the chord reading) gets no dashed block: it is never
/// drawn as both. `midi_scratch` is cleared and refilled; `out` as in `collect_missing_blocks`.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_chord_missing(
    layout: &NoteLineLayout,
    rect: Rect,
    sample_rate: f32,
    memory: &NoteMemory,
    reading: &ChordReading,
    midi_scratch: &mut Vec<i32>,
    out: &mut Vec<NoteBlock>,
) {
    let tones = reading.tone_pcs();
    midi_scratch.clear();
    midi_scratch.extend((MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX).filter(|&m| {
        let s = memory.chord_strength(m);
        s > 0.0 && s >= CHORD_MIN_STRENGTH && tones[m.rem_euclid(12) as usize]
    }));
    collect_missing_blocks(layout, rect, sample_rate, reading, midi_scratch, out);
    out.retain(|b| {
        let pc = b.midi.rem_euclid(12);
        !(MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX).any(|m| m.rem_euclid(12) == pc && memory.strength(m) > th::PARTIAL_BAR_S_MIN)
    });
}

/// Paints the chord label: its quality text (nothing for a major triad) in the root's pitch-class
/// hue, centred in the chord row; with a faint backing while `hovered`.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn paint_chord_label(painter: &Painter, layout: &NoteLineLayout, label: &ChordLabel, hovered: bool, scale: f32) {
    if hovered {
        painter.rect_filled(label.hit.intersect(layout.chord_row), th::scaled(2.0, scale), th::PARTIAL_CHORD_BACKING);
    }
    if !label.text.is_empty() {
        let hue = HueMode::PitchClass.hue(0, freq_of_midi(label.root_midi));
        let col = oklch_to_color32(th::PARTIAL_CHORD_TEXT_L, th::PARTIAL_CHORD_TEXT_C, hue, 1.0);
        let font = egui::FontId::proportional(th::scaled(th::FONT_SIZE_TINY, scale));
        painter.text(label.pos, egui::Align2::CENTER_CENTER, label.text, font, col);
    }
}

/// Key readout text (Harmony layer): `"C Phrygian"`, `"A minor"`, `"C# major"` (sharps), or an em
/// dash `"—"` while the key is unsure (`None`): the readout never states a key it is not sure of.
pub fn format_key_text(key: Option<&KeyReading>) -> String {
    key.map_or_else(|| "\u{2014}".to_string(), KeyReading::name)
}

/// The key readout of the Notes view: the text and the bottom-left anchor of its box, directly above
/// the note-name line (above the chord row when the line is hidden) at the left edge of the layout.
/// `None` unless `settings.view` is the Notes view and `settings.show_harmony` is on (and the
/// layout has its chord row, which exists exactly when the Harmony layer is on). The anchor is for
/// `Align2::LEFT_BOTTOM`; scale is read back from the chord row height.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn collect_key_text(layout: &NoteLineLayout, layers: &NotesLayers, settings: &PartialsOverlaySettings) -> Option<(Pos2, String)> {
    if settings.view != 1 || !settings.show_harmony || !(layout.chord_row.height() > 0.0) {
        return None;
    }
    let scale = layout.chord_row.height() / th::PARTIAL_CHORD_ROW_PX;
    let pad = th::scaled(th::PARTIAL_KEY_PAD_PX, scale);
    let pos = pos2(layout.line.left() + pad, layout.line.top() - pad);
    Some((pos, format_key_text(layers.key.as_ref())))
}

/// Paints the key readout of `collect_key_text` with a faint backing; the text takes the
/// pitch-class hue of the tonic (the dim label colour while the key is unsure). Returns the
/// backing rectangle, the hover target of the readout (`hit_test_key_text`).
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn paint_key_text(painter: &Painter, pos: Pos2, text: &str, key: Option<&KeyReading>, scale: f32) -> Rect {
    let col = match key {
        Some(k) => oklch_to_color32(
            th::PARTIAL_CHORD_TEXT_L,
            th::PARTIAL_CHORD_TEXT_C,
            HueMode::PitchClass.hue(0, freq_of_midi(60 + (k.tonic_pc % 12) as i32)),
            1.0,
        ),
        None => th::LABEL_DIM,
    };
    let font = egui::FontId::proportional(th::scaled(th::PARTIAL_KEY_TEXT_PX, scale));
    let galley = painter.layout_no_wrap(text.to_owned(), font, col);
    let pad = th::scaled(th::PARTIAL_KEY_PAD_PX, scale);
    let rect = egui::Align2::LEFT_BOTTOM.anchor_size(pos, galley.size());
    let backing = rect.expand(0.5 * pad);
    painter.rect_filled(backing, th::scaled(2.0, scale), th::PARTIAL_KEY_BACKING);
    painter.galley(rect.min, galley, col);
    backing
}

/// Whether `cursor` is on the painted key readout (`hit`, the rectangle `paint_key_text` returned
/// and `NotesLayers::key_hit` keeps). The hover priority is note outline, chord label, key
/// readout, then aurora bar.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn hit_test_key_text(cursor: Pos2, hit: &Rect) -> bool {
    hit.contains(cursor)
}

/// The Notes view (UI spec §10.8): the aurora bars, the note trail, member dots, note outlines, then the
/// note-name line and the chord label, all in the
/// note's colour (hue by note id or by f0 pitch class, lightness / chroma from the note's level).
/// While `cursor` is on the chord label (Harmony layer) and not on a note outline (which wins
/// the tooltip, so it wins the effects), the bars, name blocks, outlines and
/// dots of pitch classes the chord does not explain are drawn at `PARTIAL_BAR_DIM` of their
/// alpha and the chord tones that do not sound get a dashed outline block in the note-name line
/// (`collect_chord_missing`).
/// The label found this frame is kept in `layers.chord_label` for the hover text. The key readout
/// (Harmony layer) is painted last, bottom left above the note-name line.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn paint_notes_view(
    painter: &Painter,
    rect: Rect,
    trail: &NoteTrail,
    calm: &CalmMarkers,
    layers: &mut NotesLayers,
    cursor: Option<Pos2>,
    settings: &PartialsOverlaySettings,
    db_min: f32,
    db_max: f32,
) {
    let scale = painter.ctx().pixels_per_point();
    let hue = settings.hue();
    let layout = note_line_layout(rect, scale, settings.show_note_line, settings.show_harmony);
    // The chord label and, while it is hovered, the dim mask (true = chord tone, kept).
    let sample_rate = calm.sample_rate().or_else(|| layers.memory.sample_rate());
    layers.chord_label = match sample_rate {
        Some(sr) if settings.show_harmony => collect_chord_label(&layout, layers, rect, sr, scale),
        _ => None,
    };
    // The note primitives are collected up front: the hover effects need to know whether a note
    // outline is under the cursor (the outline wins the tooltip, so it wins the effects too).
    let prim = collect_note_primitives_in(rect, layout.trail_rect, trail, calm, db_min, db_max, scale);
    let hit_r = th::scaled(th::PARTIAL_HIT_RADIUS.max(th::PARTIAL_NOTE_MARKER_RADIUS), scale);
    let on_outline = |c: Pos2| prim.outlines.iter().any(|o| (o.pos - c).length_sq() <= hit_r * hit_r);
    let hovered = layers
        .chord_label
        .filter(|l| cursor.is_some_and(|c| hit_test_chord_label(c, l) && !on_outline(c)));
    let dim_mask = hovered.map(|l| chord_hover_tones(&l));
    let dim = dim_mask.as_ref();
    // Bars first: under the trail, the member dots and the outlines. The one call site.
    if settings.show_bars {
        let NotesLayers { memory, bar_scratch, .. } = layers;
        collect_aurora_bars(rect, memory, calm, db_min, db_max, scale, settings.bar_fill, bar_scratch);
        paint_aurora_bars(painter, bar_scratch, rect, db_min, db_max, dim);
    } else {
        // No bars this frame: the bar hover must not read last frame's.
        layers.bar_scratch.clear();
    }
    // The trail strip sits above the note-name line and the chord row, and fades with age.
    let style = TrailStyle::new(layout.trail_rect, scale);
    let strip_h = layout.trail_rect.height() * th::PARTIAL_TRAIL_FRAC;
    for seg in &prim.trail {
        let mut aged = *seg;
        aged.alpha *= trail_age_factor(0.5 * (seg.p0.y + seg.p1.y), style.strip_top, strip_h);
        paint_trail_segment(painter, &aged, hue, db_min, db_max, &style);
    }
    let dot_r = th::scaled(th::PARTIAL_MEMBER_DOT_RADIUS, scale);
    let dim_of = |f0_hz: f32| {
        if pitch_class_of_freq(f0_hz).is_some_and(|pc| is_dimmed(dim, pc)) {
            th::PARTIAL_BAR_DIM
        } else {
            1.0
        }
    };
    for d in &prim.dots {
        let col = partial_color(d.level_db, db_min, db_max, hue.hue(d.id, d.f0_hz), d.alpha * dim_of(d.f0_hz));
        painter.circle_filled(d.pos, dot_r, col);
    }
    let radius = th::scaled(th::PARTIAL_NOTE_MARKER_RADIUS, scale);
    for o in &prim.outlines {
        let n = &o.note;
        let col = partial_color(n.level_db, db_min, db_max, hue.hue(n.id, n.f0_hz), o.alpha * dim_of(n.f0_hz));
        painter.circle_stroke(o.pos, radius, Stroke::new(style.width, col));
    }
    // The note-name line, painted once from here: fixed ticks and labels, then the names
    // of the sounding notes (bars, trail, dots and outlines are all under it), then (hovered
    // chord label) the dashed blocks of the missing chord tones.
    layers.block_scratch.clear();
    layers.tick_scratch.clear();
    layers.missing_scratch.clear();
    if layout.line.height() > 0.0 {
        if let Some(sr) = sample_rate {
            let NotesLayers { memory, block_scratch, tick_scratch, missing_scratch, midi_scratch, name_shown, .. } = layers;
            collect_note_line(&layout, memory, rect, sr, block_scratch, tick_scratch);
            if let Some(l) = hovered {
                collect_chord_missing(&layout, rect, sr, memory, &l.reading, midi_scratch, missing_scratch);
            }
            resolve_block_overlaps_with(block_scratch, name_shown);
            paint_note_line(painter, &layout, block_scratch, tick_scratch, scale, dim, missing_scratch);
        }
    }
    if let Some(l) = layers.chord_label {
        paint_chord_label(painter, &layout, &l, hovered.is_some(), scale);
    }
    // The key readout, last: bottom left, directly above the note-name line.
    layers.key_hit = collect_key_text(&layout, layers, settings)
        .map(|(pos, text)| paint_key_text(painter, pos, &text, layers.key.as_ref(), scale));
}

/// One trail segment between two (possibly decimated) points of one track. `partial` is
/// the newer endpoint: it sets the colour and the Coasting dash. `alpha` is the mean of the
/// endpoints' Born/Dying ramp values.
#[derive(Clone, Copy, Debug)]
pub struct TrailSegment {
    pub p0: Pos2,
    pub p1: Pos2,
    pub alpha: f32,
    pub partial: CompactPartial,
}

/// A track's open polyline while walking the trail.
#[derive(Clone, Copy)]
struct TrailPath {
    id: u32,
    /// Last emitted point and its ramp alpha.
    last: Pos2,
    last_alpha: f32,
    /// Newest point not yet emitted (closer than `min_dy` to `last`).
    pend: Option<(Pos2, f32, CompactPartial)>,
}

/// Trail geometry (UI spec §10.2): the strip is the bottom `PARTIAL_TRAIL_FRAC` of `rect`,
/// newest hop at its top edge, `span_s` old at the bottom. One polyline per track run.
///
/// A run continues only through frames with consecutive hop numbers (`hop == prev + 1`)
/// that all hold the id with a drawable point; a missing id, a hop gap (frames dropped on a
/// full ring), a point off the x axis or below `db_min` ends the run. Points are decimated:
/// a segment is emitted only once the track has moved at least `min_dy` (one physical
/// pixel) in y since its last emitted point, so the segment count per run is bounded by the
/// strip height in pixels, independent of the hop rate. A run's newest point is always
/// flushed when it ends. Never allocates beyond two `MAX_TRACKS` scratch vectors.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
pub fn trail_segments<F: TrailFrame, const N: usize>(
    trail: &TrailRing<F, N>,
    rect: Rect,
    db_min: f32,
    min_dy: f32,
    mut emit: impl FnMut(TrailSegment),
) {
    let Some(latest) = trail.latest() else { return };
    let (latest_hop, latest_sr) = (latest.hop(), latest.sample_rate());
    let span = trail.span_s.max(1e-3);
    let strip_h = rect.height() * th::PARTIAL_TRAIL_FRAC;
    let strip_top = rect.bottom() - strip_h;
    let axis_max = axis_max_hz(latest_sr);
    let y_of = |f: &F| strip_top + age_s(f, latest_hop) / span * strip_h;

    fn flush(p: TrailPath, emit: &mut impl FnMut(TrailSegment)) {
        if let Some((pt, a, cp)) = p.pend {
            emit(TrailSegment { p0: p.last, p1: pt, alpha: 0.5 * (p.last_alpha + a), partial: cp });
        }
    }
    let mut cur: Vec<TrailPath> = Vec::with_capacity(N);
    let mut next: Vec<TrailPath> = Vec::with_capacity(N);
    let mut prev_hop: Option<u64> = None;

    for i in 0..trail.len {
        let s = trail.slot(i);
        let f = &trail.frames[s];
        if age_s(f, latest_hop) > span {
            continue;
        }
        let y = y_of(f);
        if prev_hop.map_or(true, |h| f.hop() != h + 1) {
            for p in cur.drain(..) {
                flush(p, &mut emit);
            }
        }
        next.clear();
        let mut j = 0;
        for k in 0..f.entries() {
            let p = &f.point(k);
            while j < cur.len() && cur[j].id < p.id {
                flush(cur[j], &mut emit);
                j += 1;
            }
            let old = if j < cur.len() && cur[j].id == p.id {
                j += 1;
                Some(cur[j - 1])
            } else {
                None
            };
            let pt = if p.amp_db >= db_min { freq_to_x(p.freq_hz, rect, axis_max).map(|x| pos2(x, y)) } else { None };
            let Some(pt) = pt else {
                if let Some(o) = old {
                    flush(o, &mut emit);
                }
                continue;
            };
            let a = point_alpha(p.state, trail.runs[s][k]);
            match old {
                Some(mut o) => {
                    if (o.last.y - pt.y).abs() >= min_dy {
                        emit(TrailSegment { p0: o.last, p1: pt, alpha: 0.5 * (o.last_alpha + a), partial: *p });
                        o.last = pt;
                        o.last_alpha = a;
                        o.pend = None;
                    } else {
                        o.pend = Some((pt, a, *p));
                    }
                    next.push(o);
                }
                None => next.push(TrailPath { id: p.id, last: pt, last_alpha: a, pend: None }),
            }
        }
        while j < cur.len() {
            flush(cur[j], &mut emit);
            j += 1;
        }
        std::mem::swap(&mut cur, &mut next);
        prev_hop = Some(f.hop());
    }
    for p in cur.drain(..) {
        flush(p, &mut emit);
    }
}

/// Stroke geometry shared by the partial and the note trail (UI spec §10.2, §10.6).
struct TrailStyle {
    strip_top: f32,
    width: f32,
    dash_on: f32,
    dash_off: f32,
}

impl TrailStyle {
    fn new(rect: Rect, scale: f32) -> Self {
        Self {
            strip_top: rect.bottom() - rect.height() * th::PARTIAL_TRAIL_FRAC,
            width: th::scaled_stroke(th::PARTIAL_LINE_WIDTH, scale),
            dash_on: th::scaled(th::PARTIAL_DASH_ON_PX, scale),
            dash_off: th::scaled(th::PARTIAL_DASH_OFF_PX, scale),
        }
    }
}

/// Paints one trail segment: Active solid, Coasting dashed, alpha from the segment. UI spec §10.2.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn paint_trail_segment(painter: &Painter, seg: &TrailSegment, hue: HueMode, db_min: f32, db_max: f32, st: &TrailStyle) {
    let p = seg.partial;
    let col = partial_color(p.amp_db, db_min, db_max, hue.hue(p.id, p.freq_hz), seg.alpha);
    let stroke = Stroke::new(st.width, col);
    if p.state == PartialState::Coasting {
        paint_dashed_segment(painter, seg.p0, seg.p1, st.strip_top, st.dash_on, st.dash_off, stroke);
    } else {
        painter.line_segment([seg.p0, seg.p1], stroke);
    }
}

/// Paints the trail strip from `trail_segments`, decimated to one physical pixel in y.
/// Active solid, Coasting dashed, Born / Dying alpha-ramped. UI spec §10.2.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn paint_trail(
    painter: &Painter,
    rect: Rect,
    trail: &TrailHistory,
    hue: HueMode,
    db_min: f32,
    db_max: f32,
    scale: f32,
) {
    let style = TrailStyle::new(rect, scale);
    // One physical pixel, in points.
    let min_dy = 1.0 / scale.max(1e-3);
    trail_segments(trail, rect, db_min, min_dy, |seg| paint_trail_segment(painter, &seg, hue, db_min, db_max, &style));
}

/// Dashes a trail segment with an `on`/`off` pattern anchored at `origin_y` and measured
/// along the time (y) axis, so the pattern stays continuous across a track's per-hop
/// segments without per-track state. A flat segment is drawn whole or not at all.
///
/// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
fn paint_dashed_segment(painter: &Painter, p0: Pos2, p1: Pos2, origin_y: f32, on: f32, off: f32, stroke: Stroke) {
    let period = on + off;
    let in_dash = |y: f32| (y - origin_y).rem_euclid(period) < on;
    if !(period > 0.0) {
        painter.line_segment([p0, p1], stroke);
        return;
    }
    let dy = p1.y - p0.y;
    if dy.abs() < 1e-3 {
        if in_dash(0.5 * (p0.y + p1.y)) {
            painter.line_segment([p0, p1], stroke);
        }
        return;
    }
    let (y0, y1) = (p0.y.min(p1.y), p0.y.max(p1.y));
    let mut a = origin_y + ((y0 - origin_y) / period).floor() * period;
    while a <= y1 {
        let (lo, hi) = (a.max(y0), (a + on).min(y1));
        if hi > lo {
            let (t0, t1) = ((lo - p0.y) / dy, (hi - p0.y) / dy);
            painter.line_segment([p0.lerp(p1, t0), p0.lerp(p1, t1)], stroke);
        }
        a += period;
    }
}

// ─── Note layers (pitch memory, key, chord) ─────────────────────────────────

/// GUI-side state behind the Notes view layers: the decaying pitch memory and the shown key and
/// chord readings derived from it. Fed from the Calm-smoothed note frames by
/// `feed_note_memory`; lives in `OverlayGui` and survives a view switch (the memory keeps
/// ageing by wall clock while no note frames arrive), but a reset clears it.
pub struct NotesLayers {
    pub memory: NoteMemory,
    pub stabilizer: ChordStabilizer,
    /// Hysteresis of the key centre.
    pub key_tracker: KeyTracker,
    /// The shown key reading (`None` until the memory holds enough evidence).
    pub key: Option<KeyReading>,
    /// The rectangle of the key readout in the last Notes view paint (`None` when none was drawn);
    /// the key hover reads it, like the chord label hover reads `chord_label`.
    pub key_hit: Option<Rect>,
    /// The shown (stabilised) chord readings.
    pub chord: ChordReadings,
    /// Reusable bar buffer of the Notes view paint (capacity `MEMORY_BINS`, so no per-frame
    /// allocation); cleared and refilled by `collect_aurora_bars`.
    pub bar_scratch: Vec<AuroraBar>,
    /// Reusable buffers of the note-name line paint (capacity `MEMORY_BINS`).
    pub block_scratch: Vec<NoteBlock>,
    pub tick_scratch: Vec<(f32, bool)>,
    /// The chord label of the last Notes view paint (`None` when none was drawn); the chord
    /// label hover reads it, like the bar hover reads `bar_scratch`.
    pub chord_label: Option<ChordLabel>,
    /// Reusable buffers of the chord hover: dashed missing-tone blocks (at most 12) and the
    /// sounding semitones fed to `missing_tones`.
    pub missing_scratch: Vec<NoteBlock>,
    pub midi_scratch: Vec<i32>,
    /// Per semitone bin, whether its name block was shown last frame (the hysteresis of
    /// `resolve_block_overlaps_with`).
    pub name_shown: [bool; MEMORY_BINS],
}

impl Default for NotesLayers {
    fn default() -> Self {
        Self::new()
    }
}

impl NotesLayers {
    pub fn new() -> Self {
        Self {
            memory: NoteMemory::new(),
            stabilizer: ChordStabilizer::new(),
            key_tracker: KeyTracker::new(),
            key: None,
            key_hit: None,
            chord: ChordReadings::default(),
            bar_scratch: Vec::with_capacity(MEMORY_BINS),
            block_scratch: Vec::with_capacity(MEMORY_BINS),
            tick_scratch: Vec::with_capacity(MEMORY_BINS),
            chord_label: None,
            missing_scratch: Vec::with_capacity(12),
            midi_scratch: Vec::with_capacity(MEMORY_BINS),
            name_shown: [false; MEMORY_BINS],
        }
    }

    pub fn clear(&mut self) {
        self.memory.clear();
        self.stabilizer.reset();
        self.key_tracker.reset();
        self.key = None;
        self.key_hit = None;
        self.chord = ChordReadings::default();
        self.chord_label = None;
        self.name_shown = [false; MEMORY_BINS];
    }
}

/// Feeds the pitch memory from the note Calm after `calm.push_notes(..)` of the frame at
/// `frame_hop`: starts the hop (`begin_hop` ages the memory, clears it on a sample-rate or FFT
/// size change) and credits every live (not held or fading) note at its Calm-smoothed pitch,
/// with the evidence weight `calm_weight(level - threshold_db)`. `threshold_db` is
/// `note_frame_threshold_db` of the frame. Returns the hop duration in seconds (0.0 for an
/// unusable sample rate or FFT size).
pub fn feed_note_memory(
    calm: &CalmMarkers,
    frame_hop: u64,
    sample_rate: f32,
    fft_size: u32,
    threshold_db: f32,
    mem: &mut NoteMemory,
) -> f32 {
    let dt = mem.begin_hop(frame_hop, sample_rate, fft_size);
    for d in calm.visible_notes().filter(|d| d.live) {
        let n = d.note;
        mem.add(n.f0_hz, n.level_db, n.confidence, calm_weight(n.level_db - threshold_db), dt);
    }
    dt
}

/// Seconds without a fed note frame after which the pitch memory ages by wall-clock time. A
/// shorter silence is only a gap between hops, which `NoteMemory::begin_hop` already ages.
pub const WALL_AGE_AFTER_S: f32 = 0.25;

/// Whether the memory should age by wall-clock time, given the seconds since a note frame was
/// last fed: only when no note stream is expected (overlay off, Partials view, audio stopped),
/// so a time span is never aged both by wall clock and by hop gaps.
pub fn should_wall_age(since_last_fed_s: f32) -> bool {
    since_last_fed_s >= WALL_AGE_AFTER_S
}

/// Cap (seconds) on the wall-clock ageing of one `update` call in normal frames.
pub const WALL_AGE_CAP_S: f32 = 1.0;

/// The cap on the wall-clock time one `update` ages the memory by: `WALL_AGE_CAP_S` for a normal
/// frame (a long gap between two calls is a stall, not time passing), but `reopen_cap_s`
/// (`NoteMemory::age_cap_s`: the key window, at least `TAU_KEY_S`) on the first `update` after
/// the editor was opened (`just_opened`), when the gap is the whole time the editor was closed:
/// the bars are gone after a long close and the key history has faded.
pub fn wall_age_cap(just_opened: bool, reopen_cap_s: f32) -> f32 {
    if just_opened { reopen_cap_s } else { WALL_AGE_CAP_S }
}

/// Note frames between two recomputations of the key and chord readings.
const LAYER_ESTIMATE_EVERY: u8 = 4;

// ─── Editor-side state and controls ─────────────────────────────────────────

/// Per-editor overlay state (the egui editor's user state). Holds the trail, the reusable
/// marker buffer and the last-written atomics; nothing here is persisted.
pub struct OverlayGui {
    pub trail: TrailHistory,
    /// Calm marker filter (UI spec §10.1); fed and cleared together with `trail`.
    pub calm: CalmMarkers,
    /// Notes view: the note trail and note Calm (keyed by note id). Fed only by note frames;
    /// cleared with `trail` / `calm` on every reset and on every view switch (a change of the
    /// item kind coming off the ring). Drawn by `paint_notes_view` in the Notes view.
    pub note_trail: NoteTrail,
    pub note_calm: CalmMarkers,
    /// Reusable hover targets of the Notes view.
    note_markers: Vec<(Pos2, CompactNote)>,
    /// Kind of the last item kept from the ring: 0 = partial frame, 1 = note frame.
    last_kind: Option<u8>,
    markers: Vec<(Pos2, CompactPartial)>,
    /// Host tempo as of the last `update`, for the Calm label in the Tune panel.
    host_bpm: f32,
    /// Notes view layers state (pitch memory, key, chord); see `NotesLayers`.
    pub layers: NotesLayers,
    /// Wall-clock time of the previous `update`, for ageing the memory while no note frame
    /// is fed.
    last_update: Option<std::time::Instant>,
    /// Wall-clock time a note frame was last fed (`None`: never).
    last_fed: Option<std::time::Instant>,
    /// The memory was aged by wall clock since the last feed: the next feed must
    /// `forget_hop` first so the hop gap is not aged again.
    wall_aged: bool,
    /// Note frames fed since the key / chord readings were last recomputed, and the hop time
    /// they cover.
    est_frames: u8,
    est_dt: f32,
    was_enabled: bool,
    just_opened: bool,
    /// (source, sidechain mode for SC sources, stereo mode): a change clears the trail.
    last_key: Option<(u8, u8, u8)>,
    last_tune: Option<(u32, u32, u32, u8, u8, u8, u32)>,
    last_source: Option<u8>,
    last_view: Option<u8>,
    tune_open: bool,
    row_rect: Option<Rect>,
    tune_rect: Option<Rect>,
}

impl Default for OverlayGui {
    fn default() -> Self {
        Self::new()
    }
}

impl OverlayGui {
    pub fn new() -> Self {
        Self {
            trail: TrailHistory::new(),
            calm: CalmMarkers::new(),
            note_trail: NoteTrail::new(),
            note_calm: CalmMarkers::new(),
            note_markers: Vec::with_capacity(MAX_NOTES),
            last_kind: None,
            markers: Vec::with_capacity(MAX_TRACKS),
            host_bpm: 0.0,
            layers: NotesLayers::new(),
            last_update: None,
            last_fed: None,
            wall_aged: false,
            est_frames: 0,
            est_dt: 0.0,
            was_enabled: false,
            just_opened: true,
            last_key: None,
            last_tune: None,
            last_source: None,
            last_view: None,
            tune_open: false,
            row_rect: None,
            tune_rect: None,
        }
    }

    /// Call when the editor window opens: the next enabled frame counts as an overlay open
    /// (trail cleared, ring drained), the tune atomics are rewritten, the Tune panel closes.
    pub fn on_editor_open(&mut self) {
        self.just_opened = true;
        self.last_tune = None;
        self.last_source = None;
        self.last_view = None;
        self.tune_open = false;
    }

    /// Once per GUI frame, before painting. Applies the source fallback to `s`, writes the
    /// tune values and source to the audio atomics when they change (and on editor open),
    /// and while enabled bumps the heartbeat and drains the ring into the trail. Frames for
    /// another source are dropped; on overlay open or a source change the trail is cleared
    /// and the ring drained without keeping anything (UI spec §10.2). A stereo-mode change
    /// counts as a source change (`Ch 1` becomes `M`). A saved `sc_mode` other than 0 / 1
    /// is normalised to Mono, matching what the audio side does with it. The ring carries
    /// partial or note frames (the overlay view); when the kind of the kept items changes, the
    /// partial and the note trail and Calm are all cleared before the new kind starts.
    ///
    /// Note frames also feed `layers` (pitch memory, then key and chord every 4th note frame).
    /// A change of (source, sidechain mode, stereo mode) clears `layers`; a view switch and
    /// turning the overlay off and on do not. The memory ages by hops while note frames arrive;
    /// when none was fed for `WALL_AGE_AFTER_S` (Partials view, overlay off, audio stopped) it
    /// ages by the wall-clock time since the previous call (capped at `WALL_AGE_CAP_S`, or at the memory's `age_cap_s` on the first call after the editor opened, see `wall_age_cap`) via `age_layers`,
    /// and the first feed afterwards ignores the hop gap (`NoteMemory::forget_hop`).
    pub fn update(&mut self, h: &OverlayGuiHandles, s: &mut PartialsOverlaySettings, stereo: StereoLink) {
        self.update_at(std::time::Instant::now(), h, s, stereo);
    }

    /// `update` with the wall-clock time `now` supplied (the tests drive time with it).
    pub fn update_at(&mut self, now: std::time::Instant, h: &OverlayGuiHandles, s: &mut PartialsOverlaySettings, stereo: StereoLink) {
        // The memory's decay constants follow the sliders (clamped to their ranges); cheap, so
        // pushed every call. Changing one only changes later decay.
        s.bar_fill = clamp_setting(s.bar_fill, &BAR_FILL_RANGE, BAR_FILL_DEFAULT);
        s.bar_decay_s = clamp_setting(s.bar_decay_s, &BAR_DECAY_RANGE, TAU_BARS_S);
        s.key_window_s = clamp_setting(s.key_window_s, &KEY_WINDOW_RANGE, TAU_KEY_S);
        s.now_window_s = clamp_setting(s.now_window_s, &NOW_WINDOW_RANGE, TAU_CHORD_S);
        s.centre_window_s = clamp_setting(s.centre_window_s, &CENTRE_WINDOW_RANGE, TAU_CENTRE_S);
        self.layers.memory.set_taus(MemoryTaus {
            bars: s.bar_decay_s,
            key: s.key_window_s,
            chord: s.now_window_s,
            centre: s.centre_window_s,
        });
        let wall_dt = self.last_update.map_or(0.0, |t| {
            now.duration_since(t).as_secs_f32().min(wall_age_cap(self.just_opened, self.layers.memory.age_cap_s()))
        });
        self.last_update = Some(now);
        let wall_age = should_wall_age(self.last_fed.map_or(f32::INFINITY, |t| now.duration_since(t).as_secs_f32()));
        s.sc_mode = (s.sc_mode == 1) as u8;
        s.matcher = (s.matcher == 1) as u8;
        s.pruning = (s.pruning == 1) as u8;
        s.view = (s.view == 1) as u8;
        s.note_tol_cents = note_tol_from_live(s.note_tol_cents);
        self.host_bpm = h.host_bpm.load();
        let src = effective_source(s.source, s.sc_mode);
        s.source = src as u8;
        let tune = (
            s.rel_threshold_db.to_bits(),
            s.gate_rel.to_bits(),
            s.coast_hops,
            s.sc_mode,
            s.matcher,
            s.pruning,
            s.note_tol_cents.to_bits(),
        );
        if self.last_tune != Some(tune) {
            h.tracker_rel_threshold_db.store(s.rel_threshold_db);
            h.tracker_gate_rel.store(s.gate_rel);
            h.tracker_coast_hops.store(s.coast_hops, Relaxed);
            h.tracker_sc_mode.store(s.sc_mode, Relaxed);
            h.tracker_matcher.store(s.matcher, Relaxed);
            h.tracker_pruning.store(s.pruning, Relaxed);
            h.notes_tol_cents.store(s.note_tol_cents);
            self.last_tune = Some(tune);
        }
        if self.last_view != Some(s.view) {
            h.overlay_view.store(s.view, Relaxed);
            self.last_view = Some(s.view);
        }
        if self.last_source != Some(src as u8) {
            h.overlay_source.store(src as u8, Relaxed);
            self.last_source = Some(src as u8);
        }
        if !s.enabled {
            self.was_enabled = false;
            self.markers.clear();
            if wall_age {
                self.age_layers(wall_dt);
            }
            return;
        }
        let key = (src as u8, if src.is_sidechain() { s.sc_mode } else { 0 }, stereo as u8);
        let key_changed = self.last_key != Some(key);
        let reset = !self.was_enabled || self.just_opened || key_changed;
        self.was_enabled = true;
        self.just_opened = false;
        self.last_key = Some(key);
        if reset {
            self.clear_views();
            self.last_kind = None;
        }
        if key_changed {
            self.clear_layers();
        }
        let mut fed = false;
        h.overlay_heartbeat.fetch_add(1, Relaxed);
        let calm_s = calm_seconds(s.calm_div, self.host_bpm);
        if let Some(mut rx) = h.overlay_rx.try_lock() {
            while let Ok(item) = rx.pop() {
                // Sidechain frames must also match the sidechain mode they were tracked in,
                // so nothing from before a Mono/Stereo switch is drawn (UI spec §10.2). The
                // same rule applies to partial and note frames.
                let matches = item.source() == key.0 && (!src.is_sidechain() || item.sc_mode() == s.sc_mode);
                if reset || !matches {
                    continue;
                }
                // A view switch (the item kind changed) clears both views; the new kind
                // starts from empty.
                let kind = matches!(item, OverlayItem::Notes(_)) as u8;
                if self.last_kind.is_some_and(|k| k != kind) {
                    self.clear_views();
                }
                self.last_kind = Some(kind);
                match item {
                    OverlayItem::Partials(f) => {
                        self.trail.push(&f);
                        self.calm.push(&f, calm_s, frame_threshold_db(&f, s.rel_threshold_db));
                    }
                    OverlayItem::Notes(f) => {
                        self.note_trail.push(&f);
                        let thr = note_frame_threshold_db(&f, s.rel_threshold_db);
                        self.note_calm.push_notes(&f, calm_s, thr);
                        if self.wall_aged {
                            self.layers.memory.forget_hop();
                            self.wall_aged = false;
                        }
                        let dt = feed_note_memory(
                            &self.note_calm,
                            f.hop,
                            f.sample_rate,
                            f.fft_size,
                            thr,
                            &mut self.layers.memory,
                        );
                        fed = true;
                        self.estimate_layers(dt);
                    }
                }
            }
        }
        if fed {
            self.last_fed = Some(now);
        } else if wall_age {
            self.age_layers(wall_dt);
        }
    }

    /// Ages the pitch memory by `dt_s` seconds of wall-clock time (what `update` does with the
    /// time since its previous call while no note stream is expected, see `should_wall_age`)
    /// and marks it so the next fed hop does not age the same gap again. The key and the chord
    /// readings are refreshed from the aged memory (the stabiliser is fed `dt_s`).
    pub fn age_layers(&mut self, dt_s: f32) {
        self.layers.memory.advance(dt_s);
        self.wall_aged = true;
        // No note frames drive the estimates now: refresh them here, or a stopped host would
        // leave the key text and the chord label up indefinitely.
        self.refresh_estimates(if dt_s.is_finite() && dt_s > 0.0 { dt_s } else { 0.0 });
    }

    fn clear_layers(&mut self) {
        self.layers.clear();
        self.est_frames = 0;
        self.est_dt = 0.0;
    }

    /// Counts one fed note frame (`dt` seconds) and, every `LAYER_ESTIMATE_EVERY`th, recomputes
    /// the key and the stabilised chord readings from the memory.
    fn estimate_layers(&mut self, dt: f32) {
        self.est_frames += 1;
        self.est_dt += dt;
        if self.est_frames < LAYER_ESTIMATE_EVERY {
            return;
        }
        let dt = self.est_dt;
        self.refresh_estimates(dt);
        self.est_frames = 0;
        self.est_dt = 0.0;
    }

    /// Recomputes the key (slow histogram) and feeds the chord stabiliser (`dt` seconds since
    /// its last update) with the reading of what sounds now (`NoteMemory::sounding_now`, the
    /// fast chord accumulator: the 6 s bar memory would keep an old chord's notes for seconds).
    fn refresh_estimates(&mut self, dt: f32) {
        let l = &mut self.layers;
        l.key = l.key_tracker.update(l.memory.pitch_class_histogram(), l.memory.centre_histogram());
        let (strengths, bass) = l.memory.sounding_now(CHORD_MIN_STRENGTH);
        l.chord = *l.stabilizer.update(dt, &rank_chords(&strengths, bass));
    }

    /// Clears the partial and the note trail and Calm.
    fn clear_views(&mut self) {
        self.trail.clear();
        self.calm.clear();
        self.note_trail.clear();
        self.note_calm.clear();
    }

    /// The marker under `cursor` (nearest within `PARTIAL_HIT_RADIUS`), or `None` when the
    /// cursor is over the controls row / Tune panel. The caller handles the curve_rect and
    /// node hit-target / drag exclusions (UI spec §10.4).
    ///
    /// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
    pub fn hovered_marker(&mut self, rect: Rect, cursor: Pos2, db_min: f32, db_max: f32, scale: f32) -> Option<CompactPartial> {
        if self.over_controls(cursor) {
            return None;
        }
        collect_markers(rect, &self.calm, db_min, db_max, scale, &mut self.markers);
        hit_test_marker(cursor, &self.markers, th::scaled(th::PARTIAL_HIT_RADIUS, scale))
    }

    /// The note under `cursor` in the Notes view: the nearest drawn note marker (outline at
    /// f0 / level, held and fading ones included) within `PARTIAL_HIT_RADIUS` (the larger of it
    /// and the note marker radius), or `None` over the controls row / Tune panel. A note wins
    /// over its own member dots, which are not hover targets. Same exclusions as
    /// `hovered_marker` (the caller handles the curve_rect and node ones). UI spec §10.8.
    ///
    /// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
    pub fn hovered_note(&mut self, rect: Rect, cursor: Pos2, db_min: f32, db_max: f32, scale: f32) -> Option<CompactNote> {
        if self.over_controls(cursor) {
            return None;
        }
        collect_note_markers(rect, &self.note_calm, db_min, db_max, scale, &mut self.note_markers);
        let radius = th::PARTIAL_HIT_RADIUS.max(th::PARTIAL_NOTE_MARKER_RADIUS);
        hit_test_note(cursor, &self.note_markers, th::scaled(radius, scale))
    }

    /// Hover text of the aurora bar under `cursor` in the Notes view (`format_bar_hover`), or
    /// `None` over the controls row / Tune panel. Reads the bars the frame's paint left in
    /// `layers.bar_scratch` (which the paint empties whenever it draws no bars, so a frame
    /// with bars off or the Partials view never answers from an old buffer); collects nothing.
    /// Design §5.6.
    ///
    /// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
    pub fn hovered_bar(&self, rect: Rect, cursor: Pos2) -> Option<String> {
        if self.over_controls(cursor) {
            return None;
        }
        let bars = &self.layers.bar_scratch;
        hit_test_bar(cursor, bars, rect).map(|i| {
            let b = &bars[i];
            format_bar_hover(b.midi, b.live_cents, b.strength)
        })
    }

    /// Hover text of the chord label under `cursor` (`format_chord_hover` of the shown readings),
    /// or `None` over the controls row / Tune panel. Reads the label the frame's paint left in
    /// `layers.chord_label` (which the paint clears when it draws none); collects nothing.
    ///
    /// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
    pub fn hovered_chord_label(&self, cursor: Pos2) -> Option<String> {
        if self.over_controls(cursor) {
            return None;
        }
        let label = self.layers.chord_label.as_ref()?;
        hit_test_chord_label(cursor, label).then(|| format_chord_hover(&self.layers.chord))
    }

    /// Hover text of the key readout under `cursor` (`KeyReading::explain` with the live key and
    /// centre windows), or `None` over the controls row / Tune panel, with no key shown (the dash)
    /// or off the readout. Reads the rectangle the frame's paint left in `layers.key_hit` (which
    /// the paint and the Partials view clear when no readout is drawn); collects nothing.
    ///
    /// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
    pub fn hovered_key(&self, cursor: Pos2) -> Option<String> {
        if self.over_controls(cursor) {
            return None;
        }
        let hit = self.layers.key_hit.as_ref()?;
        let key = self.layers.key.as_ref()?;
        let taus = self.layers.memory.taus();
        hit_test_key_text(cursor, hit).then(|| key.explain(taus.key, taus.centre))
    }

    /// Paints the overlay for `settings.view` (`paint_partial_overlay` on this GUI's state).
    /// A `cursor` over the controls row or the open Tune panel counts as no cursor, so the
    /// chord label hover effects do not show under the controls.
    ///
    /// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
    pub fn paint(
        &mut self,
        painter: &Painter,
        rect: Rect,
        cursor: Option<Pos2>,
        settings: &PartialsOverlaySettings,
        db_min: f32,
        db_max: f32,
    ) {
        let cursor = cursor.filter(|c| !self.over_controls(*c));
        paint_partial_overlay(
            painter, rect, &self.trail, &self.calm, &self.note_trail, &self.note_calm, &mut self.layers, cursor, settings,
            db_min, db_max,
        );
    }

    /// Hover text for `view` (0 = Partials, 1 = Notes): `format_partial_hover` of the marker
    /// under the cursor, or in the Notes view `format_note_hover` of the note under it, else
    /// `format_chord_hover` of the chord label under it, else `KeyReading::explain` of the key readout under it, else `format_bar_hover` of the aurora bar
    /// under it (priority: outline, chord label, key readout, bar). UI spec §10.4, §10.8.
    ///
    /// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
    pub fn hovered_text(&mut self, rect: Rect, cursor: Pos2, db_min: f32, db_max: f32, scale: f32, view: u8) -> Option<String> {
        if view == 1 {
            self.hovered_note(rect, cursor, db_min, db_max, scale)
                .map(|n| format_note_hover(&n))
                .or_else(|| self.hovered_chord_label(cursor))
                .or_else(|| self.hovered_key(cursor))
                .or_else(|| self.hovered_bar(rect, cursor))
        } else {
            self.hovered_marker(rect, cursor, db_min, db_max, scale).map(|p| format_partial_hover(&p))
        }
    }

    /// True when `cursor` is inside the controls row or the open Tune panel.
    fn over_controls(&self, cursor: Pos2) -> bool {
        self.row_rect.is_some_and(|r| r.contains(cursor)) || self.tune_rect.is_some_and(|r| r.contains(cursor))
    }

    /// True when `cursor` is inside the open Tune panel. The editor shows no plot tooltip there:
    /// the panel's controls have their own hover help (`help`). UI spec §10.4, §10.5.
    ///
    /// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
    pub fn over_tune_panel(&self, cursor: Pos2) -> bool {
        self.tune_rect.is_some_and(|r| r.contains(cursor))
    }

    /// The controls row at the top-right inside `curve_rect` and, when open, the Tune panel
    /// under it. Both are foreground areas, so inside their rects they take pointer
    /// priority over curve nodes; they never move the layout. Mutates `s`. UI spec §10.5.
    ///
    /// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
    pub fn controls_ui(
        &mut self,
        ctx: &egui::Context,
        curve_rect: Rect,
        s: &mut PartialsOverlaySettings,
        stereo: StereoLink,
        scale: f32,
    ) {
        let margin = th::scaled(th::PARTIAL_CTRL_MARGIN_PX, scale);
        let font = egui::FontId::proportional(th::scaled(th::FONT_SIZE_BUTTON, scale));
        let tune_open = &mut self.tune_open;
        let host_bpm = self.host_bpm;
        let row = egui::Area::new(egui::Id::new("partials_overlay_row"))
            .order(egui::Order::Foreground)
            .fixed_pos(curve_rect.right_top() + egui::vec2(-margin, margin))
            .pivot(egui::Align2::RIGHT_TOP)
            .show(ctx, |ui| {
                ui.style_mut().override_font_id = Some(font.clone());
                ui.horizontal(|ui| {
                    if s.enabled {
                        if bar_button(ui, "Partials", s.view == 0, scale).clicked() {
                            s.view = 0;
                        }
                        if bar_button(ui, "Notes", s.view == 1, scale).clicked() {
                            s.view = 1;
                        }
                        ui.separator();
                        if bar_button(ui, "ID", s.hue_mode == 0, scale).clicked() {
                            s.hue_mode = 0;
                        }
                        if bar_button(ui, "Pitch", s.hue_mode == 1, scale).clicked() {
                            s.hue_mode = 1;
                        }
                        ui.separator();
                        let (c1, c2) = if stereo == StereoLink::MidSide { ("M", "S") } else { ("Ch 1", "Ch 2") };
                        let sc_stereo = s.sc_mode == 1;
                        let mut src_btn = |ui: &mut egui::Ui, src: OverlaySource, label: &str| {
                            if bar_button(ui, label, s.source == src as u8, scale).clicked() {
                                s.source = src as u8;
                            }
                        };
                        src_btn(ui, OverlaySource::Main0, c1);
                        src_btn(ui, OverlaySource::Main1, c2);
                        if sc_stereo {
                            src_btn(ui, OverlaySource::ScL, "SC L");
                            src_btn(ui, OverlaySource::ScR, "SC R");
                        } else {
                            src_btn(ui, OverlaySource::ScL, "SC");
                        }
                        ui.separator();
                        if bar_button(ui, "Tune", *tune_open, scale).clicked() {
                            *tune_open = !*tune_open;
                        }
                    }
                    if bar_button(ui, "Partials", s.enabled, scale).clicked() {
                        s.enabled = !s.enabled;
                    }
                });
            });
        let row_rect = row.response.rect;
        self.row_rect = Some(row_rect);

        if !(s.enabled && self.tune_open) {
            self.tune_rect = None;
            return;
        }
        let gap = th::scaled(th::PARTIAL_CTRL_GAP_PX, scale);
        let panel = egui::Area::new(egui::Id::new("partials_overlay_tune"))
            .order(egui::Order::Foreground)
            .fixed_pos(row_rect.right_bottom() + egui::vec2(0.0, gap))
            .pivot(egui::Align2::RIGHT_TOP)
            .show(ctx, |ui| {
                ui.style_mut().override_font_id = Some(font.clone());
                ui.spacing_mut().slider_width = th::scaled(th::PARTIAL_TUNE_SLIDER_W, scale);
                egui::Frame::NONE
                    .fill(th::BG_RAISED)
                    .stroke(Stroke::new(th::scaled_stroke(th::STROKE_BORDER, scale), th::BORDER))
                    .inner_margin(margin)
                    .show(ui, |ui| {
                        egui::Grid::new("partials_overlay_tune_grid").show(ui, |ui| {
                            tune_label(ui, "Threshold", help::THRESHOLD);
                            ui.add(
                                egui::Slider::new(&mut s.rel_threshold_db, -100.0..=-20.0)
                                    .step_by(1.0)
                                    .custom_formatter(|v, _| format!("{:.0} dB", v)),
                            )
                            .on_hover_text(help::THRESHOLD);
                            ui.end_row();

                            tune_label(ui, "Gate", help::GATE);
                            let mut pct = s.gate_rel * 100.0;
                            if ui
                                .add(
                                    egui::Slider::new(&mut pct, 0.5..=10.0)
                                        .step_by(0.1)
                                        .custom_formatter(|v, _| format!("{:.1} %", v)),
                                )
                                .on_hover_text(help::GATE)
                                .changed()
                            {
                                s.gate_rel = pct / 100.0;
                            }
                            ui.end_row();

                            tune_label(ui, "Coast", help::COAST);
                            ui.add(
                                egui::Slider::new(&mut s.coast_hops, 0..=8)
                                    .custom_formatter(|v, _| format!("{} hops", v as u32)),
                            )
                            .on_hover_text(help::COAST);
                            ui.end_row();

                            tune_label(ui, "SC mode", help::SC_MODE);
                            ui.horizontal(|ui| {
                                if bar_button(ui, "Mono", s.sc_mode == 0, scale).on_hover_text(help::SC_MODE).clicked() {
                                    s.sc_mode = 0;
                                }
                                if bar_button(ui, "Stereo", s.sc_mode == 1, scale).on_hover_text(help::SC_MODE).clicked() {
                                    s.sc_mode = 1;
                                }
                            });
                            ui.end_row();

                            tune_label(ui, "Matcher", help::MATCHER);
                            ui.horizontal(|ui| {
                                if bar_button(ui, "Simple", s.matcher == 0, scale).on_hover_text(help::MATCHER).clicked() {
                                    s.matcher = 0;
                                }
                                if bar_button(ui, "Full", s.matcher == 1, scale).on_hover_text(help::MATCHER).clicked() {
                                    s.matcher = 1;
                                }
                            });
                            ui.end_row();

                            tune_label(ui, "Pruning", help::PRUNING);
                            ui.horizontal(|ui| {
                                if bar_button(ui, "Level", s.pruning == 0, scale).on_hover_text(help::PRUNING).clicked() {
                                    s.pruning = 0;
                                }
                                if bar_button(ui, "Mask", s.pruning == 1, scale).on_hover_text(help::PRUNING).clicked() {
                                    s.pruning = 1;
                                }
                            });
                            ui.end_row();

                            tune_label(ui, "Note tol", help::NOTE_TOL);
                            ui.add(
                                egui::Slider::new(&mut s.note_tol_cents, 10.0..=60.0)
                                    .step_by(1.0)
                                    .custom_formatter(|v, _| format!("{:.0} c", v)),
                            )
                            .on_hover_text(help::NOTE_TOL);
                            ui.end_row();

                            tune_label(ui, "Calm", help::CALM);
                            ui.horizontal(|ui| {
                                for d in CALM_DIVS {
                                    let button = bar_button(ui, &format!("1/{d}"), s.calm_div == d, scale);
                                    if button.on_hover_text(help::CALM).clicked() {
                                        s.calm_div = d;
                                    }
                                }
                                tune_label(ui, &calm_label(s.calm_div, host_bpm), help::CALM);
                            });
                            ui.end_row();

                            tune_label(ui, "Layers", help::LAYERS);
                            ui.horizontal(|ui| {
                                if bar_button(ui, "Bars", s.show_bars, scale).on_hover_text(help::LAYER_BARS).clicked() {
                                    s.show_bars = !s.show_bars;
                                }
                                if bar_button(ui, "Names", s.show_note_line, scale).on_hover_text(help::LAYER_NAMES).clicked() {
                                    s.show_note_line = !s.show_note_line;
                                }
                                if bar_button(ui, "Harmony", s.show_harmony, scale).on_hover_text(help::LAYER_HARMONY).clicked() {
                                    s.show_harmony = !s.show_harmony;
                                }
                            });
                            ui.end_row();

                            tune_label(ui, "Bar fill", help::BAR_FILL);
                            ui.add(
                                egui::Slider::new(&mut s.bar_fill, BAR_FILL_RANGE)
                                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                                    .custom_parser(|t| t.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)),
                            )
                            .on_hover_text(help::BAR_FILL);
                            ui.end_row();

                            tune_label(ui, "Bar decay", help::BAR_DECAY);
                            ui.add(
                                egui::Slider::new(&mut s.bar_decay_s, BAR_DECAY_RANGE)
                                    .custom_formatter(|v, _| format!("{:.1} s", v)),
                            )
                            .on_hover_text(help::BAR_DECAY);
                            ui.end_row();

                            tune_label(ui, "Key window", help::KEY_WINDOW);
                            ui.add(
                                egui::Slider::new(&mut s.key_window_s, KEY_WINDOW_RANGE)
                                    .logarithmic(true)
                                    .custom_formatter(|v, _| format!("{:.1} s", v)),
                            )
                            .on_hover_text(help::KEY_WINDOW);
                            ui.end_row();

                            tune_label(ui, "Centre window", help::CENTRE_WINDOW);
                            ui.add(
                                egui::Slider::new(&mut s.centre_window_s, CENTRE_WINDOW_RANGE)
                                    .logarithmic(true)
                                    .custom_formatter(|v, _| format!("{:.1} s", v)),
                            )
                            .on_hover_text(help::CENTRE_WINDOW);
                            ui.end_row();

                            tune_label(ui, "Now window", help::NOW_WINDOW);
                            ui.add(
                                egui::Slider::new(&mut s.now_window_s, NOW_WINDOW_RANGE)
                                    .custom_formatter(|v, _| format!("{:.1} s", v)),
                            )
                            .on_hover_text(help::NOW_WINDOW);
                            ui.end_row();
                        });
                    });
            });
        self.tune_rect = Some(panel.response.rect);
    }
}

/// Hover help of every Tune panel control, in one place so it can be reviewed and tested: what the
/// control does, what moving it does, and its default. Each at most 200 characters.
pub mod help {
    pub const THRESHOLD: &str = "Faintest partial tracked, in dB below the recent loudest peak. Up keeps only stronger ones, down adds fainter ones. Under Mask pruning it only weights quiet notes on screen. Default -60 dB.";
    pub const GATE: &str = "Least frequency window around where a track expects its peak (uncertain tracks look wider). Up follows bends but can swap partials, down breaks tracks more often. Default 3 %.";
    pub const COAST: &str = "Analysis hops a track carries on by prediction after losing its peak. Up bridges short dropouts but keeps dead tracks longer, down ends them sooner. Default 2.";
    pub const SC_MODE: &str = "How the sidechain is tracked: Mono follows the L+R mix, Stereo tracks left and right separately (SC L and SC R sources). The main input is not affected. Default Mono.";
    pub const MATCHER: &str = "How peaks are assigned to tracks. Simple: loudest first, each takes its nearest track. Full: the best overall pairing, for more CPU; differs where partials are close. Default Simple.";
    pub const PRUNING: &str = "Which peaks become tracks. Level: those above the Threshold setting. Mask: those rising above a hearing-based mask cast by the other peaks. Default Level.";
    pub const NOTE_TOL: &str = "How many cents a partial may be off an exact harmonic and still count toward a note. Up accepts detuned or stretched overtones, down is stricter. Default 30 c.";
    pub const CALM: &str = "Display smoothing as a note value at host tempo: how long a marker takes to appear and settle. Longer (1/4) is steadier, shorter (1/128) livelier. Default 1/32.";
    pub const LAYERS: &str = "What the Notes view draws besides the notes: aurora bars, the note-name line, and the chord and key readout. Each switches on its own. Default: Bars and Names on.";
    pub const LAYER_BARS: &str = "Soft vertical bars at recently heard notes, longer and brighter the more a note was heard. Notes view only. Default on.";
    pub const LAYER_NAMES: &str = "A line of note names at the bottom: a block per recently heard note, outlined while it sounds now. Notes view only. Default on.";
    pub const LAYER_HARMONY: &str = "Chord label under the note names (hover it for more) and key readout at the bottom left. Notes view only. Default off.";
    pub const BAR_FILL: &str = "How much of each semitone a bar fills, soft edge included. Up makes bars wider (at 100% neighbours just touch), down leaves wider gaps. Default 80%.";
    pub const BAR_DECAY: &str = "Time constant of the memory behind bars and note names: after a note stops it fades over several times this. Up remembers longer, down clears faster. Default 3 s.";
    pub const KEY_WINDOW: &str = "How far back the key readout's note set reaches: a note heard in this window counts for the mode. Up remembers rare notes longer, down forgets them sooner. Default 60 s.";
    pub const CENTRE_WINDOW: &str = "How far back the key readout looks for its centre, weighted to low notes. Shorter follows a changing bass root faster, longer is steadier. The note set keeps the Key window. Default 12 s.";
    pub const NOW_WINDOW: &str = "Memory of the chord label and the sounding-now outline. Up is steadier but drops old notes later; down drops them sooner but is slower to pick up quiet ones. Default 0.5 s.";

    /// Every Tune panel control (its label or button text) with its help.
    pub const ALL: [(&str, &str); 17] = [
        ("Threshold", THRESHOLD),
        ("Gate", GATE),
        ("Coast", COAST),
        ("SC mode", SC_MODE),
        ("Matcher", MATCHER),
        ("Pruning", PRUNING),
        ("Note tol", NOTE_TOL),
        ("Calm", CALM),
        ("Layers", LAYERS),
        ("Bars", LAYER_BARS),
        ("Names", LAYER_NAMES),
        ("Harmony", LAYER_HARMONY),
        ("Bar fill", BAR_FILL),
        ("Bar decay", BAR_DECAY),
        ("Key window", KEY_WINDOW),
        ("Centre window", CENTRE_WINDOW),
        ("Now window", NOW_WINDOW),
    ];
}

/// A dim Tune panel label with its hover help.
fn tune_label(ui: &mut egui::Ui, text: &str, help: &str) {
    ui.label(egui::RichText::new(text).color(th::LABEL_DIM)).on_hover_text(help);
}

/// Top-bar button style (lit = filled `BORDER` with `BG` text, unlit = `BG` with dim text).
fn bar_button(ui: &mut egui::Ui, label: &str, active: bool, scale: f32) -> egui::Response {
    let (fill, text) = if active { (th::BORDER, th::BG) } else { (th::BG, th::LABEL_DIM) };
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(text).size(th::scaled(th::FONT_SIZE_BUTTON, scale)))
            .fill(fill)
            .stroke(Stroke::new(th::scaled_stroke(th::STROKE_BORDER, scale), th::BORDER)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(hop: u64, tracks: &[(u32, PartialState)]) -> OverlayFrame {
        let mut f = OverlayFrame::EMPTY;
        f.hop = hop;
        f.count = tracks.len() as u16;
        for (i, &(id, state)) in tracks.iter().enumerate() {
            f.tracks[i] = CompactPartial { id, freq_hz: 440.0, amp_db: -20.0, state };
        }
        f
    }

    fn alpha_at(t: &TrailHistory, pos: usize, id: u32) -> f32 {
        let s = t.slot(pos);
        let i = t.find(s, id).unwrap();
        point_alpha(t.frames[s].tracks[i].state, t.runs[s][i])
    }

    #[test]
    fn born_and_dying_runs_ramp_linearly() {
        use PartialState::*;
        let mut t = TrailHistory::new();
        let seq = [Born, Born, Born, Active, Coasting, Dying, Dying];
        for (h, &st) in seq.iter().enumerate() {
            t.push(&frame(h as u64, &[(7, st)]));
        }
        t.push(&frame(seq.len() as u64, &[]));
        // Born run of 3 (back-filled): 1/4, 2/4, 3/4; then full.
        let a: Vec<f32> = (0..seq.len()).map(|p| alpha_at(&t, p, 7)).collect();
        let want = [0.25, 0.5, 0.75, 1.0, 1.0, 2.0 / 3.0, 1.0 / 3.0];
        for (g, w) in a.iter().zip(want) {
            assert!((g - w).abs() < 1e-6, "{a:?}");
        }
    }

    #[test]
    fn open_born_run_uses_default_fade_length() {
        let mut t = TrailHistory::new();
        t.push(&frame(0, &[(1, PartialState::Born)]));
        // Provisional length = default fade (2 hops): first Born frame at 1/3.
        assert!((alpha_at(&t, 0, 1) - 1.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn stale_hop_counter_clears() {
        let mut t = TrailHistory::new();
        t.push(&frame(10, &[(1, PartialState::Active)]));
        t.push(&frame(11, &[(1, PartialState::Active)]));
        t.push(&frame(3, &[(1, PartialState::Active)]));
        assert_eq!(t.len(), 1);
        assert_eq!(t.latest().unwrap().hop, 3);
    }

    #[test]
    fn hop_gap_restarts_born_run() {
        let mut t = TrailHistory::new();
        // A Born run of 3 (longer than the 2-hop provisional default), then a gap.
        t.push(&frame(0, &[(1, PartialState::Born)]));
        t.push(&frame(1, &[(1, PartialState::Born)]));
        t.push(&frame(2, &[(1, PartialState::Born)]));
        // Provisional while open: the first frame's length is still the default fade.
        assert_eq!(t.runs[t.slot(0)][0].len, 2);
        t.push(&frame(4, &[(1, PartialState::Born)])); // hop 3 dropped
        let s = t.slot(3);
        assert_eq!(t.runs[s][0].idx, 0, "run continued across a hop gap");
        // The run before the gap was finalised at its real length, 3, on every frame.
        assert_eq!(t.runs[t.slot(2)][0].idx, 2);
        for pos in 0..3 {
            assert_eq!(t.runs[t.slot(pos)][0].len, 3, "frame {pos} not finalised");
        }
    }
}
