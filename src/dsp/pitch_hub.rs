//! Pitch hub: chord targets for Chordification from four pitch sources (Spectrum, tracked Notes,
//! Sidechain notes, MIDI). Pure, fixed-size state allocated in `new()`, no allocation after.
//!
//! Spectrum reproduces today's template pick bit for bit (no stabiliser, no hold). The two note
//! sources run the aurora's chord logic on the audio thread: a fast per-pitch-class accumulator
//! (`TAU_CHORD_S`), `rank_chords`, `ChordStabilizer`, then a hold of `CHORD_HOLD_S` once the
//! stabilised reading empties. MIDI uses the held keys directly. Analysis only: nothing here
//! synthesises or edits notes.

use serde::{Deserialize, Serialize};

use crate::dsp::modules::harmony::HarmonyMode;
use crate::dsp::modules::harmony_helpers::{best_chord_template, CHORD_TEMPLATES_24};
use crate::dsp::modules::ModuleType;
use crate::dsp::note_tracker::harmony::{rank_chords, ChordStabilizer, CHORD_MIN_STRENGTH};
use crate::dsp::note_tracker::memory::{evidence_weight, NoteMemory};
use crate::dsp::note_tracker::Note;
use crate::dsp::partial_tracker::PartialState;

/// Seconds the last chord target is kept after the stabilised reading empties.
pub const CHORD_HOLD_S: f32 = 1.0;

/// Tracker threshold relative to the loudest note, dB: the tracker's default `rel_threshold_db`.
/// Stands in for the overlay's `note_frame_threshold_db`, which needs the live setting and the
/// loudest member partial, neither of which the audio side has at this point.
const WEIGHT_REL_THRESHOLD_DB: f32 = -60.0;
/// Floor of the threshold proxy (the overlay's `threshold_from_max` floor).
const WEIGHT_FLOOR_DB: f32 = -96.0;

/// Channels the hub keeps per source.
const CHANNELS: usize = 2;

/// Where Chordification takes its chord from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PitchSource {
    #[default]
    Spectrum,
    Notes,
    SidechainNotes,
    Midi,
}

/// How Chordification moves energy toward the chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ChordSnap {
    #[default]
    ByBin,
    ByNote,
}

/// A chord to snap to: the pitch classes of its tones and its root.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChordTarget {
    /// Pitch classes (C = 0) in the chord. All false means no target.
    pub tones: [bool; 12],
    pub root_pc: u8,
}

/// Which sources this block needs (the union over all slots).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HubRequests {
    pub spectrum: bool,
    pub notes: bool,
    pub sc_notes: bool,
    pub midi: bool,
    /// A By note slot needs the main notes to move, whatever its chord source.
    pub main_notes_for_by_note: bool,
}

impl HubRequests {
    /// Whether the main-input note tracker has to run.
    pub fn needs_main_notes(&self) -> bool {
        self.notes || self.main_notes_for_by_note
    }
}

/// The sources this block needs, from the per-slot snapshots. Only Harmony slots in Chordification
/// count: a slot asks for the source it selected, and a By note slot also asks for the main notes
/// it moves. Anything else asks for nothing, so with no such slot no tracker or chord work runs.
pub fn hub_requests(
    slot_types: &[ModuleType; 9],
    harmony_modes: &[HarmonyMode; 9],
    sources: &[PitchSource; 9],
    snaps: &[ChordSnap; 9],
) -> HubRequests {
    let mut r = HubRequests::default();
    for s in 0..9 {
        if slot_types[s] != ModuleType::Harmony || harmony_modes[s] != HarmonyMode::Chordification {
            continue;
        }
        match sources[s] {
            PitchSource::Spectrum => r.spectrum = true,
            PitchSource::Notes => r.notes = true,
            PitchSource::SidechainNotes => r.sc_notes = true,
            PitchSource::Midi => r.midi = true,
        }
        if snaps[s] == ChordSnap::ByNote {
            r.main_notes_for_by_note = true;
        }
    }
    r
}

/// Seconds per hop: `fft_size / 4 / sample_rate` (0.0 for an unusable rate or size).
pub fn hop_dt(sample_rate: f32, fft_size: usize) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 && fft_size > 0 {
        fft_size as f32 / 4.0 / sample_rate
    } else {
        0.0
    }
}

/// Chord state of one note source on one channel.
#[derive(Default)]
struct NoteChord {
    /// The aurora's pitch memory, used for its fast chord accumulator only: per semitone, decaying
    /// with `TAU_CHORD_S`, read back as strength `1 - exp(-acc / ACC_REF)` with the max taken per
    /// pitch class (`NoteMemory::sounding_now`). Same credit, same decay, same reading as the
    /// chord label, so an octave doubling counts once.
    memory: NoteMemory,
    stab: ChordStabilizer,
    target: Option<ChordTarget>,
    /// Seconds the target has been held since the stabilised reading emptied; `None` when the
    /// reading is not empty.
    hold_s: Option<f32>,
}

impl NoteChord {
    fn clear(&mut self) {
        self.memory.clear();
        self.stab.reset();
        self.target = None;
        self.hold_s = None;
    }

    fn update(&mut self, dt: f32, notes: &[Note], extra: &[Note]) {
        self.memory.advance(dt);
        let mut max_db = f32::NEG_INFINITY;
        for n in notes.iter().chain(extra.iter()) {
            if n.level_db.is_finite() && n.level_db > max_db {
                max_db = n.level_db;
            }
        }
        let threshold_db = if max_db == f32::NEG_INFINITY {
            WEIGHT_FLOOR_DB
        } else {
            (max_db + WEIGHT_REL_THRESHOLD_DB).max(WEIGHT_FLOOR_DB)
        };
        for n in notes.iter().chain(extra.iter()) {
            if !matches!(n.state, PartialState::Born | PartialState::Active) {
                continue;
            }
            self.memory.add(n.f0_hz, n.level_db, n.confidence, evidence_weight(n.level_db - threshold_db), dt);
        }
        let (strengths, bass) = self.memory.sounding_now(CHORD_MIN_STRENGTH);
        let candidate = rank_chords(&strengths, bass);
        let shown = *self.stab.update(dt, &candidate);
        match shown.best() {
            Some(best) => {
                self.target = Some(ChordTarget { tones: best.tone_pcs(), root_pc: best.root_pc % 12 });
                self.hold_s = None;
            }
            None => {
                if self.target.is_some() {
                    let held = self.hold_s.unwrap_or(0.0) + dt;
                    if held >= CHORD_HOLD_S {
                        self.target = None;
                        self.hold_s = None;
                    } else {
                        self.hold_s = Some(held);
                    }
                }
            }
        }
    }
}

/// The hub. One instance per plugin; the pipeline calls `begin_block` once per block, then the
/// `update_*` of the requested sources once per hop and channel, then reads `target`.
pub struct PitchHub {
    dt: f32,
    req: HubRequests,
    spectrum: [Option<ChordTarget>; CHANNELS],
    notes: [NoteChord; CHANNELS],
    sc_notes: [NoteChord; CHANNELS],
    midi: Option<ChordTarget>,
    /// Stereo link of the previous block: Linked mirrors channel 0's chord into channel 1.
    linked: bool,
}

impl Default for PitchHub {
    fn default() -> Self {
        Self::new()
    }
}

impl PitchHub {
    pub fn new() -> Self {
        let mut h = Self {
            dt: 0.0,
            req: HubRequests::default(),
            spectrum: [None; CHANNELS],
            notes: Default::default(),
            sc_notes: Default::default(),
            midi: None,
            linked: false,
        };
        h.reset(48_000.0, 2048);
        h
    }

    /// Forget everything and take the hop time of the new sample rate and FFT size.
    pub fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.dt = hop_dt(sample_rate, fft_size);
        self.req = HubRequests::default();
        self.spectrum = [None; CHANNELS];
        for c in self.notes.iter_mut().chain(self.sc_notes.iter_mut()) {
            c.clear();
        }
        self.midi = None;
        self.linked = false;
    }

    /// Tell the hub whether this block runs Linked stereo (call after `begin_block`). In Linked
    /// mode channel 1's note chords only mirror channel 0's target and its own accumulator is never
    /// fed, so when the link changes channel 1's Notes and Sidechain chord state is cleared: it
    /// must neither keep channel 0's last chord after leaving Linked, nor carry its own stale
    /// accumulator into Linked.
    pub fn set_linked(&mut self, linked: bool) {
        if linked != self.linked {
            self.notes[1].clear();
            self.sc_notes[1].clear();
        }
        self.linked = linked;
    }

    /// Start a block with the sources it needs. A source that is not requested is not updated and
    /// its state is cleared, so requesting it again starts from nothing (no stale chord from
    /// before the gap).
    pub fn begin_block(&mut self, req: HubRequests) {
        // Only a source that was requested last block can hold state.
        if self.req.spectrum && !req.spectrum {
            self.spectrum = [None; CHANNELS];
        }
        if self.req.notes && !req.notes {
            for c in self.notes.iter_mut() {
                c.clear();
            }
        }
        if self.req.sc_notes && !req.sc_notes {
            for c in self.sc_notes.iter_mut() {
                c.clear();
            }
        }
        if self.req.midi && !req.midi {
            self.midi = None;
        }
        self.req = req;
    }

    /// Spectrum source: today's template pick from the chromagram, no stabiliser and no hold.
    pub fn update_spectrum(&mut self, ch: usize, chroma: &[f32; 12]) {
        if !self.req.spectrum {
            return;
        }
        let Some(slot) = self.spectrum.get_mut(ch) else { return };
        let (i, _) = best_chord_template(chroma);
        let mut tones = [false; 12];
        for (t, &v) in tones.iter_mut().zip(CHORD_TEMPLATES_24[i].iter()) {
            *t = v > 0.0;
        }
        let root_pc = if i < 12 { i } else { i - 12 } as u8;
        *slot = Some(ChordTarget { tones, root_pc });
    }

    /// Notes or Sidechain notes: one hop of the chord logic for channel `ch`. `extra` is the other
    /// channel's previous-hop notes in Linked mode (empty otherwise).
    pub fn update_notes(&mut self, src: PitchSource, ch: usize, notes: &[Note], extra: &[Note]) {
        let (requested, chords) = match src {
            PitchSource::Notes => (self.req.notes, &mut self.notes),
            PitchSource::SidechainNotes => (self.req.sc_notes, &mut self.sc_notes),
            _ => return,
        };
        if !requested {
            return;
        }
        if let Some(c) = chords.get_mut(ch) {
            c.update(self.dt, notes, extra);
        }
    }

    /// Linked stereo: channel 1 takes channel 0's Notes / Sidechain target (its own accumulator is
    /// not fed). No-op for Spectrum and MIDI, whose channels are independent or shared already.
    pub fn mirror_channel0(&mut self, src: PitchSource) {
        let chords = match src {
            PitchSource::Notes if self.req.notes => &mut self.notes,
            PitchSource::SidechainNotes if self.req.sc_notes => &mut self.sc_notes,
            _ => return,
        };
        chords[1].target = chords[0].target;
    }

    /// MIDI source: the held keys are the chord, with no recognition, dwell or hold.
    pub fn update_midi(&mut self, held: &[bool; 128]) {
        if !self.req.midi {
            return;
        }
        let mut tones = [false; 12];
        let mut lowest: Option<usize> = None;
        for (k, &on) in held.iter().enumerate() {
            if on {
                tones[k % 12] = true;
                if lowest.is_none() {
                    lowest = Some(k);
                }
            }
        }
        self.midi = lowest.map(|k| ChordTarget { tones, root_pc: (k % 12) as u8 });
    }

    /// The chord target of `src` on channel `ch`, `None` when there is none.
    pub fn target(&self, src: PitchSource, ch: usize) -> Option<ChordTarget> {
        match src {
            PitchSource::Spectrum => self.spectrum.get(ch).copied().flatten(),
            PitchSource::Notes => self.notes.get(ch).and_then(|c| c.target),
            PitchSource::SidechainNotes => self.sc_notes.get(ch).and_then(|c| c.target),
            PitchSource::Midi => self.midi,
        }
    }

    /// Seconds a Notes / Sidechain target has been held since its stabilised reading emptied;
    /// `None` when it is not being held.
    pub fn hold_elapsed_s(&self, src: PitchSource, ch: usize) -> Option<f32> {
        match src {
            PitchSource::Notes => self.notes.get(ch).and_then(|c| c.hold_s),
            PitchSource::SidechainNotes => self.sc_notes.get(ch).and_then(|c| c.hold_s),
            _ => None,
        }
    }
}
