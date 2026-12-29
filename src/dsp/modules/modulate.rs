//! Modulate module — spectral modulation / ring-mod / cross-synthesis effects.
//!
//! Eight modes:
//! - **PhasePhaser**  — per-bin phase LFO (rate in Hz) rotating the unwrapped phase trajectory.
//! - **BinSwapper**   — displaces bin energy by a REACH offset with wet/dry blend.
//! - **RmFmMatrix**   — ring-mod (bin weights) and FM (per-bin frequency shift) by the sidechain's
//!   spectrum, relative to the sidechain's peak.
//! - **DiodeRm**      — amplitude-gated leaky ring mod against the sidechain's relative levels.
//! - **GroundLoop**   — mains hum (windowed sines at the mains harmonics) following the programme.
//! - **GravityPhaser** — per-bin phase momentum as a frequency shift (about 1 Hz at 100 %).
//! - **PllTear**      — per-bin PLL bank; bins that lose lock get random phase kicks.
//! - **FmNetwork**    — pairwise AM and sidebands between the loudest partials.
//!
//! Levels are relative (to the programme, the sidechain's peak or RMS, or in reference amplitudes via
//! `unit_mag`), so a mode behaves the same at any input level and FFT size. Rotations of phase go onto
//! `ctx.unwrapped_phase` (`apply_gain`): with PLPV on, the pipeline rebuilds every bin's phase from
//! that trajectory and discards what a module writes into `bins`.

use std::cell::Cell;

use num_complex::Complex;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::dsp::modules::{
    FxChannelTarget, ModuleContext, ModuleType, SpectralModule,
};
use crate::params::StereoLink;

// ── SidechainPositioned peak-detection constant ────────────────────────────

/// Maximum number of sidechain gravity-well peaks kept per channel.
/// Stack-allocated in SmallVec — no heap alloc in the hot path.
const MAX_GP_NODES: usize = 32;

// ── Shared helpers ─────────────────────────────────────────────────────────

/// Reference amplitude of the level scales in this module: a -40 dBFS sine. The raw magnitude of a
/// Hann-windowed sine grows with the FFT size (A * N / 4), so `unit_mag` converts reference
/// amplitudes to raw bin units.
const REF_AMP: f32 = 0.01;

/// Raw bin magnitude of a sine at `REF_AMP`.
#[inline]
fn unit_mag(fft_size: usize) -> f32 {
    REF_AMP * fft_size as f32 * 0.25
}

/// Seconds between two hops (hop = fft_size / 4).
#[inline]
fn hop_seconds(sample_rate: f32, fft_size: usize) -> f32 {
    (fft_size / 4) as f32 / sample_rate
}

/// Multiplies bin `k` by the complex gain `g`: the magnitude by `|g|`, the phase by `arg g`. With
/// PLPV on the pipeline discards the phase of `bins` and rebuilds it from `ctx.unwrapped_phase`, so
/// the rotation goes onto that trajectory as an offset (the pipeline recomputes the trajectory from
/// the input every hop, so offsets do not compound); without it the bin is multiplied. `g` is
/// built by the caller as a complex blend of unit vectors (spec 2026-05-06-phase-handling.md,
/// section 3), never as a blend of angles. DC and Nyquist stay real, silent bins are left alone
/// (the trajectory is shared with every other slot's signal).
#[inline]
fn apply_gain(bins: &mut [Complex<f32>], unwrapped: Option<&[Cell<f32>]>, k: usize, g: Complex<f32>) {
    let b = bins[k];
    if b.norm_sqr() <= 1e-20 {
        return;
    }
    if k == 0 || k + 1 >= bins.len() {
        bins[k] = b * g.norm();
        return;
    }
    match unwrapped.and_then(|u| u.get(k)) {
        Some(c) => {
            bins[k] = b * g.norm();
            c.set(c.get() + g.arg());
        }
        None => bins[k] = b * g,
    }
}

/// Bin `k` as the pipeline will see it: with PLPV its magnitude at the phase of the trajectory (the
/// phase in `bins` is discarded, and an earlier slot's rotation lives only on the trajectory), without
/// it the bin itself.
#[inline]
fn bin_on_trajectory(bins: &[Complex<f32>], unwrapped: Option<&[Cell<f32>]>, k: usize) -> Complex<f32> {
    match unwrapped.and_then(|u| u.get(k)) {
        Some(c) => Complex::from_polar(bins[k].norm(), c.get()),
        None => bins[k],
    }
}

/// Adds the complex value `add` (a tone with a phase of its own) to bin `k`: the sum is formed on the
/// trajectory (`bin_on_trajectory`), its magnitude goes into `bins` and, with PLPV, its phase onto the
/// trajectory. Nothing is written where `add` is zero (the pipeline's damping of low-energy bins
/// and other slots' rotations stay as they are).
#[inline]
fn add_tone(bins: &mut [Complex<f32>], unwrapped: Option<&[Cell<f32>]>, k: usize, add: Complex<f32>) {
    if add.norm_sqr() <= 0.0 {
        return;
    }
    let sum = bin_on_trajectory(bins, unwrapped, k) + add;
    bins[k] = sum;
    if let Some(c) = unwrapped.and_then(|u| u.get(k)) {
        c.set(sum.arg());
    }
}

/// The gain of `dry * (1 - mix) + rotate(dry, dphi) * mix` as a complex number.
#[inline]
fn rotate_blend(dphi: f32, mix: f32) -> Complex<f32> {
    let (s, c) = dphi.sin_cos();
    Complex::new(1.0 - mix + mix * c, mix * s)
}

// ── Phase Phaser kernel ────────────────────────────────────────────────────

/// LFO speed at RATE 100 %: 0.5 Hz (the curve is clamped to 0..4, so 2 Hz at the top).
const PHASER_LFO_HZ: f32 = 0.5;
/// Rotation at Phase Depth 100 % and the LFO at its peak: 45 degrees.
const PHASER_DEPTH_RAD: f32 = std::f32::consts::FRAC_PI_4;
/// Phase the LFO is offset by across the whole spectrum, so neighbouring bins rotate differently
/// (independent of the FFT size).
const PHASER_SPREAD_RAD: f32 = 4.0;
/// Gate level at Threshold 100 %, in units of `unit_mag` (a sine of 0.002 amplitude, -54 dBFS).
const PHASER_GATE_UNITS: f32 = 0.2;

/// Per-bin phase LFO. `lfo[k]` is an accumulator in `(-pi, pi]` advanced by `2 pi f dt` every hop
/// (f from the RATE curve in Hz, `dt` the hop length), so the speed does not depend on the FFT size.
/// The rotation goes onto the unwrapped trajectory (see `apply_gain`).
fn apply_phase_phaser(
    bins: &mut [Complex<f32>],
    unwrapped: Option<&[Cell<f32>]>,
    lfo: &mut [f32],
    hop_dt: f32,
    unit: f32,
    curves: &[&[f32]],
) {
    use crate::dsp::physics_helpers::wrap_phase;
    use std::f32::consts::TAU;

    let amount_c  = curves[0];
    let rate_c    = curves[2];
    let thresh_c  = curves[3];
    let ampgate_c = curves[4];
    let mix_c     = curves[5];

    let num_bins = bins.len();
    let spread = PHASER_SPREAD_RAD / num_bins as f32;

    for k in 0..num_bins {
        let amount        = amount_c[k].clamp(0.0, 2.0);
        let rate          = rate_c[k].clamp(0.0, 4.0);
        let thresh        = thresh_c[k].clamp(0.01, 4.0) * PHASER_GATE_UNITS * unit;
        let gate_strength = ampgate_c[k].clamp(0.0, 2.0);
        let mix           = mix_c[k].clamp(0.0, 1.0);

        lfo[k] = wrap_phase(lfo[k] + TAU * rate * PHASER_LFO_HZ * hop_dt);

        let mag = bins[k].norm();
        let gate_factor = if gate_strength > 0.001 {
            (mag / thresh).min(1.0) * gate_strength.min(1.0)
        } else {
            1.0
        };
        let rotation = amount * PHASER_DEPTH_RAD * (lfo[k] + k as f32 * spread).sin() * gate_factor;
        apply_gain(bins, unwrapped, k, rotate_blend(rotation, mix));
    }
}

// ── Bin Swapper kernel ────────────────────────────────────────────────────

/// Distance to the partner bin at Swap Reach 100 %: 5 bins of an FFT 2048 at 48 kHz.
const SWAP_REACH_HZ: f32 = 5.0 * 48_000.0 / 2048.0;
/// Gate at Threshold 100 %, in `unit_mag` units (-74 dBFS; 0.1 raw magnitude at FFT 2048).
const SWAP_THRESH_UNITS: f32 = 0.1 / 512.0;

fn apply_bin_swapper(
    bins: &mut [Complex<f32>],
    scratch: &mut [Complex<f32>],
    bin_hz: f32,
    unit: f32,
    curves: &[&[f32]],
) {
    let amount_c = curves[0];
    let reach_c  = curves[1];
    let thresh_c = curves[3];
    let mix_c    = curves[5];

    let num_bins = bins.len();

    // Snapshot current bins into scratch — needed because swap reads other indices.
    scratch[..num_bins].copy_from_slice(&bins[..num_bins]);

    for k in 0..num_bins {
        let amount = amount_c[k].clamp(0.0, 1.0);
        let reach  = reach_c[k].clamp(0.0, 4.0);
        // Up to about 470 Hz; at least one bin, or wide bins (high sample rate, small FFT) round
        // the reach to the bin itself.
        let mut offset = (reach * SWAP_REACH_HZ / bin_hz).round() as i32;
        if amount > 0.0 && reach > 0.0 { offset = offset.max(1); }
        let thresh = thresh_c[k].clamp(0.0, 4.0) * SWAP_THRESH_UNITS * unit;
        let mix    = mix_c[k].clamp(0.0, 1.0);    // 0..1

        let target_idx = (k as i32 + offset).clamp(0, num_bins as i32 - 1) as usize;
        let dry   = scratch[k];
        let other = scratch[target_idx];
        // Skip only when both ends are quiet: gating on `k` alone removed a loud partial from
        // its own bin without landing it on a quiet destination.
        if dry.norm() < thresh && other.norm() < thresh {
            continue;
        }
        let wet   = dry * (1.0 - amount) + other * amount;
        bins[k]   = dry * (1.0 - mix) + wet * mix;
    }
}

// ── RM/FM Matrix kernel ────────────────────────────────────────────────────

/// The sidechain's level is taken relative to its loudest bin (so the effect does not depend on
/// how loud the sidechain is or on the FFT size), but never below this many `unit_mag` units: a
/// silent sidechain must not be amplified into a carrier.
const SC_FLOOR_UNITS: f32 = 0.01;
/// Frequency shift of a bin whose sidechain bin is the loudest one, at Mod Depth 100 %, in Hz.
const RMFM_FM_HZ: f32 = 2.0;
/// Threshold at 100 %: sidechain bins below this share of the sidechain's peak are left alone.
const RMFM_THRESH_REL: f32 = 0.05;

/// Ring-mod and FM of the signal by the sidechain's spectrum. `rel` is the sidechain bin's level
/// relative to the sidechain's peak (0..1). Ring-mod weights the bin by `reach * rel` (capped at
/// 2, so the sidechain's loudest bin passes at Mod Depth 100 % and the rest is carved away). FM
/// advances a per-bin phase accumulator (wrapped to `(-pi, pi]` every hop) by `reach * rel * 2 Hz`,
/// a frequency shift of the bin that follows the sidechain's level; it goes onto the unwrapped
/// trajectory. The two are combined as complex gains and the Mix curve blends that with the dry.
fn apply_rm_fm_matrix(
    bins: &mut [Complex<f32>],
    unwrapped: Option<&[Cell<f32>]>,
    sidechain: &[f32],
    fm_acc: &mut [f32],
    hop_dt: f32,
    unit: f32,
    curves: &[&[f32]],
) {
    use crate::dsp::physics_helpers::wrap_phase;
    use std::f32::consts::TAU;

    let amount_c = curves[0];
    let reach_c  = curves[1];
    let thresh_c = curves[3];
    let mix_c    = curves[5];

    let num_bins = bins.len().min(sidechain.len());
    let sc_peak = sidechain[..num_bins].iter().fold(0.0_f32, |a, &b| a.max(b)).max(SC_FLOOR_UNITS * unit);
    let fm_step = TAU * RMFM_FM_HZ * hop_dt;

    for k in 0..num_bins {
        let fm_blend = amount_c[k].clamp(0.0, 1.0); // 0=pure RM, 1=pure FM
        let reach    = reach_c[k].clamp(0.0, 4.0);
        let thresh   = thresh_c[k].clamp(0.0, 4.0) * RMFM_THRESH_REL;
        let mix      = mix_c[k].clamp(0.0, 1.0);

        let rel = sidechain[k].max(0.0) / sc_peak;
        let driven = rel > thresh;
        let mut rm = 1.0_f32;
        if driven {
            rm = (reach * rel).min(2.0);
            fm_acc[k] = wrap_phase(fm_acc[k] + fm_step * reach * rel);
        }
        let (s, c) = fm_acc[k].sin_cos();
        let wet = Complex::new(rm * (1.0 - fm_blend) + c * fm_blend, s * fm_blend);
        let g = Complex::new(1.0 - mix, 0.0) + wet * mix;
        apply_gain(bins, unwrapped, k, g);
    }
}

// ── Diode RM kernel ───────────────────────────────────────────────────────

/// Smallest frame RMS (in `unit_mag` units) of the signal or the carrier that the diode ring mod
/// reacts to: below it (silence) the bins pass untouched.
const DIODE_FLOOR_UNITS: f32 = 0.01;
/// The diode closes above this many times the signal's own RMS bin level at Threshold 100 %.
const DIODE_CLOSE_RMS: f32 = 2.0;
/// Ring gain at Ring Depth 100 % for a carrier bin well above the carrier's RMS level.
const DIODE_RING_GAIN: f32 = 2.0;
/// Carrier bleed at Carrier Leak 100 %: this share of (signal RMS * tanh(carrier level in carrier RMS)).
const DIODE_LEAK_GAIN: f32 = 1.0;

/// Amplitude-gated leaky ring mod. Levels are relative: `cn` is the carrier (sidechain) bin in
/// units of the carrier's RMS bin level (squashed by tanh, so a carrier partial counts at most as one
/// RMS level), so neither the sidechain's level nor the FFT size matter.
/// The ring path weights the signal bin by `Ring Depth * tanh(cn)`: bins where the carrier is
/// present pass, the rest is carved away. Bins below the diode's closure level (`mismatch`) also
/// let carrier through, scaled to the signal's RMS and by Carrier Leak. Only magnitudes change
/// (the leak takes the signal bin's phase), so there is no phase to rotate.
fn apply_diode_rm(
    bins: &mut [Complex<f32>],
    sidechain: &[f32],
    unit: f32,
    curves: &[&[f32]],
) {
    let amount_c = curves[0];
    let reach_c  = curves[1];
    let thresh_c = curves[3];
    let mix_c    = curves[5];

    let num_bins = bins.len().min(sidechain.len());
    let rms = |it: &mut dyn Iterator<Item = f32>| -> f32 {
        let (mut sum, mut n) = (0.0_f32, 0usize);
        for v in it { sum += v * v; n += 1; }
        (sum / n.max(1) as f32).sqrt()
    };
    let dry_rms = rms(&mut bins[..num_bins].iter().map(|b| b.norm()));
    let sc_rms  = rms(&mut sidechain[..num_bins].iter().map(|v| v.max(0.0)));
    if dry_rms < DIODE_FLOOR_UNITS * unit || sc_rms < DIODE_FLOOR_UNITS * unit {
        return;
    }

    for k in 0..num_bins {
        // Ring Depth: 0..2 curve -> 0..1.
        let amount = amount_c[k].clamp(0.0, 2.0) * 0.5;
        let leak   = reach_c[k].clamp(0.0, 4.0);
        let thresh = thresh_c[k].clamp(0.01, 4.0) * DIODE_CLOSE_RMS * dry_rms;
        let mix    = mix_c[k].clamp(0.0, 1.0);

        let cn  = sidechain[k].max(0.0) / sc_rms;
        let dry = bins[k];
        let input_amp = dry.norm();

        // Mismatch coefficient: 0 = diode closed (no leak), 1 = fully open (max leak).
        let mismatch = (1.0 - input_amp / thresh).clamp(0.0, 1.0);

        let carrier  = cn.tanh();
        let ring_mag = input_amp * amount * DIODE_RING_GAIN * carrier;
        let leak_mag = dry_rms * carrier * mismatch * leak * DIODE_LEAK_GAIN;
        let wet_mag  = ring_mag + leak_mag;
        let out_mag  = input_amp * (1.0 - mix) + wet_mag * mix;
        bins[k] = if input_amp > 1e-9 {
            dry * (out_mag / input_amp)
        } else {
            Complex::new(out_mag, 0.0)
        };
    }
}

// ── Ground Loop kernel ────────────────────────────────────────────────────

/// Hum level at Hum Level 100 %: the fundamental's amplitude as a share of the frame's RMS
/// amplitude (about -10 dB; the harmonics follow at 1/h). Relative to the programme, so the hum
/// follows it and silence stays silent.
const HUM_REL: f32 = 0.3;
/// The sag gate at Threshold 100 %: a programme RMS of 0.003 (-50 dBFS) and above carries the full
/// hum, below it the hum fades out in proportion.
const HUM_GATE_AMP: f32 = 0.003;
/// Sample count the gate's RMS history keeps (hops).
const HUM_HISTORY: usize = 16;

/// Hann-window transform of a unit sine at `nu` bins evaluated at bin `k`, for an N-point
/// periodic Hann window: `0.5 D(x) - 0.25 D(x-1) - 0.25 D(x+1)` with `x = k - nu` and the
/// Dirichlet kernel `D(x) = exp(-i pi x (N-1)/N) sin(pi x) / sin(pi x / N)`.
fn hann_kernel(x: f32, n: f32) -> Complex<f32> {
    use std::f32::consts::PI;
    let d = |x: f32| -> Complex<f32> {
        let den = (PI * x / n).sin();
        let amp = if den.abs() < 1e-7 { n } else { (PI * x).sin() / den };
        Complex::from_polar(amp, -PI * x * (n - 1.0) / n)
    };
    d(x) * 0.5 - d(x - 1.0) * 0.25 - d(x + 1.0) * 0.25
}

/// Mains hum: sinusoids at the mains frequency and its harmonics, added to the spectrum as
/// correctly windowed sines (the Hann main lobe, 4 bins) whose phase is an accumulator per harmonic
/// (wrapped to `(-pi, pi]` every hop), so the hum is a steady tone. Their level follows the
/// programme's RMS (`HUM_REL`), gated off in quiet passages by Threshold.
fn apply_ground_loop(
    bins: &mut [Complex<f32>],
    unwrapped: Option<&[Cell<f32>]>,
    rms_history: &mut [f32; HUM_HISTORY],
    rms_idx: &mut usize,
    hum_phase: &mut [f32; 5],
    sample_rate: f32,
    fft_size: usize,
    curves: &[&[f32]],
) {
    use crate::dsp::physics_helpers::wrap_phase;
    use std::f32::consts::TAU;

    let amount_c = curves[0];
    let reach_c  = curves[1];
    let rate_c   = curves[2];
    let thresh_c = curves[3];
    let mix_c    = curves[5];

    let num_bins = bins.len();
    let n = fft_size as f32;

    // Step 1 — record the frame's RMS amplitude (time-domain equivalent: a sine of amplitude A
    // gives 0.5 A^2 = 16 sum|X|^2 / (3 N^2) over the half spectrum).
    let sum_sq: f32 = bins.iter().map(|b| b.norm_sqr()).sum();
    let rms = (16.0 * sum_sq / (3.0 * n * n)).sqrt();
    rms_history[*rms_idx] = rms;
    *rms_idx = (*rms_idx + 1) % HUM_HISTORY;

    // Step 2 — sag gate.
    // The level rises with the programme's average over 16 hops but falls with the current frame (a
    // drop to a quiet passage must not keep a hum sized for the loud one).
    let avg_rms: f32 = (rms_history.iter().sum::<f32>() / HUM_HISTORY as f32).min(rms * 2.0);
    let gate = (avg_rms / (thresh_c[0].clamp(0.001, 4.0) * HUM_GATE_AMP)).min(1.0);

    // Step 3 — mains frequency: RATE < 1.0 → 50 Hz, RATE >= 1.0 → 60 Hz.
    let mains_hz = if rate_c[0] >= 1.0 { 60.0_f32 } else { 50.0_f32 };

    // Step 4 — harmonic count (1..5).
    let harmonics = ((1.0_f32 + reach_c[0].clamp(0.0, 2.0) * 2.0).round() as usize).clamp(1, 5);

    // Step 5 — global amount.
    let amount = amount_c[0].clamp(0.0, 2.0);
    let hop_dt = hop_seconds(sample_rate, fft_size);

    // Step 6 — advance every harmonic's phase (also when gated off, so the hum stays continuous),
    // then add the sines at their mains harmonic with 1/h falloff.
    for h in 1..=5usize {
        let f = mains_hz * h as f32;
        hum_phase[h - 1] = wrap_phase(hum_phase[h - 1] + TAU * f * hop_dt);
        let a = amount * HUM_REL * avg_rms * gate / h as f32;
        if h > harmonics || a <= 0.0 {
            continue;
        }
        let nu = f * n / sample_rate;
        let lo = (nu.floor() as isize - 1).max(1) as usize;
        let hi = ((nu.floor() as usize) + 2).min(num_bins.saturating_sub(2));
        let rot = Complex::from_polar(0.5 * a, hum_phase[h - 1]);
        for k in lo..=hi {
            let hum = rot * hann_kernel(k as f32 - nu, n) * mix_c[k].clamp(0.0, 1.0);
            // Absolute phase: the hum is a tone of its own, not a rotation of the signal's bin.
            add_tone(bins, unwrapped, k, hum);
        }
    }
}

// ── Gravity Phaser kernel ─────────────────────────────────────────────────

/// Frequency shift of a bin at a phase momentum of 1.0 (Pull Strength 100 % over a loud bin), in Hz.
const GRAVITY_SHIFT_HZ: f32 = 1.0;
/// Gate level at Threshold 100 %, in units of `unit_mag` (a sine of 0.002 amplitude, -54 dBFS).
const GRAVITY_GATE_UNITS: f32 = 0.2;

/// Per-bin phase momentum is a phase velocity: a bin with momentum `m` advances its phase accumulator
/// by `m * 2 pi * 1 Hz * dt` per hop, which is a frequency shift of `m` Hz. The accumulator is
/// wrapped to `(-pi, pi]` every hop and goes onto the unwrapped trajectory as an offset (see
/// `apply_gain`). `rate` is that per-hop advance for a momentum of 1.
fn apply_gravity_phaser(
    bins: &mut [Complex<f32>],
    unwrapped: Option<&[Cell<f32>]>,
    smoothed: &[&[f32]; 6],
    phase_momentum: &mut [f32],
    phase_acc: &mut [f32],
    rate: f32,
    unit: f32,
    repel: bool,
) {
    use crate::dsp::physics_helpers::wrap_phase;

    let amount_c  = smoothed[0];
    let reach_c   = smoothed[1];
    let _rate_c   = smoothed[2]; // animation rate consumed by SidechainPositioned (Task 5b4.6)
    let thresh_c  = smoothed[3];
    let ampgate_c = smoothed[4];
    let mix_c     = smoothed[5];

    let num_bins = bins.len();
    debug_assert!(phase_momentum.len() >= num_bins,
        "phase_momentum buffer too short: {} < {}", phase_momentum.len(), num_bins);
    let sign: f32 = if repel { -1.0 } else { 1.0 };

    for k in 0..num_bins {
        let amount  = amount_c[k].clamp(0.0, 2.0);
        let reach   = reach_c[k].clamp(0.0, 4.0);
        // 0.01 floor prevents div-by-zero in gate_factor when thresh_c[k] is 0.
        let thresh  = thresh_c[k].clamp(0.01, 4.0) * GRAVITY_GATE_UNITS * unit;
        let ampgate = ampgate_c[k].clamp(0.0, 2.0);
        let mix     = mix_c[k].clamp(0.0, 1.0);

        let mag = bins[k].norm();
        // Amp-gated drive: when ampgate > 0, scale per-bin drive by min(mag/thresh, 1).
        let gate_factor = if ampgate > 0.001 {
            (mag / thresh).min(1.0) * ampgate.min(1.0)
        } else {
            1.0
        };

        // Force = sign * amount * (reach * 0.05) — `reach` widens the per-bin influence.
        // 5%/hop momentum decay prevents unbounded growth. Steady-state at max
        // params (force=0.4) is ±8.0; ±10.0 clamp gives headroom.
        let force = sign * amount * reach * 0.05 * gate_factor;
        phase_momentum[k] = (phase_momentum[k] * 0.95 + force).clamp(-10.0, 10.0);

        phase_acc[k] = wrap_phase(phase_acc[k] + phase_momentum[k] * rate);
        apply_gain(bins, unwrapped, k, rotate_blend(phase_acc[k], mix));
    }
}

// ── SidechainPositioned helpers ───────────────────────────────────────────

/// Locate local maxima in `sc` that exceed `thresh` (a share of the sidechain's loudest bin,
/// `0..1`) and write them into `out` as `(bin_index, magnitude)`, the magnitude being the bin's
/// level relative to the loudest bin times 2 (so the loudest peak is 2.0, the force's cap). Levels
/// relative to the sidechain's peak keep the wells independent of the sidechain's loudness and the
/// FFT size; a sidechain below `floor` (raw units) has no peaks. `out` is cleared before writing.
/// At most `MAX_GP_NODES` peaks are recorded; extras are silently dropped (stack limit). No
/// allocation is performed.
fn find_sidechain_peaks(
    sc: &[f32],
    thresh: f32,
    floor: f32,
    out: &mut SmallVec<[(usize, f32); MAX_GP_NODES]>,
) {
    out.clear();
    let n = sc.len();
    if n < 3 { return; }
    let peak = sc.iter().fold(0.0_f32, |a, &b| a.max(b));
    if peak <= floor { return; }
    for k in 1..(n - 1) {
        let rel = sc[k] / peak;
        if rel > thresh
            && sc[k] > sc[k - 1]
            && sc[k] > sc[k + 1]
            && out.len() < MAX_GP_NODES
        {
            out.push((k, rel * 2.0));
        }
    }
}

/// Gravity Phaser variant that positions gravity wells at sidechain spectral
/// peaks. Each peak pulls (or repels, when `repel=true`) nearby bins via a
/// Gaussian force profile; the resulting momentum accumulates into
/// `phase_momentum` and drives a complex rotation applied to `bins`.
///
/// # Allocation contract
/// This function performs **no heap allocation**. `nodes` is a stack-backed
/// SmallVec slice. `phase_momentum` is a pre-allocated caller-owned slice.
fn apply_gravity_phaser_sc_positioned(
    bins: &mut [Complex<f32>],
    unwrapped: Option<&[Cell<f32>]>,
    smoothed: &[&[f32]; 6],
    nodes: &[(usize, f32)],
    phase_momentum: &mut [f32],
    phase_acc: &mut [f32],
    rate: f32,
    repel: bool,
) {
    use crate::dsp::physics_helpers::wrap_phase;
    let amount_c = smoothed[0];
    let reach_c  = smoothed[1];
    let mix_c    = smoothed[5];
    let num_bins = bins.len();
    debug_assert!(phase_momentum.len() >= num_bins,
        "phase_momentum must be at least num_bins long");
    let sign: f32 = if repel { -1.0 } else { 1.0 };

    if nodes.is_empty() {
        // No peaks found — the momentum decays and keeps carrying the phase (the shift fades out
        // instead of stopping at once).
        for k in 0..num_bins {
            phase_momentum[k] *= 0.95;
            phase_acc[k] = wrap_phase(phase_acc[k] + phase_momentum[k] * rate);
            apply_gain(bins, unwrapped, k, rotate_blend(phase_acc[k], mix_c[k].clamp(0.0, 1.0)));
        }
        return;
    }

    for k in 0..num_bins {
        let amount = amount_c[k].clamp(0.0, 2.0);
        let reach  = reach_c[k].clamp(0.0, 4.0);
        let mix    = mix_c[k].clamp(0.0, 1.0);

        let width_bins = (reach * 12.0).max(1.0);
        let mut force = 0.0_f32;
        for (n_idx, n_mag) in nodes.iter() {
            let d = (k as i32 - *n_idx as i32) as f32;
            let g = (-(d * d) / (width_bins * width_bins)).exp();
            force += sign * amount * 0.05 * (*n_mag).min(2.0) * g;
        }
        phase_momentum[k] = (phase_momentum[k] * 0.95 + force).clamp(-10.0, 10.0);

        phase_acc[k] = wrap_phase(phase_acc[k] + phase_momentum[k] * rate);
        apply_gain(bins, unwrapped, k, rotate_blend(phase_acc[k], mix));
    }
}

// ── PLL Tear helpers ───────────────────────────────────────────────────────

/// xorshift32 — one PRNG step. Real-time safe: no allocation, no branching.
#[inline]
fn xorshift32(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

/// xorshift32-based uniform random in [-1, 1].
#[inline]
fn xorshift32_signed(state: &mut u32) -> f32 {
    let r = xorshift32(state) as f32 / (u32::MAX as f32 / 2.0);
    r - 1.0
}

/// Per-bin 2nd-order PI PLL bank with lock-loss hysteresis and chaotic tear emission.
///
/// Locked bins pass through dry. Unlocked bins receive a random phase rotation
/// (magnitude preserved). Lock-loss writes an impulse into `phase_momentum[k]`
/// proportional to the excess error.
///
/// # Allocation contract
/// No heap allocation. All scratch slices are pre-allocated by the caller.
#[allow(clippy::too_many_arguments)]
fn apply_pll_tear(
    bins: &mut [Complex<f32>],
    unwrapped: Option<&[Cell<f32>]>,
    smoothed: &[&[f32]; 6],
    target_phase: &[f32],
    pll_phase: &mut [f32],
    pll_freq: &mut [f32],
    pll_err: &mut [f32],
    pll_torn: &mut [bool],
    pll_relock: &mut [u8],
    rng_state: &mut u32,
    phase_momentum: &mut [f32],
    damping: f32,
    tear_angle_rad: f32,
) {
    use crate::dsp::physics_helpers::{pll_bank_step, wrap_phase};

    let amount_c = smoothed[0];
    let reach_c  = smoothed[1];
    let rate_c   = smoothed[2];
    let thresh_c = smoothed[3];
    let mix_c    = smoothed[5];

    let num_bins = bins.len();

    // RATE / THRESH / REACH are sampled at bin 0 (loop-global parameters); AMOUNT
    // and MIX are read per-bin further down.
    //
    // Loop natural frequency ωₙ from RATE curve (0..2 → 0..0.2 cycles/hop).
    let omega_n = rate_c.first().copied().unwrap_or(1.0).clamp(0.0, 2.0) * 0.1;
    let zeta    = damping;
    let alpha   = 2.0 * zeta * omega_n;
    let beta    = omega_n * omega_n;

    // Tear threshold scales with THRESH curve (1.0 → tear_angle_rad default). The user-facing
    // clamp is 0.1..4.0, then we apply a hard cap of 2× so tear_thresh never
    // exceeds π — beyond that, "phase error above threshold" is unreachable since
    // wrap_phase folds errors into [-π, π].
    let thresh_scale = thresh_c.first().copied().unwrap_or(1.0).clamp(0.1, 4.0);
    let tear_thresh  = tear_angle_rad * thresh_scale.min(2.0);

    // REACH defines bin range upper bound (0..2 → 0..num_bins).
    let reach_norm = reach_c.first().copied().unwrap_or(1.0).clamp(0.0, 1.0);
    let max_bin    = (((reach_norm + 0.5) * num_bins as f32) as usize).min(num_bins);

    let stepped_lo = PLL_MIN_BIN;
    let stepped_hi = max_bin.max(stepped_lo);

    // Advance PLL for bins in range.
    if stepped_hi > stepped_lo {
        pll_bank_step(
            &mut pll_phase[stepped_lo..stepped_hi],
            &mut pll_freq[stepped_lo..stepped_hi],
            &target_phase[stepped_lo..stepped_hi],
            alpha,
            beta,
            &mut pll_err[stepped_lo..stepped_hi],
        );
        // The loop's phase and frequency (rad per hop) are accumulators: keep them in (-pi, pi] (the error is
        // measured modulo 2 pi).
        for p in pll_phase[stepped_lo..stepped_hi].iter_mut() {
            *p = wrap_phase(*p);
        }
        for f in pll_freq[stepped_lo..stepped_hi].iter_mut() {
            *f = wrap_phase(*f);
        }
    }

    for k in 0..num_bins {
        let amount = amount_c[k].clamp(0.0, 2.0);
        let mix    = mix_c[k].clamp(0.0, 1.0);

        if k < stepped_lo || k >= stepped_hi {
            // Bin out of PLL range: passthrough.
            continue;
        }

        let err = pll_err[k];

        // Lock-loss detector with hysteresis.
        if pll_torn[k] {
            // Currently torn: count consecutive hops below re-lock threshold.
            if err.abs() < PLL_RELOCK_THRESHOLD {
                pll_relock[k] = pll_relock[k].saturating_add(1);
                if pll_relock[k] >= PLL_RELOCK_HOPS {
                    pll_torn[k]   = false;
                    pll_relock[k] = 0;
                }
            } else {
                pll_relock[k] = 0;
            }
        } else if err.abs() > tear_thresh {
            // Currently locked: detect lock loss.
            pll_torn[k]   = true;
            pll_relock[k] = 0;
        }

        if pll_torn[k] {
            // Emit chaotic noise: random phase rotation, magnitude preserved.
            let r        = xorshift32_signed(rng_state);
            let rotation = r * TEAR_ROTATION_RAD * amount;
            apply_gain(bins, unwrapped, k, rotate_blend(rotation, mix));
            // Kick phase momentum proportional to excess error beyond tear threshold.
            phase_momentum[k] += 0.1 * err.signum() * (err.abs() - tear_thresh).max(0.0);
        }
        // else: locked → passthrough (PLL is silent in lock).
    }
}

/// Local phase-unwrap fallback for when `ctx.unwrapped_phase` is unavailable.
///
/// Updates `unwrap_local[k]` with the wrapped delta `cur_phase[k] - prev_phase[k]`
/// (so it accumulates a continuous unwrapped phase across hops) and then copies
/// `cur_phase` into `prev_phase` for the next call.
///
/// All slices must be the same length; allocation-free.
fn unwrap_phase_local(unwrap_local: &mut [f32], prev_phase: &mut [f32], cur_phase: &[f32]) {
    use crate::dsp::physics_helpers::wrap_phase;
    debug_assert_eq!(unwrap_local.len(), prev_phase.len());
    debug_assert_eq!(prev_phase.len(),   cur_phase.len());
    for k in 0..unwrap_local.len() {
        unwrap_local[k] += wrap_phase(cur_phase[k] - prev_phase[k]);
    }
    prev_phase.copy_from_slice(cur_phase);
}

// ── ModulateScalars ────────────────────────────────────────────────────────

/// PllTear-mode tuning scalars exposed for prototyping. Each field's safe_default
/// reproduces the current hardcoded constant exactly.
///
/// `damping`: PLL critical-damping factor. 0.707 is critically damped; lower =
/// more ringing, higher = more sluggish.
/// `tear_angle_rad`: phase-error threshold for PLL tear events; π/2 = 90°.
///
/// See docs/superpowers/specs/2026-05-09-prototyping-exposable-scalars-design.md §4.
#[derive(Clone, Copy, Debug)]
pub struct ModulateScalars {
    pub damping:        f32,
    pub tear_angle_rad: f32,
}

impl ModulateScalars {
    pub fn safe_default() -> Self {
        Self {
            damping:        0.707,
            tear_angle_rad: std::f32::consts::FRAC_PI_2,
        }
    }
}

impl Default for ModulateScalars {
    fn default() -> Self { Self::safe_default() }
}

// ── ModulateMode ───────────────────────────────────────────────────────────

/// Per-mode heavy-CPU markers for ModulateMode. Order MUST match enum declaration.
/// PhasePhaser, BinSwapper, RmFmMatrix, DiodeRm, GroundLoop, GravityPhaser, PllTear, FmNetwork.
const MOD_HEAVY: [bool; 8] = [false, false, false, false, false, false, true /* [6] PllTear */, false /* [7] FmNetwork */];

// ── FM Network constants ───────────────────────────────────────────────────

/// Partials quieter than this many `unit_mag` units (-80 dBFS) are not detected.
const FM_FLOOR_UNITS: f32 = 0.01;
/// Detection threshold at Threshold 100 %: this share of the loudest bin (-20 dB).
const FM_THRESH_REL: f32 = 0.1;

// ── PLL Tear constants ─────────────────────────────────────────────────────

/// Largest random rotation of a torn bin at Tear Amount 100 %: 90 degrees either way (200 %: 180).
const TEAR_ROTATION_RAD: f32 = std::f32::consts::FRAC_PI_2;
/// Skip sub-100 Hz bins (research finding 3) — avoids DC/sub-bass PLL instability.
const PLL_MIN_BIN: usize = 16;
/// Number of consecutive hops with |err| < PLL_RELOCK_THRESHOLD required to re-lock.
const PLL_RELOCK_HOPS: u8 = 4;
/// Phase error above which lock is declared lost (π/2 rad).
/// Kept as a documentation anchor; the live value is now `ModulateScalars::tear_angle_rad`.
#[allow(dead_code)]
const PLL_TEAR_THRESHOLD: f32 = std::f32::consts::FRAC_PI_2;
/// Phase error below which re-lock count increments (π/8 rad).
const PLL_RELOCK_THRESHOLD: f32 = std::f32::consts::FRAC_PI_4 * 0.5; // π/8

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModulateMode {
    PhasePhaser,
    BinSwapper,
    RmFmMatrix,
    DiodeRm,
    GroundLoop,
    GravityPhaser,
    PllTear,
    FmNetwork,
}

impl Default for ModulateMode {
    fn default() -> Self { ModulateMode::PhasePhaser }
}

// ── ModulateModule ─────────────────────────────────────────────────────────

pub struct ModulateModule {
    mode: ModulateMode,
    /// When true, GravityPhaser inverts force sign (push instead of pull).
    repel: bool,
    /// When true, GravityPhaser uses sidechain spectral peaks as gravity wells
    /// (SidechainPositioned mode). Requires a live sidechain connection.
    sc_positioned: bool,
    /// Per-channel SmallVec of `(bin_index, magnitude)` tuples produced by
    /// `find_sidechain_peaks`. Stack-allocated up to `MAX_GP_NODES` per channel.
    gp_nodes: [SmallVec<[(usize, f32); MAX_GP_NODES]>; 2],
    /// Per-channel per-bin phase accumulator in `(-pi, pi]`, one mode at a time (cleared when the
    /// mode changes): Phase Phaser's LFO phase, Gravity Phaser's phase offset, RM/FM Matrix's FM
    /// offset.
    phase_acc: [Vec<f32>; 2],
    /// Per-channel phase of the five Ground Loop harmonics, wrapped to `(-pi, pi]` every hop.
    hum_phase: [[f32; 5]; 2],
    /// Per-channel scratch buffer for BinSwapper (length = num_bins after reset).
    swap_scratch: [Vec<Complex<f32>>; 2],
    /// Per-channel RMS history ring buffers (16 frames each).
    rms_history: [[f32; 16]; 2],
    /// Current write index into rms_history for each channel.
    rms_idx: [usize; 2],
    /// Smoothed copies of the 6 input curves, used by retrofit modes
    /// (GravityPhaser, PllTear) to defend against parametric instability.
    smoothed_curves: [[Vec<f32>; 6]; 2],
    /// Per-channel first-touch flag; primes the smoother with a direct copy
    /// on the first hop after reset (avoids 5-hop ramp-in artefact).
    smoothed_primed: [bool; 2],
    // ── PLL Tear state ────────────────────────────────────────────────────
    /// Per-channel PLL bank phase accumulator (one entry per FFT bin).
    pll_phase: [Vec<f32>; 2],
    /// Per-channel PLL bank frequency integrator (rad/hop per bin).
    pll_freq: [Vec<f32>; 2],
    /// Per-channel scratch for phase errors from pll_bank_step.
    pll_err_scratch: [Vec<f32>; 2],
    /// Per-channel lock-loss flag per bin.
    pll_torn: [Vec<bool>; 2],
    /// Per-channel consecutive-below-threshold hop counter used for re-lock hysteresis.
    pll_relock_count: [Vec<u8>; 2],
    /// Per-channel previous wrapped phase (for local-unwrap fallback when
    /// ctx.unwrapped_phase is None).
    prev_phase: [Vec<f32>; 2],
    /// Per-channel pre-allocated scratch for prev_phase_scratch (avoids any
    /// per-hop allocation in the fallback unwrap path).
    prev_phase_scratch: [Vec<f32>; 2],
    /// Per-channel running unwrapped-phase accumulator (local fallback).
    unwrap_local: [Vec<f32>; 2],
    /// Per-channel xorshift32 RNG state for chaotic-noise emission on torn bins.
    tear_rng: [u32; 2],
    // ── FM Network state (Phase 6.6) ──────────────────────────────────────
    /// Scratch buffer for per-bin magnitudes — pre-allocated, sized to num_bins.
    /// Reused each hop by `process_fm_network`; no allocation in the hot path.
    scratch_mag: Vec<f32>,
    /// Top-K peak records from the most recent FM Network detection pass.
    fm_partials: [crate::dsp::modules::harmony_helpers::PeakRecord; 16],
    /// Per-partial instantaneous frequency (Hz) cached from ctx.instantaneous_freq.
    fm_partial_freq: [f32; 16],
    /// Number of valid entries in `fm_partials` / `fm_partial_freq` after last detection.
    fm_partial_count: usize,
    sample_rate: f32,
    fft_size: usize,
    /// PllTear-mode tuning scalars (damping + tear_angle_rad).
    scalars: ModulateScalars,
    #[cfg(any(test, feature = "probe"))]
    last_probe: crate::dsp::modules::ProbeSnapshot,
}

impl ModulateModule {
    pub fn new() -> Self {
        Self {
            mode:          ModulateMode::default(),
            repel:         false,
            sc_positioned: false,
            gp_nodes:      [SmallVec::new(), SmallVec::new()],
            phase_acc:     [Vec::new(), Vec::new()],
            hum_phase:     [[0.0; 5]; 2],
            swap_scratch: [Vec::<Complex<f32>>::new(), Vec::<Complex<f32>>::new()],
            rms_history:  [[0.0; 16]; 2],
            rms_idx:      [0; 2],
            smoothed_curves: [
                [Vec::<f32>::new(), Vec::<f32>::new(), Vec::<f32>::new(), Vec::<f32>::new(), Vec::<f32>::new(), Vec::<f32>::new()],
                [Vec::<f32>::new(), Vec::<f32>::new(), Vec::<f32>::new(), Vec::<f32>::new(), Vec::<f32>::new(), Vec::<f32>::new()],
            ],
            smoothed_primed: [false; 2],
            pll_phase:        [Vec::new(), Vec::new()],
            pll_freq:         [Vec::new(), Vec::new()],
            pll_err_scratch:  [Vec::new(), Vec::new()],
            pll_torn:         [Vec::new(), Vec::new()],
            pll_relock_count: [Vec::new(), Vec::new()],
            prev_phase:       [Vec::new(), Vec::new()],
            prev_phase_scratch: [Vec::new(), Vec::new()],
            unwrap_local:     [Vec::new(), Vec::new()],
            tear_rng:         [0xC0FFEE_u32, 0xBEEF_u32],
            scratch_mag:      Vec::new(),
            fm_partials:      [crate::dsp::modules::harmony_helpers::PeakRecord::default(); 16],
            fm_partial_freq:  [0.0; 16],
            fm_partial_count: 0,
            sample_rate:  48_000.0,
            fft_size:     2048,
            scalars:      ModulateScalars::safe_default(),
            #[cfg(any(test, feature = "probe"))]
            last_probe:   crate::dsp::modules::ProbeSnapshot::default(),
        }
    }

    /// Test/UI helper — update the operating mode and clear transient state.
    pub fn set_mode(&mut self, mode: ModulateMode) {
        if mode != self.mode {
            self.hum_phase    = [[0.0; 5]; 2];
            for ch in 0..2 {
                self.phase_acc[ch].fill(0.0);
            }
            self.rms_history  = [[0.0; 16]; 2];
            self.rms_idx      = [0; 2];
            for ch in 0..2 {
                for v in self.swap_scratch[ch].iter_mut() { *v = Complex::new(0.0, 0.0); }
            }
            self.mode = mode;
        }
    }

    pub fn current_mode(&self) -> ModulateMode { self.mode }

    /// Test helper — returns the first smoothed-curve buffer's length.
    /// `0` if `reset` has not been called yet.
    pub fn smoothed_curves_len(&self) -> usize {
        self.smoothed_curves[0][0].len()
    }

    /// Test helper — exposes the per-channel first-touch flag so tests can
    /// assert that v1 modes never feed the smoother.
    pub fn smoothed_primed_for_test(&self, channel: usize) -> bool {
        self.smoothed_primed[channel]
    }

    /// Refresh `smoothed_curves[channel]` from the raw input curves. Called only
    /// by retrofit modes; v1 modes consume `curves` directly. On the first hop
    /// after reset, the smoother is primed by direct copy (otherwise ~5-hop ramp).
    fn refresh_smoothed(&mut self, channel: usize, curves: &[&[f32]], num_bins: usize) {
        use crate::dsp::physics_helpers::smooth_curve_one_pole;
        debug_assert!(channel < 2, "channel must be 0 or 1, got {}", channel);
        debug_assert!(curves.len() >= 6, "refresh_smoothed expects 6 curves, got {}", curves.len());
        let dt = self.fft_size as f32 / self.sample_rate / 4.0; // hop = fft/4 (75% overlap)
        let primed = self.smoothed_primed[channel];
        let take = curves.len().min(6);
        for c in 0..take {
            let src = &curves[c][..num_bins];
            let dst = &mut self.smoothed_curves[channel][c][..num_bins];
            if !primed {
                dst.copy_from_slice(src);
            } else {
                smooth_curve_one_pole(dst, src, dt);
            }
        }
        self.smoothed_primed[channel] = true;
    }

    // ── FM Network kernel (Phase 6.6) ──────────────────────────────────────

    /// FM Network — partial detection, then pairwise modulation of the partials.
    ///
    /// Finds up to 16 loudest spectral peaks above the Threshold (a share of the loudest bin,
    /// `Threshold * 10 %`, so the detection follows the programme and not the FFT size), caches
    /// their instantaneous frequencies, and pairs each partial (carrier) with the next louder one
    /// (modulator, the loudest wraps round). The modulator's level counts relative to the
    /// carrier's, capped at 1 (`rel`):
    /// - AM: the carrier's magnitude is scaled by `1 + AM Depth * rel * cos(modulator phase)`.
    /// - Sidebands at carrier +- modulator frequency of magnitude `FM Index/2 * AM Depth * rel *
    ///   carrier * 0.5`, with the phase `carrier phase +- modulator phase` (the phase of a product
    ///   of two sines), added as complex values; the pipeline's phase for those bins is set to the
    ///   sum's.
    ///
    /// With AMOUNT (FM Index) = 0 nothing is detected or modulated, so bins pass through unmodified.
    ///
    /// # Allocation contract
    /// No heap allocation. `self.scratch_mag` is pre-sized to at least `num_bins`
    /// by `reset()`; the `resize` call below is a no-op if already at that size.
    #[inline]
    fn process_fm_network(
        &mut self,
        bins: &mut [num_complex::Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext<'_>,
    ) {
        use crate::dsp::modules::harmony_helpers::{find_top_k_peaks, PeakRecord};

        let n = bins.len();

        // Guard 1: AMOUNT=0 → passthrough (no detection, no modulation).
        let amount = curves[0].first().copied().unwrap_or(0.0);
        if amount < 1e-9 { return; }

        // Guard 2: no IF data → passthrough (Pipeline hasn't enabled needs_instantaneous_freq yet).
        let if_buf = match ctx.instantaneous_freq {
            Some(b) if b.len() >= n => b,
            _ => return,
        };

        // REACH curve (index 1) carries the detection threshold (centre bin), as a share of the
        // loudest bin: 100 % is -20 dB below it.
        let thr_centre = curves.get(1)
            .and_then(|c| c.get(n / 2))
            .copied()
            .unwrap_or(1.0)
            .clamp(0.0, 4.0);

        // Fill magnitude scratch — no allocation (Vec is pre-sized in reset()).
        self.scratch_mag.resize(n, 0.0);
        let mut peak = 0.0_f32;
        for k in 0..n {
            let m = bins[k].norm();
            self.scratch_mag[k] = m;
            peak = peak.max(m);
        }
        // Silence (or a programme under -80 dBFS) has no partials to modulate.
        let floor = FM_FLOOR_UNITS * unit_mag(ctx.fft_size);
        if peak <= floor { return; }

        // Detect top-16 loudest peaks above the threshold.
        self.fm_partials.fill(PeakRecord::default());
        let n_partials = find_top_k_peaks(
            &self.scratch_mag[..n],
            (thr_centre * FM_THRESH_REL * peak).max(floor),
            &mut self.fm_partials,
        );
        self.fm_partial_count = n_partials;

        // Cache per-partial instantaneous frequency from the IF buffer.
        for p in 0..n_partials {
            let bin = self.fm_partials[p].bin;
            self.fm_partial_freq[p] = if_buf.get(bin).copied().unwrap_or(0.0);
        }

        let index_c     = curves[0];
        let coefficient = curves.get(4).copied().unwrap_or(&[]);
        let mix_curve   = curves.get(5).copied().unwrap_or(&[]);
        let bin_freq    = ctx.sample_rate / ctx.fft_size as f32;
        let unwrapped   = ctx.unwrapped_phase;

        if self.fm_partial_count < 2 { return; }

        let count = self.fm_partial_count;
        for i in 0..count {
            let j = (i + 1) % count;
            let carrier   = self.fm_partials[i];
            let modulator = self.fm_partials[j];
            if carrier.bin == modulator.bin { continue; }

            let depth = coefficient.get(carrier.bin).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let index = index_c.get(carrier.bin).copied().unwrap_or(0.0).clamp(0.0, 2.0) * 0.5;
            let mix_v = mix_curve.get(carrier.bin).copied().unwrap_or(1.0).clamp(0.0, 1.0);

            let mod_freq     = self.fm_partial_freq[j];
            let carrier_freq = self.fm_partial_freq[i];
            if carrier_freq <= 0.0 || mod_freq <= 0.0 { continue; }

            let rel = (modulator.mag / carrier.mag.max(1e-9)).min(1.0);
            let carrier_phase = bin_on_trajectory(bins, unwrapped, carrier.bin).arg();
            let mod_phase     = bin_on_trajectory(bins, unwrapped, modulator.bin).arg();

            // AM-modulate carrier amplitude by the modulator's relative level × depth.
            let am_factor = 1.0 + depth * rel * mod_phase.cos();
            let new_carrier_mag = carrier.mag * am_factor.max(0.0);
            let new_carrier = Complex::from_polar(new_carrier_mag, carrier_phase);
            bins[carrier.bin] = bins[carrier.bin] * (1.0 - mix_v) + new_carrier * mix_v;

            // Emit sidebands at carrier ± modulator frequencies.
            let upper_freq = carrier_freq + mod_freq;
            let lower_freq = (carrier_freq - mod_freq).abs();
            let upper_bin = (upper_freq / bin_freq + 0.5) as usize;
            let lower_bin = (lower_freq / bin_freq + 0.5) as usize;
            let sb_mag = index * depth * carrier.mag * rel * 0.5 * mix_v;
            if upper_bin > 0 && upper_bin + 1 < n {
                add_tone(bins, unwrapped, upper_bin, Complex::from_polar(sb_mag, carrier_phase + mod_phase));
            }
            if lower_bin > 0 && lower_bin + 1 < n && lower_bin != carrier.bin {
                add_tone(bins, unwrapped, lower_bin, Complex::from_polar(sb_mag, carrier_phase - mod_phase));
            }
        }
    }
}

impl SpectralModule for ModulateModule {
    fn process(
        &mut self,
        channel: usize,
        _stereo_link: StereoLink,
        _target: FxChannelTarget,
        bins: &mut [Complex<f32>],
        sidechain: Option<&[f32]>,
        curves: &[&[f32]],
        suppression_out: &mut [f32],
        mut physics: Option<&mut crate::dsp::bin_physics::BinPhysics>,
        ctx: &ModuleContext<'_>,
    ) {
        debug_assert!(channel < 2);

        // Probe capture: all 5 kernels share the same mapping for curves[0] and curves[5].
        // curves[0] (AMOUNT): g=1.0 → 50%, g=2.0 → 100%  (g.clamp(0,2) * 50.0)
        // curves[5] (MIX):   g=1.0 → 50%, g=2.0 → 100%  (g.clamp(0,2) * 50.0)
        #[cfg(any(test, feature = "probe"))]
        let probe_amount_pct = curves[0].get(0).copied().unwrap_or(0.0).clamp(0.0, 2.0) * 50.0;
        #[cfg(any(test, feature = "probe"))]
        let probe_mix_pct = curves[5].get(0).copied().unwrap_or(0.0).clamp(0.0, 2.0) * 50.0;

        let hop_dt = hop_seconds(ctx.sample_rate, ctx.fft_size);
        let unit   = unit_mag(ctx.fft_size);

        match self.mode {
            ModulateMode::PhasePhaser => {
                let n = bins.len();
                apply_phase_phaser(bins, ctx.unwrapped_phase, &mut self.phase_acc[channel][..n], hop_dt, unit, curves);
            }
            ModulateMode::BinSwapper => {
                let scratch = &mut self.swap_scratch[channel];
                apply_bin_swapper(bins, scratch, ctx.sample_rate / ctx.fft_size as f32, unit, curves);
            }
            ModulateMode::RmFmMatrix => {
                if let Some(sc) = sidechain {
                    let n = bins.len().min(sc.len());
                    apply_rm_fm_matrix(bins, ctx.unwrapped_phase, sc, &mut self.phase_acc[channel][..n], hop_dt, unit, curves);
                }
                // No sidechain → passthrough (bins unchanged).
            }
            ModulateMode::DiodeRm => {
                if let Some(sc) = sidechain {
                    apply_diode_rm(bins, sc, unit, curves);
                }
                // No sidechain → passthrough (bins unchanged).
            }
            ModulateMode::GroundLoop => {
                let history = &mut self.rms_history[channel];
                let idx     = &mut self.rms_idx[channel];
                apply_ground_loop(bins, ctx.unwrapped_phase, history, idx, &mut self.hum_phase[channel],
                                  self.sample_rate, self.fft_size, curves);
            }
            ModulateMode::GravityPhaser => {
                let num_bins = bins.len();
                self.refresh_smoothed(channel, curves, num_bins);
                let rate = std::f32::consts::TAU * GRAVITY_SHIFT_HZ * hop_dt;
                if let Some(p) = physics.as_mut() {
                    let momentum = &mut p.phase_momentum[..num_bins];
                    if self.sc_positioned {
                        // Populate gp_nodes before borrowing smoothed_curves.
                        // Global threshold from THRESH curve at bin 0 (intentional simplification:
                        // SC-positioned mode tests the sidechain peaks against a single threshold,
                        // not per-bin), as a share of the sidechain's loudest bin. Direct field
                        // access sidesteps a borrow conflict between `smoothed_curves_for(channel)`
                        // and `&mut self.gp_nodes[channel]`.
                        let thresh = self.smoothed_curves[channel][3]
                            .first().copied().unwrap_or(1.0).clamp(0.01, 4.0) * RMFM_THRESH_REL;
                        if let Some(sc) = sidechain {
                            find_sidechain_peaks(sc, thresh, SC_FLOOR_UNITS * unit, &mut self.gp_nodes[channel]);
                        } else {
                            self.gp_nodes[channel].clear();
                        }
                        // Now take the smoothed borrow and a shared ref to gp_nodes.
                        let smoothed = [
                            &self.smoothed_curves[channel][0][..num_bins],
                            &self.smoothed_curves[channel][1][..num_bins],
                            &self.smoothed_curves[channel][2][..num_bins],
                            &self.smoothed_curves[channel][3][..num_bins],
                            &self.smoothed_curves[channel][4][..num_bins],
                            &self.smoothed_curves[channel][5][..num_bins],
                        ];
                        let nodes = &self.gp_nodes[channel][..];
                        apply_gravity_phaser_sc_positioned(
                            bins, ctx.unwrapped_phase, &smoothed, nodes, momentum,
                            &mut self.phase_acc[channel][..num_bins], rate, self.repel);
                    } else {
                        let smoothed = [
                            &self.smoothed_curves[channel][0][..num_bins],
                            &self.smoothed_curves[channel][1][..num_bins],
                            &self.smoothed_curves[channel][2][..num_bins],
                            &self.smoothed_curves[channel][3][..num_bins],
                            &self.smoothed_curves[channel][4][..num_bins],
                            &self.smoothed_curves[channel][5][..num_bins],
                        ];
                        apply_gravity_phaser(
                            bins, ctx.unwrapped_phase, &smoothed, momentum,
                            &mut self.phase_acc[channel][..num_bins], rate, unit, self.repel);
                    }
                } else {
                    debug_assert!(false,
                        "GravityPhaser requires Some(physics) — FxMatrix must supply it for writes_bin_physics modules");
                }
            }
            ModulateMode::FmNetwork => {
                self.process_fm_network(bins, curves, ctx);
            }
            ModulateMode::PllTear => {
                let num_bins = bins.len();
                self.refresh_smoothed(channel, curves, num_bins);

                // Snapshot wrapped phases of current `bins` into prev_phase_scratch.
                // Do this BEFORE borrowing self fields that would conflict.
                for k in 0..num_bins {
                    self.prev_phase_scratch[channel][k] = bins[k].arg();
                }

                // target_phase: copy ctx.unwrapped_phase Cells into unwrap_local; or
                // local-unwrap fallback.
                match ctx.unwrapped_phase {
                    Some(cells) if cells.len() >= num_bins => {
                        // Read from Cell<f32> into the pre-allocated f32 buffer.
                        for k in 0..num_bins {
                            self.unwrap_local[channel][k] = cells[k].get();
                        }
                    }
                    _ => {
                        unwrap_phase_local(
                            &mut self.unwrap_local[channel][..num_bins],
                            &mut self.prev_phase[channel][..num_bins],
                            &self.prev_phase_scratch[channel][..num_bins],
                        );
                    }
                }

                // Build smoothed-curve array by directly indexing the struct field
                // (not via the method, so Rust can see the borrow is on
                // `self.smoothed_curves` only, not on the PLL state fields).
                let smoothed: [&[f32]; 6] = [
                    &self.smoothed_curves[channel][0][..num_bins],
                    &self.smoothed_curves[channel][1][..num_bins],
                    &self.smoothed_curves[channel][2][..num_bins],
                    &self.smoothed_curves[channel][3][..num_bins],
                    &self.smoothed_curves[channel][4][..num_bins],
                    &self.smoothed_curves[channel][5][..num_bins],
                ];

                if let Some(p) = physics.as_mut() {
                    let momentum = &mut p.phase_momentum[..num_bins];
                    let target   = &self.unwrap_local[channel][..num_bins];
                    apply_pll_tear(
                        bins,
                        ctx.unwrapped_phase,
                        &smoothed,
                        target,
                        &mut self.pll_phase[channel][..num_bins],
                        &mut self.pll_freq[channel][..num_bins],
                        &mut self.pll_err_scratch[channel][..num_bins],
                        &mut self.pll_torn[channel][..num_bins],
                        &mut self.pll_relock_count[channel][..num_bins],
                        &mut self.tear_rng[channel],
                        momentum,
                        self.scalars.damping,
                        self.scalars.tear_angle_rad,
                    );
                } else {
                    debug_assert!(false,
                        "PllTear requires Some(physics) — FxMatrix must supply it for writes_bin_physics modules");
                }
            }
        }

        for s in suppression_out.iter_mut() { *s = 0.0; }

        #[cfg(any(test, feature = "probe"))]
        {
            // Per-mode extra probes — only set when the relevant mode is active.
            let mut snap = crate::dsp::modules::ProbeSnapshot {
                amount_pct: Some(probe_amount_pct),
                mix_pct:    Some(probe_mix_pct),
                ..Default::default()
            };
            match self.mode {
                ModulateMode::GravityPhaser => {
                    snap.mod_gp_node_count    = Some(self.gp_nodes[channel].len() as u16);
                    snap.mod_gp_repel         = Some(self.repel);
                    snap.mod_gp_sc_positioned = Some(self.sc_positioned);
                }
                ModulateMode::FmNetwork => {}
                ModulateMode::PllTear => {
                    // Cap the iteration at the active `bins.len()` so the probe is
                    // resilient if pll_torn was pre-sized for a larger FFT and a
                    // smaller block is being processed before the next reset().
                    let upper = bins.len().min(self.pll_torn[channel].len());
                    let total = upper.saturating_sub(PLL_MIN_BIN);
                    let locked = if total > 0 {
                        self.pll_torn[channel][PLL_MIN_BIN..upper]
                            .iter()
                            .filter(|t| !**t)
                            .count()
                    } else { 0 };
                    let pct = if total > 0 { (locked as f32 / total as f32) * 100.0 } else { 0.0 };
                    snap.mod_pll_lock_pct = Some(pct);
                }
                _ => {}
            }
            self.last_probe = snap;
        }
    }

    fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.fft_size    = fft_size;
        let num_bins = fft_size / 2 + 1;
        for ch in 0..2 {
            self.swap_scratch[ch].clear();
            self.swap_scratch[ch].resize(num_bins, Complex::new(0.0, 0.0));
            self.rms_history[ch] = [0.0; 16];
            self.rms_idx[ch]     = 0;
            self.phase_acc[ch].clear();
            self.phase_acc[ch].resize(num_bins, 0.0);
            for c in 0..6 {
                self.smoothed_curves[ch][c].clear();
                self.smoothed_curves[ch][c].resize(num_bins, 0.0);
            }
            self.smoothed_primed[ch] = false;
            self.gp_nodes[ch].clear();
            // PLL Tear scratch buffers.
            self.pll_phase[ch].clear();
            self.pll_phase[ch].resize(num_bins, 0.0);
            self.pll_freq[ch].clear();
            self.pll_freq[ch].resize(num_bins, 0.0);
            self.pll_err_scratch[ch].clear();
            self.pll_err_scratch[ch].resize(num_bins, 0.0);
            self.pll_torn[ch].clear();
            self.pll_torn[ch].resize(num_bins, false);
            self.pll_relock_count[ch].clear();
            self.pll_relock_count[ch].resize(num_bins, 0);
            self.prev_phase[ch].clear();
            self.prev_phase[ch].resize(num_bins, 0.0);
            self.prev_phase_scratch[ch].clear();
            self.prev_phase_scratch[ch].resize(num_bins, 0.0);
            self.unwrap_local[ch].clear();
            self.unwrap_local[ch].resize(num_bins, 0.0);
            // Seed RNG distinctly per channel (wrapping_mul to avoid debug-mode overflow).
            self.tear_rng[ch] = 0xC0FFEE_u32 ^ (ch as u32 + 1).wrapping_mul(0xDEAD_BEEF_u32);
        }
        self.hum_phase = [[0.0; 5]; 2];
        // FM Network scratch — resized once per reset; no-op if already at num_bins.
        self.scratch_mag.resize(num_bins, 0.0);
        self.fm_partials      = [crate::dsp::modules::harmony_helpers::PeakRecord::default(); 16];
        self.fm_partial_freq  = [0.0; 16];
        self.fm_partial_count = 0;
        // self.mode is preserved across reset (user choice survives FFT-size change).
    }

    fn module_type(&self) -> ModuleType { ModuleType::Modulate }
    fn num_curves(&self) -> usize { 6 }

    fn heavy_cpu_for_mode(&self) -> bool {
        MOD_HEAVY[self.mode as usize]
    }

    fn set_modulate_mode(&mut self, mode: ModulateMode) {
        self.set_mode(mode);
    }

    fn set_modulate_repel(&mut self, repel: bool) {
        self.repel = repel;
    }

    fn set_modulate_sc_positioned(&mut self, enabled: bool) {
        self.sc_positioned = enabled;
    }

    fn set_modulate_scalars(&mut self, scalars: crate::dsp::modules::modulate::ModulateScalars) {
        self.scalars = scalars;
    }

    #[cfg(any(test, feature = "probe"))]
    fn test_modulate_scalars(&self) -> Option<crate::dsp::modules::modulate::ModulateScalars> {
        Some(self.scalars)
    }

    #[cfg(any(test, feature = "probe"))]
    fn last_probe(&self) -> crate::dsp::modules::ProbeSnapshot { self.last_probe }
}

/// Per-mode `CurveLayout` for Modulate.
///
/// Curves: 0=AMOUNT, 1=REACH, 2=RATE, 3=THRESH, 4=AMPGATE, 5=MIX.
///
/// Each mode is inspected against its kernel:
/// - PhasePhaser:   reads 0, 2, 3, 4, 5 — no REACH(1).
/// - BinSwapper:    reads 0, 1, 3, 5     — no RATE(2), no AMPGATE(4).
/// - RmFmMatrix:    reads 0, 1, 3, 5     — no RATE(2), no AMPGATE(4).
/// - DiodeRm:       reads 0, 1, 3, 5     — no RATE(2), no AMPGATE(4).
/// - GroundLoop:    reads 0, 1, 2, 3, 5  — no AMPGATE(4).
/// - GravityPhaser: reads 0, 1, 3, 4, 5  — RATE(2) marked `_rate_c` (unused).
/// - PllTear:       reads 0, 1, 2, 3, 5  — smoothed[4]=AMPGATE unused in kernel.
/// - FmNetwork:     reads 0, 1, 4, 5     — RATE(2) and THRESH(3) not used.
///
/// Wired via `active_layout: Some(crate::dsp::modules::modulate::active_layout)` on MODULATE.
pub fn active_layout(mode_byte: u8) -> super::CurveLayout {
    match mode_byte {
        0 => super::CurveLayout {
            // PhasePhaser: animated phase rotation. RATE drives LFO speed; THRESH and
            // AMPGATE gate the rotation; REACH not read.
            active:          &[0, 2, 3, 4, 5],
            label_overrides: &[(0, "Phase Depth"), (2, "LFO Rate"), (3, "Threshold"), (4, "Gate Depth"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Phase Phaser: per-bin animated phase rotation driven by RATE; AMPGATE and THRESH gate the rotation."),
        },
        1 => super::CurveLayout {
            // BinSwapper: displaces bin energy by a REACH offset with threshold gate.
            // RATE(2) and AMPGATE(4) not read.
            active:          &[0, 1, 3, 5],
            label_overrides: &[(0, "Swap Amount"), (1, "Swap Reach"), (3, "Threshold"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Bin Swapper: swaps bin energy with a neighbour offset by REACH; THRESH gates the swap."),
        },
        2 => super::CurveLayout {
            // RmFmMatrix: ring-mod + frequency-mod from sidechain magnitude.
            // RATE(2) and AMPGATE(4) not read.
            active:          &[0, 1, 3, 5],
            label_overrides: &[(0, "RM/FM Blend"), (1, "Mod Depth"), (3, "Threshold"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("RM/FM Matrix: AMOUNT blends ring-mod vs FM; REACH scales RM/FM depth; THRESH gates on sidechain level."),
        },
        3 => super::CurveLayout {
            // DiodeRm: amplitude-gated leaky ring mod. RATE(2) and AMPGATE(4) not read.
            active:          &[0, 1, 3, 5],
            label_overrides: &[(0, "Ring Depth"), (1, "Carrier Leak"), (3, "Threshold"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Diode RM: leaky ring-mod with mismatch-driven carrier bleed; THRESH is the diode closure level."),
        },
        4 => super::CurveLayout {
            // GroundLoop: mains-hum injection + sag-gated harmonic spray.
            // AMPGATE(4) not read.
            active:          &[0, 1, 2, 3, 5],
            label_overrides: &[(0, "Hum Level"), (1, "Hum Harmonics"), (2, "Mains Freq"), (3, "Threshold"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Ground Loop: injects mains-hum harmonics; RATE selects 50/60 Hz; REACH sets harmonic count; THRESH is sag gate."),
        },
        5 => super::CurveLayout {
            // GravityPhaser: RATE marked `_rate_c` (unused; reserved for SC-positioned
            // animation). Reads AMOUNT, REACH, THRESH (amplitude gate threshold),
            // AMPGATE (magnitude gate strength), MIX.
            active:          &[0, 1, 3, 4, 5],
            label_overrides: &[(0, "Pull Strength"), (1, "Well Width"), (3, "Threshold"), (4, "Gate Depth"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Gravity Phaser: per-bin phase momentum pulled toward gravity wells; REACH sets well width; AMPGATE gates by amplitude."),
        },
        6 => super::CurveLayout {
            // PllTear: 2nd-order PI PLL bank; lock-loss emits chaotic phase noise.
            // smoothed[4]=AMPGATE not consumed inside apply_pll_tear.
            active:          &[0, 1, 2, 3, 5],
            label_overrides: &[(0, "Tear Amount"), (1, "Coupling"), (2, "Loop Speed"), (3, "Threshold"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("PLL Tear: per-bin 2nd-order PI PLL; bins that lose lock emit chaotic phase rotations; RATE sets loop bandwidth."),
        },
        _ => super::CurveLayout {
            // FmNetwork: partial detection uses REACH as magnitude threshold; partial-pair
            // AM modulation uses COEFFICIENT(4) for depth; RATE(2) and THRESH(3) not read.
            active:          &[0, 1, 4, 5],
            label_overrides: &[(0, "FM Index"), (1, "Threshold"), (4, "AM Depth"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("FM Network: detects top-16 spectral partials and applies partial-pair AM modulation with sideband emission."),
        },
    }
}
