//! Circuit module — analog circuit-inspired spectral distortion / saturation effects.
//!
//! Three modes ship across Phase 2g tasks:
//! - **BbdBins**             — 4-stage bucket-brigade delay on per-bin magnitudes + LP + dither.
//! - **SpectralSchmitt**     — branch-free hysteresis latch per FFT bin (Schmitt trigger).
//! - **CrossoverDistortion** — C¹-smooth deadzone mimicking BJT crossover artefacts.
//!
//! Kernel implementations are added in Tasks 3–5 of Phase 2g. This skeleton
//! provides the enum, struct, and stub `process()` that passes audio through
//! unmodified and zeroes suppression_out.

use num_complex::Complex;
use serde::{Deserialize, Serialize};

use crate::dsp::modules::{
    FxChannelTarget, ModuleContext, ModuleType, SpectralModule,
};
use crate::params::StereoLink;

// ── Constants ──────────────────────────────────────────────────────────────

pub const BBD_STAGES: usize = 4;

/// Bin amplitude that the Circuit kernels treat as "1.0" on their level scales (Knee, Top Rail,
/// Threshold, Deadzone, Drive): a sine of 0.01 full scale (-40 dBFS). FFT bins are unnormalised, so
/// the raw magnitude of that sine grows with the FFT size; `unit_mag` converts, which keeps every
/// level calibration the same at FFT 512 and 16384 (before this the scales were raw bin units and
/// collapsed or blew up with the FFT size).
const REF_AMP: f32 = 0.01;

/// Raw bin magnitude of a sine at `REF_AMP` (a Hann-windowed sine of amplitude A peaks at A * N / 4).
#[inline]
fn unit_mag(fft_size: usize) -> f32 {
    REF_AMP * fft_size as f32 * 0.25
}

/// Range of the make-up gain the saturating modes apply (-12 dB .. +9.5 dB).
const MAKEUP_MIN: f32 = 0.25;
/// Upper make-up cap, also the reference for tests.
pub const MAKEUP_MAX: f32 = 3.0;

/// Time constants (s) of the level followers below: they FALL fast and RISE slowly, so they track
/// the calm frames of the material, not its loudest hops.
const FOLLOW_FALL_S: f32 = 0.03;
const FOLLOW_RISE_S: f32 = 0.3;

/// One-pole coefficient for time constant `tau_s` at a hop of `hop_dt` seconds (hop-rate aware, so
/// the FFT size does not change the timing).
#[inline]
fn hop_alpha(hop_dt: f32, tau_s: f32) -> f32 {
    1.0 - (-hop_dt / tau_s).exp()
}

/// A dB-domain follower with asymmetric times: runtime state of the make-up gain and of
/// Crossover's frame level. Not persisted; cleared on reset and mode change.
#[derive(Clone, Copy, Default)]
struct DbFollower {
    db: f32,
    warm: bool,
}

impl DbFollower {
    /// Moves toward `target_db`: fast when it is below the state, slowly when above. The first
    /// value after a reset is taken as is.
    #[inline]
    fn follow(&mut self, target_db: f32, hop_dt: f32) {
        if !target_db.is_finite() {
            return;
        }
        if !self.warm {
            self.db = target_db;
            self.warm = true;
        } else {
            let tau = if target_db < self.db { FOLLOW_FALL_S } else { FOLLOW_RISE_S };
            self.db += (target_db - self.db) * hop_alpha(hop_dt, tau);
        }
    }

    /// Linear amplitude of the state (1.0 while cold).
    #[inline]
    fn linear(&self) -> f32 {
        if self.warm { (self.db * (std::f32::consts::LN_10 / 20.0)).exp() } else { 1.0 }
    }
}

/// Running state of the make-up gain of the saturating modes: the gain follower plus what it needs
/// to tell a gap from a drop (see `smoothed_makeup`). Runtime only; cleared on reset and mode change.
#[derive(Clone, Copy, Default)]
struct Makeup {
    gain: DbFollower,
    /// Running input level (dB of frame energy): rises over 0.1 s, falls over 1 s.
    ref_db: f32,
    ref_warm: bool,
    /// How long the input has been a gap (silent, or far below the running level), seconds.
    gap_s: f32,
}

/// A frame this far under the running level (dB) counts as a gap.
const GAP_DB: f32 = 20.0;
/// How long a gap holds the gain (s). A gap shorter than this (a staccato rest, a drum hit's
/// decay between notes) keeps the gain, so the next note starts at its gain; a lasting drop (a
/// breakdown, a fade, a reverb tail) is released after it, and the gain falls to the quiet
/// frames' need. Never shorter than one hop.
const GAP_HOLD_S: f32 = 0.04;
/// Time constants (s) of the running level.
const REF_RISE_S: f32 = 0.1;
const REF_FALL_S: f32 = 1.0;
/// Digital silence (frame energy at or under this) relaxes the held gain toward unity with this
/// time constant (s), once the hold is over: an entry after a long silence starts at unity, not at
/// the previous passage's gain.
const SILENT_RELAX_S: f32 = 0.15;
const SILENT_ENERGY: f32 = 1e-10;

/// Gain that brings the wet frame's energy to the input's, so a saturating mode changes colour
/// rather than level. The frame's own ratio `sqrt(E_in / E_out)` is the instant target, followed in
/// dB by `st.gain`, which falls fast (30 ms) and rises slowly (300 ms):
/// - a kick that the saturator crushes (instant target at the cap for a few hops) barely moves the
///   gain, so the background is not lifted on the hits; between hits the gain sits at what the calm
///   frames need;
/// - when the material drops from loud to quiet, the gain falls to the quiet frames' need within
///   about 30 ms (after the gap hold below), instead of staying at the loud passage's gain.
/// One rule for gaps and silence: a frame that is silent or more than `GAP_DB` under the running
/// level is a gap. For `GAP_HOLD_S` a gap changes nothing (50 ms rests between notes keep their gain,
/// no swell on each onset). After that the gain follows the quiet frames' target, or, for digital
/// silence, relaxes toward unity so that an entry after silence is not boosted.
/// Cost: after a rise in level the gain reaches its new value over about 0.3 s, undershooting
/// meanwhile (never overshooting). Unity until the first non-silent frame; non-finite energy gives
/// unity.
#[inline]
fn smoothed_makeup(st: &mut Makeup, e_in: f32, e_out: f32, hop_dt: f32) -> f32 {
    if !(e_in.is_finite() && e_out.is_finite()) {
        return 1.0;
    }
    let silent = e_in <= SILENT_ENERGY;
    let level_db = if silent { f32::NEG_INFINITY } else { 10.0 * e_in.log10() };

    let gap = silent || (st.ref_warm && level_db < st.ref_db - GAP_DB);
    st.gap_s = if gap { st.gap_s + hop_dt } else { 0.0 };

    // Running level (after the gap test, which compares with the level before this frame).
    if silent {
        if st.ref_warm {
            // Forget it: a long silence resets the reference.
            st.ref_db += (-200.0 - st.ref_db) * hop_alpha(hop_dt, REF_FALL_S);
        }
    } else if !st.ref_warm {
        st.ref_db = level_db;
        st.ref_warm = true;
    } else {
        let tau = if level_db > st.ref_db { REF_RISE_S } else { REF_FALL_S };
        st.ref_db += (level_db - st.ref_db) * hop_alpha(hop_dt, tau);
    }

    // The hold is at least one hop: at FFT 8192 and up a hop is longer than GAP_HOLD_S.
    if !gap || st.gap_s > GAP_HOLD_S.max(hop_dt) {
        if silent {
            if st.gain.warm {
                st.gain.db += (0.0 - st.gain.db) * hop_alpha(hop_dt, SILENT_RELAX_S);
            }
        } else if e_out > 1e-20 {
            let g = (e_in / e_out).sqrt().clamp(MAKEUP_MIN, MAKEUP_MAX);
            st.gain.follow(20.0 * g.log10(), hop_dt);
        }
    }
    st.gain.linear()
}

// ── BBD helpers ────────────────────────────────────────────────────────────

/// Xorshift32 PRNG step — returns a value in `[-1, 1)`.
fn xorshift32_step(state: &mut u32) -> f32 {
    let mut s = *state;
    s ^= s << 13;
    s ^= s >> 17;
    s ^= s << 5;
    *state = s;
    (s as i32 as f32) / (i32::MAX as f32)
}

/// 4-stage bucket-brigade delay on per-bin magnitudes.
/// Curves: `[AMOUNT, THRESH, SPREAD(unused), RELEASE, MIX]`.
fn apply_bbd(
    bins: &mut [Complex<f32>],
    bbd_mag: &mut [Vec<f32>; BBD_STAGES],
    rng_state: &mut u32,
    curves: &[&[f32]],
) {
    let amount_c = curves[0];
    let thresh_c = curves[1];
    // curves[2] = SPREAD — reserved for Phase 5c.8, unused by v1 BBD kernel.
    let release_c = curves[3];
    let mix_c = curves[4];

    let num_bins = bins.len();

    for k in 0..num_bins {
        let amount = amount_c[k].clamp(0.0, 1.0);
        // Dither is multiplicative (a fraction of the stage's own magnitude), so an empty
        // stage stays empty: the chip noise rides on the signal and never invents sound from
        // silence. 2 % per step at DITHER = 100 %.
        let dither_amt = thresh_c[k].clamp(0.0, 2.0) * 0.02;
        let lp_alpha = (release_c[k].clamp(0.01, 2.0) * 0.4).clamp(0.05, 0.9);
        let mix = mix_c[k].clamp(0.0, 1.0);

        let dry = bins[k];
        let in_mag = dry.norm();

        // Push input into stage 0 (with LP smoothing toward target).
        let target_0 = bbd_mag[0][k] + (in_mag - bbd_mag[0][k]) * lp_alpha;
        let dither_0 = 1.0 + xorshift32_step(rng_state) * dither_amt;
        bbd_mag[0][k] = (target_0 * dither_0).max(0.0);

        // Cascade: each stage LP-smooths toward the previous stage's value.
        // Read s0 from the just-written stage 0 (intentional — see plan §note),
        // then read old stages 1/2/3 before overwriting them.
        let s0_prev = bbd_mag[0][k]; // intentionally the NEW stage-0 value
        let s1_prev = bbd_mag[1][k];
        let s2_prev = bbd_mag[2][k];
        let s3_prev = bbd_mag[3][k];

        bbd_mag[3][k] = (s3_prev + (s2_prev - s3_prev) * lp_alpha)
            * (1.0 + xorshift32_step(rng_state) * dither_amt);
        bbd_mag[2][k] = (s2_prev + (s1_prev - s2_prev) * lp_alpha)
            * (1.0 + xorshift32_step(rng_state) * dither_amt);
        bbd_mag[1][k] = (s1_prev + (s0_prev - s1_prev) * lp_alpha)
            * (1.0 + xorshift32_step(rng_state) * dither_amt);

        // Output: stage 3 (most-delayed) magnitude, scaled by amount.
        // Phase is preserved when there is a live carrier (in_mag > 1e-9); for silent
        // input bins we emit the delayed magnitude as real-positive (arbitrary unit phase).
        let out_mag = bbd_mag[3][k].max(0.0) * amount;
        let wet = if in_mag > 1e-9 {
            dry * (out_mag / in_mag)
        } else {
            Complex::new(out_mag, 0.0)
        };
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

// ── Schmitt helpers ────────────────────────────────────────────────────────

/// Per-bin hysteresis latch (Schmitt trigger).
/// Curves: `[AMOUNT, THRESH, SPREAD(unused), RELEASE, MIX]`.
fn apply_schmitt(
    bins: &mut [Complex<f32>],
    latched: &mut [u8],
    curves: &[&[f32]],
) {
    let amount_c = curves[0];
    let thresh_c = curves[1];
    // curves[2] = SPREAD — reserved for Phase 5c.8, unused by v1 Schmitt kernel.
    let release_c = curves[3];
    let mix_c = curves[4];

    let num_bins = bins.len();

    for k in 0..num_bins {
        let attenuation = amount_c[k].clamp(0.0, 1.0);
        let high = thresh_c[k].clamp(0.01, 4.0);
        let gap = (release_c[k].clamp(0.0, 2.0) * 0.5).clamp(0.05, 0.95);
        let low = high * (1.0 - gap);
        let mix = mix_c[k].clamp(0.0, 1.0);

        let mag = bins[k].norm();
        let was_latched = latched[k] != 0;
        let now_latched = if was_latched { mag > low } else { mag > high };
        latched[k] = if now_latched { 1 } else { 0 };

        let attenuate = if now_latched { 1.0 } else { 1.0 - attenuation };
        let dry = bins[k];
        let wet = dry * attenuate;
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

// ── Crossover helpers ──────────────────────────────────────────────────────

/// C¹-smooth deadzone mimicking BJT class-B crossover artefacts.
/// Bins with magnitude ≤ dz_width are silenced; above the deadzone,
/// output follows `(mag - dz)² / mag`, which is continuous and has a
/// continuous first derivative at the boundary (no audible click).
/// Phase is preserved by scaling the original complex bin.
///
/// The deadzone width is `AMOUNT × DZ_FRAC` of the running frame level (the whole-frame level in
/// dB, followed fast on the way down and slowly on the way up, so a drop in level shrinks the
/// deadzone within about 30 ms and a hit does not widen it): at 100 % every bin more than about 24 dB under the frame level
/// drops out and the ones above lose some of their level. Relative to the level, so the effect
/// has the same character at -30 dB and at 0 dBFS (an absolute deadzone deleted a quiet signal
/// outright). A make-up gain restores the frame's energy so the effect is colour (the quiet
/// detail is gone, the loud partials stand forward), not a level drop.
/// Curves: `[AMOUNT, THRESH(unused), SPREAD(unused), RELEASE(unused), MIX]`.
fn apply_crossover(
    bins: &mut [Complex<f32>],
    workspace: &mut [f32],
    makeup: &mut Makeup,
    level_env: &mut DbFollower,
    curves: &[&[f32]],
    hop_dt: f32,
) {
    /// Deadzone half-width at AMOUNT = 100 %, as a share of the running frame level.
    const DZ_FRAC: f32 = 0.06;

    let amount_c = curves[0];
    // curves[1] = THRESH, curves[3] = RELEASE — unused by v1 Crossover kernel.
    // curves[2] = SPREAD — reserved for Phase 5c.8 (PCB Crosstalk).
    let mix_c = curves[4];

    let num_bins = bins.len();

    // Frame level (sine-peak equivalent: a Hann-windowed sine spreads over 1.5 × its peak bin's
    // energy), followed slowly.
    let mut e_in = 0.0_f32;
    for k in 0..num_bins {
        e_in += bins[k].norm_sqr();
    }
    let level = (e_in / 1.5).sqrt();
    if !level.is_finite() {
        return;
    }
    if level > 1e-12 {
        level_env.follow(20.0 * level.log10(), hop_dt);
    }
    let dz_ref = level_env.linear() * DZ_FRAC;

    // Pass 1: the deadzone curve per bin (cached) and the wet energy.
    let mut e_out = 0.0_f32;
    for k in 0..num_bins {
        let dz_width = amount_c[k].clamp(0.0, 2.0) * dz_ref;
        let mag = bins[k].norm();
        let new_mag = if mag <= dz_width {
            0.0
        } else {
            let excess = mag - dz_width;
            (excess * excess) / mag
        };
        workspace[k] = new_mag;
        e_out += new_mag * new_mag;
    }
    let gain = smoothed_makeup(makeup, e_in, e_out, hop_dt);

    // Pass 2: write the level-matched wet signal.
    for k in 0..num_bins {
        let mix = mix_c[k].clamp(0.0, 1.0);
        let dry = bins[k];
        let mag = dry.norm();
        let scale = if mag > 1e-9 { workspace[k] / mag } else { 0.0 };
        let wet = dry * (scale * gain);
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

// ── Vactrol helpers ────────────────────────────────────────────────────────

/// Cascaded 2-pole vactrol-style photocell per-bin.
///
/// Drive charges the fast cap; the fast cap drives the slow cap. Cell gain
/// `g = FLOOR + (1 - FLOOR) × tanh(slow)` soft-saturates into `[FLOOR, 1)` (the dark-cell floor is
/// 0.2, -14 dB) — applied as a multiplicative gain on the bin (passive opto-coupler model: g
/// attenuates, never amplifies).
///
/// The drive is the bin's own level in reference amplitudes (`unit_mag`), times `VACTROL_DRIVE`
/// and AMOUNT: strong bins charge the caps and pass, weak ones stay dark, so the module opens up
/// the loud partials and closes down the rest, with the opto lag.
///
/// `flux` — optional per-bin flux from BinPhysics (raw bin units, written by an upstream
/// Transformer slot). When `Some` it adds to the bin's own level; it does not replace it (a
/// Circuit slot always sees a flux slice, zero when nothing upstream writes one, and replacing the
/// drive with that zero closed the cell and silenced the slot).
///
/// Curves: `[AMOUNT, THRESH(unused), SPREAD(unused), RELEASE, MIX]`.
fn apply_vactrol(
    bins: &mut [Complex<f32>],
    fast: &mut [f32],
    slow: &mut [f32],
    curves: &[&[f32]],
    hop_dt: f32,
    flux: Option<&[f32]>,
    tau_fast_s: f32,
    tau_slow_s: f32,
    unit: f32,
) {
    use crate::dsp::circuit_kernels::lp_step;

    /// Cell drive per reference amplitude at AMOUNT = 100 %.
    const VACTROL_DRIVE: f32 = 2.0;
    /// Gain of a dark cell (a photocell never closes completely): 0.2, -14 dB.
    const VACTROL_FLOOR: f32 = 0.2;

    let amount_c  = curves[0];
    // curves[1] = THRESH — unused by Vactrol v1.
    // curves[2] = SPREAD — unused by Vactrol v1.
    let release_c = curves[3];
    let mix_c     = curves[4];

    let num_bins = bins.len();

    for k in 0..num_bins {
        let amount  = amount_c[k].clamp(0.0, 2.0);
        let rel_scl = release_c[k].clamp(0.01, 4.0);   // user scale on both τ
        let mix     = mix_c[k].clamp(0.0, 1.0);

        let tau_fast = tau_fast_s * rel_scl;
        let tau_slow = tau_slow_s * rel_scl;

        // α = hop_dt / τ, clamped to [0, 1].
        let alpha_fast = (hop_dt / tau_fast).min(1.0);
        let alpha_slow = (hop_dt / tau_slow).min(1.0);

        let dry = bins[k];

        // Drive: the bin's level (plus upstream flux, if any) in reference amplitudes.
        let flux_k = flux.map_or(0.0, |f| f[k].abs());
        let drive = (dry.norm() + flux_k) / unit * VACTROL_DRIVE * amount;

        // Charge fast cap toward drive, then charge slow cap toward fast.
        lp_step(&mut fast[k], drive, alpha_fast);
        lp_step(&mut slow[k], fast[k], alpha_slow);

        // Soft-saturating cell gain via tanh: `g ∈ [FLOOR, 1)` for non-negative slow cap.
        // tanh(1.0) ≈ 0.762, so slow = 1 gives 0.2 + 0.8 × 0.76 ≈ 0.81× passthrough — the
        // photocell is a passive divider, never gains above 1.
        let g = VACTROL_FLOOR
            + (1.0 - VACTROL_FLOOR) * crate::dsp::circuit_kernels::tanh_levien_poly(slow[k]).max(0.0);
        let wet = dry * g;

        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

// ── Transformer helpers ────────────────────────────────────────────────────

/// Transformer saturation per bin: magnitude one-pole smoother → tanh soft-clip
/// → 3-tap SPREAD leak. Reads and writes `BinPhysics::flux` so downstream Vactrol
/// slots can see how hot this transformer is running.
///
/// **Why `flux: Option<&mut [f32]>` instead of separate in/out slices?**
/// Both read and write come from the same `physics.flux` field. Splitting into
/// `flux_in: Option<&[f32]>` + `flux_out: Option<&mut [f32]>` would require two
/// mutable borrows of the same vec — a borrow-checker violation. We use a single
/// mutable borrow and read via `as_deref()` in pass 1, then write via
/// `as_deref_mut()` in pass 3.
///
/// **Drive scaling:** `drive = amount_c[k].clamp(0,2)` (range 0..2). With AMOUNT=2
/// and an input at 3× knee, `x = 2 × 3 = 6`, clamped to 3 by `tanh_levien_poly`,
/// output ≈ 1×knee — strong saturation. At AMOUNT=2 and sub-knee input 0.5 against
/// knee=1, `x = 2 × 0.5 = 1.0`, tanh(1)≈0.76, output ≈ 0.76×knee: gentle.
/// The plan's `× 4.0` was too aggressive; this unit-range scaling keeps both test
/// assertions green without tuning.
fn apply_transformer(
    bins: &mut [Complex<f32>],
    xfmr_lp: &mut [f32],
    workspace: &mut [f32],
    mut flux: Option<&mut [f32]>,
    makeup: &mut Makeup,
    curves: &[&[f32]],
    hop_dt: f32,
    unit: f32,
) {
    use crate::dsp::circuit_kernels::{lp_step, tanh_levien_poly};

    let amount_c  = curves[0];
    let thresh_c  = curves[1];
    let spread_c  = curves[2];
    let release_c = curves[3];
    let mix_c     = curves[4];

    let num_bins = bins.len();

    // Level scale: `xfmr_lp` and the knee are in reference amplitudes (`unit_mag`); `workspace`,
    // the bins and BinPhysics::flux stay in raw bin units.
    // --- Pass 1: per-bin magnitude smoothing + saturation. ---
    // Read-only flux view: `flux_in[k]` biases the smoother target so bins that
    // were recently hot (e.g. driven by an upstream writer slot) saturate faster.
    {
        let flux_in: Option<&[f32]> = flux.as_deref();
        for k in 0..num_bins {
            // Drive 0..1: at drive=1 and sub-knee input (0.5 vs knee=1): x=0.5, tanh≈0.46 —
            // gentle compression. At drive=1 and above-knee input (3.0 vs knee=1): x=3.0,
            // tanh→1.0×knee — strong saturation.
            let drive = amount_c[k].clamp(0.0, 1.0);
            let knee  = thresh_c[k].clamp(0.05, 4.0);
            let release = release_c[k].clamp(0.0, 2.0).max(0.01);
            // Magnitude smoother time constant: with `release` clamped to [0.01, 2.0]
            // and `tau = 0.020 * (0.1 + release)`, tau spans ~2.2 ms .. 42 ms.
            let tau   = 0.020 * (0.1 + release);
            let alpha = (hop_dt / tau).min(1.0);

            let in_mag    = bins[k].norm();
            let flux_bias = flux_in.map_or(0.0, |f| f[k] * 0.25);
            let target    = (in_mag + flux_bias) / unit;
            lp_step(&mut xfmr_lp[k], target, alpha);

            // tanh(drive × xfmr_lp / knee) × knee: soft-clip in magnitude space.
            let x       = drive * xfmr_lp[k] / knee;
            let sat_mag = tanh_levien_poly(x) * knee * unit;
            workspace[k] = sat_mag.max(0.0);
        }
    }

    // --- Pass 2: 3-tap SPREAD on the saturated magnitude (average strength). ---
    // Averaged over all bins per hop: per-bin spread would need a second workspace
    // buffer to avoid read-after-write alias; the averaged value is close enough
    // for smooth SPREAD curves (which is how users draw them at hop rate).
    let strength_avg = {
        let sum: f32 = (0..num_bins).map(|k| spread_c[k].clamp(0.0, 1.0)).sum();
        sum / num_bins.max(1) as f32
    };
    let s = strength_avg;

    // Spread the saturated magnitudes in place (the rolling `prev_w` / `curr_w` copies keep the
    // neighbours' pre-spread values; entry `k` is written after `k + 1` has been read) and sum the
    // frame's energy before and after, for the make-up gain.
    let (mut e_in, mut e_out) = (0.0_f32, 0.0_f32);
    {
        let mut prev_w = workspace[0];
        let mut curr_w = workspace[0];
        for k in 0..num_bins {
            let next_w = if k + 1 < num_bins { workspace[k + 1] } else { 0.0 };
            let new_mag = (1.0 - s) * curr_w + 0.5 * s * (prev_w + next_w);
            workspace[k] = new_mag;
            let in_mag = bins[k].norm();
            e_in += in_mag * in_mag;
            e_out += new_mag * new_mag;
            prev_w = curr_w;
            curr_w = next_w;
        }
    }
    // Make-up gain: the saturator colours the spectrum (loud partials flattened, quiet detail
    // lifted) without dropping the level. The gain follows the calm frames' energy ratio (fast down,
    // slow up), so a kick that saturates hard does not lift the background.
    let gain = smoothed_makeup(makeup, e_in, e_out, hop_dt);

    // Write the final wet signal back to bins.
    // For silent input bins, spread energy is emitted as real-positive (phase 0)
    // so that energy leaked from an active neighbour becomes audible.
    for k in 0..num_bins {
        let new_mag = workspace[k] * gain;

        let dry    = bins[k];
        let in_mag = dry.norm();
        let wet    = if in_mag > 1e-9 {
            // Phase preserved: scale the existing complex bin.
            dry * (new_mag / in_mag)
        } else {
            // Silent input: emit spread energy as a real-positive bin.
            Complex::new(new_mag, 0.0)
        };
        let mix    = mix_c[k].clamp(0.0, 1.0);
        bins[k]    = dry * (1.0 - mix) + wet * mix;
    }

    // --- Pass 3: write flux back. ---
    // Excess of the smoothed input over the saturated wet level (before make-up gain and mix:
    // the flux is how far the saturator pulled the signal down, which the make-up would
    // otherwise cancel) is stored as positive flux for downstream reader slots (e.g. Vactrol).
    // Per-hop blend: `f' = 0.95 f + 0.1 e`. With constant excess the steady state is
    // `e * 0.1 / 0.05 = 2 e`, so flux tracks ~2× excess and decays by 5%/hop when
    // excess collapses to zero. Hard-clamped to ±100 against pathological inputs.
    if let Some(flux_mut) = flux.as_deref_mut() {
        for k in 0..num_bins {
            let excess = (xfmr_lp[k] * unit - workspace[k]).max(0.0);
            flux_mut[k] = (flux_mut[k] * 0.95 + excess * 0.1).clamp(-100.0, 100.0);
        }
    }
}

// ── Component Drift helpers ────────────────────────────────────────────────

/// Slow per-bin LFSR drift: pseudo-random gain offset modulates each bin over
/// many seconds. Reads `temperature` (pass 1) to scale drift amplitude on hot
/// bins; writes `temperature` (pass 2) so drift activity heats bins for
/// downstream readers (positive feedback, clamped).
///
/// **Single `Option<&mut [f32]>` for both read and write:** both passes target
/// the same `physics.temperature` vec. Splitting into `temperature_in` +
/// `temperature_out` would require two mutable borrows of the same slice —
/// a borrow-checker violation. We use `as_deref()` inside pass 1 and
/// `as_deref_mut()` inside pass 2, matching the `apply_transformer` pattern.
///
/// **`clamp(0.0, 4.0)` not `.min(4.0)` for NaN guard:** `f32::min(x, NaN)`
/// propagates NaN into `drift_env[k]` via the LP smoother where it sticks
/// indefinitely. `clamp` routes NaN to the lower bound (zero), isolating
/// upstream NaN poison (see Phase 5c.6 fix in commit `b281d0a`).
///
/// **Shift-by-7 for strict `[-1, 1)` bound:** dividing a 31-bit or 32-bit
/// integer by `i32::MAX` or `u32::MAX` can round the upper bound up to exactly
/// 1.0 in f32 (f32 has only 24 mantissa bits). Arithmetic-shifting the
/// xorshift32 output right by 7 keeps a sign bit and 24 magnitude bits; both
/// numerator `[-2^24, 2^24)` and divisor `2^24` are exact in f32, so the
/// half-open upper bound holds strictly (see `SimdRng::next_f32_centered`).
fn apply_component_drift(
    bins: &mut [Complex<f32>],
    drift_env: &mut [f32],
    drift_rng: &mut crate::dsp::circuit_kernels::SimdRng,
    mut temperature: Option<&mut [f32]>,
    curves: &[&[f32]],
    hop_dt: f32,
) {
    use crate::dsp::circuit_kernels::lp_step;

    // Knuth's golden-ratio multiplier (2^32 / φ): used to decorrelate adjacent
    // bin indices so neighbouring bins get statistically independent drift targets
    // from the single per-hop LFSR step.
    const KNUTH_GOLDEN: u32 = 2_654_435_761;
    /// Spread of the per-bin gain wander at DRIFT DEPTH = 100 %: standard deviation of the
    /// stationary gain offset (0.25 = about ±2 dB). Drawn at 6 % before, which the slow
    /// smoothing averaged away to about 0.1 % (-66 dB, inaudible).
    const DRIFT_SIGMA: f32 = 0.25;
    /// A uniform draw in [-1, 1) has standard deviation 1/√3.
    const SQRT_3: f32 = 1.732_050_8;

    let amount_c  = curves[0];
    let thresh_c  = curves[1];
    // curves[2] = SPREAD — unused by Component Drift.
    let release_c = curves[3];
    let mix_c     = curves[4];

    let num_bins = bins.len();

    // Step LFSR once per hop. Per-bin variation via XOR with bin index * KNUTH_GOLDEN
    // so bins with close-by indices get uncorrelated drift targets.
    let lfsr_step = drift_rng.next_u32();

    // --- Pass 1: advance each bin's drift and apply it as a gain. ---
    // The drift is an Ornstein-Uhlenbeck walk: it relaxes toward zero with time constant
    // `drift_tau` and is pushed by a fresh random kick every hop, scaled so the stationary
    // spread is `amount × DRIFT_SIGMA` whatever the hop rate or the drift time. (The earlier
    // form low-passed one new random target per hop, which averaged to nearly nothing.)
    // It multiplies the bins, so it can never make sound from silence.
    // Read-only temperature view: hot bins drift further (amplitude scale).
    {
        let temp_in: Option<&[f32]> = temperature.as_deref();
        for k in 0..num_bins {
            let amount  = amount_c[k].clamp(0.0, 2.0) * DRIFT_SIGMA;
            let temp_gate = thresh_c[k].clamp(0.0, 4.0);
            let release = release_c[k].clamp(0.0, 2.0).max(0.01);
            let drift_tau = 0.2 + 1.6 * release; // 0.2..3.4 s — slow modulation
            let alpha = (hop_dt / drift_tau).min(1.0);

            // Per-bin random kick: hash the hop's LFSR word with the bin index (lowbias32
            // finaliser) so adjacent bins get independent draws, then take the top 25 bits
            // as a strict [-1, 1) value.
            let mut h = lfsr_step ^ (k as u32).wrapping_mul(KNUTH_GOLDEN);
            h ^= h >> 16;
            h = h.wrapping_mul(0x7feb_352d);
            h ^= h >> 15;
            h = h.wrapping_mul(0x846c_a68b);
            h ^= h >> 16;
            let centered = ((h as i32) >> 7) as f32 / ((1u32 << 24) as f32);

            // Hot bins (above temp_gate) drift further — positive feedback from upstream.
            // clamp(0.0, 4.0) sanitizes any NaN from upstream temperature (see guard doc).
            let temp = temp_in.map(|t| t[k].abs().clamp(0.0, 4.0)).unwrap_or(0.0);
            let temp_scale = if temp > temp_gate { 1.0 + (temp - temp_gate) } else { 1.0 };

            let kick = centered * SQRT_3 * amount * temp_scale * (alpha * (2.0 - alpha)).sqrt();
            lp_step(&mut drift_env[k], 0.0, alpha);
            drift_env[k] = (drift_env[k] + kick).clamp(-1.0, 1.0);

            // Multiplicative gain: drift_env is a signed fractional offset around 1.0.
            let g = 1.0 + drift_env[k];
            let dry = bins[k];
            let wet = dry * g;
            let mix = mix_c[k].clamp(0.0, 1.0);
            bins[k] = dry * (1.0 - mix) + wet * mix;
        }
    }

    // --- Pass 2: write temperature — drift activity heats bins (positive feedback). ---
    // `0.99` decay keeps the temperature from growing without bound; `clamp(0, 10)`
    // caps runaway in case many active bins all contribute simultaneously.
    if let Some(temp_out) = temperature.as_deref_mut() {
        for k in 0..num_bins {
            let activity = drift_env[k].abs() * 0.02;
            temp_out[k] = (temp_out[k] * 0.99 + activity).clamp(0.0, 10.0);
        }
    }
}

// ── CircuitMode ────────────────────────────────────────────────────────────

/// Per-channel power-sag envelope — energy rises above threshold drive a scalar
/// sag depth; hot bins (high `BinPhysics::temperature`) absorb more gain reduction
/// than cool bins. Reader-only: does not write any BinPhysics field.
///
/// AMOUNT/THRESHOLD/RELEASE drive a global per-channel envelope; the bin-0 sample
/// is taken as the canonical value rather than averaging — matches the user's mental
/// model of a single sag knob.
fn apply_power_sag(
    bins: &mut [Complex<f32>],
    sag_env: &mut f32,
    gain_red: &mut [f32],
    temperature: Option<&[f32]>,
    curves: &[&[f32]],
    hop_dt: f32,
    fft_size: usize,
) {
    use crate::dsp::circuit_kernels::lp_step;

    /// Frame level (sine-amplitude equivalent) that THRESHOLD = 100 % stands for.
    const SAG_REF_AMP: f32 = 0.02;
    /// Gain reduction in nepers per neper of frame level over the threshold at SAG DEPTH = 100 %
    /// (0.22: a frame 10 dB over the threshold sags 2.2 dB, 20 dB over sags 4.4 dB; about 1.28:1).
    const SAG_SLOPE: f32 = 0.22;

    let amount_c  = curves[0];
    let thresh_c  = curves[1];
    // curves[2] = SPREAD: unused by Power Sag.
    let release_c = curves[3];
    let mix_c     = curves[4];

    let num_bins = bins.len();

    // --- 1. Frame level: the RMS-style sum of all bins, as the amplitude of the single sine that
    // would carry the same energy (a Hann-windowed sine spreads over 1.5 × its peak bin's energy),
    // in units of SAG_REF_AMP. Independent of FFT size and of how many bins the signal fills (the
    // earlier mean of magnitudes over every bin was dominated by the empty top of the spectrum and
    // never reached the threshold at default curves).
    let mut total_energy = 0.0_f32;
    for k in 0..num_bins {
        let m = bins[k].norm();
        total_energy += m * m;
    }
    let level_amp = (total_energy / 1.5).sqrt() * 4.0 / fft_size.max(1) as f32;
    let energy_norm = level_amp / SAG_REF_AMP;

    // --- 2. Update sag envelope: rises with energy above threshold, decays toward 0 below. ---
    // AMOUNT/THRESHOLD/RELEASE drive a global per-channel envelope, so the bin-0 sample
    // is taken as the canonical value rather than averaging — matches user's mental model
    // of a single sag knob.
    // Defensive `.get(0)` matches the file-wide pattern (see probe captures in `process()`):
    // pipeline always supplies full-length curves, but an empty slice from a future call
    // site shouldn't panic mid-audio-thread.
    let amount  = amount_c.get(0).copied().unwrap_or(0.0).clamp(0.0, 1.0);
    let thresh  = thresh_c.get(0).copied().unwrap_or(0.0).clamp(0.01, 4.0);
    let release = release_c.get(0).copied().unwrap_or(0.0).clamp(0.0, 2.0).max(0.01);
    let attack_tau  = 0.05;                        // 50 ms attack (sag onset)
    let release_tau = 0.5 * (0.1 + release);       // 50..1050 ms recovery
    let alpha_attack  = (hop_dt / attack_tau).min(1.0);
    let alpha_release = (hop_dt / release_tau).min(1.0);

    // Drive: how far the frame level is over the threshold, in nepers (the log of the level
    // ratio), so the sag grows with the level in dB instead of as 1/level (a linear excess made
    // the module an infinity-to-one leveller above the threshold).
    let drive = (energy_norm.max(1e-6) / thresh).ln().max(0.0) * amount;
    let alpha = if drive > *sag_env { alpha_attack } else { alpha_release };
    lp_step(sag_env, drive, alpha);
    *sag_env = sag_env.clamp(0.0, 4.0);

    // --- 3. Per-bin gain reduction weighted by temperature. ---
    // `clamp(0.0, 4.0)` (not `.min(4.0)`): clamp sanitizes NaN to the lower bound, so a
    // single NaN-poisoned `temperature[k]` from an upstream writer can't propagate into
    // the smoothed gain and stick there forever (`f32::min` returns NaN against NaN).
    for k in 0..num_bins {
        let temp = temperature.map(|t| t[k].abs().clamp(0.0, 4.0)).unwrap_or(0.0_f32);
        // Hot bins absorb more sag. Reduction factor = exp(-SAG_SLOPE * sag * (1 + temp)).
        let target = (-SAG_SLOPE * *sag_env * (1.0 + temp)).exp();
        // Smooth the per-bin reduction to avoid hop-rate clicks.
        lp_step(&mut gain_red[k], target, alpha_attack);

        let dry = bins[k];
        let wet = dry * gain_red[k];
        let mix = mix_c[k].clamp(0.0, 1.0);
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

// ── CircuitMode ────────────────────────────────────────────────────────────

// ── PCB Crosstalk helpers ──────────────────────────────────────────────────

/// 3-tap spread stencil: bins leak into neighbours. SPREAD curve drives strength,
/// AMOUNT blends raw vs. spread, MIX controls dry/wet. No state — workspaces are
/// overwritten each hop, so no `set_circuit_mode()` reset is needed.
fn apply_pcb_crosstalk(
    bins: &mut [Complex<f32>],
    workspace: &mut [f32],
    workspace2: &mut [f32],
    curves: &[&[f32]],
) {
    use crate::dsp::circuit_kernels::spread_3tap;

    let amount_c = curves[0];
    // curves[1] = THRESHOLD: unused by PCB Crosstalk.
    let spread_c = curves[2];
    // curves[3] = RELEASE: unused by PCB Crosstalk.
    let mix_c = curves[4];

    let num_bins = bins.len();

    // 1. Read pass: copy magnitudes into workspace.
    for k in 0..num_bins {
        workspace[k] = bins[k].norm();
    }

    // 2. Average SPREAD strength over all bins (curves are smooth at hop rate).
    let spread_avg = if num_bins > 0 {
        let mut sum = 0.0_f32;
        for k in 0..num_bins {
            sum += spread_c[k].clamp(0.0, 1.0);
        }
        sum / num_bins as f32
    } else {
        0.0
    };

    // 3. Apply 3-tap spread into workspace2 (distinct slice — no aliasing).
    spread_3tap(&workspace[..num_bins], &mut workspace2[..num_bins], spread_avg);

    // 4. Write back: blend raw vs. spread by amount, then mix dry/wet.
    // For silent input bins where spread has leaked energy in, emit that energy
    // as a real-positive bin (arbitrary unit phase) — mirrors apply_transformer.
    for k in 0..num_bins {
        let amount = amount_c[k].clamp(0.0, 1.0);
        let mix = mix_c[k].clamp(0.0, 1.0);
        let in_mag = workspace[k];
        // amount blends raw magnitude vs. spread magnitude.
        let out_mag = workspace2[k] * amount + in_mag * (1.0 - amount);
        let dry = bins[k];
        let wet = if in_mag > 1e-9 {
            // Phase preserved: scale the existing complex bin.
            dry * (out_mag / in_mag)
        } else {
            // Silent input: emit spread energy as a real-positive bin.
            Complex::new(out_mag, 0.0)
        };
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }
}

// ── Slew Distortion helpers ────────────────────────────────────────────────

/// Per-bin magnitude rate-limiter with excess-slew phase scramble.
///
/// Limits the delta-magnitude between consecutive hops to `rate_cap`. Any
/// magnitude change exceeding that cap is called "excess slew"; the excess is
/// converted into a random phase rotation proportional to `scramble_gain`.
///
/// Writes the per-bin rate cap into `slew_out` (when `Some`) so downstream
/// modules can read the active slew budget via `BinPhysics::slew`.
///
/// Curves: `[AMOUNT, THRESH, SPREAD(unused), RELEASE, MIX]`.
fn apply_slew_distortion(
    bins: &mut [Complex<f32>],
    prev_mag: &mut [f32],
    rng: &mut crate::dsp::circuit_kernels::SimdRng,
    slew_out: Option<&mut [f32]>,
    curves: &[&[f32]],
) {
    let amount_c  = curves[0];
    let thresh_c  = curves[1];
    // curves[2] = SPREAD: unused by Slew Distortion.
    let release_c = curves[3];
    let mix_c     = curves[4];

    let num_bins = bins.len();

    for k in 0..num_bins {
        let amount        = amount_c[k].clamp(0.0, 1.0);
        let rate_cap      = thresh_c[k].clamp(0.001, 4.0);               // max delta-mag per hop
        let scramble_gain = release_c[k].clamp(0.0, 2.0) * 0.5;          // 0..1
        let mix           = mix_c[k].clamp(0.0, 1.0);

        let dry = bins[k];
        let in_mag   = dry.norm();
        let in_phase = if in_mag > 1e-9 { dry.arg() } else { 0.0 };

        let prev = prev_mag[k];
        let delta   = in_mag - prev;
        // amount=0 → 0.5×rate_cap (gentle limiter); amount=1 → 1.0×rate_cap (full).
        let allowed = rate_cap * (0.5 + 0.5 * amount);

        let (capped_mag, excess) = if delta.abs() > allowed {
            let new_mag = prev + delta.signum() * allowed;
            (new_mag.max(0.0), delta.abs() - allowed)
        } else {
            (in_mag, 0.0)
        };
        prev_mag[k] = capped_mag;

        // Excess slew → random phase rotation proportional to the excess.
        let rand_centered = rng.next_f32_centered(); // strict [-1, 1)
        let phase_kick = rand_centered * excess * scramble_gain * std::f32::consts::PI;
        let new_phase  = in_phase + phase_kick;

        let wet = Complex::from_polar(capped_mag, new_phase);
        bins[k] = dry * (1.0 - mix) + wet * mix;
    }

    // Write the per-bin rate cap into the physics slew field so downstream
    // reader slots can see how tight the limiter was set.
    if let Some(sout) = slew_out {
        for k in 0..num_bins {
            sout[k] = thresh_c[k].clamp(0.001, 4.0);
        }
    }
}

// ── Bias Fuzz helpers ─────────────────────────────────────────────────────

/// Per-bin DC offset envelope (1-pole magnitude LP) shifts the "zero point",
/// clips top against `1.0 - bias` via tanh, with optional SPREAD bleed across
/// neighbouring bins. Reads and writes `BinPhysics::bias`.
///
/// Levels are in reference amplitudes (`unit_mag`): the top rail, the bias envelope and the
/// BinPhysics bias are in those units, independent of the FFT size. The clipper flattens the
/// loud bins toward the rail; a make-up gain (calm frames' energy ratio) brings the frame's energy back to the
/// input's, so the fuzz changes the colour of the spectrum rather than dropping its level.
///
/// **Single `Option<&mut [f32]>` for both read and write:** both passes target
/// the same `physics.bias` vec — splitting into `bias_in` + `bias_out` would
/// require two mutable borrows of the same slice. We use `as_deref()` inside
/// pass 1 and `as_deref_mut()` inside pass 2, matching `apply_transformer` and
/// `apply_component_drift`.
///
/// **`.clamp(0.0, 10.0)` before `.max()`:** `f32::max(x, NaN)` propagates NaN
/// (NaN >= any is false → returns NaN). `.clamp` routes NaN to the lower bound,
/// isolating upstream NaN poison (see Phase 5c.6 fix in commit `b281d0a`).
fn apply_bias_fuzz(
    bins: &mut [Complex<f32>],
    bias_lp: &mut [f32],
    workspace: &mut [f32],
    mut bias: Option<&mut [f32]>,
    makeup: &mut Makeup,
    curves: &[&[f32]],
    hop_dt: f32,
    unit: f32,
) {
    use crate::dsp::circuit_kernels::{lp_step, tanh_levien_poly};

    /// How far a unit of bias envelope pulls the top rail down.
    const BIAS_PULL: f32 = 0.15;
    /// Clip drive added per unit of AMOUNT (drive = 1 + AMOUNT × this, over the rail).
    const FUZZ_DRIVE: f32 = 1.0;

    let amount_c  = curves[0];
    let thresh_c  = curves[1];
    let spread_c  = curves[2];
    let release_c = curves[3];
    let mix_c     = curves[4];

    let num_bins = bins.len();

    // Clipped magnitude (reference amplitudes) of a bin of level `in_n` at bin `k`.
    let clip = |k: usize, in_n: f32, bias_lp: &[f32]| -> f32 {
        let amount   = amount_c[k].clamp(0.0, 1.0);
        let top_rail = thresh_c[k].clamp(0.05, 4.0);
        // Effective top rail shrinks with bias buildup.
        let effective_top = (top_rail - bias_lp[k] * BIAS_PULL).max(0.1);
        // Asymmetric clip: tanh against effective_top × scaled drive.
        let drive = (1.0 + amount * FUZZ_DRIVE) / effective_top;
        tanh_levien_poly(in_n * drive) * effective_top
    };

    // --- Pass 1: per-bin bias envelope update. ---
    // Read-only bias view: seed each bin's LP from upstream bias if available.
    let (mut e_in, mut e_out) = (0.0_f32, 0.0_f32);
    {
        let bias_in: Option<&[f32]> = bias.as_deref();
        for k in 0..num_bins {
            let release  = release_c[k].clamp(0.0, 2.0).max(0.01);
            // Bias envelope tau: 0.05..1.05 sec for release in [0.01, 2].
            let tau   = 0.05 + 0.5 * release;
            let alpha = (hop_dt / tau).min(1.0);

            let in_mag = bins[k].norm();
            let in_n   = in_mag / unit;
            // Seed LP from incoming bias (clamped first to sanitize NaN; then max).
            let prev = match bias_in {
                Some(b) => bias_lp[k].max(b[k].clamp(0.0, 10.0)),
                None    => bias_lp[k],
            };
            bias_lp[k] = prev;
            lp_step(&mut bias_lp[k], in_n, alpha);

            let out_mag = clip(k, in_n, bias_lp) * unit;
            workspace[k] = out_mag;
            e_in  += in_mag * in_mag;
            e_out += out_mag * out_mag;
        }
    }
    // Make-up gain, both ways: below the rail the clipper's small-signal gain is 1 + AMOUNT, which
    // the level match takes back out; above it the clipped peaks are lifted. The gain follows
    // the calm frames' energy ratio (fast down, slow up), so a hard-clipped kick does not lift the
    // background.
    let gain = smoothed_makeup(makeup, e_in, e_out, hop_dt);

    // --- Pass 1b: write the clipped, level-matched wet signal. ---
    for k in 0..num_bins {
        let dry    = bins[k];
        let in_mag = dry.norm();
        let new_mag = workspace[k] * gain;
        let scale = if in_mag > 1e-9 { new_mag / in_mag } else { 0.0 };
        let wet   = dry * scale;
        let mix   = mix_c[k].clamp(0.0, 1.0);
        bins[k]   = dry * (1.0 - mix) + wet * mix;
    }

    // --- Pass 2: optional SPREAD — bleed bias to neighbours (single-pass rolling). ---
    // This is one hop behind, matching the established pattern in apply_transformer
    // (PCB Crosstalk and TransformerSat both use a workspace read before-write).
    let spread_avg = (0..num_bins).map(|k| spread_c[k].clamp(0.0, 1.0)).sum::<f32>()
        / num_bins.max(1) as f32;
    if spread_avg > 0.001 && num_bins >= 3 {
        // Symmetric self-pad at both ends: bin 0 uses bias_lp[0] as left neighbour,
        // bin num_bins-1 uses bias_lp[num_bins-1] as right neighbour. Prevents the
        // top bin from bleeding energy into a fictitious zero past Nyquist (which
        // would slowly drain the highest-frequency bias envelope).
        let mut prev_b = bias_lp[0];
        let mut curr_b = bias_lp[0];
        for k in 0..num_bins {
            let next_b = if k + 1 < num_bins { bias_lp[k + 1] } else { curr_b };
            let bleed  = 0.5 * spread_avg * (prev_b + next_b);
            bias_lp[k] = (1.0 - spread_avg) * curr_b + bleed;
            prev_b = curr_b;
            curr_b = next_b;
        }
    }

    // --- Pass 3: write bias back — time-averaged proxy for downstream readers. ---
    if let Some(bias_out) = bias.as_deref_mut() {
        for k in 0..num_bins {
            bias_out[k] = (bias_out[k] * 0.95 + bias_lp[k] * 0.05).clamp(-10.0, 10.0);
        }
    }
}

// ── CircuitScalars ─────────────────────────────────────────────────────────

/// Vactrol-mode tuning scalars exposed for prototyping. Stored in ms so the host
/// automation lane shows musical units; the Vactrol kernel reads `* 1e-3` to
/// convert back to seconds.
///
/// See docs/superpowers/specs/2026-05-09-prototyping-exposable-scalars-design.md §3.
#[derive(Clone, Copy, Debug)]
pub struct CircuitScalars {
    pub vactrol_fast_ms: f32,
    pub vactrol_slow_ms: f32,
}

impl CircuitScalars {
    pub fn safe_default() -> Self {
        Self {
            vactrol_fast_ms: 8.0,
            vactrol_slow_ms: 250.0,
        }
    }
}

impl Default for CircuitScalars {
    fn default() -> Self { Self::safe_default() }
}

// ── CircuitMode ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CircuitMode {
    BbdBins,
    SpectralSchmitt,
    CrossoverDistortion,
    Vactrol,
    TransformerSaturation,
    PowerSag,
    ComponentDrift,
    PcbCrosstalk,
    SlewDistortion,
    BiasFuzz,
}

impl Default for CircuitMode {
    fn default() -> Self {
        CircuitMode::CrossoverDistortion
    }
}

// ── CircuitModule ──────────────────────────────────────────────────────────

pub struct CircuitModule {
    mode: CircuitMode,
    bbd_mag: [[Vec<f32>; BBD_STAGES]; 2],   // bbd_mag[ch][stage][bin]
    schmitt_latched: [Vec<u8>; 2],           // packed bool per bin
    rng_state: [u32; 2],                     // xorshift32 per channel for BBD dither
    // Vactrol state: per-channel, per-bin fast/slow 1-pole caps.
    vactrol_fast: [Vec<f32>; 2],
    vactrol_slow: [Vec<f32>; 2],
    // Transformer state: magnitude one-pole smoother + SPREAD scratch.
    xfmr_lp:        [Vec<f32>; 2],
    // Also the per-hop wet-magnitude scratch of Crossover and Bias Fuzz (only one mode runs).
    xfmr_workspace:  [Vec<f32>; 2],
    // Make-up gain state of the saturating modes (Crossover, Transformer, Bias Fuzz): running
    // dB follower per channel of the make-up gain, and of Crossover's frame level. Runtime only.
    makeup: [Makeup; 2],
    level_env: [DbFollower; 2],
    // Power Sag state: per-channel scalar sag depth + per-bin smoothed gain reduction.
    sag_envelope:     [f32; 2],
    sag_gain_reduction: [Vec<f32>; 2],
    // Component Drift state: per-bin smoothed drift offset + per-channel LFSR.
    // `drift_rng` is NOT reset on FFT-size change — preserves the pseudo-random
    // trajectory across host-driven size switches so the drift doesn't restart audibly.
    drift_env: [Vec<f32>; 2],
    drift_rng: [crate::dsp::circuit_kernels::SimdRng; 2],
    // PCB Crosstalk state: per-channel magnitude scratch (workspace) and spread output
    // (workspace2). Both are overwritten each hop — no set_circuit_mode() reset needed.
    pcb_workspace:  [Vec<f32>; 2],
    pcb_workspace2: [Vec<f32>; 2],
    // Slew Distortion state: per-bin previous magnitude + per-channel PRNG.
    // `slew_rng` uses SimdRng for strict [-1, 1) bounds (see circuit_kernels doc).
    slew_prev_mag: [Vec<f32>; 2],
    slew_rng: [crate::dsp::circuit_kernels::SimdRng; 2],
    // Bias Fuzz state: per-bin 1-pole magnitude LP tracking the DC offset envelope.
    bias_lp: [Vec<f32>; 2],
    sample_rate: f32,
    fft_size: usize,
    /// Vactrol-mode tuning scalars (ms, converted to seconds at use site).
    scalars: CircuitScalars,
    #[cfg(any(test, feature = "probe"))]
    last_probe: crate::dsp::modules::ProbeSnapshot,
}

impl CircuitModule {
    pub fn new() -> Self {
        Self {
            mode: CircuitMode::default(),
            bbd_mag: [
                [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
                [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
            ],
            schmitt_latched: [Vec::new(), Vec::new()],
            rng_state: [0xDEAD_BEEFu32, 0xCAFE_BABEu32],
            vactrol_fast: [Vec::new(), Vec::new()],
            vactrol_slow: [Vec::new(), Vec::new()],
            xfmr_lp:       [Vec::new(), Vec::new()],
            xfmr_workspace: [Vec::new(), Vec::new()],
            makeup: [Makeup::default(); 2],
            level_env: [DbFollower::default(); 2],
            sag_envelope:      [0.0, 0.0],
            sag_gain_reduction: [Vec::new(), Vec::new()],
            drift_env: [Vec::new(), Vec::new()],
            drift_rng: [
                crate::dsp::circuit_kernels::SimdRng::new(0xACED_DEAD),
                crate::dsp::circuit_kernels::SimdRng::new(0xFEED_FACE),
            ],
            pcb_workspace:  [Vec::new(), Vec::new()],
            pcb_workspace2: [Vec::new(), Vec::new()],
            slew_prev_mag: [Vec::new(), Vec::new()],
            slew_rng: [
                crate::dsp::circuit_kernels::SimdRng::new(0xBADF00D5),
                crate::dsp::circuit_kernels::SimdRng::new(0x0BADBEEF),
            ],
            bias_lp: [Vec::new(), Vec::new()],
            sample_rate: 48_000.0,
            fft_size: 2048,
            scalars: CircuitScalars::safe_default(),
            #[cfg(any(test, feature = "probe"))]
            last_probe: crate::dsp::modules::ProbeSnapshot::default(),
        }
    }

    pub fn set_mode(&mut self, mode: CircuitMode) {
        if mode != self.mode {
            self.mode = mode;
            // Reset transient kernel state on mode change so kernels do not leak between modes.
            for ch in 0..2 {
                for stage in 0..BBD_STAGES {
                    for v in self.bbd_mag[ch][stage].iter_mut() {
                        *v = 0.0;
                    }
                }
                for v in self.schmitt_latched[ch].iter_mut() {
                    *v = 0;
                }
                for v in self.vactrol_fast[ch].iter_mut() {
                    *v = 0.0;
                }
                for v in self.vactrol_slow[ch].iter_mut() {
                    *v = 0.0;
                }
                for v in self.xfmr_lp[ch].iter_mut() {
                    *v = 0.0;
                }
                for v in self.xfmr_workspace[ch].iter_mut() {
                    *v = 0.0;
                }
                self.makeup[ch] = Makeup::default();
                self.level_env[ch] = DbFollower::default();
                self.sag_envelope[ch] = 0.0;
                for v in self.sag_gain_reduction[ch].iter_mut() {
                    *v = 1.0;
                }
                for v in self.drift_env[ch].iter_mut() {
                    *v = 0.0;
                }
                // drift_rng is intentionally left intact: preserving the LFSR state
                // across mode changes avoids an audible restart of the drift trajectory.
                for v in self.slew_prev_mag[ch].iter_mut() {
                    *v = 0.0;
                }
                // slew_rng is intentionally left intact (same reasoning as drift_rng).
                for v in self.bias_lp[ch].iter_mut() {
                    *v = 0.0;
                }
            }
        }
    }

    pub fn current_mode(&self) -> CircuitMode {
        self.mode
    }
}

impl SpectralModule for CircuitModule {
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
        ctx: &ModuleContext,
    ) {
        debug_assert!(channel < 2);

        // Probe capture: all three kernels share the same mapping for curves[0] and curves[4].
        // curves[0] (AMOUNT): g=1.0 → 50%, g=2.0 → 100%  (g.clamp(0,2) * 50.0)
        // curves[4] (MIX):   g=1.0 → 50%, g=2.0 → 100%  (g.clamp(0,2) * 50.0)
        #[cfg(any(test, feature = "probe"))]
        let probe_amount_pct = curves[0].get(0).copied().unwrap_or(0.0).clamp(0.0, 2.0) * 50.0;
        #[cfg(any(test, feature = "probe"))]
        let probe_mix_pct = curves[4].get(0).copied().unwrap_or(0.0).clamp(0.0, 2.0) * 50.0;

        // Compute hop duration in seconds (variable FFT size).
        let hop_dt = (ctx.fft_size / 4) as f32 / ctx.sample_rate;

        match self.mode {
            CircuitMode::BbdBins => {
                let bbd = &mut self.bbd_mag[channel];
                let rng = &mut self.rng_state[channel];
                apply_bbd(bins, bbd, rng, curves);
            }
            CircuitMode::SpectralSchmitt => {
                let latched = &mut self.schmitt_latched[channel];
                apply_schmitt(bins, latched, curves);
            }
            CircuitMode::CrossoverDistortion => {
                let nb = ctx.num_bins;
                apply_crossover(
                    &mut bins[..nb],
                    &mut self.xfmr_workspace[channel][..nb],
                    &mut self.makeup[channel],
                    &mut self.level_env[channel],
                    curves,
                    hop_dt,
                );
            }
            CircuitMode::Vactrol => {
                // Read upstream flux via the writer-slot's mixed `physics`, not
                // `ctx.bin_physics`: Circuit declares `writes_bin_physics: true`,
                // so FxMatrix passes `physics = Some(&mut mix_phys)` and leaves
                // `ctx.bin_physics = None`. Vactrol does not write — `physics` is
                // read-only here.
                let flux: Option<&[f32]> = physics.as_ref().and_then(|bp| {
                    let f = &bp.flux[..];
                    if f.len() >= bins.len() { Some(&f[..bins.len()]) } else { None }
                });
                let fast = &mut self.vactrol_fast[channel];
                let slow = &mut self.vactrol_slow[channel];
                let tau_fast_s = self.scalars.vactrol_fast_ms * 1e-3;
                let tau_slow_s = self.scalars.vactrol_slow_ms * 1e-3;
                apply_vactrol(bins, fast, slow, curves, hop_dt, flux, tau_fast_s, tau_slow_s, unit_mag(ctx.fft_size));
            }
            CircuitMode::TransformerSaturation => {
                // As a writer slot, `physics = Some(&mut mix_phys)` from FxMatrix;
                // `ctx.bin_physics = None`. We read flux (pass 1 bias) and write
                // updated flux (pass 3) through the same `Option<&mut [f32]>` to
                // avoid a borrow-checker split on the same Vec.
                let nb = ctx.num_bins;
                let flux: Option<&mut [f32]> = if let Some(bp) = physics {
                    if bp.flux.len() >= nb { Some(&mut bp.flux[..nb]) } else { None }
                } else {
                    None
                };
                let lp  = &mut self.xfmr_lp[channel][..nb];
                let ws  = &mut self.xfmr_workspace[channel][..nb];
                apply_transformer(&mut bins[..nb], lp, ws, flux, &mut self.makeup[channel], curves, hop_dt, unit_mag(ctx.fft_size));
            }
            CircuitMode::PowerSag => {
                // Read upstream temperature via the writer-slot's mixed `physics`,
                // not `ctx.bin_physics`: Circuit declares `writes_bin_physics: true`,
                // so FxMatrix passes `physics = Some(&mut mix_phys)` and leaves
                // `ctx.bin_physics = None`. Power Sag is reader-only — it does not
                // write any BinPhysics field.
                let nb = ctx.num_bins;
                let temp: Option<&[f32]> = physics.as_ref().and_then(|bp| {
                    let t = &bp.temperature[..];
                    if t.len() >= nb { Some(&t[..nb]) } else { None }
                });
                apply_power_sag(
                    &mut bins[..nb],
                    &mut self.sag_envelope[channel],
                    &mut self.sag_gain_reduction[channel][..nb],
                    temp,
                    curves,
                    hop_dt,
                    ctx.fft_size,
                );
            }
            CircuitMode::ComponentDrift => {
                // As a writer slot, `physics = Some(&mut mix_phys)` from FxMatrix;
                // `ctx.bin_physics = None`. We read temperature (pass 1: hot-bin scale)
                // and write updated temperature (pass 2: drift activity heats bins)
                // through a single `Option<&mut [f32]>` to avoid a borrow-checker split
                // on the same Vec — mirrors the `apply_transformer` writer-slot pattern.
                let nb = ctx.num_bins;
                let temperature: Option<&mut [f32]> = if let Some(bp) = physics {
                    if bp.temperature.len() >= nb { Some(&mut bp.temperature[..nb]) } else { None }
                } else {
                    None
                };
                apply_component_drift(
                    &mut bins[..nb],
                    &mut self.drift_env[channel][..nb],
                    &mut self.drift_rng[channel],
                    temperature,
                    curves,
                    hop_dt,
                );
            }
            CircuitMode::PcbCrosstalk => {
                // PCB Crosstalk does not read or write BinPhysics.
                let _ = physics;
                let nb = ctx.num_bins;
                // Rebind both workspace vecs as locals before the call so the borrow
                // checker sees two distinct &mut borrows (one from pcb_workspace,
                // one from pcb_workspace2). These are separate Vec allocations so their
                // slices are guaranteed non-overlapping — no aliasing.
                let ws  = &mut self.pcb_workspace[channel][..nb];
                let ws2 = &mut self.pcb_workspace2[channel][..nb];
                apply_pcb_crosstalk(&mut bins[..nb], ws, ws2, curves);
            }
            CircuitMode::SlewDistortion => {
                // As a writer slot, `physics = Some(&mut mix_phys)` from FxMatrix;
                // `ctx.bin_physics = None`. We write the per-bin rate cap into
                // `physics.slew` so downstream reader slots can see the active budget.
                // Pattern mirrors ComponentDrift: `if let Some(bp) = physics` consumes
                // the Option, yielding a `&mut BinPhysics` without reborrowing issues.
                let nb = ctx.num_bins;
                let slew_out: Option<&mut [f32]> = if let Some(bp) = physics {
                    if bp.slew.len() >= nb { Some(&mut bp.slew[..nb]) } else { None }
                } else {
                    None
                };
                apply_slew_distortion(
                    &mut bins[..nb],
                    &mut self.slew_prev_mag[channel][..nb],
                    &mut self.slew_rng[channel],
                    slew_out,
                    curves,
                );
            }
            CircuitMode::BiasFuzz => {
                // As a writer slot, `physics = Some(&mut mix_phys)` from FxMatrix;
                // `ctx.bin_physics = None`. We read bias (pass 1 seed) and write updated
                // bias (pass 3) through a single `Option<&mut [f32]>` to avoid a
                // borrow-checker split on the same Vec — mirrors the ComponentDrift and
                // TransformerSaturation writer-slot pattern.
                let nb = ctx.num_bins;
                let bias: Option<&mut [f32]> = if let Some(bp) = physics {
                    if bp.bias.len() >= nb { Some(&mut bp.bias[..nb]) } else { None }
                } else {
                    None
                };
                apply_bias_fuzz(
                    &mut bins[..nb],
                    &mut self.bias_lp[channel][..nb],
                    &mut self.xfmr_workspace[channel][..nb],
                    bias,
                    &mut self.makeup[channel],
                    curves,
                    hop_dt,
                    unit_mag(ctx.fft_size),
                );
            }
        }

        for s in suppression_out.iter_mut() {
            *s = 0.0;
        }

        #[cfg(any(test, feature = "probe"))]
        {
            self.last_probe = crate::dsp::modules::ProbeSnapshot {
                amount_pct: Some(probe_amount_pct),
                mix_pct:    Some(probe_mix_pct),
                ..Default::default()
            };
        }
    }

    fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.fft_size = fft_size;
        let num_bins = fft_size / 2 + 1;
        for ch in 0..2 {
            for stage in 0..BBD_STAGES {
                self.bbd_mag[ch][stage].clear();
                self.bbd_mag[ch][stage].resize(num_bins, 0.0);
            }
            self.schmitt_latched[ch].clear();
            self.schmitt_latched[ch].resize(num_bins, 0);
            self.vactrol_fast[ch].clear();
            self.vactrol_fast[ch].resize(num_bins, 0.0);
            self.vactrol_slow[ch].clear();
            self.vactrol_slow[ch].resize(num_bins, 0.0);
            self.xfmr_lp[ch].clear();
            self.xfmr_lp[ch].resize(num_bins, 0.0);
            self.xfmr_workspace[ch].clear();
            self.xfmr_workspace[ch].resize(num_bins, 0.0);
            self.makeup[ch] = Makeup::default();
            self.level_env[ch] = DbFollower::default();
            self.sag_envelope[ch] = 0.0;
            self.sag_gain_reduction[ch].clear();
            self.sag_gain_reduction[ch].resize(num_bins, 1.0); // 1.0 = no reduction
            self.drift_env[ch].clear();
            self.drift_env[ch].resize(num_bins, 0.0);
            // drift_rng is NOT reset on FFT-size change (preserves LFSR trajectory).
            self.pcb_workspace[ch].clear();
            self.pcb_workspace[ch].resize(num_bins, 0.0);
            self.pcb_workspace2[ch].clear();
            self.pcb_workspace2[ch].resize(num_bins, 0.0);
            self.slew_prev_mag[ch].clear();
            self.slew_prev_mag[ch].resize(num_bins, 0.0);
            // slew_rng is NOT reset on FFT-size change (preserves PRNG trajectory).
            self.bias_lp[ch].clear();
            self.bias_lp[ch].resize(num_bins, 0.0);
        }
    }

    fn module_type(&self) -> ModuleType {
        ModuleType::Circuit
    }

    fn set_circuit_mode(&mut self, mode: CircuitMode) {
        self.set_mode(mode);
    }

    fn set_circuit_scalars(&mut self, scalars: crate::dsp::modules::circuit::CircuitScalars) {
        self.scalars = scalars;
    }

    #[cfg(any(test, feature = "probe"))]
    fn test_circuit_scalars(&self) -> Option<crate::dsp::modules::circuit::CircuitScalars> {
        Some(self.scalars)
    }

    fn num_curves(&self) -> usize {
        5
    }

    #[cfg(any(test, feature = "probe"))]
    fn last_probe(&self) -> crate::dsp::modules::ProbeSnapshot { self.last_probe }
}

// ── CircuitProbe (test / probe builds only) ────────────────────────────────

/// Per-module probe snapshot for Circuit. Returned by `probe_state()`.
#[cfg(any(test, feature = "probe"))]
#[derive(Debug, Clone, Copy)]
pub struct CircuitProbe {
    pub active_mode:       CircuitMode,
    pub vactrol_fast_avg:  f32,
    pub vactrol_slow_avg:  f32,
    /// Average magnitude one-pole smoother value across all bins.
    /// Non-zero only in `TransformerSaturation` mode.
    pub xfmr_lp_avg:      f32,
    /// Per-channel scalar sag depth. Non-zero only in `PowerSag` mode.
    pub sag_envelope:     f32,
    /// Mean absolute drift offset across all bins. Non-zero only in `ComponentDrift` mode.
    pub drift_env_avg:    f32,
    /// Mean bias LP envelope value across all bins. Non-zero only in `BiasFuzz` mode.
    pub bias_lp_avg:      f32,
    /// Current make-up gain (linear) of the saturating modes (Crossover, Transformer, Bias Fuzz);
    /// 1.0 in other modes and before the first non-silent frame.
    pub makeup_gain:      f32,
}

#[cfg(any(test, feature = "probe"))]
impl CircuitModule {
    pub fn probe_state(&self, channel: usize) -> CircuitProbe {
        let ch = channel.min(1);
        let (fa, sa) = if self.mode == CircuitMode::Vactrol && !self.vactrol_slow[ch].is_empty() {
            let n = self.vactrol_slow[ch].len() as f32;
            let fa: f32 = self.vactrol_fast[ch].iter().sum::<f32>() / n;
            let sa: f32 = self.vactrol_slow[ch].iter().sum::<f32>() / n;
            (fa, sa)
        } else {
            (0.0, 0.0)
        };
        let xfmr_lp_avg = if self.mode == CircuitMode::TransformerSaturation
            && !self.xfmr_lp[ch].is_empty()
        {
            self.xfmr_lp[ch].iter().sum::<f32>() / self.xfmr_lp[ch].len() as f32
        } else {
            0.0
        };
        let sag_envelope = if self.mode == CircuitMode::PowerSag {
            self.sag_envelope[ch]
        } else {
            0.0
        };
        let drift_env_avg = if self.mode == CircuitMode::ComponentDrift
            && !self.drift_env[ch].is_empty()
        {
            self.drift_env[ch].iter().map(|v| v.abs()).sum::<f32>()
                / self.drift_env[ch].len() as f32
        } else {
            0.0
        };
        let bias_lp_avg = if self.mode == CircuitMode::BiasFuzz && !self.bias_lp[ch].is_empty() {
            self.bias_lp[ch].iter().sum::<f32>() / self.bias_lp[ch].len() as f32
        } else {
            0.0
        };
        CircuitProbe {
            active_mode:      self.mode,
            vactrol_fast_avg: fa,
            vactrol_slow_avg: sa,
            xfmr_lp_avg,
            sag_envelope,
            drift_env_avg,
            bias_lp_avg,
            makeup_gain: if matches!(
                self.mode,
                CircuitMode::CrossoverDistortion
                    | CircuitMode::TransformerSaturation
                    | CircuitMode::BiasFuzz
            ) {
                self.makeup[ch].gain.linear()
            } else {
                1.0
            },
        }
    }
}

// ── Per-mode CurveLayout ───────────────────────────────────────────────────

/// Return the `CurveLayout` for the given Circuit mode byte.
///
/// Curves: 0=AMOUNT, 1=THRESH, 2=SPREAD, 3=RELEASE, 4=MIX.
/// Each mode lists only the curves its kernel actually reads; unused curves
/// are hidden in the UI so users aren't presented with dead controls.
///
/// Mode byte assignment (ordinal of `CircuitMode` variants):
///   0=BbdBins, 1=SpectralSchmitt, 2=CrossoverDistortion, 3=Vactrol,
///   4=TransformerSaturation, 5=PowerSag, 6=ComponentDrift, 7=PcbCrosstalk,
///   8=SlewDistortion, 9=BiasFuzz.
pub fn active_layout(mode_byte: u8) -> super::CurveLayout {
    match mode_byte {
        0 => super::CurveLayout {
            // BbdBins: 4-stage bucket-brigade delay on per-bin magnitudes + LP + dither.
            // Reads AMOUNT (delay mix), THRESH (dither amount), RELEASE (LP alpha), MIX.
            // SPREAD(2) reserved for a future phase; not read by this kernel.
            active:          &[0, 1, 3, 4],
            label_overrides: &[(0, "Delay Depth"), (1, "Dither"), (3, "Stage Speed"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("BBD-style bin delay: cascades magnitude through 4 LP stages with chip-noise dither."),
        },
        1 => super::CurveLayout {
            // SpectralSchmitt: hysteresis-based per-bin level latch.
            // Reads AMOUNT (attenuation depth), THRESH (latch high threshold), RELEASE (hysteresis gap), MIX.
            // SPREAD(2) reserved for a future phase; not read by this kernel.
            active:          &[0, 1, 3, 4],
            label_overrides: &[(0, "Latch Depth"), (1, "Threshold"), (3, "Hysteresis"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Schmitt trigger: per-bin hysteresis latch attenuates bins below a threshold gap."),
        },
        2 => super::CurveLayout {
            // CrossoverDistortion: C¹-smooth deadzone mimicking BJT class-B crossover.
            // Reads AMOUNT (deadzone width), MIX only.
            // THRESH(1), SPREAD(2), RELEASE(3) explicitly unused by this kernel.
            active:          &[0, 4],
            label_overrides: &[(0, "Deadzone"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Crossover distortion: C¹-smooth deadzone silences bins below the deadzone, phase-preserving above."),
        },
        3 => super::CurveLayout {
            // Vactrol: cascaded 2-pole opto-coupler photocell per bin.
            // Reads AMOUNT (drive scale), RELEASE (time-constant scale), MIX.
            // THRESH(1), SPREAD(2) unused by Vactrol v1.
            active:          &[0, 3, 4],
            label_overrides: &[(0, "Drive"), (3, "Release"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Vactrol: cascaded fast/slow opto-coupler caps apply soft-saturating gain per bin."),
        },
        4 => super::CurveLayout {
            // TransformerSaturation: magnitude smoother → tanh soft-clip → 3-tap spread.
            // Reads all 5 curves: AMOUNT (drive), THRESH (knee), SPREAD (leak strength), RELEASE (tau), MIX.
            active:          &[0, 1, 2, 3, 4],
            label_overrides: &[(0, "Drive"), (1, "Knee"), (2, "Flux Leak"), (3, "Smoothing"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Transformer saturation: per-bin tanh soft-clip with magnitude smoothing and spectral spread."),
        },
        5 => super::CurveLayout {
            // PowerSag: global per-channel sag envelope weighted by BinPhysics::temperature.
            // Reads AMOUNT, THRESH (energy threshold), RELEASE (recovery tau), MIX.
            // SPREAD(2) unused by Power Sag.
            active:          &[0, 1, 3, 4],
            label_overrides: &[(0, "Sag Depth"), (1, "Threshold"), (3, "Release"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Power sag: energy above threshold drives a sag envelope; hot bins absorb more gain reduction."),
        },
        6 => super::CurveLayout {
            // ComponentDrift: slow LFSR-driven per-bin gain drift modulated by temperature.
            // Reads AMOUNT, THRESH (temp gate), RELEASE (drift tau), MIX.
            // SPREAD(2) unused by Component Drift.
            active:          &[0, 1, 3, 4],
            label_overrides: &[(0, "Drift Depth"), (1, "Threshold"), (3, "Drift Time"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Component drift: pseudo-random per-bin gain wander driven by LFSR; hot bins drift further."),
        },
        7 => super::CurveLayout {
            // PcbCrosstalk: 3-tap magnitude spread stencil.
            // Reads AMOUNT (raw vs spread blend), SPREAD (leak strength), MIX.
            // THRESH(1), RELEASE(3) unused by PCB Crosstalk.
            active:          &[0, 2, 4],
            label_overrides: &[(0, "Depth"), (2, "Leak"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("PCB crosstalk: bins bleed energy into neighbours via a 3-tap spread stencil."),
        },
        8 => super::CurveLayout {
            // SlewDistortion: magnitude rate-limiter with excess-slew phase scramble.
            // Reads AMOUNT (limiter depth), THRESH (rate cap), RELEASE (phase scramble gain), MIX.
            // SPREAD(2) unused by Slew Distortion.
            active:          &[0, 1, 3, 4],
            label_overrides: &[(0, "Limit Depth"), (1, "Rate Limit"), (3, "Scramble"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Slew distortion: caps the per-hop magnitude rate of change; excess slew scrambles phase."),
        },
        9 => super::CurveLayout {
            // BiasFuzz: DC-offset envelope shifts zero point, asymmetric tanh clip + spread.
            // Reads all 5 curves: AMOUNT (drive), THRESH (top rail), SPREAD (bias bleed), RELEASE (tau), MIX.
            active:          &[0, 1, 2, 3, 4],
            label_overrides: &[(0, "Drive"), (1, "Top Rail"), (2, "Bias Bleed"), (3, "Release"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Bias fuzz: per-bin DC offset envelope drives asymmetric tanh clipping with optional spectral spread."),
        },
        _ => super::CurveLayout {
            // Out-of-range: fall back to BbdBins layout.
            active:          &[0, 1, 3, 4],
            label_overrides: &[(0, "Delay Depth"), (1, "Dither"), (3, "Stage Speed"), (4, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("BBD-style bin delay: cascades magnitude through 4 LP stages with chip-noise dither."),
        },
    }
}
