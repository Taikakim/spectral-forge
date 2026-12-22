//! Decaying per-semitone pitch memory (note-aurora design §5.2).
//!
//! GUI-side, pure and allocation-free: fixed arrays only, no egui, nothing here touches the
//! audio thread. Note frames feed it through [`NoteMemory::add`]; the aurora reads back a
//! strength per semitone, two pitch-class histograms (the key readout's inputs: the note set and the bass-weighted centre) and the pitch
//! classes currently sounding (the chord label's input).

/// Lowest remembered MIDI note (E0 is 16).
pub const MEMORY_MIDI_MIN: i32 = 16;
/// Highest remembered MIDI note.
pub const MEMORY_MIDI_MAX: i32 = 135;
/// Number of semitone bins.
pub const MEMORY_BINS: usize = (MEMORY_MIDI_MAX - MEMORY_MIDI_MIN + 1) as usize;

/// Default decay time constant of a semitone's accumulator (the bars), seconds. The overlay's
/// "Bar decay" slider sets it (`NoteMemory::set_taus`).
pub const TAU_BARS_S: f32 = 3.0;
/// Default decay time constant of the pitch-class histogram (the key), seconds (the "Key
/// window" slider). The cap on how much a hop gap may age the memory is the configured value,
/// but never below this default.
pub const TAU_KEY_S: f32 = 60.0;
/// Default decay time constant of the chord accumulator, seconds (the "Now window" slider). The
/// chord label reads this fast accumulator (`NoteMemory::sounding_now`), not the bar memory,
/// which keeps an old chord's notes for several seconds after a change; the "now" outline of
/// the note line reads it too.
pub const TAU_CHORD_S: f32 = 0.5;
/// Default decay time constant of the centre histogram, seconds (the "Centre window" slider): the
/// shorter, bass-weighted memory the key readout takes its centre (tonic) from, so the centre can
/// follow a changing bass root while the note set (the slow key histogram) stays.
pub const TAU_CENTRE_S: f32 = 12.0;
/// Smallest and largest decay time constant `NoteMemory::set_taus` accepts, seconds.
pub const TAU_MIN_S: f32 = 0.05;
pub const TAU_MAX_S: f32 = 3600.0;

/// The four decay time constants of a [`NoteMemory`], seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemoryTaus {
    /// Per-semitone accumulator (the bars).
    pub bars: f32,
    /// Pitch-class histogram (the key).
    pub key: f32,
    /// Fast chord accumulator (the chord label and the "now" outline).
    pub chord: f32,
    /// Bass-weighted pitch-class histogram (the key readout's centre).
    pub centre: f32,
}

impl Default for MemoryTaus {
    fn default() -> Self {
        Self { bars: TAU_BARS_S, key: TAU_KEY_S, chord: TAU_CHORD_S, centre: TAU_CENTRE_S }
    }
}

/// Weight of a contribution at `midi` in the centre histogram: 1.0 from middle C (60) up, rising
/// linearly to 2.0 at two octaves below (36) and lower, so a low note counts up to twice.
pub fn centre_weight(midi: i32) -> f32 {
    1.0 + (60i64 - midi as i64).clamp(0, 24) as f32 / 24.0
}
/// Accumulator value at which a bin's strength reaches `1 - 1/e`.
pub const ACC_REF: f32 = 1.0;

/// Evidence weight of a note or partial at or below the tracker threshold (1.0 at
/// `+EVIDENCE_W_FULL_DB`). The overlay's Calm filter and the pitch hub share it.
pub const EVIDENCE_W_MIN: f32 = 0.25;
/// dB above the tracker threshold at which a note or partial earns full evidence weight.
pub const EVIDENCE_W_FULL_DB: f32 = 20.0;

/// Evidence weight for something `db_above` dB over the tracker threshold: `EVIDENCE_W_MIN` at or
/// below it, rising linearly to 1.0 at `EVIDENCE_W_FULL_DB` above it. This is what feeds the
/// pitch memory (the aurora) per note and hop; the pitch hub credits its chord accumulator with it.
pub fn evidence_weight(db_above: f32) -> f32 {
    let t = (db_above / EVIDENCE_W_FULL_DB).clamp(0.0, 1.0);
    EVIDENCE_W_MIN + (1.0 - EVIDENCE_W_MIN) * t
}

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
    /// Per semitone, the same contributions as `bins[i].acc`, decaying with the chord tau.
    chord_acc: [f32; MEMORY_BINS],
    histogram: [f32; 12],
    /// Pitch-class histogram weighted by `centre_weight`, decaying with the centre tau.
    centre_histogram: [f32; 12],
    taus: MemoryTaus,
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
            centre_histogram: [0.0; 12],
            taus: MemoryTaus::default(),
            last_hop: None,
            config: None,
        }
    }

    /// Sample rate of the last `begin_hop`, `None` until the first usable one.
    pub fn sample_rate(&self) -> Option<f32> {
        self.config.map(|c| c.0)
    }

    /// Forget everything, including the hop and configuration bookkeeping. The configured decay
    /// constants (`set_taus`) are kept.
    pub fn clear(&mut self) {
        let taus = self.taus;
        *self = Self::new();
        self.taus = taus;
    }

    /// The decay constants in use.
    pub fn taus(&self) -> MemoryTaus {
        self.taus
    }

    /// Set the decay constants, each clamped to `TAU_MIN_S..=TAU_MAX_S`; a non-finite value
    /// leaves that constant as it was. The stored accumulators are untouched (no clear, no
    /// jump): only the decay of later `advance` calls changes. Allocation-free.
    pub fn set_taus(&mut self, t: MemoryTaus) {
        let pick = |new: f32, old: f32| if new.is_finite() { new.clamp(TAU_MIN_S, TAU_MAX_S) } else { old };
        self.taus = MemoryTaus {
            bars: pick(t.bars, self.taus.bars),
            key: pick(t.key, self.taus.key),
            chord: pick(t.chord, self.taus.chord),
            centre: pick(t.centre, self.taus.centre),
        };
    }

    /// Cap (seconds) on how much one gap (skipped hops here, an editor reopen in the overlay) may
    /// age the memory: the configured key window, never below `TAU_KEY_S`.
    pub fn age_cap_s(&self) -> f32 {
        self.taus.key.max(TAU_KEY_S)
    }

    /// Start a new hop. Returns the hop duration `dt = (fft_size / 4) / sample_rate` (0.0, with
    /// no other effect, for an unusable sample rate or FFT size). A changed
    /// `(sample_rate, fft_size)` clears the memory; skipped hops age it by the gap, capped at
    /// `age_cap_s()`; then this hop's `dt` of ageing is applied.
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
                self.advance(gap.min(self.age_cap_s()));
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
        let bars = (-dt_s / self.taus.bars).exp();
        let key = (-dt_s / self.taus.key).exp();
        let chord = (-dt_s / self.taus.chord).exp();
        let centre = (-dt_s / self.taus.centre).exp();
        for b in self.bins.iter_mut() {
            b.acc *= bars;
        }
        for a in self.chord_acc.iter_mut() {
            *a *= chord;
        }
        for h in self.histogram.iter_mut() {
            *h *= key;
        }
        for h in self.centre_histogram.iter_mut() {
            *h *= centre;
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
        let pc = midi.rem_euclid(12) as usize;
        self.histogram[pc] += inc;
        self.centre_histogram[pc] += inc * centre_weight(midi);
    }

    /// Memory strength of a semitone, `1 - exp(-acc / ACC_REF)`; 0 outside the range.
    pub fn strength(&self, midi: i32) -> f32 {
        match bin_index(midi) {
            Some(i) => 1.0 - (-self.bins[i].acc / ACC_REF).exp(),
            None => 0.0,
        }
    }

    /// Strength of a semitone in the fast chord accumulator (`1 - exp(-acc / ACC_REF)`, decaying
    /// with the chord tau); 0 outside the range.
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

    /// Decayed, bass-weighted pitch-class weight (index = midi mod 12, C = 0): each contribution
    /// counts `centre_weight(midi)` times, and it decays with the centre tau.
    pub fn centre_histogram(&self) -> &[f32; 12] {
        &self.centre_histogram
    }

    /// Per pitch class the strongest bin strength among bins at or above `min_strength`, and the
    /// pitch class of the lowest such bin, read from the slow bar accumulator. A bin with zero
    /// strength never counts, whatever `min_strength` is.
    pub fn sounding(&self, min_strength: f32) -> ([f32; 12], Option<u8>) {
        self.sounding_by(min_strength, |m| self.strength(m))
    }

    /// `sounding` read from the fast chord accumulator (the chord tau): what is sounding now, the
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
