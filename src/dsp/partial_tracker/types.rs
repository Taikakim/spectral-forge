//! Public data types for the causal partial tracker.

/// Maximum number of simultaneously live tracks per tracker.
pub const MAX_TRACKS: usize = 256;

/// Cap on the uncertainty term of a track's gate, relative to its prediction (a quarter-octave
/// is already far wider than any plausible same-partial move per hop). Keeps the matcher's
/// search window bounded for tracks with a huge covariance (large N, long coasts).
pub const MAX_SIGMA_GATE_REL: f32 = 0.25;

/// Life-cycle state of a tracked partial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartialState {
    /// Newly born; amplitude is fading in.
    Born,
    /// Matched to a spectral peak this hop.
    Active,
    /// No matching peak; frequency is extrapolated by the Kalman filter.
    Coasting,
    /// Gave up; amplitude is fading out before the track is freed.
    Dying,
}

/// Why a track entered `Dying` (see `PartialTracker::ended`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// Matched to a peak whose amplitude fell below the death threshold (under
    /// `Pruning::Masking`: below the absolute floor, or signal-to-mask ratio under -4 dB).
    Level,
    /// No peak in the gate for more than `coast_hops` hops.
    CoastExpired,
    /// The prediction left (0, Nyquist), so the track could never be matched again.
    Lost,
}

/// Why a track started coasting (see `PartialTracker::coast_starts`): its first hop without a
/// matched peak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoastCause {
    /// Some detected peak at or above the death threshold lay outside the track's gate but
    /// within three times the gate: the gate was too tight (or the track moved too fast).
    GateMiss,
    /// No such peak: the partial really vanished (or fell below the death threshold).
    NoPeak,
}

/// One tracked sinusoidal partial for the current hop.
#[derive(Clone, Copy, Debug)]
pub struct Partial {
    /// Stable for the track's life; monotonically assigned per tracker.
    pub id: u32,
    /// Sub-bin frequency estimate in Hz.
    pub freq_hz: f32,
    /// Linear amplitude (`|X| * 4 / N`, 1.0 = full-scale sine), after birth/death fade.
    pub amp: f32,
    /// Kalman frequency rate in Hz/s.
    pub slope_hz_s: f32,
    /// Hops since birth.
    pub age: u32,
    pub state: PartialState,
    /// 0 until stage 3.
    pub noisiness: f32,
    /// Lowest bin of the partial's span: its Voronoi cell between the midpoints to its
    /// frequency neighbours. Spans of one hop partition the bins. `low_k > high_k` means an
    /// empty span (the cell holds no whole bin), so `low_k..=high_k` iterates nothing.
    pub low_k: u32,
    /// Highest bin of the partial's span (inclusive); see `low_k` for the empty case.
    pub high_k: u32,
}

/// How the sidechain input is turned into partials.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScTrackMode {
    /// Track the complex mid `(L+R)/sqrt(2)` once; both pipeline channels read it.
    #[default]
    Mono,
    /// Track sidechain L and R separately; pipeline channel `ch` reads sidechain channel `ch`.
    Stereo,
}

/// Peak-to-track assignment algorithm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MatcherKind {
    /// Loudest peak first claims the nearest track in its gate (stage 1).
    #[default]
    Greedy,
    /// Optimal assignment per connected component of the gate graph, greedy above
    /// `HUNGARIAN_COMPONENT_CAP` (see `hungarian.rs`).
    Hungarian,
}

/// How peaks become and stay tracks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pruning {
    /// Stage 1: a threshold `rel_threshold_db` below the (release-limited) loudest peak.
    #[default]
    Threshold,
    /// Psychoacoustic: peaks are detected at the absolute floor and each is judged by its
    /// signal-to-mask ratio against the other peaks in Bark bands (see `masking.rs`). Born at
    /// SMR > +2 dB, dies at SMR < -4 dB (hysteresis); `floor_dbfs` still bounds both.
    Masking,
}

/// Tracker tunables (dev controls, not automatable plugin params).
#[derive(Clone, Copy, Debug)]
pub struct TrackerConfig {
    /// Peak threshold in dB below the threshold reference (see `ref_release_db_s`).
    pub rel_threshold_db: f32,
    /// The threshold reference is the frame's loudest peak, rising instantly and falling at
    /// most this many dB per second. `f32::INFINITY` follows every frame (stage-1 behaviour).
    pub ref_release_db_s: f32,
    /// Absolute amplitude floor in dBFS.
    pub floor_dbfs: f32,
    /// A track is born when a peak exceeds threshold + this margin (dB).
    pub birth_margin_db: f32,
    /// A track starts dying when it falls below threshold - this margin (dB).
    pub death_margin_db: f32,
    /// Relative frequency gate: |Δf| / f̂ must not exceed this.
    pub gate_rel: f32,
    /// Uncertainty gate: a track's gate in Hz is `max(gate_rel · pred, gate_sigma · σ)`, with σ
    /// the Kalman predicted-frequency standard deviation (the σ term is capped at
    /// `MAX_SIGMA_GATE_REL · pred`). `0.0` gives the stage-1 fixed relative gate exactly.
    pub gate_sigma: f32,
    /// Hops a track coasts on its prediction before dying.
    pub coast_hops: u32,
    /// Hops over which birth/death amplitude fades run.
    pub fade_hops: u32,
    /// Sidechain tracking mode (ignored by the main-input trackers).
    pub sc_mode: ScTrackMode,
    /// Peak-to-track assignment algorithm.
    pub matcher: MatcherKind,
    /// Birth/death rule: relative threshold or Bark masking.
    pub pruning: Pruning,
}

impl Default for TrackerConfig {
    fn default() -> Self {
        Self {
            rel_threshold_db: -60.0,
            ref_release_db_s: 60.0,
            floor_dbfs: -100.0,
            birth_margin_db: 2.0,
            death_margin_db: 4.0,
            gate_rel: 0.03,
            gate_sigma: 3.0,
            coast_hops: 2,
            fade_hops: 2,
            sc_mode: ScTrackMode::Mono,
            matcher: MatcherKind::Greedy,
            pruning: Pruning::Threshold,
        }
    }
}
