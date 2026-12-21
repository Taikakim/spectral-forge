//! NoteMemory: decaying per-semitone pitch memory (note-aurora design §5.2).

use spectral_forge::dsp::note_tracker::memory::{
    freq_of_midi, midi_of_freq, NoteMemory, MEMORY_BINS, MEMORY_MIDI_MAX, MEMORY_MIDI_MIN,
    TAU_BARS_S, TAU_KEY_S,
};

fn snapshot(m: &NoteMemory) -> (Vec<(u32, u32, u32)>, [u32; 12]) {
    let bins = (MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX)
        .map(|n| {
            let b = m.bin(n).unwrap();
            (b.acc.to_bits(), b.level_db.to_bits(), b.conf.to_bits())
        })
        .collect();
    let mut h = [0u32; 12];
    for (o, v) in h.iter_mut().zip(m.pitch_class_histogram().iter()) {
        *o = v.to_bits();
    }
    (bins, h)
}

#[test]
fn midi_of_freq_maps_a4_and_rejects_bad() {
    assert_eq!(midi_of_freq(440.0), Some(69));
    assert_eq!(midi_of_freq(440.0 * 2f32.powf(0.4 / 12.0)), Some(69));
    assert_eq!(midi_of_freq(440.0 * 2f32.powf(0.6 / 12.0)), Some(70));
    assert_eq!(midi_of_freq(f32::NAN), None);
    assert_eq!(midi_of_freq(f32::INFINITY), None);
    assert_eq!(midi_of_freq(0.0), None);
    assert_eq!(midi_of_freq(-440.0), None);
    assert_eq!(midi_of_freq(5.0), None);
    assert_eq!(midi_of_freq(30000.0), None);
    assert_eq!(MEMORY_BINS as i32, MEMORY_MIDI_MAX - MEMORY_MIDI_MIN + 1);
    assert!((freq_of_midi(69) - 440.0).abs() < 1e-3);
    assert!((freq_of_midi(57) - 220.0).abs() < 1e-3);
}

#[test]
fn add_accumulates_and_saturates() {
    let mut m = NoteMemory::new();
    let mut prev = 0.0f32;
    for _ in 0..100 {
        m.add(220.0, -20.0, 0.9, 1.0, 0.1);
        let s = m.strength(57);
        assert!(s > prev, "strength must rise monotonically");
        assert!(s < 1.0);
        prev = s;
    }
    for _ in 0..900 {
        m.add(220.0, -20.0, 0.9, 1.0, 0.1);
        // f32 rounds 1 - exp(-acc) to exactly 1.0 once acc is large; it must never exceed it.
        assert!(m.strength(57) <= 1.0);
    }
    assert!(m.strength(57) > 0.99);
}

#[test]
fn decay_follows_tau() {
    let mut m = NoteMemory::new();
    m.add(220.0, -20.0, 0.9, 1.0, 0.5);
    let a = m.bin(57).unwrap().acc;
    let h = m.pitch_class_histogram()[9];
    assert!((a - 0.5).abs() < 1e-6);
    m.advance(TAU_BARS_S);
    let a2 = m.bin(57).unwrap().acc;
    assert!((a2 - a / std::f32::consts::E).abs() < 1e-4, "{a2}");
    let h2 = m.pitch_class_histogram()[9];
    let want = h * (-TAU_BARS_S / TAU_KEY_S).exp();
    assert!((h2 - want).abs() < 1e-4, "{h2} vs {want}");
    assert!(h2 > a2, "histogram decays slower than the bins");
}

#[test]
fn returning_pitch_relights() {
    let mut m = NoteMemory::new();
    m.add(220.0, -20.0, 0.9, 1.0, 0.05);
    let before = m.strength(57);
    m.advance(10.0);
    let decayed = m.strength(57);
    assert!(decayed < 0.2 * before, "{decayed} vs {before}");
    m.add(220.0, -20.0, 0.9, 1.0, 0.05);
    assert!(m.strength(57) > decayed);
}

#[test]
fn quarter_tone_detune_uses_nearest_bin() {
    let mut m = NoteMemory::new();
    m.add(220.0 * 2f32.powf(0.4 / 12.0), -20.0, 0.9, 1.0, 0.1);
    assert!(m.strength(57) > 0.0);
    assert_eq!(m.strength(58), 0.0);
    let mut m = NoteMemory::new();
    m.add(220.0 * 2f32.powf(0.6 / 12.0), -20.0, 0.9, 1.0, 0.1);
    assert!(m.strength(58) > 0.0);
    assert_eq!(m.strength(57), 0.0);
}

#[test]
fn non_finite_input_is_ignored() {
    let mut m = NoteMemory::new();
    m.add(220.0, -20.0, 0.9, 1.0, 0.3);
    m.add(330.0, -25.0, 0.8, 1.0, 0.2);
    let before = snapshot(&m);
    let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    for &b in &bad {
        m.add(b, -20.0, 0.9, 1.0, 0.1);
        m.add(220.0, b, 0.9, 1.0, 0.1);
        m.add(220.0, -20.0, b, 1.0, 0.1);
        m.add(220.0, -20.0, 0.9, b, 0.1);
        m.add(220.0, -20.0, 0.9, 1.0, b);
        m.advance(b);
    }
    m.advance(-1.0);
    assert_eq!(snapshot(&m), before);
}

#[test]
fn off_range_freq_is_ignored_without_panic() {
    let mut m = NoteMemory::new();
    m.add(220.0, -20.0, 0.9, 1.0, 0.3);
    let before = snapshot(&m);
    m.add(5.0, -20.0, 0.9, 1.0, 0.1);
    m.add(1e9, -20.0, 0.9, 1.0, 0.1);
    m.add(0.0, -20.0, 0.9, 1.0, 0.1);
    m.add(-100.0, -20.0, 0.9, 1.0, 0.1);
    assert_eq!(snapshot(&m), before);
    assert!(m.bin(MEMORY_MIDI_MIN - 1).is_none());
    assert!(m.bin(MEMORY_MIDI_MAX + 1).is_none());
}

#[test]
fn silence_gives_zero_strength() {
    let m = NoteMemory::new();
    for n in -5..200 {
        assert_eq!(m.strength(n), 0.0);
    }
    let (classes, bass) = m.sounding(0.05);
    assert_eq!(bass, None);
    assert!(classes.iter().all(|&c| c == 0.0));
    // Even a zero threshold must not report silent bins as sounding.
    let (classes, bass) = m.sounding(0.0);
    assert_eq!(bass, None);
    assert!(classes.iter().all(|&c| c == 0.0));
}

#[test]
fn hop_gap_ages_instead_of_clearing() {
    let mut m = NoteMemory::new();
    let dt = m.begin_hop(10, 48000., 2048);
    assert!((dt - 512.0 / 48000.0).abs() < 1e-9);
    for _ in 0..200 {
        m.add(220.0, -20.0, 0.9, 1.0, dt);
    }
    let s0 = m.strength(57);
    assert!(s0 > 0.0);

    m.begin_hop(40, 48000., 2048);
    let s1 = m.strength(57);
    assert!(s1 > 0.0 && s1 < s0, "{s1} vs {s0}");

    let acc_before = m.bin(57).unwrap().acc;
    m.begin_hop(40 + 100_000, 48000., 2048);
    let acc_after = m.bin(57).unwrap().acc;
    assert!(acc_after > 0.0, "a long gap must age, not clear");
    let floor = acc_before * (-(TAU_KEY_S + 1.0) / TAU_BARS_S).exp();
    assert!(acc_after >= floor, "gap aging is capped at TAU_KEY_S");

    m.begin_hop(100_041, 48000., 4096);
    assert_eq!(m.strength(57), 0.0);
    for n in MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX {
        assert_eq!(m.bin(n).unwrap().acc, 0.0);
    }
    assert!(m.pitch_class_histogram().iter().all(|&h| h == 0.0));
}

#[test]
fn forget_hop_stops_the_next_hop_gap_from_ageing() {
    let mut m = NoteMemory::new();
    let dt = m.begin_hop(10, 48000., 2048);
    for _ in 0..200 {
        m.add(220.0, -20.0, 0.9, 1.0, dt);
    }
    // Without forget_hop a big hop jump ages the memory by the gap ...
    let mut gap = NoteMemory::new();
    let dt = gap.begin_hop(10, 48000., 2048);
    for _ in 0..200 {
        gap.add(220.0, -20.0, 0.9, 1.0, dt);
    }
    let a0 = m.bin(57).unwrap().acc;
    gap.begin_hop(10 + 2000, 48000., 2048);
    assert!(gap.bin(57).unwrap().acc < a0 * 0.9, "the gap ages");
    // ... after forget_hop it ages by this hop's dt only, and the configuration is kept.
    m.forget_hop();
    m.begin_hop(10 + 2000, 48000., 2048);
    let want = a0 * (-dt / TAU_BARS_S).exp();
    assert!((m.bin(57).unwrap().acc - want).abs() < 1e-6 * a0, "{} vs {want}", m.bin(57).unwrap().acc);
    // The (sample_rate, fft_size) config survives forget_hop: no clear.
    m.forget_hop();
    m.begin_hop(5, 48000., 2048);
    assert!(m.bin(57).unwrap().acc > 0.0);
}

#[test]
fn sounding_reports_lowest_bass_and_class_strengths() {
    let mut m = NoteMemory::new();
    for _ in 0..50 {
        m.add(110.0, -20.0, 0.9, 1.0, 0.1); // A2
        m.add(220.0, -20.0, 0.9, 1.0, 0.05); // A3
        m.add(freq_of_midi(64), -20.0, 0.9, 1.0, 0.1); // E4
    }
    let (classes, bass) = m.sounding(0.1);
    assert_eq!(bass, Some(9));
    let a2 = m.strength(45);
    let a3 = m.strength(57);
    assert!(a2 > a3);
    assert_eq!(classes[9], a2.max(a3));
    assert!(classes[4] > 0.0);
    assert_eq!(classes[0], 0.0);
}

#[test]
fn memory_has_fixed_size() {
    assert!(std::mem::size_of::<NoteMemory>() <= 2048);
}

// ---- Key estimate (design §5.6) ----

use spectral_forge::dsp::note_tracker::harmony::{
    estimate_key, KeyGuess, KEY_MIN_CONFIDENCE, KEY_MIN_EVIDENCE,
};

fn hist_of(weights: &[(usize, f32)]) -> [f32; 12] {
    let mut h = [0.0f32; 12];
    for &(pc, w) in weights {
        h[pc] = w;
    }
    h
}

fn c_major_shape() -> [f32; 12] {
    // C D E F G A B, extra weight on C and G.
    hist_of(&[(0, 2.0), (2, 1.0), (4, 1.0), (5, 1.0), (7, 2.0), (9, 1.0), (11, 1.0)])
}

#[test]
fn key_c_major_scale() {
    let k = estimate_key(&c_major_shape()).expect("a key");
    assert_eq!(k.name(), "C major");
    assert!(k.confidence > KEY_MIN_CONFIDENCE, "confidence {}", k.confidence);
}

#[test]
fn key_a_minor_scale() {
    // A B C D E F G with emphasis on A and E.
    let h = hist_of(&[(9, 2.0), (11, 1.0), (0, 1.0), (2, 1.0), (4, 2.0), (5, 1.0), (7, 1.0)]);
    let k = estimate_key(&h).expect("a key");
    assert_eq!(k.name(), "A minor");
}

#[test]
fn key_empty_history_is_none() {
    assert_eq!(estimate_key(&[0.0; 12]), None);
    assert_eq!(estimate_key(&[f32::NAN; 12]), None);
}

#[test]
fn key_flat_histogram_is_none() {
    assert_eq!(estimate_key(&[1.0; 12]), None);
}

#[test]
fn key_below_evidence_is_none() {
    let mut h = c_major_shape();
    let sum: f32 = h.iter().sum();
    let scale = 0.5 / sum;
    for v in h.iter_mut() {
        *v *= scale;
    }
    assert!(h.iter().sum::<f32>() < KEY_MIN_EVIDENCE);
    assert_eq!(estimate_key(&h), None);
}

#[test]
fn key_name_formats() {
    let g = |tonic_pc, minor| KeyGuess { tonic_pc, minor, confidence: 0.5 };
    assert_eq!(g(1, false).name(), "C# major");
    assert_eq!(g(0, false).name(), "C major");
    assert_eq!(g(9, true).name(), "A minor");
    assert_eq!(g(10, true).name(), "A# minor");
}

// ---- Chord readings, stabiliser, missing tones (design §5.6) ----

use spectral_forge::dsp::note_tracker::harmony::{
    missing_tones, rank_chords, ChordReading, ChordReadings, ChordStabilizer, Quality,
    CHORD_DWELL_S, CHORD_MIN_STRENGTH, CHORD_SCORE_FLOOR,
};

const PC_C: usize = 0;
const PC_D: usize = 2;
const PC_E: usize = 4;
const PC_G: usize = 7;
const PC_A: usize = 9;
const PC_B: usize = 11;

fn reading(root_pc: u8, quality: Quality) -> ChordReading {
    ChordReading { root_pc, quality, bass_pc: None, score: 1.0 }
}

fn readings_of(root_pc: u8, quality: Quality) -> ChordReadings {
    ChordReadings { list: [Some(reading(root_pc, quality)), None, None] }
}

#[test]
fn chord_constants_have_the_documented_values() {
    assert_eq!(CHORD_MIN_STRENGTH, 0.15);
    assert_eq!(CHORD_DWELL_S, 0.3);
    assert_eq!(CHORD_SCORE_FLOOR, 0.5);
}

#[test]
fn am7_set_ranks_am7_first() {
    let s = hist_of(&[(PC_A, 1.0), (PC_C, 1.0), (PC_E, 1.0), (PC_G, 1.0)]);
    let r = rank_chords(&s, Some(PC_A as u8));
    assert_eq!(r.best().unwrap().name(), "Am7");
    let names: Vec<String> = r.list.iter().flatten().map(|c| c.name()).collect();
    assert!(names.len() >= 2, "{names:?}");
    assert!(names[1..].iter().any(|n| n == "Am" || n == "C" || n.starts_with("C/")), "{names:?}");
    let scores: Vec<f32> = r.list.iter().flatten().map(|c| c.score).collect();
    assert!(scores.windows(2).all(|w| w[0] > w[1]), "{scores:?}");
    assert!(scores.iter().all(|&x| x >= CHORD_SCORE_FLOOR));
}

#[test]
fn c_major_triad_name_is_bare_c() {
    let s = hist_of(&[(PC_C, 1.0), (PC_E, 1.0), (PC_G, 1.0)]);
    assert_eq!(rank_chords(&s, Some(PC_C as u8)).best().unwrap().name(), "C");
    assert_eq!(rank_chords(&s, Some(PC_E as u8)).best().unwrap().name(), "C/E");
}

#[test]
fn extra_note_lowers_but_keeps() {
    let clean = hist_of(&[(PC_A, 1.0), (PC_C, 1.0), (PC_E, 1.0)]);
    let dirty = hist_of(&[(PC_A, 1.0), (PC_C, 1.0), (PC_E, 1.0), (PC_D, 0.3)]);
    let base = rank_chords(&clean, Some(PC_A as u8));
    assert_eq!(base.best().unwrap().name(), "Am");
    let r = rank_chords(&dirty, Some(PC_A as u8));
    let am = r
        .list
        .iter()
        .flatten()
        .find(|c| c.root_pc == PC_A as u8 && c.quality == Quality::Min)
        .expect("Am stays in the list");
    assert!(am.score < base.best().unwrap().score, "{} vs {}", am.score, base.best().unwrap().score);
    assert_eq!(r.best().unwrap().name(), "Am");
}

#[test]
fn fewer_than_two_classes_is_empty() {
    assert!(rank_chords(&hist_of(&[(PC_C, 1.0)]), Some(0)).is_empty());
    assert!(rank_chords(&[0.0; 12], None).is_empty());
}

#[test]
fn dense_or_full_chromatic_gives_no_chord() {
    assert!(rank_chords(&[1.0; 12], Some(0)).is_empty());
    let nine: Vec<(usize, f32)> = (0..9).map(|pc| (pc, 1.0)).collect();
    assert!(rank_chords(&hist_of(&nine), Some(0)).is_empty());
    // Eight classes are still searched: eight equal classes are an exact tie (no label) ...
    let eight: Vec<(usize, f32)> = (0..8).map(|pc| (pc, 1.0)).collect();
    assert!(rank_chords(&hist_of(&eight), Some(0)).is_empty());
    // ... but a clear C major triad over five faint other classes still reads as C.
    let mut dense = hist_of(&[(PC_C, 1.0), (PC_E, 1.0), (PC_G, 1.0)]);
    for pc in [1, 2, 3, 5, 6] {
        dense[pc] = 0.05;
    }
    assert_eq!(rank_chords(&dense, Some(PC_C as u8)).best().unwrap().name(), "C");
}

#[test]
fn identical_sets_are_ranked_not_an_error() {
    let s = hist_of(&[(PC_A, 1.0), (PC_C, 1.0), (PC_E, 1.0), (PC_G, 1.0)]);
    let r = rank_chords(&s, Some(PC_C as u8));
    let got: Vec<&ChordReading> = r.list.iter().flatten().collect();
    assert!(got.len() >= 2, "{got:?}");
    for (i, a) in got.iter().enumerate() {
        for b in &got[i + 1..] {
            assert!((a.root_pc, a.quality) != (b.root_pc, b.quality), "{a:?} == {b:?}");
        }
    }
}

#[test]
fn non_finite_strengths_give_empty() {
    let mut s = hist_of(&[(PC_C, 1.0), (PC_E, 1.0), (PC_G, 1.0)]);
    s[PC_B] = f32::NAN;
    assert!(rank_chords(&s, Some(0)).is_empty());
    s[PC_B] = f32::INFINITY;
    assert!(rank_chords(&s, Some(0)).is_empty());
}

#[test]
fn stabilizer_holds_previous_until_dwell() {
    let am = rank_chords(&hist_of(&[(PC_A, 1.0), (PC_C, 1.0), (PC_E, 1.0)]), Some(PC_A as u8));
    let c = rank_chords(&hist_of(&[(PC_C, 1.0), (PC_E, 1.0), (PC_G, 1.0)]), Some(PC_C as u8));
    let none = ChordReadings::default();
    assert!(none.is_empty() && none.best().is_none());
    let mut st = ChordStabilizer::new();

    assert!(st.update(0.1, &am).is_empty());
    assert!(st.update(0.1, &am).is_empty());
    assert_eq!(st.update(0.1, &am).best().unwrap().name(), "Am");

    // C leads for less than the dwell: Am stays.
    assert_eq!(st.update(0.1, &c).best().unwrap().name(), "Am");
    assert_eq!(st.update(0.1, &c).best().unwrap().name(), "Am");
    assert_eq!(st.update(0.1, &c).best().unwrap().name(), "C");

    // A flicker back to Am resets the pending change.
    assert_eq!(st.update(0.2, &am).best().unwrap().name(), "C");
    assert_eq!(st.update(0.2, &c).best().unwrap().name(), "C");
    assert_eq!(st.update(0.2, &am).best().unwrap().name(), "C");

    // An empty candidate clears after the same dwell.
    assert_eq!(st.update(0.2, &none).best().unwrap().name(), "C");
    assert!(st.update(0.2, &none).is_empty());

    st.update(0.5, &am);
    assert!(!st.update(0.0, &am).is_empty());
    st.reset();
    assert!(st.update(0.0, &am).is_empty());
}

#[test]
fn stabilizer_ignores_bad_dt() {
    let am = readings_of(PC_A as u8, Quality::Min);
    let mut st = ChordStabilizer::new();
    assert!(st.update(f32::NAN, &am).is_empty());
    assert!(st.update(-1.0, &am).is_empty());
    assert!(st.update(f32::INFINITY, &am).is_empty());
}

#[test]
fn missing_tones_inside_span() {
    let em = reading(PC_E as u8, Quality::Min);
    assert_eq!(missing_tones(&em, &[40, 47, 52]), vec![(7, 43)]);
}

#[test]
fn missing_tones_outside_span_nearest_octave() {
    let c = reading(PC_C as u8, Quality::Maj);
    assert_eq!(missing_tones(&c, &[60, 64]), vec![(7, 67)]);
    // Below is nearer: E G sounding at 64, 67, missing C: 60 is 4 below, 72 is 5 above.
    assert_eq!(missing_tones(&c, &[64, 67]), vec![(0, 60)]);
}

#[test]
fn missing_tones_picks_inside_octave_nearest_the_centre() {
    // Span 36..=84 (C2..C6); missing G has octaves 43, 55, 67, 79; the centre is 60 -> 55 and
    // 67 are 5 and 7 away -> 55.
    let c = reading(PC_C as u8, Quality::Maj);
    assert_eq!(missing_tones(&c, &[36, 52, 84]), vec![(7, 55)]);
}

#[test]
fn missing_tones_multiple_sorted_by_midi() {
    // Cmaj7 with only the root sounding at 60: B 59 (1 below), G 55 (5 below, 7 above), E 64.
    let c = reading(PC_C as u8, Quality::Maj7);
    assert_eq!(missing_tones(&c, &[60]), vec![(7, 55), (11, 59), (4, 64)]);
}

#[test]
fn missing_tones_empty_when_nothing_sounds() {
    let c = reading(PC_C as u8, Quality::Maj);
    assert!(missing_tones(&c, &[]).is_empty());
}

#[test]
fn missing_tones_empty_when_all_sound() {
    let c = reading(PC_C as u8, Quality::Maj);
    assert!(missing_tones(&c, &[48, 64, 79]).is_empty());
}

#[test]
fn name_and_suffix_table() {
    let table = [
        (Quality::Maj, "", &[0u8, 4, 7][..]),
        (Quality::Min, "m", &[0, 3, 7]),
        (Quality::Dim, "dim", &[0, 3, 6]),
        (Quality::Aug, "aug", &[0, 4, 8]),
        (Quality::Sus2, "sus2", &[0, 2, 7]),
        (Quality::Sus4, "sus4", &[0, 5, 7]),
        (Quality::Maj7, "maj7", &[0, 4, 7, 11]),
        (Quality::Min7, "m7", &[0, 3, 7, 10]),
        (Quality::Dom7, "7", &[0, 4, 7, 10]),
    ];
    for (q, suffix, intervals) in table {
        assert_eq!(q.suffix(), suffix);
        assert_eq!(q.intervals(), intervals);
    }
    let am7_c = ChordReading { root_pc: 9, quality: Quality::Min7, bass_pc: Some(0), score: 1.0 };
    assert_eq!(am7_c.name(), "Am7/C");
    let tones = am7_c.tone_pcs();
    assert_eq!(tones.iter().filter(|&&t| t).count(), 4);
    assert!(tones[9] && tones[0] && tones[4] && tones[7]);
    // A bass that is not a chord tone, or is the root, adds no slash.
    let off = ChordReading { bass_pc: Some(2), ..am7_c };
    assert_eq!(off.name(), "Am7");
    let root = ChordReading { bass_pc: Some(9), ..am7_c };
    assert_eq!(root.name(), "Am7");
    assert_eq!(reading(1, Quality::Dom7).name(), "C#7");
}

// ---- Fix round 1: stale slash bass, dyads and ties ----

use spectral_forge::dsp::note_tracker::harmony::TIE_MARGIN;

#[test]
fn stabilizer_shows_a_bass_change_after_the_dwell() {
    let tri = hist_of(&[(PC_C, 1.0), (PC_E, 1.0), (PC_G, 1.0)]);
    let c_over_e = rank_chords(&tri, Some(PC_E as u8));
    let c_root = rank_chords(&tri, Some(PC_C as u8));
    assert_eq!(c_over_e.best().unwrap().name(), "C/E");
    let mut st = ChordStabilizer::new();
    st.update(0.2, &c_over_e);
    assert_eq!(st.update(0.1, &c_over_e).best().unwrap().name(), "C/E");
    // The bass moves to C: the old label holds until the new one has led for the dwell.
    assert_eq!(st.update(0.1, &c_root).best().unwrap().name(), "C/E");
    assert_eq!(st.update(0.1, &c_root).best().unwrap().name(), "C/E");
    assert_eq!(st.update(0.1, &c_root).best().unwrap().name(), "C");
    // And back to an inversion.
    assert_eq!(st.update(0.1, &c_over_e).best().unwrap().name(), "C");
    assert_eq!(st.update(0.25, &c_over_e).best().unwrap().name(), "C/E");
}

#[test]
fn stabilizer_refreshes_scores_and_alternatives_while_key_unchanged() {
    let mut st = ChordStabilizer::new();
    let first = ChordReadings {
        list: [
            Some(ChordReading { root_pc: 9, quality: Quality::Min7, bass_pc: Some(9), score: 1.1 }),
            None,
            None,
        ],
    };
    st.update(0.3, &first);
    assert_eq!(st.update(0.0, &first).best().unwrap().score, 1.1);
    let newer = ChordReadings {
        list: [
            Some(ChordReading { root_pc: 9, quality: Quality::Min7, bass_pc: Some(9), score: 0.9 }),
            Some(reading(0, Quality::Maj)),
            None,
        ],
    };
    let shown = *st.update(0.01, &newer);
    assert_eq!(shown.best().unwrap().score, 0.9);
    assert_eq!(shown.list[1].unwrap().name(), "C");
}

#[test]
fn dyad_with_a_third_never_reads_as_aug() {
    let s = hist_of(&[(PC_C, 1.0), (PC_E, 1.0)]);
    let r = rank_chords(&s, Some(PC_E as u8));
    assert!(r.list.iter().flatten().all(|c| c.quality != Quality::Aug), "{r:?}");
    assert!(r.is_empty(), "{r:?}");
    // With the root in the bass the major third is a fair C.
    assert_eq!(rank_chords(&s, Some(PC_C as u8)).best().unwrap().name(), "C");
}

#[test]
fn bare_power_chord_is_unsure() {
    let s = hist_of(&[(PC_C, 1.0), (PC_G, 1.0)]);
    assert!(rank_chords(&s, Some(PC_C as u8)).is_empty());
    assert!(rank_chords(&s, None).is_empty());
}

#[test]
fn near_tie_between_top_two_is_empty_and_clear_lead_is_not() {
    assert_eq!(TIE_MARGIN, 0.03);
    // A C E G: Am7 leads Am clearly.
    let s = hist_of(&[(PC_A, 1.0), (PC_C, 1.0), (PC_E, 1.0), (PC_G, 1.0)]);
    let r = rank_chords(&s, Some(PC_A as u8));
    let (a, b) = (r.list[0].unwrap(), r.list[1].unwrap());
    assert!(a.score - b.score >= TIE_MARGIN);
}

#[test]
fn unambiguous_sets_still_read() {
    // Em7: E G B D with bass E.
    let em7 = hist_of(&[(PC_E, 1.0), (PC_G, 1.0), (PC_B, 1.0), (PC_D, 1.0)]);
    assert_eq!(rank_chords(&em7, Some(PC_E as u8)).best().unwrap().name(), "Em7");
    // G7: G B D F.
    let g7 = hist_of(&[(PC_G, 1.0), (PC_B, 1.0), (PC_D, 1.0), (5, 1.0)]);
    assert_eq!(rank_chords(&g7, Some(PC_G as u8)).best().unwrap().name(), "G7");
    // A minor triad, root bass, and Asus4 (A D E) with three tones sounding.
    let sus = hist_of(&[(PC_A, 1.0), (PC_D, 1.0), (PC_E, 1.0)]);
    assert_eq!(rank_chords(&sus, Some(PC_A as u8)).best().unwrap().name(), "Asus4");
}

// ---- Final fix wave: fast chord accumulator (design §5.2, As built) ----

use spectral_forge::dsp::note_tracker::memory::TAU_CHORD_S;

#[test]
fn chord_accumulator_decays_fast_and_clears_with_the_memory() {
    assert!((0.3..=0.8).contains(&TAU_CHORD_S), "tuned within [0.3, 0.8] s: {TAU_CHORD_S}");
    let mut m = NoteMemory::new();
    let dt = m.begin_hop(1, 48000., 2048);
    for hop in 2..=300u64 {
        m.add(220.0, -20.0, 0.9, 1.0, dt);
        m.begin_hop(hop, 48000., 2048);
    }
    assert!(m.strength(57) > 0.5 && m.chord_strength(57) > CHORD_MIN_STRENGTH);
    let (now, bass) = m.sounding_now(CHORD_MIN_STRENGTH);
    assert!(now[9] > 0.0 && bass == Some(9));
    // Three seconds on the bars still see the note, the chord memory has forgotten it.
    m.advance(3.0);
    assert!(m.strength(57) > CHORD_MIN_STRENGTH, "the slow memory keeps it");
    let (now, bass) = m.sounding_now(CHORD_MIN_STRENGTH);
    assert!(now.iter().all(|&c| c == 0.0) && bass.is_none(), "the chord memory is gone: {now:?}");
    assert!(m.sounding(CHORD_MIN_STRENGTH).0[9] > 0.0);
    // A changed FFT size clears every accumulator, the chord one included.
    let mut m = NoteMemory::new();
    let dt = m.begin_hop(1, 48000., 2048);
    for _ in 0..100 {
        m.add(220.0, -20.0, 0.9, 1.0, dt);
    }
    assert!(m.chord_strength(57) > 0.0);
    m.begin_hop(2, 48000., 4096);
    assert_eq!(m.chord_strength(57), 0.0);
    // clear() as well.
    m.begin_hop(3, 48000., 4096);
    m.add(220.0, -20.0, 0.9, 1.0, 0.5);
    assert!(m.chord_strength(57) > 0.0);
    m.clear();
    assert_eq!(m.chord_strength(57), 0.0);
    // Off-range and bad input never reach it.
    assert_eq!(m.chord_strength(500), 0.0);
}

#[test]
fn sample_rate_change_clears_the_memory() {
    let mut m = NoteMemory::new();
    let dt = m.begin_hop(1, 48000., 2048);
    for _ in 0..200 {
        m.add(220.0, -20.0, 0.9, 1.0, dt);
    }
    assert!(m.strength(57) > 0.0 && m.chord_strength(57) > 0.0 && m.pitch_class_histogram()[9] > 0.0);
    m.begin_hop(2, 44100., 2048);
    assert_eq!(m.strength(57), 0.0);
    assert_eq!(m.chord_strength(57), 0.0);
    assert!(m.pitch_class_histogram().iter().all(|&h| h == 0.0));
    assert_eq!(m.sample_rate(), Some(44100.));
}

/// Hop cadence of the simulation: FFT 2048 at 48 kHz.
const SIM_FFT: u32 = 2048;
const SIM_SR: f32 = 48000.0;

/// Feeds `chords` (frequency sets, each held `hold_s`) through NoteMemory -> sounding_now ->
/// rank_chords -> ChordStabilizer the way the overlay does (estimate every 4th hop) and returns
/// `(time, shown best (root, quality))` at every estimate.
fn simulate_chords(chords: &[&[f32]], hold_s: f32, weight: f32) -> Vec<(f32, Option<(u8, Quality)>)> {
    simulate_chords_at(TAU_CHORD_S, chords, hold_s, weight)
}

/// `simulate_chords` with the "Now window" at `now_s` seconds.
fn simulate_chords_at(now_s: f32, chords: &[&[f32]], hold_s: f32, weight: f32) -> Vec<(f32, Option<(u8, Quality)>)> {
    let mut m = NoteMemory::new();
    m.set_taus(MemoryTaus { chord: now_s, ..MemoryTaus::default() });
    let mut st = ChordStabilizer::new();
    let mut out = Vec::new();
    let dt = (SIM_FFT / 4) as f32 / SIM_SR;
    let hops_per_chord = (hold_s / dt).round() as u64;
    let mut hop = 0u64;
    let mut est_dt = 0.0f32;
    for notes in chords {
        for _ in 0..hops_per_chord {
            hop += 1;
            let dt = m.begin_hop(hop, SIM_SR, SIM_FFT);
            for &f in notes.iter() {
                m.add(f, -20.0, 0.9, weight, dt);
            }
            est_dt += dt;
            if hop % 4 == 0 {
                let (s, bass) = m.sounding_now(CHORD_MIN_STRENGTH);
                let shown = st.update(est_dt, &rank_chords(&s, bass));
                out.push((hop as f32 * dt, shown.best().map(|c| (c.root_pc, c.quality))));
                est_dt = 0.0;
            }
        }
    }
    out
}

const AM: [f32; 3] = [220.0, 261.6256, 329.6276];
const CMAJ: [f32; 3] = [261.6256, 329.6276, 391.9954];
const G7: [f32; 4] = [195.9977, 246.9417, 293.6648, 349.2282];

/// The chord-change criteria at "Now window" `now_s`: Am -> C -> G7, 2 s each, at weights 1.0 and
/// 0.5, every chord shows within 1.3 s of its start and the previous one does not come back.
/// Prints the time each chord took.
fn check_chord_changes(now_s: f32) -> Result<(), String> {
    let expect = [(9u8, Quality::Min), (0, Quality::Maj), (7, Quality::Dom7)];
    for weight in [1.0f32, 0.5] {
        let log = simulate_chords_at(now_s, &[&AM, &CMAJ, &G7], 2.0, weight);
        for (k, want) in expect.iter().enumerate() {
            let start = 2.0 * k as f32;
            let first = log
                .iter()
                .find(|(t, s)| *t >= start && *t < start + 2.0 && *s == Some(*want))
                .ok_or_else(|| format!("now {now_s} weight {weight}: chord {k} {want:?} never shown"))?
                .0;
            eprintln!("now {now_s} weight {weight}: chord {k} shown after {:.2} s", first - start);
            if first - start > 1.3 {
                return Err(format!("now {now_s} weight {weight}: chord {k} shown after {} s", first - start));
            }
            if k > 0 {
                let prev = expect[k - 1];
                if let Some((t, _)) = log.iter().find(|(t, s)| *t > first && *t < start + 2.0 && *s == Some(prev)) {
                    return Err(format!("now {now_s} weight {weight}: old chord still shown at {t} s"));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn chord_changes_show_within_1_3_s_and_the_old_chord_leaves() {
    check_chord_changes(TAU_CHORD_S).unwrap();
}

#[test]
fn now_window_minimum_is_the_smallest_tenth_that_still_reads_chords() {
    let min = *NOW_WINDOW_RANGE.start();
    assert_eq!((min, *NOW_WINDOW_RANGE.end()), (0.4, 2.0));
    check_chord_changes(min).unwrap();
    // One step lower, notes of weight 0.5 are never read (those of weight 1.0 still are).
    let err = check_chord_changes(min - 0.1).unwrap_err();
    assert!(err.contains("weight 0.5: chord 0") && err.ends_with("never shown"), "{err}");
}

#[test]
fn a_long_held_chord_replaces_the_old_one_too() {
    // Am then C, 8 s each: the old reading must not survive the first seconds of the new chord.
    let log = simulate_chords(&[&AM, &CMAJ], 8.0, 1.0);
    let shown = |t: f32| log.iter().find(|(x, _)| *x >= t).unwrap().1;
    assert_eq!(shown(7.5), Some((9, Quality::Min)));
    assert_eq!(shown(9.5), Some((0, Quality::Maj)));
    assert_eq!(shown(15.5), Some((0, Quality::Maj)));
}

// ---- Task 12: tunable decay constants ----

use spectral_forge::dsp::note_tracker::memory::MemoryTaus;
use spectral_forge::editor::partial_overlay::NOW_WINDOW_RANGE;

#[test]
fn defaults_are_the_tuned_taus() {
    let t = MemoryTaus::default();
    assert_eq!((t.bars, t.key, t.chord), (3.0, 60.0, 0.5));
    assert_eq!((TAU_BARS_S, TAU_KEY_S, TAU_CHORD_S), (3.0, 60.0, 0.5));
    assert_eq!(NoteMemory::new().taus(), t);
}

#[test]
fn set_taus_changes_decay_without_a_jump() {
    let mut m = NoteMemory::new();
    m.add(220.0, -20.0, 0.9, 1.0, 1.0);
    let before = (snapshot(&m), m.chord_strength(57).to_bits());
    m.set_taus(MemoryTaus { bars: 1.0, key: 10.0, chord: 2.0 });
    assert_eq!(before, (snapshot(&m), m.chord_strength(57).to_bits()), "setting taus must not touch the memory");
    assert_eq!(m.taus(), MemoryTaus { bars: 1.0, key: 10.0, chord: 2.0 });
    let (a, h, c) = (m.bin(57).unwrap().acc, m.pitch_class_histogram()[9], -(1.0 - m.chord_strength(57)).ln());
    m.advance(2.0);
    assert!((m.bin(57).unwrap().acc - a * (-2.0f32 / 1.0).exp()).abs() < 1e-5);
    assert!((m.pitch_class_histogram()[9] - h * (-2.0f32 / 10.0).exp()).abs() < 1e-5);
    let c2 = -(1.0 - m.chord_strength(57)).ln();
    assert!((c2 - c * (-2.0f32 / 2.0).exp()).abs() < 1e-4, "{c2} vs {c}");
    // Clamped into [0.05, 3600] seconds.
    m.set_taus(MemoryTaus { bars: 0.0, key: 1.0e9, chord: -3.0 });
    assert_eq!(m.taus(), MemoryTaus { bars: 0.05, key: 3600.0, chord: 0.05 });
    // clear() and a config change forget the memory but keep the configured taus.
    m.clear();
    assert_eq!(m.taus(), MemoryTaus { bars: 0.05, key: 3600.0, chord: 0.05 });
    m.begin_hop(1, 48000., 2048);
    m.begin_hop(2, 48000., 4096);
    assert_eq!(m.taus().key, 3600.0);
}

#[test]
fn hop_gap_cap_follows_the_key_window_but_never_below_the_default() {
    let fed = |key: f32| {
        let mut m = NoteMemory::new();
        m.set_taus(MemoryTaus { bars: 12.0, key, chord: 0.5 });
        let dt = m.begin_hop(10, 48000., 2048);
        for _ in 0..200 {
            m.add(220.0, -20.0, 0.9, 1.0, dt);
        }
        m
    };
    let aged = |key: f32| {
        let mut m = fed(key);
        let a0 = m.bin(57).unwrap().acc;
        m.begin_hop(10 + 1_000_000, 48000., 2048);
        m.bin(57).unwrap().acc / a0
    };
    let dt = 512.0 / 48000.0;
    // A huge gap ages by the cap: max(key window, 60 s), plus the hop's own dt.
    assert!((aged(5.0) - (-(60.0 + dt) / 12.0f32).exp()).abs() < 1e-6, "short key window: the default cap");
    assert!((aged(120.0) - (-(120.0 + dt) / 12.0f32).exp()).abs() < 1e-6, "long key window: its own cap");
    assert_eq!(fed(5.0).age_cap_s(), TAU_KEY_S);
    assert_eq!(fed(300.0).age_cap_s(), 300.0);
}

#[test]
fn non_finite_taus_are_ignored() {
    let mut m = NoteMemory::new();
    m.set_taus(MemoryTaus { bars: 2.0, key: 30.0, chord: 1.0 });
    m.set_taus(MemoryTaus { bars: f32::NAN, key: f32::INFINITY, chord: f32::NEG_INFINITY });
    assert_eq!(m.taus(), MemoryTaus { bars: 2.0, key: 30.0, chord: 1.0 });
    // A mix: only the finite one applies.
    m.set_taus(MemoryTaus { bars: f32::NAN, key: 45.0, chord: f32::NAN });
    assert_eq!(m.taus(), MemoryTaus { bars: 2.0, key: 45.0, chord: 1.0 });
    // The memory still ages finitely.
    m.add(220.0, -20.0, 0.9, 1.0, 1.0);
    m.advance(1.0);
    assert!(m.bin(57).unwrap().acc.is_finite() && m.bin(57).unwrap().acc > 0.0);
}
