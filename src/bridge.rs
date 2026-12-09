use parking_lot::Mutex;
use std::sync::{Arc, atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize}};
use crate::dsp::partial_tracker::{OverlayItem, OVERLAY_RING_FRAMES};
use triple_buffer::{TripleBuffer, Input as TbInput, Output as TbOutput};
use crate::dsp::modulation_ring::RingStateBank;

pub const NUM_CURVES: usize = 7;
pub const CURVE_THRESHOLD: usize = 0;
pub const CURVE_RATIO:     usize = 1;
pub const CURVE_ATTACK:    usize = 2;
pub const CURVE_RELEASE:   usize = 3;
pub const CURVE_KNEE:      usize = 4;
pub const CURVE_MAKEUP:    usize = 5;
pub const CURVE_MIX:       usize = 6;

pub const NUM_SLOTS: usize = 9;

pub struct SharedState {
    /// Always MAX_NUM_BINS — kept for backward compat; use fft_size for current active bin count.
    pub num_bins: usize,

    /// Current active FFT size (power of 2). GUI reads this to know how many bins are valid.
    pub fft_size: Arc<AtomicUsize>,

    /// curve_tx[slot][curve] = GUI write handle. 9 slots × 7 curves.
    pub curve_tx: Vec<Vec<Arc<Mutex<TbInput<Vec<f32>>>>>>,
    /// curve_rx[slot][curve] = audio-thread read handle.
    pub curve_rx: Vec<Vec<TbOutput<Vec<f32>>>>,

    /// Whether any aux sidechain input is carrying signal.
    pub sidechain_active: Arc<AtomicBool>,

    /// Set by the GUI (Reset to Default confirm) to request a Pipeline::reset()
    /// on the next audio block. Cleared by the audio thread after handling.
    pub reset_requested: Arc<std::sync::atomic::AtomicBool>,

    // Audio → GUI
    pub spectrum_tx:      TbInput<Vec<f32>>,
    pub spectrum_rx:      Arc<Mutex<TbOutput<Vec<f32>>>>,
    pub suppression_tx:   TbInput<Vec<f32>>,
    pub suppression_rx:   Arc<Mutex<TbOutput<Vec<f32>>>>,
    /// SC peak-hold envelope for the currently-edited Gain slot (per-bin f32 magnitudes).
    pub sc_envelope_tx:   TbInput<Vec<f32>>,
    pub sc_envelope_rx:   Arc<Mutex<TbOutput<Vec<f32>>>>,

    pub sample_rate: Arc<AtomicF32>,

    /// Partial-tracker overlay items (partial or note frames, per the overlay view), audio -> GUI. SPSC and lossless until full (a full
    /// ring drops new frames). The GUI drains `overlay_rx` each frame it paints the overlay.
    pub overlay_tx: rtrb::Producer<OverlayItem>,
    pub overlay_rx: Arc<Mutex<rtrb::Consumer<OverlayItem>>>,
    /// The GUI increments this every frame it paints the overlay; the audio thread treats
    /// the overlay as open while it keeps changing (see `overlay_alive`).
    pub overlay_heartbeat: Arc<AtomicU64>,
    /// `OverlaySource` as u8: which tracker's frames the audio thread pushes.
    pub overlay_source: Arc<AtomicU8>,
    /// Which layer the overlay shows: 0 = Partials, 1 = Notes. GUI-written; the audio thread
    /// reads it (relaxed) to decide the notes gate.
    pub overlay_view: Arc<AtomicU8>,
    /// Live tracker dev config, written by the GUI, read once per block.
    /// 0 = Mono, 1 = Stereo.
    pub tracker_sc_mode: Arc<AtomicU8>,
    pub tracker_rel_threshold_db: Arc<AtomicF32>,
    pub tracker_gate_rel: Arc<AtomicF32>,
    pub tracker_coast_hops: Arc<AtomicU32>,
    /// 0 = Greedy, 1 = Hungarian (`MatcherKind`).
    pub tracker_matcher: Arc<AtomicU8>,
    /// 0 = Threshold, 1 = Masking (`Pruning`).
    pub tracker_pruning: Arc<AtomicU8>,
    /// Note layer tolerance in cents (`NoteConfig::tol_cents`), 10..=60, default 30. GUI-written
    /// (Tune panel `Note tol`); the audio thread clamps it into the bank's note config per block.
    pub notes_tol_cents: Arc<AtomicF32>,
    /// Host tempo in BPM, stored once per block by the audio thread (0.0 = unknown).
    /// Read by the overlay's Calm setting.
    pub host_bpm: Arc<AtomicF32>,

    /// Per-node modulation ring state. GUI writes on click; audio thread may
    /// clone for RT-safe read (378-byte copy, no heap).
    pub ring_states: Arc<Mutex<RingStateBank>>,
}

/// The editor's clones of the partial-overlay transport and the live tracker atomics
/// (UI spec §10). Built once from `SharedState` and handed to the editor, like the other
/// `gui_*` handles in `lib.rs`.
#[derive(Clone)]
pub struct OverlayGuiHandles {
    pub overlay_rx: Arc<Mutex<rtrb::Consumer<OverlayItem>>>,
    pub overlay_heartbeat: Arc<AtomicU64>,
    pub overlay_source: Arc<AtomicU8>,
    pub overlay_view: Arc<AtomicU8>,
    pub tracker_sc_mode: Arc<AtomicU8>,
    pub tracker_rel_threshold_db: Arc<AtomicF32>,
    pub tracker_gate_rel: Arc<AtomicF32>,
    pub tracker_coast_hops: Arc<AtomicU32>,
    pub tracker_matcher: Arc<AtomicU8>,
    pub tracker_pruning: Arc<AtomicU8>,
    pub notes_tol_cents: Arc<AtomicF32>,
    pub host_bpm: Arc<AtomicF32>,
}

impl OverlayGuiHandles {
    pub fn from_shared(shared: &SharedState) -> Self {
        Self {
            overlay_rx: shared.overlay_rx.clone(),
            overlay_heartbeat: shared.overlay_heartbeat.clone(),
            overlay_source: shared.overlay_source.clone(),
            overlay_view: shared.overlay_view.clone(),
            tracker_sc_mode: shared.tracker_sc_mode.clone(),
            tracker_rel_threshold_db: shared.tracker_rel_threshold_db.clone(),
            tracker_gate_rel: shared.tracker_gate_rel.clone(),
            tracker_coast_hops: shared.tracker_coast_hops.clone(),
            tracker_matcher: shared.tracker_matcher.clone(),
            tracker_pruning: shared.tracker_pruning.clone(),
            notes_tol_cents: shared.notes_tol_cents.clone(),
            host_bpm: shared.host_bpm.clone(),
        }
    }
}

/// Wait-free f32 atomic using bit-casting.
#[derive(Default)]
pub struct AtomicF32(std::sync::atomic::AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(std::sync::atomic::AtomicU32::new(v.to_bits()))
    }
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(std::sync::atomic::Ordering::Relaxed))
    }
    pub fn store(&self, v: f32) {
        self.0.store(v.to_bits(), std::sync::atomic::Ordering::Relaxed)
    }
}

impl SharedState {
    /// Create a SharedState pre-allocated at MAX_NUM_BINS.
    /// `initial_fft_size` is the default FFT size (stored in the AtomicUsize).
    pub fn new(initial_fft_size: usize, sample_rate: f32) -> Self {
        use crate::dsp::pipeline::MAX_NUM_BINS;
        let zero_bins = vec![0.0f32; MAX_NUM_BINS];

        // Build 9×7 triple buffers at MAX_NUM_BINS, initialized to 1.0 (neutral) for all curves.
        let mut curve_tx = Vec::with_capacity(NUM_SLOTS);
        let mut curve_rx = Vec::with_capacity(NUM_SLOTS);
        for _ in 0..NUM_SLOTS {
            let mut slot_tx = Vec::with_capacity(NUM_CURVES);
            let mut slot_rx = Vec::with_capacity(NUM_CURVES);
            for _ in 0..NUM_CURVES {
                let init = vec![1.0f32; MAX_NUM_BINS];
                let (tx, rx) = TripleBuffer::new(&init).split();
                slot_tx.push(Arc::new(Mutex::new(tx)));
                slot_rx.push(rx);
            }
            curve_tx.push(slot_tx);
            curve_rx.push(slot_rx);
        }

        let (spectrum_tx, spectrum_rx) = TripleBuffer::new(&zero_bins).split();
        let (suppression_tx, suppression_rx) = TripleBuffer::new(&zero_bins).split();
        let (sc_envelope_tx, sc_envelope_rx) = TripleBuffer::new(&zero_bins).split();

        let (overlay_tx, overlay_rx) = rtrb::RingBuffer::new(OVERLAY_RING_FRAMES);
        let cfg_default = crate::dsp::partial_tracker::TrackerConfig::default();

        Self {
            num_bins: MAX_NUM_BINS,
            fft_size: Arc::new(AtomicUsize::new(initial_fft_size)),
            curve_tx,
            curve_rx,
            sidechain_active: Arc::new(AtomicBool::new(false)),
            reset_requested: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            spectrum_tx,
            spectrum_rx: Arc::new(Mutex::new(spectrum_rx)),
            suppression_tx,
            suppression_rx: Arc::new(Mutex::new(suppression_rx)),
            sc_envelope_tx,
            sc_envelope_rx: Arc::new(Mutex::new(sc_envelope_rx)),
            sample_rate: Arc::new(AtomicF32::new(sample_rate)),
            ring_states: Arc::new(Mutex::new(RingStateBank::default())),
            overlay_tx,
            overlay_rx: Arc::new(Mutex::new(overlay_rx)),
            overlay_heartbeat: Arc::new(AtomicU64::new(0)),
            overlay_source: Arc::new(AtomicU8::new(0)),
            overlay_view: Arc::new(AtomicU8::new(0)),
            tracker_sc_mode: Arc::new(AtomicU8::new(0)),
            tracker_rel_threshold_db: Arc::new(AtomicF32::new(cfg_default.rel_threshold_db)),
            tracker_gate_rel: Arc::new(AtomicF32::new(cfg_default.gate_rel)),
            tracker_coast_hops: Arc::new(AtomicU32::new(cfg_default.coast_hops)),
            tracker_matcher: Arc::new(AtomicU8::new(cfg_default.matcher as u8)),
            tracker_pruning: Arc::new(AtomicU8::new(cfg_default.pruning as u8)),
            notes_tol_cents: Arc::new(AtomicF32::new(crate::dsp::note_tracker::NoteConfig::default().tol_cents)),
            host_bpm: Arc::new(AtomicF32::new(0.0)),
        }
    }

    /// The live note tolerance in cents, clamped to 10..=60. Wait-free.
    pub fn note_tol_cents(&self) -> f32 {
        crate::dsp::partial_tracker::note_tol_from_live(self.notes_tol_cents.load())
    }

    /// Snapshot of the live tracker dev config, clamped to its ranges. Wait-free.
    pub fn tracker_config(&self) -> crate::dsp::partial_tracker::TrackerConfig {
        use std::sync::atomic::Ordering::Relaxed;
        crate::dsp::partial_tracker::tracker_config_from_live(
            self.tracker_rel_threshold_db.load(),
            self.tracker_gate_rel.load(),
            self.tracker_coast_hops.load(Relaxed),
            self.tracker_sc_mode.load(Relaxed),
            self.tracker_matcher.load(Relaxed),
            self.tracker_pruning.load(Relaxed),
        )
    }
}
