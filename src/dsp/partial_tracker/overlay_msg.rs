//! GUI transport for the dev overlay: per-hop track frames, the heartbeat that says the
//! overlay is open, and the live tracker config built from GUI-written atomics.

use super::types::{MatcherKind, Partial, PartialState, Pruning, ScTrackMode, TrackerConfig, MAX_TRACKS};
use crate::dsp::note_tracker::{Note, MAX_NOTES, MAX_NOTE_HARMONICS};

/// Items (partial or note frames) the audio -> GUI ring holds. A full ring drops new items
/// (never blocks). Every slot is as large as the biggest item (about 4.4 KiB).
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

/// Linear amplitude -> dBFS, floored at -200 dB.
#[inline]
fn amp_to_db(amp: f32) -> f32 {
    20.0 * amp.max(1e-10).log10()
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
            amp_db: amp_to_db(src.amp),
            state: src.state,
        };
    }
}

/// A member slot with no partial behind it: `(freq_hz, amp_db)` of `(0.0, -200.0)`. Written for
/// harmonics the note does not have and for member ids that are no longer in the current
/// partial slice (a coasting note keeps the ids it last used). Frequency 0 is the test for
/// "absent" (real partials are above 0 Hz); the level is finite on purpose, so nothing the GUI
/// computes from a frame can turn NaN.
pub const NOTE_MEMBER_ABSENT: (f32, f32) = (0.0, -200.0);

/// One note as the GUI needs it (about 280 bytes): the note's summary and, per harmonic, its
/// member partial's frequency and level looked up in the partials of the same hop.
#[derive(Clone, Copy, Debug)]
pub struct CompactNote {
    pub id: u32,
    pub f0_hz: f32,
    /// Power sum of the member partials, dBFS.
    pub level_db: f32,
    pub harmonic_count: u8,
    pub state: PartialState,
    /// 0..1, from the note tracker.
    pub confidence: f32,
    /// Index h-1 = harmonic h: `(freq_hz, amp_db)` of its member partial, or `NOTE_MEMBER_ABSENT`.
    pub members: [(f32, f32); MAX_NOTE_HARMONICS],
}

impl CompactNote {
    pub const EMPTY: Self = Self {
        id: 0,
        f0_hz: 0.0,
        level_db: -200.0,
        harmonic_count: 0,
        state: PartialState::Dying,
        confidence: 0.0,
        members: [NOTE_MEMBER_ABSENT; MAX_NOTE_HARMONICS],
    };
}

/// One hop of one note tracker, fixed size like `OverlayFrame` (about 4.4 KiB).
#[derive(Clone, Copy)]
pub struct OverlayNoteFrame {
    pub hop: u64,
    pub sample_rate: f32,
    pub fft_size: u32,
    /// Valid entries in `notes`.
    pub count: u16,
    /// `OverlaySource as u8`, as in `OverlayFrame`.
    pub source: u8,
    /// Sidechain tracking mode the block ran with, as in `OverlayFrame`.
    pub sc_mode: u8,
    pub notes: [CompactNote; MAX_NOTES],
}

impl OverlayNoteFrame {
    pub const EMPTY: Self = Self {
        hop: 0,
        sample_rate: 48_000.0,
        fft_size: 2048,
        count: 0,
        source: 0,
        sc_mode: 0,
        notes: [CompactNote::EMPTY; MAX_NOTES],
    };
}

impl Default for OverlayNoteFrame {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Fills `out` from the note tracker's `notes` of one hop. Member frequency and level come from
/// `partials`, the partial slice of the SAME hop (the one the notes were built from), looked up
/// by id: `Note::members` holds `Partial::id + 1`, 0 = no member. A member id missing from
/// `partials` (a coasting note's old partial) gets `NOTE_MEMBER_ABSENT`; nothing indexes out of
/// range. At most `MAX_NOTES` notes are copied. Leaves `out.source` / `out.sc_mode` untouched.
/// Never allocates. The member lookup is a brute-force linear scan: worst case 16 notes x 32
/// members x 256 partials = 131 072 compares, measured at about 43 us per hop. It only runs in
/// the Notes view (and a realistic frame is far below the worst case).
pub fn fill_overlay_note_frame(
    out: &mut OverlayNoteFrame,
    hop: u64,
    sr: f32,
    fft_size: u32,
    notes: &[Note],
    partials: &[Partial],
) {
    let n = notes.len().min(MAX_NOTES);
    out.hop = hop;
    out.sample_rate = sr;
    out.fft_size = fft_size;
    out.count = n as u16;
    for (dst, src) in out.notes.iter_mut().zip(&notes[..n]) {
        dst.id = src.id;
        dst.f0_hz = src.f0_hz;
        dst.level_db = src.level_db;
        dst.harmonic_count = src.harmonic_count;
        dst.state = src.state;
        dst.confidence = src.confidence;
        for (m, &id1) in dst.members.iter_mut().zip(&src.members) {
            *m = match id1.checked_sub(1).and_then(|id| partials.iter().find(|p| p.id == id)) {
                Some(p) => (p.freq_hz, amp_to_db(p.amp)),
                None => NOTE_MEMBER_ABSENT,
            };
        }
    }
}

/// What the ring carries: one hop of partials (Partials view) or of notes (Notes view).
#[derive(Clone, Copy)]
pub enum OverlayItem {
    Partials(OverlayFrame),
    Notes(OverlayNoteFrame),
}

impl OverlayItem {
    pub fn hop(&self) -> u64 {
        match self {
            Self::Partials(f) => f.hop,
            Self::Notes(f) => f.hop,
        }
    }

    pub fn source(&self) -> u8 {
        match self {
            Self::Partials(f) => f.source,
            Self::Notes(f) => f.source,
        }
    }

    pub fn sc_mode(&self) -> u8 {
        match self {
            Self::Partials(f) => f.sc_mode,
            Self::Notes(f) => f.sc_mode,
        }
    }
}

/// Everything about a hop that is not the tracker output.
#[derive(Clone, Copy, Debug)]
pub struct OverlayHopMeta {
    pub hop: u64,
    pub sample_rate: f32,
    pub fft_size: u32,
    /// `OverlaySource as u8`.
    pub source: u8,
    /// 0 = Mono, 1 = Stereo sidechain tracking.
    pub sc_mode: u8,
}

/// Owns the two scratch frames the audio thread fills each overlay hop, so nothing is built on
/// the stack or allocated per hop. One `publish` per hop pushes exactly one item: a `Notes`
/// frame in the Notes view, else a `Partials` frame, never both.
pub struct OverlayPublisher {
    frame: Box<OverlayFrame>,
    note_frame: Box<OverlayNoteFrame>,
}

impl Default for OverlayPublisher {
    fn default() -> Self {
        Self::new()
    }
}

impl OverlayPublisher {
    pub fn new() -> Self {
        Self { frame: Box::new(OverlayFrame::EMPTY), note_frame: Box::new(OverlayNoteFrame::EMPTY) }
    }

    /// Fills the frame for this hop and pushes it. `partials` / `notes` are the tracker output
    /// of the selected source for the same hop (`notes` is only read in the Notes view).
    /// Returns false when the ring was full (the item is dropped; never blocks, never
    /// allocates).
    pub fn publish(
        &mut self,
        tx: &mut rtrb::Producer<OverlayItem>,
        notes_view: bool,
        meta: &OverlayHopMeta,
        partials: &[Partial],
        notes: &[Note],
    ) -> bool {
        let item = if notes_view {
            let f = &mut *self.note_frame;
            fill_overlay_note_frame(f, meta.hop, meta.sample_rate, meta.fft_size, notes, partials);
            f.source = meta.source;
            f.sc_mode = meta.sc_mode;
            OverlayItem::Notes(*f)
        } else {
            let f = &mut *self.frame;
            fill_overlay_frame(f, meta.hop, meta.sample_rate, meta.fft_size, partials);
            f.source = meta.source;
            f.sc_mode = meta.sc_mode;
            OverlayItem::Partials(*f)
        };
        tx.push(item).is_ok()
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

/// The live note-matching tolerance in cents from the raw GUI value: clamped to the dev range
/// 10..=60; NaN falls back to the `NoteConfig` default (30). Wait-free.
pub fn note_tol_from_live(raw: f32) -> f32 {
    if raw.is_nan() { 30.0 } else { raw.clamp(10.0, 60.0) }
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
