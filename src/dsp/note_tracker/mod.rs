//! Note layer on top of the causal partial tracker: groups tracked partials into harmonic series.
//! Analysis only (no separation, resynthesis or editing; design §8).

pub mod harmony;
pub mod memory;
pub mod sc_ring;
pub mod series;
pub mod tracker;
pub mod types;

pub use harmony::{
    estimate_centre, missing_tones, rank_chords, read_key, read_mode, ChordReading, ChordReadings, ChordStabilizer,
    KeyReading, KeyTracker, Mode, Quality,
};
pub use memory::{evidence_weight, MemoryTaus, NoteMemory};
pub use sc_ring::ScNoteRing;
pub use series::SeriesFinder;
pub use tracker::NoteTracker;
pub use types::{
    Note, NoteConfig, Series, MAX_NOTES, MAX_NOTE_HARMONICS, NOTE_PROFILE_LEN, PROFILE_ABSENT_DB,
};
