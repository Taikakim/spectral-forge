//! Task 3: lazy partial-tracker bank, gate, and `ctx.partials` plumbing.

mod common;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use num_complex::Complex;
use spectral_forge::dsp::{
    fx_matrix::FxMatrix,
    modules::{
        module_spec, ModuleContext, ModuleType, RouteMatrix, SpectralModule, MAX_MATRIX_ROWS,
        MAX_SLOTS,
    },
    partial_tracker::{
        notes_gate, partials_gate, sc_partials_gate, OverlayHopClock, Partial, PartialState,
        PartialTrackerBank, ScTrackMode, TrackerConfig,
    },
    pipeline::MAX_NUM_BINS,
};
use spectral_forge::dsp::note_tracker::{Note, NoteConfig};
use spectral_forge::dsp::pitch_hub::HubRequests;

const NONE: HubRequests = HubRequests {
    spectrum: false,
    notes: false,
    sc_notes: false,
    midi: false,
    main_notes_for_by_note: false,
};
use spectral_forge::params::{FxChannelTarget, StereoLink};

const SENTINEL: u32 = 0xDEAD_BEEF;

fn sine(f_hz: f64, sr: f64, amp: f64, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (amp * (std::f64::consts::TAU * f_hz * i as f64 / sr).sin()) as f32)
        .collect()
}

fn types_with(slot0: ModuleType) -> [ModuleType; 9] {
    let mut t = [ModuleType::Empty; 9];
    t[0] = slot0;
    t[8] = ModuleType::Master;
    t
}

// ── gate ────────────────────────────────────────────────────────────────────

#[test]
fn gate_off_when_no_slot_needs_and_overlay_hidden() {
    for ty in [
        ModuleType::Empty, ModuleType::Dynamics, ModuleType::Freeze, ModuleType::Harmonic,
        ModuleType::Punch, ModuleType::Master,
    ] {
        assert!(!module_spec(ty).needs_partials, "{ty:?} must not declare needs_partials yet");
        assert!(!partials_gate(&types_with(ty), false, NONE), "gate on for {ty:?}");
    }
}

#[test]
fn gate_on_with_overlay() {
    assert!(partials_gate(&types_with(ModuleType::Empty), true, NONE));
    assert!(partials_gate(&types_with(ModuleType::Dynamics), true, NONE));
}

// ── bank ────────────────────────────────────────────────────────────────────

fn feed(bank: &mut PartialTrackerBank, frames: &[Vec<Complex<f32>>], cfg: &TrackerConfig) -> Vec<Partial> {
    let mut last = Vec::new();
    for f in frames {
        last = bank.process_main(0, f, cfg).to_vec();
    }
    last
}

#[test]
fn bank_rising_edge_resets() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let cfg = TrackerConfig::default();
    let frames = common::stft_frames(&sine(1000.0, sr as f64, 0.5, n * 12), n);
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);

    bank.begin_block(true, false);
    let before = feed(&mut bank, &frames[..8], &cfg);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].id, 0);
    assert!(before[0].age >= 5);

    // Ten inactive blocks: the tracker is not run.
    for _ in 0..10 {
        bank.begin_block(false, false);
    }
    // Reactivate: a rising edge resets, so the first hop is a fresh Born track with
    // ID 0 again and nothing is Coasting.
    bank.begin_block(true, false);
    let first = bank.process_main(0, &frames[8], &cfg).to_vec();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id, 0, "ids restart after the rising edge");
    assert_eq!(first[0].state, PartialState::Born);
    assert_eq!(first[0].age, 0, "fresh track, not the old one");
    assert!(first.iter().all(|p| p.state != PartialState::Coasting));

    // Staying active does not reset.
    bank.begin_block(true, false);
    let next = bank.process_main(0, &frames[9], &cfg).to_vec();
    assert_eq!(next[0].id, 0);
    assert_eq!(next[0].age, 1);
}

#[test]
fn bank_reset_on_fft_change() {
    let sr = 48_000.0f32;
    let cfg = TrackerConfig::default();
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, 2048);
    bank.begin_block(true, false);
    let f2048 = common::stft_frames(&sine(1000.0, sr as f64, 0.5, 2048 * 10), 2048);
    assert_eq!(feed(&mut bank, &f2048, &cfg).len(), 1);

    bank.reset(sr, 4096);
    assert!(bank.main_partials(0).is_empty());
    assert!(bank.main_partials(1).is_empty());

    let f4096 = common::stft_frames(&sine(1000.0, sr as f64, 0.5, 4096 * 10), 4096);
    let out = feed(&mut bank, &f4096, &cfg);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].id, 0);
    assert!((out[0].freq_hz - 1000.0).abs() < 5.0, "freq {}", out[0].freq_hz);
    assert_eq!(bank.main_partials(0).len(), 1);
}

#[test]
fn bank_channels_are_independent() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let cfg = TrackerConfig::default();
    let fa = common::stft_frames(&sine(1000.0, sr as f64, 0.5, n * 8), n);
    let fb = common::stft_frames(&sine(3000.0, sr as f64, 0.5, n * 8), n);
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    bank.begin_block(true, false);
    for (a, b) in fa.iter().zip(&fb) {
        bank.process_main(0, a, &cfg);
        bank.process_main(1, b, &cfg);
    }
    assert!((bank.main_partials(0)[0].freq_hz - 1000.0).abs() < 5.0);
    assert!((bank.main_partials(1)[0].freq_hz - 3000.0).abs() < 5.0);
}

// ── final fix wave: overlay hop gaps across tracker resets ─────────────────

/// Runs `blocks` through a bank + hop clock the way the pipeline does: one `begin_block`
/// per block, then for each main hop `clock.next` (always) and a "push" only while the
/// gate is on. Returns the pushed (hop, first id) pairs.
fn drive(
    bank: &mut PartialTrackerBank,
    clock: &mut OverlayHopClock,
    frames: &mut std::slice::Iter<'_, Vec<Complex<f32>>>,
    blocks: &[(bool, usize)],
    pushed: &mut Vec<(u64, u32)>,
) {
    let cfg = TrackerConfig::default();
    for &(gate, hops) in blocks {
        bank.begin_block(gate, false);
        for _ in 0..hops {
            let f = frames.next().unwrap();
            if gate {
                bank.process_main(0, f, &cfg);
            }
            let hop = clock.next(0, bank.epoch());
            if gate {
                let id = bank.main_partials(0).first().map_or(u32::MAX, |p| p.id);
                pushed.push((hop, id));
            }
        }
    }
}

#[test]
fn overlay_hop_gaps_after_bank_reset() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let frames = common::stft_frames(&sine(1000.0, sr as f64, 0.5, n * 20), n);
    let mut it = frames.iter();
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    let mut clock = OverlayHopClock::default();
    let mut pushed = Vec::new();
    drive(&mut bank, &mut clock, &mut it, &[(true, 6)], &mut pushed);
    let last = pushed.last().unwrap().0;
    // Consecutive while nothing resets.
    assert!(pushed.windows(2).all(|w| w[1].0 == w[0].0 + 1), "{pushed:?}");
    // Hard reset between blocks (clear_state / host reset): ids restart at 0.
    bank.reset(sr, n);
    let e = bank.epoch();
    drive(&mut bank, &mut clock, &mut it, &[(true, 1)], &mut pushed);
    let next = pushed.last().unwrap().0;
    assert_ne!(next, last + 1, "frame after a reset looks consecutive");
    assert!(next > last);
    assert_eq!(bank.epoch(), e);
}

#[test]
fn overlay_hop_gaps_after_gate_rising_edge_without_missed_hops() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let frames = common::stft_frames(&sine(1000.0, sr as f64, 0.5, n * 20), n);
    let mut it = frames.iter();
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    let mut clock = OverlayHopClock::default();
    let mut pushed = Vec::new();
    // Gate on, then off for a hop-less block (small host buffer), then on again: the
    // rising edge resets the trackers although no main hop was missed.
    drive(&mut bank, &mut clock, &mut it, &[(true, 4), (false, 0), (true, 1)], &mut pushed);
    let (a, b) = (pushed[3].0, pushed[4].0);
    assert_ne!(b, a + 1, "{pushed:?}");
    // Gate off for hops (heartbeat lapse): those hops still advance the counter.
    let mut pushed2 = Vec::new();
    drive(&mut bank, &mut clock, &mut it, &[(false, 3), (true, 1)], &mut pushed2);
    assert!(pushed2[0].0 >= b + 4, "{pushed2:?}");
}

#[test]
fn bank_epoch_changes_only_on_resets() {
    let mut bank = PartialTrackerBank::new();
    bank.reset(48_000.0, 2048);
    let e0 = bank.epoch();
    bank.begin_block(true, false);
    let e1 = bank.epoch();
    assert_ne!(e1, e0, "main rising edge");
    bank.begin_block(true, false);
    assert_eq!(bank.epoch(), e1, "steady gate");
    bank.begin_block(true, true);
    let e2 = bank.epoch();
    assert_ne!(e2, e1, "sidechain rising edge");
    bank.begin_block(true, true);
    assert_eq!(bank.epoch(), e2);
}

// ── final fix wave: sidechain tracking gate ────────────────────────────────

#[test]
fn sc_gate_follows_overlay_source_not_main_gate() {
    let empty = types_with(ModuleType::Empty);
    // Overlay open on a main source: main gate on, sidechain trackers off.
    assert!(partials_gate(&empty, true, NONE));
    assert!(!sc_partials_gate(&empty, true, false, true, NONE));
    // Overlay open on a sidechain source with aux present: on.
    assert!(sc_partials_gate(&empty, true, true, true, NONE));
    // No aux input: off. Overlay closed: off.
    assert!(!sc_partials_gate(&empty, true, true, false, NONE));
    assert!(!sc_partials_gate(&empty, false, true, true, NONE));
    for ty in [ModuleType::Dynamics, ModuleType::Freeze, ModuleType::Harmonic] {
        assert_eq!(
            sc_partials_gate(&types_with(ty), false, false, true, NONE),
            module_spec(ty).needs_partials,
        );
    }
}

#[test]
fn sc_tracking_switched_on_mid_stream_starts_clean() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let mut cfg = TrackerConfig::default();
    cfg.sc_mode = ScTrackMode::Mono;
    let frames = common::stft_frames(&sine(1000.0, sr as f64, 0.5, n * 12), n);
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    // Sidechain tracked for a while.
    bank.begin_block(true, true);
    for f in &frames[..6] {
        bank.process_sc_mono(f, f, &cfg);
    }
    assert_eq!(bank.sc_frame(0, 0).len(), 1);
    // Sidechain gate off (overlay switched to a main source): no sidechain partials.
    bank.begin_block(true, false);
    assert!(bank.sc_frame(0, 0).is_empty());
    // Switched back on, ring still empty this block (sidechain STFT completed no hop):
    // the fallback returns the freshly reset tracker's (empty) partials, not stale ones.
    bank.begin_block(true, true);
    assert_eq!(bank.sc_len(), 0);
    assert!(bank.sc_frame(0, 0).is_empty());
    assert!(bank.sc_frame(0, 1).is_empty());
    // First sidechain hop: a fresh Born track with id 0.
    bank.process_sc_mono(&frames[6], &frames[6], &cfg);
    let p = bank.sc_frame(0, 1);
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].id, p[0].state), (0, PartialState::Born));
}

// ── ctx probe ───────────────────────────────────────────────────────────────

/// Publishes the id of the first partial in `ctx.partials` (0xFFFF_FFFF when `Some` but
/// empty, 0 when `None`). It always overwrites the sentinel, so a read of the sentinel
/// means the probe never ran. State lives in an `Arc`, not a static, so tests run in parallel.
struct PartialsProbe {
    seen: Arc<AtomicU32>,
}

impl SpectralModule for PartialsProbe {
    fn process(
        &mut self,
        _channel: usize,
        _stereo_link: StereoLink,
        _target: FxChannelTarget,
        _bins: &mut [Complex<f32>],
        _sidechain: Option<&[f32]>,
        _curves: &[&[f32]],
        suppression_out: &mut [f32],
        _physics: Option<&mut spectral_forge::dsp::bin_physics::BinPhysics>,
        ctx: &ModuleContext<'_>,
    ) {
        let v = match ctx.partials {
            Some(p) => p.first().map(|p| p.id).unwrap_or(0xFFFF_FFFF),
            None => 0, // distinct from SENTINEL: proves the probe ran
        };
        self.seen.store(v, Ordering::SeqCst);
        suppression_out.fill(0.0);
    }

    fn reset(&mut self, _sample_rate: f32, _fft_size: usize) {}
    fn module_type(&self) -> ModuleType { ModuleType::Gain }
    fn num_curves(&self) -> usize { 0 }
}

fn run_probe(partials: Option<&[Partial]>) -> u32 {
    let (fft_size, sample_rate) = (2048usize, 48_000.0f32);
    let num_bins = fft_size / 2 + 1;
    let seen = Arc::new(AtomicU32::new(SENTINEL));

    let mut types = [ModuleType::Empty; 9];
    types[8] = ModuleType::Master;
    let mut fm = FxMatrix::new(sample_rate, fft_size, &types);
    fm.slots[0] = Some(Box::new(PartialsProbe { seen: seen.clone() }));

    let mut rm = RouteMatrix::default();
    rm.send = [[0.0f32; MAX_SLOTS]; MAX_MATRIX_ROWS];
    rm.send[0][8] = 1.0;

    let mut ctx = ModuleContext::new(sample_rate, fft_size, num_bins, 10.0, 100.0, 0.0, 0.0, false, false);
    ctx.partials = partials;

    let curves: Vec<Vec<Vec<f32>>> = (0..9)
        .map(|_| (0..7).map(|_| vec![1.0f32; MAX_NUM_BINS]).collect())
        .collect();
    let sc: [Option<&[f32]>; 9] = [None; 9];
    let targets = [FxChannelTarget::All; 9];
    let mut supp = vec![0.0f32; num_bins];
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(1.0, 0.0); num_bins];

    fm.process_hop(
        0, StereoLink::Linked, &mut bins, &sc, &targets, &curves, &rm, &ctx, &mut supp, num_bins,
        true,
    );
    seen.load(Ordering::SeqCst)
}

#[test]
fn probe_reads_partial_id_when_present() {
    let p = Partial {
        id: 42,
        freq_hz: 1000.0,
        amp: 0.5,
        slope_hz_s: 0.0,
        age: 3,
        state: PartialState::Active,
        noisiness: 0.0,
        low_k: 0,
        high_k: 1024,
    };
    assert_eq!(run_probe(Some(&[p])), 42);
}

#[test]
fn probe_observes_none_when_ctx_has_none() {
    // The probe overwrites the sentinel with 0 when ctx.partials is None.
    assert_eq!(run_probe(None), 0);
}

#[test]
fn context_new_has_no_partials() {
    let ctx = ModuleContext::new(48_000.0, 2048, 1025, 10.0, 100.0, 0.0, 0.0, false, false);
    assert!(ctx.partials.is_none());
    assert!(ctx.sc_partials.is_none());
}

// ── notes (stage 2): gate, bank, ctx ───────────────────────────────────────

/// Every `ModuleType`, for gate sweeps.
const ALL_TYPES: [ModuleType; 20] = [
    ModuleType::Empty, ModuleType::Dynamics, ModuleType::Freeze, ModuleType::PhaseSmear,
    ModuleType::Contrast, ModuleType::Gain, ModuleType::MidSide,
    ModuleType::TransientSustainedSplit, ModuleType::Harmonic, ModuleType::Future,
    ModuleType::Punch, ModuleType::Rhythm, ModuleType::Geometry, ModuleType::Modulate,
    ModuleType::Circuit, ModuleType::Life, ModuleType::Past, ModuleType::Kinetics,
    ModuleType::Harmony, ModuleType::Master,
];

#[test]
fn notes_gate_truth_table() {
    // Slot side: follows `needs_notes` (false for every module today); overlay side: the caller
    // passes `overlay_active && view == Notes`.
    for ty in ALL_TYPES {
        let t = types_with(ty);
        assert_eq!(notes_gate(&t, false, NONE), module_spec(ty).needs_notes, "{ty:?}");
        assert!(notes_gate(&t, true, NONE), "overlay Notes view opens the gate for {ty:?}");
    }
    // (overlay_active, view == Notes) -> (partials gate, notes gate). The Notes view needs the
    // overlay, so (false, true) cannot occur; the Partials view runs the partials only.
    let empty = types_with(ModuleType::Empty);
    for (overlay_active, notes_view, partials, notes) in [
        (false, false, false, false),
        (true, false, true, false),
        (true, true, true, true),
    ] {
        assert_eq!(partials_gate(&empty, overlay_active, NONE), partials);
        assert_eq!(notes_gate(&empty, notes_view, NONE), notes);
    }
}

#[test]
fn needs_notes_implies_the_partial_gates() {
    // Whatever opens the notes gate also opens the partials gate (slot or overlay side), and a
    // slot that needs notes opens the sidechain partial gate when an aux input is present.
    for ty in ALL_TYPES {
        let t = types_with(ty);
        for overlay_active in [false, true] {
            for notes_view in [false, true] {
                if notes_view && !overlay_active {
                    continue;
                }
                if notes_gate(&t, notes_view, NONE) {
                    assert!(partials_gate(&t, overlay_active || module_spec(ty).needs_notes, NONE));
                    if module_spec(ty).needs_notes {
                        assert!(partials_gate(&t, false, NONE), "{ty:?}");
                        assert!(sc_partials_gate(&t, false, false, true, NONE), "{ty:?}");
                    }
                }
            }
        }
    }
}

/// A saw-like stack of harmonics of `f0`, `nh` of them, 1/h amplitudes.
fn stack_signal(f0: f64, nh: usize, sr: f64, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            (1..=nh)
                .map(|h| 0.2 / h as f64 * (std::f64::consts::TAU * f0 * h as f64 * i as f64 / sr).sin())
                .sum::<f64>() as f32
        })
        .collect()
}

#[test]
fn bank_notes_run_only_when_gated_and_reset_on_rising_edge() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let cfg = TrackerConfig::default();
    let frames = common::stft_frames(&stack_signal(220.0, 8, sr as f64, n * 40), n);
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);

    // Partials on, notes gate closed: the note layer does not run, nothing to read.
    bank.begin_block(true, false);
    bank.begin_block_notes(false, false);
    for f in &frames[..12] {
        bank.process_main(0, f, &cfg);
    }
    assert!(!bank.main_partials(0).is_empty());
    assert!(bank.main_notes(0).is_empty());

    // Gate opens (rising edge): notes appear within a few hops, ids start at 0.
    bank.begin_block(true, false);
    let e0 = bank.epoch();
    bank.begin_block_notes(true, false);
    assert_ne!(bank.epoch(), e0, "notes rising edge is a reset");
    let mut first_id = None;
    for f in &frames[12..30] {
        bank.process_main(0, f, &cfg);
        let notes = bank.process_main_notes(0);
        if first_id.is_none() {
            first_id = notes.first().map(|n| n.id);
        }
    }
    assert_eq!(first_id, Some(0));
    let n0: Note = bank.main_notes(0)[0];
    assert!((n0.f0_hz / 220.0 - 1.0).abs() < 0.01, "{n0:?}");
    assert_eq!(bank.main_notes(0).len(), 1);

    // Steady gate: no reset, same note id.
    let e1 = bank.epoch();
    bank.begin_block(true, false);
    bank.begin_block_notes(true, false);
    assert_eq!(bank.epoch(), e1);
    bank.process_main(0, &frames[30], &cfg);
    assert_eq!(bank.process_main_notes(0)[0].id, n0.id);

    // Gate off for a block, on again: the trackers restart (ids from 0, no stale notes).
    bank.begin_block(true, false);
    bank.begin_block_notes(false, false);
    bank.begin_block(true, false);
    bank.begin_block_notes(true, false);
    assert!(bank.main_notes(0).is_empty(), "stale notes survived the gap");
}

#[test]
fn bank_resets_notes_with_the_partial_trackers() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let cfg = TrackerConfig::default();
    let frames = common::stft_frames(&stack_signal(220.0, 8, sr as f64, n * 40), n);
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    bank.begin_block(true, false);
    bank.begin_block_notes(true, false);
    for f in &frames[..20] {
        bank.process_main(0, f, &cfg);
        bank.process_main_notes(0);
    }
    assert_eq!(bank.main_notes(0).len(), 1);
    // A hard reset (FFT size change, clear_state) drops the notes together with the partials.
    bank.reset(sr, 4096);
    assert!(bank.main_notes(0).is_empty());
    assert!(bank.main_notes(1).is_empty());
    assert!(bank.sc_notes_frame(0, 0).is_empty());
}

#[test]
fn sidechain_notes_follow_the_ring_and_mode_switch() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let mut cfg = TrackerConfig::default();
    cfg.sc_mode = ScTrackMode::Mono;
    let frames = common::stft_frames(&stack_signal(330.0, 8, sr as f64, n * 40), n);
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    // Sidechain partials on, sidechain notes off: empty frames.
    bank.begin_block(true, true);
    bank.begin_block_notes(true, false);
    bank.process_sc_mono(&frames[0], &frames[0], &cfg);
    assert!(bank.sc_notes_frame(0, 0).is_empty());

    // Notes on: a block of 4 hops fills the ring; hop i is read back by index, both channels
    // see the same (mono) frames.
    for blk in 0..6 {
        bank.begin_block(true, true);
        bank.begin_block_notes(true, true);
        for h in 0..4 {
            bank.process_sc_mono(&frames[blk * 4 + h], &frames[blk * 4 + h], &cfg);
        }
    }
    let last = bank.sc_notes_frame(3, 0);
    assert_eq!(last.len(), 1, "{last:?}");
    assert!((last[0].f0_hz / 330.0 - 1.0).abs() < 0.01);
    assert_eq!(bank.sc_notes_frame(3, 1)[0].id, last[0].id);
    // The index clamps to the last stored hop.
    assert_eq!(bank.sc_notes_frame(99, 0)[0].id, last[0].id);

    // Mono -> Stereo restarts the sidechain trackers and their notes.
    let id_before = last[0].id;
    cfg.sc_mode = ScTrackMode::Stereo;
    bank.begin_block(true, true);
    bank.begin_block_notes(true, true);
    bank.process_sc(0, &frames[24], &cfg);
    bank.process_sc(1, &frames[24], &cfg);
    assert!(bank.sc_notes_frame(0, 0).is_empty(), "stale notes after the mode switch");
    let _ = id_before;
}

/// Publishes what `ctx.notes` / `ctx.sc_notes` look like: id + 1 of the first note, 0xFFFF_FFFF
/// when `Some` but empty, 0 when `None`; same for the sidechain in `seen_sc`.
struct NotesProbe {
    seen: Arc<AtomicU32>,
    seen_sc: Arc<AtomicU32>,
}

impl SpectralModule for NotesProbe {
    fn process(
        &mut self,
        _channel: usize,
        _stereo_link: StereoLink,
        _target: FxChannelTarget,
        _bins: &mut [Complex<f32>],
        _sidechain: Option<&[f32]>,
        _curves: &[&[f32]],
        suppression_out: &mut [f32],
        _physics: Option<&mut spectral_forge::dsp::bin_physics::BinPhysics>,
        ctx: &ModuleContext<'_>,
    ) {
        let enc = |n: Option<&[Note]>| match n {
            Some(n) => n.first().map(|n| n.id + 1).unwrap_or(0xFFFF_FFFF),
            None => 0,
        };
        self.seen.store(enc(ctx.notes), Ordering::SeqCst);
        self.seen_sc.store(enc(ctx.sc_notes), Ordering::SeqCst);
        suppression_out.fill(0.0);
    }

    fn reset(&mut self, _sample_rate: f32, _fft_size: usize) {}
    fn module_type(&self) -> ModuleType { ModuleType::Gain }
    fn num_curves(&self) -> usize { 0 }
}

fn run_notes_probe(notes: Option<&[Note]>, sc_notes: Option<&[Note]>) -> (u32, u32) {
    let (fft_size, sample_rate) = (2048usize, 48_000.0f32);
    let num_bins = fft_size / 2 + 1;
    let (seen, seen_sc) = (Arc::new(AtomicU32::new(SENTINEL)), Arc::new(AtomicU32::new(SENTINEL)));
    let mut types = [ModuleType::Empty; 9];
    types[8] = ModuleType::Master;
    let mut fm = FxMatrix::new(sample_rate, fft_size, &types);
    fm.slots[0] = Some(Box::new(NotesProbe { seen: seen.clone(), seen_sc: seen_sc.clone() }));
    let mut rm = RouteMatrix::default();
    rm.send = [[0.0f32; MAX_SLOTS]; MAX_MATRIX_ROWS];
    rm.send[0][8] = 1.0;
    let mut ctx = ModuleContext::new(sample_rate, fft_size, num_bins, 10.0, 100.0, 0.0, 0.0, false, false);
    ctx.notes = notes;
    ctx.sc_notes = sc_notes;
    let curves: Vec<Vec<Vec<f32>>> = (0..9)
        .map(|_| (0..7).map(|_| vec![1.0f32; MAX_NUM_BINS]).collect())
        .collect();
    let sc: [Option<&[f32]>; 9] = [None; 9];
    let targets = [FxChannelTarget::All; 9];
    let mut supp = vec![0.0f32; num_bins];
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(1.0, 0.0); num_bins];
    fm.process_hop(
        0, StereoLink::Linked, &mut bins, &sc, &targets, &curves, &rm, &ctx, &mut supp, num_bins,
        true,
    );
    (seen.load(Ordering::SeqCst), seen_sc.load(Ordering::SeqCst))
}

#[test]
fn ctx_notes_none_when_ungated_some_when_gated() {
    // Ungated: `None` for both.
    assert_eq!(run_notes_probe(None, None), (0, 0));
    // Gated, nothing found: `Some(&[])` (distinct from `None`).
    assert_eq!(run_notes_probe(Some(&[]), Some(&[])), (0xFFFF_FFFF, 0xFFFF_FFFF));
    // Gated with notes: the first note's id is visible, per input.
    let mut a = Note::EMPTY;
    a.id = 6;
    let mut b = Note::EMPTY;
    b.id = 9;
    assert_eq!(run_notes_probe(Some(&[a]), Some(&[b])), (7, 10));
}

#[test]
fn context_new_has_no_notes() {
    let ctx = ModuleContext::new(48_000.0, 2048, 1025, 10.0, 100.0, 0.0, 0.0, false, false);
    assert!(ctx.notes.is_none());
    assert!(ctx.sc_notes.is_none());
    let _ = NoteConfig::default();
}

// ── Task 14: note frames on the overlay ring ───────────────────────────────

use spectral_forge::bridge::SharedState;
use spectral_forge::dsp::partial_tracker::{
    fill_overlay_note_frame, OverlayHopMeta, OverlayItem, OverlayNoteFrame, OverlayPublisher,
    OverlaySource, NOTE_MEMBER_ABSENT,
};

/// Drives the bank and the publisher the way `Pipeline::process` does for one main channel:
/// partials, notes, then one `publish` per hop, with the view taken from `overlay_view`.
fn publish_stack(sh: &mut SharedState, hops: usize) {
    let (sr, n) = (48_000.0f32, 2048usize);
    let cfg = TrackerConfig::default();
    let frames = common::stft_frames(&stack_signal(220.0, 8, sr as f64, n * (hops + 8)), n);
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    let mut clock = OverlayHopClock::default();
    let mut publisher = OverlayPublisher::new();
    bank.begin_block(true, false);
    bank.begin_block_notes(true, false);
    for f in frames.iter().take(hops) {
        bank.process_main(0, f, &cfg);
        bank.process_main_notes(0);
        let hop = clock.next(0, bank.epoch());
        let notes_view = sh.overlay_view.load(Ordering::Relaxed) == 1;
        let meta = OverlayHopMeta {
            hop,
            sample_rate: sr,
            fft_size: n as u32,
            source: OverlaySource::Main0 as u8,
            sc_mode: 0,
        };
        publisher.publish(&mut sh.overlay_tx, notes_view, &meta, bank.main_partials(0), bank.main_notes(0));
    }
}

#[test]
fn notes_view_receives_note_frames() {
    let mut sh = SharedState::new(2048, 48_000.0);
    sh.overlay_view.store(1, Ordering::Relaxed);
    publish_stack(&mut sh, 30);
    let mut rx = sh.overlay_rx.lock();
    let mut items = Vec::new();
    while let Ok(i) = rx.pop() {
        items.push(i);
    }
    assert_eq!(items.len(), 30, "one item per hop, never both kinds");
    assert!(items.iter().all(|i| matches!(i, OverlayItem::Notes(_))), "Notes view pushes only Notes");
    let OverlayItem::Notes(last) = items.last().unwrap() else { unreachable!() };
    assert_eq!(last.source, OverlaySource::Main0 as u8);
    assert_eq!(last.count, 1);
    let note = last.notes[0];
    assert!((note.f0_hz / 220.0 - 1.0).abs() < 0.01, "{note:?}");
    assert!(note.harmonic_count >= 3);
    // Members carry the partials' frequency and level, harmonic h near h * f0.
    let present = note.members.iter().filter(|m| m.0 > 0.0).count();
    assert!(present >= 3, "{present} members found");
    for (h, m) in note.members.iter().enumerate().filter(|(_, m)| m.0 > 0.0) {
        assert!((m.0 / (note.f0_hz * (h + 1) as f32) - 1.0).abs() < 0.02, "harmonic {} at {} Hz", h + 1, m.0);
        assert!(m.1.is_finite() && m.1 < 0.0);
    }
    // Hops are consecutive.
    let hops: Vec<u64> = items.iter().map(|i| i.hop()).collect();
    assert!(hops.windows(2).all(|w| w[1] == w[0] + 1));
}

#[test]
fn partials_view_still_pushes_partial_frames() {
    let mut sh = SharedState::new(2048, 48_000.0);
    publish_stack(&mut sh, 12);
    let mut rx = sh.overlay_rx.lock();
    let mut n = 0;
    while let Ok(i) = rx.pop() {
        assert!(matches!(i, OverlayItem::Partials(_)));
        n += 1;
    }
    assert_eq!(n, 12);
}

#[test]
fn note_frame_absent_members_use_the_sentinel() {
    // A coasting note keeps member ids that are no longer in the current partials.
    let mk = |id: u32, f: f32, amp: f32| Partial {
        id,
        freq_hz: f,
        amp,
        slope_hz_s: 0.0,
        age: 10,
        state: PartialState::Active,
        noisiness: 0.0,
        low_k: 0,
        high_k: 0,
    };
    let partials = [mk(4, 220.0, 0.1), mk(9, 440.0, 0.05)];
    let mut note = Note::EMPTY;
    note.id = 3;
    note.f0_hz = 220.0;
    note.members[0] = 4 + 1; // present
    note.members[1] = 7 + 1; // vanished
    note.members[2] = 9 + 1; // present
    note.members[3] = u32::MAX; // out-of-range id must not panic
    let mut out = Box::new(OverlayNoteFrame::EMPTY);
    fill_overlay_note_frame(&mut out, 5, 48_000.0, 2048, &[note], &partials);
    assert_eq!(out.count, 1);
    let m = out.notes[0].members;
    assert_eq!(m[0].0, 220.0);
    assert!((m[0].1 - (-20.0)).abs() < 1e-3);
    assert_eq!(m[1], NOTE_MEMBER_ABSENT);
    assert_eq!(m[2].0, 440.0);
    assert_eq!(m[3], NOTE_MEMBER_ABSENT);
    assert_eq!(m[4], NOTE_MEMBER_ABSENT);
    assert!(NOTE_MEMBER_ABSENT.0 == 0.0 && NOTE_MEMBER_ABSENT.1.is_finite());
    // More notes than the frame holds are capped, not a panic.
    let many = vec![note; 40];
    fill_overlay_note_frame(&mut out, 6, 48_000.0, 2048, &many, &partials);
    assert_eq!(out.count as usize, spectral_forge::dsp::note_tracker::MAX_NOTES);
}

// ── pitch hub requests open the gates ──────────────────────────────────────

#[test]
fn hub_requests_open_the_gates() {
    let empty = types_with(ModuleType::Empty);
    let by_note = HubRequests { main_notes_for_by_note: true, ..NONE };
    let notes = HubRequests { notes: true, ..NONE };
    let sc = HubRequests { sc_notes: true, ..NONE };
    let others = [HubRequests { spectrum: true, ..NONE }, HubRequests { midi: true, ..NONE }];
    // Main notes (Notes source or By note) open the note layer and the partials under it.
    for req in [notes, by_note] {
        assert!(notes_gate(&empty, false, req));
        assert!(partials_gate(&empty, false, req));
        // ... but not the sidechain trackers.
        assert!(!sc_partials_gate(&empty, false, false, true, req));
    }
    // Sidechain notes open the sidechain trackers, only with an aux input, and not the main layer.
    assert!(sc_partials_gate(&empty, false, false, true, sc));
    assert!(!sc_partials_gate(&empty, false, false, false, sc), "no aux, no tracker");
    assert!(!notes_gate(&empty, false, sc));
    assert!(!partials_gate(&empty, false, sc));
    // Spectrum and MIDI need no tracker at all.
    for req in others {
        assert!(!notes_gate(&empty, false, req));
        assert!(!partials_gate(&empty, false, req));
        assert!(!sc_partials_gate(&empty, false, false, true, req));
    }
}
