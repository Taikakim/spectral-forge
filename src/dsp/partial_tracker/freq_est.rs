//! Sub-bin frequency estimation: log-parabolic peak interpolation and
//! phase-difference instantaneous frequency (IF), combined with a fallback.

use crate::dsp::plpv::principal_arg;
use num_complex::Complex;
use std::f32::consts::TAU;

/// Maximum distance (in bins) between an IF and the bin it was measured at
/// before the IF is distrusted (it is then not self-consistent).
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
/// The phase-difference IF describes the *midpoint* between the previous and
/// current frame centres, so the returned frequency is a midpoint-time value
/// (the caller shifts it to the frame centre with its Kalman slope).
///
/// `predicted_hz` is the predicted *midpoint* frequency (the tracker passes
/// `(f_prev_est + f_pred) / 2`); the IF is measured at the bin nearest to it,
/// clamped to `peak_k ± 2` and to valid bins. With `None` the IF is measured at
/// `peak_k`. If the IF is not self-consistent with the bin it was measured at
/// (`|f_if − k_if·bin_hz| > 0.75` bins), the log-parabolic frequency of the
/// peak is returned instead. `mags`, `prev_phase`, `curr_phase` are full
/// spectra (index = bin) of equal, non-zero length.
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
    debug_assert!(!mags.is_empty());
    debug_assert_eq!(mags.len(), prev_phase.len());
    debug_assert_eq!(mags.len(), curr_phase.len());
    estimate_freq_with(predicted_hz, peak_k, mags, fft_size, hop, sr, |k| (prev_phase[k], curr_phase[k]))
}

/// `estimate_freq` taking the previous and current complex spectra instead of phase
/// spectra: the phase (`arg`) is computed only at the one bin the IF is measured at.
/// Returns exactly what `estimate_freq` returns for `prev_phase[k] = prev_bins[k].arg()`,
/// `curr_phase[k] = curr_bins[k].arg()`. `mags`, `prev_bins`, `curr_bins` have equal,
/// non-zero length.
pub fn estimate_freq_bins(
    predicted_hz: Option<f32>,
    peak_k: usize,
    mags: &[f32],
    prev_bins: &[Complex<f32>],
    curr_bins: &[Complex<f32>],
    fft_size: usize,
    hop: usize,
    sr: f32,
) -> f32 {
    debug_assert!(!mags.is_empty());
    debug_assert_eq!(mags.len(), prev_bins.len());
    debug_assert_eq!(mags.len(), curr_bins.len());
    estimate_freq_with(predicted_hz, peak_k, mags, fft_size, hop, sr, |k| {
        (prev_bins[k].arg(), curr_bins[k].arg())
    })
}

/// Shared body of `estimate_freq` / `estimate_freq_bins`; `phases(k)` returns
/// `(prev_phase, curr_phase)` at bin `k`.
#[inline]
fn estimate_freq_with(
    predicted_hz: Option<f32>,
    peak_k: usize,
    mags: &[f32],
    fft_size: usize,
    hop: usize,
    sr: f32,
    phases: impl Fn(usize) -> (f32, f32),
) -> f32 {
    let bin_hz = sr / fft_size as f32;

    let last = mags.len() - 1;
    let k_if = match predicted_hz {
        Some(p) => {
            let nearest = (p / bin_hz).round().max(0.0) as usize;
            nearest.clamp(peak_k.saturating_sub(2), (peak_k + 2).min(last))
        }
        None => peak_k,
    };
    let (prev, curr) = phases(k_if);
    let f_if = bin_if_hz(prev, curr, k_if, fft_size, hop, sr);

    if (f_if - k_if as f32 * bin_hz).abs() > MAX_DISAGREE_BINS * bin_hz {
        parabolic_peak(mags, peak_k).0 * bin_hz
    } else {
        f_if
    }
}
