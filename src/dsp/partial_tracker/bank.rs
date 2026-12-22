//! Lazy per-channel tracker bank owned by the `Pipeline`.
//!
//! Holds two main-input trackers (one per channel) and two sidechain trackers. A tracker only
//! runs while some consumer needs partials; a rising edge of that demand (inactive -> active)
//! resets the affected trackers so stale tracks from before the gap never leak out as coasting
//! ghosts.
//!
//! The note layer (`note_tracker`) sits on top: one `NoteTracker` per partial tracker, run only
//! while `notes_gate` is open (which implies the partial gates), reset whenever the partial
//! tracker it reads is reset (its member ids restart) and on its own rising edge. Sidechain notes
//! go through `ScNoteRing`, the twin of the partial ring, read back by main hop index.

use num_complex::Complex;

use super::sc_ring::ScPartialRing;
use crate::dsp::note_tracker::{Note, NoteConfig, NoteTracker, ScNoteRing};
use super::tracker::PartialTracker;
use super::types::{Partial, ScTrackMode, TrackerConfig};
use crate::dsp::modules::{module_spec, ModuleType};
use crate::dsp::pitch_hub::HubRequests;
use crate::dsp::pipeline::MAX_NUM_BINS;

/// True when the main-input tracker must run this block: any slot's spec asks for
/// partials or notes (`needs_notes` implies `needs_partials`), or the (dev) overlay is visible
/// (in either view: the Notes view is built from the partials), or the pitch hub needs the main
/// notes (`req`).
pub fn partials_gate(slot_types: &[ModuleType; 9], overlay_active: bool, req: HubRequests) -> bool {
    overlay_active
        || req.needs_main_notes()
        || slot_types.iter().any(|&ty| {
            let spec = module_spec(ty);
            spec.needs_partials || spec.needs_notes
        })
}

/// True when the note layer must run this block: any slot's spec asks for notes, or the overlay
/// is visible AND shows the Notes view (the caller passes `overlay_active && view == Notes`
/// as `overlay_notes_view`), or the pitch hub needs the main notes (`req`). Whenever this is true,
/// `partials_gate` is true as well.
pub fn notes_gate(slot_types: &[ModuleType; 9], overlay_notes_view: bool, req: HubRequests) -> bool {
    overlay_notes_view || req.needs_main_notes() || slot_types.iter().any(|&ty| module_spec(ty).needs_notes)
}

/// True when the sidechain trackers must run this block (spec §6.1): an aux input is
/// present AND either the open overlay shows a sidechain source or some slot's spec asks
/// for partials or notes (`needs_partials` / `needs_notes` are the slot-side proxy for "needs
/// sidechain partials"), or the pitch hub reads sidechain notes (`req.sc_notes`).
pub fn sc_partials_gate(
    slot_types: &[ModuleType; 9],
    overlay_active: bool,
    overlay_shows_sidechain: bool,
    has_aux: bool,
    req: HubRequests,
) -> bool {
    has_aux
        && (req.sc_notes
            || (overlay_active && overlay_shows_sidechain)
            || slot_types.iter().any(|&ty| {
                let spec = module_spec(ty);
                spec.needs_partials || spec.needs_notes
            }))
}

/// Two main-input trackers (L/R or M/S channels 0/1) and two sidechain trackers.
pub struct PartialTrackerBank {
    main: [PartialTracker; 2],
    /// Sidechain trackers: Mono uses `sc[0]` on the mid; Stereo uses `sc[ch]` per channel.
    sc: [PartialTracker; 2],
    /// This block's sidechain partial frames, read back by main hop index.
    sc_ring: ScPartialRing,
    /// Note layer: one tracker per partial tracker above (main L/R or M/S, sidechain per mode).
    /// Run only while the notes gate is open; reset on every reset of the partial tracker they
    /// read (their member ids refer to its ids) and on their own rising edge. Boxed: a
    /// `NoteTracker` is ~40 KB inline, and the bank is moved by value into `Pipeline`; allocated
    /// once in `new()`, never on the audio thread.
    notes_main: [Box<NoteTracker>; 2],
    notes_sc: [Box<NoteTracker>; 2],
    /// This block's sidechain note frames, read back by main hop index (twin of `sc_ring`).
    sc_note_ring: ScNoteRing,
    note_cfg: NoteConfig,
    /// Whether main / sidechain notes run this block (set by `begin_block_notes`).
    notes_main_active: bool,
    notes_sc_active: bool,
    was_notes_main: bool,
    was_notes_sc: bool,
    /// Complex mid scratch for Mono sidechain tracking.
    mid_scratch: Vec<Complex<f32>>,
    sc_mode: ScTrackMode,
    /// Whether sidechain tracking is active this block (set by `begin_block`).
    sc_block_active: bool,
    sample_rate: f32,
    fft_size: usize,
    was_active_main: bool,
    was_active_sc: bool,
    /// Bumped on every tracker reset (explicit `reset`, gate rising edge, sidechain mode
    /// switch). Track ids restart at 0 on a reset, so the overlay adds a hop gap whenever
    /// this changes and the GUI never joins an old id N to an unrelated new id N.
    epoch: u64,
}

impl Default for PartialTrackerBank {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialTrackerBank {
    /// Allocates all four trackers; call off the audio thread.
    pub fn new() -> Self {
        Self {
            main: [PartialTracker::new(), PartialTracker::new()],
            sc: [PartialTracker::new(), PartialTracker::new()],
            sc_ring: ScPartialRing::new(),
            notes_main: [Box::new(NoteTracker::new()), Box::new(NoteTracker::new())],
            notes_sc: [Box::new(NoteTracker::new()), Box::new(NoteTracker::new())],
            sc_note_ring: ScNoteRing::new(),
            note_cfg: NoteConfig::default(),
            notes_main_active: false,
            notes_sc_active: false,
            was_notes_main: false,
            was_notes_sc: false,
            mid_scratch: vec![Complex::new(0.0, 0.0); MAX_NUM_BINS],
            sc_mode: ScTrackMode::Mono,
            sc_block_active: false,
            sample_rate: 48_000.0,
            fft_size: 2048,
            was_active_main: false,
            was_active_sc: false,
            epoch: 0,
        }
    }

    /// Kills every track and adopts the new sample rate / FFT size. Never allocates.
    pub fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.fft_size = fft_size;
        for t in self.main.iter_mut().chain(self.sc.iter_mut()) {
            t.reset(sample_rate, fft_size);
        }
        for t in self.notes_main.iter_mut().chain(self.notes_sc.iter_mut()) {
            t.reset(sample_rate, fft_size);
        }
        self.sc_ring.clear();
        self.sc_note_ring.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Reset counter: changes whenever any tracker in the bank was reset (ids restarted).
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Call once per block before any hop. A rising edge (false -> true) of either
    /// activity flag resets the trackers it governs. Also clears the sidechain ring.
    pub fn begin_block(&mut self, main_active: bool, sc_active: bool) {
        self.sc_ring.clear();
        self.sc_note_ring.clear();
        self.sc_block_active = sc_active;
        if main_active && !self.was_active_main {
            for t in self.main.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            for t in self.notes_main.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            self.epoch = self.epoch.wrapping_add(1);
        }
        if sc_active && !self.was_active_sc {
            for t in self.sc.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            for t in self.notes_sc.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            self.epoch = self.epoch.wrapping_add(1);
        }
        self.was_active_main = main_active;
        self.was_active_sc = sc_active;
    }

    /// Call once per block right after `begin_block`, with the notes gate (`notes_gate`) and
    /// whether the sidechain note layer runs (`notes_gate` AND sidechain tracking active). A rising
    /// edge of either flag resets the note trackers it governs (they were not being updated, so
    /// their notes are stale). Notes read the partial trackers: the caller must keep both partial
    /// gates open whenever these are (`partials_gate`, `sc_partials_gate` imply it).
    pub fn begin_block_notes(&mut self, main_notes: bool, sc_notes: bool) {
        self.notes_main_active = main_notes;
        self.notes_sc_active = sc_notes;
        if main_notes && !self.was_notes_main {
            for t in self.notes_main.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            self.epoch = self.epoch.wrapping_add(1);
        }
        if sc_notes && !self.was_notes_sc {
            for t in self.notes_sc.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            self.epoch = self.epoch.wrapping_add(1);
        }
        self.was_notes_main = main_notes;
        self.was_notes_sc = sc_notes;
    }

    /// Runs the note layer of main channel `ch` (clamped to 0..=1) on that channel's partials
    /// of the hop just tracked by `process_main`. Never allocates.
    pub fn process_main_notes(&mut self, ch: usize) -> &[Note] {
        let ch = ch.min(1);
        self.notes_main[ch].process_hop(self.main[ch].partials(), &self.note_cfg)
    }

    /// The notes of main channel `ch` from its last hop.
    pub fn main_notes(&self, ch: usize) -> &[Note] {
        self.notes_main[ch.min(1)].notes()
    }

    /// The note-layer tunables (defaults until set).
    pub fn note_config(&self) -> &NoteConfig {
        &self.note_cfg
    }

    pub fn set_note_config(&mut self, cfg: NoteConfig) {
        self.note_cfg = cfg;
    }

    /// Applies the live (dev) note tolerance, in cents, to the note config: clamped to 10..=60
    /// (NaN gives the default 30). Call once per block. Never allocates.
    pub fn set_note_tol_cents(&mut self, raw: f32) {
        self.note_cfg.tol_cents = super::note_tol_from_live(raw);
    }

    /// Runs main-input tracker `ch` (clamped to 0..=1) on one dry half-spectrum.
    pub fn process_main(
        &mut self,
        ch: usize,
        bins: &[Complex<f32>],
        cfg: &TrackerConfig,
    ) -> &[Partial] {
        self.main[ch.min(1)].process_hop(bins, cfg)
    }

    /// The partials of main-input tracker `ch` from its last hop.
    pub fn main_partials(&self, ch: usize) -> &[Partial] {
        self.main[ch.min(1)].partials()
    }

    /// Switching Mono <-> Stereo restarts the sidechain trackers (their tracks mean
    /// different signals in the two modes). Never allocates.
    fn sync_sc_mode(&mut self, mode: ScTrackMode) {
        if mode != self.sc_mode {
            self.sc_mode = mode;
            for t in self.sc.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            for t in self.notes_sc.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            self.epoch = self.epoch.wrapping_add(1);
        }
    }

    /// Stereo mode: tracks sidechain channel `ch` (clamped to 0..=1) and pushes its frame
    /// into the ring. Call once per hop per channel, in channel order.
    pub fn process_sc(&mut self, ch: usize, bins: &[Complex<f32>], cfg: &TrackerConfig) {
        self.sync_sc_mode(cfg.sc_mode);
        let ch = ch.min(1);
        let out = self.sc[ch].process_hop(bins, cfg);
        self.sc_ring.push(ch, out);
        if self.notes_sc_active {
            let notes = self.notes_sc[ch].process_hop(out, &self.note_cfg);
            self.sc_note_ring.push(ch, notes);
        }
    }

    /// Mono mode: tracks the complex mid `(L+R)/sqrt(2)` with sidechain tracker 0 and
    /// pushes the same frame as both channel 0 and channel 1. Call once per hop, after
    /// both channels' FFTs are available.
    pub fn process_sc_mono(&mut self, l: &[Complex<f32>], r: &[Complex<f32>], cfg: &TrackerConfig) {
        self.sync_sc_mode(cfg.sc_mode);
        let n = l.len().min(r.len()).min(self.mid_scratch.len());
        for k in 0..n {
            self.mid_scratch[k] = (l[k] + r[k]) * std::f32::consts::FRAC_1_SQRT_2;
        }
        let out = self.sc[0].process_hop(&self.mid_scratch[..n], cfg);
        self.sc_ring.push(0, out);
        self.sc_ring.push(1, out);
        if self.notes_sc_active {
            let notes = self.notes_sc[0].process_hop(out, &self.note_cfg);
            self.sc_note_ring.push(0, notes);
            self.sc_note_ring.push(1, notes);
        }
    }

    /// Sidechain partials of hop `hop_in_block` for pipeline channel `ch`. The hop index
    /// clamps to the last stored frame. When tracking is active this block but the ring is
    /// still empty (the sidechain STFT completed no hop yet, since its hop phase can differ
    /// from the main STFT's), returns the sidechain tracker's last partials instead. Empty
    /// when sidechain tracking is not active (no aux / gate off).
    pub fn sc_frame(&self, hop_in_block: usize, ch: usize) -> &[Partial] {
        if !self.sc_ring.is_empty() {
            return self.sc_ring.frame(hop_in_block, ch);
        }
        if !self.sc_block_active {
            return &[];
        }
        match self.sc_mode {
            ScTrackMode::Mono => self.sc[0].partials(),
            ScTrackMode::Stereo => self.sc[ch.min(1)].partials(),
        }
    }

    /// Sidechain notes of hop `hop_in_block` for pipeline channel `ch`; same hop-index rules as
    /// `sc_frame` (clamps to the last stored frame; before the ring has a frame, the sidechain
    /// note tracker's last notes; empty when sidechain notes do not run this block).
    pub fn sc_notes_frame(&self, hop_in_block: usize, ch: usize) -> &[Note] {
        if !self.sc_note_ring.is_empty() {
            return self.sc_note_ring.frame(hop_in_block, ch);
        }
        if !self.notes_sc_active {
            return &[];
        }
        match self.sc_mode {
            ScTrackMode::Mono => self.notes_sc[0].notes(),
            ScTrackMode::Stereo => self.notes_sc[ch.min(1)].notes(),
        }
    }

    /// Maximum sidechain hops stored per block.
    pub fn sc_capacity(&self) -> usize {
        self.sc_ring.capacity()
    }

    /// Number of sidechain hops stored this block.
    pub fn sc_len(&self) -> usize {
        self.sc_ring.len()
    }
}
