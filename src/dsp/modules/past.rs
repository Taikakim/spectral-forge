//! Past module — read-only consumer of `HistoryBuffer` (Phase 5b.1).
//!
//! Five sub-modes:
//! 1. Granular Window — selectively replay a band from history.
//! 2. Decay Sorter — reorder bins by decay/stability/area summary stat.
//! 3. Spectral Convolution — point-wise multiply with a delayed self.
//! 4. Reverse — read history at a backward read position.
//! 5. Stretch — read history at a fractional rate, with phase rotation.
//!
//! All modes accept curves [AMOUNT, TIME, THRESHOLD, SPREAD, MIX] and
//! respect MIX as a per-bin wet/dry blend. State is per-channel.

use num_complex::Complex;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::dsp::history_buffer::HistoryBuffer;
use crate::dsp::modules::{
    CurveLayout, GainMode, ModuleContext, ModuleType, SpectralModule,
};
use crate::dsp::phase::PhaseRotator;
use crate::params::{FxChannelTarget, StereoLink};
use super::freeze::curve_gain_to_threshold_lin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PastMode {
    #[default]
    Granular,
    DecaySorter,
    Convolution,
    Reverse,
    Stretch,
}

impl TryFrom<u8> for PastMode {
    type Error = ();
    fn try_from(b: u8) -> Result<Self, ()> {
        match b {
            0 => Ok(Self::Granular),
            1 => Ok(Self::DecaySorter),
            2 => Ok(Self::Convolution),
            3 => Ok(Self::Reverse),
            4 => Ok(Self::Stretch),
            _ => Err(()),
        }
    }
}

/// Per-mode `CurveLayout` for Past. See
/// docs/superpowers/specs/2026-05-04-past-module-ux-design.md §1 + §4.
///
/// Wired via `active_layout: Some(past::active_layout)` on the Past
/// `ModuleSpec` literal (Task 7).
///
/// SPREAD (curve 3) is now active in EVERY mode, applying a continuous
/// 3-tap frequency-axis smear to whatever each mode produces (E-2).
pub fn active_layout(mode: u8) -> CurveLayout {
    match PastMode::try_from(mode).unwrap_or(PastMode::Granular) {
        PastMode::Granular => CurveLayout {
            active:          &[0, 1, 2, 3, 4],
            label_overrides: &[(0, "Blend"), (1, "Age"), (2, "Threshold"), (3, "Smear"), (4, "Mix")],
            help_for:        granular_help_for,
            mode_overview:   None,
        },
        PastMode::DecaySorter => CurveLayout {
            active:          &[0, 2, 3, 4],
            label_overrides: &[(0, "Level"), (2, "Threshold"), (3, "Smooth"), (4, "Mix")],
            help_for:        decay_sorter_help_for,
            mode_overview:   None,
        },
        PastMode::Convolution => CurveLayout {
            active:          &[0, 1, 2, 3, 4],
            label_overrides: &[(0, "Depth"), (1, "Delay"), (2, "Threshold"), (3, "Kernel"), (4, "Mix")],
            help_for:        convolution_help_for,
            mode_overview:   None,
        },
        PastMode::Reverse => CurveLayout {
            active:          &[0, 2, 3, 4],
            label_overrides: &[(0, "Keep"), (2, "Threshold"), (3, "Smear"), (4, "Mix")],
            help_for:        reverse_help_for,
            mode_overview:   None,
        },
        PastMode::Stretch => CurveLayout {
            active:          &[0, 3, 4],
            label_overrides: &[(0, "Keep"), (3, "Smear"), (4, "Mix")],
            help_for:        stretch_help_for,
            mode_overview:   None,
        },
    }
}

fn granular_help_for(curve_idx: u8) -> &'static str {
    match curve_idx {
        0 => "Granular · Blend — how much of the past bin replaces the current one, on bins above Threshold. 100% = only the past. Upstream crystallization adds to it.",
        1 => "Granular · Age — per-bin lookback into history. 0% = newest frame, 100% = the oldest the buffer holds (History Depth); dry until the buffer has filled.",
        2 => "Granular · Threshold — bins quieter than this now pass through unchanged. A fresh slot loads at about -60 dBFS.",
        3 => "Granular · Smear — spreads the past read over 3 bins, keeping its energy. 0% = sharp, 100% = each bin takes the mean power of itself and its neighbours.",
        4 => "Granular · Mix — per-bin wet/dry between the input and the Blend result. 0% = dry.",
        _ => "",
    }
}

fn decay_sorter_help_for(curve_idx: u8) -> &'static str {
    match curve_idx {
        0 => "DecaySorter · Level — per-bin gain on the sorted signal, taken from the bin it came from. 100% = unity.",
        2 => "DecaySorter · Threshold — bins quieter than this are left out of the sort. A fresh slot loads at about -60 dBFS.",
        3 => "DecaySorter · Smooth — spreads the sorted output over 3 bins, keeping its energy. 0% = sharp sort boundaries, 100% = mean power of 3 bins: a softer step.",
        4 => "DecaySorter · Mix — per-bin wet/dry of the sorted output against the input. 0% = dry.",
        _ => "",
    }
}

fn convolution_help_for(curve_idx: u8) -> &'static str {
    match curve_idx {
        0 => "Convolution · Depth — level from now (0%) to the geometric mean of now and past (100%, at most +6 dB). Above 0% the past phase is added. Scaled by flux if present.",
        1 => "Convolution · Delay — per-bin age of the past frame. 0% = newest, 100% = the oldest the buffer holds (History Depth); dry until the buffer has filled.",
        2 => "Convolution · Threshold — bins quieter than this now pass through unchanged. A fresh slot loads at about -60 dBFS.",
        3 => "Convolution · Kernel — widens the past read over 3 bins, keeping its energy. 0% = single bin, 100% = mean power of 3 bins: broader spectral self-resonance.",
        4 => "Convolution · Mix — per-bin wet/dry between the input and the convolved bin. 0% = dry.",
        _ => "",
    }
}

fn reverse_help_for(curve_idx: u8) -> &'static str {
    match curve_idx {
        0 => "Reverse · Keep — per-bin level of the reversed read. 100% = as recorded.",
        2 => "Reverse · Threshold — bins quieter than this now pass through unchanged. A fresh slot loads at about -60 dBFS.",
        3 => "Reverse · Smear — spreads the reversed read over 3 bins, keeping its energy. 0% = sharp, 100% = mean power of each bin and its two neighbours.",
        4 => "Reverse · Mix — per-bin wet/dry between the input and the reversed read. 0% = dry.",
        _ => "",
    }
}

fn stretch_help_for(curve_idx: u8) -> &'static str {
    match curve_idx {
        0 => "Stretch · Keep — per-bin level of the stretched read. 100% = as recorded; 0% leaves the input.",
        3 => "Stretch · Smear — spreads the stretched read over 3 bins, keeping its energy. 0% = sharp, 100% = mean power of 3 bins, at the cost of transient definition.",
        4 => "Stretch · Mix — per-bin wet/dry between the input and the stretched read. 0% = dry.",
        _ => "",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SortKey {
    #[default]
    Decay,
    Stability,
    Area,
}

/// Decay sorter operates on the lowest 256 bins only. Sorting all
/// MAX_NUM_BINS (8193 at fft=16384) is O(n log n) per block per channel
/// and not worth the cost — perceptually significant decay-time
/// material lives in the lower bands.
const MAX_SORT_BINS: usize = 256;
/// Public alias of `MAX_SORT_BINS` so `Pipeline` can clamp `floor_bin` against it
/// without reaching into the private const. Keep in sync with `MAX_SORT_BINS`.
pub const MAX_SORT_BINS_PUB: usize = MAX_SORT_BINS;
const MAX_NUM_BINS_LOCAL: usize = crate::dsp::pipeline::MAX_NUM_BINS;

/// Stretch rate clamps. Keep the FloatParam range (build.rs) and this kernel
/// clamp aligned. The 0.05 floor prevents the read-pointer from freezing;
/// user-facing musical range is 0.25..4.0 (see spec §7.1).
const STRETCH_RATE_MIN: f32 = 0.05;
const STRETCH_RATE_MAX: f32 = 4.0;

/// Convolution: the delayed bin counts for at most this many times the current bin's magnitude,
/// so a loud past cannot lift a quiet present by more than 6 dB (the output is their geometric mean).
const CONV_MAX_RATIO: f32 = 4.0;

/// SPREAD/Smear on a history read: move bin `k`'s power toward the mean power of bins
/// `k-1..=k+1`, keeping bin `k`'s phase (the louder neighbour's if bin `k` is empty). Summed over the spectrum this preserves energy at any
/// FFT size; a complex average of the neighbours does not, because adjacent bins of a windowed
/// partial are in anti-phase and cancel (-6 dB at Smear 100 %).
#[inline]
fn smear_bin(frame: &[Complex<f32>], k: usize, smear: f32) -> Complex<f32> {
    let centre = frame[k];
    if smear <= 0.0 || k == 0 || k + 1 >= frame.len() { return centre; }
    let power = centre.norm_sqr();
    let mean = (frame[k - 1].norm_sqr() + power + frame[k + 1].norm_sqr()) / 3.0;
    let out = (power + (mean - power) * smear).max(0.0).sqrt();
    if power > 1e-20 { return centre * (out / power.sqrt()); }
    // An empty centre has no phase of its own; a fixed 0 would repeat on every hop.
    let (a, b) = (frame[k - 1], frame[k + 1]);
    let donor = if a.norm_sqr() >= b.norm_sqr() { a } else { b };
    let donor_mag = donor.norm();
    if donor_mag > 0.0 { donor * (out / donor_mag) } else { Complex::new(0.0, 0.0) }
}

/// TIME curve (0..1) to a history age in frames: 1.0 is the oldest frame the buffer holds.
#[inline]
fn time_to_age(time: f32, hist: &HistoryBuffer) -> usize {
    (time.clamp(0.0, 1.0) * hist.capacity_frames().saturating_sub(1) as f32).round() as usize
}

/// Mode-specific scalar controls for Past. Replaces the curve-averaging hacks
/// in Reverse and Stretch with honest per-slot scalars; gates the soft-clip
/// post-pass; carries the DecaySorter floor.
///
/// Note: `Default` returns all-zeros for `..Default::default()` partial-update
/// syntax in tests. Production code (Pipeline wiring in Task 12) should use
/// `safe_default()` as the base and apply param overrides on top, never `Default`.
///
/// See docs/superpowers/specs/2026-05-04-past-module-ux-design.md §2 + §3.
#[derive(Clone, Copy, Debug, Default)]
pub struct PastScalars {
    /// DecaySorter destination-bin floor (DecaySorter only). Pipeline clamps to
    /// `[1, num_bins - MAX_SORT_BINS]` so DC stays untouched. Default 10 ≈ 230 Hz
    /// at fft 2048 / 48 kHz, matching the legacy hardcoded value.
    pub floor_bin:     usize,
    /// Reverse window length in **frames** (Pipeline converts seconds → frames each block).
    pub window_frames: u32,
    /// Stretch read rate. 1.0 = unity. Param range is 0.05..4.0 (the 0.05 floor
    /// prevents pointer freeze; user-facing musical range is 0.25..4.0 — see spec §7.1).
    pub rate:          f32,
    /// Stretch dither amount (0..1, normalised — Pipeline divides %-param by 100).
    pub dither:        f32,
}

impl PastScalars {
    /// Conservative default that's musically inert (rate=1.0 means stretch is no-op,
    /// window=1 frame is the smallest legal value).
    pub fn safe_default() -> Self {
        Self {
            floor_bin:     10,
            window_frames: 1,
            rate:          1.0,
            dither:        0.0,
        }
    }
}

pub struct PastModule {
    mode: PastMode,
    sort_key: SortKey,
    rotator: PhaseRotator,

    /// Per-channel state. Index 0 = L / Mid / mono; 1 = R / Side.
    channels: [PastChannelState; 2],

    /// Current FFT size (used to derive bin-centre frequencies for Stretch).
    fft_size: usize,
    sample_rate: f32,

    /// Mode-specific scalar controls. Set per-block from Pipeline.
    scalars: PastScalars,

    #[cfg(any(test, feature = "probe"))]
    last_probe: crate::dsp::modules::ProbeSnapshot,
}

struct PastChannelState {
    /// Reverse mode: cumulative read offset (frames back, increments each hop).
    reverse_read_offset: u32,

    /// Stretch mode: fractional read position (frames back). Updated by
    /// `read_phase += hop_per_hop_rate`.
    stretch_read_phase: f64,

    /// Decay sorter: cached sort order — indices of MAX_SORT_BINS bins
    /// ordered by ascending sort key.
    sort_order: Vec<u32>,

    /// Decay sorter: cached scratch for assigning output bin slots.
    sort_scratch: Vec<Complex<f32>>,

    /// Stretch xorshift32 seed for hash-driven phase dither (avoids comb-filter
    /// "tape head" artifacts at fractional read rates).
    stretch_rng: u32,
}

impl PastChannelState {
    fn new() -> Self {
        Self {
            reverse_read_offset: 0,
            stretch_read_phase: 0.0,
            sort_order: vec![0; MAX_SORT_BINS],
            sort_scratch: vec![Complex::new(0.0, 0.0); MAX_NUM_BINS_LOCAL],
            stretch_rng: 0xA5A5_A5A5,
        }
    }
}

impl PastModule {
    pub fn new(sample_rate: f32, fft_size: usize) -> Self {
        Self {
            mode: PastMode::default(),
            sort_key: SortKey::default(),
            rotator: PhaseRotator::new(),
            channels: [PastChannelState::new(), PastChannelState::new()],
            fft_size,
            sample_rate,
            scalars: PastScalars::safe_default(),
            #[cfg(any(test, feature = "probe"))]
            last_probe: crate::dsp::modules::ProbeSnapshot::default(),
        }
    }

    /// Per-block setter for mode-specific scalars (window_frames, rate, dither,
    /// floor_bin). Replaces the curve-averaging hacks documented in
    /// docs/superpowers/specs/2026-05-04-past-module-ux-design.md §1.4.
    pub fn set_scalars(&mut self, scalars: PastScalars) { self.scalars = scalars; }

    /// Accessor for current scalars (used in tests and by GUI for echo).
    pub fn scalars(&self) -> PastScalars { self.scalars }

    /// Per-block setter, called from FxMatrix::set_past_modes via the per-block
    /// snapshot in pipeline.rs. On a real change of mode we clear per-channel
    /// state so cross-mode artefacts (Reverse offset, Stretch read phase, sort
    /// scratch) don't leak into the new mode.
    pub fn set_mode(&mut self, mode: PastMode) {
        if self.mode != mode {
            self.mode = mode;
            self.clear_channel_state();
        }
    }

    /// Per-block setter, called from FxMatrix::set_past_sort_keys via the
    /// per-block snapshot in pipeline.rs.
    pub fn set_sort_key(&mut self, key: SortKey) { self.sort_key = key; }

    fn clear_channel_state(&mut self) {
        for s in &mut self.channels {
            s.reverse_read_offset = 0;
            s.stretch_read_phase = 0.0;
            s.stretch_rng = 0xA5A5_A5A5;
            for v in &mut s.sort_order { *v = 0; }
            for v in &mut s.sort_scratch { *v = Complex::new(0.0, 0.0); }
        }
    }
}

impl SpectralModule for PastModule {
    fn process(
        &mut self,
        channel: usize,
        _stereo_link: StereoLink,
        _target: FxChannelTarget,
        bins: &mut [Complex<f32>],
        _sidechain: Option<&[f32]>,
        curves: &[&[f32]],
        suppression_out: &mut [f32],
        _physics: Option<&mut crate::dsp::bin_physics::BinPhysics>,
        ctx: &ModuleContext<'_>,
    ) {
        debug_assert_eq!(curves.len(), 5, "Past expects 5 curves");
        // TODO(5b2.5+): once kernels write to the full read range, decide whether
        // FxChannelTarget::Mid/Side gating is needed here. Current stubs are no-op.
        // Conservative defaults if curves are missing (should never happen).
        let amount    = curves.get(0).map(|c| &c[..]).unwrap_or(&[]);
        let time      = curves.get(1).map(|c| &c[..]).unwrap_or(&[]);
        let threshold = curves.get(2).map(|c| &c[..]).unwrap_or(&[]);
        let spread    = curves.get(3).map(|c| &c[..]).unwrap_or(&[]);
        let mix       = curves.get(4).map(|c| &c[..]).unwrap_or(&[]);

        // Suppression: Past is mostly additive/replacement — clear to 0.0.
        for v in suppression_out.iter_mut() { *v = 0.0; }

        let history = match ctx.history { Some(h) => h, None => return };

        #[cfg(any(test, feature = "probe"))]
        {
            // TIME is a normalized [0..1] fraction of the buffer's total temporal
            // depth; multiplying by `total_seconds` converts it to audible-units
            // for calibration assertions. AMOUNT is clamped to [0..1] before
            // scaling to 0..100% to mirror the convention used by other modules.
            let hop_size = (ctx.fft_size as f32 / 4.0) / ctx.sample_rate;
            let total_seconds = history.capacity_frames() as f32 * hop_size;
            let amount_at_bin0 = amount.first().copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let mut probe = crate::dsp::modules::ProbeSnapshot {
                past_amount_pct:          Some(amount_at_bin0 * 100.0),
                past_active_mode_idx:     Some(self.mode as u8),
                past_history_frames_used: Some(history.frames_used() as u32),
                past_sort_key_idx:        Some(self.sort_key as u8),
                ..Default::default()
            };
            match self.mode {
                PastMode::Granular | PastMode::Convolution => {
                    // TIME curve still meaningful per-bin; report bin0 reading.
                    let time_at_bin0 = time.first().copied().unwrap_or(0.0);
                    probe.past_time_seconds = Some(time_at_bin0 * total_seconds);
                }
                PastMode::Reverse => {
                    probe.past_reverse_window_s = Some(self.scalars.window_frames as f32 * hop_size);
                }
                PastMode::Stretch => {
                    probe.past_stretch_rate = Some(self.scalars.rate);
                    probe.past_stretch_dither_pct = Some(self.scalars.dither * 100.0);
                }
                PastMode::DecaySorter => { /* no scalar probe */ }
            }
            self.last_probe = probe;
        }

        let ch = channel.min(1);
        match self.mode {
            PastMode::Granular   => self.apply_granular(ch, bins, history, amount, time, threshold, spread, mix, ctx),
            PastMode::DecaySorter=> self.apply_decay_sorter(ch, bins, history, amount, threshold, spread, mix, ctx),
            PastMode::Convolution=> self.apply_convolution(ch, bins, history, amount, time, threshold, spread, mix, ctx),
            PastMode::Reverse    => self.apply_reverse(ch, bins, history, amount, threshold, spread, mix, ctx),
            PastMode::Stretch    => self.apply_stretch(ch, bins, history, amount, spread, mix, ctx),
        }
    }

    fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.fft_size = fft_size;
        for s in &mut self.channels {
            s.reverse_read_offset = 0;
            s.stretch_read_phase = 0.0;
            s.stretch_rng = 0xA5A5_A5A5;
            for v in &mut s.sort_order { *v = 0; }
            for v in &mut s.sort_scratch { *v = Complex::new(0.0, 0.0); }
        }
    }

    fn module_type(&self) -> ModuleType { ModuleType::Past }
    fn num_curves(&self) -> usize { 5 }
    fn tail_length(&self) -> u32 { 0 }
    fn set_gain_mode(&mut self, _: GainMode) {}

    fn set_past_mode(&mut self, mode: crate::dsp::modules::past::PastMode) {
        self.set_mode(mode);
    }
    fn set_past_sort_key(&mut self, key: crate::dsp::modules::past::SortKey) {
        self.set_sort_key(key);
    }
    fn set_past_scalars(&mut self, scalars: crate::dsp::modules::past::PastScalars) {
        self.scalars = scalars;
    }

    #[cfg(any(test, feature = "probe"))]
    fn test_past_scalars(&self) -> Option<crate::dsp::modules::past::PastScalars> {
        Some(self.scalars)
    }

    #[cfg(any(test, feature = "probe"))]
    fn last_probe(&self) -> crate::dsp::modules::ProbeSnapshot { self.last_probe }
}

// ── Mode kernels (stubs — Tasks 5–9 fill them in) ────────────────────────────

impl PastModule {
    fn apply_granular(
        &mut self, ch: usize, bins: &mut [Complex<f32>], hist: &HistoryBuffer,
        amount: &[f32], time: &[f32], threshold: &[f32], spread: &[f32], mix: &[f32],
        ctx: &ModuleContext<'_>,
    ) {
        let n = bins.len().min(ctx.num_bins);
        // FFT bin magnitudes need the same fft_size/4 calibration the Freeze
        // module uses so the threshold curve's dBFS values match what the user
        // sees on the curve display.
        let norm_factor = ctx.fft_size as f32 / 4.0;
        // BinPhysics crystallization (if present) biases AMOUNT toward 1.0 per-bin.
        let cryst = ctx.bin_physics.map(|p| &p.crystallization[..]);
        for k in 0..n {
            let bin_amount = amount.get(k).copied().unwrap_or(0.0);
            let cryst_bias = cryst.and_then(|c| c.get(k).copied()).unwrap_or(0.0);
            let effective_amount = (bin_amount + cryst_bias).clamp(0.0, 1.0);
            let mag_sq = bins[k].norm_sqr();
            let thr_gain = threshold.get(k).copied().unwrap_or(1.0);
            let thr_lin  = curve_gain_to_threshold_lin(thr_gain) * norm_factor;
            if mag_sq < thr_lin * thr_lin { continue; }
            let age = time_to_age(time.get(k).copied().unwrap_or(0.0), hist);
            let frame = match hist.read_frame(ch, age) { Some(f) => f, None => continue };
            if k >= frame.len() { continue; }
            // Continuous 3-bin smear (E-2 Granular), weighted by SPREAD ∈ [0, 1].
            let val = smear_bin(frame, k, spread.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0));
            let replacement = val * effective_amount;
            let m_val = mix.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            bins[k] = bins[k] * (1.0 - m_val) + replacement * m_val;
        }
    }

    fn apply_decay_sorter(
        &mut self, ch: usize, bins: &mut [Complex<f32>], hist: &HistoryBuffer,
        amount: &[f32], threshold: &[f32], spread: &[f32], mix: &[f32], ctx: &ModuleContext<'_>,
    ) {
        let n = bins.len();
        let norm_factor = ctx.fft_size as f32 / 4.0;
        // Pipeline converts Hz → bin index (per-slot Floor param). Default ≈ 230 Hz
        // at fft 2048 / 48 kHz → bin 10. Clamped to [1, num_bins - MAX_SORT_BINS] in Pipeline.
        let low_k = self.scalars.floor_bin.min(n.saturating_sub(1));
        // Pick top MAX_SORT_BINS bins by current magnitude above THRESHOLD.
        // TODO(perf): linear min_by is O(n × MAX_SORT_BINS) — acceptable up to
        // fft=4096 (~330 K cmps/block); revisit before enabling fft=16384.
        let mut candidates: SmallVec<[(u32, f32); MAX_SORT_BINS]> = SmallVec::new();
        for k in 0..n {
            let mag_sq = bins[k].norm_sqr();
            let thr_gain = threshold.get(k).copied().unwrap_or(1.0);
            let thr_lin  = curve_gain_to_threshold_lin(thr_gain) * norm_factor;
            if mag_sq < thr_lin * thr_lin { continue; }
            if candidates.len() < MAX_SORT_BINS {
                candidates.push((k as u32, mag_sq));
            } else if let Some((min_idx, _)) = candidates.iter().enumerate()
                .min_by(|a, b| a.1.1.partial_cmp(&b.1.1).unwrap_or(std::cmp::Ordering::Equal))
            {
                if candidates[min_idx].1 < mag_sq {
                    candidates[min_idx] = (k as u32, mag_sq);
                }
            }
        }
        // Pull the right summary stat per sort key.
        let key_values_borrow: std::cell::Ref<'_, [f32]> = match self.sort_key {
            SortKey::Decay     => hist.summary_decay_estimate(ch),
            SortKey::Stability => hist.summary_if_stability(ch),
            SortKey::Area      => hist.summary_rms_envelope(ch),
        };
        // Sort descending — highest key value first → lowest output slot.
        // Tie-break: louder bin (higher mag_sq) comes first.
        {
            let key_values: &[f32] = &*key_values_borrow;
            candidates.sort_by(|a, b| {
                let ka = key_values.get(a.0 as usize).copied().unwrap_or(0.0);
                let kb = key_values.get(b.0 as usize).copied().unwrap_or(0.0);
                kb.partial_cmp(&ka)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
            });
        }
        drop(key_values_borrow);
        // Snapshot bins before destructive write.
        let scratch = &mut self.channels[ch].sort_scratch;
        debug_assert!(n <= scratch.len(), "bins.len() exceeds sort_scratch capacity");
        scratch[..n].copy_from_slice(&bins[..n]);
        let max_dest = (low_k + candidates.len()).min(n);
        for k in low_k..max_dest { bins[k] = Complex::new(0.0, 0.0); }
        // Write each ranked complex value into low_k + rank.
        for (rank, (src_k, _)) in candidates.iter().enumerate() {
            let dest = low_k + rank;
            if dest >= n { break; }
            let bin_amount = amount.get(*src_k as usize).copied().unwrap_or(1.0);
            let m_val = mix.get(dest).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            let value = scratch[*src_k as usize] * bin_amount;
            bins[dest] = scratch[dest] * (1.0 - m_val) + value * m_val;
        }
        // Source bins outside the destination range get cleared (their content moved).
        for (src_k, _) in candidates.iter() {
            let kk = *src_k as usize;
            if kk < low_k || kk >= max_dest {
                let m_val = mix.get(kk).copied().unwrap_or(1.0).clamp(0.0, 1.0);
                bins[kk] = scratch[kk] * (1.0 - m_val);
            }
        }
        // Post-sort smooth (E-2 DecaySorter): blur the rearranged destination
        // bins by their frequency neighbours, weighted by SPREAD ∈ [0, 1].
        // Two-pass with a `prev` cache so in-place writes don't corrupt the
        // neighbour reads.
        if max_dest > low_k + 2 {
            let mut prev = bins[low_k];
            for k in (low_k + 1)..(max_dest - 1) {
                let smear = spread.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                if smear > 0.0 {
                    let smoothed = smear_bin(&[prev, bins[k], bins[k + 1]], 1, smear);
                    prev = bins[k];
                    bins[k] = smoothed;
                } else {
                    prev = bins[k];
                }
            }
        }
    }

    fn apply_convolution(
        &mut self, ch: usize, bins: &mut [Complex<f32>], hist: &HistoryBuffer,
        amount: &[f32], time: &[f32], threshold: &[f32], spread: &[f32], mix: &[f32], ctx: &ModuleContext<'_>,
    ) {
        let n = bins.len().min(ctx.num_bins);
        let norm_factor = ctx.fft_size as f32 / 4.0;
        let flux = ctx.bin_physics.map(|p| &p.flux[..]);
        for k in 0..n {
            let mag_sq = bins[k].norm_sqr();
            let thr_gain = threshold.get(k).copied().unwrap_or(1.0);
            let thr_lin  = curve_gain_to_threshold_lin(thr_gain) * norm_factor;
            if mag_sq < thr_lin * thr_lin { continue; }
            let flux_gate = flux.and_then(|f| f.get(k).copied()).unwrap_or(1.0).clamp(0.0, 1.0);
            let bin_amount = (amount.get(k).copied().unwrap_or(0.0) * flux_gate).clamp(0.0, 1.0);
            if bin_amount < 1e-6 { continue; }
            let age = time_to_age(time.get(k).copied().unwrap_or(0.0), hist);
            let frame = match hist.read_frame(ch, age) { Some(f) => f, None => continue };
            if k >= frame.len() { continue; }
            // Convolution kernel widening (E-2 Convolution): SPREAD takes the kernel from the
            // 1-bin point toward the 3-bin neighbourhood.
            let kernel = smear_bin(frame, k, spread.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0));
            // A raw product of two FFT bins has squared units (+50 dB on a loud bin). Take the
            // geometric mean of the two magnitudes instead, which scales with the input. Depth
            // moves the magnitude from dry toward it. The phase is the product's at any Depth
            // above 0: a share of arg H would jump each time arg H wrapped at ±π.
            let mag = mag_sq.sqrt();
            if mag < 1e-12 { continue; }
            let ratio = (kernel.norm() / mag).min(CONV_MAX_RATIO);
            let conv = bins[k]
                * Complex::from_polar(ratio.powf(0.5 * bin_amount), kernel.arg());
            let m_val = mix.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            bins[k] = bins[k] * (1.0 - m_val) + conv * m_val;
        }
    }

    fn apply_reverse(
        &mut self, ch: usize, bins: &mut [Complex<f32>], hist: &HistoryBuffer,
        amount: &[f32], threshold: &[f32], spread: &[f32], mix: &[f32],
        ctx: &ModuleContext<'_>,
    ) {
        let n = bins.len().min(ctx.num_bins);
        let window = self.scalars.window_frames.max(1);
        let norm_factor = ctx.fft_size as f32 / 4.0;

        let st = &mut self.channels[ch];
        let age = (st.reverse_read_offset % window) as usize;

        // Read first, advance only on success — keeps the offset frozen while the
        // history ring fills (cold-start guard).
        let frame = match hist.read_frame(ch, age) { Some(f) => f, None => return };
        st.reverse_read_offset = (st.reverse_read_offset + 1) % window;
        for k in 0..n {
            let mag_sq = bins[k].norm_sqr();
            let thr_gain = threshold.get(k).copied().unwrap_or(1.0);
            let thr_lin  = curve_gain_to_threshold_lin(thr_gain) * norm_factor;
            if mag_sq < thr_lin * thr_lin { continue; }
            if k >= frame.len() { continue; }
            let bin_amount = amount.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            // Smear the reversed read on the frequency axis (E-2 Reverse).
            let read = smear_bin(frame, k, spread.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0));
            let value = read * bin_amount;
            let m_val = mix.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            bins[k] = bins[k] * (1.0 - m_val) + value * m_val;
        }
    }

    fn apply_stretch(
        &mut self, ch: usize, bins: &mut [Complex<f32>], hist: &HistoryBuffer,
        amount: &[f32], spread: &[f32], mix: &[f32],
        ctx: &ModuleContext<'_>,
    ) {
        let n = bins.len().min(ctx.num_bins);
        let rate = self.scalars.rate.clamp(STRETCH_RATE_MIN, STRETCH_RATE_MAX);
        let dither_amt = self.scalars.dither.clamp(0.0, 1.0);

        // −2 because read_fractional reads frame[age_floor] AND frame[age_floor+1];
        // both must be in range (< frames_used). Using saturating_sub(1) would let
        // age_floor reach cap-1 and attempt frame cap, which exceeds frames_used.
        let max_age = hist.capacity_frames().saturating_sub(2) as f32;

        let read_age = self.channels[ch].stretch_read_phase as f32;
        // Advance read phase for next hop; wrap at capacity.
        self.channels[ch].stretch_read_phase += rate as f64;
        if self.channels[ch].stretch_read_phase > max_age as f64 {
            self.channels[ch].stretch_read_phase = 0.0;
        }

        // Read the two bracketing frames into the per-channel workspace.
        // Scope the &mut borrow to just this block so the per-bin loop below
        // can reborrow self.channels[ch] independently.
        let ok = {
            let scratch = &mut self.channels[ch].sort_scratch;
            scratch[..n].fill(Complex::new(0.0, 0.0));
            hist.read_fractional(ch, read_age, &mut scratch[..n])
        };
        if !ok { return; }

        let if_offset = ctx.if_offset.unwrap_or(&[]);
        // Need k for parallel indexing into bins / sort_scratch / if_offset; iterator
        // refactor would not improve readability here.
        #[allow(clippy::needless_range_loop)]
        for k in 0..n {
            let bin_amount = amount.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            if bin_amount < 1e-6 { continue; }

            // Frequency-axis smear of the stretched read (E-2 Stretch). scratch isn't mutated
            // in this loop, so neighbour reads are safe.
            let mut sample = smear_bin(
                &self.channels[ch].sort_scratch[..n], k,
                spread.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0),
            );

            // Phase rotation: 2π · if_offset · (rate - 1) cycles.
            let if_off = if_offset.get(k).copied().unwrap_or(0.0);
            let rot = if_off * (rate - 1.0);
            sample = self.rotator.rotate(sample, rot, 1.0);

            // Always tick the RNG (xorshift32) per bin so the sequence stays
            // consistent across dither enable/disable cycles. Apply the
            // resulting phase rotation only when `dither_amt > 0`.
            let s = self.channels[ch].stretch_rng;
            let mut x = s ^ (k as u32).wrapping_mul(0x9E37_79B9);
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.channels[ch].stretch_rng = x;
            if dither_amt > 0.0 {
                let dither_phase = ((x as f32 / u32::MAX as f32) - 0.5) * dither_amt * 0.05;
                sample = self.rotator.rotate(sample, dither_phase, 1.0);
            }
            let value = sample * bin_amount;
            let m_val = mix.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            bins[k] = bins[k] * (1.0 - m_val) + value * m_val;
        }
    }
}

// `apply_soft_clip` was moved to `crate::dsp::soft_clip` as part of the
// 2026-05-06 stabilization sweep. It now runs as a master output stage
// gated by the `master_clip_enabled` BoolParam, no longer per-PAST.
// See docs/superpowers/specs/2026-05-06-stabilization-sweep.md §4.
