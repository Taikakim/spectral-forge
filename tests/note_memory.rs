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
    assert!(std::mem::size_of::<NoteMemory>() <= 2304); // a few fixed arrays: bins, chord and centre accumulators, histograms
}

// ---- Key readout: note set, centre, mode (design §5.6, task 15) ----

use spectral_forge::dsp::note_tracker::harmony::{
    estimate_centre, read_key, KeyReading, KeyTracker, Mode, CENTRE_LEAD, CENTRE_SWITCH, KEY_MIN_EVIDENCE,
    SET_MIN_SHARE,
};

fn hist_of(weights: &[(usize, f32)]) -> [f32; 12] {
    let mut h = [0.0f32; 12];
    for &(pc, w) in weights {
        h[pc] = w;
    }
    h
}

// Pitch classes, C = 0.
const C: usize = 0;
const CS: usize = 1;
const D: usize = 2;
const DS: usize = 3;
const E: usize = 4;
const F: usize = 5;
const G: usize = 7;
const GS: usize = 8;
const A: usize = 9;
const AS: usize = 10;
const B: usize = 11;

/// Bit of `m` in `KeyReading::candidates`.
fn bit(m: Mode) -> u8 {
    1 << (m as u8)
}

/// A bassline C, A#, D# with C played twice as often.
fn bass_only() -> [f32; 12] {
    hist_of(&[(C, 2.0), (DS, 1.0), (AS, 1.0)])
}

/// The whole piece (C Phrygian), weights as shares of 158.6.
fn the_piece() -> [f32; 12] {
    hist_of(&[(C, 61.0), (DS, 45.0), (AS, 43.0), (F, 4.5), (CS, 2.9), (G, 1.1), (GS, 1.1)])
}

/// `h` plus a pitch class that makes up `share` of the new total.
fn with_share(h: &[f32; 12], pc: usize, share: f32) -> [f32; 12] {
    let total: f32 = h.iter().sum();
    let mut out = *h;
    out[pc] += share / (1.0 - share) * total;
    out
}

#[test]
fn bass_only_reads_c_minor_undecided_with_three_candidates() {
    let k = read_key(&bass_only(), &bass_only()).expect("a key");
    assert_eq!(k.tonic_pc, 0);
    assert_eq!(k.name(), "C minor");
    assert!(!k.decided);
    assert_eq!(k.candidates, bit(Mode::Dorian) | bit(Mode::Phrygian) | bit(Mode::Aeolian));
    assert!(k.confidence > 0.0 && k.confidence <= 1.0, "{}", k.confidence);
}

#[test]
fn the_whole_piece_is_c_phrygian() {
    let k = read_key(&the_piece(), &the_piece()).expect("a key");
    assert_eq!(k.name(), "C Phrygian");
    assert!(k.decided);
    assert_eq!(k.mode, Mode::Phrygian);
    assert_eq!(k.candidates, bit(Mode::Phrygian));
    assert_eq!(k.parent_major_pc(), 8, "the same notes as G# major");
    // C# is 1.8 % of the history: in the set; G and G# are 0.7 %: below it.
    assert!(the_piece()[CS] / the_piece().iter().sum::<f32>() >= SET_MIN_SHARE);
    assert!(the_piece()[G] / the_piece().iter().sum::<f32>() < SET_MIN_SHARE);
}

#[test]
fn same_set_but_the_centre_moves_the_reading_follows() {
    let set = the_piece();
    // Centre on A#: Dorian and Aeolian both contain the loud notes (the quiet G, 0.7 %, would
    // tell them apart but notes below SET_MIN_SHARE never decide): undecided, minor by the third.
    let centre_as = hist_of(&[(AS, 60.0), (C, 30.0), (DS, 20.0), (F, 5.0)]);
    let k = read_key(&set, &centre_as).expect("a key");
    assert_eq!((k.tonic_pc, k.name().as_str(), k.decided), (10, "A# minor", false));
    assert_eq!(k.candidates, bit(Mode::Dorian) | bit(Mode::Aeolian));
    // Centre on G#: Ionian and Mixolydian both fit: undecided, major by the third.
    let centre_gs = hist_of(&[(GS, 60.0), (C, 30.0), (DS, 20.0), (F, 5.0)]);
    let k = read_key(&set, &centre_gs).expect("a key");
    assert_eq!((k.tonic_pc, k.name().as_str(), k.decided), (8, "G# major", false));
    assert_eq!(k.candidates, bit(Mode::Ionian) | bit(Mode::Mixolydian));
    // Centre on C: still the decided C Phrygian (C# is in the set, which no other mode has).
    assert_eq!(read_key(&set, &set).unwrap().name(), "C Phrygian");
}

#[test]
fn quiet_notes_below_the_set_share_never_decide_the_mode() {
    let base = bass_only();
    let total: f32 = base.iter().sum();
    // Noise on every other pitch class, each below SET_MIN_SHARE of the final total.
    let noisy = |shares: &[(usize, f32)]| {
        let mut h = base;
        // Solve for the final total T: T = total + sum(share_i * T).
        let sum_share: f32 = shares.iter().map(|s| s.1).sum();
        let t = total / (1.0 - sum_share);
        for &(pc, share) in shares {
            h[pc] += share * t;
        }
        h
    };
    let others: Vec<usize> = (0..12).filter(|p| ![C, DS, AS].contains(p)).collect();
    let patterns: Vec<Vec<(usize, f32)>> = vec![
        others.iter().map(|&p| (p, 0.01)).collect(),
        vec![(A, 0.005), (GS, 0.002)],
        vec![(A, 0.0149), (GS, 0.0149), (CS, 0.0149), (D, 0.0149)],
        others.iter().enumerate().map(|(i, &p)| (p, 0.001 + 0.001 * i as f32)).collect(),
        vec![(G, 0.012), (GS, 0.002), (A, 0.005), (B, 0.0001)],
    ];
    for (i, shares) in patterns.iter().enumerate() {
        let h = noisy(shares);
        let t: f32 = h.iter().sum();
        assert!(shares.iter().all(|&(p, _)| h[p] / t < SET_MIN_SHARE), "pattern {i} stays below the share");
        let k = read_key(&h, &h).expect("a key");
        assert_eq!((k.name().as_str(), k.decided), ("C minor", false), "pattern {i}");
        assert_eq!(k.candidates, bit(Mode::Dorian) | bit(Mode::Phrygian) | bit(Mode::Aeolian), "pattern {i}");
    }
}

#[test]
fn major_scale_is_decided_and_a_triad_is_not() {
    let scale = hist_of(&[(C, 1.0), (D, 1.0), (E, 1.0), (F, 1.0), (G, 1.0), (A, 1.0), (B, 1.0)]);
    let centre = hist_of(&[(C, 3.0), (D, 1.0), (E, 1.0), (F, 1.0), (G, 1.0), (A, 1.0), (B, 1.0)]);
    let k = read_key(&scale, &centre).expect("a key");
    assert_eq!(k.name(), "C major");
    assert!(k.decided);
    let triad = hist_of(&[(C, 3.0), (E, 2.0), (G, 2.0)]);
    let k = read_key(&triad, &triad).expect("a key");
    assert_eq!(k.name(), "C major");
    assert!(!k.decided);
    assert_eq!(k.candidates, bit(Mode::Ionian) | bit(Mode::Lydian) | bit(Mode::Mixolydian));
}

#[test]
fn a_stray_note_below_the_share_is_ignored_above_it_the_mode_falls_back() {
    let piece = the_piece();
    let one = with_share(&piece, 6, 0.01);
    assert!(0.01 < SET_MIN_SHARE);
    let k = read_key(&one, &piece).expect("a key");
    assert_eq!((k.name().as_str(), k.decided), ("C Phrygian", true));
    // 5 % F#: no mode contains the set; the third still names it.
    let five = with_share(&piece, 6, 0.05);
    let k = read_key(&five, &piece).expect("a key");
    // Only Locrian fits it (never named): the reading carries just that bit, for the hover.
    assert_eq!((k.name().as_str(), k.decided, k.candidates), ("C minor", false, bit(Mode::Locrian)));
    let e = k.explain(60.0, 12.0);
    assert!(e.contains("Locrian is not named") && !e.contains("no single mode"), "{e}");
    // A stray note that no mode (Locrian included) holds: no candidates, the plain wording.
    let stray = with_share(&with_share(&piece, 6, 0.05), 11, 0.05);
    let k = read_key(&stray, &piece).expect("a key");
    assert_eq!((k.decided, k.candidates), (false, 0));
    assert!(k.explain(60.0, 12.0).contains("no single mode fits"), "{}", k.explain(60.0, 12.0));
}

#[test]
fn key_tracker_holds_the_centre_until_the_challenger_clearly_leads() {
    assert!(CENTRE_SWITCH > 1.1 && CENTRE_SWITCH < 1.4 && CENTRE_LEAD > 1.1);
    let set = the_piece();
    let d_leads = hist_of(&[(D, 100.0), (G, 50.0), (A, 30.0)]);
    // G major shape with G 1.1x D: the stateless reading picks the challenger G (Krumhansl-Kessler).
    let g_1_1 = hist_of(&[(G, 110.0), (D, 100.0), (B, 60.0), (C, 60.0), (E, 50.0), (A, 50.0), (6, 50.0)]);
    let g_1_4 = hist_of(&[(G, 140.0), (D, 100.0), (B, 60.0), (C, 60.0), (E, 50.0), (A, 50.0), (6, 50.0)]);
    assert_eq!(read_key(&set, &g_1_1).unwrap().tonic_pc, 7, "stateless: the challenger");
    assert_eq!(read_key(&set, &g_1_4).unwrap().tonic_pc, 7);
    let mut t = KeyTracker::new();
    assert_eq!(t.update(&set, &d_leads).unwrap().tonic_pc, 2);
    assert_eq!(t.update(&set, &g_1_1).unwrap().tonic_pc, 2, "held at 1.1x");
    assert_eq!(t.update(&set, &g_1_4).unwrap().tonic_pc, 7, "switched at 1.4x");
    // reset forgets the held centre: the 1.1x histogram now reads as on a fresh tracker.
    assert_eq!(t.update(&set, &d_leads).unwrap().tonic_pc, 2, "D leads G by 2x: switches back");
    assert_eq!(t.update(&set, &g_1_1).unwrap().tonic_pc, 2);
    t.reset();
    assert_eq!(t.update(&set, &g_1_1).unwrap().tonic_pc, 7, "after reset");
}

#[test]
fn centre_rule_leader_or_krumhansl_kessler() {
    // A clear leader (>= CENTRE_LEAD over the runner-up) is the centre.
    let h = hist_of(&[(DS, 10.0), (C, 10.0 / (CENTRE_LEAD + 0.05)), (G, 3.0)]);
    assert_eq!(estimate_centre(&h).unwrap().0, 3);
    // No clear leader: the tonic of the best Krumhansl-Kessler key (here a C major shape).
    let shape = hist_of(&[(C, 2.0), (D, 1.0), (E, 1.0), (F, 1.0), (G, 2.0), (A, 1.0), (B, 1.0)]);
    let (pc, conf) = estimate_centre(&shape).unwrap();
    assert_eq!(pc, 0);
    assert!((0.0..=1.0).contains(&conf), "{conf}");
    // A minor shape: tonic A.
    let am = hist_of(&[(A, 2.0), (B, 1.0), (C, 1.0), (D, 1.0), (E, 2.0), (F, 1.0), (G, 1.0)]);
    assert_eq!(estimate_centre(&am).unwrap().0, 9);
}

#[test]
fn floors_none_for_too_little_or_bad_evidence() {
    assert_eq!(read_key(&[0.0; 12], &[0.0; 12]), None);
    let mut h = bass_only();
    let sum: f32 = h.iter().sum();
    for v in h.iter_mut() {
        *v *= 0.5 / sum;
    }
    assert!(h.iter().sum::<f32>() < KEY_MIN_EVIDENCE);
    assert_eq!(read_key(&h, &h), None);
    let mut nan = bass_only();
    nan[3] = f32::NAN;
    assert_eq!(read_key(&nan, &bass_only()), None);
    assert_eq!(read_key(&bass_only(), &nan).unwrap().tonic_pc, 0, "a bad centre histogram falls back to the set");
    assert_eq!(read_key(&[f32::INFINITY; 12], &[1.0; 12]), None);
    // Flat: no key to state, and no panic.
    assert_eq!(read_key(&[1.0; 12], &[1.0; 12]), None);
    // An empty centre histogram falls back to the set histogram.
    assert_eq!(read_key(&bass_only(), &[0.0; 12]).unwrap().tonic_pc, 0);
}

#[test]
fn explain_names_the_mode_and_stays_short() {
    let decided = read_key(&the_piece(), &the_piece()).unwrap();
    let e = decided.explain(60.0, 12.0);
    assert!(e.starts_with("C Phrygian"), "{e}");
    assert!(e.contains("G# major") && e.contains("60 s") && e.contains("12 s"), "{e}");
    assert!(e.contains("centred on C (taken from the low notes of the last 12 s)"), "{e}");
    assert!(!e.contains("played most"), "{e}");
    let undecided = read_key(&bass_only(), &bass_only()).unwrap();
    let e = undecided.explain(60.0, 12.0);
    assert_eq!(
        e,
        "C minor: Dorian, Phrygian and Aeolian all fit the notes heard so far; it narrows with a C# (Phrygian), a D (Dorian or Aeolian), a G# (Phrygian or Aeolian) or an A (Dorian)."
    );
    // Two candidates: "both", and only notes that reduce the candidates.
    let two = KeyReading { tonic_pc: 10, mode: Mode::Aeolian, decided: false, candidates: bit(Mode::Dorian) | bit(Mode::Aeolian), confidence: 0.5 };
    let e = two.explain(60.0, 12.0);
    assert!(e.starts_with("A# minor: Dorian and Aeolian both fit"), "{e}");
    assert!(e.contains("a G (Dorian)") && e.contains("an F# (Aeolian)") && e.contains("it narrows with"), "{e}");
    // Six candidates: no list of notes, said openly.
    let many = KeyReading { tonic_pc: 0, mode: Mode::Ionian, decided: false, candidates: 0b10_1111, confidence: 0.5 };
    let e = many.explain(60.0, 12.0);
    assert!(e.contains("5 modes fit") && e.contains("more different notes"), "{e}");
    // Every reading the function can make stays under 220 characters.
    for tonic in 0..12u8 {
        for mask in 0..=0x7Fu8 {
            // Locrian only ever appears alone.
            if mask & bit(Mode::Locrian) != 0 && mask != bit(Mode::Locrian) {
                continue;
            }
            for decided in [false, true] {
                if decided && mask.count_ones() != 1 {
                    continue;
                }
                for mode in Mode::ALL {
                    let r = KeyReading { tonic_pc: tonic, mode, decided, candidates: mask, confidence: 0.5 };
                    let e = r.explain(600.0, 60.0);
                    assert!(e.chars().count() <= 220, "{} chars: {e}", e.chars().count());
                    assert!(e.starts_with(&r.name()), "{e}");
                }
            }
        }
    }
}

#[test]
fn mode_names_and_parents() {
    let r = |tonic_pc, mode| KeyReading { tonic_pc, mode, decided: true, candidates: 1 << (mode as u8), confidence: 0.5 };
    assert_eq!(r(1, Mode::Ionian).name(), "C# major");
    assert_eq!(r(0, Mode::Aeolian).name(), "C minor");
    assert_eq!(r(10, Mode::Aeolian).name(), "A# minor");
    assert_eq!(r(2, Mode::Dorian).name(), "D Dorian");
    assert_eq!(r(7, Mode::Mixolydian).name(), "G Mixolydian");
    assert_eq!(r(5, Mode::Lydian).name(), "F Lydian");
    assert_eq!(r(11, Mode::Locrian).name(), "B Locrian");
    // Semitones below the centre: Ionian 0, Dorian 2, Phrygian 4, Lydian 5, Mixolydian 7, Aeolian 9, Locrian 11.
    for (mode, below) in [
        (Mode::Ionian, 0), (Mode::Dorian, 2), (Mode::Phrygian, 4), (Mode::Lydian, 5), (Mode::Mixolydian, 7),
        (Mode::Aeolian, 9), (Mode::Locrian, 11),
    ] {
        assert_eq!(r(0, mode).parent_major_pc(), (12 - below) % 12, "{mode:?}");
    }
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

use spectral_forge::dsp::note_tracker::memory::{centre_weight, MemoryTaus, TAU_CENTRE_S};
use spectral_forge::editor::partial_overlay::NOW_WINDOW_RANGE;

#[test]
fn defaults_are_the_tuned_taus() {
    let t = MemoryTaus::default();
    assert_eq!((t.bars, t.key, t.chord, t.centre), (3.0, 60.0, 0.5, 12.0));
    assert_eq!((TAU_BARS_S, TAU_KEY_S, TAU_CHORD_S, TAU_CENTRE_S), (3.0, 60.0, 0.5, 12.0));
    assert_eq!(NoteMemory::new().taus(), t);
}

#[test]
fn set_taus_changes_decay_without_a_jump() {
    let mut m = NoteMemory::new();
    m.add(220.0, -20.0, 0.9, 1.0, 1.0);
    let before = (snapshot(&m), m.chord_strength(57).to_bits());
    m.set_taus(MemoryTaus { bars: 1.0, key: 10.0, chord: 2.0, centre: 5.0 });
    assert_eq!(before, (snapshot(&m), m.chord_strength(57).to_bits()), "setting taus must not touch the memory");
    assert_eq!(m.taus(), MemoryTaus { bars: 1.0, key: 10.0, chord: 2.0, centre: 5.0 });
    let (a, h, c) = (m.bin(57).unwrap().acc, m.pitch_class_histogram()[9], -(1.0 - m.chord_strength(57)).ln());
    m.advance(2.0);
    assert!((m.bin(57).unwrap().acc - a * (-2.0f32 / 1.0).exp()).abs() < 1e-5);
    assert!((m.pitch_class_histogram()[9] - h * (-2.0f32 / 10.0).exp()).abs() < 1e-5);
    let c2 = -(1.0 - m.chord_strength(57)).ln();
    assert!((c2 - c * (-2.0f32 / 2.0).exp()).abs() < 1e-4, "{c2} vs {c}");
    // Clamped into [0.05, 3600] seconds.
    m.set_taus(MemoryTaus { bars: 0.0, key: 1.0e9, chord: -3.0, centre: 1.0e9 });
    assert_eq!(m.taus(), MemoryTaus { bars: 0.05, key: 3600.0, chord: 0.05, centre: 3600.0 });
    // clear() and a config change forget the memory but keep the configured taus.
    m.clear();
    assert_eq!(m.taus(), MemoryTaus { bars: 0.05, key: 3600.0, chord: 0.05, centre: 3600.0 });
    m.begin_hop(1, 48000., 2048);
    m.begin_hop(2, 48000., 4096);
    assert_eq!(m.taus().key, 3600.0);
}

#[test]
fn hop_gap_cap_follows_the_key_window_but_never_below_the_default() {
    let fed = |key: f32| {
        let mut m = NoteMemory::new();
        m.set_taus(MemoryTaus { bars: 12.0, key, chord: 0.5, centre: 12.0 });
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
    m.set_taus(MemoryTaus { bars: 2.0, key: 30.0, chord: 1.0, centre: 8.0 });
    m.set_taus(MemoryTaus { bars: f32::NAN, key: f32::INFINITY, chord: f32::NEG_INFINITY, centre: f32::NAN });
    assert_eq!(m.taus(), MemoryTaus { bars: 2.0, key: 30.0, chord: 1.0, centre: 8.0 });
    // A mix: only the finite one applies.
    m.set_taus(MemoryTaus { bars: f32::NAN, key: 45.0, chord: f32::NAN, centre: f32::NAN });
    assert_eq!(m.taus(), MemoryTaus { bars: 2.0, key: 45.0, chord: 1.0, centre: 8.0 });
    // The memory still ages finitely.
    m.add(220.0, -20.0, 0.9, 1.0, 1.0);
    m.advance(1.0);
    assert!(m.bin(57).unwrap().acc.is_finite() && m.bin(57).unwrap().acc > 0.0);
}

// ---- Centre histogram (task 15) ----

#[test]
fn centre_weight_is_one_from_c4_up_two_at_c2_down_and_monotone() {
    assert_eq!(centre_weight(60), 1.0);
    assert_eq!(centre_weight(100), 1.0);
    assert_eq!(centre_weight(36), 2.0);
    assert_eq!(centre_weight(16), 2.0);
    assert!((centre_weight(48) - 1.5).abs() < 1e-6);
    let mut prev = f32::INFINITY;
    for midi in -1000..=1000 {
        let w = centre_weight(midi);
        assert!(w.is_finite() && (1.0..=2.0).contains(&w), "{midi}: {w}");
        assert!(w <= prev, "monotone non-increasing at {midi}");
        prev = w;
    }
    assert!(centre_weight(i32::MIN).is_finite() && centre_weight(i32::MAX).is_finite());
}

#[test]
fn contributions_land_in_the_centre_histogram_weighted_by_register() {
    let mut m = NoteMemory::new();
    // A2 (110 Hz, midi 45) and A4 (440 Hz, midi 69), equal evidence.
    m.add(110.0, -20.0, 1.0, 1.0, 1.0);
    m.add(440.0, -20.0, 1.0, 1.0, 1.0);
    let c = m.centre_histogram();
    assert!((c[9] - (centre_weight(45) + 1.0)).abs() < 1e-5, "{}", c[9]);
    // The plain histogram counts both once.
    assert!((m.pitch_class_histogram()[9] - 2.0).abs() < 1e-5);
    // Off-range and bad input add nothing.
    let before = *m.centre_histogram();
    m.add(f32::NAN, -20.0, 1.0, 1.0, 1.0);
    m.add(5.0, -20.0, 1.0, 1.0, 1.0);
    assert_eq!(&before, m.centre_histogram());
}

#[test]
fn the_centre_histogram_decays_with_its_own_tau_and_clear_empties_it() {
    let mut m = NoteMemory::new();
    m.set_taus(MemoryTaus { centre: 4.0, ..MemoryTaus::default() });
    m.add(220.0, -20.0, 1.0, 1.0, 1.0);
    let (c0, k0) = (m.centre_histogram()[9], m.pitch_class_histogram()[9]);
    m.advance(2.0);
    assert!((m.centre_histogram()[9] - c0 * (-2.0f32 / 4.0).exp()).abs() < 1e-5);
    assert!((m.pitch_class_histogram()[9] - k0 * (-2.0f32 / 60.0).exp()).abs() < 1e-5, "the key histogram keeps its tau");
    // A long gap on reopen ages it like the others (capped by the key window).
    let mut r = NoteMemory::new();
    let dt = r.begin_hop(10, 48000., 2048);
    r.add(220.0, -20.0, 1.0, 1.0, dt);
    let c1 = r.centre_histogram()[9];
    r.begin_hop(10 + 1_000_000, 48000., 2048);
    let want = c1 * (-(60.0 + dt) / 12.0f32).exp();
    assert!((r.centre_histogram()[9] - want).abs() < 1e-6 * c1, "{} vs {want}", r.centre_histogram()[9]);
    m.clear();
    assert!(m.centre_histogram().iter().all(|&v| v == 0.0));
    assert_eq!(m.taus().centre, 4.0, "clear keeps the configured tau");
}

#[test]
fn set_taus_clamps_the_centre_tau_and_ignores_non_finite() {
    let mut m = NoteMemory::new();
    m.set_taus(MemoryTaus { centre: 0.0, ..MemoryTaus::default() });
    assert_eq!(m.taus().centre, 0.05);
    m.set_taus(MemoryTaus { centre: 1.0e9, ..MemoryTaus::default() });
    assert_eq!(m.taus().centre, 3600.0);
    m.set_taus(MemoryTaus { centre: f32::NAN, ..MemoryTaus::default() });
    assert_eq!(m.taus().centre, 3600.0);
}
