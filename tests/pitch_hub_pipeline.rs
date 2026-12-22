//! The pitch hub inside the real `Pipeline::process`: request gating, the per-hop feed (Linked
//! stereo ruling), source switching, resets. Driven block by block through nih-plug buffers.

mod common;

use common::pipeline_rig::{
    has_target, play_chord, play_until_target, process_block, rig, tone, Rig, B2, BLOCK, D3, FFT, G2, SR,
};
use spectral_forge::bridge::SharedState;
use spectral_forge::dsp::modules::ModuleType;
use spectral_forge::dsp::pipeline::Pipeline;
use spectral_forge::dsp::pitch_hub::{ChordSnap, PitchSource};
use spectral_forge::params::SpectralForgeParams;

#[test]
fn notes_source_reaches_the_hub_linked() {
    let mut r = rig(&[(0, PitchSource::Notes, ChordSnap::ByBin)]);
    play_until_target(&mut r, 0, 400, false, PitchSource::Notes);
    assert!(has_target(&r, PitchSource::Notes, 0), "channel 0 target");
    // Linked: channel 1 reads channel 0's target.
    assert_eq!(
        r.pipeline.pitch_hub().target(PitchSource::Notes, 1),
        r.pipeline.pitch_hub().target(PitchSource::Notes, 0)
    );
    // Only what was requested: no Spectrum, MIDI or sidechain target.
    assert!(r.pipeline.pitch_hub().target(PitchSource::Midi, 0).is_none());
    assert!(r.pipeline.pitch_hub().target(PitchSource::SidechainNotes, 0).is_none());
    assert!(r.pipeline.pitch_hub().target(PitchSource::Spectrum, 0).is_none());
}

#[test]
fn default_source_feeds_only_the_spectrum() {
    let mut r = rig(&[(0, PitchSource::Spectrum, ChordSnap::ByBin)]);
    play_chord(&mut r, 0, 60, false);
    let hub = r.pipeline.pitch_hub();
    assert!(hub.target(PitchSource::Spectrum, 0).is_some());
    assert!(hub.target(PitchSource::Notes, 0).is_none());
    // No note layer, no sidechain work for the default.
    assert!(r.pipeline.partial_bank().main_notes(0).is_empty());
    assert_eq!(r.pipeline.partial_bank().sc_len(), 0);
}

#[test]
fn by_note_runs_the_main_notes_whatever_the_source() {
    let mut r = rig(&[(0, PitchSource::Spectrum, ChordSnap::ByNote)]);
    play_chord(&mut r, 0, 300, false);
    assert!(!r.pipeline.partial_bank().main_notes(0).is_empty(), "By note needs the main notes");
    // The chord itself still comes from the Spectrum, not from the notes.
    assert!(r.pipeline.pitch_hub().target(PitchSource::Spectrum, 0).is_some());
    assert!(r.pipeline.pitch_hub().target(PitchSource::Notes, 0).is_none());
}

#[test]
fn sidechain_notes_without_aux_is_passthrough() {
    // [RF 2] Sidechain notes selected, no aux input: no panic, no sidechain tracker started, no
    // target for the slot to snap to, and the audio comes out exactly as through a chain of empty
    // slots. (Two pipelines do not fit the default test stack.)
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut r = rig(&[(0, PitchSource::SidechainNotes, ChordSnap::ByBin)]);
            let mut empty_types = [ModuleType::Empty; 9];
            empty_types[8] = ModuleType::Master;
            let mut reference = Rig {
                pipeline: Pipeline::new(SR, 2, FFT, &empty_types, 1.0),
                params: SpectralForgeParams::default(),
                shared: SharedState::new(FFT, SR),
            };
            *reference.params.slot_module_types.lock() = empty_types;
            reference.params.migrate_legacy_if_needed();
            reference.params.mix.smoothed.reset(1.0);
            let mut loud = 0.0f32;
            for b in 0..200 {
                let x = tone(&[G2, B2, D3], b * BLOCK, BLOCK);
                let mut out = [x.clone(), x.clone()];
                let mut want = [x.clone(), x];
                process_block(&mut r, &mut out, None);
                process_block(&mut reference, &mut want, None);
                assert_eq!(out, want, "block {b}: output differs from the empty chain");
                loud = loud.max(out[0].iter().fold(0.0, |m, v| m.max(v.abs())));
            }
            assert!(loud > 0.1, "the comparison ran on silence");
            assert_eq!(r.pipeline.partial_bank().sc_len(), 0, "sidechain tracker must not run");
            assert!(r.pipeline.partial_bank().sc_notes_frame(0, 0).is_empty());
            assert!(r.pipeline.pitch_hub().target(PitchSource::SidechainNotes, 0).is_none());
            assert!(r.pipeline.pitch_hub().target(PitchSource::SidechainNotes, 1).is_none());
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn sidechain_notes_with_aux_reach_the_hub() {
    let mut r = rig(&[(0, PitchSource::SidechainNotes, ChordSnap::ByBin)]);
    play_until_target(&mut r, 0, 400, true, PitchSource::SidechainNotes);
    assert!(has_target(&r, PitchSource::SidechainNotes, 0));
    assert!(has_target(&r, PitchSource::SidechainNotes, 1));
    // The main note layer stays off: only the sidechain was asked for.
    assert!(r.pipeline.partial_bank().main_notes(0).is_empty());
}

#[test]
fn midi_waits_for_a_held_key_then_follows_it() {
    // [RF 3]
    let mut r = rig(&[(0, PitchSource::Midi, ChordSnap::ByBin)]);
    play_chord(&mut r, 0, 20, false);
    assert!(r.pipeline.pitch_hub().target(PitchSource::Midi, 0).is_none(), "no keys held");
    for k in [60u8, 64, 67] {
        r.pipeline.note_on(k);
    }
    play_chord(&mut r, 20, 1, false);
    let t = r.pipeline.pitch_hub().target(PitchSource::Midi, 0).expect("snapping from the next block");
    assert_eq!(t.tones, [true, false, false, false, true, false, false, true, false, false, false, false]);
    assert_eq!(t.root_pc, 0);
    for k in [60u8, 64, 67] {
        r.pipeline.note_off(k);
    }
    play_chord(&mut r, 21, 1, false);
    assert!(r.pipeline.pitch_hub().target(PitchSource::Midi, 0).is_none(), "keys released");
}

#[test]
fn switching_source_drops_the_old_chord() {
    // [RF 1] Notes -> MIDI -> Spectrum -> Notes: the old source's state does not survive a switch.
    let mut r = rig(&[(0, PitchSource::Notes, ChordSnap::ByBin)]);
    let b = play_until_target(&mut r, 0, 400, false, PitchSource::Notes);
    assert!(has_target(&r, PitchSource::Notes, 0));
    r.params.slot_pitch_source.lock()[0] = PitchSource::Midi;
    play_chord(&mut r, b, 2, false);
    assert!(r.pipeline.pitch_hub().target(PitchSource::Notes, 0).is_none(), "stale Notes chord");
    assert!(r.pipeline.pitch_hub().target(PitchSource::Midi, 0).is_none(), "no key held yet");
    // Spectrum: its own target from the chromagram, still nothing from the sources left behind.
    r.params.slot_pitch_source.lock()[0] = PitchSource::Spectrum;
    play_chord(&mut r, b + 2, 2, false);
    assert!(has_target(&r, PitchSource::Spectrum, 0), "Spectrum has its own target");
    assert!(r.pipeline.pitch_hub().target(PitchSource::Notes, 0).is_none(), "stale Notes chord after Spectrum");
    assert!(r.pipeline.pitch_hub().target(PitchSource::Midi, 0).is_none(), "stale MIDI chord after Spectrum");
    // And away from Spectrum again: its target is dropped, Notes starts from nothing (the dwell has
    // to elapse again), not from the old chord.
    r.params.slot_pitch_source.lock()[0] = PitchSource::Notes;
    play_chord(&mut r, b + 4, 3, false);
    assert!(r.pipeline.pitch_hub().target(PitchSource::Spectrum, 0).is_none(), "stale Spectrum target");
    assert!(r.pipeline.pitch_hub().target(PitchSource::Notes, 0).is_none(), "restarts clean");
}

#[test]
fn midi_chord_changes_the_audio_through_the_real_pipeline() {
    // Chordification By bin follows the hub end to end: with a MIDI key held the slot snaps and the
    // output differs from the same pipeline with no key held (pass-through).
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut held = rig(&[(0, PitchSource::Midi, ChordSnap::ByBin)]);
            let mut idle = rig(&[(0, PitchSource::Midi, ChordSnap::ByBin)]);
            held.pipeline.note_on(60);
            let mut differs = false;
            for b in 0..60 {
                let x = tone(&[G2, B2, D3], b * BLOCK, BLOCK);
                let mut a = [x.clone(), x.clone()];
                let mut c = [x.clone(), x];
                process_block(&mut held, &mut a, None);
                process_block(&mut idle, &mut c, None);
                differs |= a != c;
            }
            assert!(differs, "a held key must change the output");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn two_slots_on_different_sources_each_get_theirs() {
    // [RF 5] One MIDI slot and one Notes slot: requests are the union, both targets exist.
    let mut r = rig(&[
        (0, PitchSource::Midi, ChordSnap::ByBin),
        (2, PitchSource::Notes, ChordSnap::ByNote),
    ]);
    for k in [60u8, 63, 67] {
        r.pipeline.note_on(k);
    }
    play_until_target(&mut r, 0, 400, false, PitchSource::Notes);
    assert!(has_target(&r, PitchSource::Notes, 0));
    let midi = r.pipeline.pitch_hub().target(PitchSource::Midi, 0).expect("midi target");
    assert!(midi.tones[0] && midi.tones[3] && midi.tones[7] && !midi.tones[4], "C minor from the keys");
}

#[test]
fn reset_clears_the_hub() {
    // [RF 4] A sample-rate change resets the pipeline (an FFT size change rebuilds it): no stale
    // accumulator, target or hold survives.
    let mut r = rig(&[(0, PitchSource::Notes, ChordSnap::ByBin)]);
    play_until_target(&mut r, 0, 400, false, PitchSource::Notes);
    assert!(has_target(&r, PitchSource::Notes, 0));
    r.pipeline.reset(44_100.0, 2, 1.0);
    assert!(r.pipeline.pitch_hub().target(PitchSource::Notes, 0).is_none());
    assert!(r.pipeline.pitch_hub().target(PitchSource::Notes, 1).is_none());
    assert!(r.pipeline.pitch_hub().hold_elapsed_s(PitchSource::Notes, 0).is_none());
}

#[test]
fn fft_size_change_resets_hub() {
    // [RF 4] The plugin applies an FFT size change only in `initialize()`, which builds a fresh
    // `Pipeline` (`Pipeline::reset` keeps the size). So the real path is: drop the running
    // pipeline, build a new one at the new size. The hub of the new pipeline starts empty and then
    // works at the new hop time. Run on a big stack: two pipelines are alive at once.
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut r = rig(&[(0, PitchSource::Notes, ChordSnap::ByBin)]);
            play_until_target(&mut r, 0, 400, false, PitchSource::Notes);
            assert!(has_target(&r, PitchSource::Notes, 0));
            let mut types = [ModuleType::Empty; 9];
            types[0] = ModuleType::Harmony;
            types[8] = ModuleType::Master;
            // Same assignment as lib.rs `initialize()`.
            r.pipeline = Pipeline::new(SR, 2, 4096, &types, 1.0);
            assert_eq!(r.pipeline.fft_size(), 4096);
            assert!(!has_target(&r, PitchSource::Notes, 0), "stale Notes target after the FFT change");
            assert!(!has_target(&r, PitchSource::Notes, 1));
            assert!(r.pipeline.pitch_hub().hold_elapsed_s(PitchSource::Notes, 0).is_none());
            // It is the same hub plumbing at the new size: a target appears again, from nothing.
            play_until_target(&mut r, 0, 600, false, PitchSource::Notes);
            assert!(has_target(&r, PitchSource::Notes, 0));
        })
        .unwrap()
        .join()
        .unwrap();
}
