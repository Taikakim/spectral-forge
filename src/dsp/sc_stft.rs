//! Analysis-only STFT framing for the sidechain input.
//!
//! Hops fall on the same samples as the main `StftHelper`'s as long as both are built together
//! and advance by every block. `StftHelper` cannot do that here: it needs an input buffer, and
//! there is none while the aux input is disconnected.

/// Two-channel overlapping-block framer. Everything is preallocated in `new`.
pub struct ScStft {
    ring: [Vec<f32>; 2],
    /// The unrolled block handed to the callback.
    block: Vec<f32>,
    /// Write position in `ring`.
    pos: usize,
}

impl ScStft {
    /// Allocates; call off the audio thread.
    pub fn new(fft_size: usize) -> Self {
        Self {
            ring: [vec![0.0; fft_size], vec![0.0; fft_size]],
            block: vec![0.0; fft_size],
            pos: 0,
        }
    }

    /// Advances by `len` samples of silence without handing out any block: the path for a
    /// disconnected aux, where nothing analyses them. Never allocates.
    pub fn advance(&mut self, len: usize) {
        let size = self.block.len();
        let n = len.min(size);
        let first = n.min(size - self.pos);
        for ring in &mut self.ring {
            ring[self.pos..self.pos + first].fill(0.0);
            ring[..n - first].fill(0.0);
        }
        self.pos = (self.pos + len % size) % size;
    }

    /// Advances by `len` samples of `input` (`None` = silence; otherwise both slices hold at
    /// least `len` samples). At each hop boundary `on_block(channel, block)` gets the last
    /// `fft_size` samples of channel 0, then of channel 1. Never allocates.
    pub fn process(
        &mut self,
        input: Option<[&[f32]; 2]>,
        len: usize,
        hop: usize,
        mut on_block: impl FnMut(usize, &mut [f32]),
    ) {
        let size = self.block.len();
        debug_assert!(size % hop == 0, "fft size {size} is not a multiple of the hop {hop}");
        let mut done = 0;
        while done < len {
            let to_hop = hop - self.pos % hop;
            let n = to_hop.min(len - done);
            // `size` is a multiple of `hop`, so a run up to the next hop never wraps.
            for (ch, ring) in self.ring.iter_mut().enumerate() {
                let dst = &mut ring[self.pos..self.pos + n];
                match input {
                    Some(x) => dst.copy_from_slice(&x[ch][done..done + n]),
                    None => dst.fill(0.0),
                }
            }
            done += n;
            self.pos = (self.pos + n) % size;
            if n == to_hop {
                for (ch, ring) in self.ring.iter().enumerate() {
                    let (newer, older) = ring.split_at(self.pos);
                    self.block[..older.len()].copy_from_slice(older);
                    self.block[older.len()..].copy_from_slice(newer);
                    on_block(ch, &mut self.block);
                }
            }
        }
    }
}
