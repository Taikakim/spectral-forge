//! Per-hop harmonic series finder (note layer, task 11).

mod common;

use common::{log_ramp, voice, Wave};
use spectral_forge::dsp::note_tracker::{
    Note, NoteConfig, NoteTracker, Series, SeriesFinder, MAX_NOTES, MAX_NOTE_HARMONICS,
};
use spectral_forge::dsp::partial_tracker::{Partial, PartialState, PartialTracker, TrackerConfig};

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

/// Whether some series sits within 10 cents of `f0` and holds at least 4 harmonics.
fn has_series_near(out: &[Series], f0: f32) -> bool {
    out.iter().any(|s| cents(s.f0_hz, f0).abs() <= 10.0 && s.count >= 4)
}

/// A wide-band saw-like bass (harmonics 1..60, 0.1/h) plus a non-harmonic treble voice (harmonics
/// 1..8, 0.05/h): the treble's partials sit on or near the bass's dense upper comb and must not
/// be swallowed as "shared" with it. Observed: see `bass_plus_treble_report`.
fn bass_treble(bass: f32, treble: f32) -> Vec<Partial> {
    let mut ps = Vec::new();
    stack(&mut ps, bass, 1..=60, 0.1);
    stack(&mut ps, treble, 1..=8, 0.05);
    ps
}

#[test]
fn bass_plus_treble_both_found() {
    // Pairs from the review probe. At a6e692d (no beyond-cap sharing) the first two found the
    // treble and the last two did not; the first two are required, the others are recorded.
    let mut f = SeriesFinder::new();
    for (i, &(bass, treble)) in [(55.0f32, 700.0f32), (82.4, 1500.0), (55.0, 1234.0), (41.2, 987.0)].iter().enumerate() {
        let ps = bass_treble(bass, treble);
        let out = f.find(&ps, &NoteConfig::default()).to_vec();
        let bass_found = has_series_near(&out, bass);
        let treble_found = has_series_near(&out, treble);
        eprintln!("bass {bass} treble {treble}: bass found {bass_found}, treble found {treble_found}, series f0 {:?}",
            out.iter().map(|s| (s.f0_hz * 10.0).round() / 10.0).collect::<Vec<_>>());
        assert!(bass_found, "bass {bass} lost");
        if i < 2 {
            assert!(treble_found, "treble {treble} over bass {bass} lost");
        }
    }
}

/// Bass with only `nh` harmonics plus a treble: the worst cases of the round-2 review (a narrow
/// bass must never hide treble partials). Treble found, as at a6e692d (the bass series itself may
/// pick up a treble partial and shift by a few cents, as at the base, so only the treble is checked).
#[test]
fn narrow_bass_plus_treble_found() {
    let mut f = SeriesFinder::new();
    for &(bass, nh, treble) in &[(41.2f32, 8u32, 1000.0f32), (41.2, 8, 2000.0), (55.0, 16, 1500.0)] {
        let mut ps = Vec::new();
        stack(&mut ps, bass, 1..=nh, 0.1);
        stack(&mut ps, treble, 1..=8, 0.05);
        let out = f.find(&ps, &NoteConfig::default()).to_vec();
        assert!(has_series_near(&out, treble), "treble {treble} over bass {bass} ({nh} harmonics) lost");
    }
}

/// Sweep: bass harmonics 1..nh (0.1/h) plus a treble f0 swept 400-2500 Hz in 135 log steps
/// (harmonics 1..8, 0.05/h); counts the steps where the treble is found. The counts are
/// what a6e692d (no beyond-cap sharing) finds; the finder must not find fewer.
#[test]
fn bass_treble_sweep_not_worse_than_base() {
    // rows: bass 41.2, 55, 82.4, 110 Hz; columns: nh = 8, 16, 32, 60, 100.
    const BASE: [[u32; 5]; 4] = [
        [135, 135, 131, 115, 72],
        [135, 135, 127, 115, 77],
        [132, 130, 126, 115, 92],
        [130, 128, 126, 111, 107],
    ];
    let mut f = SeriesFinder::new();
    let cfg = NoteConfig::default();
    for (r, &bass) in [41.2f32, 55.0, 82.4, 110.0].iter().enumerate() {
        for (c, &nh) in [8u32, 16, 32, 60, 100].iter().enumerate() {
            let mut found = 0;
            for k in 0..135 {
                let tf = 400.0 * (2500.0f32 / 400.0).powf(k as f32 / 134.0);
                let mut ps = Vec::new();
                stack(&mut ps, bass, 1..=nh, 0.1);
                stack(&mut ps, tf, 1..=8, 0.05);
                let out = f.find(&ps, &cfg);
                if out.iter().any(|s| cents(s.f0_hz, tf).abs() <= 10.0 && s.count >= 4) {
                    found += 1;
                }
            }
            eprintln!("sweep bass {bass} nh {nh}: found {found} (base {})", BASE[r][c]);
            assert!(found >= BASE[r][c], "bass {bass} nh {nh}: {found} < base {}", BASE[r][c]);
        }
    }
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

// ── NoteTracker (task 12): inputs are the real PartialTracker on synthesised audio ───────────

const N: usize = 2048;
const SR: f32 = 48_000.0;
const HOP: usize = N / 4;

/// Per hop: (partials seen by the note tracker, notes it returned).
struct Run {
    partials: Vec<Vec<Partial>>,
    notes: Vec<Vec<Note>>,
}

fn run_notes(signal: &[f32]) -> Run {
    run_notes_cfg(signal, &NoteConfig::default())
}

fn run_notes_cfg(signal: &[f32], ncfg: &NoteConfig) -> Run {
    let frames = common::stft_frames(signal, N);
    let mut pt = PartialTracker::new();
    pt.reset(SR, N);
    let mut nt = NoteTracker::new();
    nt.reset(SR, N);
    let tcfg = TrackerConfig::default();
    let mut run = Run { partials: Vec::new(), notes: Vec::new() };
    for fr in &frames {
        let ps = pt.process_hop(fr, &tcfg).to_vec();
        let notes = nt.process_hop(&ps, ncfg).to_vec();
        run.partials.push(ps);
        run.notes.push(notes);
    }
    run
}

/// Centre time (s) of STFT frame `i`.
fn centre(i: usize) -> f64 {
    (i * HOP + N / 2) as f64 / SR as f64
}

/// First frame whose centre is at or after `t` seconds.
fn frame_at(t: f64) -> usize {
    ((t * SR as f64 - (N / 2) as f64) / HOP as f64).ceil().max(0.0) as usize
}

fn distinct_ids(notes: &[Vec<Note>]) -> Vec<u32> {
    let mut ids: Vec<u32> = notes.iter().flatten().map(|n| n.id).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn assert_notes_valid(notes: &[Note]) {
    assert!(notes.len() <= MAX_NOTES);
    assert!(notes.windows(2).all(|w| w[0].id < w[1].id), "ids ascending");
    for n in notes {
        assert!(n.f0_hz.is_finite() && n.f0_hz > 0.0, "{n:?}");
        assert!(n.level_db.is_finite() && n.confidence.is_finite(), "{n:?}");
        assert!((0.0..=1.0).contains(&n.confidence), "{n:?}");
        assert!(n.profile.iter().all(|p| p.is_finite()), "{n:?}");
    }
}

#[test]
fn portamento_is_one_note() {
    // Saw A3 (220 Hz) held 0.3 s, glides to C4 (261.63 Hz) in 100 ms (log-linear), held 0.3 s.
    let sig = voice(SR, 0.7, Wave::Saw, 0.2, |t| log_ramp(t, 0.3, 0.1, 220.0, 261.6256), None);
    let run = run_notes(&sig);
    let ids = distinct_ids(&run.notes);
    eprintln!("portamento ids: {ids:?}");
    assert_eq!(ids.len(), 1, "ids {ids:?}");
    // The note is present for the whole span after it exists, and ends on C4.
    let first = run.notes.iter().position(|n| !n.is_empty()).expect("a note");
    assert!(first < frame_at(0.3), "note appears by {first}");
    for (i, ns) in run.notes.iter().enumerate().skip(first) {
        assert_eq!(ns.len(), 1, "hop {i}: {ns:?}");
        assert_notes_valid(ns);
    }
    let last = run.notes.last().unwrap()[0];
    assert!(cents(last.f0_hz, 261.6256).abs() < 20.0, "final f0 {}", last.f0_hz);
}

#[test]
fn legato_step_is_two_notes() {
    // Saw A3 (220 Hz) 0.4 s, hard step (phase-continuous, no glide) to E4 (329.63 Hz) 0.4 s.
    let sig = voice(SR, 0.8, Wave::Saw, 0.2, |t| if t < 0.4 { 220.0 } else { 329.6276 }, None);
    let run = run_notes(&sig);
    let ids = distinct_ids(&run.notes);
    eprintln!("legato ids: {ids:?}");
    assert_eq!(ids.len(), 2, "ids {ids:?}");
    // The first id sits near A3, the second near E4.
    let f_of = |id: u32, i: usize| run.notes[i].iter().find(|n| n.id == id).map(|n| n.f0_hz);
    assert!(cents(f_of(ids[0], frame_at(0.3)).unwrap(), 220.0).abs() < 20.0);
    assert!(cents(f_of(ids[1], frame_at(0.7)).unwrap(), 329.6276).abs() < 20.0);
    run.notes.iter().for_each(|n| assert_notes_valid(n));
}

#[test]
fn filter_sweep_keeps_note() {
    // Saw at A3 for 1 s under a one-pole low-pass swept 500 Hz -> 4 kHz (exponential).
    let fc = |t: f64| 500.0 * 8.0f64.powf(t / 1.0);
    let sig = voice(SR, 1.0, Wave::Saw, 0.3, |_| 220.0, Some(&fc));
    let run = run_notes(&sig);
    let ids = distinct_ids(&run.notes);
    eprintln!("filter sweep ids: {ids:?}");
    assert_eq!(ids.len(), 1, "ids {ids:?}");
    let first = run.notes.iter().position(|n| !n.is_empty()).expect("a note");
    assert!(run.notes[first..].iter().all(|n| n.len() == 1), "note present throughout");
    run.notes.iter().for_each(|n| assert_notes_valid(n));
}

/// A saw (1/h) gliding up through a square (odd harmonics) gliding down, over `secs` seconds,
/// between `lo` and `hi` Hz; the f0s cross at the half-way point. Checks that the id of the
/// rising note before the crossing still belongs to a rising note after it, and likewise for
/// the falling one.
fn check_crossing(lo: f64, hi: f64, secs: f64) {
    let up = move |t: f64| log_ramp(t, 0.0, secs, lo, hi);
    let down = move |t: f64| log_ramp(t, 0.0, secs, hi, lo);
    let a = voice(SR, secs as f32, Wave::Saw, 0.15, up, None);
    let b = voice(SR, secs as f32, Wave::Square, 0.1, down, None);
    let sig: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
    let run = run_notes(&sig);
    // The note whose f0 is nearest `f` at hop `i` (within 80 cents), if any.
    let near = |i: usize, f: f64| -> Option<Note> {
        run.notes[i]
            .iter()
            .filter(|n| cents(n.f0_hz, f as f32).abs() < 80.0)
            .min_by(|x, y| cents(x.f0_hz, f as f32).abs().total_cmp(&cents(y.f0_hz, f as f32).abs()))
            .copied()
    };
    let f_of = |id: u32, i: usize| run.notes[i].iter().find(|n| n.id == id).map(|n| n.f0_hz);
    // Before the crossing: the rising note is the one at the saw's f0 (below the square's).
    let (b1, b2) = (frame_at(0.25 * secs), frame_at(0.35 * secs));
    let rising = near(b1, up(centre(b1))).expect("saw note before crossing").id;
    let falling = near(b1, down(centre(b1))).expect("square note before crossing").id;
    assert_ne!(rising, falling);
    assert!(f_of(rising, b2).unwrap() > f_of(rising, b1).unwrap(), "rising before");
    assert!(f_of(falling, b2).unwrap() < f_of(falling, b1).unwrap(), "falling before");
    // After the crossing the same ids must still go up and down respectively.
    let (a1, a2) = (frame_at(0.65 * secs), frame_at(0.8 * secs));
    let (fr1, fr2) = (f_of(rising, a1), f_of(rising, a2));
    let (ff1, ff2) = (f_of(falling, a1), f_of(falling, a2));
    eprintln!("crossing {lo}-{hi} Hz {secs} s: rising id {rising} {fr1:?}->{fr2:?}, falling id {falling} {ff1:?}->{ff2:?}");
    let ids = distinct_ids(&run.notes);
    eprintln!("crossing ids: {ids:?}");
    // Measured 7 ids at 400-800 Hz (two voices plus five junk notes; 4 before the beyond-cap
    // narrowing); a regression towards the 18-id behaviour of the low register must fail here.
    assert!(ids.len() <= 9, "{} distinct ids: {ids:?}", ids.len());
    let (fr1, fr2) = (fr1.expect("rising id alive after the crossing"), fr2.expect("rising id alive"));
    let (ff1, ff2) = (ff1.expect("falling id alive after the crossing"), ff2.expect("falling id alive"));
    assert!(fr2 > fr1, "rising id keeps rising after the crossing");
    assert!(ff2 < ff1, "falling id keeps falling after the crossing");
    run.notes.iter().for_each(|n| assert_notes_valid(n));
}

#[test]
fn crossing_voices_keep_ids() {
    // Mid register: f0s cross at about 566 Hz after 0.5 s.
    check_crossing(400.0, 800.0, 1.0);
}

/// Known limit (measured, see the task-12 report): at 150 -> 300 Hz the partial tracker emits
/// about 200 partials, most of them short-lived junk, the series finder loses the square for
/// about 15 hops around and after the unison, and the falling voice's id does not survive the
/// crossing with the default 40 ms coast (2 finder hops at 2048).
#[test]
#[ignore = "known limit: low register crossing, see task-12 report"]
fn crossing_voices_low_register_known_limit() {
    check_crossing(150.0, 300.0, 1.0);
}

#[test]
fn silence_kills_notes() {
    // Saw for 0.5 s, then digital silence for 0.5 s.
    let mut sig = voice(SR, 0.5, Wave::Saw, 0.2, |_| 220.0, None);
    sig.extend(std::iter::repeat(0.0f32).take(24_000));
    let run = run_notes(&sig);
    // 40 ms coast + 40 ms fade = 2 + 2 finder hops at 2048 / 48 kHz = 8 hops, plus slack.
    let bound = 8 + 2;
    let sound_end = frame_at(0.5);
    assert!(run.notes[sound_end - 2].len() == 1, "note alive while the sound lasts");
    for ns in &run.notes {
        assert_notes_valid(ns);
    }
    // Hops after the partials disappear: the tracker's partial list is empty from `gone`.
    let gone = (sound_end..run.partials.len()).find(|&i| run.partials[i].is_empty()).expect("partials end");
    let dead = (sound_end..run.notes.len()).find(|&i| run.notes[i].is_empty()).expect("notes end");
    eprintln!("silence: sound ends hop {sound_end}, partials empty from {gone}, notes empty from {dead}, bound {bound}");
    assert!(dead <= gone + bound, "notes outlive partials by {} hops (bound {bound})", dead as i64 - gone as i64);
    assert!(run.notes[dead..].iter().all(|n| n.is_empty()), "stays empty");
}

#[test]
fn partial_id_zero_is_a_member() {
    // The partial tracker's first id is 0; members store id + 1 so it is not mistaken for absent.
    let mut ps = Vec::new();
    stack(&mut ps, 220.0, 1..=8, 0.1);
    assert_eq!(ps[0].id, 0);
    let mut nt = NoteTracker::new();
    nt.reset(SR, N);
    let cfg = NoteConfig::default();
    let mut out = Vec::new();
    for _ in 0..4 {
        out = nt.process_hop(&ps, &cfg).to_vec();
    }
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0].members[0], 1, "partial id 0 stored as 1");
    assert_eq!(out[0].members[7], 8);
    assert_eq!(out[0].harmonic_count, 8);
    // Reset clears everything and restarts the ids.
    nt.reset(SR, N);
    assert!(nt.process_hop(&[], &cfg).is_empty());
}

#[test]
fn dense_input_does_not_overflow_notes() {
    let mut ps = Vec::new();
    for i in 0..40 {
        stack(&mut ps, 70.0 * 1.07f32.powi(i), 1..=6, 0.1);
    }
    let mut nt = NoteTracker::new();
    nt.reset(SR, N);
    let cfg = NoteConfig::default();
    for _ in 0..10 {
        assert_notes_valid(nt.process_hop(&ps, &cfg));
    }
    assert!(nt.process_hop(&ps, &cfg).len() <= MAX_NOTES);
}

/// Per-hop `(state, id)` of the single note of a hand-built run, `None` when there is none.
fn lifecycle(present: &[bool]) -> Vec<Option<(PartialState, u32)>> {
    let mut ps = Vec::new();
    stack(&mut ps, 220.0, 1..=8, 0.1);
    // The finder runs every hop here: the state sequence below is in hops (task 13 throttling).
    // Coast and fade are time-based: at 2048 / 48 kHz a hop is 10.67 ms, so 21 ms = 2 hops each.
    let cfg = NoteConfig { finder_every: 1, coast_ms: 21.0, fade_ms: 21.0, ..NoteConfig::default() };
    let mut nt = NoteTracker::new();
    nt.reset(SR, N);
    present
        .iter()
        .map(|&p| {
            let out = nt.process_hop(if p { &ps } else { &[] }, &cfg);
            assert!(out.len() <= 1, "{out:?}");
            out.first().map(|n| (n.state, n.id))
        })
        .collect()
}

#[test]
fn note_lifecycle_states() {
    use PartialState::*;
    // 6 hops of sound, then silence: seen (candidate), Born, Active x4, Coasting x2, Dying x2, gone.
    let mut present = vec![true; 6];
    present.extend([false; 6]);
    let seq = lifecycle(&present);
    let states: Vec<Option<PartialState>> = seq.iter().map(|o| o.map(|(s, _)| s)).collect();
    assert_eq!(
        states,
        [
            None, Some(Born), Some(Active), Some(Active), Some(Active), Some(Active),
            Some(Coasting), Some(Coasting), Some(Dying), Some(Dying), None, None
        ]
    );
    // A 2-hop gap (Coasting twice) and the same partials back: same id, Active again.
    let mut present = vec![true; 5];
    present.extend([false; 2]);
    present.extend([true; 3]);
    let seq = lifecycle(&present);
    let id = seq[1].expect("born at hop 1").1;
    assert!(seq[5..7].iter().all(|o| matches!(o, Some((Coasting, i)) if *i == id)), "{seq:?}");
    assert!(seq[7..].iter().all(|o| matches!(o, Some((Active, i)) if *i == id)), "{seq:?}");
    // After the gap is longer than coast + fade the note is gone and a new id is born.
    let mut present = vec![true; 5];
    present.extend([false; 6]);
    present.extend([true; 3]);
    let seq = lifecycle(&present);
    assert!(seq[10].is_none());
    let new_id = seq.last().unwrap().expect("reborn").1;
    assert_ne!(new_id, id);
}

#[test]
fn level_db_is_always_finite() {
    let mut ps = Vec::new();
    stack(&mut ps, 220.0, 1..=8, 1.0e19);
    let mut nt = NoteTracker::new();
    nt.reset(SR, N);
    for _ in 0..4 {
        assert_notes_valid(nt.process_hop(&ps, &NoteConfig::default()));
    }
    assert_eq!(nt.notes().len(), 1);
}

#[test]
fn throttled_finder_keeps_one_id_and_notes_die() {
    // Default `finder_every = 2`: a held stack is one note with one id on every hop once born
    // (also on the hops without the finder), then dies after the sound stops.
    let mut ps = Vec::new();
    stack(&mut ps, 220.0, 1..=8, 0.1);
    let cfg = NoteConfig::default();
    assert_eq!(cfg.finder_every, 2);
    let mut nt = NoteTracker::new();
    nt.reset(SR, N);
    let mut ids = Vec::new();
    let mut counts = Vec::new();
    for hop in 0..40 {
        let out = nt.process_hop(if hop < 20 { &ps } else { &[] }, &cfg);
        assert_notes_valid(out);
        counts.push(out.len());
        ids.extend(out.iter().map(|n| n.id));
        if let Some(n) = out.first() {
            assert!((n.f0_hz / 220.0 - 1.0).abs() < 0.01, "{n:?}");
        }
    }
    ids.dedup();
    assert_eq!(ids, [0], "ids {ids:?}");
    assert!(counts[8..20].iter().all(|&c| c == 1), "{counts:?}");
    assert_eq!(counts[39], 0, "{counts:?}");
}

// ── Task 14: tuning (timbre 5 dB, gate 100 c, held f0 while unmatched, time-based coast/fade) ──

/// Harmonics 1..=8 of `f0` as partials with ids `id0..id0 + 8`; amplitude `0.1 / h`, tilted down by
/// `tilt_db * (h - 1) / 7` dB (0 = the plain 1/h stack). A tilt of `t` dB is a mean profile
/// distance of `t / 2` dB from the plain stack (harmonic 1 stays the strongest in both).
fn tone(f0: f32, id0: u32, tilt_db: f32) -> Vec<Partial> {
    (1..=8u32)
        .map(|h| {
            let g = 10f32.powf(-tilt_db * (h - 1) as f32 / 7.0 / 20.0);
            partial(id0 + h - 1, f0 * h as f32, 0.1 / h as f32 * g)
        })
        .collect()
}

fn shift_cents(f: f32, c: f32) -> f32 {
    f * 2f32.powf(c / 1200.0)
}

/// Feeds one frame per hop into a fresh tracker at `fft` and returns the notes of every hop.
fn run_frames(frames: &[Vec<Partial>], cfg: &NoteConfig, fft: usize) -> Vec<Vec<Note>> {
    let mut nt = NoteTracker::new();
    nt.reset(SR, fft);
    frames.iter().map(|ps| nt.process_hop(ps, cfg).to_vec()).collect()
}

fn ids_of(out: &[Vec<Note>]) -> Vec<u32> {
    distinct_ids(out)
}

#[test]
fn task14_defaults() {
    let cfg = NoteConfig::default();
    assert_eq!(cfg.timbre_max_db, 5.0);
    assert_eq!(cfg.pitch_gate_cents, 100.0);
    assert_eq!(cfg.coast_ms, 40.0);
    assert_eq!(cfg.fade_ms, 40.0);
    assert_eq!(cfg.finder_every, 2);
}

#[test]
fn unmatched_note_holds_its_f0() {
    // A tone rising 12.5 cents per hop (25 per finder hop) loads a clearly non-zero Kalman rate.
    let cfg = NoteConfig::default();
    let mut frames: Vec<Vec<Partial>> =
        (0..24).map(|h| tone(shift_cents(220.0, 12.5 * h as f32), 0, 0.0)).collect();
    frames.extend((0..16).map(|_| Vec::new()));
    let out = run_frames(&frames, &cfg, N);
    assert_eq!(ids_of(&out).len(), 1, "one note");
    // While the sound lasts the note follows the pitch, also on the hops without the finder
    // (odd hops report the Kalman prediction, which moves with the rate).
    let f = |h: usize| out[h][0].f0_hz;
    assert!(f(21) > f(20) * 1.0005, "an Active note still extrapolates between finder hops: {} {}", f(20), f(21));
    // Once unmatched (Coasting, then Dying) the reported f0 is frozen until the note is gone.
    let first_coast = (24..frames.len()).find(|&h| out[h].first().map_or(false, |n| n.state == PartialState::Coasting)).expect("coasting");
    let held = out[first_coast][0].f0_hz;
    // It is the f0 of the last finder hop that matched (hop 22), not the extrapolation of hop 23.
    assert_eq!(held, out[22][0].f0_hz);
    assert!(cents(held, shift_cents(220.0, 12.5 * 22.0)).abs() < 40.0, "held f0 {held} is near the last pitch");
    let mut seen = 0;
    for h in first_coast..frames.len() {
        let Some(n) = out[h].first() else { break };
        assert!(matches!(n.state, PartialState::Coasting | PartialState::Dying), "hop {h}: {:?}", n.state);
        assert_eq!(n.f0_hz, held, "hop {h} ({:?}): reported f0 must not extrapolate", n.state);
        seen += 1;
    }
    assert_eq!(seen, 8, "2 coast + 2 dying finder hops = 8 hops at 2048");
}

/// Hops (from the first unmatched finder hop) a lone held note stays Coasting, then Dying, then gone.
fn silence_counts(fft: usize, cfg: &NoteConfig) -> (usize, usize) {
    let mut frames: Vec<Vec<Partial>> = (0..20).map(|_| tone(220.0, 0, 0.0)).collect();
    frames.extend((0..24).map(|_| Vec::new()));
    let out = run_frames(&frames, cfg, fft);
    assert_eq!(out[19].len(), 1, "alive while the sound lasts");
    let count = |s: PartialState| out[20..].iter().filter(|ns| ns.first().map_or(false, |n| n.state == s)).count();
    let gone = (20..out.len()).find(|&h| out[h].is_empty()).expect("note ends");
    assert!(out[gone..].iter().all(|ns| ns.is_empty()));
    assert_eq!(gone - 20, count(PartialState::Coasting) + count(PartialState::Dying));
    (count(PartialState::Coasting), count(PartialState::Dying))
}

#[test]
fn coast_and_fade_are_time_based() {
    let cfg = NoteConfig::default();
    // 2048 / 48 kHz: hop 10.67 ms, finder hop 21.3 ms: 40 ms = 2 finder hops each (the old
    // `coast_hops = fade_hops = 2`), i.e. 4 + 4 plain hops.
    assert_eq!(silence_counts(2048, &cfg), (4, 4));
    // 8192 / 48 kHz: finder hop 85.3 ms: 40 ms = 1 finder hop each, i.e. 2 + 2 plain hops
    // (the old counts would have held the dead note for 4 + 4).
    assert_eq!(silence_counts(8192, &cfg), (2, 2));
    // Longer times give more hops: 100 ms at 2048 is ceil(100 / 21.33) = 5 finder hops.
    let long = NoteConfig { coast_ms: 100.0, fade_ms: 100.0, ..cfg };
    assert_eq!(silence_counts(2048, &long), (10, 10));
}

/// Two tones back to back (the second with fresh partial ids, as the partial tracker hands out
/// for a new note): ids seen over the whole run.
fn consecutive(f_b: f32, tilt_b: f32) -> Vec<u32> {
    let mut frames: Vec<Vec<Partial>> = (0..30).map(|_| tone(220.0, 0, 0.0)).collect();
    frames.extend((0..30).map(|_| tone(f_b, 100, tilt_b)));
    ids_of(&run_frames(&frames, &NoteConfig::default(), N))
}

#[test]
fn different_timbre_is_not_linked() {
    // 90 cents (inside both the old and the new gate), mean profile distance 7 dB (tilt 14 dB):
    // the old 9 dB limit linked them, the new 5 dB limit does not.
    assert_eq!(consecutive(shift_cents(220.0, 90.0), 14.0).len(), 2);
    // The same pitch with the same timbre is still one note (new ids, linked by pitch + timbre).
    assert_eq!(consecutive(shift_cents(220.0, 90.0), 0.0).len(), 1);
}

#[test]
fn pitch_step_beyond_the_gate_is_not_linked() {
    // 130 cents with an identical profile: inside the old 150 cent gate, outside the new 100.
    assert_eq!(consecutive(shift_cents(220.0, 130.0), 0.0).len(), 2);
    // And the brief's case: a 200 cent step with a profile 7 dB off.
    assert_eq!(consecutive(shift_cents(220.0, 200.0), 14.0).len(), 2);
}

#[test]
fn gradual_glide_stays_one_note() {
    // 25 cents per finder hop (12.5 per hop), same partials, for 100 hops (500 cents).
    let frames: Vec<Vec<Partial>> = (0..100).map(|h| tone(shift_cents(220.0, 12.5 * h as f32), 0, 0.0)).collect();
    let out = run_frames(&frames, &NoteConfig::default(), N);
    assert_eq!(ids_of(&out).len(), 1);
}

#[test]
fn clean_bass_line_one_note_per_pitch() {
    // C3 (130.81), D#3 (155.56), A#2 (116.54), 40 hops each, legato, fresh partials per pitch.
    let pitches = [130.8128f32, 155.5635, 116.5409];
    let mut frames: Vec<Vec<Partial>> = Vec::new();
    for (i, &f) in pitches.iter().enumerate() {
        frames.extend((0..40).map(|_| tone(f, 100 * i as u32, 0.0)));
    }
    let out = run_frames(&frames, &NoteConfig::default(), N);
    assert_eq!(ids_of(&out), [0, 1, 2], "a new id at each change, none extra");
    for (i, &f) in pitches.iter().enumerate() {
        let ns = &out[40 * i + 39];
        assert_eq!(ns.len(), 1, "segment {i}: {ns:?}");
        assert_eq!(ns[0].id, i as u32);
        assert!(cents(ns[0].f0_hz, f).abs() < 15.0, "segment {i}: f0 {}", ns[0].f0_hz);
    }
}
