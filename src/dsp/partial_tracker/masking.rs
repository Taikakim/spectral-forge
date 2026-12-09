//! Bark-band masking for the partial tracker (`Pruning::Masking`).
//!
//! Every detected peak spreads a simultaneous-masking skirt over the Bark scale: its mask
//! starts `MASK_OFFSET_DB` below the peak's level and falls `SLOPE_LOWER_DB_BARK` dB per Bark
//! toward lower frequencies and `SLOPE_UPPER_DB_BARK` dB per Bark toward higher ones (the
//! upward spread is the shallow one: a low masker hides what sits above it far more than the
//! reverse). Skirts add in power. A peak's signal-to-mask ratio (SMR) is its level minus the
//! mask the *other* peaks cast on it.
//!
//! Both skirts are exponentials in Bark, so the power sum is an exact two-pass recursive
//! filter over the peaks in ascending Bark order: O(P), one `exp2` per adjacent pair and
//! direction, no cutoff and no allocation (audio-thread safe).

/// A peak's mask starts this far below its level (dB).
pub const MASK_OFFSET_DB: f32 = 10.0;
/// Mask falloff toward lower frequencies (the target lies below the masker), dB per Bark.
pub const SLOPE_LOWER_DB_BARK: f32 = 27.0;
/// Mask falloff toward higher frequencies (the target lies above the masker), dB per Bark.
pub const SLOPE_UPPER_DB_BARK: f32 = 10.0;
/// `mask_db` value for a peak no other peak masks at all (and for any mask below -200 dB).
pub const MASK_NONE_DB: f32 = -200.0;

/// `log2(10)`: `10^x = 2^(x·LOG2_10)`.
const LOG2_10: f32 = 3.321_928_1;
/// Decay exponents in `exp2` units per Bark.
const UP_EXP2: f32 = SLOPE_UPPER_DB_BARK / 10.0 * LOG2_10;
const DOWN_EXP2: f32 = SLOPE_LOWER_DB_BARK / 10.0 * LOG2_10;
/// Masker powers (and running sums) below this are flushed to zero: it is 250 dB under full
/// scale, and keeps the recursion out of the denormal range.
const POWER_FLUSH: f32 = 1.0e-25;

/// Bark scale (Traunmüller): `26.81·f/(1960 + f) − 0.53`.
#[inline]
pub fn bark(f_hz: f32) -> f32 {
    26.81 * f_hz / (1960.0 + f_hz) - 0.53
}

/// Decay factor `2^(-e·d)` for a Bark distance `d ≥ 0`; exactly 0 once it is negligible.
#[inline]
fn decay(e: f32, d: f32) -> f32 {
    let x = e * d;
    if x > 100.0 { 0.0 } else { (-x).exp2() }
}

/// The recursion shared by `mask_power` and `mask_db`: `bark_at(i)` ascending, `pow_at(i)` the
/// masker power of peak i at zero distance; writes the power sum over the other peaks to `out`.
#[inline]
fn sweep(n: usize, bark_at: impl Fn(usize) -> f32, pow_at: impl Fn(usize) -> f32, out: &mut [f32]) {
    // Contributions from lower peaks (the target lies above them): shallow slope.
    let mut s = 0.0f32;
    for i in 0..n {
        if i > 0 {
            s = (s + pow_at(i - 1)) * decay(UP_EXP2, bark_at(i) - bark_at(i - 1));
            if s < POWER_FLUSH {
                s = 0.0;
            }
        }
        out[i] = s;
    }
    // Contributions from higher peaks (the target lies below them): steep slope.
    let mut s = 0.0f32;
    for i in (0..n.saturating_sub(1)).rev() {
        s = (s + pow_at(i + 1)) * decay(DOWN_EXP2, bark_at(i + 1) - bark_at(i));
        if s < POWER_FLUSH {
            s = 0.0;
        }
        out[i] += s;
    }
}

/// Mask power at each peak from all the other peaks.
///
/// `bark` must be ascending (equal values are fine). `pow[j]` is peak j's masker power at zero
/// distance, i.e. its level power already lowered by `MASK_OFFSET_DB`. On return `out[i]` is
/// `Σ_{j≠i} pow[j]·decay(|bark[i] − bark[j]|)`, with the upper or lower slope according to
/// whether peak i lies above or below j; `0.0` when there is no other peak.
/// Slices must have the same length. Never allocates.
pub fn mask_power(bark: &[f32], pow: &[f32], out: &mut [f32]) {
    let n = bark.len();
    debug_assert!(pow.len() == n && out.len() == n);
    debug_assert!(bark.windows(2).all(|w| w[0] <= w[1]), "peaks must be in ascending Bark order");
    sweep(n, |i| bark[i], |i| pow[i], out);
}

/// Mask level in dB at each peak, from all the OTHER peaks.
///
/// `peaks` are `(bark, level_dB)` in ascending Bark order; `out[i]` (`out.len() >= peaks.len()`)
/// is the mask level in dB at peak i, or `MASK_NONE_DB` (-200) when nothing masks it (a lone
/// peak, or every mask below -200 dB). Never allocates.
pub fn mask_db(peaks: &[(f32, f32)], out: &mut [f32]) {
    let n = peaks.len();
    debug_assert!(out.len() >= n);
    debug_assert!(peaks.windows(2).all(|w| w[0].0 <= w[1].0), "peaks must be in ascending Bark order");
    sweep(n, |i| peaks[i].0, |i| 10f32.powf((peaks[i].1 - MASK_OFFSET_DB) / 10.0), out);
    for o in out[..n].iter_mut() {
        *o = if *o > 1.0e-20 { 10.0 * o.log10() } else { MASK_NONE_DB };
    }
}
