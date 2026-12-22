//! The pitch hub and the chord ranker must not allocate (audio-thread rule). Same allocator
//! arrangement as `note_tracker_alloc.rs`: debug builds run inside `assert_no_alloc`, release
//! builds install a counting allocator here.

mod common;

use common::pipeline_rig::{process_block_with, rig, tone, B2, BLOCK, D3, G2};
use spectral_forge::dsp::note_tracker::{rank_chords, ChordStabilizer, Note};
use spectral_forge::dsp::partial_tracker::PartialState;
use spectral_forge::dsp::pitch_hub::{ChordSnap, HubRequests, PitchHub, PitchSource};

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
    assert_no_alloc::assert_no_alloc(f);
    0
}

#[cfg(not(debug_assertions))]
fn allocs_in<F: FnOnce()>(f: F) -> usize {
    counting::count(f)
}

fn note(f0: f32, state: PartialState) -> Note {
    Note { f0_hz: f0, level_db: -20.0, confidence: 0.9, age: 50, state, ..Note::EMPTY }
}

#[test]
fn hub_updates_never_allocate() {
    let chord = [
        note(130.813, PartialState::Active),
        note(164.814, PartialState::Born),
        note(195.998, PartialState::Active),
        note(220.0, PartialState::Coasting),
    ];
    let extra = [note(246.94, PartialState::Active)];
    let mut chroma = [0.0f32; 12];
    chroma[0] = 1.0;
    chroma[4] = 0.8;
    chroma[7] = 0.9;
    let mut held = [false; 128];
    held[60] = true;
    held[64] = true;
    held[67] = true;

    let mut hub = PitchHub::new();
    hub.reset(48_000.0, 2048);
    let req = HubRequests { spectrum: true, notes: true, sc_notes: true, midi: true, main_notes_for_by_note: true };
    let mut seen = 0usize;
    let allocs = allocs_in(|| {
        for i in 0..200 {
            // Toggle requests now and then so the clearing path runs too.
            let r = if i % 50 == 49 { HubRequests::default() } else { req };
            hub.begin_block(r);
            for ch in 0..2 {
                hub.update_spectrum(ch, &chroma);
                let (own, ex): (&[Note], &[Note]) = if i % 7 < 4 { (&chord, &extra) } else { (&[], &[]) };
                hub.update_notes(PitchSource::Notes, ch, own, ex);
                hub.update_notes(PitchSource::SidechainNotes, ch, own, &[]);
            }
            hub.update_midi(&held);
            for s in [PitchSource::Spectrum, PitchSource::Notes, PitchSource::SidechainNotes, PitchSource::Midi] {
                for ch in 0..2 {
                    if hub.target(s, ch).is_some() {
                        seen += 1;
                    }
                }
            }
        }
        hub.reset(44_100.0, 4096);
    });
    assert!(seen > 0);
    assert_eq!(allocs, 0, "hub allocated {allocs} times");
}

#[test]
fn rank_chords_and_stabilizer_never_allocate() {
    let mut stab = ChordStabilizer::new();
    let mut strengths = [0.0f32; 12];
    let mut shown = 0usize;
    let allocs = allocs_in(|| {
        for i in 0..200usize {
            strengths = [0.0; 12];
            for pc in [0usize, 4, 7] {
                strengths[(pc + i / 40) % 12] = 0.6;
            }
            let r = rank_chords(&strengths, Some(((i / 40) % 12) as u8));
            if !stab.update(0.0107, &r).is_empty() {
                shown += 1;
            }
        }
    });
    assert!(shown > 0);
    assert_eq!(allocs, 0, "rank_chords / stabilizer allocated {allocs} times");
}

/// The whole pipeline with every pitch source and By note active, main and sidechain input, MIDI
/// keys held: the audio-thread call never allocates (the note layers, the hub and the module
/// context included). Block buffers are built outside the guarded call.
#[test]
fn pipeline_with_every_source_never_allocates() {
    // Pipeline is large; keep it off the default test stack.
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut r = rig(&[
                (0, PitchSource::Spectrum, ChordSnap::ByBin),
                (1, PitchSource::Notes, ChordSnap::ByNote),
                (2, PitchSource::SidechainNotes, ChordSnap::ByBin),
                (3, PitchSource::Midi, ChordSnap::ByNote),
            ]);
            for k in [43u8, 47, 50] {
                r.pipeline.note_on(k);
            }
            let mut allocs = 0usize;
            let mut targets = 0usize;
            // A first stretch outside the guard absorbs one-off lazy initialisation.
            for b in 0..600usize {
                let x = tone(&[G2, B2, D3], b * BLOCK, BLOCK);
                let mut main = [x.clone(), x.clone()];
                let quiet: Vec<f32> = x.iter().map(|v| v * 0.25).collect();
                let mut aux = [quiet.clone(), quiet];
                if b < 20 {
                    process_block_with(&mut r, &mut main, Some(&mut aux), |run| run());
                } else {
                    // Toggle the sidechain input now and then so the gate edges run too.
                    let with_aux = b % 150 < 100;
                    let guard = |run: &mut dyn FnMut()| allocs += allocs_in(|| run());
                    if with_aux {
                        process_block_with(&mut r, &mut main, Some(&mut aux), guard);
                    } else {
                        process_block_with(&mut r, &mut main, None, guard);
                    }
                }
                for s in [PitchSource::Spectrum, PitchSource::Notes, PitchSource::SidechainNotes, PitchSource::Midi] {
                    if r.pipeline.pitch_hub().target(s, 0).is_some() {
                        targets += 1;
                    }
                }
            }
            assert!(targets > 0, "the hub never produced a target; the test did not exercise it");
            assert_eq!(allocs, 0, "Pipeline::process allocated {allocs} times");
        })
        .unwrap()
        .join()
        .unwrap();
}

/// By note on its own: notes and partials in, bins moved, nothing allocated (scratch spectrum and
/// accumulator tables are fixed-size, built in `new`). Both channels (Linked and Independent), PLPV cells present, a note
/// coming and going, the target lost and regained.
#[test]
fn by_note_never_allocates() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::harmony::{HarmonyMode, HarmonyModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::dsp::partial_tracker::Partial;
    use spectral_forge::params::{FxChannelTarget, StereoLink};
    use std::cell::Cell;

    const N: usize = 1025;
    let bin_hz = 48_000.0 / 2048.0;
    let partials: Vec<Partial> = (1..=12u32)
        .map(|h| Partial {
            id: h - 1,
            freq_hz: 226.4 * h as f32,
            amp: 0.1,
            slope_hz_s: 0.0,
            age: 20,
            state: PartialState::Active,
            noisiness: 0.0,
            low_k: ((226.4 * (h as f32 - 0.5)) / bin_hz).ceil() as u32,
            high_k: ((226.4 * (h as f32 + 0.5)) / bin_hz).floor() as u32,
        })
        .collect();
    let mut members = [0u32; 32];
    for (i, m) in members.iter_mut().take(12).enumerate() {
        *m = i as u32 + 1;
    }
    let low = Note { id: 1, f0_hz: 226.4, level_db: -20.0, state: PartialState::Active, members, ..Note::EMPTY };
    let mut members2 = [0u32; 32];
    members2[0] = 2; // shares the partial of low's harmonic 2
    let high = Note { id: 2, f0_hz: 452.8, level_db: -20.0, state: PartialState::Born, members: members2, ..Note::EMPTY };
    let both = [high, low];
    let one = [low];
    let coasting = [Note { state: PartialState::Coasting, ..low }];

    let mut held = [false; 128];
    held[57] = true;
    held[64] = true;
    let mut hub = PitchHub::new();
    hub.begin_block(HubRequests { midi: true, ..Default::default() });
    hub.update_midi(&held);
    let mut none = PitchHub::new();
    none.begin_block(HubRequests { midi: true, ..Default::default() });
    none.update_midi(&[false; 128]);

    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Chordification);
    SpectralModule::set_pitch_source(&mut m, PitchSource::Midi);
    SpectralModule::set_chord_snap(&mut m, ChordSnap::ByNote);

    let ones = vec![1.0f32; N];
    let zeros = vec![0.0f32; N];
    let curves: Vec<&[f32]> = vec![&ones, &zeros, &zeros, &ones, &zeros, &ones];
    let cells: Vec<Cell<f32>> = (0..N).map(|_| Cell::new(0.0)).collect();
    let template: Vec<Complex<f32>> = (0..N).map(|k| Complex::from_polar(0.5 + (k % 7) as f32, k as f32 * 0.3)).collect();
    let mut bins = [template.clone(), template.clone()];
    let mut sup = vec![0.0f32; N];

    let mut changed = 0usize;
    let allocs = allocs_in(|| {
        for hop in 0..300usize {
            let mut ctx = ModuleContext::new(48_000.0, 2048, N, 10.0, 100.0, 0.5, 0.0, false, false);
            ctx.partials = Some(&partials);
            ctx.notes = Some(match hop % 40 {
                0..=19 => &both[..],
                20..=29 => &one[..],
                _ => &coasting[..],
            });
            ctx.pitch = Some(if hop % 90 < 70 { &hub } else { &none });
            if hop % 2 == 0 {
                ctx.unwrapped_phase = Some(&cells);
            }
            // Linked (channel 1 replays channel 0's plan) and Independent (each plans alone).
            let link = if (hop / 50) % 2 == 0 { StereoLink::Linked } else { StereoLink::Independent };
            for (ch, b) in bins.iter_mut().enumerate() {
                b.copy_from_slice(&template);
                m.process(ch, link, FxChannelTarget::All, b, None, &curves, &mut sup, None, &ctx);
                if b[..] != template[..] {
                    changed += 1;
                }
            }
        }
    });
    assert!(changed > 0, "the module never moved anything; the test did not exercise By note");
    assert_eq!(allocs, 0, "By note allocated {allocs} times");
}
