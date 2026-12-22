//! Pitch hub core: chord targets from Spectrum, Notes, Sidechain notes and MIDI.

use spectral_forge::dsp::modules::harmony::HarmonyMode;
use spectral_forge::dsp::modules::ModuleType;
use spectral_forge::dsp::note_tracker::Note;
use spectral_forge::dsp::partial_tracker::PartialState;
use spectral_forge::dsp::pitch_hub::{
    hop_dt, hub_requests, ChordSnap, ChordTarget, HubRequests, PitchHub, PitchSource, CHORD_HOLD_S,
};

const SR: f32 = 48_000.0;
const FFT: usize = 2048;

fn dt() -> f32 {
    hop_dt(SR, FFT)
}

fn hub() -> PitchHub {
    let mut h = PitchHub::new();
    h.reset(SR, FFT);
    h
}

fn note(f0: f32, state: PartialState) -> Note {
    Note { f0_hz: f0, level_db: -20.0, confidence: 0.9, age: 50, state, ..Note::EMPTY }
}

const C3: f32 = 130.813;
const E3: f32 = 164.814;
const G3: f32 = 195.998;

fn tones(pcs: &[usize]) -> [bool; 12] {
    let mut t = [false; 12];
    for &p in pcs {
        t[p] = true;
    }
    t
}

fn req_notes() -> HubRequests {
    HubRequests { notes: true, ..Default::default() }
}

/// One hop of the Notes source (begin_block + update_notes).
fn hop_notes(h: &mut PitchHub, notes: &[Note], extra: &[Note]) {
    h.begin_block(req_notes());
    h.update_notes(PitchSource::Notes, 0, notes, extra);
}

fn chroma(pcs: &[usize]) -> [f32; 12] {
    let mut c = [0.0; 12];
    for &p in pcs {
        c[p] = 1.0;
    }
    c
}

#[test]
fn defaults_and_hop_dt() {
    assert_eq!(PitchSource::default(), PitchSource::Spectrum);
    assert_eq!(ChordSnap::default(), ChordSnap::ByBin);
    assert!((hop_dt(48_000.0, 2048) - 512.0 / 48_000.0).abs() < 1e-9);
    let r = HubRequests { main_notes_for_by_note: true, ..Default::default() };
    assert!(r.needs_main_notes());
    assert!(!HubRequests::default().needs_main_notes());
}

#[test]
fn spectrum_target_matches_todays_template() {
    let mut h = hub();
    h.begin_block(HubRequests { spectrum: true, ..Default::default() });
    h.update_spectrum(0, &chroma(&[0, 4, 7]));
    let t = h.target(PitchSource::Spectrum, 0).expect("target");
    assert_eq!(t.tones, tones(&[0, 4, 7]));
    assert_eq!(t.root_pc, 0);
    h.update_spectrum(0, &chroma(&[9, 0, 4]));
    let t = h.target(PitchSource::Spectrum, 0).expect("target");
    assert_eq!(t.tones, tones(&[9, 0, 4]));
    assert_eq!(t.root_pc, 9);
}

#[test]
fn midi_held_keys_are_the_target_directly() {
    let mut h = hub();
    let req = HubRequests { midi: true, ..Default::default() };
    h.begin_block(req);
    let mut held = [false; 128];
    h.update_midi(&held);
    assert_eq!(h.target(PitchSource::Midi, 0), None);

    held[60] = true;
    h.update_midi(&held);
    let t = h.target(PitchSource::Midi, 0).unwrap();
    assert_eq!(t.tones, tones(&[0]));
    assert_eq!(t.root_pc, 0);

    held[67] = true;
    h.update_midi(&held);
    assert_eq!(h.target(PitchSource::Midi, 0).unwrap().tones, tones(&[0, 7]));

    let mut held = [false; 128];
    for k in [60, 62, 64, 67, 69] {
        held[k] = true;
    }
    h.update_midi(&held);
    let t = h.target(PitchSource::Midi, 1).unwrap();
    assert_eq!(t.tones, tones(&[0, 2, 4, 7, 9]));
    assert_eq!(t.root_pc, 0);

    // Root is the lowest held key, not the lowest pitch class.
    let mut held = [false; 128];
    held[59] = true; // B
    held[60] = true; // C
    h.update_midi(&held);
    assert_eq!(h.target(PitchSource::Midi, 0).unwrap().root_pc, 11);

    // No dwell: keys released clear on the very next update.
    h.update_midi(&[false; 128]);
    assert_eq!(h.target(PitchSource::Midi, 0), None);
}

#[test]
fn notes_chord_settles_after_the_dwell() {
    let mut h = hub();
    let chord = [note(C3, PartialState::Active), note(E3, PartialState::Active), note(G3, PartialState::Active)];
    let mut t = 0.0;
    let mut first_some = None;
    while t < 0.6 {
        hop_notes(&mut h, &chord, &[]);
        t += dt();
        if h.target(PitchSource::Notes, 0).is_some() && first_some.is_none() {
            first_some = Some(t);
        }
        if t < 0.3 {
            assert_eq!(h.target(PitchSource::Notes, 0), None, "no target at {t}");
        }
    }
    let first = first_some.expect("target by 0.6 s");
    assert!(first > 0.3, "dwell not honoured: {first}");
    let target = h.target(PitchSource::Notes, 0).unwrap();
    assert_eq!(target, ChordTarget { tones: tones(&[0, 4, 7]), root_pc: 0 });
}

#[test]
fn notes_chord_holds_one_second_after_silence() {
    let mut h = hub();
    let chord = [note(C3, PartialState::Active), note(E3, PartialState::Active), note(G3, PartialState::Active)];
    for _ in 0..(0.8 / dt()) as usize {
        hop_notes(&mut h, &chord, &[]);
    }
    assert_eq!(h.target(PitchSource::Notes, 0).unwrap().tones, tones(&[0, 4, 7]));

    // Silence. Chord stays through decay + dwell, then is held for exactly CHORD_HOLD_S.
    let mut held_hops = 0usize;
    let mut elapsed_at_none = None;
    for i in 0..(4.0 / dt()) as usize {
        hop_notes(&mut h, &[], &[]);
        let target = h.target(PitchSource::Notes, 0);
        match h.hold_elapsed_s(PitchSource::Notes, 0) {
            Some(e) => {
                held_hops += 1;
                assert!(e <= CHORD_HOLD_S + 1e-4, "held past the hold: {e}");
                assert_eq!(target.unwrap().tones, tones(&[0, 4, 7]), "target lost during hold, hop {i}");
            }
            None => {
                if target.is_none() {
                    elapsed_at_none = Some(i);
                    break;
                }
                assert_eq!(held_hops, 0, "hold ended without clearing the target");
            }
        }
    }
    assert!(elapsed_at_none.is_some(), "target never cleared");
    let expected = (CHORD_HOLD_S / dt()).round() as i64;
    assert!((held_hops as i64 - expected).abs() <= 1, "held {held_hops} hops, expected about {expected}");
    // At 0.9 s of silence the target is still there (decay + dwell + hold > 1.4 s).
    let mut h2 = hub();
    for _ in 0..(0.8 / dt()) as usize {
        hop_notes(&mut h2, &chord, &[]);
    }
    for _ in 0..(0.9 / dt()) as usize {
        hop_notes(&mut h2, &[], &[]);
    }
    assert!(h2.target(PitchSource::Notes, 0).is_some());
}

#[test]
fn coasting_and_dying_notes_do_not_feed_the_chord() {
    let mut h = hub();
    let coast = [
        note(C3, PartialState::Coasting),
        note(E3, PartialState::Dying),
        note(G3, PartialState::Coasting),
    ];
    for _ in 0..(1.5 / dt()) as usize {
        hop_notes(&mut h, &coast, &[]);
        assert_eq!(h.target(PitchSource::Notes, 0), None);
    }
}

#[test]
fn born_notes_do_feed_the_chord() {
    let mut h = hub();
    let chord = [note(C3, PartialState::Born), note(E3, PartialState::Born), note(G3, PartialState::Born)];
    for _ in 0..(0.8 / dt()) as usize {
        hop_notes(&mut h, &chord, &[]);
    }
    assert_eq!(h.target(PitchSource::Notes, 0).unwrap().tones, tones(&[0, 4, 7]));
}

#[test]
fn linked_extra_notes_count() {
    let mut h = hub();
    let own = [note(C3, PartialState::Active), note(E3, PartialState::Active)];
    let extra = [note(G3, PartialState::Active)];
    for _ in 0..(0.8 / dt()) as usize {
        hop_notes(&mut h, &own, &extra);
    }
    assert_eq!(h.target(PitchSource::Notes, 0).unwrap().tones, tones(&[0, 4, 7]));
}

#[test]
fn sidechain_notes_are_their_own_source() {
    let mut h = hub();
    let chord = [note(C3, PartialState::Active), note(E3, PartialState::Active), note(G3, PartialState::Active)];
    for _ in 0..(0.8 / dt()) as usize {
        h.begin_block(HubRequests { sc_notes: true, ..Default::default() });
        h.update_notes(PitchSource::SidechainNotes, 0, &chord, &[]);
    }
    assert!(h.target(PitchSource::SidechainNotes, 0).is_some());
    assert_eq!(h.target(PitchSource::Notes, 0), None);
}

#[test]
fn unrequested_source_restarts_clean() {
    let mut h = hub();
    let chord = [note(C3, PartialState::Active), note(E3, PartialState::Active), note(G3, PartialState::Active)];
    for _ in 0..(0.8 / dt()) as usize {
        hop_notes(&mut h, &chord, &[]);
    }
    assert!(h.target(PitchSource::Notes, 0).is_some());

    // One block without the Notes request.
    h.begin_block(HubRequests::default());
    h.update_notes(PitchSource::Notes, 0, &chord, &[]); // ignored: not requested
    assert_eq!(h.target(PitchSource::Notes, 0), None);

    // Requested again: starts from nothing, so no target until the dwell has passed again.
    let mut t = 0.0;
    while t < 0.3 {
        hop_notes(&mut h, &chord, &[]);
        t += dt();
        assert_eq!(h.target(PitchSource::Notes, 0), None, "stale chord at {t}");
    }
    for _ in 0..(0.5 / dt()) as usize {
        hop_notes(&mut h, &chord, &[]);
    }
    assert!(h.target(PitchSource::Notes, 0).is_some());
}

#[test]
fn reset_clears_everything() {
    let mut h = hub();
    let chord = [note(C3, PartialState::Active), note(E3, PartialState::Active), note(G3, PartialState::Active)];
    let req = HubRequests { spectrum: true, notes: true, sc_notes: true, midi: true, ..Default::default() };
    let mut held = [false; 128];
    held[60] = true;
    for _ in 0..(0.8 / dt()) as usize {
        h.begin_block(req);
        h.update_spectrum(0, &chroma(&[0, 4, 7]));
        h.update_notes(PitchSource::Notes, 0, &chord, &[]);
        h.update_notes(PitchSource::SidechainNotes, 0, &chord, &[]);
        h.update_midi(&held);
    }
    for s in [PitchSource::Spectrum, PitchSource::Notes, PitchSource::SidechainNotes, PitchSource::Midi] {
        assert!(h.target(s, 0).is_some(), "{s:?} should have a target before reset");
    }
    h.reset(44_100.0, 4096);
    for s in [PitchSource::Spectrum, PitchSource::Notes, PitchSource::SidechainNotes, PitchSource::Midi] {
        for ch in 0..2 {
            assert_eq!(h.target(s, ch), None, "{s:?} ch{ch} after reset");
        }
    }
    // The accumulator is clean too: a short burst after reset must not already show a chord.
    for _ in 0..5 {
        h.begin_block(req);
        h.update_notes(PitchSource::Notes, 0, &chord, &[]);
    }
    assert_eq!(h.target(PitchSource::Notes, 0), None);
}

#[test]
fn pitch_source_serde_round_trip() {
    for s in [PitchSource::Spectrum, PitchSource::Notes, PitchSource::SidechainNotes, PitchSource::Midi] {
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<PitchSource>(&j).unwrap(), s);
    }
    for s in [ChordSnap::ByBin, ChordSnap::ByNote] {
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<ChordSnap>(&j).unwrap(), s);
    }
}

#[test]
fn octave_doubling_counts_once() {
    // Per pitch class the strongest semitone counts, not the sum (the aurora's reading). E and G at
    // the evidence floor (weight 0.25) under a loud C: with E and G doubled an additive accumulator
    // would credit them twice as fast, cross CHORD_MIN_STRENGTH sooner and settle the chord earlier.
    let mut loud = note(C3, PartialState::Active);
    loud.level_db = -10.0;
    let mut weak_e = note(E3, PartialState::Active);
    weak_e.level_db = -70.0;
    let mut weak_g = note(G3, PartialState::Active);
    weak_g.level_db = -70.0;
    let mut weak_e2 = weak_e;
    weak_e2.f0_hz *= 2.0;
    let mut weak_g2 = weak_g;
    weak_g2.f0_hz *= 2.0;
    let single = [loud, weak_e, weak_g];
    let doubled = [loud, weak_e, weak_g, weak_e2, weak_g2];
    let mut a = hub();
    let mut b = hub();
    for i in 0..80 {
        hop_notes(&mut a, &single, &[]);
        hop_notes(&mut b, &doubled, &[]);
        assert_eq!(a.target(PitchSource::Notes, 0), b.target(PitchSource::Notes, 0), "hop {i}");
    }
}

fn harmony_slots(
    on: &[(usize, PitchSource, ChordSnap)],
) -> ([ModuleType; 9], [HarmonyMode; 9], [PitchSource; 9], [ChordSnap; 9]) {
    let mut types = [ModuleType::Empty; 9];
    types[8] = ModuleType::Master;
    let modes = [HarmonyMode::Chordification; 9];
    let mut sources = [PitchSource::Spectrum; 9];
    let mut snaps = [ChordSnap::ByBin; 9];
    for &(s, src, snap) in on {
        types[s] = ModuleType::Harmony;
        sources[s] = src;
        snaps[s] = snap;
    }
    (types, modes, sources, snaps)
}

#[test]
fn defaults_request_only_spectrum() {
    let (t, m, s, c) = harmony_slots(&[(0, PitchSource::Spectrum, ChordSnap::ByBin)]);
    assert_eq!(hub_requests(&t, &m, &s, &c), HubRequests { spectrum: true, ..Default::default() });
    // No Harmony slot at all: nothing is requested.
    let (t, m, s, c) = harmony_slots(&[]);
    assert_eq!(hub_requests(&t, &m, &s, &c), HubRequests::default());
}

#[test]
fn hub_requests_union_of_two_slots() {
    // [RF 5] Slot 0 on MIDI, slot 2 on Notes with By note: the union.
    let (t, m, s, c) = harmony_slots(&[
        (0, PitchSource::Midi, ChordSnap::ByBin),
        (2, PitchSource::Notes, ChordSnap::ByNote),
    ]);
    let r = hub_requests(&t, &m, &s, &c);
    assert_eq!(
        r,
        HubRequests { spectrum: false, notes: true, sc_notes: false, midi: true, main_notes_for_by_note: true }
    );
    assert!(r.needs_main_notes());
    // A sidechain slot adds only the sidechain source.
    let (t, m, s, c) = harmony_slots(&[(1, PitchSource::SidechainNotes, ChordSnap::ByBin)]);
    assert_eq!(hub_requests(&t, &m, &s, &c), HubRequests { sc_notes: true, ..Default::default() });
    // By note on the Spectrum source needs the main notes but no Notes chord.
    let (t, m, s, c) = harmony_slots(&[(1, PitchSource::Spectrum, ChordSnap::ByNote)]);
    let r = hub_requests(&t, &m, &s, &c);
    assert!(r.spectrum && !r.notes && r.main_notes_for_by_note && r.needs_main_notes());
}

#[test]
fn non_chordification_harmony_requests_nothing() {
    let (t, mut m, s, c) = harmony_slots(&[(0, PitchSource::Notes, ChordSnap::ByNote)]);
    for mode in [HarmonyMode::Undertone, HarmonyMode::Companding, HarmonyMode::Shuffler, HarmonyMode::Lifter] {
        m[0] = mode;
        assert_eq!(hub_requests(&t, &m, &s, &c), HubRequests::default(), "{mode:?}");
    }
    // A non-Harmony slot carrying stale settings asks for nothing either.
    let (mut t, m, s, c) = harmony_slots(&[(0, PitchSource::Midi, ChordSnap::ByNote)]);
    t[0] = ModuleType::Dynamics;
    assert_eq!(hub_requests(&t, &m, &s, &c), HubRequests::default());
}

#[test]
fn mirror_channel0_copies_only_requested_note_sources() {
    let mut h = hub();
    let chord = [note(C3, PartialState::Active), note(E3, PartialState::Active), note(G3, PartialState::Active)];
    for _ in 0..80 {
        hop_notes(&mut h, &chord, &[]);
    }
    let t0 = h.target(PitchSource::Notes, 0).expect("target");
    assert_eq!(h.target(PitchSource::Notes, 1), None);
    h.mirror_channel0(PitchSource::Notes);
    assert_eq!(h.target(PitchSource::Notes, 1), Some(t0));
    // Not requested: nothing is copied for the sidechain source.
    h.mirror_channel0(PitchSource::SidechainNotes);
    assert_eq!(h.target(PitchSource::SidechainNotes, 1), None);
}

#[test]
fn leaving_linked_clears_channel1_chord() {
    // Linked: channel 1 only mirrors channel 0's target; its own stabiliser is never fed. After
    // switching to Independent / Mid-Side with the source still requested, channel 1 must not keep
    // channel 0's last chord (it would hold it for up to a second).
    let mut h = hub();
    let chord = [note(C3, PartialState::Active), note(E3, PartialState::Active), note(G3, PartialState::Active)];
    let req = HubRequests { notes: true, sc_notes: true, ..Default::default() };
    h.set_linked(true);
    for _ in 0..(0.8 / dt()) as usize {
        h.begin_block(req);
        h.update_notes(PitchSource::Notes, 0, &chord, &[]);
        h.update_notes(PitchSource::SidechainNotes, 0, &chord, &[]);
        h.mirror_channel0(PitchSource::Notes);
        h.mirror_channel0(PitchSource::SidechainNotes);
    }
    for s in [PitchSource::Notes, PitchSource::SidechainNotes] {
        assert!(h.target(s, 0).is_some(), "{s:?} ch0 target");
        assert_eq!(h.target(s, 1), h.target(s, 0), "{s:?} ch1 mirrors ch0 while Linked");
    }
    // Still Linked next block: nothing is cleared.
    h.begin_block(req);
    h.set_linked(true);
    assert!(h.target(PitchSource::Notes, 1).is_some());
    // The first non-Linked block drops channel 1's mirrored chord; channel 0 is untouched.
    h.begin_block(req);
    h.set_linked(false);
    for s in [PitchSource::Notes, PitchSource::SidechainNotes] {
        assert_eq!(h.target(s, 1), None, "{s:?} ch1 stale after leaving Linked");
        assert!(h.target(s, 0).is_some(), "{s:?} ch0 must survive");
        assert_eq!(h.hold_elapsed_s(s, 1), None);
    }
    // Independent from here: channel 1 builds its own chord from its own notes, from nothing.
    for _ in 0..5 {
        h.begin_block(req);
        h.set_linked(false);
        h.update_notes(PitchSource::Notes, 1, &chord, &[]);
    }
    assert_eq!(h.target(PitchSource::Notes, 1), None, "restarts clean, the dwell has to elapse again");
}
