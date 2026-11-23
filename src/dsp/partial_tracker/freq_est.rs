//! Sub-bin frequency estimation: log-parabolic peak interpolation and
//! phase-difference instantaneous frequency (IF), combined with a fallback.

use crate::dsp::plpv::principal_arg;
use std::f32::consts::TAU;

/// Maximum IF/parabolic disagreement (in bins) before the IF is distrusted.
const MAX_DISAGREE_BINS: f32 = 0.75;
const LOG_EPS: f32 = 1.0e-20;

/// Parabolic interpolation on log magnitude around bin `k`.
///
/// Returns `(fractional_bin, corrected_linear_mag)` where `fractional_bin` is
/// the interpolated peak position in bins (`k + δ`, δ ∈ [-0.5, 0.5]) and the
/// magnitude is the parabola's vertex value, in the same units as `mags`.
/// At the spectrum edges (or for degenerate input) returns `(k, mags[k])`.
pub fn parabolic_peak(mags: &[f32], k: usize) -> (f32, f32) {
    if k == 0 || k + 1 >= mags.len() {
        return (k as f32, mags[k]);
    }
    let a = (mags[k - 1] + LOG_EPS).ln();
    let b = (mags[k] + LOG_EPS).ln();
    let c = (mags[k + 1] + LOG_EPS).ln();
    let denom = a - 2.0 * b + c;
    if denom >= -1.0e-12 {
        // Not a local maximum in the log domain.
        return (k as f32, mags[k]);
    }
    let delta = (0.5 * (a - c) / denom).clamp(-0.5, 0.5);
    let peak_log = b - 0.25 * (a - c) * delta;
    (k as f32 + delta, peak_log.exp())
}

/// Phase-difference instantaneous frequency at bin `k`, in Hz.
///
/// `ω_k = 2πk/N + principal_arg(Δφ − 2πkH/N) / H`, `f = ω·sr / 2π`.
pub fn bin_if_hz(
    prev_phase: f32,
    curr_phase: f32,
    k: usize,
    fft_size: usize,
    hop: usize,
    sr: f32,
) -> f32 {
    // Expected advance 2πkH/N, reduced with integer arithmetic so large k·H
    // loses no f32 precision.
    let expected = TAU * ((k * hop) % fft_size) as f32 / fft_size as f32;
    let dev = principal_arg(curr_phase - prev_phase - expected) / hop as f32;
    let omega = TAU * k as f32 / fft_size as f32 + dev;
    omega * sr / TAU
}

/// Best frequency estimate (Hz) for a spectral peak at `peak_k`.
///
/// The IF is evaluated at the bin nearest `predicted_hz` (the Kalman
/// prediction) when given, else at `peak_k`. If that IF and the log-parabolic
/// position of the peak differ by more than 0.75 bins, the parabolic estimate
/// is returned instead. `mags`, `prev_phase`, `curr_phase` are full spectra
/// (index = bin).
pub fn estimate_freq(
    predicted_hz: Option<f32>,
    peak_k: usize,
    mags: &[f32],
    prev_phase: &[f32],
    curr_phase: &[f32],
    fft_size: usize,
    hop: usize,
    sr: f32,
) -> f32 {
    let bin_hz = sr / fft_size as f32;
    let (frac, _) = parabolic_peak(mags, peak_k);
    let f_par = frac * bin_hz;

    let last = mags.len() - 1;
    let k_if = match predicted_hz {
        Some(p) => ((p / bin_hz).round().max(0.0) as usize).min(last),
        None => peak_k,
    };
    let f_if = bin_if_hz(prev_phase[k_if], curr_phase[k_if], k_if, fft_size, hop, sr);

    if (f_if - f_par).abs() > MAX_DISAGREE_BINS * bin_hz {
        f_par
    } else {
        f_if
    }
}
