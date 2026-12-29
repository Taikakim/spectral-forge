//! Kinetics — physical-force spectral module. 8 modes; per-mode kernels in `apply_*`.
//!
//! Velocity-Verlet integrator + CFL clamp + 1-pole curve smoothing + viscous-damping
//! floor + energy-rise hysteresis safety net live in `crate::dsp::physics_helpers`.

// Per-channel scratch fields, mode constants, and RNG helpers are populated
// across Tasks 4–12 of phase 5b.3. The skeleton declares them upfront so the
// integrator and kernels can land in small, focused commits without churning
// struct shape; until then they read as dead code.
#![allow(dead_code)]

use std::cell::Cell;

use num_complex::Complex;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::dsp::bin_physics::BinPhysics;
use crate::dsp::modules::{ModuleContext, ModuleType, SpectralModule};
use crate::dsp::physics_helpers::{
    apply_energy_rise_hysteresis,
    clamp_damping_floor,
    clamp_for_cfl,
    smooth_curve_one_pole,
    wrap_phase,
};
use crate::params::{FxChannelTarget, StereoLink};

// ── Enums ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum KineticsMode {
    #[default]
    Hooke,
    GravityWell,
    InertialMass,
    OrbitalPhase,
    Ferromagnetism,
    ThermalExpansion,
    TuningFork,
    Diamagnet,
}

/// Source for gravity-well positions (GravityWell mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WellSource {
    /// Wells positioned by the REACH curve directly.
    #[default]
    Static,
    /// Wells positioned at sidechain spectrum peaks (top-N magnitudes).
    Sidechain,
    /// Wells positioned at f_root × harmonics for each held MIDI note.
    /// Degrades to no-op when `ctx.midi_notes` is `None` (Phase 6 plumb).
    MIDI,
}

/// Source for per-bin mass (InertialMass mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MassSource {
    /// MASS curve directly drives per-bin mass.
    #[default]
    Static,
    /// MASS = clamp(rate_of_change(sidechain_envelope) * MASS_curve, 0.01, 1000).
    Sidechain,
}

// ── KineticsScalars ────────────────────────────────────────────────────────

/// Per-slot tuning scalars exposed for prototyping. Each field's safe_default
/// reproduces the current hardcoded constant exactly. Mode-conditional —
/// each scalar only matters in specific KineticsMode + sub-source combinations.
///
/// See docs/superpowers/specs/2026-05-09-prototyping-exposable-scalars-design.md §2.
#[derive(Clone, Copy, Debug)]
pub struct KineticsScalars {
    pub sc_envelope_tau_hops:          f32,
    pub sc_mass_rate_scale:            f32,
    pub tuning_fork_min_sep:           f32,
    pub orbital_sat_half_window:       f32,
    pub orbital_peak_threshold_factor: f32,
    pub static_well_baseline:          f32,
    pub sc_well_threshold_frac:        f32,
}

impl KineticsScalars {
    pub fn safe_default() -> Self {
        Self {
            sc_envelope_tau_hops:          1.0,
            sc_mass_rate_scale:            5.0,
            tuning_fork_min_sep:           4.0,
            orbital_sat_half_window:       16.0,
            orbital_peak_threshold_factor: 2.0,
            static_well_baseline:          1.05,
            sc_well_threshold_frac:        0.4,
        }
    }
}

impl Default for KineticsScalars {
    fn default() -> Self { Self::safe_default() }
}

// ── Constants ──────────────────────────────────────────────────────────────

const MAX_TUNING_FORKS: usize = 16;
const MAX_HARMONIC_SPRINGS: usize = 8;
const MAX_PEAKS: usize = 16;

// ── Calibration: what a freshly loaded slot (every curve at 100 %) sounds like ──────────────
//
// Every mode must change a rich signal audibly and moderately at curve value 1.0 (audible-defaults
// spec, 2026-12-27). The constants below map curve 1.0 to each mode's parameters; they are tuned
// by `tests/module_default_effect.rs` (`defaults_kinetics`). Bin magnitudes scale with the FFT
// size, so every threshold below is relative to the hop's loudest bin, never absolute.

/// Hooke / Gravity Well spring natural frequency (rad/s) at mass 1. Curve-independent: the
/// Stiffness / Pull Strength curve scales how far the spring pulls, not how fast it responds, so
/// a curve at 0 lets the displacement relax back to nothing.
const SPRING_OMEGA: f32 = 50.0;
/// Damping ratio per unit DAMPING curve for the spring modes (`damping = 2 * ZETA * DAMPING * omega`).
/// At 100 % the spring is under-damped (a visible overshoot); 200 % is near critical.
const SPRING_ZETA_PER_UNIT: f32 = 0.3;

/// Hooke: fraction of the gap to the neighbour average a bin is pulled across at Stiffness 100 %.
const HOOKE_COUPLING: f32 = 0.5;
/// Hooke: weight of the sympathetic harmonic springs relative to the neighbour spring.
const HOOKE_HARMONIC_SCALE: f32 = 0.3;

/// Gravity Well: relative magnitude boost at the centre of a unit-amplitude well at Pull 100 %.
const GRAVITY_GAIN: f32 = 1.0;
/// Gravity Well: well half-width in bins per unit Well Width curve (Lorentzian profile).
const GRAVITY_WIDTH_BINS: f32 = 6.0;
/// Gravity Well, Static source with no peak drawn in the Pull curve: the loudest input peaks above
/// this fraction of the hop's loudest bin act as the wells (the spectrum pulls on itself).
const GRAVITY_SELF_WELL_FRAC: f32 = 0.3;

/// Inertial Mass: smoothing time constant of a bin's magnitude per unit of mass, in seconds.
const INERTIA_TAU_SECS: f32 = 0.08;
/// Inertial Mass: heaviest mass the output smoothing honours (BinPhysics may hold up to 1000).
const INERTIA_MASS_MAX: f32 = 20.0;

/// Peaks quieter than this fraction of the hop's loudest bin are not peaks (Orbital, Ferromagnetism,
/// Tuning Fork, Diamagnet).
const PEAK_MIN_REL_MAX: f32 = 0.1;
/// Widest local-median window half-width (bins) the peak finder uses.
const PEAK_WINDOW_MAX_HALF: usize = 32;

/// Orbital Phase: satellite rotation (rad) at distance 1 from the strongest peak at Rotation 100 %.
const ORBITAL_ANGLE: f32 = 1.2;

// ── Ferromagnetism kernel constants ──────────────────────────────────────────

/// Peak detection threshold multiplier for Ferromagnetism mode.
/// A bin qualifies as a master peak only if its magnitude exceeds this factor
/// times the local-window median over `FERRO_PEAK_WINDOW_HALF` bins on each side.
/// Independent of `orbital_peak_threshold_factor` (OrbitalPhase-only scalar) per spec §2.
const FERRO_PEAK_THRESHOLD_FACTOR: f32 = 2.0;
/// Peak detection window half-width for Ferromagnetism mode.
/// A bin counts as a peak only if its magnitude exceeds `FERRO_PEAK_THRESHOLD_FACTOR`
/// times the local-window median over this many bins on each side.
const FERRO_PEAK_WINDOW_HALF: usize = 8;
/// Per-hop alpha multiplier on STRENGTH: `alpha = STRENGTH * FERRO_ALPHA_SCALE`.
/// At 100 % and damping 100 % a satellite one bin from a peak moves 0.28 of the way to its phase.
const FERRO_ALPHA_SCALE: f32 = 0.6;
/// Maximum per-hop pull fraction — clamps `alpha * weight / (1 + resistance)`.
const FERRO_PULL_CAP: f32 = 0.95;
/// REACH curve → bin distance multiplier: `reach_bins = REACH * FERRO_REACH_SCALE`.
const FERRO_REACH_SCALE: f32 = 16.0;

// ── ThermalExpansion kernel constants ─────────────────────────────────────────

/// STRENGTH curve clamp upper bound for heat input.
/// `heat_in = STRENGTH.clamp(0, THERMAL_HEAT_STRENGTH_CLAMP_HI) * (mag / loudest)² * HEAT_RATE * dt`.
const THERMAL_HEAT_STRENGTH_CLAMP_HI: f32 = 4.0;
/// DAMPING curve clamp upper bound for cooling rate.
/// `cool_rate = DAMPING.clamp(0, THERMAL_DAMPING_CLAMP_HI) * THERMAL_COOL_RATE_SCALE`.
const THERMAL_DAMPING_CLAMP_HI: f32 = 4.0;
/// Multiplier from DAMPING to cool_rate (1/s): `cool_rate = DAMPING * THERMAL_COOL_RATE_SCALE`.
const THERMAL_COOL_RATE_SCALE: f32 = 2.0;
/// Heat input (temperature units per second) of the loudest bin at Heating 100 %:
/// `heat_in = HEATING * (mag / loudest)^2 * THERMAL_HEAT_RATE * dt`. At Cooling 100 % the loudest
/// bin settles at `THERMAL_HEAT_RATE / THERMAL_COOL_RATE_SCALE` = 3.
const THERMAL_HEAT_RATE: f32 = 6.0;
/// Smallest "loudest bin" magnitude heat is normalised by (about -114 dBFS at FFT 2048, where a
/// full-scale sine peaks at magnitude 512).
const THERMAL_LOUDEST_FLOOR: f32 = 1e-3;
/// Maximum temperature per bin. Prevents unbounded accumulation on loud sustained signals.
const THERMAL_TEMP_CEILING: f32 = 10.0;
/// Frequency detune per unit temperature: `detune_hz = THERMAL_DETUNE_HZ_PER_TEMP * temp`.
/// The hottest bin of a default slot (temp 3) detunes by 0.9 Hz.
const THERMAL_DETUNE_HZ_PER_TEMP: f32 = 0.3;
/// 50/50 blend weight when mirroring local temperature into `BinPhysics.temperature`.
/// `p.temperature[k] = (1 - BLEND) * p.temperature[k] + BLEND * temp[k]`.
const THERMAL_PHYSICS_BLEND: f32 = 0.5;

// ── TuningFork kernel constants ───────────────────────────────────────────────

/// Peaks quieter than this fraction of the hop's loudest bin are too quiet to be forks.
const TUNING_FORK_MIN_REL: f32 = 0.2;
/// STRENGTH (Resonance) curve must exceed this value at a peak bin for it to register as a fork.
/// 0 switches the fork off; the curve value then sets the modulation depth.
const TUNING_FORK_STRENGTH_THRESHOLD: f32 = 0.05;
/// STRENGTH curve upper clamp for modulation depth computation.
/// `modulation_depth = STRENGTH.clamp(0, STRENGTH_MAX) * DEPTH_SCALE`.
const TUNING_FORK_STRENGTH_MAX: f32 = 2.0;
/// REACH curve upper clamp. Maps REACH (neutral=1.0) to a maximum of 4.0 bin-radius-units.
const TUNING_FORK_REACH_CLAMP_HI: f32 = 4.0;
/// Scale from REACH value to reach in bins: `reach_bins = (REACH * REACH_BIN_SCALE).round()`.
/// At neutral REACH=1.0 → 8 bins radius; at max REACH=4.0 → 32 bins radius.
const TUNING_FORK_REACH_BIN_SCALE: f32 = 8.0;
/// Converts STRENGTH to phase modulation depth per unit carrier: `modulation_depth = strength *
/// DEPTH_SCALE`. At 100 % the bin next to a fork swings ±0.8 rad; at 200 % ±1.6 rad.
const TUNING_FORK_DEPTH_SCALE: f32 = 0.8;
/// Minimum fractional phase advance per hop for the fork carrier.
/// When `phase_advance rem_euclid(2π)` is exactly zero (bin at an integer-overlap-multiple
/// frequency), the carrier stalls. Adding this tiny nudge — one quarter of the golden
/// angle divided by MAX_TUNING_FORKS — prevents degeneracy without audibly colouring the
/// modulation rate. Each fork gets a distinct nudge via `fork_idx * NUDGE`.
const TUNING_FORK_CARRIER_NUDGE: f32 = 0.02439_f32; // ≈ π*(√5−1)/2 / MAX_TUNING_FORKS

// ── State structs ──────────────────────────────────────────────────────────

#[cfg(any(test, feature = "probe"))]
#[derive(Default, Clone, Copy)]
struct ProbeState {
    strength_at_probe:    f32,
    mass_at_probe:        f32,
    displacement_at_probe: f32,
    velocity_at_probe:    f32,
    active_mode_idx:      u8,
    well_count:           u16,
}

// ── Module ─────────────────────────────────────────────────────────────────

pub struct KineticsModule {
    mode:        KineticsMode,
    well_source: WellSource,
    mass_source: MassSource,
    scalars:     KineticsScalars,

    /// Per-channel integrator displacement state.
    displacement: [Vec<f32>; 2],
    /// Per-channel integrator velocity state.
    velocity: [Vec<f32>; 2],
    /// Per-channel temperature accumulator (ThermalExpansion mode).
    temperature_local: [Vec<f32>; 2],
    /// Per-channel scratch shared between two roles:
    /// - Persisted across hops as the previous-hop magnitude (Ferromagnetism / Diamagnet).
    /// - Reused inside `process()` as the KE+PE scratch for the energy-rise hysteresis
    ///   step, then restored to the dry magnitude before the suppression delta runs.
    mag_prev: [Vec<f32>; 2],
    /// Per-bin accumulated phase offset (ThermalExpansion detune), wrapped to (-π, π] every hop.
    prev_phase: [Vec<f32>; 2],

    /// Energy-rise hysteresis: previous hop KE+PE per bin.
    prev_kepe: [Vec<f32>; 2],
    /// Energy-rise hysteresis: "doubled last hop" flag per bin.
    kepe_rose_last_hop: [Vec<bool>; 2],

    /// 1-pole-smoothed parameter curves — indexed [channel][curve_idx].
    /// Curve idx: 0=STRENGTH, 1=MASS, 2=REACH, 3=DAMPING, 4=MIX.
    smoothed_curves: [[Vec<f32>; 5]; 2],

    /// Per-channel TuningFork active list: (bin_index, fork_freq_hz).
    tuning_forks: [SmallVec<[(usize, f32); MAX_TUNING_FORKS]>; 2],

    /// Per-channel sidechain envelope smoother (MassSource::Sidechain rate-of-change).
    sc_env_smoothed: [f32; 2],
    sc_env_prev:     [f32; 2],

    /// Pre-allocated per-channel scratch for input bin magnitudes (avoids audio-thread alloc).
    dry_mag_scratch: [Vec<f32>; 2],

    /// Per-channel smoothed magnitude per bin (InertialMass output smoothing).
    mag_smooth: [Vec<f32>; 2],

    /// Per-channel new-magnitude scratch for Diamagnet pass A (avoids polluting `displacement`).
    diamagnet_new_mag: [Vec<f32>; 2],

    /// Per-channel xorshift32 RNG (Diamagnet jitter).
    rng_state: [u32; 2],

    /// Scratch for well count written by apply_gravity_well; read by the probe block in
    /// process() so the ProbeState reflects the correct mode's well count.
    last_well_count: [u16; 2],

    /// Slow-attack envelope of the per-hop max-dry-magnitude, used as the cap reference in
    /// `apply_hooke` and `apply_gravity_well`.  Updated each `process()` call via a 1-pole
    /// lowpass (`ALPHA = 0.01`, τ ≈ 100 hops) so that upstream amplification (e.g. GravityWell
    /// in a prior slot) cannot instantly raise the cap and feed a runaway displacement loop.
    max_dry_smoothed: [f32; 2],

    sample_rate: f32,
    fft_size:    usize,

    #[cfg(any(test, feature = "probe"))]
    last_probe_state: ProbeState,
}

// ── Helpers ────────────────────────────────────────────────────────────────

#[inline]
fn xorshift32_step(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

#[inline]
fn xorshift32_signed_unit(state: &mut u32) -> f32 {
    let u = xorshift32_step(state);
    (u as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Duration of one STFT hop in seconds. OVERLAP = 4 (75% overlap, hop = fft_size / 4).
#[inline]
fn hop_dt(sample_rate: f32, fft_size: usize) -> f32 {
    (fft_size as f32 / 4.0) / sample_rate
}


/// Phase of bin `k` as the pipeline will see it. With PLPV on, the pipeline rebuilds every bin
/// from its magnitude and `ctx.unwrapped_phase`, so that is where the phase lives; without it the
/// bin itself is the truth. See `docs/superpowers/specs/2026-05-06-phase-handling.md`.
#[inline]
fn bin_phase(bins: &[Complex<f32>], unwrapped: Option<&[Cell<f32>]>, k: usize) -> f32 {
    match unwrapped.and_then(|u| u.get(k)) {
        Some(c) => wrap_phase(c.get()),
        None => bins[k].arg(),
    }
}

/// Rotates bin `k` by `dphi` radians (an offset on this hop's phase, not an accumulator). With PLPV
/// on the offset goes onto the unwrapped trajectory (writing `bins` would be discarded when the
/// pipeline re-wraps); otherwise the bin is rotated in the complex plane. Silent bins are left
/// alone: the trajectory is shared with every other slot's signal.
#[inline]
fn rotate_bin(bins: &mut [Complex<f32>], unwrapped: Option<&[Cell<f32>]>, k: usize, dphi: f32) {
    // DC and Nyquist must stay real for the inverse FFT, so they are never rotated.
    if dphi == 0.0 || k == 0 || k + 1 >= bins.len() || bins[k].norm_sqr() <= 1e-20 {
        return;
    }
    match unwrapped.and_then(|u| u.get(k)) {
        Some(c) => c.set(c.get() + dphi),
        None => {
            let (s, c) = dphi.sin_cos();
            let b = bins[k];
            bins[k] = Complex::new(b.re * c - b.im * s, b.re * s + b.im * c);
        }
    }
}

/// Median of `mags[lo..=hi]` using the stack scratch (no allocation). Window length <= 2 * PEAK_WINDOW_MAX_HALF + 1.
#[inline]
fn local_median(mags: &[f32], lo: usize, hi: usize, scratch: &mut [f32; 2 * PEAK_WINDOW_MAX_HALF + 1]) -> f32 {
    let n = hi - lo + 1;
    scratch[..n].copy_from_slice(&mags[lo..=hi]);
    let (_, m, _) = scratch[..n].select_nth_unstable_by(n / 2, |a, b| a.total_cmp(b));
    *m
}

/// Finds up to `MAX_PEAKS` spectral peaks in `mags[..num_bins]`, strongest kept, returned in bin
/// order as (bin, magnitude). A peak is a strict local maximum above `PEAK_MIN_REL_MAX` of the
/// loudest bin that also exceeds `factor` times the median magnitude of the `half_window` bins
/// either side. The median (not the mean) because in a dense harmonic spectrum the peaks themselves
/// lift the mean above half of every peak, and nothing would ever qualify. `factor <= 0` skips it.
fn find_peaks(
    mags: &[f32],
    num_bins: usize,
    half_window: usize,
    factor: f32,
    out: &mut SmallVec<[(usize, f32); MAX_PEAKS]>,
) {
    out.clear();
    if num_bins < 3 {
        return;
    }
    let max_mag = mags[..num_bins].iter().fold(0.0_f32, |a, &b| a.max(b));
    if max_mag <= 1e-9 {
        return;
    }
    let floor = (PEAK_MIN_REL_MAX * max_mag).max(1e-9);
    let half = half_window.clamp(1, PEAK_WINDOW_MAX_HALF);
    let mut scratch = [0.0_f32; 2 * PEAK_WINDOW_MAX_HALF + 1];
    for k in 1..(num_bins - 1) {
        let m = mags[k];
        if m < floor || m <= mags[k - 1] || m <= mags[k + 1] {
            continue;
        }
        if factor > 0.0 {
            let lo = k.saturating_sub(half);
            let hi = (k + half).min(num_bins - 1);
            if m <= factor * local_median(mags, lo, hi, &mut scratch) {
                continue;
            }
        }
        if out.len() < MAX_PEAKS {
            out.push((k, m));
        } else {
            // Full: replace the weakest if this one is louder.
            let mut weakest = 0;
            for i in 1..out.len() {
                if out[i].1 < out[weakest].1 {
                    weakest = i;
                }
            }
            if m > out[weakest].1 {
                out[weakest] = (k, m);
            }
        }
    }
    out.sort_unstable_by_key(|p| p.0);
}

// ── impl KineticsModule ────────────────────────────────────────────────────

impl KineticsModule {
    pub fn new() -> Self {
        Self {
            mode:        KineticsMode::default(),
            well_source: WellSource::default(),
            mass_source: MassSource::default(),
            scalars:     KineticsScalars::safe_default(),
            displacement:       [Vec::new(), Vec::new()],
            velocity:           [Vec::new(), Vec::new()],
            temperature_local:  [Vec::new(), Vec::new()],
            mag_prev:           [Vec::new(), Vec::new()],
            prev_phase:         [Vec::new(), Vec::new()],
            prev_kepe:          [Vec::new(), Vec::new()],
            kepe_rose_last_hop: [Vec::new(), Vec::new()],
            smoothed_curves: [
                [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()],
                [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()],
            ],
            tuning_forks:    [SmallVec::new(), SmallVec::new()],
            sc_env_smoothed: [0.0, 0.0],
            sc_env_prev:     [0.0, 0.0],
            dry_mag_scratch:    [Vec::new(), Vec::new()],
            mag_smooth:         [Vec::new(), Vec::new()],
            diamagnet_new_mag:  [Vec::new(), Vec::new()],
            rng_state:          [0xC0FF_EE01, 0xBADD_CAFE],
            last_well_count: [0; 2],
            max_dry_smoothed: [0.0; 2],
            sample_rate:     48_000.0,
            fft_size:        2048,
            #[cfg(any(test, feature = "probe"))]
            last_probe_state: ProbeState::default(),
        }
    }

    /// Called every block. On an actual change the per-mode state is zeroed (fills only, no
    /// allocation): each kernel reads it in its own units, so another mode's leftovers would burst.
    pub fn set_mode(&mut self, mode: KineticsMode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        for ch in 0..2 {
            self.displacement[ch].fill(0.0);
            self.velocity[ch].fill(0.0);
            self.prev_phase[ch].fill(0.0);
            self.mag_smooth[ch].fill(0.0);
            self.temperature_local[ch].fill(0.0);
            self.prev_kepe[ch].fill(0.0);
            self.kepe_rose_last_hop[ch].fill(false);
        }
    }
    pub fn set_well_source(&mut self, src: WellSource) { self.well_source = src; }
    pub fn set_mass_source(&mut self, src: MassSource) { self.mass_source = src; }
}

// ── Mode kernel stubs (bodies added in Tasks 5-12) ─────────────────────────

impl KineticsModule {
    /// Hooke spring restoring force per bin. Reads dry mag from `self.dry_mag_scratch[channel]`.
    #[allow(clippy::too_many_arguments)]
    fn apply_hooke(
        &mut self,
        channel: usize,
        bins: &mut [Complex<f32>],
        dt: f32,
        num_bins: usize,
        _physics: Option<&BinPhysics>,
    ) {
        // Curves (smoothed): 0=STRENGTH, 1=MASS, 2=REACH, 3=DAMPING, 4=MIX.
        //   STRENGTH : neutral=1 -> HOOKE_COUPLING of the gap to the neighbour average.
        //   MASS     : neutral=1 -> 1.0; clamp to [0.1, 1000]. Heavier = slower response.
        //   REACH    : neutral=1 -> 4 sympathetic harmonic springs; up to 8.
        //   DAMPING  : neutral=1 -> damping ratio SPRING_ZETA_PER_UNIT (under-damped).
        //   MIX      : wet/dry blend, [0, 1].
        //
        // Each bin's magnitude hangs on a spring whose rest length is the neighbour average
        // (plus a weaker pull toward its own harmonic multiples). `displacement[k]` is the
        // stretch of the spring from the dry magnitude: it is driven to
        //   target = -c * (gap to the neighbour average + weighted gaps to the harmonics)
        // through a damped Velocity-Verlet oscillator, so it always settles on `target`. (The
        // earlier form had no restoring term on the displacement, so a constant gap pushed it
        // without limit and a bin ended at the 4x cap: +26 dB at default.)

        // Bind disjoint-field borrows so the inner loop sees flat slice references,
        // not three-level indexes through self.
        let s_strength = &self.smoothed_curves[channel][0][..num_bins];
        let s_mass     = &self.smoothed_curves[channel][1][..num_bins];
        let s_reach    = &self.smoothed_curves[channel][2][..num_bins];
        let s_damping  = &self.smoothed_curves[channel][3][..num_bins];
        let s_dry      = &self.dry_mag_scratch[channel][..num_bins];
        let velocity     = &mut self.velocity[channel][..num_bins];
        let displacement = &mut self.displacement[channel][..num_bins];
        let omega = clamp_for_cfl(SPRING_OMEGA, dt);

        // Pass A: Verlet integration — iterate bins, read curves by slice ref, mutate velocity
        // and displacement.
        for k in 1..(num_bins - 1) {
            let coupling = (HOOKE_COUPLING * s_strength[k].clamp(0.0, 2.0)).min(1.0);
            let mass    = s_mass[k].clamp(0.1, 1000.0);
            let damping = clamp_damping_floor(2.0 * SPRING_ZETA_PER_UNIT * s_damping[k].max(0.0) * omega);
            let reach_val = s_reach[k];

            let dry_k   = s_dry[k];
            let dry_km1 = s_dry[k - 1];
            let dry_kp1 = s_dry[k + 1];

            let neighbour_avg = 0.5 * (dry_km1 + dry_kp1);
            let mut gap = dry_k - neighbour_avg;

            // Sympathetic harmonic springs (cap = MAX_HARMONIC_SPRINGS).
            let h_count = (reach_val.clamp(0.0, 2.0) * 4.0).round() as usize;
            let h_count = h_count.min(MAX_HARMONIC_SPRINGS);
            for h in 2..(2 + h_count) {
                let kh = k.saturating_mul(h);
                if kh >= num_bins - 1 { break; }
                let weight = HOOKE_HARMONIC_SCALE / h as f32;
                gap += weight * (dry_k - s_dry[kh]);
            }

            let target = -coupling * gap;
            let f = omega * omega * (target - displacement[k]);
            let accel = (f - damping * velocity[k]) / mass;
            velocity[k]     += accel * dt;
            displacement[k] += velocity[k] * dt;

            // Floor: magnitude cannot go below zero. When displacement would drive
            // mag negative, clamp and zero velocity (absorb rather than reflect).
            let floor = -dry_k;
            if displacement[k] < floor {
                displacement[k] = floor;
                if velocity[k] < 0.0 {
                    velocity[k] = 0.0;
                }
            }
        }

        // -- 2. Translate displacement → magnitude multiplier and blend with dry.
        //
        // Pass A skips k=0 (DC) and k=num_bins-1 (Nyquist) — their displacement stays zero,
        // so the wet path here reduces to identity for those bins. Intentional.
        //
        // Cap uses max_dry_smoothed (a slow-attack envelope of the per-hop max dry mag)
        // rather than the current-hop max.  Without this, an upstream kernel (e.g.
        // GravityWell) that amplifies bins each hop would immediately raise the cap, enabling
        // Hooke to keep accumulating displacement through harmonic spring coupling in a
        // runaway positive-feedback loop.  The slow attack (τ ≈ 100 hops) prevents the cap
        // from tracking rapid upstream amplification.
        let cap = 4.0 * self.max_dry_smoothed[channel].max(1e-6);
        for k in 0..num_bins {
            let mix   = self.smoothed_curves[channel][4][k].clamp(0.0, 1.0);
            let dry_k = self.dry_mag_scratch[channel][k];
            let new_mag = (dry_k + self.displacement[channel][k]).clamp(0.0, cap);
            if dry_k > 1e-9 {
                let scale = new_mag / dry_k;
                let wet_re = bins[k].re * scale;
                let wet_im = bins[k].im * scale;
                bins[k].re = bins[k].re * (1.0 - mix) + wet_re * mix;
                bins[k].im = bins[k].im * (1.0 - mix) + wet_im * mix;
            } else if new_mag > 1e-9 {
                // Inject displaced energy into a previously-silent bin as a real-valued tone.
                bins[k].re = bins[k].re * (1.0 - mix) + new_mag * mix;
                bins[k].im = bins[k].im * (1.0 - mix);
            }
        }
    }

    /// Gravity-well attraction toward frequency targets.
    ///
    /// Three well sources:
    /// - `Static`:   local maxima above `STATIC_WELL_BASELINE` in the STRENGTH curve become wells.
    /// - `Sidechain`: peaks ≥ `SC_WELL_THRESHOLD_FRAC` of max sidechain amplitude become wells.
    /// - `MIDI`:     harmonic series per held note; no-op when `ctx.midi_notes` is `None`.
    ///
    /// Each bin's magnitude is boosted by the summed Lorentzian pull of the wells (strength =
    /// Pull Strength curve, width = Well Width curve), driven through a damped Velocity-Verlet
    /// oscillator; the boosted spectrum is scaled back to the dry energy. With the Static source
    /// and no peak drawn above 100 % in the Pull curve, the loudest input peaks are the wells.
    /// MIX curve blends wet/dry.
    #[allow(clippy::too_many_arguments)]
    fn apply_gravity_well(
        &mut self,
        channel: usize,
        bins: &mut [Complex<f32>],
        dt: f32,
        num_bins: usize,
        sidechain: Option<&[f32]>,
        ctx: &ModuleContext<'_>,
        _physics: Option<&BinPhysics>,
    ) {
        // Bind local slice refs for all smoothed curves — avoids triple-indexing through self
        // inside the inner loop and keeps borrows disjoint from the velocity/displacement writes.
        let s_strength = &self.smoothed_curves[channel][0][..num_bins];
        let s_mass     = &self.smoothed_curves[channel][1][..num_bins];
        let s_reach    = &self.smoothed_curves[channel][2][..num_bins];
        let s_damping  = &self.smoothed_curves[channel][3][..num_bins];
        let s_mix      = &self.smoothed_curves[channel][4][..num_bins];

        // -- 1. Determine well positions (bin_index, well_amplitude in 0..=1). --
        //    SmallVec stays stack-allocated up to MAX_PEAKS = 16 entries; no heap allocation.
        let mut wells: SmallVec<[(usize, f32); MAX_PEAKS]> = SmallVec::new();
        match self.well_source {
            WellSource::Static => {
                // Local maxima of the STRENGTH curve above the baseline are the drawn wells.
                let static_well_baseline = self.scalars.static_well_baseline;
                for k in 1..(num_bins - 1) {
                    if s_strength[k] > static_well_baseline
                        && s_strength[k] > s_strength[k - 1]
                        && s_strength[k] > s_strength[k + 1]
                    {
                        let amp = (s_strength[k] - 1.0).clamp(0.0, 1.0); // excess above neutral
                        if wells.len() < MAX_PEAKS {
                            wells.push((k, amp));
                        }
                    }
                }
                if wells.is_empty() {
                    // Nothing drawn (a fresh slot has a flat curve): the loudest peaks of the
                    // input itself act as the wells, so bins gravitate toward the partials.
                    let dry = &self.dry_mag_scratch[channel][..num_bins];
                    let mut peaks: SmallVec<[(usize, f32); MAX_PEAKS]> = SmallVec::new();
                    find_peaks(dry, num_bins, 0, 0.0, &mut peaks);
                    let max_mag = peaks.iter().fold(0.0_f32, |a, p| a.max(p.1));
                    for &(k, m) in peaks.iter() {
                        if m >= GRAVITY_SELF_WELL_FRAC * max_mag {
                            wells.push((k, m / max_mag));
                        }
                    }
                }
            }
            WellSource::Sidechain => {
                if let Some(sc) = sidechain {
                    let sc_max = sc.iter().fold(0.0_f32, |a, &b| a.max(b));
                    let thresh = sc_max * self.scalars.sc_well_threshold_frac;
                    if sc_max > 1e-6 {
                        let sc_len = sc.len().min(num_bins);
                        for k in 1..(sc_len.saturating_sub(1)) {
                            if sc[k] >= thresh && sc[k] > sc[k - 1] && sc[k] > sc[k + 1] {
                                if wells.len() < MAX_PEAKS {
                                    wells.push((k, sc[k] / sc_max));
                                }
                            }
                        }
                    }
                }
            }
            WellSource::MIDI => {
                // Harmonic series per held note. No-op when ctx.midi_notes is None (Phase 6 pending).
                if let Some(notes) = ctx.midi_notes {
                    let bin_hz = ctx.sample_rate / ctx.fft_size as f32;
                    let harmonic_count = (s_reach[0].clamp(0.0, 2.0) * 4.0).round() as usize;
                    for midi in 0..128_usize {
                        if wells.len() >= MAX_PEAKS { break; }
                        if !notes[midi] { continue; }
                        let f_root = 440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0);
                        for h in 1..=harmonic_count {
                            if wells.len() >= MAX_PEAKS { break; }
                            let f = f_root * h as f32;
                            let k = (f / bin_hz).round() as isize;
                            if k > 0 && (k as usize) < num_bins {
                                let amp = 1.0 / h as f32;
                                if wells.len() < MAX_PEAKS {
                                    wells.push((k as usize, amp));
                                }
                            }
                        }
                    }
                }
                // If ctx.midi_notes is None, wells stays empty: the displacement relaxes to nothing.
            }
        }

        // Record well count for the probe block in process().
        self.last_well_count[channel] = wells.len() as u16;

        // -- 2. Per-bin target + damped Verlet integration. --
        //    `displacement[k]` is the *relative* magnitude boost of bin k (0 = none). It is driven
        //    to `target` (the summed Lorentzian pull of every well, scaled by Pull Strength)
        //    through a damped oscillator, so it settles there instead of running away. With no
        //    wells the target is 0 and any boost relaxes back out.
        {
            let velocity     = &mut self.velocity[channel][..num_bins];
            let displacement = &mut self.displacement[channel][..num_bins];
            let omega = clamp_for_cfl(SPRING_OMEGA, dt);

            for k in 0..num_bins {
                let mass    = s_mass[k].clamp(0.1, 1000.0);
                let damping = clamp_damping_floor(2.0 * SPRING_ZETA_PER_UNIT * s_damping[k].max(0.0) * omega);
                let width   = s_reach[k].clamp(0.1, 4.0) * GRAVITY_WIDTH_BINS;

                let mut pull = 0.0_f32;
                for &(wk, w_amp) in wells.iter() {
                    let d = (wk as f32 - k as f32) / width;
                    pull += w_amp / (1.0 + d * d);
                }
                let target = GRAVITY_GAIN * s_strength[k].clamp(0.0, 2.0) * pull;

                let f     = omega * omega * (target - displacement[k]);
                let accel = (f - damping * velocity[k]) / mass;
                velocity[k]     += accel * dt;
                displacement[k] += velocity[k] * dt;
                if displacement[k] < 0.0 {
                    displacement[k] = 0.0;
                    if velocity[k] < 0.0 { velocity[k] = 0.0; }
                }
            }
        }

        // -- 3. Boost bins toward the wells, hold the total energy, blend with dry via MIX. --
        //    Gravity moves energy, it does not create it: the boosted spectrum is scaled so its
        //    energy equals the dry energy (only ever down), which also bounds the effect.
        let dry_mag_scratch = &self.dry_mag_scratch[channel][..num_bins];
        let displacement    = &self.displacement[channel][..num_bins];
        let cap = 4.0 * self.max_dry_smoothed[channel].max(1e-6);
        let (mut e_dry, mut e_wet) = (0.0_f32, 0.0_f32);
        for k in 0..num_bins {
            let dry_k = dry_mag_scratch[k];
            let boosted = (dry_k * (1.0 + displacement[k])).min(cap);
            e_dry += dry_k * dry_k;
            e_wet += boosted * boosted;
        }
        let norm = if e_wet > 1e-20 { (e_dry / e_wet).sqrt().min(1.0) } else { 1.0 };
        for k in 0..num_bins {
            let mix  = s_mix[k].clamp(0.0, 1.0);
            let gain = (1.0 + displacement[k]).min(cap / dry_mag_scratch[k].max(1e-9)) * norm;
            let g = 1.0 + (gain - 1.0) * mix;
            bins[k].re *= g;
            bins[k].im *= g;
        }
    }

    /// Inertial mass — writes `physics.mass` per bin and smooths each bin's magnitude by it.
    ///
    /// Two sources (selected by `self.mass_source`):
    /// - `Static`:   `physics.mass[k]` = MASS_curve[k], MIX-blended with current value.
    /// - `Sidechain`: broadband SC envelope rate-of-change drives mass UP when the
    ///   sidechain is changing fast and DOWN when steady. Formula:
    ///   `mass = clamp((1 + 5 * rate) * MASS_curve[k], 0.01, 1000)`.
    ///
    /// The slot's own output carries the mass too: each bin's magnitude follows the input through
    /// a one-pole smoother with time constant `INERTIA_TAU_SECS * mass` (phase untouched), so a
    /// heavy bin is slow to rise and slow to fall, a light one follows at once. MIX blends the
    /// smoothed magnitude with the dry one. Without a physics writer the curve's own mass is used.
    #[allow(clippy::too_many_arguments)]
    fn apply_inertial_mass(
        &mut self,
        channel: usize,
        bins: &mut [Complex<f32>],
        dt: f32,
        num_bins: usize,
        sidechain: Option<&[f32]>,
        _ctx: &ModuleContext<'_>,
        mut physics: Option<&mut BinPhysics>,
    ) {
        // Bind local slice refs — avoids triple-indexing through self inside the inner
        // loop and keeps borrows disjoint from the physics write below.
        let mass_curve = &self.smoothed_curves[channel][1][..num_bins];
        let mix_curve  = &self.smoothed_curves[channel][4][..num_bins];

        // Per-bin mass target for this hop.
        let mut sc_rate = 0.0_f32;
        if let MassSource::Sidechain = self.mass_source {
            // -- Compute broadband SC magnitude for this hop. --
            let sc_now = if let Some(sc) = sidechain {
                let n = sc.len().min(num_bins);
                if n == 0 {
                    0.0
                } else {
                    sc[..n].iter().map(|x| x.abs()).sum::<f32>() / n as f32
                }
            } else {
                0.0
            };

            // -- 1-pole envelope smoother (tau = SC_ENVELOPE_TAU_HOPS hops). --
            // alpha = 1 - exp(-1 / tau_hops).
            let alpha_env = 1.0 - (-(1.0 / self.scalars.sc_envelope_tau_hops)).exp();
            let env_prev  = self.sc_env_smoothed[channel];
            let env       = env_prev + alpha_env * (sc_now - env_prev);
            self.sc_env_smoothed[channel] = env;

            // -- Rate of change (absolute delta per second). --
            let prev = self.sc_env_prev[channel];
            sc_rate = (env - prev).abs() / dt.max(1e-6);
            self.sc_env_prev[channel] = env;
        }
        let sc_mass = matches!(self.mass_source, MassSource::Sidechain);
        let rate_scale = self.scalars.sc_mass_rate_scale;

        let smooth = &mut self.mag_smooth[channel][..num_bins];
        let dry    = &self.dry_mag_scratch[channel][..num_bins];
        for k in 0..num_bins {
            let target = if sc_mass {
                // Inner MASS clamp is 100 (not 1000 like Static) so that the rate-multiplied
                // product can hit the outer 1000 ceiling without immediately saturating.
                // `1.0 +` baseline: at zero rate, target = MASS_curve (mass never drops below
                // MASS_curve); rate × scale lifts it higher when SC is changing fast.
                ((1.0 + rate_scale * sc_rate) * mass_curve[k].clamp(0.01, 100.0)).clamp(0.01, 1000.0)
            } else {
                mass_curve[k].clamp(0.01, 1000.0)
            };
            let mix = mix_curve[k].clamp(0.0, 1.0);

            // BinPhysics: blend the target into the upstream mass (unchanged behaviour).
            let mass = match physics.as_deref_mut() {
                Some(p) => {
                    let cur = p.mass[k];
                    p.mass[k] = cur * (1.0 - mix) + target * mix;
                    p.mass[k]
                }
                None => target,
            };

            // Own output: magnitude inertia. alpha = 1 - exp(-dt / (tau * mass)).
            let tau   = INERTIA_TAU_SECS * mass.clamp(0.01, INERTIA_MASS_MAX);
            let alpha = 1.0 - (-dt / tau).exp();
            let s_k   = smooth[k] + alpha * (dry[k] - smooth[k]);
            smooth[k] = s_k;
            if dry[k] > 1e-9 {
                let g = 1.0 + (s_k / dry[k] - 1.0) * mix;
                bins[k].re *= g;
                bins[k].im *= g;
            }
        }
    }

    /// Orbital phase rotation — peak-driven, paired-bin linear phase shift.
    ///
    /// Detects up to `MAX_PEAKS` spectral peaks (strict local maxima above a tenth of the loudest
    /// bin that also exceed `orbital_peak_threshold_factor` x the local median over
    /// `orbital_sat_half_window` bins either side).
    ///
    /// For each peak at bin `km` (magnitude `m_amp`, strongest peak `m_max`) and each satellite
    /// distance `d ∈ 1..=orbital_sat_half_window`:
    ///
    /// - **+d satellite** (`kp = km + d`): `Δφ = +α * (m_amp / m_max) / d²`
    /// - **-d satellite** (`kn = km - d`): `Δφ = -α * (m_amp / m_max) / d²`  (opposite sign)
    ///
    /// where `α = ORBITAL_ANGLE * ROTATION[km]` radians. The master peak bin itself is NOT rotated.
    /// MIX curve scales the rotation. The rotation is an offset on this hop's phase (no
    /// accumulator), applied through `rotate_bin` (PLPV trajectory or complex plane).
    fn apply_orbital_phase(
        &mut self,
        channel: usize,
        bins: &mut [Complex<f32>],
        num_bins: usize,
        ctx: &ModuleContext<'_>,
    ) {
        // Bind local slice refs — avoids triple-indexing through self inside inner loops.
        let strength_curve = &self.smoothed_curves[channel][0][..num_bins];
        let mix_curve      = &self.smoothed_curves[channel][4][..num_bins];

        let orbital_sat_half_window       = self.scalars.orbital_sat_half_window as usize;
        let orbital_peak_threshold_factor = self.scalars.orbital_peak_threshold_factor;

        // -- Pass A: Find peaks. --
        // SmallVec stays stack-allocated up to MAX_PEAKS = 16 entries; no heap allocation.
        let mut peaks: SmallVec<[(usize, f32); MAX_PEAKS]> = SmallVec::new();
        find_peaks(
            &self.dry_mag_scratch[channel][..num_bins], num_bins,
            orbital_sat_half_window, orbital_peak_threshold_factor, &mut peaks,
        );
        if peaks.is_empty() { return; }
        let m_max = peaks.iter().fold(0.0_f32, |a, p| a.max(p.1)).max(1e-9);

        // -- Pass B: Apply phase rotation to satellites around each peak. --
        for &(km, m_amp) in peaks.iter() {
            let alpha = ORBITAL_ANGLE * strength_curve[km].clamp(0.0, 2.0) * (m_amp / m_max);
            // Upper bound for d: stay within the array AND respect orbital_sat_half_window.
            let d_max = orbital_sat_half_window.min(
                num_bins.saturating_sub(km).max(1) - 1
            );
            for d in 1..=d_max {
                // d ≥ 1 in this loop, so d² ≥ 1 — no defensive .max(1.0) needed.
                let dphi = alpha / ((d as f32) * (d as f32));

                // +d satellite: rotate by +Δφ
                let kp = km + d;
                rotate_bin(bins, ctx.unwrapped_phase, kp, dphi * mix_curve[kp].clamp(0.0, 1.0));

                // -d satellite: rotate by -Δφ (opposite sign)
                if km >= d {
                    let kn = km - d;
                    rotate_bin(bins, ctx.unwrapped_phase, kn, -dphi * mix_curve[kn].clamp(0.0, 1.0));
                }
            }
        }
    }

    /// Ferromagnetism — peak-attracted phase alignment.
    ///
    /// **Pass A** detects up to `MAX_PEAKS` spectral peaks (strict local maxima above a tenth of
    /// the loudest bin that also exceed `FERRO_PEAK_THRESHOLD_FACTOR` x the local median over
    /// `FERRO_PEAK_WINDOW_HALF` bins either side).
    ///
    /// **Pass B** pulls satellite bins' phases toward the master peak's phase.  For each
    /// peak at bin `km` with phase `target_phase` and each distance `d ∈ 1..=reach_bins`:
    ///
    /// ```text
    /// weight   = exp(-d / reach_bins)            // exponential decay with distance
    /// pull     = clamp(α * weight / (1+resistance), 0, FERRO_PULL_CAP)
    /// new_phase = cur_phase + phase_diff_wrapped(target, cur) * pull * mix
    /// ```
    ///
    /// where `α = STRENGTH[km] * FERRO_ALPHA_SCALE`.  Magnitudes are preserved; only
    /// phase is rotated (through `rotate_bin`: PLPV trajectory, or the complex plane without
    /// PLPV).  MIX curve blends the pull amount (0 = dry phase, 1 = full pull).
    ///
    /// **Limitation**: When two peaks' satellite spheres overlap, pulls are applied
    /// sequentially in bin order — the second peak reads the phase the first peak already
    /// wrote, so its pull is non-linear. A proper blend would require a scratch accumulator
    /// buffer; deferred to v2 since dense overlapping peaks are uncommon in practice.
    fn apply_ferromagnetism(
        &mut self,
        channel: usize,
        bins: &mut [Complex<f32>],
        num_bins: usize,
        ctx: &ModuleContext<'_>,
    ) {
        // Bind local slice refs — avoids triple-indexing through self inside inner loops.
        let strength_curve = &self.smoothed_curves[channel][0][..num_bins];
        let reach_curve    = &self.smoothed_curves[channel][2][..num_bins];
        let damping_curve  = &self.smoothed_curves[channel][3][..num_bins];
        let mix_curve      = &self.smoothed_curves[channel][4][..num_bins];

        // -- Pass A: Find peaks. --
        // SmallVec stays stack-allocated up to MAX_PEAKS = 16 entries; no heap allocation.
        let mut peaks: SmallVec<[(usize, f32); MAX_PEAKS]> = SmallVec::new();
        find_peaks(
            &self.dry_mag_scratch[channel][..num_bins], num_bins,
            FERRO_PEAK_WINDOW_HALF, FERRO_PEAK_THRESHOLD_FACTOR, &mut peaks,
        );
        if peaks.is_empty() { return; }

        // -- Pass B: Pull satellite phases toward each peak's phase. --
        for &(km, _m_amp) in peaks.iter() {
            let target_phase = bin_phase(bins, ctx.unwrapped_phase, km);
            let reach_bins = (reach_curve[km].clamp(0.1, 4.0) * FERRO_REACH_SCALE).round() as usize;
            let alpha      = strength_curve[km].clamp(0.0, 2.0) * FERRO_ALPHA_SCALE;
            let resistance = damping_curve[km].clamp(0.0, 2.0);

            for d in 1..=reach_bins {
                // Exponential decay: weight = exp(-d / reach_bins).
                // .max(1) is defensive; reach_bins is already ≥ 2 given the clamp(0.1, 4.0) * 16.0 formula above.
                let weight = (-(d as f32) / reach_bins.max(1) as f32).exp();
                let pull   = (alpha * weight / (1.0 + resistance)).min(FERRO_PULL_CAP);

                for k in [km + d, km.wrapping_sub(d)] {
                    if k >= num_bins { continue; } // also catches the wrapped km < d case
                    let mix  = mix_curve[k].clamp(0.0, 1.0);
                    // Shortest-arc phase difference, wrapped to (-π, π].
                    let diff = wrap_phase(target_phase - bin_phase(bins, ctx.unwrapped_phase, k));
                    rotate_bin(bins, ctx.unwrapped_phase, k, diff * pull * mix);
                }
            }
        }
    }

    /// Thermal expansion — temperature accumulation drives a frequency detune.
    ///
    /// Heat: `temp[k] = ((temp[k] + HEATING·(|mag|/loudest)²·HEAT_RATE·dt) · (1 − COOLING·2·dt).max(0)).min(CEILING)`.
    /// Detune: the bin's phase offset accumulates `2π · DETUNE_HZ_PER_TEMP · temp[k] · dt` per hop
    /// (scaled by `MIX.clamp(0,1)`), wrapped to (-π, π] after every update, so a hot bin sounds
    /// a fraction of a hertz sharp and a cooled one holds the offset it reached. The offset goes
    /// onto the bin's phase through `rotate_bin` (PLPV trajectory, or the complex plane).
    /// If `physics` is `Some`, `p.temperature[k]` gets a 50/50 blend with `temp[k]`.
    #[allow(clippy::too_many_arguments)]
    fn apply_thermal_expansion(
        &mut self,
        channel: usize,
        bins: &mut [Complex<f32>],
        dt: f32,
        num_bins: usize,
        ctx: &ModuleContext<'_>,
        physics: Option<&mut BinPhysics>,
    ) {
        use std::f32::consts::PI;

        let strength_curve = &self.smoothed_curves[channel][0][..num_bins];
        let damping_curve  = &self.smoothed_curves[channel][3][..num_bins];
        let mix_curve      = &self.smoothed_curves[channel][4][..num_bins];
        let dry_mag        = &self.dry_mag_scratch[channel][..num_bins];
        // Heat is measured against this hop's loudest bin so it does not depend on FFT size or
        // level, nor on how long the slot sat in silence (a slow envelope would leave the
        // reference near zero and pin the first loud entry at the ceiling). The absolute floor
        // keeps a near-silent hop from heating as if it were loud.
        let loudest        = dry_mag.iter().fold(0.0_f32, |a, &b| a.max(b)).max(THERMAL_LOUDEST_FLOOR);
        let inv_loudest    = 1.0 / loudest;

        // 1. Heat update. cool_factor is applied AFTER adding heat_in (plan §10.3).
        let temp = &mut self.temperature_local[channel][..num_bins];
        for k in 0..num_bins {
            let r         = dry_mag[k] * inv_loudest;
            let heat_in   = strength_curve[k].clamp(0.0, THERMAL_HEAT_STRENGTH_CLAMP_HI)
                            * r * r * THERMAL_HEAT_RATE * dt;
            let cool_rate = damping_curve[k].clamp(0.0, THERMAL_DAMPING_CLAMP_HI)
                            * THERMAL_COOL_RATE_SCALE;
            let cool_factor = (1.0 - cool_rate * dt).max(0.0);
            temp[k] = ((temp[k] + heat_in) * cool_factor).min(THERMAL_TEMP_CEILING);
        }

        // 2. Detune: accumulate each bin's phase offset (wrapped every hop) and apply it.
        //    Hoist the per-hop invariant: dphi = dphi_per_unit · temp[k].
        let dphi_per_unit = 2.0 * PI * THERMAL_DETUNE_HZ_PER_TEMP * dt;
        let offset = &mut self.prev_phase[channel][..num_bins];
        for k in 0..num_bins {
            let dphi = dphi_per_unit * temp[k] * mix_curve[k].clamp(0.0, 1.0);
            offset[k] = wrap_phase(offset[k] + dphi);
            rotate_bin(bins, ctx.unwrapped_phase, k, offset[k]);
        }

        // 3. Mirror local temperature into BinPhysics (50/50 blend with upstream).
        if let Some(p) = physics {
            for k in 0..num_bins {
                p.temperature[k] = (1.0 - THERMAL_PHYSICS_BLEND) * p.temperature[k]
                                  + THERMAL_PHYSICS_BLEND * temp[k];
            }
        }
    }

    /// Tuning fork resonance — sympathetic frequency clusters.
    ///
    /// Each hop:
    /// 1. Re-detect the loudest local-magnitude peaks (above `TUNING_FORK_MIN_REL` of the
    ///    loudest bin) whose STRENGTH-curve value is above `TUNING_FORK_STRENGTH_THRESHOLD`,
    ///    spaced at least `tuning_fork_min_sep` bins apart, up to `MAX_TUNING_FORKS` (16) total.
    /// 2. For each detected fork at bin `kf` with frequency `freq`, advance a per-bin
    ///    phase carrier in `displacement[side]` by `2π·freq·dt` for every neighbour bin
    ///    `side` within `reach_bins` radius, then apply `sin(carrier)` phase rotation
    ///    scaled by `modulation_depth · (1/distance) · mix` (through `rotate_bin`: PLPV
    ///    trajectory, or the complex plane).
    ///
    /// No allocation, no probe write (probe gathered in `process()` Step 6).
    fn apply_tuning_fork(
        &mut self,
        channel: usize,
        bins: &mut [Complex<f32>],
        dt: f32,
        num_bins: usize,
        ctx: &ModuleContext<'_>,
    ) {
        use std::f32::consts::PI;

        // Hoist curve slice refs before the `&mut self.displacement` borrow in pass 2.
        // (smoothed_curves and tuning_forks are disjoint fields, so the pass-1 mutation
        // of tuning_forks doesn't conflict with these immutable borrows.)
        let strength_curve = &self.smoothed_curves[channel][0][..num_bins];
        let reach_curve    = &self.smoothed_curves[channel][2][..num_bins];
        let mix_curve      = &self.smoothed_curves[channel][4][..num_bins];

        let tuning_fork_min_sep = self.scalars.tuning_fork_min_sep as usize;

        // -- 1. Re-detect forks each hop: loud peaks above threshold, with min separation. --
        self.tuning_forks[channel].clear();
        let mut peaks: SmallVec<[(usize, f32); MAX_PEAKS]> = SmallVec::new();
        find_peaks(&self.dry_mag_scratch[channel][..num_bins], num_bins, 0, 0.0, &mut peaks);
        let max_mag = peaks.iter().fold(0.0_f32, |a, p| a.max(p.1));
        let mut last_pick: isize = -(tuning_fork_min_sep as isize) - 1;
        for &(k, m) in peaks.iter() {
            if m < TUNING_FORK_MIN_REL * max_mag { continue; }
            // STRENGTH-curve gating: only bins where Resonance is up register as forks.
            if strength_curve[k] < TUNING_FORK_STRENGTH_THRESHOLD { continue; }
            if (k as isize - last_pick) >= tuning_fork_min_sep as isize {
                // Convert bin index to Hz using actual sample rate / fft size.
                let freq = (k as f32) * (self.sample_rate / self.fft_size as f32);
                if self.tuning_forks[channel].len() < MAX_TUNING_FORKS {
                    self.tuning_forks[channel].push((k, freq));
                    last_pick = k as isize;
                }
            }
        }

        if self.tuning_forks[channel].is_empty() { return; }

        // -- 2. For each fork, modulate phase of bins within REACH by sin(carrier). --
        //    One carrier per fork, stored in displacement[kf] and advanced once per hop.
        //    Phase advance = 2π·k/overlap (fractional cycles). When k is an integer
        //    multiple of the overlap (e.g. k=300, overlap=4 → exactly 75 full cycles),
        //    the advance rem_euclid(2π) is zero and the carrier would stall. A small
        //    per-fork nudge (TUNING_FORK_CARRIER_NUDGE × fork_idx) prevents this without
        //    audibly colouring the modulation rate.
        //    SmallVec stack-only clone (capacity = MAX_TUNING_FORKS = 16) — no heap alloc.
        let forks = self.tuning_forks[channel].clone();
        let displacement = &mut self.displacement[channel][..num_bins];

        for (fork_idx, (kf, freq)) in forks.iter().enumerate() {
            let kf = *kf;
            let freq = *freq;
            let reach_bins = (reach_curve[kf].clamp(0.1, TUNING_FORK_REACH_CLAMP_HI)
                              * TUNING_FORK_REACH_BIN_SCALE)
                             .round() as usize;
            let modulation_depth = strength_curve[kf]
                                       .clamp(0.0, TUNING_FORK_STRENGTH_MAX)
                                   * TUNING_FORK_DEPTH_SCALE;
            // Carrier phase advance: fractional-cycle part of 2π·freq·dt, plus nudge to
            // prevent stall when freq·dt is an integer (bin at integer-overlap-multiple).
            let raw_advance = (2.0 * PI * freq * dt).rem_euclid(2.0 * PI);
            // Index is 1-based so even the first fork gets a non-zero nudge.
            let nudge = TUNING_FORK_CARRIER_NUDGE * (fork_idx + 1) as f32;
            let phase_advance = raw_advance + nudge;
            // Advance the fork's own carrier (displacement[kf]) once per hop; wrap to (−π, π].
            displacement[kf] = (displacement[kf] + phase_advance).rem_euclid(2.0 * PI) - PI;
            let carrier_sin = displacement[kf].sin();

            for d in 1..=reach_bins {
                let weight = 1.0 / d as f32;
                // Process both sides: bin at kf+d and bin at kf-d (saturating sub guards ≥0).
                let sides = [kf.saturating_add(d), kf.saturating_sub(d)];
                for side in sides {
                    if side >= num_bins { continue; }
                    let mix = mix_curve[side].clamp(0.0, 1.0);
                    let dphi = modulation_depth * weight * carrier_sin * mix;
                    rotate_bin(bins, ctx.unwrapped_phase, side, dphi);
                }
            }
        }
    }

    /// Fraction of a peak's magnitude carved per unit STRENGTH (Carve Depth 100 % = 60 %).
    const DIAMAGNET_CARVE_PER_STRENGTH: f32 = 0.6;
    /// Maximum fraction of a bin's magnitude that may be carved per hop.
    const DIAMAGNET_MAX_CARVE_FRAC: f32 = 0.95;
    /// Bins-per-unit-reach factor: reach_curve value of 1.0 → 16 neighbour bins.
    const DIAMAGNET_REACH_SCALE: f32 = 16.0;
    /// REACH curve lower clamp; below this, the kernel still emits one neighbour pair.
    const DIAMAGNET_REACH_CLAMP_LO: f32 = 0.1;
    /// REACH curve upper clamp; caps reach at 4 × REACH_SCALE = 64 bins each side.
    const DIAMAGNET_REACH_CLAMP_HI: f32 = 4.0;
    /// Guard against division by near-zero total weight (boundary bins with no neighbours).
    const DIAMAGNET_MIN_TOTAL_W: f32 = 1e-6;
    /// Guard against dividing by a near-zero dry magnitude when computing the scale factor.
    const DIAMAGNET_MIN_DRY_MAG: f32 = 1e-9;
    /// Minimum carve fraction below which a bin is skipped (avoid useless work).
    const DIAMAGNET_MIN_CARVE_FRAC: f32 = 1e-6;

    /// Diamagnet — energy-conserving spectral carving.
    ///
    /// Every spectral peak (a local maximum above a tenth of the loudest bin) expels a fraction
    /// `STRENGTH · 0.6` of its magnitude into its neighbours, weighted by 1/distance within the
    /// REACH window, conserving total spectral magnitude: peaks are hollowed out and the space
    /// around them fills. A STRENGTH of 0 leaves a region untouched. (The earlier form carved only
    /// where the curve was above 105 %, so a fresh slot with every curve at 100 % did nothing.)
    /// Reads dry magnitudes from `self.dry_mag_scratch[channel]` (pre-filled by
    /// `process()` before kernel dispatch).
    #[allow(clippy::too_many_arguments)]
    fn apply_diamagnet(
        &mut self,
        channel: usize,
        bins: &mut [Complex<f32>],
        _dt: f32,
        num_bins: usize,
        _physics: Option<&BinPhysics>,
    ) {
        // -- Bind immutable curve slices used in the simple passes. --
        // reach_curve is read inside pass B alongside indexed accesses to mag_prev,
        // dry_mag_scratch, and diamagnet_new_mag (all on `self`); rather than juggle
        // four overlapping borrows we take reach via direct triple-index inside the loop.
        let strength_curve = &self.smoothed_curves[channel][0][..num_bins];
        let mix_curve      = &self.smoothed_curves[channel][4][..num_bins];

        // -- 1. Compute carve fraction per bin: peaks only, scaled by the STRENGTH curve. --
        //    Stored in mag_prev[channel] used as scratch (process() immediately
        //    overwrites mag_prev with KE+PE after this kernel returns).
        {
            let dry   = &self.dry_mag_scratch[channel][..num_bins];
            let carve = &mut self.mag_prev[channel][..num_bins];
            let floor = PEAK_MIN_REL_MAX * dry.iter().fold(0.0_f32, |a, &b| a.max(b));
            carve.fill(0.0);
            for k in 1..(num_bins - 1) {
                if dry[k] > floor && dry[k] > dry[k - 1] && dry[k] > dry[k + 1] {
                    carve[k] = (strength_curve[k].clamp(0.0, 2.0) * Self::DIAMAGNET_CARVE_PER_STRENGTH)
                        .min(Self::DIAMAGNET_MAX_CARVE_FRAC);
                }
            }
        }

        // -- 2. Pass A: copy dry magnitudes into dedicated new_mag scratch. --
        {
            let dry_mag = &self.dry_mag_scratch[channel][..num_bins];
            let new_mag = &mut self.diamagnet_new_mag[channel][..num_bins];
            new_mag.copy_from_slice(dry_mag);
        }

        // -- 3. Pass B: for each carve source, subtract from its bin and
        //    redistribute outward to neighbours weighted by 1/distance. --
        for k in 0..num_bins {
            let frac = self.mag_prev[channel][k];
            if frac < Self::DIAMAGNET_MIN_CARVE_FRAC { continue; }

            let reach_val = self.smoothed_curves[channel][2][k];
            let reach = (reach_val.clamp(Self::DIAMAGNET_REACH_CLAMP_LO, Self::DIAMAGNET_REACH_CLAMP_HI)
                         * Self::DIAMAGNET_REACH_SCALE).round() as usize;
            if reach < 1 { continue; }

            let dry_k = self.dry_mag_scratch[channel][k];
            let take  = dry_k * frac;

            // Subtract from this bin.
            self.diamagnet_new_mag[channel][k] -= take;

            // Sum neighbour weights.
            let mut total_w = 0.0_f32;
            for d in 1..=reach {
                if k + d < num_bins { total_w += 1.0 / d as f32; }
                if k >= d           { total_w += 1.0 / d as f32; }
            }
            if total_w < Self::DIAMAGNET_MIN_TOTAL_W {
                // Boundary bin: nowhere to send energy; carved energy is lost.
                continue;
            }

            // Distribute proportionally. take and inv_total_w are loop-invariant across d.
            let take_per_unit = take / total_w;
            for d in 1..=reach {
                let share = take_per_unit * (1.0 / d as f32);
                if k + d < num_bins {
                    self.diamagnet_new_mag[channel][k + d] += share;
                }
                if k >= d {
                    self.diamagnet_new_mag[channel][k - d] += share;
                }
            }
        }

        // -- 4. Apply new magnitudes to bins, blended by MIX. --
        for k in 0..num_bins {
            let dry_k  = self.dry_mag_scratch[channel][k];
            let new_k  = self.diamagnet_new_mag[channel][k].max(0.0);
            let mix    = mix_curve[k].clamp(0.0, 1.0);
            let scale  = if dry_k > Self::DIAMAGNET_MIN_DRY_MAG {
                new_k / dry_k
            } else {
                new_k.min(1.0)
            };
            let wet_re = bins[k].re * scale;
            let wet_im = bins[k].im * scale;
            bins[k].re = bins[k].re * (1.0 - mix) + wet_re * mix;
            bins[k].im = bins[k].im * (1.0 - mix) + wet_im * mix;
        }
    }
}

// ── SpectralModule impl ────────────────────────────────────────────────────

impl SpectralModule for KineticsModule {
    fn process(
        &mut self,
        channel: usize,
        _stereo_link: StereoLink,
        _target: FxChannelTarget,
        bins: &mut [Complex<f32>],
        sidechain: Option<&[f32]>,
        curves: &[&[f32]],
        suppression_out: &mut [f32],
        mut physics: Option<&mut BinPhysics>,
        ctx: &ModuleContext<'_>,
    ) {
        debug_assert!(channel < 2);
        let num_bins = ctx.num_bins.min(bins.len()).min(suppression_out.len());
        let dt = hop_dt(ctx.sample_rate, ctx.fft_size);

        // -- 1. Smooth all five parameter curves through the 1-pole at this hop. --
        for c in 0..5 {
            if c >= curves.len() {
                // No curve provided — hold previous smoothed value.
                continue;
            }
            debug_assert!(
                curves[c].len() >= num_bins,
                "kinetics: curve {} length {} < num_bins {}",
                c, curves[c].len(), num_bins
            );
            let src = &curves[c][..num_bins];
            let dst = &mut self.smoothed_curves[channel][c][..num_bins];
            smooth_curve_one_pole(dst, src, dt);
        }

        // -- 2. Capture dry magnitudes into pre-allocated scratch (no alloc). --
        // Kernels read dry magnitudes from self.dry_mag_scratch[channel] directly,
        // which avoids holding a &[f32] borrow on self during the &mut self kernel calls.
        for k in 0..num_bins {
            self.dry_mag_scratch[channel][k] = bins[k].norm();
        }

        // Update the slow-attack max_dry envelope used as the displacement-cap reference in
        // apply_hooke and apply_gravity_well.  A VERY slow attack (alpha = 0.01, τ ≈ 100 hops)
        // means the cap cannot quickly track an upstream kernel's amplified output, preventing
        // the runaway loop where GravityWell's growing bins raise Hooke's cap each hop.
        // On the very first hop after a reset the pre-update value is 0; we prime the smoother
        // directly to `cur_max` so the cap is meaningful from hop 1.
        {
            let cur_max = self.dry_mag_scratch[channel][..num_bins]
                .iter().fold(0.0_f32, |a, &b| a.max(b));
            const ALPHA: f32 = 0.01; // τ ≈ 100 hops
            let prev = self.max_dry_smoothed[channel];
            if prev < 1e-9 {
                // Cold start: prime to current max so the cap is correct on hop 1.
                self.max_dry_smoothed[channel] = cur_max.max(1e-6);
            } else {
                self.max_dry_smoothed[channel] = prev * (1.0 - ALPHA) + cur_max * ALPHA;
            }
        }

        // -- 3. Apply the active mode's force kernel. --
        // Reborrow physics for each arm via as_deref / as_deref_mut so the
        // borrow checker sees independent borrows per arm (Rust 2021 NLL).
        match self.mode {
            KineticsMode::Hooke => {
                self.apply_hooke(channel, bins, dt, num_bins, physics.as_deref());
            }
            KineticsMode::GravityWell => {
                self.apply_gravity_well(channel, bins, dt, num_bins, sidechain, ctx, physics.as_deref());
            }
            KineticsMode::InertialMass => {
                self.apply_inertial_mass(channel, bins, dt, num_bins, sidechain, ctx, physics.as_deref_mut());
            }
            KineticsMode::OrbitalPhase => {
                self.apply_orbital_phase(channel, bins, num_bins, ctx);
            }
            KineticsMode::Ferromagnetism => {
                self.apply_ferromagnetism(channel, bins, num_bins, ctx);
            }
            KineticsMode::ThermalExpansion => {
                self.apply_thermal_expansion(channel, bins, dt, num_bins, ctx, physics.as_deref_mut());
            }
            KineticsMode::TuningFork => {
                self.apply_tuning_fork(channel, bins, dt, num_bins, ctx);
            }
            KineticsMode::Diamagnet => {
                self.apply_diamagnet(channel, bins, dt, num_bins, physics.as_deref());
            }
        }

        // -- 4. Energy-rise hysteresis (after kernel mutated velocity). --
        {
            // Compute KE+PE into mag_prev scratch.
            let strength     = &self.smoothed_curves[channel][0][..num_bins];
            let velocity     = &self.velocity[channel][..num_bins];
            let displacement = &self.displacement[channel][..num_bins];
            let curr_kepe    = &mut self.mag_prev[channel][..num_bins];
            for k in 0..num_bins {
                let v = velocity[k];
                let d = displacement[k];
                let s = strength[k];
                curr_kepe[k] = 0.5 * v * v + 0.5 * s * s * d * d;
            }
        }
        {
            // Apply hysteresis — mutable velocity borrow separated from the above.
            let vel_mut = &mut self.velocity[channel][..num_bins];
            let prev = &self.prev_kepe[channel][..num_bins];
            let curr = &self.mag_prev[channel][..num_bins];
            let rose = &mut self.kepe_rose_last_hop[channel][..num_bins];
            apply_energy_rise_hysteresis(vel_mut, prev, curr, rose);
        }
        // Persist this hop's energy as next-hop's "prev", then restore mag_prev to dry.
        for k in 0..num_bins {
            self.prev_kepe[channel][k] = self.mag_prev[channel][k];
            self.mag_prev[channel][k] = self.dry_mag_scratch[channel][k];
        }

        // -- 5. Suppression delta. --
        for k in 0..num_bins {
            let new_mag = bins[k].norm();
            suppression_out[k] = (new_mag - self.dry_mag_scratch[channel][k]).abs();
        }

        // -- 6. Probe. --
        #[cfg(any(test, feature = "probe"))]
        {
            let probe_bin = (num_bins / 4).min(num_bins.saturating_sub(1));
            self.last_probe_state = ProbeState {
                strength_at_probe:     self.smoothed_curves[channel][0][probe_bin],
                mass_at_probe:         self.smoothed_curves[channel][1][probe_bin],
                displacement_at_probe: self.displacement[channel][probe_bin],
                velocity_at_probe:     self.velocity[channel][probe_bin],
                active_mode_idx:       self.mode as u8,
                well_count:            match self.mode {
                    KineticsMode::GravityWell => self.last_well_count[channel],
                    KineticsMode::TuningFork  => self.tuning_forks[channel].len() as u16,
                    _ => 0,
                },
            };
        }
    }

    fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.fft_size = fft_size;
        let num_bins = fft_size / 2 + 1;
        for ch in 0..2 {
            self.displacement[ch].clear();
            self.displacement[ch].resize(num_bins, 0.0);
            self.velocity[ch].clear();
            self.velocity[ch].resize(num_bins, 0.0);
            self.temperature_local[ch].clear();
            self.temperature_local[ch].resize(num_bins, 0.0);
            self.mag_prev[ch].clear();
            self.mag_prev[ch].resize(num_bins, 0.0);
            self.prev_phase[ch].clear();
            self.prev_phase[ch].resize(num_bins, 0.0);
            self.prev_kepe[ch].clear();
            self.prev_kepe[ch].resize(num_bins, 0.0);
            self.kepe_rose_last_hop[ch].clear();
            self.kepe_rose_last_hop[ch].resize(num_bins, false);
            for c in 0..5 {
                self.smoothed_curves[ch][c].clear();
                // MIX (curve 4) initialises to 0.0 so a cold-start with MIX curve=0
                // gives exact passthrough immediately. Physical params (0-3) initialise
                // to 1.0 (the neutral value for STRENGTH, MASS, REACH, DAMPING).
                let init = if c == 4 { 0.0 } else { 1.0 };
                self.smoothed_curves[ch][c].resize(num_bins, init);
            }
            self.tuning_forks[ch].clear();
            self.sc_env_smoothed[ch] = 0.0;
            self.sc_env_prev[ch] = 0.0;
            self.dry_mag_scratch[ch].clear();
            self.dry_mag_scratch[ch].resize(num_bins, 0.0);
            self.mag_smooth[ch].clear();
            self.mag_smooth[ch].resize(num_bins, 0.0);
            self.diamagnet_new_mag[ch].clear();
            self.diamagnet_new_mag[ch].resize(num_bins, 0.0);
        }
        self.rng_state = [0xC0FF_EE01, 0xBADD_CAFE];
        self.last_well_count = [0; 2];
        self.max_dry_smoothed = [0.0; 2];
    }

    fn module_type(&self) -> ModuleType { ModuleType::Kinetics }
    fn num_curves(&self) -> usize { 5 }

    fn set_kinetics_mode(&mut self, mode: crate::dsp::modules::kinetics::KineticsMode) {
        self.set_mode(mode);
    }
    fn set_kinetics_well_source(&mut self, src: crate::dsp::modules::kinetics::WellSource) {
        self.set_well_source(src);
    }
    fn set_kinetics_mass_source(&mut self, src: crate::dsp::modules::kinetics::MassSource) {
        self.set_mass_source(src);
    }

    fn set_kinetics_scalars(&mut self, scalars: crate::dsp::modules::kinetics::KineticsScalars) {
        self.scalars = scalars;
    }

    #[cfg(any(test, feature = "probe"))]
    fn test_kinetics_scalars(&self) -> Option<crate::dsp::modules::kinetics::KineticsScalars> {
        Some(self.scalars)
    }

    #[cfg(any(test, feature = "probe"))]
    fn last_probe(&self) -> crate::dsp::modules::ProbeSnapshot {
        let p = self.last_probe_state;
        crate::dsp::modules::ProbeSnapshot {
            kinetics_strength:        Some(p.strength_at_probe),
            kinetics_mass:            Some(p.mass_at_probe),
            kinetics_displacement:    Some(p.displacement_at_probe),
            kinetics_velocity:        Some(p.velocity_at_probe),
            kinetics_active_mode_idx: Some(p.active_mode_idx),
            kinetics_well_count:      Some(p.well_count),
            ..Default::default()
        }
    }
}

/// Per-mode `CurveLayout` for Kinetics.
///
/// Curves: 0=STRENGTH, 1=MASS, 2=REACH, 3=DAMPING, 4=MIX.
///
/// Kernel inspection (all curves go through the 1-pole smoother, but only
/// the listed indices are actually consumed by the mode's kernel logic):
/// - Hooke:            reads 0, 1, 2, 3, 4 — all 5 curves.
/// - GravityWell:      reads 0, 1, 2, 3, 4 — all 5 curves.
/// - InertialMass:     reads 1, 4           — writes physics.mass; bins not modified.
/// - OrbitalPhase:     reads 0, 4           — alpha from STRENGTH; MIX blends.
/// - Ferromagnetism:   reads 0, 2, 3, 4     — STRENGTH, REACH, DAMPING (resistance), MIX.
/// - ThermalExpansion: reads 0, 3, 4         — STRENGTH for heat; DAMPING for cooling; MIX.
/// - TuningFork:       reads 0, 2, 4         — STRENGTH (fork threshold/depth), REACH, MIX.
/// - Diamagnet:        reads 0, 2, 4         — STRENGTH for carve fraction, REACH, MIX.
///
/// Wired via `active_layout: Some(crate::dsp::modules::kinetics::active_layout)` on KIN.
pub fn active_layout(mode_byte: u8) -> super::CurveLayout {
    match mode_byte {
        0 => super::CurveLayout {
            // Hooke: spring restoring force toward neighbour average + harmonic springs.
            // All 5 curves used: STRENGTH=spring pull, MASS, REACH=harmonic count, DAMPING, MIX.
            active:          &[0, 1, 2, 3, 4],
            label_overrides: &[(0, "Stiffness"), (1, "Mass"), (2, "Harmonic Reach"), (3, "Damping"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Hooke: each bin's magnitude is sprung toward its neighbours' average (peaks soften, gaps fill); REACH adds sympathetic harmonic springs."),
        },
        1 => super::CurveLayout {
            // GravityWell: attraction toward frequency targets (STRENGTH curve local maxima,
            // sidechain peaks, or MIDI harmonics). All 5 curves used.
            active:          &[0, 1, 2, 3, 4],
            label_overrides: &[(0, "Pull Strength"), (1, "Mass"), (2, "Well Width"), (3, "Damping"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Gravity Well: bins near a well are boosted and the rest give way (energy held); wells come from Pull peaks drawn above 100 % (else the loudest input peaks), sidechain, or MIDI."),
        },
        2 => super::CurveLayout {
            // InertialMass: writes physics.mass per bin; does not modify bins.
            // Only MASS(1) and MIX(4) consumed; STRENGTH/REACH/DAMPING not read.
            active:          &[1, 4],
            label_overrides: &[(1, "Mass"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Inertial Mass: heavy bins follow the input slowly (magnitude inertia); the mass is also written into BinPhysics for downstream Kinetics slots. MIX blends."),
        },
        3 => super::CurveLayout {
            // OrbitalPhase: peak-driven paired-bin linear phase shift.
            // Only STRENGTH(0) for alpha and MIX(4). MASS/REACH/DAMPING not read.
            active:          &[0, 4],
            label_overrides: &[(0, "Rotation"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Orbital Phase: satellite bins around spectral peaks are rotated in opposite directions; ROTATION sets the angle."),
        },
        4 => super::CurveLayout {
            // Ferromagnetism: pulls satellite phases toward peak phase.
            // STRENGTH(0) for alpha, REACH(2) for satellite window, DAMPING(3)=resistance, MIX(4).
            // MASS(1) not read.
            active:          &[0, 2, 3, 4],
            label_overrides: &[(0, "Align Strength"), (2, "Width"), (3, "Damping"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Ferromagnetism: satellite bins' phases are pulled toward nearby spectral peaks; DAMPING adds phase resistance."),
        },
        5 => super::CurveLayout {
            // ThermalExpansion: heat accumulation drives frequency-detune phase rotation.
            // STRENGTH(0) for heat input, DAMPING(3) for cooling rate, MIX(4).
            // MASS(1) and REACH(2) not read.
            active:          &[0, 3, 4],
            label_overrides: &[(0, "Heating"), (3, "Cooling"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Thermal Expansion: per-bin temperature accumulates from signal energy; heat detunes the bin (its phase offset accumulates every hop)."),
        },
        6 => super::CurveLayout {
            // TuningFork: sympathetic resonance clusters around detected fork peaks.
            // STRENGTH(0) for fork detection + modulation depth, REACH(2) for radius, MIX(4).
            // MASS(1) and DAMPING(3) not read.
            active:          &[0, 2, 4],
            label_overrides: &[(0, "Resonance"), (2, "Width"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Tuning Fork: the loudest peaks act as resonators; neighbours within REACH receive sympathetic phase modulation scaled by RESONANCE."),
        },
        _ => super::CurveLayout {
            // Diamagnet: energy-conserving spectral carving toward neighbours.
            // STRENGTH(0) for carve fraction, REACH(2) for redistribution window, MIX(4).
            // MASS(1) and DAMPING(3) not read.
            active:          &[0, 2, 4],
            label_overrides: &[(0, "Carve Depth"), (2, "Reach"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Diamagnet: every spectral peak donates a share of its magnitude to its neighbours, weighted by 1/distance; conserves total magnitude."),
        },
    }
}
