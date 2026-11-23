//! Causal sinusoidal partial tracker (stage 1: types, Kalman, frequency estimate,
//! greedy-matcher tracker core).

pub mod bank;
pub mod freq_est;
pub mod kalman;
pub mod tracker;
pub mod types;

pub use bank::{partials_gate, PartialTrackerBank};
pub use freq_est::{bin_if_hz, estimate_freq, parabolic_peak};
pub use kalman::Kalman2;
pub use tracker::PartialTracker;
pub use types::{Partial, PartialState, TrackerConfig, MAX_TRACKS};
