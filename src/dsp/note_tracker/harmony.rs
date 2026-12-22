//! Harmony read-outs from the note memory (note-aurora design §5.6 onwards).
//!
//! GUI-side, pure and egui-free: the key readout (note set, centre, mode) and the chord label
//! (ranked readings, stabiliser, missing-tone placement). Nothing here touches the audio thread.

/// Histogram sum (seconds-weighted evidence) below which the key is "—".
pub const KEY_MIN_EVIDENCE: f32 = 1.0;
/// Best-minus-second-best Krumhansl-Kessler correlation below which the centre fallback is unsure
/// (the key is "—" unless a centre is already held).
pub const KEY_MIN_CONFIDENCE: f32 = 0.05;
/// A pitch class is in the note set when its share of the (slow) key histogram is at least this:
/// a rare deciding note such as a C# at about 2 % counts, stray 1 % noise does not. On a busy mix
/// spurious tracker series can add stray pitch classes above it, which keeps the mode undecided.
pub const SET_MIN_SHARE: f32 = 0.015;
/// The centre is the pitch class with the largest bass-weighted weight when it leads the
/// runner-up by at least this factor; otherwise the tonic of the best Krumhansl-Kessler key.
pub const CENTRE_LEAD: f32 = 1.25;
/// [`KeyTracker`] replaces the held centre only when a challenger's weight exceeds the held
/// centre's by this factor.
pub const CENTRE_SWITCH: f32 = 1.2;
/// When several modes fit the note set, quieter pitch classes (below [`SET_MIN_SHARE`]) may still
/// break the tie: the mode that leaves clearly the least histogram weight (at least this share of
/// the total) outside its scale wins.
pub const TIEBREAK_MIN_SHARE: f32 = 0.002;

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
// Key readout: note set, centre, mode
// ---------------------------------------------------------------------------------------------

/// The seven diatonic modes, in the order of `KeyReading::candidates` bits (bit `mode as u8`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Ionian,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Aeolian,
    Locrian,
}

impl Mode {
    pub const ALL: [Mode; 7] = [
        Mode::Ionian,
        Mode::Dorian,
        Mode::Phrygian,
        Mode::Lydian,
        Mode::Mixolydian,
        Mode::Aeolian,
        Mode::Locrian,
    ];

    /// Scale as semitone offsets above the centre.
    pub fn offsets(self) -> [u8; 7] {
        match self {
            Mode::Ionian => [0, 2, 4, 5, 7, 9, 11],
            Mode::Dorian => [0, 2, 3, 5, 7, 9, 10],
            Mode::Phrygian => [0, 1, 3, 5, 7, 8, 10],
            Mode::Lydian => [0, 2, 4, 6, 7, 9, 11],
            Mode::Mixolydian => [0, 2, 4, 5, 7, 9, 10],
            Mode::Aeolian => [0, 2, 3, 5, 7, 8, 10],
            Mode::Locrian => [0, 1, 3, 5, 6, 8, 10],
        }
    }

    /// Semitones from the mode's parent major tonic up to the centre (Ionian 0, Dorian 2, ...).
    fn above_parent(self) -> u8 {
        match self {
            Mode::Ionian => 0,
            Mode::Dorian => 2,
            Mode::Phrygian => 4,
            Mode::Lydian => 5,
            Mode::Mixolydian => 7,
            Mode::Aeolian => 9,
            Mode::Locrian => 11,
        }
    }

    /// `"Dorian"`, ... (the readout says `major` / `minor` for Ionian / Aeolian instead).
    pub fn name(self) -> &'static str {
        match self {
            Mode::Ionian => "Ionian",
            Mode::Dorian => "Dorian",
            Mode::Phrygian => "Phrygian",
            Mode::Lydian => "Lydian",
            Mode::Mixolydian => "Mixolydian",
            Mode::Aeolian => "Aeolian",
            Mode::Locrian => "Locrian",
        }
    }

    /// Scale as a bitmask over pitch classes relative to the centre.
    fn mask(self) -> u16 {
        self.offsets().iter().fold(0u16, |m, &o| m | 1 << o)
    }

    /// Locrian is never offered as a candidate: its tonic chord is diminished, a piece centred on
    /// it is far rarer than one whose notes merely fit it, and a set that fits Locrian also fits
    /// a minor mode with a missing fifth. It stays a mode for naming and explanations.
    fn offered(self) -> bool {
        self != Mode::Locrian
    }
}

/// The key readout: a centre, a mode, and how sure the mode is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyReading {
    /// Centre (tonic) pitch class, C = 0.
    pub tonic_pc: u8,
    /// The mode when `decided`; `Ionian` or `Aeolian` (shown as major / minor, by the third) when not.
    pub mode: Mode,
    /// Exactly one mode fits the notes heard (or one fits them best, see [`TIEBREAK_MIN_SHARE`]).
    pub decided: bool,
    /// Bit `m as u8` set for every mode whose scale contains every pitch class of the note set.
    pub candidates: u8,
    /// How clearly the centre leads the other pitch classes of the centre histogram, 0..1.
    pub confidence: f32,
}

impl KeyReading {
    /// `"C Phrygian"`, `"C minor"` (Aeolian), `"C# major"` (Ionian); sharps, no flats.
    pub fn name(&self) -> String {
        let tonic = PC_NAMES[(self.tonic_pc % 12) as usize];
        match self.mode {
            Mode::Ionian => format!("{tonic} major"),
            Mode::Aeolian => format!("{tonic} minor"),
            m => format!("{tonic} {}", m.name()),
        }
    }

    /// Pitch class of the major key with the same notes (Ionian 0, Dorian 2, Phrygian 4, Lydian 5,
    /// Mixolydian 7, Aeolian 9, Locrian 11 semitones below the centre).
    pub fn parent_major_pc(&self) -> u8 {
        ((self.tonic_pc % 12) + 12 - self.mode.above_parent()) % 12
    }

    /// One short paragraph for the hover: why this reading, what it shares its notes with, and for
    /// an undecided one which notes would settle it. `*_window_s` are the key and centre windows.
    pub fn explain(&self, set_window_s: f32, centre_window_s: f32) -> String {
        let name = self.name();
        let (set_s, centre_s) = (fmt_seconds(set_window_s), fmt_seconds(centre_window_s));
        let tonic = PC_NAMES[(self.tonic_pc % 12) as usize];
        let count = self.candidates.count_ones();
        if self.decided {
            let same = if self.mode == Mode::Ionian {
                String::new()
            } else {
                format!(" same notes as {} major,", PC_NAMES[self.parent_major_pc() as usize])
            };
            let lead = if count > 1 {
                let rest = self.candidates & !(1 << self.mode as u8);
                let others = if rest.count_ones() > 2 { "other modes".to_string() } else { join_modes(rest) };
                format!("fits the notes of the last {set_s} s best, quiet ones included ({others} fit the main ones too);")
            } else {
                format!("the notes of the last {set_s} s fit only this mode;")
            };
            return format!("{name}: {lead}{same} centred on {tonic} (the low note played most over the last {centre_s} s).");
        }
        if count < 2 {
            return format!("{name}: no single mode fits every note heard so far, so only major or minor is shown.");
        }
        let verb = if count == 2 { "both" } else { "all" };
        let modes = join_modes(self.candidates);
        // Pitch classes in some candidate scale but not in all of them would decide.
        let (mut union, mut inter) = (0u16, 0x0FFFu16);
        for m in Mode::ALL {
            if self.candidates & (1 << m as u8) != 0 {
                union |= m.mask();
                inter &= m.mask();
            }
        }
        let mut notes = String::new();
        let mut n = 0;
        for off in 1..12u8 {
            if n == 4 {
                break;
            }
            if (union & !inter) & (1 << off) != 0 {
                let pc = (self.tonic_pc % 12 + off) % 12;
                let name = PC_NAMES[pc as usize];
                let article = if matches!(name.as_bytes()[0], b'A' | b'E' | b'F') { "an" } else { "a" };
                if n > 0 {
                    notes.push_str(", ");
                }
                notes.push_str(article);
                notes.push(' ');
                notes.push_str(name);
                n += 1;
            }
        }
        format!("{name}: {modes} {verb} fit the notes heard so far; {notes} would settle it")
    }
}

/// `"60"` for 60.0, `"0.5"` below 10.
fn fmt_seconds(v: f32) -> String {
    if v >= 10.0 { format!("{:.0}", v) } else { format!("{:.1}", v) }
}

/// `"Dorian"`, `"Dorian and Aeolian"`, `"Dorian, Phrygian and Aeolian"` for the modes in `mask`.
fn join_modes(mask: u8) -> String {
    let names: Vec<&str> = Mode::ALL.iter().filter(|m| mask & (1 << **m as u8) != 0).map(|m| m.name()).collect();
    match names.len() {
        0 => String::new(),
        1 => names[0].to_string(),
        n => format!("{} and {}", names[..n - 1].join(", "), names[n - 1]),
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

/// Mean and sum of squared deviations of `hist`, `None` when it is flat (no variance to correlate;
/// a relative test, robust to rounding) or has a non-finite value.
fn hist_stats(hist: &[f32; 12]) -> Option<(f32, f32)> {
    if hist.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let sum: f32 = hist.iter().sum();
    let mean = sum / 12.0;
    let ss: f32 = hist.iter().map(|v| (v - mean) * (v - mean)).sum();
    (ss > 1e-9 * sum * sum).then_some((mean, ss))
}

/// How clearly `pc` leads the other classes of `hist`: `(w - best other) / w`, clamped to 0..1.
fn centre_margin(hist: &[f32; 12], pc: u8) -> f32 {
    let w = hist[(pc % 12) as usize];
    if !(w > 0.0) {
        return 0.0;
    }
    let other = hist.iter().enumerate().filter(|(i, _)| *i != (pc % 12) as usize).map(|(_, &v)| v).fold(0.0f32, f32::max);
    ((w - other) / w).clamp(0.0, 1.0)
}

/// The centre of a bass-weighted pitch-class histogram and its confidence (0..1): the heaviest
/// pitch class when it leads the runner-up by at least [`CENTRE_LEAD`], otherwise the tonic of the
/// best Krumhansl-Kessler key of the histogram (`None` when that is flat or leads its runner-up
/// by less than [`KEY_MIN_CONFIDENCE`]). `None` too for non-finite or empty input.
pub fn estimate_centre(centre_hist: &[f32; 12]) -> Option<(u8, f32)> {
    if centre_hist.iter().any(|v| !v.is_finite()) || !(centre_hist.iter().sum::<f32>() > 0.0) {
        return None;
    }
    let (mut top, mut top_pc, mut second) = (0.0f32, 0usize, 0.0f32);
    for (pc, &w) in centre_hist.iter().enumerate() {
        if w > top {
            second = top;
            top = w;
            top_pc = pc;
        } else if w > second {
            second = w;
        }
    }
    if top >= second * CENTRE_LEAD {
        return Some((top_pc as u8, centre_margin(centre_hist, top_pc as u8)));
    }
    let (mean, ss) = hist_stats(centre_hist)?;
    let mut best = (f32::NEG_INFINITY, 0u8);
    let mut second = f32::NEG_INFINITY;
    for profile in [&KK_MAJOR, &KK_MINOR] {
        for tonic in 0..12 {
            let r = key_correlation(centre_hist, mean, ss, profile, tonic);
            if !r.is_finite() {
                return None;
            }
            if r > best.0 {
                second = best.0;
                best = (r, tonic as u8);
            } else if r > second {
                second = r;
            }
        }
    }
    if best.0 - second < KEY_MIN_CONFIDENCE {
        return None;
    }
    Some((best.1, centre_margin(centre_hist, best.1)))
}

/// The mode of `set_hist` (the slow key histogram) around `centre_pc`; `None` below
/// [`KEY_MIN_EVIDENCE`] or for non-finite input.
///
/// The note set is every pitch class whose share of the histogram is at least [`SET_MIN_SHARE`].
/// The candidates are the modes (Locrian excepted) whose scale contains the whole set. One
/// candidate decides the mode. Several candidates are told apart by the quieter notes if one
/// leaves clearly less weight outside its scale ([`TIEBREAK_MIN_SHARE`]); otherwise, and with no
/// candidate at all, the reading is undecided: major or minor by the third (the set holds the
/// minor third and not the major one, or the reverse), else by the better Krumhansl-Kessler class
/// of `centre_hist`.
pub fn read_mode(set_hist: &[f32; 12], centre_hist: &[f32; 12], centre_pc: u8, confidence: f32) -> Option<KeyReading> {
    if set_hist.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let total: f32 = set_hist.iter().sum();
    if total < KEY_MIN_EVIDENCE {
        return None;
    }
    let tonic = centre_pc % 12;
    let mut set = 0u16; // pitch classes of the note set, relative to the centre
    for (pc, &w) in set_hist.iter().enumerate() {
        if w >= SET_MIN_SHARE * total && w > 0.0 {
            set |= 1 << ((pc as u8 + 12 - tonic) % 12);
        }
    }
    let mut candidates = 0u8;
    for m in Mode::ALL {
        if m.offered() && set & !m.mask() == 0 {
            candidates |= 1 << m as u8;
        }
    }
    let reading = |mode, decided| KeyReading { tonic_pc: tonic, mode, decided, candidates, confidence };
    match candidates.count_ones() {
        1 => return Some(reading(Mode::ALL[candidates.trailing_zeros() as usize], true)),
        n if n > 1 => {
            // Weight outside each candidate's scale, over the whole histogram.
            let outside = |m: Mode| -> f32 {
                set_hist
                    .iter()
                    .enumerate()
                    .filter(|(pc, _)| m.mask() & (1 << ((*pc as u8 + 12 - tonic) % 12)) == 0)
                    .map(|(_, &w)| w)
                    .sum()
            };
            let mut best = (f32::INFINITY, Mode::Ionian);
            let mut second = f32::INFINITY;
            for m in Mode::ALL.iter().filter(|m| candidates & (1 << **m as u8) != 0) {
                let o = outside(*m);
                if o < best.0 {
                    second = best.0;
                    best = (o, *m);
                } else if o < second {
                    second = o;
                }
            }
            if second - best.0 > TIEBREAK_MIN_SHARE * total {
                return Some(reading(best.1, true));
            }
        }
        _ => {}
    }
    let minor3 = set & (1 << 3) != 0;
    let major3 = set & (1 << 4) != 0;
    let minor = match (minor3, major3) {
        (true, false) => true,
        (false, true) => false,
        _ => match hist_stats(centre_hist) {
            Some((mean, ss)) => {
                let major = key_correlation(centre_hist, mean, ss, &KK_MAJOR, tonic as usize);
                let minor = key_correlation(centre_hist, mean, ss, &KK_MINOR, tonic as usize);
                minor > major
            }
            None => false,
        },
    };
    Some(reading(if minor { Mode::Aeolian } else { Mode::Ionian }, false))
}

/// `true` when `h` can serve as a centre histogram: finite, with some weight.
fn usable(h: &[f32; 12]) -> bool {
    h.iter().all(|v| v.is_finite()) && h.iter().sum::<f32>() > 0.0
}

/// The key reading of a note set and a centre histogram without hysteresis (see [`KeyTracker`]
/// for the stateful one): the centre by [`estimate_centre`], the mode by [`read_mode`]. An empty
/// or non-finite `centre_hist` falls back to `set_hist`. `None` below [`KEY_MIN_EVIDENCE`], for
/// non-finite input, a flat histogram, or an unsure centre.
pub fn read_key(set_hist: &[f32; 12], centre_hist: &[f32; 12]) -> Option<KeyReading> {
    let centre = if usable(centre_hist) { centre_hist } else { set_hist };
    let (pc, confidence) = estimate_centre(centre)?;
    read_mode(set_hist, centre, pc, confidence)
}

/// Stateful key reading: [`read_key`] with hysteresis on the centre, so it does not flicker. The
/// held centre is replaced only when the challenger's weight in the centre histogram exceeds the
/// held centre's by [`CENTRE_SWITCH`].
#[derive(Clone, Debug, Default)]
pub struct KeyTracker {
    held: Option<u8>,
}

impl KeyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.held = None;
    }

    /// Reads the key of the histograms (as for [`read_key`]) around the held centre.
    pub fn update(&mut self, set_hist: &[f32; 12], centre_hist: &[f32; 12]) -> Option<KeyReading> {
        let centre = if usable(centre_hist) { centre_hist } else { set_hist };
        let pc = match (self.held, estimate_centre(centre)) {
            (None, None) => None,
            (None, Some((c, _))) => Some(c),
            (Some(h), None) => Some(h),
            (Some(h), Some((c, _))) => {
                if c != h && centre[c as usize] > centre[h as usize] * CENTRE_SWITCH {
                    Some(c)
                } else {
                    Some(h)
                }
            }
        };
        self.held = pc;
        let pc = pc?;
        let reading = read_mode(set_hist, centre, pc, centre_margin(centre, pc));
        if reading.is_none() {
            self.held = None;
        }
        reading
    }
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
