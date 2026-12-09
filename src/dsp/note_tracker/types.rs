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

/// A note: a harmonic series followed over time (design §4.3). Filled by the linker (later task).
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
    /// Partial ids, index h-1 (0 = absent).
    pub members: [u32; 32],
    /// Averaged harmonic profile, dB rel. strongest.
    pub profile: [f32; 16],
    /// 0..1 from score and age.
    pub confidence: f32,
    /// Hops.
    pub age: u32,
    /// Born / Active / Coasting / Dying, reused.
    pub state: PartialState,
}
