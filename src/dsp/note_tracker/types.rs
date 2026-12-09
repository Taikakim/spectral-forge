//! Public data types for the note layer (analysis only: harmonic series of tracked partials).

use crate::dsp::partial_tracker::PartialState;

/// Maximum number of series (and later notes) per hop.
pub const MAX_NOTES: usize = 16;
/// Maximum number of harmonics a series (note) holds.
pub const MAX_NOTE_HARMONICS: usize = 32;
/// Length of a note's averaged harmonic profile (h = 1..=16).
pub const NOTE_PROFILE_LEN: usize = 16;

/// Series-finder tunables.
#[derive(Clone, Copy, Debug)]
pub struct NoteConfig {
    /// A partial matches harmonic h of f0 when within this many cents of `h * f0`.
    pub tol_cents: f32,
    /// Each partial proposes the candidate fundamentals `f / h` for h = 1..=this (clamped to 1..=8).
    pub max_subharmonic: u32,
    /// Lowest accepted fundamental in Hz.
    pub f0_min_hz: f32,
    /// Highest accepted fundamental in Hz.
    pub f0_max_hz: f32,
    /// A series needs at least this many matched harmonics, and at least this many of them
    /// unshared (partials not also used by a higher-scoring series).
    pub min_harmonics: u32,
    /// A series needs at least this many matched harmonics among h = 1..=4.
    pub min_low_harmonics: u32,
    /// Linking by pitch: a series may continue a note when its f0 is within this many cents of
    /// the note's Kalman-predicted f0.
    pub pitch_gate_cents: f32,
    /// Linking by timbre: largest mean absolute dB difference over the profile bins present in
    /// both the series and the note's average profile.
    pub timbre_max_db: f32,
    /// Time constant (s) of the note's one-pole average harmonic profile.
    pub profile_tau_s: f32,
    /// A series can only start a note when its power sum is within this many dB of the loudest
    /// series of the same hop. Keeps the low-level series that the partial tracker's glide smear
    /// builds out of short-lived partials (about -28 dB in the portamento test) from becoming
    /// notes; existing notes are not affected.
    pub birth_range_db: f32,
    /// Hops an unmatched note coasts on its Kalman prediction before it starts dying.
    pub coast_hops: u32,
    /// Hops a dying note is still reported (state `Dying`) before it is removed.
    pub fade_hops: u32,
    /// The series finder runs on every `finder_every`-th hop (the first hop after a reset
    /// included); on the hops in between the notes coast on their Kalman prediction, see
    /// `NoteTracker::process_hop`. 1 = every hop. 0 is treated as 1.
    pub finder_every: u32,
}

impl Default for NoteConfig {
    fn default() -> Self {
        Self {
            tol_cents: 30.0,
            max_subharmonic: 4,
            f0_min_hz: 30.0,
            f0_max_hz: 5000.0,
            min_harmonics: 3,
            min_low_harmonics: 2,
            pitch_gate_cents: 150.0,
            timbre_max_db: 9.0,
            birth_range_db: 24.0,
            profile_tau_s: 0.5,
            coast_hops: 2,
            fade_hops: 2,
            finder_every: 2,
        }
    }
}

/// One harmonic series found in a single hop's partials (no history).
#[derive(Clone, Copy, Debug)]
pub struct Series {
    /// Fundamental in Hz (refined from the matched members; need not be a present partial).
    pub f0_hz: f32,
    /// Score, see `series.rs` (higher is better; may be negative).
    pub score: f32,
    /// Number of matched harmonics.
    pub count: u8,
    /// Index into the hop's partial slice **plus one** at harmonic h (index `h - 1`); 0 = absent.
    pub members: [u32; MAX_NOTE_HARMONICS],
    /// Bit `h - 1` is set when the member at harmonic h is also used by another series.
    pub shared: u32,
}

impl Series {
    pub const EMPTY: Series = Series {
        f0_hz: 0.0,
        score: 0.0,
        count: 0,
        members: [0; MAX_NOTE_HARMONICS],
        shared: 0,
    };
}

/// Value of an absent harmonic in a note profile (finite on purpose: output must never hold NaN).
/// Real profile bins are dB relative to the strongest harmonic, clamped to `[-120, 0]`.
pub const PROFILE_ABSENT_DB: f32 = -200.0;

/// A note: a harmonic series followed over time (design §4.3), produced by `NoteTracker`.
#[derive(Clone, Copy, Debug)]
pub struct Note {
    /// Stable for the note's life, per channel.
    pub id: u32,
    /// Smoothed by the note's Kalman filter.
    pub f0_hz: f32,
    /// Power sum of member partials, dBFS.
    pub level_db: f32,
    /// Matched harmonics this hop.
    pub harmonic_count: u8,
    /// Partial ids **plus one** (`Partial::id + 1`), index h-1; 0 = absent. The plus one is
    /// needed because the partial tracker's ids start at 0. Kept (not zeroed) while the note
    /// coasts, so the overlay can still find the partials it last used.
    pub members: [u32; MAX_NOTE_HARMONICS],
    /// Averaged harmonic profile for h = 1..=16, dB relative to the strongest harmonic;
    /// `PROFILE_ABSENT_DB` (finite) for a harmonic never seen.
    pub profile: [f32; NOTE_PROFILE_LEN],
    /// 0..1 from score and age.
    pub confidence: f32,
    /// Hops.
    pub age: u32,
    /// Born / Active / Coasting / Dying, reused.
    pub state: PartialState,
}

impl Note {
    pub const EMPTY: Note = Note {
        id: 0,
        f0_hz: 0.0,
        level_db: -120.0,
        harmonic_count: 0,
        members: [0; MAX_NOTE_HARMONICS],
        profile: [PROFILE_ABSENT_DB; NOTE_PROFILE_LEN],
        confidence: 0.0,
        age: 0,
        state: PartialState::Born,
    };
}
