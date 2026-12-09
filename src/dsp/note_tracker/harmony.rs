//! Harmony read-outs from the note memory (note-aurora design §5.6 onwards).
//!
//! GUI-side, pure and egui-free: the key estimate lives here, the chord label joins it in the
//! same file. Nothing here touches the audio thread.

/// Histogram sum (seconds-weighted evidence) below which the key is "—".
pub const KEY_MIN_EVIDENCE: f32 = 1.0;
/// Best-minus-second-best correlation below which the key is "—".
pub const KEY_MIN_CONFIDENCE: f32 = 0.05;

/// Krumhansl-Kessler major key profile, tonic first.
const KK_MAJOR: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
/// Krumhansl-Kessler minor key profile, tonic first.
const KK_MINOR: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Pitch-class names, sharps only, C = 0.
const PC_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

// ---------------------------------------------------------------------------------------------
// Key estimate
// ---------------------------------------------------------------------------------------------

/// Best-matching key of a pitch-class histogram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyGuess {
    /// Tonic pitch class, C = 0.
    pub tonic_pc: u8,
    pub minor: bool,
    /// Best correlation minus the second best over the other 23 keys.
    pub confidence: f32,
}

impl KeyGuess {
    /// `"A minor"`, `"C major"`, `"C# major"` (sharps, no flats).
    pub fn name(&self) -> String {
        format!(
            "{} {}",
            PC_NAMES[(self.tonic_pc % 12) as usize],
            if self.minor { "minor" } else { "major" }
        )
    }
}

/// Pearson correlation of `hist` with `profile` rotated to start at `tonic`.
/// `hist_mean` and `hist_ss` (sum of squared deviations) are precomputed by the caller.
fn key_correlation(hist: &[f32; 12], hist_mean: f32, hist_ss: f32, profile: &[f32; 12], tonic: usize) -> f32 {
    let pmean = profile.iter().sum::<f32>() / 12.0;
    let mut cross = 0.0f32;
    let mut pss = 0.0f32;
    for pc in 0..12 {
        let p = profile[(pc + 12 - tonic) % 12] - pmean;
        cross += (hist[pc] - hist_mean) * p;
        pss += p * p;
    }
    cross / (hist_ss * pss).sqrt()
}

/// Estimate the key of a pitch-class histogram (index = pitch class, C = 0) by Pearson
/// correlation with the Krumhansl-Kessler profiles in all 24 rotations.
///
/// `None` when the histogram sums to less than [`KEY_MIN_EVIDENCE`], when it is flat or
/// non-finite, or when the winner leads the runner-up by less than [`KEY_MIN_CONFIDENCE`].
pub fn estimate_key(hist: &[f32; 12]) -> Option<KeyGuess> {
    if hist.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let sum: f32 = hist.iter().sum();
    if sum < KEY_MIN_EVIDENCE {
        return None;
    }
    let mean = sum / 12.0;
    let ss: f32 = hist.iter().map(|v| (v - mean) * (v - mean)).sum();
    // Flat histogram: no variance to correlate (relative test, robust to rounding).
    if !(ss > 1e-9 * sum * sum) {
        return None;
    }

    let mut best = (f32::NEG_INFINITY, 0u8, false);
    let mut second = f32::NEG_INFINITY;
    for minor in [false, true] {
        let profile = if minor { &KK_MINOR } else { &KK_MAJOR };
        for tonic in 0..12 {
            let r = key_correlation(hist, mean, ss, profile, tonic);
            if !r.is_finite() {
                return None;
            }
            if r > best.0 {
                second = best.0;
                best = (r, tonic as u8, minor);
            } else if r > second {
                second = r;
            }
        }
    }
    let confidence = best.0 - second;
    if confidence < KEY_MIN_CONFIDENCE {
        return None;
    }
    Some(KeyGuess { tonic_pc: best.1, minor: best.2, confidence })
}
