//! `PartialTracker::process_hop` must not allocate (audio-thread rule).
//!
//! In debug builds nih_plug (`assert_process_allocs`) installs
//! `assert_no_alloc::AllocDisabler` as the global allocator, so this binary
//! cannot install its own: the hops run inside `assert_no_alloc`, and any
//! allocation aborts the test binary. In release builds there is no such
//! allocator, so this binary installs a counting one instead.

mod common;

use spectral_forge::dsp::partial_tracker::{MatcherKind, PartialTracker, Pruning, TrackerConfig};

#[cfg(not(debug_assertions))]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub struct Counting;
    pub static ALLOCS: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        pub static ON: Cell<bool> = const { Cell::new(false) };
    }
    fn tick() {
        if ON.with(|c| c.get()) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
    }
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            tick();
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            tick();
            System.dealloc(p, l)
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, s: usize) -> *mut u8 {
            tick();
            System.realloc(p, l, s)
        }
    }
    #[global_allocator]
    static GLOBAL: Counting = Counting;

    /// Runs `f` and returns the number of (de)allocations it made on this thread.
    pub fn count<F: FnOnce()>(f: F) -> usize {
        let before = ALLOCS.load(Ordering::Relaxed);
        ON.with(|c| c.set(true));
        f();
        ON.with(|c| c.set(false));
        ALLOCS.load(Ordering::Relaxed) - before
    }
}

#[cfg(debug_assertions)]
fn allocs_in<F: FnOnce()>(f: F) -> usize {
    // Aborts the process on any (de)allocation inside `f`.
    assert_no_alloc::assert_no_alloc(f);
    0
}

#[cfg(not(debug_assertions))]
fn allocs_in<F: FnOnce()>(f: F) -> usize {
    counting::count(f)
}

#[test]
fn process_hop_does_not_allocate() {
    hops_do_not_allocate(TrackerConfig::default());
}

/// The Hungarian matcher (gate runs, component lists, cost matrix, solver and oversize greedy)
/// runs on the same path.
#[test]
fn process_hop_hungarian_does_not_allocate() {
    hops_do_not_allocate(TrackerConfig { matcher: MatcherKind::Hungarian, ..TrackerConfig::default() });
}

/// Bark masking (peak detection at the floor, mask sweep, SMR flags) on both matchers.
#[test]
fn process_hop_masking_does_not_allocate() {
    hops_do_not_allocate(TrackerConfig { pruning: Pruning::Masking, ..TrackerConfig::default() });
    hops_do_not_allocate(TrackerConfig {
        pruning: Pruning::Masking,
        matcher: MatcherKind::Hungarian,
        ..TrackerConfig::default()
    });
}

fn hops_do_not_allocate(cfg: TrackerConfig) {
    let (sr, n) = (48_000.0f32, 2048usize);
    let len = (n / 4) * 203 + n;
    // Noise (−20 dBFS RMS) plus a 0 dBFS 1 kHz sine, as in noise_chatter_bounded.
    let mut s = 12345u32;
    let a = 0.1 * 3.0f32.sqrt();
    let sig: Vec<f32> = (0..len)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            a * (2.0 * (s as f32 / u32::MAX as f32) - 1.0)
                + (std::f32::consts::TAU * 1000.0 * i as f32 / sr).sin()
        })
        .collect();
    let frames = common::stft_frames(&sig, n);
    assert!(frames.len() >= 200);
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    let mut total = 0usize;
    let mut ended_total = 0usize;
    let mut coast_total = 0usize;
    let mut t_sum = 0.0f32;
    let allocs = allocs_in(|| {
        for fr in frames.iter().take(200) {
            total += tr.process_hop(fr, &cfg).len();
            // The end-reason list and base threshold are read on the same audio path.
            ended_total += tr.ended().len();
            coast_total += tr.coast_starts().len();
            t_sum += tr.base_threshold_db();
        }
    });
    assert!(total > 0);
    assert!(ended_total > 0, "ended() not exercised");
    assert!(coast_total > 0, "coast_starts() not exercised");
    assert!(t_sum.is_finite());
    assert_eq!(allocs, 0, "process_hop allocated {allocs} times");
}

/// Ruling S: the per-hop overlay publish (`fill_overlay_frame` + `overlay_tx.push`) runs on
/// the audio thread and must not allocate, including when the ring is full.
#[test]
fn overlay_fill_and_push_do_not_allocate() {
    use spectral_forge::bridge::SharedState;
    use spectral_forge::dsp::partial_tracker::{
        fill_overlay_frame, OverlayFrame, OverlayItem, OverlaySource, Partial, PartialState,
        MAX_TRACKS, OVERLAY_RING_FRAMES,
    };
    let mut sh = SharedState::new(2048, 48_000.0);
    let partials: Vec<Partial> = (0..MAX_TRACKS as u32)
        .map(|id| Partial {
            id,
            freq_hz: 100.0 + id as f32,
            amp: 0.01,
            slope_hz_s: 0.0,
            age: 1,
            state: PartialState::Active,
            noisiness: 0.0,
            low_k: 0,
            high_k: 0,
        })
        .collect();
    let mut frame = Box::new(OverlayFrame::EMPTY);
    let mut pushed = 0usize;
    let allocs = allocs_in(|| {
        // More pushes than the ring holds, so the full-ring (drop) path runs too.
        for hop in 0..(OVERLAY_RING_FRAMES as u64 + 64) {
            fill_overlay_frame(&mut frame, hop, 48_000.0, 2048, &partials);
            frame.source = OverlaySource::Main1 as u8;
            frame.sc_mode = 1;
            if sh.overlay_tx.push(OverlayItem::Partials(*frame)).is_ok() {
                pushed += 1;
            }
        }
    });
    assert_eq!(pushed, OVERLAY_RING_FRAMES);
    assert_eq!(allocs, 0, "overlay publish allocated {allocs} times");
    let mut rx = sh.overlay_rx.lock();
    let f = rx.pop().unwrap();
    assert_eq!((f.source(), f.sc_mode()), (OverlaySource::Main1 as u8, 1));
}

/// The Notes-view publish (`fill_overlay_note_frame` + push through `OverlayPublisher`) must not
/// allocate either, including with a full ring, absent members and more notes than fit.
#[test]
fn overlay_note_fill_and_push_do_not_allocate() {
    use spectral_forge::bridge::SharedState;
    use spectral_forge::dsp::note_tracker::{Note, MAX_NOTES, MAX_NOTE_HARMONICS};
    use spectral_forge::dsp::partial_tracker::{
        OverlayHopMeta, OverlayItem, OverlayPublisher, Partial, PartialState, MAX_TRACKS,
        OVERLAY_RING_FRAMES,
    };
    let mut sh = SharedState::new(2048, 48_000.0);
    let partials: Vec<Partial> = (0..MAX_TRACKS as u32)
        .map(|id| Partial {
            id,
            freq_hz: 100.0 + id as f32,
            amp: 0.01,
            slope_hz_s: 0.0,
            age: 1,
            state: PartialState::Active,
            noisiness: 0.0,
            low_k: 0,
            high_k: 0,
        })
        .collect();
    // Members: ids spread over the partials, every third one absent from the current slice.
    let notes: Vec<Note> = (0..MAX_NOTES as u32 + 4)
        .map(|n| {
            let mut note = Note::EMPTY;
            note.id = n;
            note.f0_hz = 100.0 + n as f32;
            for h in 0..MAX_NOTE_HARMONICS {
                note.members[h] = if h % 3 == 2 { 100_000 + h as u32 } else { (n * 8 + h as u32) % MAX_TRACKS as u32 + 1 };
            }
            note
        })
        .collect();
    let mut publisher = OverlayPublisher::new();
    let mut pushed = 0usize;
    let allocs = allocs_in(|| {
        for hop in 0..(OVERLAY_RING_FRAMES as u64 + 64) {
            let meta = OverlayHopMeta { hop, sample_rate: 48_000.0, fft_size: 2048, source: 1, sc_mode: 1 };
            if publisher.publish(&mut sh.overlay_tx, true, &meta, &partials, &notes) {
                pushed += 1;
            }
        }
    });
    assert_eq!(pushed, OVERLAY_RING_FRAMES);
    assert_eq!(allocs, 0, "note overlay publish allocated {allocs} times");
    let mut rx = sh.overlay_rx.lock();
    let it = rx.pop().unwrap();
    assert!(matches!(it, OverlayItem::Notes(_)));
    assert_eq!((it.source(), it.sc_mode()), (1, 1));
    // The Partials branch of the same publisher (notes view false), after draining the ring so
    // the full-ring drop path runs here too.
    while rx.pop().is_ok() {}
    drop(rx);
    let mut pushed = 0usize;
    let allocs = allocs_in(|| {
        for hop in 0..(OVERLAY_RING_FRAMES as u64 + 64) {
            let meta = OverlayHopMeta { hop, sample_rate: 48_000.0, fft_size: 2048, source: 2, sc_mode: 0 };
            if publisher.publish(&mut sh.overlay_tx, false, &meta, &partials, &notes) {
                pushed += 1;
            }
        }
    });
    assert_eq!(pushed, OVERLAY_RING_FRAMES);
    assert_eq!(allocs, 0, "partials overlay publish allocated {allocs} times");
    let mut rx = sh.overlay_rx.lock();
    let it = rx.pop().unwrap();
    assert!(matches!(it, OverlayItem::Partials(_)));
    assert_eq!((it.source(), it.sc_mode()), (2, 0));
}

/// The pipeline's path with the notes gate open: the bank runs both main channels' partials and
/// notes, the sidechain (Mono and Stereo, with a mode switch and gate edges, which reset the
/// trackers) fills the note ring, and the contexts' slices are read back. None of it allocates.
#[test]
fn bank_with_notes_gate_open_does_not_allocate() {
    use spectral_forge::dsp::partial_tracker::{PartialTrackerBank, ScTrackMode};
    let (sr, n) = (48_000.0f32, 2048usize);
    let len = (n / 4) * 120 + n;
    // Two voices (a saw-like stack at 220 Hz and 330 Hz) plus a little noise: the finder, linking,
    // births and deaths all run.
    let mut s = 777u32;
    let sig: Vec<f32> = (0..len)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let t = i as f32 / sr;
            let v: f32 = (1..=10)
                .map(|h| {
                    0.05 / h as f32
                        * ((std::f32::consts::TAU * 220.0 * h as f32 * t).sin()
                            + (std::f32::consts::TAU * 330.0 * h as f32 * t).sin())
                })
                .sum();
            v + 0.002 * (2.0 * (s as f32 / u32::MAX as f32) - 1.0)
        })
        .collect();
    let frames = common::stft_frames(&sig, n);
    assert!(frames.len() >= 100);
    let mut cfg = TrackerConfig::default();
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    let mut seen = 0usize;
    let allocs = allocs_in(|| {
        for (i, fr) in frames.iter().take(100).enumerate() {
            // A gate edge and a sidechain mode switch mid-run exercise the reset paths.
            let gate = i % 40 < 30;
            cfg.sc_mode = if i < 50 { ScTrackMode::Mono } else { ScTrackMode::Stereo };
            bank.begin_block(true, true);
            bank.begin_block_notes(gate, gate);
            if cfg.sc_mode == ScTrackMode::Mono {
                bank.process_sc_mono(fr, fr, &cfg);
            } else {
                bank.process_sc(0, fr, &cfg);
                bank.process_sc(1, fr, &cfg);
            }
            for ch in 0..2 {
                bank.process_main(ch, fr, &cfg);
                if gate {
                    seen += bank.process_main_notes(ch).len();
                    seen += bank.main_notes(ch).len();
                    seen += bank.sc_notes_frame(0, ch).len();
                }
            }
        }
    });
    assert!(seen > 0, "no notes were produced");
    assert_eq!(allocs, 0, "notes path allocated {allocs} times");
}
