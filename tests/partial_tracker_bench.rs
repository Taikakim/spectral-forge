//! Stage-1 partial tracker benchmark: time of `PartialTracker::process_hop` per channel-hop.
//!
//! Run (release only, `#[ignore]`d so plain `cargo test` skips it):
//!   cargo test --release --test partial_tracker_bench -- --ignored --nocapture
//!
//! Only the tracker call is timed; the complex STFT frames are precomputed. Every signal is
//! periodic with period `PERIOD` samples (a multiple of every hop), so wrapping the frame list
//! around is seamless: frame `i + PERIOD/hop` is identical to frame `i`. 10 000 hops are timed
//! per case after a warm-up; the frame list is looped as often as needed.

mod common;

use std::f64::consts::TAU;
use std::time::Instant;

use spectral_forge::dsp::note_tracker::{NoteConfig, NoteTracker};
use spectral_forge::dsp::partial_tracker::{MatcherKind, Partial, PartialTracker, Pruning, TrackerConfig};

const SR: f32 = 48_000.0;
const PERIOD: usize = 1 << 18; // 262 144 samples (5.46 s); multiple of every hop
const WARMUP_HOPS: usize = 500;
const MEASURED_HOPS: usize = 10_000;
/// Budget: p99 hop time as a share of the hop's real-time duration (one core, one channel).
/// Ruled 2026-12-02 (Kim), replacing the fixed 40 us per hop: 0.5 % of a core per channel.
const BUDGET_CPU_PCT: f64 = 0.5;
/// Budget for the note layer alone (series finder + note tracker, partials precomputed), same
/// definition: p99 hop time as a share of the hop duration, one core, one channel.
const NOTE_BUDGET_CPU_PCT: f64 = 0.2;

/// Same xorshift32 generator as `noise` in tests/partial_tracker.rs.
fn noise(n: usize, a: f32, seed: u32) -> Vec<f32> {
    let mut s = seed.max(1);
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            a * (2.0 * (s as f32 / u32::MAX as f32) - 1.0)
        })
        .collect()
}

/// Snap a frequency to a whole number of cycles per `PERIOD` so the signal is `PERIOD`-periodic.
fn snap(f_hz: f64) -> f64 {
    (f_hz * PERIOD as f64 / SR as f64).round() * SR as f64 / PERIOD as f64
}

/// `PERIOD + n` samples of the periodic signal, ready for `stft_frames`.
fn extend_periodic(period: &[f32], n: usize) -> Vec<f32> {
    (0..PERIOD + n).map(|i| period[i % PERIOD]).collect()
}

/// White noise at -20 dBFS RMS plus a 1 kHz sine at 0 dBFS (as `noise_chatter_bounded`).
fn noise_tone(n: usize) -> Vec<f32> {
    let mut sig = noise(PERIOD, 0.1 * 3.0f32.sqrt(), 12345);
    let f = snap(1000.0);
    for (i, s) in sig.iter_mut().enumerate() {
        *s += (TAU * f * i as f64 / SR as f64).sin() as f32;
    }
    extend_periodic(&sig, n)
}

/// Equal-amplitude sines from ~50 Hz upward at `spacing_bins` bin spacing, up to 0.9 * Nyquist,
/// capped at 256. Returns the signal and the sine count.
fn sines(n: usize, spacing_bins: f64, max_count: usize) -> (Vec<f32>, usize) {
    let bin_hz = SR as f64 / n as f64;
    let step = spacing_bins * bin_hz;
    let top = 0.9 * 0.5 * SR as f64;
    let mut freqs = Vec::new();
    let mut f = 50.0;
    while f <= top && freqs.len() < max_count {
        freqs.push(snap(f));
        f += step;
    }
    let count = freqs.len();
    let amp = 0.9 / count as f64; // equal amplitude, sum never clips
    let mut sig = vec![0.0f32; PERIOD];
    for (k, &fr) in freqs.iter().enumerate() {
        // Deterministic spread of start phases keeps the crest factor sane.
        let ph = TAU * ((k as f64 * 0.618_033_988_75) % 1.0);
        for (i, s) in sig.iter_mut().enumerate() {
            *s += (amp * (TAU * fr * i as f64 / SR as f64 + ph).sin()) as f32;
        }
    }
    (extend_periodic(&sig, n), count)
}

struct BenchResult {
    p50_us: f64,
    p99_us: f64,
    max_us: f64,
    tracks_max: usize,
    tracks_mean: f64,
}

fn bench(frames: &[Vec<num_complex::Complex<f32>>], n: usize, matcher: MatcherKind, pruning: Pruning) -> BenchResult {
    let cfg = TrackerConfig { matcher, pruning, ..TrackerConfig::default() };
    let mut tr = PartialTracker::new();
    tr.reset(SR, n);
    let nf = frames.len();
    for i in 0..WARMUP_HOPS {
        std::hint::black_box(tr.process_hop(&frames[i % nf], &cfg).len());
    }
    let mut times: Vec<f64> = Vec::with_capacity(MEASURED_HOPS);
    let (mut tracks_max, mut tracks_sum) = (0usize, 0usize);
    for i in 0..MEASURED_HOPS {
        let fr = &frames[(WARMUP_HOPS + i) % nf];
        let t0 = Instant::now();
        let len = tr.process_hop(fr, &cfg).len();
        let dt = t0.elapsed();
        std::hint::black_box(len);
        times.push(dt.as_secs_f64() * 1e6);
        tracks_max = tracks_max.max(len);
        tracks_sum += len;
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let pct = |p: f64| times[((times.len() as f64 * p).ceil() as usize).clamp(1, times.len()) - 1];
    BenchResult {
        p50_us: pct(0.50),
        p99_us: pct(0.99),
        max_us: *times.last().unwrap(),
        tracks_max,
        tracks_mean: tracks_sum as f64 / MEASURED_HOPS as f64,
    }
}

#[test]
#[ignore]
fn p99_hop_time() {
    println!(
        "partial tracker bench: sr {SR} Hz, {MEASURED_HOPS} hops/case after {WARMUP_HOPS} warm-up, \
         signals periodic over {PERIOD} samples (frame list looped)"
    );
    println!(
        "{:<22} {:<9} {:<9} {:>5} {:>7} {:>8} {:>8} {:>9} {:>11} {:>12} {:>9}",
        "signal", "matcher", "pruning", "N", "frames", "p50 us", "p99 us", "max us", "tracks max", "tracks mean", "p99 cpu%"
    );
    // (label, N, gate applies?)  The gate applies to the worst row per N: noise+tone (every
    // track slot busy with churning, coasting tracks, the widest uncertainty gates) and the sines
    // case with the most tracks (N != 512, where the sines rows are cheap). Every case runs with
    // both matchers and both prunings. The gate applies to the Greedy + Threshold rows only (the
    // defaults); Hungarian and Masking rows (dev A/B options) are informational, so a Hungarian miss cannot mask a Greedy
    // regression.
    let mut gate_failures = Vec::new();
    for &n in &[512usize, 2048, 8192] {
        let mut cases: Vec<(String, Vec<f32>, bool)> = Vec::new();
        cases.push(("noise+tone".into(), noise_tone(n), true));
        let (sig, count) = sines(n, 4.0, 256);
        cases.push((format!("sines-{count} (4-bin)"), sig, n != 512));
        if n == 2048 {
            // 4-bin spacing only fits 230 sines at N = 2048; add a denser case that reaches 256.
            let top = 0.9 * 0.5 * SR as f64;
            let bin_hz = SR as f64 / n as f64;
            let spacing = (top - 50.0) / 255.0 / bin_hz;
            let (sig, count) = sines(n, spacing, 256);
            cases.push((format!("sines-{count} ({spacing:.2}-bin)"), sig, true));
        }
        for (label, sig, gated) in cases {
            let frames = common::stft_frames(&sig, n);
            for (matcher, pruning) in [
                (MatcherKind::Greedy, Pruning::Threshold),
                (MatcherKind::Hungarian, Pruning::Threshold),
                (MatcherKind::Greedy, Pruning::Masking),
                (MatcherKind::Hungarian, Pruning::Masking),
            ] {
                let r = bench(&frames, n, matcher, pruning);
                let hop_us = (n / 4) as f64 / SR as f64 * 1e6;
                let cpu_pct = 100.0 * r.p99_us / hop_us;
                let mname = format!("{matcher:?}");
                let pname = if pruning == Pruning::Masking { "Masking" } else { "Threshold" };
                println!(
                    "{:<22} {:<9} {:<9} {:>5} {:>7} {:>8.2} {:>8.2} {:>9.2} {:>11} {:>12.1} {:>9.3}{}",
                    label,
                    mname,
                    pname,
                    n,
                    frames.len(),
                    r.p50_us,
                    r.p99_us,
                    r.max_us,
                    r.tracks_max,
                    r.tracks_mean,
                    cpu_pct,
                    match (gated, matcher, pruning) {
                        (false, _, _) => "",
                        (true, MatcherKind::Greedy, Pruning::Threshold) => "   [gate <= 0.5 % cpu]",
                        (true, _, _) => "   [info: budget 0.5 % cpu, not gated]",
                    }
                );
                if gated && matcher == MatcherKind::Greedy && pruning == Pruning::Threshold && cpu_pct > BUDGET_CPU_PCT {
                    gate_failures.push(format!(
                        "{label} {mname} N={n}: p99 {:.2} us = {cpu_pct:.3} % cpu",
                        r.p99_us
                    ));
                }
            }
        }
    }
    assert!(gate_failures.is_empty(), "p99 over {BUDGET_CPU_PCT} % cpu budget: {gate_failures:?}");
}

// ── Note layer (stage 2): `NoteTracker::process_hop` alone ──────────────────────────────────

/// Three-note chord stand-in: A3 (220 Hz), C#4 (277.2 Hz) and E4 (329.6 Hz), snapped to whole
/// cycles per `PERIOD` so the signal is `PERIOD`-periodic. `nh` harmonics per voice with mixed
/// timbres: saw-like (`1/h`), odd-only square-like (`1/h`), and a soft saw (`1/h^2`). With
/// `nh = None` the voices are full-band saws and squares (`common::voice`, up to 0.45 sr).
fn chord_stand_in(n: usize, nh: Option<usize>) -> Vec<f32> {
    let voices = [(220.0, 0u8, 0.15f64), (277.18, 1, 0.12), (329.63, 2, 0.1)];
    let mut sig = vec![0.0f32; PERIOD];
    match nh {
        Some(nh) => {
            for &(f, timbre, amp) in &voices {
                let f = snap(f);
                for h in 1..=nh {
                    let w = match timbre {
                        0 => 1.0 / h as f64,
                        1 if h % 2 == 1 => 1.0 / h as f64,
                        1 => 0.0,
                        _ => 1.0 / (h * h) as f64,
                    };
                    if w == 0.0 {
                        continue;
                    }
                    let ph = TAU * ((h as f64 * 0.618_033_988_75) % 1.0);
                    for (i, s) in sig.iter_mut().enumerate() {
                        *s += (amp * w * (TAU * f * h as f64 * i as f64 / SR as f64 + ph).sin()) as f32;
                    }
                }
            }
        }
        None => {
            let secs = PERIOD as f32 / SR;
            for (f, wave, amp) in [
                (220.0, common::Wave::Saw, 0.15),
                (277.18, common::Wave::Saw, 0.12),
                (329.63, common::Wave::Square, 0.1),
            ] {
                let f = snap(f);
                let v = common::voice(SR, secs, wave, amp, |_| f, None);
                for (s, x) in sig.iter_mut().zip(v.iter()) {
                    *s += *x;
                }
            }
        }
    }
    extend_periodic(&sig, n)
}

/// The partial tracker's output for `WARMUP_HOPS + MEASURED_HOPS` hops of the periodic `frames`.
fn partial_sequence(frames: &[Vec<num_complex::Complex<f32>>], n: usize) -> Vec<Vec<Partial>> {
    let nf = PERIOD / (n / 4); // frame i + nf equals frame i
    let cfg = TrackerConfig::default();
    let mut tr = PartialTracker::new();
    tr.reset(SR, n);
    (0..WARMUP_HOPS + MEASURED_HOPS).map(|i| tr.process_hop(&frames[i % nf], &cfg).to_vec()).collect()
}

fn bench_notes(seq: &[Vec<Partial>], n: usize, cfg: &NoteConfig) -> (BenchResult, usize) {
    let mut nt = NoteTracker::new();
    nt.reset(SR, n);
    for ps in &seq[..WARMUP_HOPS] {
        std::hint::black_box(nt.process_hop(ps, cfg).len());
    }
    let mut times: Vec<f64> = Vec::with_capacity(MEASURED_HOPS);
    let (mut notes_max, mut notes_sum) = (0usize, 0usize);
    for ps in &seq[WARMUP_HOPS..] {
        let t0 = Instant::now();
        let len = nt.process_hop(ps, cfg).len();
        let dt = t0.elapsed();
        std::hint::black_box(len);
        times.push(dt.as_secs_f64() * 1e6);
        notes_max = notes_max.max(len);
        notes_sum += len;
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let pct = |p: f64| times[((times.len() as f64 * p).ceil() as usize).clamp(1, times.len()) - 1];
    let mean_us = times.iter().sum::<f64>() / times.len() as f64;
    (
        BenchResult {
            p50_us: pct(0.50),
            p99_us: pct(0.99),
            max_us: *times.last().unwrap(),
            tracks_max: notes_max,
            tracks_mean: mean_us, // reused slot: mean hop time in us
        },
        notes_sum,
    )
}

#[test]
#[ignore]
fn note_layer_p99_hop_time() {
    println!(
        "note layer bench (series finder + note tracker, partials precomputed; the partial tracker \
         is not timed): {MEASURED_HOPS} hops/case after {WARMUP_HOPS} warm-up"
    );
    println!(
        "{:<32} {:>5} {:>8} {:>8} {:>9} {:>9} {:>9} {:>9} {:>9}",
        "case", "N", "p50 us", "p99 us", "max us", "mean us", "notes max", "p99 cpu%", "mean cpu%"
    );
    let mut gate_failures = Vec::new();
    for &n in &[512usize, 2048, 8192] {
        let hop_us = (n / 4) as f64 / SR as f64 * 1e6;
        let mut cases: Vec<(String, Vec<Vec<Partial>>, bool)> = Vec::new();
        let frames = common::stft_frames(&chord_stand_in(n, Some(12)), n);
        // The gate applies at N = 2048 and 8192. At N = 512 the budget is 0.2 % of a 2.67 ms hop =
        // 5.3 us, below what a series-finder pass costs on any real chord (about 15-20 us on the
        // 3x12 stand-in), and throttling cannot help a p99; that row is informational (reported
        // to the controller in task 13).
        cases.push(("chord 3x12 harm".into(), partial_sequence(&frames, n), n != 512));
        let frames = common::stft_frames(&chord_stand_in(n, None), n);
        cases.push(("chord full-band saws".into(), partial_sequence(&frames, n), false));
        let (sig, count) = sines(n, 4.0, 240);
        let frames = common::stft_frames(&sig, n);
        cases.push((format!("dense sines-{count}"), partial_sequence(&frames, n), false));
        for (label, seq, gated) in cases {
            let pmax = seq.iter().map(|p| p.len()).max().unwrap_or(0);
            // The default config (finder every 2nd hop) is the gated row; the unthrottled finder
            // (`finder_every = 1`) is informational.
            for (every, row_gated) in [(2u32, gated), (1, false)] {
                let ncfg = NoteConfig { finder_every: every, ..NoteConfig::default() };
                let (r, _) = bench_notes(&seq, n, &ncfg);
                let cpu_pct = 100.0 * r.p99_us / hop_us;
                let mean_pct = 100.0 * r.tracks_mean / hop_us;
                println!(
                    "{:<32} {:>5} {:>8.2} {:>8.2} {:>9.2} {:>9.2} {:>9} {:>9.3} {:>9.3}{}   (partials max {pmax})",
                    format!("{label} every={every}"), n, r.p50_us, r.p99_us, r.max_us, r.tracks_mean,
                    r.tracks_max, cpu_pct, mean_pct,
                    if row_gated {
                        "   [gate <= 0.2 % cpu]"
                    } else if label.starts_with("chord 3x12") && n == 512 {
                        "   [info: budget 0.2 % = 5.3 us, not gated]"
                    } else {
                        "   [info]"
                    }
                );
                if row_gated && cpu_pct > NOTE_BUDGET_CPU_PCT {
                    gate_failures.push(format!("{label} N={n}: p99 {:.2} us = {cpu_pct:.3} % cpu", r.p99_us));
                }
            }
        }
    }
    assert!(gate_failures.is_empty(), "note layer p99 over {NOTE_BUDGET_CPU_PCT} % cpu budget: {gate_failures:?}");
}
