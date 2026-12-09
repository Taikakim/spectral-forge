//! GUI transport for the dev overlay: per-hop track frames, the heartbeat that says the
//! overlay is open, and the live tracker config built from GUI-written atomics.

use super::types::{MatcherKind, Partial, PartialState, Pruning, ScTrackMode, TrackerConfig, MAX_TRACKS};

/// Frames the audio -> GUI ring holds. A full ring drops new frames (never blocks).
pub const OVERLAY_RING_FRAMES: usize = 512;

/// The overlay counts as open for this long after the last heartbeat change.
pub const OVERLAY_HEARTBEAT_TIMEOUT_S: f32 = 0.25;

/// One track as the GUI needs it (16 bytes).
#[derive(Clone, Copy, Debug)]
pub struct CompactPartial {
    pub id: u32,
    pub freq_hz: f32,
    pub amp_db: f32,
    pub state: PartialState,
}

impl CompactPartial {
    pub const EMPTY: Self = Self { id: 0, freq_hz: 0.0, amp_db: -200.0, state: PartialState::Dying };
}

/// One hop of one tracker, fixed size so the ring never allocates per frame (about 4 KiB).
#[derive(Clone, Copy)]
pub struct OverlayFrame {
    pub hop: u64,
    pub sample_rate: f32,
    pub fft_size: u32,
    /// Valid entries in `tracks`.
    pub count: u16,
    /// `OverlaySource as u8` the pipeline pushed this frame for. The GUI drops frames whose
    /// source differs from the selected one (stale frames after a source switch).
    pub source: u8,
    /// Sidechain tracking mode the block ran with (0 = Mono, 1 = Stereo), stamped by the
    /// pipeline. The GUI drops sidechain frames tracked in a mode it no longer shows.
    pub sc_mode: u8,
    pub tracks: [CompactPartial; MAX_TRACKS],
}

impl OverlayFrame {
    pub const EMPTY: Self = Self {
        hop: 0,
        sample_rate: 48_000.0,
        fft_size: 2048,
        count: 0,
        source: 0,
        sc_mode: 0,
        tracks: [CompactPartial::EMPTY; MAX_TRACKS],
    };
}

impl Default for OverlayFrame {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Fills `out` from `p` (linear amplitude -> dBFS, floored at -200 dB). Copies at most
/// `MAX_TRACKS` partials. Leaves `out.source` and `out.sc_mode` untouched (the caller stamps it). Never allocates.
pub fn fill_overlay_frame(out: &mut OverlayFrame, hop: u64, sr: f32, fft_size: u32, p: &[Partial]) {
    let n = p.len().min(MAX_TRACKS);
    out.hop = hop;
    out.sample_rate = sr;
    out.fft_size = fft_size;
    out.count = n as u16;
    for (dst, src) in out.tracks.iter_mut().zip(&p[..n]) {
        *dst = CompactPartial {
            id: src.id,
            freq_hz: src.freq_hz,
            amp_db: 20.0 * src.amp.max(1e-10).log10(),
            state: src.state,
        };
    }
}

/// Which tracker's frames the GUI wants.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlaySource {
    Main0 = 0,
    Main1 = 1,
    ScL = 2,
    ScR = 3,
}

impl OverlaySource {
    /// Unknown values fall back to `Main0`.
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Main1,
            2 => Self::ScL,
            3 => Self::ScR,
            _ => Self::Main0,
        }
    }

    /// The pipeline channel whose hops produce this source's frames.
    pub fn channel(self) -> usize {
        match self {
            Self::Main0 | Self::ScL => 0,
            Self::Main1 | Self::ScR => 1,
        }
    }

    pub fn is_sidechain(self) -> bool {
        matches!(self, Self::ScL | Self::ScR)
    }
}

/// Per-channel hop numbers stamped into overlay frames.
///
/// `next` is called on EVERY main hop of a channel, whether or not a frame is pushed, so
/// time the overlay did not see (heartbeat lapse, gate off, other source shown) shows up
/// as a hop gap. When the bank's reset epoch changed since the channel's last hop, one
/// extra hop is skipped: track ids restart at 0 on a reset, and the GUI breaks runs on
/// `hop != prev + 1`, so frames on either side of a reset never look consecutive.
/// Plain integers; never allocates.
#[derive(Clone, Copy, Debug, Default)]
pub struct OverlayHopClock {
    hop: [u64; 2],
    epoch_seen: [u64; 2],
}

impl OverlayHopClock {
    /// The hop number for this main hop of channel `ch` (clamped to 0..=1); advances it.
    pub fn next(&mut self, ch: usize, epoch: u64) -> u64 {
        let ch = ch.min(1);
        if epoch != self.epoch_seen[ch] {
            self.epoch_seen[ch] = epoch;
            self.hop[ch] = self.hop[ch].wrapping_add(1);
        }
        let h = self.hop[ch];
        self.hop[ch] = h.wrapping_add(1);
        h
    }
}

/// True while the overlay's heartbeat is fresh. `last_seen` is the heartbeat value at the
/// last change, `now` the current value, `samples_since_change` the samples elapsed since
/// that change. A changed value is alive; an unchanged one is alive for 250 ms of samples.
pub fn overlay_alive(last_seen: u64, now: u64, samples_since_change: u64, sr: f32) -> bool {
    now != last_seen || (samples_since_change as f64) < OVERLAY_HEARTBEAT_TIMEOUT_S as f64 * sr as f64
}

/// Builds the live `TrackerConfig` from raw GUI values, clamping each to its dev range.
/// `matcher` 0 = Greedy, 1 = Hungarian; `pruning` 0 = Threshold, 1 = Masking; any other value
/// maps to the default (Greedy / Threshold). Other fields keep their defaults. NaN inputs fall
/// back to the defaults.
pub fn tracker_config_from_live(
    rel_threshold_db: f32,
    gate_rel: f32,
    coast_hops: u32,
    sc_mode: u8,
    matcher: u8,
    pruning: u8,
) -> TrackerConfig {
    let d = TrackerConfig::default();
    let clamp_or = |v: f32, lo: f32, hi: f32, default: f32| {
        if v.is_nan() { default } else { v.clamp(lo, hi) }
    };
    TrackerConfig {
        rel_threshold_db: clamp_or(rel_threshold_db, -100.0, -20.0, d.rel_threshold_db),
        gate_rel: clamp_or(gate_rel, 0.005, 0.1, d.gate_rel),
        coast_hops: coast_hops.min(8),
        sc_mode: if sc_mode == 1 { ScTrackMode::Stereo } else { ScTrackMode::Mono },
        matcher: match matcher {
            0 => MatcherKind::Greedy,
            1 => MatcherKind::Hungarian,
            _ => d.matcher,
        },
        pruning: match pruning {
            0 => Pruning::Threshold,
            1 => Pruning::Masking,
            _ => d.pruning,
        },
        ..d
    }
}
