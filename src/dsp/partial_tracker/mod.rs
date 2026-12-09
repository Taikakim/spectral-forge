//! Causal sinusoidal partial tracker (stage 1: types, Kalman, frequency estimate,
//! greedy-matcher tracker core).

pub mod bank;
pub mod freq_est;
pub mod hungarian;
pub mod kalman;
pub mod masking;
pub mod matcher;
pub mod overlay_msg;
pub mod sc_ring;
pub mod tracker;
pub mod types;

pub use bank::{notes_gate, partials_gate, sc_partials_gate, PartialTrackerBank};
pub use freq_est::{bin_if_hz, estimate_freq, estimate_freq_bins, parabolic_peak};
pub use hungarian::{HungarianMatcher, HUNGARIAN_AMP_LAMBDA, HUNGARIAN_COMPONENT_CAP};
pub use kalman::Kalman2;
pub use masking::{bark, mask_db, mask_power, MASK_NONE_DB};
pub use matcher::{GreedyMatcher, NO_PEAK};
pub use tracker::PartialTracker;
pub use overlay_msg::{
    fill_overlay_frame, fill_overlay_note_frame, note_tol_from_live, overlay_alive, tracker_config_from_live, CompactNote,
    CompactPartial, OverlayFrame, OverlayHopClock, OverlayHopMeta, OverlayItem, OverlayNoteFrame,
    OverlayPublisher, OverlaySource, NOTE_MEMBER_ABSENT, OVERLAY_RING_FRAMES,
};
pub use sc_ring::{ScPartialRing, SC_RING_HOPS};
pub use types::{CoastCause, EndReason, MatcherKind, Partial, PartialState, Pruning, ScTrackMode, TrackerConfig, MAX_SIGMA_GATE_REL, MAX_TRACKS};
