//! Per-block ring of sidechain partial frames.
//!
//! The sidechain STFT pass runs over the whole block before the main hop loop, so its
//! tracker output for every hop of the block is stored here and read back by hop index
//! when the main hop loop runs. Everything is preallocated; pushing past capacity drops
//! the frame (never allocates).

use super::types::{Partial, PartialState, MAX_TRACKS};

/// Hops per block the ring holds per channel: max block 8192 / min hop 128.
pub const SC_RING_HOPS: usize = 64;

const ZERO_PARTIAL: Partial = Partial {
    id: 0,
    freq_hz: 0.0,
    amp: 0.0,
    slope_hz_s: 0.0,
    age: 0,
    state: PartialState::Born,
    noisiness: 0.0,
    low_k: 0,
    high_k: 0,
};

/// Fixed-capacity store of per-hop partial frames for two channels.
///
/// Frames beyond capacity are dropped; main hops past the end see the last frame.
pub struct ScPartialRing {
    /// `[hop][ch][track]` flattened.
    frames: Vec<Partial>,
    /// Live partial count of `[hop][ch]` (0 for a frame never pushed).
    counts: Vec<usize>,
    /// Frames pushed so far per channel.
    pushed: [usize; 2],
    capacity: usize,
}

impl Default for ScPartialRing {
    fn default() -> Self {
        Self::new()
    }
}

impl ScPartialRing {
    /// Allocates for `SC_RING_HOPS` hops; call off the audio thread.
    pub fn new() -> Self {
        Self::with_capacity(SC_RING_HOPS)
    }

    pub fn with_capacity(hops: usize) -> Self {
        Self {
            frames: vec![ZERO_PARTIAL; hops * 2 * MAX_TRACKS],
            counts: vec![0; hops * 2],
            pushed: [0; 2],
            capacity: hops,
        }
    }

    /// Forgets every frame. Never allocates.
    pub fn clear(&mut self) {
        self.counts.fill(0);
        self.pushed = [0; 2];
    }

    /// Appends the next frame for channel `ch` (clamped to 0..=1). Drops the
    /// frame if the ring is full (legal for very large host blocks); truncates to `MAX_TRACKS`. Never allocates.
    pub fn push(&mut self, ch: usize, p: &[Partial]) {
        let ch = ch.min(1);
        let i = self.pushed[ch];
        if i >= self.capacity {
            return;
        }
        let n = p.len().min(MAX_TRACKS);
        let base = (i * 2 + ch) * MAX_TRACKS;
        self.frames[base..base + n].copy_from_slice(&p[..n]);
        self.counts[i * 2 + ch] = n;
        self.pushed[ch] = i + 1;
    }

    /// Frame `i` of channel `ch`; `i` is clamped to the last frame. Empty when the ring is.
    pub fn frame(&self, i: usize, ch: usize) -> &[Partial] {
        let len = self.len();
        if len == 0 {
            return &[];
        }
        let i = i.min(len - 1);
        let ch = ch.min(1);
        let base = (i * 2 + ch) * MAX_TRACKS;
        &self.frames[base..base + self.counts[i * 2 + ch]]
    }

    /// Number of hops stored (the larger of the two channels' push counts).
    pub fn len(&self) -> usize {
        self.pushed[0].max(self.pushed[1])
    }

    /// Maximum hops stored per channel.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
