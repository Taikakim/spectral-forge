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
