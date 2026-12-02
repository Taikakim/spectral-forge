//! Lazy per-channel tracker bank owned by the `Pipeline`.
//!
//! Holds two main-input trackers (one per channel) and two sidechain trackers (wired up
//! in a later task). A tracker only runs while some consumer needs partials; a rising
//! edge of that demand (inactive -> active) resets the affected trackers so stale tracks
//! from before the gap never leak out as coasting ghosts.

use num_complex::Complex;

use super::sc_ring::ScPartialRing;
use super::tracker::PartialTracker;
use super::types::{Partial, ScTrackMode, TrackerConfig};
use crate::dsp::modules::{module_spec, ModuleType};
use crate::dsp::pipeline::MAX_NUM_BINS;

/// True when the main-input tracker must run this block: any slot's spec asks for
/// partials, or the (dev) overlay is visible.
pub fn partials_gate(slot_types: &[ModuleType; 9], overlay_active: bool) -> bool {
    overlay_active || slot_types.iter().any(|&ty| module_spec(ty).needs_partials)
}

/// True when the sidechain trackers must run this block (spec §6.1): an aux input is
/// present AND either the open overlay shows a sidechain source or some slot's spec asks
/// for partials (`needs_partials` is the slot-side proxy for "needs sidechain partials").
pub fn sc_partials_gate(
    slot_types: &[ModuleType; 9],
    overlay_active: bool,
    overlay_shows_sidechain: bool,
    has_aux: bool,
) -> bool {
    has_aux
        && ((overlay_active && overlay_shows_sidechain)
            || slot_types.iter().any(|&ty| module_spec(ty).needs_partials))
}

/// Two main-input trackers (L/R or M/S channels 0/1) and two sidechain trackers.
pub struct PartialTrackerBank {
    main: [PartialTracker; 2],
    /// Sidechain trackers: Mono uses `sc[0]` on the mid; Stereo uses `sc[ch]` per channel.
    sc: [PartialTracker; 2],
    /// This block's sidechain partial frames, read back by main hop index.
    sc_ring: ScPartialRing,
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
        self.sc_ring.clear();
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
        self.sc_block_active = sc_active;
        if main_active && !self.was_active_main {
            for t in self.main.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            self.epoch = self.epoch.wrapping_add(1);
        }
        if sc_active && !self.was_active_sc {
            for t in self.sc.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
            self.epoch = self.epoch.wrapping_add(1);
        }
        self.was_active_main = main_active;
        self.was_active_sc = sc_active;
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

    /// Maximum sidechain hops stored per block.
    pub fn sc_capacity(&self) -> usize {
        self.sc_ring.capacity()
    }

    /// Number of sidechain hops stored this block.
    pub fn sc_len(&self) -> usize {
        self.sc_ring.len()
    }
}
