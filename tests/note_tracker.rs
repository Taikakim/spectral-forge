//! Per-hop harmonic series finder (note layer, task 11).

use spectral_forge::dsp::note_tracker::{NoteConfig, Series, SeriesFinder, MAX_NOTES, MAX_NOTE_HARMONICS};
use spectral_forge::dsp::partial_tracker::{Partial, PartialState};

fn partial(id: u32, f: f32, amp: f32) -> Partial {
    Partial {
        id,
        freq_hz: f,
        amp,
        slope_hz_s: 0.0,
        age: 20,
        state: PartialState::Active,
        noisiness: 0.0,
        low_k: 0,
        high_k: 0,
    }
}

fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2()
}

/// Harmonics `hs` of `f0` with amplitude `gain / h`.
fn stack(out: &mut Vec<Partial>, f0: f32, hs: std::ops::RangeInclusive<u32>, gain: f32) {
    for h in hs {
        let id = out.len() as u32;
        out.push(partial(id, f0 * h as f32, gain / h as f32));
    }
}

fn check_series_valid(s: &Series, partials: &[Partial]) {
    let n = s.members.iter().filter(|&&m| m != 0).count();
    assert_eq!(n, s.count as usize, "count matches non-empty members");
    for &m in s.members.iter().filter(|&&m| m != 0) {
        assert!((m as usize) <= partials.len());
    }
    assert!(s.members.len() == MAX_NOTE_HARMONICS);
    assert!(s.f0_hz.is_finite() && s.score.is_finite());
}

#[test]
fn single_saw_one_series() {
    let mut ps = Vec::new();
    stack(&mut ps, 220.0, 1..=12, 0.1);
    let mut f = SeriesFinder::new();
    let out = f.find(&ps, &NoteConfig::default());
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(cents(out[0].f0_hz, 220.0).abs() <= 10.0, "f0 {}", out[0].f0_hz);
    assert_eq!(out[0].count, 12);
    assert_eq!(out[0].shared, 0);
    check_series_valid(&out[0], &ps);
}

/// Build a chord; partials within 10 cents of an existing one are one partial (as the tracker
/// would see a coincident harmonic), the louder one's frequency kept and amplitudes summed.
fn chord(f0s: &[f32], nh: u32) -> Vec<Partial> {
    let mut ps: Vec<Partial> = Vec::new();
    for &f0 in f0s {
        for h in 1..=nh {
            let f = f0 * h as f32;
            let a = 0.1 / h as f32;
            if let Some(p) = ps.iter_mut().find(|p| cents(p.freq_hz, f).abs() < 10.0) {
                if a > p.amp {
                    p.freq_hz = f;
                }
                p.amp += a;
            } else {
                let id = ps.len() as u32;
                ps.push(partial(id, f, a));
            }
        }
    }
    ps
}

#[test]
fn three_note_chord() {
    let notes = [261.626f32, 329.628, 391.995]; // C4 E4 G4 (equal temperament)
    let ps = chord(&notes, 8);
    let mut f = SeriesFinder::new();
    let out = f.find(&ps, &NoteConfig::default()).to_vec();
    assert_eq!(out.len(), 3, "{out:#?}");
    for &n in &notes {
        assert!(
            out.iter().any(|s| cents(s.f0_hz, n).abs() <= 10.0),
            "no series near {n}: {:?}",
            out.iter().map(|s| s.f0_hz).collect::<Vec<_>>()
        );
    }
    for s in &out {
        check_series_valid(s, &ps);
        assert!(s.count >= 6, "count {}", s.count);
    }
    // Coincident harmonics exist (G4 h2 ~ C4 h3) and every partial used twice is marked shared
    // in each series that uses it.
    let mut shared_seen = 0;
    for pi in 0..ps.len() as u32 {
        let users: Vec<(&Series, usize)> = out
            .iter()
            .filter_map(|s| s.members.iter().position(|&m| m == pi + 1).map(|h| (s, h)))
            .collect();
        if users.len() > 1 {
            for (s, h) in users {
                assert!(s.shared & (1 << h) != 0, "partial {pi} used twice but not marked shared");
                shared_seen += 1;
            }
        }
    }
    assert!(shared_seen >= 2, "expected at least one shared coincidence");
}

#[test]
fn missing_fundamental() {
    let mut ps = Vec::new();
    stack(&mut ps, 55.0, 2..=8, 0.1);
    let mut f = SeriesFinder::new();
    let out = f.find(&ps, &NoteConfig::default());
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(cents(out[0].f0_hz, 55.0).abs() <= 10.0, "f0 {}", out[0].f0_hz);
    assert_eq!(out[0].count, 7);
    assert_eq!(out[0].members[0], 0, "h = 1 is absent");
}

/// A2 (110 Hz, harmonics 1..10) and A3 (220 Hz detuned +40 cents, harmonics 1..8, quieter), each
/// with odd and even harmonics. With a perfectly tuned octave A3's partials are a strict subset of
/// A2's even harmonics and cannot honestly be told apart (see `exact_octave_is_one_series`).
#[test]
fn octave_pair_not_merged() {
    let a3 = 220.0 * 2f32.powf(40.0 / 1200.0);
    let mut ps = Vec::new();
    stack(&mut ps, 110.0, 1..=10, 0.1);
    stack(&mut ps, a3, 1..=8, 0.05);
    let mut f = SeriesFinder::new();
    let out = f.find(&ps, &NoteConfig::default()).to_vec();
    assert_eq!(out.len(), 2, "{out:#?}");
    assert!(out.iter().any(|s| cents(s.f0_hz, 110.0).abs() <= 10.0));
    assert!(out.iter().any(|s| cents(s.f0_hz, a3).abs() <= 10.0));
    for s in &out {
        check_series_valid(s, &ps);
        assert_eq!(s.shared, 0);
    }
}

/// Documented limit: an exactly tuned octave is one series (the upper note adds no partial that is
/// not already a harmonic of the lower one).
#[test]
fn exact_octave_is_one_series() {
    let mut ps = Vec::new();
    stack(&mut ps, 110.0, 1..=10, 0.1);
    stack(&mut ps, 220.0, 1..=8, 0.05);
    // Coincident partials merge, as the tracker would report them.
    let mut merged: Vec<Partial> = Vec::new();
    for p in ps {
        if let Some(q) = merged.iter_mut().find(|q| cents(q.freq_hz, p.freq_hz).abs() < 1.0) {
            q.amp += p.amp;
        } else {
            merged.push(partial(merged.len() as u32, p.freq_hz, p.amp));
        }
    }
    let mut f = SeriesFinder::new();
    let out = f.find(&merged, &NoteConfig::default());
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(cents(out[0].f0_hz, 110.0).abs() <= 10.0);
}

#[test]
fn two_harmonics_rejected() {
    let mut ps = Vec::new();
    stack(&mut ps, 220.0, 1..=2, 0.1);
    let mut f = SeriesFinder::new();
    assert!(f.find(&ps, &NoteConfig::default()).is_empty());
}

#[test]
fn dense_input_capped() {
    // 40 unrelated fundamentals (geometric, ratio 1.07), 6 harmonics each: 240 partials.
    let mut ps = Vec::new();
    for i in 0..40 {
        let f0 = 70.0 * 1.07f32.powi(i);
        stack(&mut ps, f0, 1..=6, 0.1);
    }
    assert_eq!(ps.len(), 240);
    let mut f = SeriesFinder::new();
    let out = f.find(&ps, &NoteConfig::default());
    assert!(out.len() <= MAX_NOTES, "{}", out.len());
    for s in out {
        check_series_valid(s, &ps);
    }
    // Scores are sorted descending.
    assert!(out.windows(2).all(|w| w[0].score >= w[1].score));
    // More partials than the tracker's capacity, with dead/invalid ones mixed in, must not panic.
    let mut many: Vec<Partial> = (0..400u32).map(|i| partial(i, 50.0 + 7.3 * i as f32, 0.01)).collect();
    many[3].state = PartialState::Dying;
    many[4].freq_hz = f32::NAN;
    many[5].freq_hz = 0.0;
    many[6].amp = f32::INFINITY;
    let out = f.find(&many, &NoteConfig::default());
    assert!(out.len() <= MAX_NOTES);
    assert!(f.find(&[], &NoteConfig::default()).is_empty());
}
