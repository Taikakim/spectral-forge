//! Harmony read-outs from the note memory (note-aurora design §5.6 onwards).
//!
//! GUI-side, pure and egui-free: the key estimate and the chord label (ranked readings,
//! stabiliser, missing-tone placement). Nothing here touches the audio thread.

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

// ---------------------------------------------------------------------------------------------
// Chord readings
// ---------------------------------------------------------------------------------------------

/// Minimum `NoteMemory::sounding` strength for a pitch class to take part in a chord reading.
pub const CHORD_MIN_STRENGTH: f32 = 0.15;
/// Seconds the same best chord must lead before the shown label switches to it (or clears).
pub const CHORD_DWELL_S: f32 = 0.3;
/// Lowest score a reading may have to be listed.
pub const CHORD_SCORE_FLOOR: f32 = 0.5;

/// Penalty weight of a missing chord tone relative to the credit of a present one.
const MISSING_WEIGHT: f32 = 0.6;
/// Added to a reading whose root is the sounding bass pitch class.
const BASS_ROOT_BONUS: f32 = 0.1;
/// More sounding pitch classes than this is a cluster, not a chord.
const MAX_CHORD_CLASSES: usize = 8;
/// If the two best readings score within this of each other the result is "unsure" (empty): an
/// exact or near tie is not evidence for either chord.
pub const TIE_MARGIN: f32 = 0.03;
/// Qualities other than `Maj` and `Min` need at least this many chord tones actually sounding.
const MIN_PRESENT_TONES_OTHER: usize = 3;
/// Slack on the dwell comparison so that 3 x 0.1 s (f32) still reaches 0.3 s.
const DWELL_EPS: f32 = 1e-4;

/// Chord quality; the template set is deliberately small (triads, suspensions, three sevenths).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Maj,
    Min,
    Dim,
    Aug,
    Sus2,
    Sus4,
    Maj7,
    Min7,
    Dom7,
}

/// All qualities, in tie-break order (earlier wins an exact score tie).
const QUALITIES: [Quality; 9] = [
    Quality::Maj,
    Quality::Min,
    Quality::Dim,
    Quality::Aug,
    Quality::Sus2,
    Quality::Sus4,
    Quality::Maj7,
    Quality::Min7,
    Quality::Dom7,
];

impl Quality {
    /// Name suffix after the root: `""`, `"m"`, `"dim"`, `"aug"`, `"sus2"`, `"sus4"`, `"maj7"`,
    /// `"m7"`, `"7"`.
    pub fn suffix(self) -> &'static str {
        match self {
            Quality::Maj => "",
            Quality::Min => "m",
            Quality::Dim => "dim",
            Quality::Aug => "aug",
            Quality::Sus2 => "sus2",
            Quality::Sus4 => "sus4",
            Quality::Maj7 => "maj7",
            Quality::Min7 => "m7",
            Quality::Dom7 => "7",
        }
    }

    /// Semitones above the root, root included.
    pub fn intervals(self) -> &'static [u8] {
        match self {
            Quality::Maj => &[0, 4, 7],
            Quality::Min => &[0, 3, 7],
            Quality::Dim => &[0, 3, 6],
            Quality::Aug => &[0, 4, 8],
            Quality::Sus2 => &[0, 2, 7],
            Quality::Sus4 => &[0, 5, 7],
            Quality::Maj7 => &[0, 4, 7, 11],
            Quality::Min7 => &[0, 3, 7, 10],
            Quality::Dom7 => &[0, 4, 7, 10],
        }
    }
}

/// One scored chord hypothesis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChordReading {
    /// Root pitch class, C = 0.
    pub root_pc: u8,
    pub quality: Quality,
    /// Pitch class of the sounding bass as given to [`rank_chords`] (not necessarily a chord tone).
    pub bass_pc: Option<u8>,
    /// See [`rank_chords`] for the formula.
    pub score: f32,
}

impl ChordReading {
    /// The bass pitch class when it is a chord tone other than the root (the slash bass shown in
    /// [`name`](Self::name)), else `None`.
    pub fn slash_pc(&self) -> Option<u8> {
        let b = self.bass_pc? % 12;
        (b != self.root_pc % 12 && self.tone_pcs()[b as usize]).then_some(b)
    }

    /// `"Am7"`, `"C"`, and `"Am7/C"` when the bass is a chord tone other than the root.
    pub fn name(&self) -> String {
        let mut s = format!("{}{}", PC_NAMES[(self.root_pc % 12) as usize], self.quality.suffix());
        if let Some(b) = self.slash_pc() {
            s.push('/');
            s.push_str(PC_NAMES[b as usize]);
        }
        s
    }

    /// Which pitch classes (C = 0) belong to the chord.
    pub fn tone_pcs(&self) -> [bool; 12] {
        let mut out = [false; 12];
        for &i in self.quality.intervals() {
            out[((self.root_pc as usize % 12) + i as usize) % 12] = true;
        }
        out
    }
}

/// Up to three readings, best first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChordReadings {
    pub list: [Option<ChordReading>; 3],
}

impl ChordReadings {
    pub fn best(&self) -> Option<&ChordReading> {
        self.list[0].as_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.list[0].is_none()
    }
}

/// Rank chord hypotheses (12 roots x the 9 [`Quality`] templates) for per-class strengths.
///
/// With `u = strengths / max(strengths)` (so only relative level matters), `T` the chord tones
/// and `k = |T|`:
///
/// ```text
/// score = mean_T(u)                      // strength-weighted share of chord tones present
///       - 0.6 * mean_T(1 - u)            // missing tones, weighted by 1/k
///       - sum_{not T}(u) / sum(u)        // share of sounding strength the chord does not explain
///       + 0.1 if root == bass
/// ```
///
/// The first two terms reduce to `1.6 * mean_T(u) - 0.6`, so a chord with all its tones sounding
/// scores 1 minus its unexplained share; a missing tone costs `0.6 / k`. Consequences: a bare
/// dyad reads as a chord only when its root is the bass (0.667 - 0.2 + 0.1 for a C-E major
/// third), and an added weak tone lowers the score a little without removing the reading.
///
/// Readings below [`CHORD_SCORE_FLOOR`] are dropped and the best three kept, best first (a score
/// tie keeps the (root, quality) enumeration order). Two rules keep it from guessing:
///
/// 1. A reading whose chord has fewer than three sounding tones is allowed only for
///    `Quality::Maj` and `Quality::Min`; dim, aug, sus2, sus4 and the sevenths need three.
/// 2. If the two best readings score within [`TIE_MARGIN`] of each other the result is empty
///    (unsure shows nothing rather than a wrong chord): a bare power chord C-G is a tie between
///    C and Cm, so it shows nothing.
///
/// Returns none for fewer than two or more than
/// eight sounding pitch classes (classes with positive strength), and for non-finite input.
/// Callers pass strengths already thresholded by [`CHORD_MIN_STRENGTH`].
pub fn rank_chords(strengths: &[f32; 12], bass_pc: Option<u8>) -> ChordReadings {
    if strengths.iter().any(|v| !v.is_finite()) {
        return ChordReadings::default();
    }
    let sounding = strengths.iter().filter(|&&v| v > 0.0).count();
    if sounding < 2 || sounding > MAX_CHORD_CLASSES {
        return ChordReadings::default();
    }
    let max = strengths.iter().cloned().fold(0.0f32, f32::max);
    let mut u = [0.0f32; 12];
    for (o, &v) in u.iter_mut().zip(strengths.iter()) {
        *o = (v / max).max(0.0);
    }
    let total: f32 = u.iter().sum();
    let bass = bass_pc.map(|b| b % 12);

    let mut top: [Option<ChordReading>; 3] = [None; 3];
    for root in 0..12u8 {
        for &quality in QUALITIES.iter() {
            let mut reading = ChordReading { root_pc: root, quality, bass_pc: bass, score: 0.0 };
            let tones = reading.tone_pcs();
            let k = quality.intervals().len() as f32;
            let mut in_chord = 0.0f32;
            let mut present = 0usize;
            for pc in 0..12 {
                if tones[pc] {
                    in_chord += u[pc];
                    if u[pc] > 0.0 {
                        present += 1;
                    }
                }
            }
            if present < MIN_PRESENT_TONES_OTHER
                && !matches!(quality, Quality::Maj | Quality::Min)
            {
                continue;
            }
            let mean_present = in_chord / k;
            let mean_missing = (k - in_chord) / k;
            let unexplained = (total - in_chord) / total;
            let mut score = mean_present - MISSING_WEIGHT * mean_missing - unexplained;
            if bass == Some(root) {
                score += BASS_ROOT_BONUS;
            }
            if !(score >= CHORD_SCORE_FLOOR) {
                continue;
            }
            reading.score = score;
            // Insert into the sorted top three; strict `>` keeps enumeration order on ties.
            let mut slot = 3;
            for (i, t) in top.iter().enumerate() {
                if t.map_or(true, |t| score > t.score) {
                    slot = i;
                    break;
                }
            }
            if slot < 3 {
                for i in (slot + 1..3).rev() {
                    top[i] = top[i - 1];
                }
                top[slot] = Some(reading);
            }
        }
    }
    if let (Some(a), Some(b)) = (top[0], top[1]) {
        if a.score - b.score < TIE_MARGIN {
            return ChordReadings::default();
        }
    }
    ChordReadings { list: top }
}

/// What the stabiliser dwells on: the best chord's root, quality and slash bass.
type ChordKey = Option<(u8, Quality, Option<u8>)>;

fn key_of(r: &ChordReadings) -> ChordKey {
    r.best().map(|c| (c.root_pc, c.quality, c.slash_pc()))
}

/// Debounces the chord label: the shown readings switch to a new best `(root_pc, quality)` only
/// after it has led for [`CHORD_DWELL_S`] in a row; an empty candidate clears them after the same
/// dwell. The dwell key is the best chord's `(root_pc, quality, slash bass)`, so an inversion
/// change is debounced like a chord change. While the key is unchanged the shown readings
/// follow the newest candidate (scores and alternatives refresh without a dwell).
#[derive(Clone, Debug, Default)]
pub struct ChordStabilizer {
    shown: ChordReadings,
    /// Best chord (or `Some(None)` for "empty") currently leading, and for how long.
    pending: Option<ChordKey>,
    pending_s: f32,
}

impl ChordStabilizer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Feed one frame (`dt_s` since the previous call; non-finite or negative counts as 0) and
    /// return the readings to show.
    pub fn update(&mut self, dt_s: f32, candidate: &ChordReadings) -> &ChordReadings {
        let dt = if dt_s.is_finite() && dt_s > 0.0 { dt_s } else { 0.0 };
        let key = key_of(candidate);
        if key == key_of(&self.shown) {
            self.shown = *candidate;
            self.pending = None;
            self.pending_s = 0.0;
            return &self.shown;
        }
        if self.pending == Some(key) {
            self.pending_s += dt;
        } else {
            self.pending = Some(key);
            self.pending_s = dt;
        }
        if self.pending_s + DWELL_EPS >= CHORD_DWELL_S {
            self.shown = *candidate;
            self.pending = None;
            self.pending_s = 0.0;
        }
        &self.shown
    }
}

/// Where to draw the chord tones that are not sounding: for each chord pitch class with no
/// sounding midi note, `(pc, midi)` of the octave nearest the sounding chord notes. If some octave
/// lies inside `[lowest, highest]` of `sounding_midis` the one nearest the centre of that span
/// is used (the lower on a tie); otherwise the nearest octave above or below the span (distance to
/// the nearer span end, the upper on a tie). Sorted by midi; empty when nothing sounds.
pub fn missing_tones(reading: &ChordReading, sounding_midis: &[i32]) -> Vec<(u8, i32)> {
    let (Some(&lo), Some(&hi)) = (sounding_midis.iter().min(), sounding_midis.iter().max()) else {
        return Vec::new();
    };
    let mut present = [false; 12];
    for &m in sounding_midis {
        present[m.rem_euclid(12) as usize] = true;
    }
    let centre2 = lo + hi; // twice the centre, to stay in integers
    let mut out = Vec::new();
    for (pc, &is_tone) in reading.tone_pcs().iter().enumerate() {
        if !is_tone || present[pc] {
            continue;
        }
        let pc_i = pc as i32;
        // First midi >= lo with this pitch class.
        let first = lo + (pc_i - lo).rem_euclid(12);
        let midi = if first <= hi {
            let mut best = first;
            let mut m = first;
            while m <= hi {
                if (2 * m - centre2).abs() < (2 * best - centre2).abs() {
                    best = m;
                }
                m += 12;
            }
            best
        } else {
            let above = first; // > hi, the nearest octave above the span
            let below = first - 12; // < lo
            if (above - hi) <= (lo - below) {
                above
            } else {
                below
            }
        };
        out.push((pc as u8, midi));
    }
    out.sort_by_key(|&(_, m)| m);
    out
}
