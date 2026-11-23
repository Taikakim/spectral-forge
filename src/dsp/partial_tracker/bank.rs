//! Lazy per-channel tracker bank owned by the `Pipeline`.
//!
//! Holds two main-input trackers (one per channel) and two sidechain trackers (wired up
//! in a later task). A tracker only runs while some consumer needs partials; a rising
//! edge of that demand (inactive -> active) resets the affected trackers so stale tracks
//! from before the gap never leak out as coasting ghosts.

use num_complex::Complex;

use super::tracker::PartialTracker;
use super::types::{Partial, TrackerConfig};
use crate::dsp::modules::{module_spec, ModuleType};

/// True when the main-input tracker must run this block: any slot's spec asks for
/// partials, or the (dev) overlay is visible.
pub fn partials_gate(slot_types: &[ModuleType; 9], overlay_active: bool) -> bool {
    overlay_active || slot_types.iter().any(|&ty| module_spec(ty).needs_partials)
}

/// Two main-input trackers (L/R or M/S channels 0/1) and two sidechain trackers.
pub struct PartialTrackerBank {
    main: [PartialTracker; 2],
    // Sidechain trackers are driven by the pipeline from Task 4 on.
    #[allow(dead_code)]
    sc: [PartialTracker; 2],
    sample_rate: f32,
    fft_size: usize,
    was_active_main: bool,
    was_active_sc: bool,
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
            sample_rate: 48_000.0,
            fft_size: 2048,
            was_active_main: false,
            was_active_sc: false,
        }
    }

    /// Kills every track and adopts the new sample rate / FFT size. Never allocates.
    pub fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.fft_size = fft_size;
        for t in self.main.iter_mut().chain(self.sc.iter_mut()) {
            t.reset(sample_rate, fft_size);
        }
    }

    /// Call once per block before any hop. A rising edge (false -> true) of either
    /// activity flag resets the trackers it governs.
    pub fn begin_block(&mut self, main_active: bool, sc_active: bool) {
        if main_active && !self.was_active_main {
            for t in self.main.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
        }
        if sc_active && !self.was_active_sc {
            for t in self.sc.iter_mut() {
                t.reset(self.sample_rate, self.fft_size);
            }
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
}
