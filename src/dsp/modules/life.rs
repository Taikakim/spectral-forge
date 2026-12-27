//! Life module — fluid/physical-metaphor spectral processing.
//!
//! Ten modes ship across Phase 5a tasks:
//! - **Viscosity**       — FTCS finite-volume diffusion (Task 3)
//! - **SurfaceTension**  — adjacent peak coalescence (Task 4)
//! - **Crystallization** — sustain-driven phase lock + BinPhysics write (Task 5)
//! - **Archimedes**      — volume-conserving global ducking (Task 6)
//! - **NonNewtonian**    — rate-limit transients (Task 7)
//! - **Stiction**        — static/kinetic friction (Task 8)
//! - **Yield**           — fabric tearing with phase scramble (Task 9)
//! - **Capillary**       — upward harmonic wicking, three-pass (Task 10)
//! - **Sandpaper**       — granular phase friction sparks (Task 11)
//! - **Brownian**        — temperature-driven random walk (Task 12)
//!
//! Task 3 (Viscosity) is implemented; Tasks 4–12 land per-mode kernels via
//! the `match self.mode` dispatch in `process()`.

use std::cell::Cell;

use num_complex::Complex;
use serde::{Deserialize, Serialize};

use crate::dsp::modules::{
    FxChannelTarget, ModuleContext, ModuleType, SpectralModule, StereoLink,
};

// ── Constants ──────────────────────────────────────────────────────────────

/// FTCS diffusion stability clamp (research finding from ideas/.../11-life.md).
/// Used by the Viscosity kernel (Task 3).
const VISCOSITY_D_MAX: f32 = 0.45;

/// Base LP coefficient for the per-bin sustain envelope. Effective alpha per hop
/// is `SUSTAIN_LP_ALPHA * (1.0 + speed * 4.0)` → range `[0.05, 0.25]`. At the
/// default STFT hop (2048/4 = 512 samples, 48 kHz) this yields τ ≈ 208 ms at
/// speed=0 and τ ≈ 37 ms at speed=1.
/// Used by the Capillary (Task 10) and Crystallization (Task 5) kernels.
const SUSTAIN_LP_ALPHA: f32 = 0.05;

/// Surface Tension steal fraction per hop at a Pull Strength of 100 % (curve 1.0): 30 % of a weaker
/// adjacent neighbour (less with distance). Curve 2.0 doubles it.
const SURFACE_TENSION_AMT_PER_UNIT: f32 = 0.3;

/// Surface Tension max steal fraction per hop (50 %). Cap so even the max-amount, max-reach case
/// can't drain a neighbour in a single hop.
const SURFACE_TENSION_AMT_MAX: f32 = 0.5;

/// Surface Tension max reach in bins. Curve range maps `[0, 2]` → `[0, 8]`.
const SURFACE_TENSION_REACH_MAX: i32 = 8;

/// Archimedes — minimum residual signal kept after ducking (5%). Even at max
/// overflow × max amount, the wet path keeps at least this fraction of the dry
/// signal, so an out-of-control overflow can never null the bus.
const ARCHIMEDES_DUCK_FLOOR: f32 = 0.05;

/// Archimedes — capacity (the frame RMS amplitude where ducking starts) at a Capacity of 100 %
/// (curve 1.0 maps to `avg_thresh` 0.5, so this is the RMS at `avg_thresh` = 1.0): -26 dBFS RMS.
const ARCHIMEDES_CAPACITY_RMS: f32 = 0.05;

/// Archimedes — guard against zero-capacity divide. If `avg_thresh` collapses to 0, the capacity
/// floors here (-100 dBFS RMS).
const ARCHIMEDES_CAPACITY_FLOOR: f32 = 1e-5;

/// Archimedes — ducking slope per unit of Duck Depth: dB of gain reduction per dB the frame RMS is
/// over capacity. 100 % depth ducks a quarter of the overflow (a signal 8 dB over capacity loses
/// 2 dB), 200 % half of it.
const ARCHIMEDES_SLOPE: f32 = 0.25;

/// Archimedes — frame RMS from the half-spectrum power: Parseval for a Hann-windowed frame gives
/// `rms = sqrt(sum |X|^2 * 2 / 0.375) / N`. Independent of the FFT size.
const ARCHIMEDES_RMS_K: f32 = 2.309_401; // sqrt(2 / 0.375)

/// Non-Newtonian — accumulated displacement cap. Bounds growth during long
/// transient streaks so downstream Stiction/Yield see a finite value. Stiction
/// clamps its own input to ~1.0 anyway, but capping here prevents the field
/// from drifting unbounded across hours of audio.
const NON_NEWTONIAN_DISPLACEMENT_CAP: f32 = 10.0;

/// Reference amplitude of the Life scales that need a level: a -40 dBFS sine. The raw magnitude of
/// a Hann-windowed sine grows with the FFT size (A * N / 4), so `unit_mag` converts.
const REF_AMP: f32 = 0.01;

/// Raw bin magnitude of a sine at `REF_AMP`.
#[inline]
fn unit_mag(fft_size: usize) -> f32 {
    REF_AMP * fft_size as f32 * 0.25
}

/// Relative velocity of a bin: the share of its magnitude that changed since the last hop,
/// `v / (mag + v + floor)`, in `[0, 1)`. `v` is `BinPhysics::velocity`, the magnitude change per
/// hop in raw bin units, which says nothing about how fast a bin moves relative to its own level
/// (and scales with the FFT size and the input level). The floor (a few percent of a reference
/// sine) keeps a bin that is almost silent from counting as fast.
#[inline]
fn relative_velocity(v: f32, mag: f32, unit: f32) -> f32 {
    v / (mag + v + 0.05 * unit)
}

/// Relative velocity at a Rate Limit / Slip Point of 100 % (curve 1.0, mapped by `curve * 0.5`
/// to `[0, 1]`, times this): a bin that changes by this share of its magnitude per hop is moving.
const SLIP_REL_SCALE: f32 = 0.2;

/// Stiction — share of a stuck bin's magnitude that Friction removes at 100 % (curve 1.0).
/// 200 % removes all of it.
const STICTION_HOLD: f32 = 0.5;

/// Non-Newtonian — gain reduction per unit of relative velocity over the Rate Limit, at Limit
/// Depth 100 % (`gain = 1 / (1 + depth * excess)`).
const NON_NEWTONIAN_DEPTH: f32 = 5.0;

/// Stiction — minimum hop-to-hop decay of `is_moving`. Even at speed=0 a bin
/// re-locks within ~20 hops after velocity drops below threshold.
const STICTION_DECAY_MIN: f32 = 0.05;

/// Stiction — additional decay range scaled by speed curve. At speed=1 total
/// decay per hop is 0.5, so a bin re-locks in ~2 hops.
const STICTION_DECAY_RANGE: f32 = 0.45;

/// Yield — minimum per-hop heal rate of `tear_state`. Even at speed=0 a torn
/// bin heals within ~200 hops after the magnitude drops below the yield threshold.
const YIELD_HEAL_MIN: f32 = 0.005;

/// Yield — additional heal rate range scaled by speed curve. At speed=1 total
/// heal rate is 0.05, so a bin heals within ~20 hops.
const YIELD_HEAL_RANGE: f32 = 0.045;

/// Yield — Tear Point in reference amplitudes (`unit_mag`) at the top of the `curve * 0.5` range:
/// 100 % (curve 1.0) tears bins above 1 reference amplitude (a -40 dBFS sine), 200 % above 2.
const YIELD_TEAR_UNITS: f32 = 2.0;

/// Yield — share of a torn bin that is replaced by the clamped, phase-scrambled copy at Tear Depth
/// 100 % (curve 1.0), the same again at 200 %: a torn bin keeps at least 40 % of its own magnitude
/// at 100 % so tearing is a texture, not a level drop.
const YIELD_DEPTH: f32 = 0.3;

/// Yield — cumulative bias cap in BinPhysics. Prevents the field from drifting
/// unbounded during long high-energy passages.
const YIELD_BIAS_CAP: f32 = 10.0;

/// Capillary: per-hop drain rate scaling (curve * SCALE) and hard cap.
const CAPILLARY_AMOUNT_SCALE: f32 = 0.25;
const CAPILLARY_AMOUNT_MAX:   f32 = 0.5;
/// Capillary: reach in bins = (curve * SCALE) clamped to [REACH_MIN, REACH_MAX].
const CAPILLARY_REACH_SCALE:  f32 = 16.0;
const CAPILLARY_REACH_MIN:    i32 = 1;
const CAPILLARY_REACH_MAX:    i32 = 32;
/// Capillary: silent-bin threshold for phase-vs-fresh-tone branch.
const CAPILLARY_SILENT_FLOOR: f32 = 1e-9;

/// Sandpaper — magnitude floor below which a bin is treated as silent.
const SANDPAPER_MAG_FLOOR:    f32 = 1e-6;
/// Sandpaper — per-hop spark amount: curve * SCALE clamped to [0, MAX].
const SANDPAPER_AMOUNT_SCALE: f32 = 0.05;
const SANDPAPER_AMOUNT_MAX:   f32 = 0.1;
/// Sandpaper — log-offset shaping. log_offset = ((1+reach) * log2(max(k,1)) * BASE);
/// k=0 and k=1 both produce a zero log term, falling back to SANDPAPER_MIN_OFFSET.
const SANDPAPER_LOG_OFFSET_BASE: f32 = 1.5;
/// Sandpaper — minimum upward bin offset (so adjacent sparks never deposit
/// into themselves or k+1).
const SANDPAPER_MIN_OFFSET:   usize = 2;
/// Sandpaper — hard cap on per-bin magnitude after spark deposit. Matches
/// the volume-conservation philosophy of other Life kernels.
const SANDPAPER_SPARK_CAP:    f32 = 10.0;
/// Sandpaper — silent-deposit floor for the wet branch (same role as
/// CAPILLARY_SILENT_FLOOR; reuse if you'd rather, but keep distinct so
/// future tuning of one doesn't perturb the other).
const SANDPAPER_SILENT_FLOOR: f32 = 1e-9;

/// Brownian — ambient temperature every bin has before any upstream module heats it, so the mode
/// works on its own. An upstream `BinPhysics::temperature` (Circuit, Kinetics) adds to it.
const BROWNIAN_AMBIENT: f32 = 1.0;
/// Brownian — upper bound on the upstream temperature taken into account.
const BROWNIAN_TEMP_MAX: f32 = 3.0;
/// Brownian — standard deviation of the walk (gain in nepers, phase in radians) at Temperature
/// 100 % (curve 1.0) and ambient temperature: about 2 dB of gain and 0.25 rad of phase.
const BROWNIAN_STD: f32 = 0.25;
/// Brownian — mean-reversion time of the walk. The walk is an Ornstein-Uhlenbeck process, so it
/// wanders over a few hundred milliseconds but never drifts off.
const BROWNIAN_TAU_S: f32 = 0.1;
/// Brownian — bounds of the gain walk in nepers (-8.7 dB .. +4.3 dB): keeps curve 2.0 bounded.
const BROWNIAN_GAIN_MIN: f32 = -1.0;
const BROWNIAN_GAIN_MAX: f32 = 0.5;
/// Brownian — standard deviation of one `xorshift32_signed_unit` draw (uniform on [-1, 1)).
const UNIFORM_STD: f32 = 0.577_350_3;

// ── LifeMode ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LifeMode {
    Viscosity,
    SurfaceTension,
    Crystallization,
    Archimedes,
    NonNewtonian,
    Stiction,
    Yield,
    Capillary,
    Sandpaper,
    Brownian,
}

impl Default for LifeMode {
    fn default() -> Self {
        LifeMode::Viscosity
    }
}

// ── LifeScalars ────────────────────────────────────────────────────────────

/// Per-mode hardcoded-scale multipliers exposed for prototyping. Each field's
/// safe_default = 1.0 reproduces the current hardcoded behaviour exactly.
/// At 0.0 the corresponding mode goes inert; at 2.0 it runs at twice the
/// hardcoded scale. See docs/superpowers/specs/2026-05-09-prototyping-exposable-scalars-design.md §1.
#[derive(Clone, Copy, Debug)]
pub struct LifeScalars {
    pub viscosity_scale:        f32,
    pub surface_tension_scale:  f32,
    pub non_newtonian_scale:    f32,
    pub stiction_scale:         f32,
    pub yield_scale:            f32,
    pub capillary_scale:        f32,
    pub sandpaper_scale:        f32,
    pub brownian_scale:         f32,
}

impl LifeScalars {
    pub fn safe_default() -> Self {
        Self {
            viscosity_scale:        1.0,
            surface_tension_scale:  1.0,
            non_newtonian_scale:    1.0,
            stiction_scale:         1.0,
            yield_scale:            1.0,
            capillary_scale:        1.0,
            sandpaper_scale:        1.0,
            brownian_scale:         1.0,
        }
    }
}

impl Default for LifeScalars {
    fn default() -> Self { Self::safe_default() }
}

// ── PRNG helpers ───────────────────────────────────────────────────────────

/// Xorshift32 PRNG step — returns the raw state value.
/// Used by the Yield (Task 9) and Brownian (Task 12) kernels.
#[inline]
fn xorshift32_step(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

/// Xorshift32 PRNG step mapped to `[-1.0, 1.0)`.
/// Used by the Yield (Task 9) and Brownian (Task 12) kernels.
#[inline]
fn xorshift32_signed_unit(state: &mut u32) -> f32 {
    let u = xorshift32_step(state);
    (u as f32 / u32::MAX as f32) * 2.0 - 1.0
}

// ── LifeModule ─────────────────────────────────────────────────────────────

pub struct LifeModule {
    mode: LifeMode,
    scalars: LifeScalars,
    /// Per-channel per-bin power envelope — Viscosity, Archimedes, NonNewtonian, Stiction, Yield.
    scratch_power: [Vec<f32>; 2],
    /// Per-channel per-bin magnitude scratch — SurfaceTension, Sandpaper.
    scratch_mag: [Vec<f32>; 2],
    /// Per-channel per-bin sustain LP envelope — Capillary + Crystallization.
    sustain_envelope: [Vec<f32>; 2],
    /// Per-channel per-bin capillary carry state — Capillary.
    wick_carry: [Vec<f32>; 2],
    /// Per-channel per-bin yield/tearing state — Yield.
    tear_state: [Vec<f32>; 2],
    /// Per-channel per-bin stiction moving indicator — Stiction.
    is_moving: [Vec<f32>; 2],
    /// Per-channel per-bin gain walk in nepers — Brownian.
    gain_walk: [Vec<f32>; 2],
    /// Per-channel per-bin phase walk in radians — Brownian.
    phase_walk: [Vec<f32>; 2],
    /// Per-channel xorshift32 PRNG state — Yield + Brownian.
    rng_state: [u32; 2],
    sample_rate: f32,
    fft_size: usize,
}

impl LifeModule {
    pub fn new() -> Self {
        Self {
            mode: LifeMode::default(),
            scalars: LifeScalars::safe_default(),
            scratch_power:    [Vec::new(), Vec::new()],
            scratch_mag:      [Vec::new(), Vec::new()],
            sustain_envelope: [Vec::new(), Vec::new()],
            wick_carry:       [Vec::new(), Vec::new()],
            tear_state:       [Vec::new(), Vec::new()],
            is_moving:        [Vec::new(), Vec::new()],
            gain_walk:        [Vec::new(), Vec::new()],
            phase_walk:       [Vec::new(), Vec::new()],
            rng_state: [0xCAFE_F00D, 0xDEAD_BEEF],
            sample_rate: 48_000.0,
            fft_size: 2048,
        }
    }

    /// Set mode directly. Used by Task 13 (per-slot persistence) and tests.
    pub fn set_mode(&mut self, mode: LifeMode) {
        if mode != self.mode {
            // The walk states are only meaningful to Brownian; start it from rest.
            for ch in 0..2 {
                self.gain_walk[ch].fill(0.0);
                self.phase_walk[ch].fill(0.0);
            }
        }
        self.mode = mode;
    }
}

impl Default for LifeModule {
    fn default() -> Self { Self::new() }
}

/// FTCS finite-volume diffusion of `|bin|^2` (power) with harmonic-mean face flux.
/// Reflective boundaries (zero flux at k=0 and k=num_bins-1).
/// Phase preserved via complex scaling.
fn apply_viscosity(
    bins: &mut [Complex<f32>],
    scratch_power: &mut [f32],
    scratch_mag: &mut [f32],
    curves: &[&[f32]],
    viscosity_scale: f32,
) {
    const EPS: f32 = 1e-12;

    let amount_c = curves[0];
    let mix_c    = curves[4];

    let num_bins = bins.len();
    let d_max = VISCOSITY_D_MAX * viscosity_scale;

    for k in 0..num_bins {
        let mag = bins[k].norm();
        scratch_mag[k]   = mag;
        scratch_power[k] = mag * mag;
    }

    // Power diffusion reads from `scratch_power` (pre-hop snapshot); `bins` is
    // written only at index k, so in-place phasor scaling is safe.
    for k in 1..num_bins - 1 {
        let d_k     = (amount_c[k]     * d_max).clamp(0.0, d_max);
        let d_kp1   = (amount_c[k + 1] * d_max).clamp(0.0, d_max);
        let d_km1   = (amount_c[k - 1] * d_max).clamp(0.0, d_max);
        let d_face_right = 2.0 * d_k * d_kp1 / (d_k + d_kp1 + EPS);
        let d_face_left  = 2.0 * d_k * d_km1 / (d_k + d_km1 + EPS);
        let p_new = scratch_power[k]
            + d_face_right * (scratch_power[k + 1] - scratch_power[k])
            - d_face_left  * (scratch_power[k]     - scratch_power[k - 1]);

        let p_new   = p_new.max(0.0);
        let mag_new = p_new.sqrt();
        let mix     = mix_c[k].clamp(0.0, 1.0);

        let mag_old = scratch_mag[k];
        let dry = bins[k];
        let wet = if mag_old > EPS {
            dry * (mag_new / mag_old)
        } else {
            // Silent bin receiving incoming flux: inject as real-valued (no phase info).
            Complex::new(mag_new, 0.0)
        };
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

/// Adjacent peak attraction. Bins above THRESHOLD steal a tiny fraction of the
/// magnitude of weaker neighbours within ±REACH bins, weighted 1/distance.
/// Approximately conserves total magnitude (transport, not creation).
fn apply_surface_tension(
    bins: &mut [Complex<f32>],
    scratch_mag: &mut [f32],
    curves: &[&[f32]],
    surface_tension_scale: f32,
) {
    let amount_c = curves[0];
    let thresh_c = curves[1];
    let reach_c  = curves[3];
    let mix_c    = curves[4];

    let num_bins = bins.len();

    for k in 0..num_bins {
        scratch_mag[k] = bins[k].norm();
    }

    // Streaming steal pass: `scratch_mag` is mutated as we iterate. The
    // left-to-right asymmetry is intentional — earlier (lower-k) bins are
    // depleted first by their right neighbours, which then find their left
    // neighbour already weakened and can steal more aggressively. This drives
    // coalescence even when the input is locally uniform.
    for k in 0..num_bins {
        let mag = scratch_mag[k];
        let thresh = (thresh_c[k] * 0.5).clamp(0.0, 1.0);
        if mag <= thresh {
            continue;
        }

        let amt_max = SURFACE_TENSION_AMT_MAX * surface_tension_scale;
        let amt = (amount_c[k] * SURFACE_TENSION_AMT_PER_UNIT * surface_tension_scale).clamp(0.0, amt_max);
        let reach_max = SURFACE_TENSION_REACH_MAX;
        let reach_bins = ((reach_c[k] * (reach_max as f32 * 0.5)) as i32).clamp(1, reach_max);

        let mut accum = 0.0_f32;
        for d in 1..=reach_bins {
            let kl = k as i32 - d;
            let kr = k as i32 + d;
            let weight = amt / d as f32;
            if kl >= 0 {
                let nb = scratch_mag[kl as usize];
                if nb <= mag {
                    let take = nb * weight;
                    accum += take;
                    scratch_mag[kl as usize] -= take;
                }
            }
            if (kr as usize) < num_bins {
                let nb = scratch_mag[kr as usize];
                if nb <= mag {
                    let take = nb * weight;
                    accum += take;
                    scratch_mag[kr as usize] -= take;
                }
            }
        }

        scratch_mag[k] = mag + accum;
    }

    for k in 0..num_bins {
        let old_mag = bins[k].norm();
        let new_mag = scratch_mag[k].max(0.0);
        let scale_wet = if old_mag > 1e-9 { new_mag / old_mag } else { 0.0 };
        let mix = mix_c[k].clamp(0.0, 1.0);
        let dry = bins[k];
        let wet = if old_mag > 1e-9 {
            dry * scale_wet
        } else {
            // Silent bin receiving accumulated mag from neighbour-stealing
            // would otherwise stay zero — inject as real-valued.
            Complex::new(new_mag, 0.0)
        };
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

/// Sustained tonal bins build crystallization. Writes to BinPhysics.crystallization
/// for downstream readers (Freeze). AMOUNT scales the crystallization growth rate;
/// THRESHOLD is the magnitude floor above which a bin counts as "sustained";
/// SPEED scales the LP coefficient (larger = faster build/decay).
fn apply_crystallization(
    bins: &mut [Complex<f32>],
    sustain_envelope: &mut [f32],
    curves: &[&[f32]],
    physics: Option<&mut crate::dsp::bin_physics::BinPhysics>,
    num_bins: usize,
) {
    let amount_c = curves[0];
    let thresh_c = curves[1];
    let speed_c  = curves[2];
    let mix_c    = curves[4];

    for k in 0..num_bins {
        let mag    = bins[k].norm();
        let thresh = (thresh_c[k] * 0.5).clamp(0.0, 1.0);
        let speed  = (speed_c[k]  * 0.5).clamp(0.0, 1.0);
        let alpha  = SUSTAIN_LP_ALPHA * (1.0 + speed * 4.0); // 0.05 .. 0.25

        let sustained = if mag > thresh { 1.0 } else { 0.0 };
        sustain_envelope[k] = sustain_envelope[k] * (1.0 - alpha) + sustained * alpha;

        let amt = amount_c[k].clamp(0.0, 1.0);
        let crystal_local = (sustain_envelope[k] * amt).clamp(0.0, 1.0);

        // v1 phase-lock target: real axis (frozen phase = 0). Future revision may
        // lock to first-observed-phase per slot; keep simple for now.
        let mix    = (mix_c[k].clamp(0.0, 2.0)) * 0.5;
        let target = Complex::new(mag, 0.0);
        let dry    = bins[k];
        let locked = dry * (1.0 - crystal_local) + target * crystal_local;
        bins[k]    = dry * (1.0 - mix) + locked * mix;
    }

    if let Some(p) = physics {
        // BinPhysics merge rule for `crystallization` is Max (see bin_physics.rs:110).
        // Max-merge only: crystallization accumulates and never decays within a
        // session (reset_active() clears it). Permanent crystallization is the
        // intended v1 semantic — downstream readers (Freeze) treat it as a
        // durable latch.
        for k in 0..num_bins {
            let amt = amount_c[k].clamp(0.0, 1.0);
            let crystal_local = (sustain_envelope[k] * amt).clamp(0.0, 1.0);
            p.crystallization[k] = p.crystallization[k].max(crystal_local);
        }
    }
}

/// Volume-conserving ducking. The frame's overall level (RMS amplitude, independent of the FFT
/// size) is the fluid volume; when it exceeds the capacity (THRESHOLD, averaged over the bins) every
/// bin is scaled down by the same gain: `(capacity / rms) ^ slope`, so a signal that is `x` dB over
/// capacity loses `slope * x` dB (slope = AMOUNT * 0.25). Stateless: the gain follows each frame, so
/// it neither pumps after a loud passage nor overshoots when the signal drops. MIX blends wet/dry.
/// Does not use BinPhysics.
fn apply_archimedes(
    bins: &mut [Complex<f32>],
    curves: &[&[f32]],
    num_bins: usize,
    fft_size: usize,
) {
    if num_bins == 0 {
        return;
    }

    let amount_c = curves[0];
    let thresh_c = curves[1];
    let mix_c    = curves[4];

    let mut power = 0.0_f32;
    for k in 0..num_bins {
        power += bins[k].norm_sqr();
    }
    let rms = power.sqrt() * ARCHIMEDES_RMS_K / fft_size as f32;

    let mut sum_amt = 0.0_f32;
    let mut sum_thresh = 0.0_f32;
    for k in 0..num_bins {
        sum_amt    += amount_c[k];
        sum_thresh += thresh_c[k];
    }
    let avg_amt    = (sum_amt    / num_bins as f32).clamp(0.0, 2.0);
    let avg_thresh = (sum_thresh / num_bins as f32 * 0.5).clamp(0.0, 1.0);

    let capacity = (avg_thresh * ARCHIMEDES_CAPACITY_RMS).max(ARCHIMEDES_CAPACITY_FLOOR);
    let duck_factor = if rms > capacity {
        (capacity / rms).powf(avg_amt * ARCHIMEDES_SLOPE).max(ARCHIMEDES_DUCK_FLOOR)
    } else {
        1.0
    };

    for k in 0..num_bins {
        let mix = mix_c[k].clamp(0.0, 1.0);
        let dry = bins[k];
        let wet = bins[k] * duck_factor;
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

/// Oobleck — solidifies under fast amplitude changes (large velocity), passes
/// slow changes freely. Reads `BinPhysics.velocity` (auto-computed by Pipeline) as a share of the
/// bin's own magnitude (`relative_velocity`), so the rate limit does not depend on the level or the
/// FFT size. A bin that changes by more than the Rate Limit is turned down by
/// `1 / (1 + depth * excess)`. Writes `BinPhysics.displacement` (in reference amplitudes) so
/// downstream Stiction/Yield can react.
fn apply_non_newtonian(
    bins: &mut [Complex<f32>],
    curves: &[&[f32]],
    velocity: Option<&[f32]>,
    displacement: Option<&mut [f32]>,
    num_bins: usize,
    non_newtonian_scale: f32,
    unit: f32,
) {
    let amount_c = curves[0];
    let thresh_c = curves[1];
    let mix_c    = curves[4];

    // Single pass: scale wet bins above threshold AND accumulate displacement.
    let mut displacement = displacement;
    for k in 0..num_bins {
        let v = velocity.map(|vs| vs[k]).unwrap_or(0.0);
        if v <= 0.0 {
            continue;
        }
        let mag    = bins[k].norm();
        let rel    = relative_velocity(v, mag, unit);
        let thresh = (thresh_c[k] * 0.5).clamp(0.0, 1.0) * SLIP_REL_SCALE;
        if rel <= thresh {
            continue; // slow enough: bin passes through unchanged.
        }

        let excess = rel - thresh;
        let depth  = amount_c[k].clamp(0.0, 2.0) * NON_NEWTONIAN_DEPTH;
        let scale  = 1.0 / (1.0 + depth * excess);
        let mix    = mix_c[k].clamp(0.0, 1.0);
        let dry    = bins[k];
        let wet    = bins[k] * scale;
        bins[k]    = dry * (1.0 - mix) + wet * mix;

        if let Some(d) = displacement.as_deref_mut() {
            let cap = NON_NEWTONIAN_DISPLACEMENT_CAP * non_newtonian_scale;
            d[k] = (d[k] + excess * mag / unit).min(cap);
        }
    }
}

/// Static + kinetic friction. Bins whose relative velocity (`relative_velocity`) is below the Slip
/// Point are "stuck": Friction holds them down, by `STICTION_HOLD` of their magnitude at 100 %,
/// all of it at 200 %. Bins above the Slip Point are "moving" and pass through; once moving they
/// stay moving for a few hops (Decay) before re-locking. Writes displacement (in reference
/// amplitudes) to BinPhysics (same cap as Non-Newtonian).
fn apply_stiction(
    bins: &mut [Complex<f32>],
    is_moving: &mut [f32],
    curves: &[&[f32]],
    velocity: Option<&[f32]>,
    displacement: Option<&mut [f32]>,
    num_bins: usize,
    stiction_scale: f32,
    unit: f32,
) {
    let amount_c = curves[0];
    let thresh_c = curves[1];
    let speed_c  = curves[2];
    let mix_c    = curves[4];

    // Single pass: update is_moving, scale wet, accumulate displacement.
    let mut displacement = displacement;
    for k in 0..num_bins {
        let v      = velocity.map(|vs| vs[k]).unwrap_or(0.0);
        let mag    = bins[k].norm();
        let rel    = relative_velocity(v, mag, unit);
        let thresh = (thresh_c[k] * 0.5).clamp(0.0, 1.0) * SLIP_REL_SCALE;
        let speed  = (speed_c[k]  * 0.5).clamp(0.0, 1.0);

        if rel > thresh {
            is_moving[k] = 1.0;
        } else {
            let decay = STICTION_DECAY_MIN + speed * STICTION_DECAY_RANGE * stiction_scale;
            is_moving[k] = (is_moving[k] - decay).max(0.0);
        }

        let hold = (amount_c[k].clamp(0.0, 2.0) * STICTION_HOLD).min(1.0);
        // stuck_factor lerps from `1 - hold` (fully stuck, is_moving=0) to `1` (free, is_moving=1).
        let stuck_factor = 1.0 - (1.0 - is_moving[k]) * hold;

        let mix = mix_c[k].clamp(0.0, 1.0);
        let dry = bins[k];
        let wet = bins[k] * stuck_factor;
        bins[k] = dry * (1.0 - mix) + wet * mix;

        if let Some(d) = displacement.as_deref_mut() {
            // Displacement contribution = `stuck * v`. Stuck-but-low-velocity bins
            // accumulate slowly; momentarily-stuck high-velocity bins barely register
            // because `is_moving` was already 1.0 the moment they crossed threshold.
            // This is the static-friction metaphor: visible displacement only when
            // the bin is being held against a real (small) push.
            let stuck = (1.0 - is_moving[k]).clamp(0.0, 1.0);
            d[k] = (d[k] + stuck * v / unit).min(NON_NEWTONIAN_DISPLACEMENT_CAP);
        }
    }
}

/// Fabric tearing. When a bin's magnitude exceeds the yield threshold, its phase
/// is scrambled via xorshift32 PRNG and its magnitude is clamped to the threshold.
/// `tear_state` persists across hops (1.0 = fully torn; decays toward 0 at heal_rate
/// when the bin drops below threshold). Writes cumulative stress to BinPhysics.bias
/// using the ORIGINAL pre-tear magnitude.
/// Curves: [0]=AMOUNT, [1]=THRESHOLD, [2]=SPEED, [3]=unused, [4]=MIX.
fn apply_yield(
    bins: &mut [Complex<f32>],
    tear_state: &mut [f32],
    rng_state: &mut u32,
    curves: &[&[f32]],
    physics_out: Option<&mut crate::dsp::bin_physics::BinPhysics>,
    num_bins: usize,
    yield_scale: f32,
    unit: f32,
) {
    let amount_c = curves[0];
    let thresh_c = curves[1];
    let speed_c  = curves[2];
    let mix_c    = curves[4];

    let mut physics_out = physics_out;
    for k in 0..num_bins {
        let mag    = bins[k].norm();
        let thresh = (thresh_c[k] * 0.5).clamp(0.0, 1.0) * YIELD_TEAR_UNITS * unit;
        let amt    = (amount_c[k] * YIELD_DEPTH).clamp(0.0, 2.0 * YIELD_DEPTH);
        let speed  = (speed_c[k]  * 0.5).clamp(0.0, 1.0);
        let heal_rate = YIELD_HEAL_MIN + speed * YIELD_HEAL_RANGE * yield_scale;

        if mag > thresh {
            tear_state[k] = 1.0;
        } else {
            tear_state[k] = (tear_state[k] - heal_rate).max(0.0);
        }

        if tear_state[k] > 0.0 && mag > 1e-9 {
            // Common case (no tear, no heal-in-progress): skip the mix/trig work.
            let mix = mix_c[k].clamp(0.0, 1.0);
            let yield_mag = thresh.min(mag);
            let phase_scramble = xorshift32_signed_unit(rng_state) * std::f32::consts::PI;
            let new_re = yield_mag * phase_scramble.cos();
            let new_im = yield_mag * phase_scramble.sin();
            let torn_strength = tear_state[k] * amt;
            let wet    = Complex::new(new_re, new_im);
            let elastic = bins[k];
            let result = elastic * (1.0 - torn_strength) + wet * torn_strength;
            bins[k] = bins[k] * (1.0 - mix) + result * mix;
        }

        // Physics: stress is the ORIGINAL magnitude overshoot, not post-clamp.
        if let Some(p) = physics_out.as_deref_mut() {
            if mag > thresh {
                // In reference amplitudes, the unit Circuit's Bias Fuzz reads bias in.
                p.bias[k] = (p.bias[k] + (mag - thresh) / unit).min(YIELD_BIAS_CAP);
            }
        }
    }
}

/// Upward harmonic wicking (three-pass).
///
/// Pass 1: cache magnitudes into `scratch_mag`, update the per-bin sustain LP
///         envelope, and zero `wick_carry`.
/// Pass 2: compute per-bin drain amount, subtract from `scratch_mag` at the
///         source bin, and accumulate at the target (source + reach_bins).
///         Reading all source magnitudes before writing any sink is the reason
///         three passes are required — a two-pass version would let a bin's
///         carry contaminate its own later reads.
/// Pass 3: compute final magnitudes (scratch + carry), scale the complex bin
///         to preserve phase, mix dry/wet.
///
/// Curves: [0]=AMOUNT, [1]=THRESHOLD, [2]=SPEED, [3]=REACH, [4]=MIX.
fn apply_capillary(
    bins: &mut [Complex<f32>],
    sustain_envelope: &mut [f32],
    wick_carry: &mut [f32],
    scratch_mag: &mut [f32],
    curves: &[&[f32]],
    num_bins: usize,
    capillary_scale: f32,
) {
    let amount_c = curves[0];
    let thresh_c = curves[1];
    let speed_c  = curves[2];
    let reach_c  = curves[3];
    let mix_c    = curves[4];

    // Pass 1: cache magnitudes, update sustain envelopes, zero carry.
    for k in 0..num_bins {
        scratch_mag[k] = bins[k].norm();
        let speed = (speed_c[k] * 0.5).clamp(0.0, 1.0);
        let alpha = SUSTAIN_LP_ALPHA * (1.0 + speed * 4.0);
        let inst = if scratch_mag[k] > (thresh_c[k] * 0.5).clamp(0.0, 1.0) { 1.0 } else { 0.0 };
        sustain_envelope[k] = sustain_envelope[k] * (1.0 - alpha) + inst * alpha;
        wick_carry[k] = 0.0;
    }

    // Pass 2: drain at source, accumulate at target.
    for k in 0..num_bins {
        let amt = (amount_c[k] * CAPILLARY_AMOUNT_SCALE * capillary_scale).clamp(0.0, CAPILLARY_AMOUNT_MAX * capillary_scale);
        let reach_bins = ((reach_c[k] * CAPILLARY_REACH_SCALE) as i32)
            .clamp(CAPILLARY_REACH_MIN, CAPILLARY_REACH_MAX);
        let drain = scratch_mag[k] * amt * sustain_envelope[k];
        let target = (k as i32 + reach_bins).clamp(0, num_bins as i32 - 1) as usize;
        scratch_mag[k] -= drain;
        wick_carry[target] += drain;
    }

    // Pass 3: apply final magnitudes (with carry) to bins.
    for k in 0..num_bins {
        let new_mag = (scratch_mag[k] + wick_carry[k]).max(0.0);
        let old_mag = bins[k].norm();
        let mix = mix_c[k].clamp(0.0, 1.0);
        let dry = bins[k];
        let wet = if old_mag > CAPILLARY_SILENT_FLOOR {
            bins[k] * (new_mag / old_mag)
        } else {
            // Silent target bin: no phase to preserve. Phase=0 is a deliberate v1
            // choice; if many silent bins receive deposits in the same hop and
            // mix is near 1.0, the result is a real-valued spectral comb whose
            // IFFT is a periodic impulse train. Copy source-bin phase here if
            // that becomes audible.
            Complex::new(new_mag, 0.0)
        };
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

// ── Task 11: Sandpaper ─────────────────────────────────────────────────────

fn apply_sandpaper(
    bins: &mut [Complex<f32>],
    scratch_mag: &mut [f32],
    curves: &[&[f32]],
    num_bins: usize,
    sandpaper_scale: f32,
) {
    use std::f32::consts::PI;

    let amount_c = curves[0];
    let thresh_c = curves[1];
    // curves[2]: SPEED — unused by Sandpaper (sparks are instantaneous per hop).
    let reach_c  = curves[3];
    let mix_c    = curves[4];

    // Pass 1: cache magnitudes (so we don't react to sparks we just wrote).
    for k in 0..num_bins {
        scratch_mag[k] = bins[k].norm();
    }

    // Pass 2: for each adjacent pair, emit a spark if phase differs enough.
    for k in 0..num_bins - 1 {
        let m_left  = scratch_mag[k];
        let m_right = scratch_mag[k + 1];
        if m_left < SANDPAPER_MAG_FLOOR || m_right < SANDPAPER_MAG_FLOOR { continue; }
        let phase_left  = bins[k].arg();
        let phase_right = bins[k + 1].arg();
        let mut diff = (phase_right - phase_left).abs();
        if diff > PI { diff = 2.0 * PI - diff; }

        let thresh = (thresh_c[k] * PI * 0.5).clamp(0.0, PI);
        if diff <= thresh { continue; }

        let amt = (amount_c[k] * SANDPAPER_AMOUNT_SCALE * sandpaper_scale).clamp(0.0, SANDPAPER_AMOUNT_MAX * sandpaper_scale);
        let mag_avg = 0.5 * (m_left + m_right);
        let spark = mag_avg * amt * (diff / PI);

        let reach_factor = reach_c[k].clamp(0.0, 2.0);
        let log_offset = ((1.0 + reach_factor) * (k as f32).max(1.0).log2() * SANDPAPER_LOG_OFFSET_BASE) as usize;
        let target = (k + log_offset.max(SANDPAPER_MIN_OFFSET)).min(num_bins - 1);

        let mix = mix_c[target].clamp(0.0, 1.0);
        let cur = bins[target];
        let cur_mag = cur.norm();
        let new_mag = (cur_mag + spark).min(SANDPAPER_SPARK_CAP);
        let wet = if cur_mag > SANDPAPER_SILENT_FLOOR {
            cur * (new_mag / cur_mag)
        } else {
            // Silent target: deposit the (capped) spark on the real axis.
            Complex::new(new_mag, 0.0)
        };
        bins[target] = cur * (1.0 - mix) + wet * mix;
    }
}

// ── Task 12: Brownian ──────────────────────────────────────────────────────

/// Temperature-driven random walk of every bin's gain and phase: two Ornstein-Uhlenbeck walks per
/// bin (`gain_walk` in nepers, `phase_walk` in radians), mean-reverting with `BROWNIAN_TAU_S`, so
/// the spectrum shimmers over a few hundred milliseconds and never drifts off. AMOUNT is the
/// temperature: it scales the walk's spread. Every bin has an ambient temperature
/// (`BROWNIAN_AMBIENT`), an upstream `BinPhysics::temperature` (Circuit, Kinetics) adds to it. The
/// walk is multiplicative, so a silent bin stays silent. MIX scales the walk.
///
/// The phase walk is an offset on this hop's phase (bounded to `(-pi, pi]`), not an accumulator of
/// the signal's phase: with PLPV on it goes onto the unwrapped trajectory, because the pipeline
/// rebuilds the bins from magnitude plus that trajectory.
fn apply_brownian(
    bins: &mut [Complex<f32>],
    gain_walk: &mut [f32],
    phase_walk: &mut [f32],
    unwrapped: Option<&[Cell<f32>]>,
    rng_state: &mut u32,
    curves: &[&[f32]],
    temperature: Option<&[f32]>,
    num_bins: usize,
    brownian_scale: f32,
    hop_dt: f32,
) {
    use std::f32::consts::PI;

    let amount_c = curves[0];
    let mix_c    = curves[4];

    let theta = 1.0 - (-hop_dt / BROWNIAN_TAU_S).exp();
    // Step size that gives the stationary spread of 1 (times the target) for a uniform draw.
    let step = (1.0 - (1.0 - theta) * (1.0 - theta)).sqrt() / UNIFORM_STD;

    for k in 0..num_bins {
        let t = BROWNIAN_AMBIENT + temperature.map_or(0.0, |ts| ts[k].clamp(0.0, BROWNIAN_TEMP_MAX));
        let target = amount_c[k].clamp(0.0, 2.0) * brownian_scale * BROWNIAN_STD * t;
        let mix = mix_c[k].clamp(0.0, 1.0);

        // The walks advance for every bin, so they keep a consistent memory when a bin is silent.
        let g = gain_walk[k] * (1.0 - theta) + xorshift32_signed_unit(rng_state) * target * step;
        let p = phase_walk[k] * (1.0 - theta) + xorshift32_signed_unit(rng_state) * target * step;
        gain_walk[k]  = g.clamp(BROWNIAN_GAIN_MIN, BROWNIAN_GAIN_MAX);
        phase_walk[k] = p.clamp(-PI, PI);

        // DC and Nyquist must stay real for the inverse FFT: gain only. Silent bins: nothing to move.
        let mag_sq = bins[k].norm_sqr();
        if mag_sq <= 1e-20 { continue; }
        let gain = 1.0 + mix * (gain_walk[k].exp() - 1.0);
        bins[k] *= gain;
        if k == 0 || k + 1 >= num_bins { continue; }
        let dphi = phase_walk[k] * mix;
        match unwrapped.and_then(|u| u.get(k)) {
            Some(c) => c.set(c.get() + dphi),
            None => {
                let (sn, cs) = dphi.sin_cos();
                let b = bins[k];
                bins[k] = Complex::new(b.re * cs - b.im * sn, b.re * sn + b.im * cs);
            }
        }
    }
}

/// The velocity, temperature (read) and displacement (write) fields of the BinPhysics a kernel sees.
/// Velocity and temperature come from the context when the host provides it there, otherwise from
/// the writer's own `physics` (where the pipeline puts the mixed upstream state).
fn physics_views<'a>(
    physics: Option<&'a mut crate::dsp::bin_physics::BinPhysics>,
    ctx_phys: Option<&'a crate::dsp::bin_physics::BinPhysics>,
    n: usize,
) -> (Option<&'a [f32]>, Option<&'a [f32]>, Option<&'a mut [f32]>) {
    match (physics, ctx_phys) {
        (Some(p), Some(c)) => (Some(&c.velocity[..n]), Some(&c.temperature[..n]), Some(&mut p.displacement[..n])),
        (Some(p), None) => (Some(&p.velocity[..n]), Some(&p.temperature[..n]), Some(&mut p.displacement[..n])),
        (None, Some(c)) => (Some(&c.velocity[..n]), Some(&c.temperature[..n]), None),
        (None, None) => (None, None, None),
    }
}

impl SpectralModule for LifeModule {
    fn process(
        &mut self,
        channel: usize,
        _stereo_link: StereoLink,
        _target: FxChannelTarget,
        bins: &mut [Complex<f32>],
        _sidechain: Option<&[f32]>,
        curves: &[&[f32]],
        suppression_out: &mut [f32],
        physics: Option<&mut crate::dsp::bin_physics::BinPhysics>,
        ctx: &ModuleContext<'_>,
    ) {
        debug_assert!(channel < 2);
        debug_assert_eq!(bins.len(), ctx.num_bins);

        let scratch_power = &mut self.scratch_power[channel];
        let scratch_mag   = &mut self.scratch_mag[channel];

        let sc = self.scalars;
        let n = ctx.num_bins;
        let unit = unit_mag(ctx.fft_size);
        // Life is a BinPhysics writer, so in the pipeline `physics` holds the mixed upstream state
        // (with this hop's velocity) and `ctx.bin_physics` is None; a host that passes it through
        // the context instead (tests) is honoured first.
        let ctx_phys = ctx.bin_physics;
        match self.mode {
            LifeMode::Viscosity => {
                let _ = physics;
                apply_viscosity(bins, scratch_power, scratch_mag, curves, sc.viscosity_scale);
            }
            LifeMode::SurfaceTension => {
                let _ = physics;
                apply_surface_tension(bins, scratch_mag, curves, sc.surface_tension_scale);
            }
            LifeMode::Crystallization => {
                let sustain = &mut self.sustain_envelope[channel];
                apply_crystallization(bins, sustain, curves, physics, ctx.num_bins);
            }
            LifeMode::Archimedes => {
                let _ = physics;
                apply_archimedes(bins, curves, ctx.num_bins, ctx.fft_size);
            }
            LifeMode::NonNewtonian => {
                let (velocity, _, displacement) = physics_views(physics, ctx_phys, n);
                apply_non_newtonian(bins, curves, velocity, displacement, n, sc.non_newtonian_scale, unit);
            }
            LifeMode::Stiction => {
                let (velocity, _, displacement) = physics_views(physics, ctx_phys, n);
                let is_moving = &mut self.is_moving[channel];
                apply_stiction(bins, is_moving, curves, velocity, displacement, n, sc.stiction_scale, unit);
            }
            LifeMode::Yield => {
                let tear = &mut self.tear_state[channel];
                let rng  = &mut self.rng_state[channel];
                apply_yield(bins, tear, rng, curves, physics, ctx.num_bins, sc.yield_scale, unit);
            }
            LifeMode::Capillary => {
                let _ = physics;
                let sustain = &mut self.sustain_envelope[channel];
                let wick    = &mut self.wick_carry[channel];
                apply_capillary(bins, sustain, wick, scratch_mag, curves, ctx.num_bins, sc.capillary_scale);
            }
            LifeMode::Sandpaper => {
                let _ = physics;
                apply_sandpaper(bins, scratch_mag, curves, ctx.num_bins, sc.sandpaper_scale);
            }
            LifeMode::Brownian => {
                let (_, temp, _) = physics_views(physics, ctx_phys, n);
                let hop_dt = ctx.fft_size as f32 / 4.0 / ctx.sample_rate;
                apply_brownian(
                    bins,
                    &mut self.gain_walk[channel],
                    &mut self.phase_walk[channel],
                    ctx.unwrapped_phase,
                    &mut self.rng_state[channel],
                    curves, temp, n, sc.brownian_scale, hop_dt,
                );
            }
        }

        for s in suppression_out.iter_mut() {
            *s = 0.0;
        }
    }

    fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.fft_size = fft_size;
        let num_bins = fft_size / 2 + 1;
        for ch in 0..2 {
            self.scratch_power[ch].clear();
            self.scratch_power[ch].resize(num_bins, 0.0);
            self.scratch_mag[ch].clear();
            self.scratch_mag[ch].resize(num_bins, 0.0);
            self.sustain_envelope[ch].clear();
            self.sustain_envelope[ch].resize(num_bins, 0.0);
            self.wick_carry[ch].clear();
            self.wick_carry[ch].resize(num_bins, 0.0);
            self.tear_state[ch].clear();
            self.tear_state[ch].resize(num_bins, 0.0);
            self.is_moving[ch].clear();
            self.is_moving[ch].resize(num_bins, 0.0);
            self.gain_walk[ch].clear();
            self.gain_walk[ch].resize(num_bins, 0.0);
            self.phase_walk[ch].clear();
            self.phase_walk[ch].resize(num_bins, 0.0);
        }
        // Deterministic reseed on reset.
        self.rng_state = [0xCAFE_F00D, 0xDEAD_BEEF];
    }

    fn module_type(&self) -> ModuleType {
        ModuleType::Life
    }

    fn num_curves(&self) -> usize {
        5
    }

    fn set_life_mode(&mut self, mode: LifeMode) {
        self.set_mode(mode);
    }

    fn set_life_scalars(&mut self, scalars: crate::dsp::modules::life::LifeScalars) {
        self.scalars = scalars;
    }

    #[cfg(any(test, feature = "probe"))]
    fn test_life_scalars(&self) -> Option<crate::dsp::modules::life::LifeScalars> {
        Some(self.scalars)
    }
}

// ── Calibration probe ──────────────────────────────────────────────────────

#[cfg(any(test, feature = "probe"))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LifeProbe {
    pub active_mode: LifeMode,
    pub recent_sustain_max: f32,
    pub recent_tear_count: usize,
}

#[cfg(any(test, feature = "probe"))]
impl LifeModule {
    pub fn probe(&self) -> LifeProbe {
        let sustain_max_ch0 = self.sustain_envelope[0]
            .iter()
            .copied()
            .fold(0.0_f32, f32::max);
        let sustain_max_ch1 = self.sustain_envelope[1]
            .iter()
            .copied()
            .fold(0.0_f32, f32::max);
        let recent_sustain_max = sustain_max_ch0.max(sustain_max_ch1);

        let tear_count_ch0 = self.tear_state[0].iter().filter(|&&t| t > 0.5).count();
        let tear_count_ch1 = self.tear_state[1].iter().filter(|&&t| t > 0.5).count();
        let recent_tear_count = tear_count_ch0 + tear_count_ch1;

        LifeProbe {
            active_mode: self.mode,
            recent_sustain_max,
            recent_tear_count,
        }
    }
}

// ── Per-mode curve visibility ──────────────────────────────────────────────

/// Returns the active curve layout for the given Life mode byte.
///
/// Curve indices (matching `ModuleSpec::curve_labels` for Life):
///   0 AMOUNT · 1 THRESHOLD · 2 SPEED · 3 REACH · 4 MIX
///
/// Mode map (matches `LifeMode` discriminants):
///   0 Viscosity       — AMOUNT, MIX (diffusion alpha + wet blend)
///   1 SurfaceTension  — AMOUNT, THRESHOLD, REACH, MIX
///   2 Crystallization — AMOUNT, THRESHOLD, SPEED, MIX
///   3 Archimedes      — AMOUNT, THRESHOLD, MIX
///   4 NonNewtonian    — AMOUNT, THRESHOLD, MIX
///   5 Stiction        — AMOUNT, THRESHOLD, SPEED, MIX
///   6 Yield           — AMOUNT, THRESHOLD, SPEED, MIX
///   7 Capillary       — AMOUNT, THRESHOLD, SPEED, REACH, MIX
///   8 Sandpaper       — AMOUNT, THRESHOLD, REACH, MIX
///   9 Brownian        — AMOUNT, MIX  (random walk; THRESHOLD/SPEED/REACH unused)
pub fn active_layout(mode_byte: u8) -> super::CurveLayout {
    match mode_byte {
        0 => super::CurveLayout {
            // Viscosity — FTCS diffusion: amount scales D, no reach/speed/thresh
            active: &[0, 4],
            label_overrides: &[(0, "Diffusion"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Viscosity: FTCS power diffusion with reflective boundaries — amplitude-dependent spectral smoothing modelling fluid resistance."),
        },
        1 => super::CurveLayout {
            // SurfaceTension — peak coalescence: amount, threshold gate, reach, mix
            active: &[0, 1, 3, 4],
            label_overrides: &[(0, "Pull Strength"), (1, "Threshold"), (3, "Reach"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Surface tension: bins above threshold steal magnitude from weaker neighbours within reach, conserving total spectral energy."),
        },
        2 => super::CurveLayout {
            // Crystallization — phase-lock: amount, threshold, speed (LP rate), mix
            active: &[0, 1, 2, 4],
            label_overrides: &[(0, "Growth Rate"), (1, "Threshold"), (2, "Melt Rate"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Crystallization: sustained tonal bins accumulate a crystallization envelope; AMOUNT scales growth rate, SPEED controls LP decay."),
        },
        3 => super::CurveLayout {
            // Archimedes — global ducking: amount, threshold, mix
            active: &[0, 1, 4],
            label_overrides: &[(0, "Duck Depth"), (1, "Capacity"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Archimedes: volume-conserving ducking — when the overall level exceeds capacity, all bins are scaled down by the same gain."),
        },
        4 => super::CurveLayout {
            // NonNewtonian — rate-limiting: amount, threshold, mix
            active: &[0, 1, 4],
            label_overrides: &[(0, "Limit Depth"), (1, "Rate Limit"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Non-Newtonian: oobleck solidifier — bins that change fast relative to their own size are turned down; slow changes pass freely."),
        },
        5 => super::CurveLayout {
            // Stiction — static/kinetic friction: amount, threshold, speed, mix
            active: &[0, 1, 2, 4],
            label_overrides: &[(0, "Friction"), (1, "Slip Point"), (2, "Decay"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Stiction: static/kinetic friction — bins changing slower than the slip point are held down; moving bins pass through until re-locked."),
        },
        6 => super::CurveLayout {
            // Yield — fabric tearing + phase scramble: amount, threshold, speed, mix
            active: &[0, 1, 2, 4],
            label_overrides: &[(0, "Tear Depth"), (1, "Tear Point"), (2, "Heal Rate"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Yield: fabric tearing — bins above the tear point are partly replaced by a clamped, phase-scrambled copy; the tear heals gradually over time."),
        },
        7 => super::CurveLayout {
            // Capillary — harmonic wicking: amount, threshold, speed, reach, mix
            active: &[0, 1, 2, 3, 4],
            label_overrides: &[(0, "Wick Strength"), (1, "Threshold"), (2, "Wick Rate"), (3, "Harmonic Count"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Capillary: upward harmonic wicking — energy drains from source bins and deposits at harmonics above via three-pass transport."),
        },
        8 => super::CurveLayout {
            // Sandpaper — granular phase friction: amount, threshold, reach, mix
            active: &[0, 1, 3, 4],
            label_overrides: &[(0, "Grit"), (1, "Threshold"), (3, "Spark Reach"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Sandpaper: granular phase sparks — energy deposits at log-spaced upper bins from each source bin, modelling surface roughness."),
        },
        _ => super::CurveLayout {
            // Brownian (9) and any future modes — amount, mix only
            active: &[0, 4],
            label_overrides: &[(0, "Temperature"), (4, "Mix")],
            help_for: |_| "",
            mode_overview: Some("Brownian: temperature-driven random walk — every bin's level and phase wander; upstream heat makes them wander more. Silence stays silent."),
        },
    }
}
