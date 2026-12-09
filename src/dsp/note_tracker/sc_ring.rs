//! Per-block ring of sidechain note frames: the note-layer twin of `ScPartialRing`.
//!
//! The sidechain STFT pass runs over the whole block before the main hop loop, so the sidechain
//! note trackers' output for every hop of the block is stored here and read back by hop index.
//! Everything is preallocated; pushing past capacity drops the frame (never allocates).

use super::types::{Note, MAX_NOTES};
use crate::dsp::partial_tracker::SC_RING_HOPS;

/// Fixed-capacity store of per-hop note frames for two channels. Frames beyond capacity are
/// dropped; main hops past the end see the last frame.
pub struct ScNoteRing {
    /// `[hop][ch][note]` flattened.
    frames: Vec<Note>,
    /// Live note count of `[hop][ch]` (0 for a frame never pushed).
    counts: Vec<usize>,
    /// Frames pushed so far per channel.
    pushed: [usize; 2],
    capacity: usize,
}

impl Default for ScNoteRing {
    fn default() -> Self {
        Self::new()
    }
}

impl ScNoteRing {
    /// Allocates for `SC_RING_HOPS` hops; call off the audio thread.
    pub fn new() -> Self {
        Self::with_capacity(SC_RING_HOPS)
    }

    pub fn with_capacity(hops: usize) -> Self {
        Self {
            frames: vec![Note::EMPTY; hops * 2 * MAX_NOTES],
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

    /// Appends the next frame for channel `ch` (clamped to 0..=1); dropped when the ring is
    /// full, truncated to `MAX_NOTES`. Never allocates.
    pub fn push(&mut self, ch: usize, notes: &[Note]) {
        let ch = ch.min(1);
        let i = self.pushed[ch];
        if i >= self.capacity {
            return;
        }
        let n = notes.len().min(MAX_NOTES);
        let base = (i * 2 + ch) * MAX_NOTES;
        self.frames[base..base + n].copy_from_slice(&notes[..n]);
        self.counts[i * 2 + ch] = n;
        self.pushed[ch] = i + 1;
    }

    /// Frame `i` of channel `ch`; `i` is clamped to the last frame. Empty when the ring is.
    pub fn frame(&self, i: usize, ch: usize) -> &[Note] {
        let len = self.len();
        if len == 0 {
            return &[];
        }
        let i = i.min(len - 1);
        let ch = ch.min(1);
        let base = (i * 2 + ch) * MAX_NOTES;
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
