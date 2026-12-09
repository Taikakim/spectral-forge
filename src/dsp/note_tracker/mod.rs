//! Note layer on top of the causal partial tracker: groups tracked partials into harmonic series.
//! Analysis only (no separation, resynthesis or editing; design §8).

pub mod series;
pub mod types;

pub use series::SeriesFinder;
pub use types::{Note, NoteConfig, Series, MAX_NOTES, MAX_NOTE_HARMONICS, NOTE_PROFILE_LEN};
