//! Decaying per-semitone pitch memory (note-aurora design §5.2).
//!
//! GUI-side, pure and allocation-free: fixed arrays only, no egui, nothing here touches the
//! audio thread. Note frames feed it through [`NoteMemory::add`]; the aurora reads back a
//! strength per semitone, a pitch-class histogram (the key estimate's input) and the pitch
//! classes currently sounding (the chord label's input).

/// Lowest remembered MIDI note (E0 is 16).
pub const MEMORY_MIDI_MIN: i32 = 16;
/// Highest remembered MIDI note.
pub const MEMORY_MIDI_MAX: i32 = 135;
/// Number of semitone bins.
pub const MEMORY_BINS: usize = (MEMORY_MIDI_MAX - MEMORY_MIDI_MIN + 1) as usize;

/// Decay time constant of a semitone's accumulator (the bars), seconds.
pub const TAU_BARS_S: f32 = 6.0;
/// Decay time constant of the pitch-class histogram (the key), seconds. Also the cap on how
/// much a hop gap may age the memory.
pub const TAU_KEY_S: f32 = 20.0;
/// Decay time constant of the chord accumulator, seconds. The chord label reads this fast
/// accumulator (`NoteMemory::sounding_now`), not the 6 s bar memory, which keeps an old chord's
/// notes for 14-20 s after a change.
pub const TAU_CHORD_S: f32 = 0.5;
/// Accumulator value at which a bin's strength reaches `1 - 1/e`.
pub const ACC_REF: f32 = 1.0;

/// Nearest semitone of `freq_hz` (A4 = 440 Hz = MIDI 69). `None` for non-finite or
/// non-positive input, or when the semitone falls outside `MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX`.
pub fn midi_of_freq(freq_hz: f32) -> Option<i32> {
    if !freq_hz.is_finite() || freq_hz <= 0.0 {
        return None;
    }
    let midi = (69.0 + 12.0 * (freq_hz / 440.0).log2()).round();
    if !midi.is_finite() || midi < MEMORY_MIDI_MIN as f32 || midi > MEMORY_MIDI_MAX as f32 {
        return None;
    }
    Some(midi as i32)
}

/// Frequency in Hz of a MIDI note (A4 = 440 Hz = MIDI 69).
pub fn freq_of_midi(midi: i32) -> f32 {
    440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0)
}

fn bin_index(midi: i32) -> Option<usize> {
    if (MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX).contains(&midi) {
        Some((midi - MEMORY_MIDI_MIN) as usize)
    } else {
        None
    }
}

/// One semitone's memory.
#[derive(Clone, Copy, Debug, Default)]
pub struct MemoryBin {
    /// Decaying accumulated weight-seconds.
    pub acc: f32,
    /// Level (dB) of the most recent contribution.
    pub level_db: f32,
    /// Confidence of the most recent contribution.
    pub conf: f32,
}

/// Decaying per-semitone pitch memory plus a slower pitch-class histogram.
pub struct NoteMemory {
    bins: [MemoryBin; MEMORY_BINS],
    /// Per semitone, the same contributions as `bins[i].acc` decaying with `TAU_CHORD_S`.
    chord_acc: [f32; MEMORY_BINS],
    histogram: [f32; 12],
    /// Hop index of the last `begin_hop`, `None` until the first one.
    last_hop: Option<u64>,
    /// `(sample_rate, fft_size)` of the last `begin_hop`.
    config: Option<(f32, u32)>,
}

impl Default for NoteMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl NoteMemory {
    pub fn new() -> Self {
        Self {
            bins: [MemoryBin::default(); MEMORY_BINS],
            chord_acc: [0.0; MEMORY_BINS],
            histogram: [0.0; 12],
            last_hop: None,
            config: None,
        }
    }

    /// Sample rate of the last `begin_hop`, `None` until the first usable one.
    pub fn sample_rate(&self) -> Option<f32> {
        self.config.map(|c| c.0)
    }

    /// Forget everything, including the hop and configuration bookkeeping.
    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// Start a new hop. Returns the hop duration `dt = (fft_size / 4) / sample_rate` (0.0, with
    /// no other effect, for an unusable sample rate or FFT size). A changed
    /// `(sample_rate, fft_size)` clears the memory; skipped hops age it by the gap, capped at
    /// `TAU_KEY_S`; then this hop's `dt` of ageing is applied.
    pub fn begin_hop(&mut self, hop: u64, sample_rate: f32, fft_size: u32) -> f32 {
        if !sample_rate.is_finite() || sample_rate <= 0.0 || fft_size == 0 {
            return 0.0;
        }
        let dt = (fft_size / 4) as f32 / sample_rate;
        if self.config != Some((sample_rate, fft_size)) {
            self.clear();
            self.config = Some((sample_rate, fft_size));
        }
        if let Some(last) = self.last_hop {
            if hop > last + 1 {
                let gap = (hop - last - 1) as f32 * dt;
                self.advance(gap.min(TAU_KEY_S));
            }
        }
        self.advance(dt);
        self.last_hop = Some(hop);
        dt
    }

    /// Forget the last hop index (keeping the `(sample_rate, fft_size)` configuration), so the next
    /// `begin_hop` does not age the memory by the hop gap. Call it after the memory was aged by
    /// wall-clock time over that gap (`advance`), to avoid ageing the same time twice.
    pub fn forget_hop(&mut self) {
        self.last_hop = None;
    }

    /// Age the memory by `dt_s` seconds. Non-finite or negative `dt_s` is ignored.
    pub fn advance(&mut self, dt_s: f32) {
        if !dt_s.is_finite() || dt_s < 0.0 {
            return;
        }
        let bars = (-dt_s / TAU_BARS_S).exp();
        let key = (-dt_s / TAU_KEY_S).exp();
        let chord = (-dt_s / TAU_CHORD_S).exp();
        for b in self.bins.iter_mut() {
            b.acc *= bars;
        }
        for a in self.chord_acc.iter_mut() {
            *a *= chord;
        }
        for h in self.histogram.iter_mut() {
            *h *= key;
        }
    }

    /// Credit `dt_s * weight` to the semitone nearest `f0_hz` (and its pitch class), and record
    /// the contribution's level and confidence. Any non-finite argument, a negative `weight` or
    /// `dt_s`, or an off-range `f0_hz` is ignored.
    pub fn add(&mut self, f0_hz: f32, level_db: f32, conf: f32, weight: f32, dt_s: f32) {
        if !(f0_hz.is_finite()
            && level_db.is_finite()
            && conf.is_finite()
            && weight.is_finite()
            && dt_s.is_finite())
            || weight < 0.0
            || dt_s < 0.0
        {
            return;
        }
        let Some(midi) = midi_of_freq(f0_hz) else {
            return;
        };
        let Some(i) = bin_index(midi) else {
            return;
        };
        let inc = dt_s * weight;
        let b = &mut self.bins[i];
        b.acc += inc;
        self.chord_acc[i] += inc;
        b.level_db = level_db;
        b.conf = conf;
        self.histogram[midi.rem_euclid(12) as usize] += inc;
    }

    /// Memory strength of a semitone, `1 - exp(-acc / ACC_REF)`; 0 outside the range.
    pub fn strength(&self, midi: i32) -> f32 {
        match bin_index(midi) {
            Some(i) => 1.0 - (-self.bins[i].acc / ACC_REF).exp(),
            None => 0.0,
        }
    }

    /// Strength of a semitone in the fast chord accumulator (`1 - exp(-acc / ACC_REF)`, decaying
    /// with `TAU_CHORD_S`); 0 outside the range.
    pub fn chord_strength(&self, midi: i32) -> f32 {
        match bin_index(midi) {
            Some(i) => 1.0 - (-self.chord_acc[i] / ACC_REF).exp(),
            None => 0.0,
        }
    }

    pub fn bin(&self, midi: i32) -> Option<&MemoryBin> {
        bin_index(midi).map(|i| &self.bins[i])
    }

    /// Decayed pitch-class weight (index = midi mod 12, C = 0).
    pub fn pitch_class_histogram(&self) -> &[f32; 12] {
        &self.histogram
    }

    /// Per pitch class the strongest bin strength among bins at or above `min_strength`, and the
    /// pitch class of the lowest such bin, read from the slow bar accumulator. A bin with zero
    /// strength never counts, whatever `min_strength` is.
    pub fn sounding(&self, min_strength: f32) -> ([f32; 12], Option<u8>) {
        self.sounding_by(min_strength, |m| self.strength(m))
    }

    /// `sounding` read from the fast chord accumulator (`TAU_CHORD_S`): what is sounding now, the
    /// input of the chord label. The key and the bars keep the slow memory.
    pub fn sounding_now(&self, min_strength: f32) -> ([f32; 12], Option<u8>) {
        self.sounding_by(min_strength, |m| self.chord_strength(m))
    }

    fn sounding_by(&self, min_strength: f32, strength: impl Fn(i32) -> f32) -> ([f32; 12], Option<u8>) {
        let mut classes = [0.0f32; 12];
        let mut bass = None;
        for midi in MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX {
            let s = strength(midi);
            if s > 0.0 && s >= min_strength {
                let pc = midi.rem_euclid(12) as usize;
                if s > classes[pc] {
                    classes[pc] = s;
                }
                if bass.is_none() {
                    bass = Some(pc as u8);
                }
            }
        }
        (classes, bass)
    }
}
