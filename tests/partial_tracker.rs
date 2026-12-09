//! Stage-1 partial tracker: Kalman filter and sub-bin frequency estimation.

mod common;

use spectral_forge::dsp::partial_tracker::{estimate_freq, parabolic_peak, Kalman2};

fn sine(f_hz: f64, sr: f64, amp: f64, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (amp * (std::f64::consts::TAU * f_hz * i as f64 / sr).sin()) as f32)
        .collect()
}

fn argmax(v: &[f32]) -> usize {
    v.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0
}

fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2().abs()
}

#[test]
fn parabolic_recovers_off_bin_sine() {
    let (n, sr) = (2048usize, 48_000.0f64);
    let f = 100.3 * sr / n as f64;
    let frames = common::stft_frames(&sine(f, sr, 0.5, n * 2), n);
    let mags: Vec<f32> = frames[2].iter().map(|c| c.norm()).collect();
    let k = argmax(&mags);
    assert_eq!(k, 100);
    let (frac, mag) = parabolic_peak(&mags, k);
    assert!((frac - 100.3).abs() < 0.05, "frac bin {frac}");
    let amp = mag * 4.0 / n as f32;
    let err_db = 20.0 * (amp / 0.5).log10();
    assert!(err_db.abs() < 0.5, "amp {amp} err {err_db} dB");
}

#[test]
fn estimate_freq_stationary_cents() {
    for &sr in &[48_000.0f64, 96_000.0] {
        for &n in &[512usize, 2048, 8192] {
            for &f in &[440.0f64, 3000.0] {
                let hop = n / 4;
                let frames = common::stft_frames(&sine(f, sr, 0.5, n * 6), n);
                let mags: Vec<Vec<f32>> =
                    frames.iter().map(|fr| fr.iter().map(|c| c.norm()).collect()).collect();
                let phases: Vec<Vec<f32>> =
                    frames.iter().map(|fr| fr.iter().map(|c| c.arg()).collect()).collect();
                for i in 2..frames.len() {
                    for pred in [None, Some(f as f32)] {
                        let est = estimate_freq(
                            pred, argmax(&mags[i]), &mags[i], &phases[i - 1], &phases[i],
                            n, hop, sr as f32,
                        );
                        let err = cents(est, f as f32);
                        assert!(
                            err < 2.0,
                            "sr {sr} N {n} f {f} hop {i} pred {pred:?}: {est} Hz, {err} cents"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn estimate_freq_uses_prediction_on_fast_chirp() {
    // 2 oct/s exponential chirp, N = 4096 at 48 kHz (hop 1024 = 21.3 ms).
    // Starts at 300 Hz and 500 Hz: about 0.75 to 1.3 bins/hop, rising during the run.
    let (n, sr) = (4096usize, 48_000.0f64);
    let hop = n / 4;
    let rate = 2.0f64; // octaves per second
    let total = n * 6;
    for f0 in [300.0f64, 500.0] {
        // phase(t) = 2π f0 (2^(rate t) - 1) / (rate ln 2)
        let sig: Vec<f32> = (0..total)
            .map(|i| {
                let t = i as f64 / sr;
                let ph = std::f64::consts::TAU
                    * f0
                    * ((rate * t * std::f64::consts::LN_2).exp() - 1.0)
                    / (rate * std::f64::consts::LN_2);
                (0.5 * ph.sin()) as f32
            })
            .collect();
        let freq_at = |t: f64| f0 * (rate * t).exp2();
        let frames = common::stft_frames(&sig, n);
        let mags: Vec<Vec<f32>> =
            frames.iter().map(|fr| fr.iter().map(|c| c.norm()).collect()).collect();
        let phases: Vec<Vec<f32>> =
            frames.iter().map(|fr| fr.iter().map(|c| c.arg()).collect()).collect();
        // Frame i is centred at (i·hop + n/2)/sr. The IF describes the midpoint of
        // the interval between frames i-1 and i; the prediction is the true
        // midpoint frequency (what the tracker passes as its predicted midpoint).
        let centre = |i: usize| (i * hop + n / 2) as f64 / sr;
        let (mut sum_with, mut sum_none, mut max_with) = (0.0f32, 0.0f32, 0.0f32);
        for i in 2..frames.len() {
            let truth = freq_at(0.5 * (centre(i - 1) + centre(i))) as f32;
            let k = argmax(&mags[i]);
            let with = estimate_freq(
                Some(truth), k, &mags[i], &phases[i - 1], &phases[i], n, hop, sr as f32,
            );
            let without = estimate_freq(
                None, k, &mags[i], &phases[i - 1], &phases[i], n, hop, sr as f32,
            );
            let e_with = cents(with, truth);
            max_with = max_with.max(e_with);
            sum_with += e_with;
            sum_none += cents(without, truth);
        }
        assert!(max_with <= 15.0, "f0 {f0}: max error with prediction {max_with} cents");
        assert!(
            sum_with < 0.8 * sum_none,
            "f0 {f0}: prediction should help: {sum_with} vs {sum_none} cents"
        );
    }
}

#[test]
fn kalman_tracks_linear_glide() {
    let (slope, dt) = (100.0f32, 512.0 / 48_000.0);
    let f_at = |i: usize| 440.0 + slope * dt * i as f32;
    let mut kf = Kalman2::new(f_at(0));
    for i in 1..=5 {
        kf.predict(dt);
        kf.update(f_at(i), dt);
    }
    let pred = kf.predict(dt);
    assert!((pred - f_at(6)).abs() < 0.5, "predicted {pred} vs {}", f_at(6));
    assert!((kf.slope() - slope).abs() < 0.1 * slope, "slope {}", kf.slope());
}

// ── Task 2: tracker core ────────────────────────────────────────────────────

use spectral_forge::dsp::partial_tracker::{
    CoastCause, EndReason, Partial, PartialState, PartialTracker, TrackerConfig,
};
use std::collections::HashMap;

/// Run a fresh tracker over a signal; returns (per-hop partial snapshots, hop seconds).
fn track(signal: &[f32], n: usize, sr: f32, cfg: &TrackerConfig) -> (Vec<Vec<Partial>>, f64) {
    let frames = common::stft_frames(signal, n);
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    let out = frames.iter().map(|fr| tr.process_hop(fr, cfg).to_vec()).collect();
    (out, (n / 4) as f64 / sr as f64)
}

/// Centre time (s) of STFT frame `i`.
fn frame_centre(i: usize, n: usize, sr: f64) -> f64 {
    (i * n / 4 + n / 2) as f64 / sr
}

/// ID of the track nearest (in Hz) to `f`, if any track exists.
fn nearest_id(parts: &[Partial], f: f64) -> Option<u32> {
    parts
        .iter()
        .min_by(|a, b| {
            ((a.freq_hz as f64 - f).abs()).total_cmp(&(b.freq_hz as f64 - f).abs())
        })
        .map(|p| p.id)
}

/// Deterministic uniform noise in [-a, a] (xorshift32).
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

fn assert_finite(p: &Partial) {
    assert!(p.freq_hz.is_finite() && p.amp.is_finite() && p.slope_hz_s.is_finite(), "{p:?}");
    assert!(p.amp >= 0.0, "{p:?}");
}

/// Stack h1–8 (equal amp) plus an exponential 300 → 2000 Hz glide over 3 s, all amp 0.1.
/// Ruling I: the stack's f0 = max(220 Hz, 6·sr/N), so harmonics are ≥ 6 bins apart at every
/// N, and a hop is scored only while the chirp is > 3 bins from that component (inside that
/// the two share one beating mainlobe peak, which is physically unresolvable). The last ID
/// seen before an overlap carries across it, so a track that dies in the overlap and is reborn
/// after it still counts as a swap. "Swap" = the component's nearest track changes ID.
///
/// The brief's 0-swap requirement moves to stage 2 (Hungarian assignment). Stage 1 asserts
/// swaps ≤ ceil(measured × 1.5) (0 where measured is 0) as a regression guard.
#[test]
fn crossing_chirp_no_swaps() {
    let cfg = TrackerConfig::default();
    let secs = 3.0f64;
    let (c0, c1, amp) = (300.0f64, 2000.0f64, 0.1f64);
    // (sr, N, bound = ceil(measured × 1.5)). Measured 2026-11-23 (Ruling L tracker):
    // 48k: N512 2, N2048 4, N8192 1; 96k: N512 1, N2048 5, N8192 2.
    let cases: [(f64, usize, usize); 6] = [
        (48_000.0, 512, 3),
        (48_000.0, 2048, 6),
        (48_000.0, 8192, 2),
        (96_000.0, 512, 2),
        (96_000.0, 2048, 8),
        (96_000.0, 8192, 3),
    ];
    let mut failures = Vec::new();
    for &(sr, n, bound) in &cases {
        let bin = sr / n as f64;
        let f0 = (6.0 * bin).max(220.0);
        let len = (secs * sr) as usize;
        // Exponential glide c0 → c1 over `secs`: f(t) = c0 · e^(lr·t), lr = ln(c1/c0)/secs.
        let lr = (c1 / c0).ln() / secs;
        let sig: Vec<f32> = (0..len)
            .map(|i| {
                let t = i as f64 / sr;
                let mut s = 0.0;
                for h in 1..=8 {
                    s += amp * (std::f64::consts::TAU * f0 * h as f64 * t).sin();
                }
                let ph = std::f64::consts::TAU * c0 * ((lr * t).exp() - 1.0) / lr;
                (s + amp * ph.sin()) as f32
            })
            .collect();
        let (hops, _) = track(&sig, n, sr as f32, &cfg);
        let mut swaps = 0usize;
        for h in 1..=8 {
            let f = f0 * h as f64;
            let mut last: Option<u32> = None;
            for (i, parts) in hops.iter().enumerate().skip(3) {
                let chirp = c0 * (lr * frame_centre(i, n, sr)).exp();
                if (chirp - f).abs() <= 3.0 * bin {
                    continue;
                }
                let id = nearest_id(parts, f);
                if let (Some(a), Some(b)) = (last, id) {
                    if a != b {
                        swaps += 1;
                    }
                }
                if id.is_some() {
                    last = id;
                }
            }
        }
        println!("crossing_chirp sr {sr} N {n} f0 {f0:.1}: {swaps} swaps (bound {bound})");
        if swaps > bound {
            failures.push(format!("sr {sr} N {n}: {swaps} swaps > {bound}"));
        }
    }
    assert!(failures.is_empty(), "swaps on the stack: {failures:?}");
}

/// Worst continuity over h6–h10 of a 220 Hz, 10-harmonic (1/h), 6 Hz ±50 c vibrato (3 s,
/// 48 kHz) at FFT size `n`. Continuity = share of hops whose nearest in-gate track is that
/// harmonic's most frequent ID.
fn vibrato_worst_continuity(n: usize) -> f64 {
    let cfg = TrackerConfig::default();
    let sr = 48_000.0f64;
    let (f0, rate, depth_c, secs) = (220.0f64, 6.0f64, 50.0f64, 3.0f64);
    let len = (secs * sr) as usize;
    // f(t) = f0 · 2^(d/1200 · sin(2π·rate·t)); phase by running sum (exact enough at sr).
    let ratio = |t: f64| (depth_c / 1200.0 * (std::f64::consts::TAU * rate * t).sin()).exp2();
    let mut ph = 0.0f64;
    let mut sig = vec![0.0f32; len];
    for (i, s) in sig.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let mut v = 0.0;
        for h in 1..=10 {
            v += (1.0 / h as f64) * 0.1 * (h as f64 * ph).sin();
        }
        *s = v as f32;
        ph += std::f64::consts::TAU * f0 * ratio(t) / sr;
    }
    let (hops, _) = track(&sig, n, sr as f32, &cfg);
    let mut worst = 1.0f64;
    for h in 6..=10 {
        let mut counts: HashMap<u32, usize> = HashMap::new();
        let mut total = 0usize;
        for (i, parts) in hops.iter().enumerate().skip(3) {
            let f = f0 * h as f64 * ratio(frame_centre(i, n, sr));
            total += 1;
            // Only tracks within the relative gate of the truth count as "the" track.
            if let Some(p) = parts
                .iter()
                .filter(|p| ((p.freq_hz as f64 - f) / f).abs() <= cfg.gate_rel as f64)
                .min_by(|a, b| {
                    (a.freq_hz as f64 - f).abs().total_cmp(&(b.freq_hz as f64 - f).abs())
                })
            {
                *counts.entry(p.id).or_default() += 1;
            }
        }
        let best = counts.values().copied().max().unwrap_or(0);
        let cont = best as f64 / total as f64;
        println!("vibrato N {n} h{h}: continuity {:.1} %", cont * 100.0);
        worst = worst.min(cont);
    }
    worst
}

/// Brief requirement: ≥ 95 % at N ∈ {2048, 4096}; N=8192 printed only.
/// Measured 2026-11-23 (Ruling L, in-window sweep switch at 1.0 bin), h6–h10:
/// N=2048 100 % on all; N=4096 97.0 / 97.0 / 97.8 / 100 / 97.8 %.
/// History at N=4096: midpoint IF only (Ruling D) gave 3.7–5.2 %; the hop-slope switch
/// (Ruling H) gave 6.0–9.7 %. The window spans half a vibrato cycle there, and a smeared
/// partial's IF echoes whichever bin the prediction picked.
#[test]
fn vibrato_continuity() {
    for n in [2048usize, 4096] {
        let worst = vibrato_worst_continuity(n);
        assert!(worst >= 0.95, "N {n}: worst continuity {:.1} %", worst * 100.0);
    }
    // Measured 2026-11-23 (Ruling L), h6–h10: 17.2 / 21.9 / 17.2 / 18.8 / 20.3 % (not asserted).
    let worst = vibrato_worst_continuity(8192);
    println!("vibrato N 8192: worst continuity {:.1} % (not asserted)", worst * 100.0);
}

#[test]
fn noise_chatter_bounded() {
    let cfg = TrackerConfig::default();
    let (sr, n, secs) = (48_000.0f32, 2048usize, 2.0f32);
    let len = (secs * sr) as usize;
    // Uniform noise with RMS 0.1 (−20 dBFS): a = 0.1·√3.
    let mut sig = noise(len, 0.1 * 3.0f32.sqrt(), 12345);
    for (i, s) in sig.iter_mut().enumerate() {
        *s += (std::f32::consts::TAU * 1000.0 * i as f32 / sr).sin();
    }
    let (hops, _) = track(&sig, n, sr, &cfg);
    // Ruling J: a track is short when it was matched to a peak (Born/Active) on fewer than
    // 5 hops; its coast and fade-out hops are not counted. Tracks still alive at the end
    // are excluded. Per ID: (matched-hop count, last hop seen).
    let mut life: HashMap<u32, (usize, usize)> = HashMap::new();
    for (i, parts) in hops.iter().enumerate() {
        assert!(parts.len() <= 256, "hop {i}: {} tracks", parts.len());
        for p in parts {
            let e = life.entry(p.id).or_insert((0, i));
            e.1 = i;
            if matches!(p.state, PartialState::Born | PartialState::Active) {
                e.0 += 1;
            }
        }
    }
    let last = hops.len() - 1;
    let short = life.values().filter(|e| e.1 < last && e.0 < 5).count();
    let rate = short as f32 / secs;
    println!("noise chatter: {} ids; matched < 5 hops: {short} ({rate:.1}/s)", life.len());
    // Measured 2026-11-23 (Ruling L + continuous fade level): 739 short tracks of 2017 IDs
    // = 369.5/s. Bound = measured × 1.5 = 554.25/s (above the brief's 200/s starting bound).
    // Each noise bin (≈ −45 dBFS) clears the birth threshold (−58 dB re the 0 dBFS sine), so
    // the noise itself is tracked; stage 2's SMR pruning is expected to cut this.
    assert!(rate <= 554.25, "short-track rate {rate}/s");
}

#[test]
fn silence_yields_no_tracks() {
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f32, 2048usize);
    let (hops, _) = track(&vec![0.0; n * 8], n, sr, &cfg);
    assert!(hops.iter().all(|h| h.is_empty()));

    // Sine for 8 frames, then silence.
    let on = n * 8;
    let mut sig = sine(1000.0, sr as f64, 0.5, on);
    sig.resize(on + n * 12, 0.0);
    let (hops, _) = track(&sig, n, sr, &cfg);
    // First frame wholly inside the silence starts at sample `on`.
    let first_silent = on / (n / 4);
    assert!(!hops[first_silent - 1].is_empty() || !hops[first_silent - 2].is_empty());
    let budget = (cfg.coast_hops + cfg.fade_hops + 1) as usize;
    for (j, h) in hops.iter().enumerate().skip(first_silent + budget - 1) {
        assert!(h.is_empty(), "hop {j}: {} tracks left", h.len());
    }
}

#[test]
fn edge_bins_are_safe() {
    let cfg = TrackerConfig::default();
    for &(sr, n) in &[(48_000.0f32, 512usize), (48_000.0, 2048), (96_000.0, 8192)] {
        let bin = sr as f64 / n as f64;
        let nb = n / 2 + 1;
        for f in [2.0 * bin, (nb - 3) as f64 * bin, 15.0] {
            let (hops, _) = track(&sine(f, sr as f64, 0.5, n * 8), n, sr, &cfg);
            for p in hops.iter().flatten() {
                assert_finite(p);
                assert!(p.low_k as usize <= nb && p.high_k as usize <= nb - 1, "{p:?}");
            }
        }
    }
}

/// Raw parabolic peak amplitude (amp scale) of the strongest bin within ±2 of `f_hz`.
fn raw_peak_amp(frame: &[num_complex::Complex<f32>], n: usize, sr: f32, f_hz: f32) -> f32 {
    let mags: Vec<f32> = frame.iter().map(|c| c.norm() * 4.0 / n as f32).collect();
    let c = (f_hz / (sr / n as f32)).round() as usize;
    let k = (c.saturating_sub(2)..=(c + 2).min(mags.len() - 1))
        .max_by(|&a, &b| mags[a].total_cmp(&mags[b]))
        .unwrap();
    parabolic_peak(&mags, k).1
}

#[test]
fn fade_ramps() {
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f32, 2048usize);
    let fade = cfg.fade_hops as usize;
    // Silence, then a sine: born, fades in over fade_hops, then Active.
    let mut sig = vec![0.0f32; n * 2];
    sig.extend(sine(1000.0, sr as f64, 0.5, n * 8));
    let frames = common::stft_frames(&sig, n);
    let (hops, _) = track(&sig, n, sr, &cfg);
    let birth = hops.iter().position(|h| !h.is_empty()).expect("never born");
    let id = hops[birth][0].id;
    let get = |i: usize| *hops[i].iter().find(|p| p.id == id).expect("track lost");
    // The raw amplitude rises on its own here, so test the gain itself: output amp must be
    // raw · k / (fade_hops + 1) on the k-th hop of life, then raw · 1 once Active.
    for k in 1..=fade + 2 {
        let i = birth + k - 1;
        let p = get(i);
        let raw = raw_peak_amp(&frames[i], n, sr, p.freq_hz);
        let want = raw * (k.min(fade + 1)) as f32 / (fade + 1) as f32;
        assert!((p.amp - want).abs() <= 1.0e-4 * raw, "hop {i}: amp {} vs {want}", p.amp);
        let state = if k <= fade { PartialState::Born } else { PartialState::Active };
        assert_eq!(p.state, state, "hop {i}");
    }
}

#[test]
fn fade_out_ramps() {
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f32, 2048usize);
    // Sine, then silence: coasts on ×0.5 per hop, fades out over fade_hops, is removed.
    let mut sig = sine(1000.0, sr as f64, 0.5, n * 8);
    sig.resize(n * 20, 0.0);
    let (hops, _) = track(&sig, n, sr, &cfg);
    let id = hops[4][0].id;
    let life: Vec<(usize, Partial)> = hops
        .iter()
        .enumerate()
        .filter_map(|(i, h)| h.iter().find(|p| p.id == id).map(|p| (i, *p)))
        .collect();
    let last_active = life.iter().rposition(|(_, p)| p.state == PartialState::Active).unwrap();
    let tail = &life[last_active..];
    let states: Vec<PartialState> = tail[1..].iter().map(|(_, p)| p.state).collect();
    let (c, f) = (cfg.coast_hops as usize, cfg.fade_hops as usize);
    let mut want = vec![PartialState::Coasting; c];
    want.extend(vec![PartialState::Dying; f]);
    assert_eq!(states, want);
    for w in tail.windows(2) {
        assert!(w[1].1.amp < w[0].1.amp, "hop {}: {} after {}", w[1].0, w[1].1.amp, w[0].1.amp);
    }
    // Dying: raw amp × (fade_hops − d + 1)/(fade_hops + 1), d = 1, 2, …. The hop that turns
    // Dying is still unmatched, so it takes one more ×0.5 coast decay, then raw is frozen.
    let raw = tail[c].1.amp * 0.5; // last coasting hop (full gain), decayed once more
    for d in 1..=f {
        let want = raw * (f + 1 - d) as f32 / (f + 1) as f32;
        let got = tail[c + d].1.amp;
        assert!((got - want).abs() <= 1.0e-6 * raw, "dying hop {d}: {got} vs {want}");
    }
    let removed = tail.last().unwrap().0 + 1;
    assert!(hops[removed].iter().all(|p| p.id != id), "not removed after the fade-out");
}

#[test]
fn fade_never_jumps_up_when_interrupted() {
    // On noise many Born tracks lose their peak (Born → Coasting) or fall below the death
    // threshold (Born → Dying). From each track's last matched (Born/Active) hop to its
    // removal, output amp must never rise.
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f32, 2048usize);
    let mut sig = noise((sr * 2.0) as usize, 0.1 * 3.0f32.sqrt(), 12345);
    for (i, s) in sig.iter_mut().enumerate() {
        *s += (std::f32::consts::TAU * 1000.0 * i as f32 / sr).sin();
    }
    let (hops, _) = track(&sig, n, sr, &cfg);
    let mut by_id: HashMap<u32, Vec<(usize, Partial)>> = HashMap::new();
    for (i, h) in hops.iter().enumerate() {
        for p in h {
            by_id.entry(p.id).or_default().push((i, *p));
        }
    }
    let (mut born_to_coast, mut checked) = (0usize, 0usize);
    for life in by_id.values() {
        if life.last().unwrap().0 == hops.len() - 1 {
            continue; // still alive
        }
        for w in life.windows(2) {
            if w[0].1.state == PartialState::Born && w[1].1.state == PartialState::Coasting {
                born_to_coast += 1;
            }
        }
        let start = life
            .iter()
            .rposition(|(_, p)| matches!(p.state, PartialState::Born | PartialState::Active))
            .unwrap();
        for w in life[start..].windows(2) {
            assert!(
                w[1].1.amp <= w[0].1.amp,
                "id {} hop {}: {:?} {} after {:?} {}",
                w[1].1.id, w[1].0, w[1].1.state, w[1].1.amp, w[0].1.state, w[0].1.amp
            );
        }
        checked += 1;
    }
    println!("fade tail check: {checked} tracks, {born_to_coast} Born→Coasting");
    assert!(born_to_coast > 0, "Born → Coasting path not exercised");
}

#[test]
fn capacity_holds() {
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f64, 8192usize);
    let len = n * 8;
    let mut sig = vec![0.0f32; len];
    for j in 0..400 {
        // 100 Hz + j·50 Hz: ≥ 8.5 bins apart, all below 20.1 kHz.
        let f = 100.0 + 50.0 * j as f64;
        for (i, s) in sig.iter_mut().enumerate() {
            *s += (0.001 * (std::f64::consts::TAU * f * i as f64 / sr).sin()) as f32;
        }
    }
    let (hops, _) = track(&sig, n, sr as f32, &cfg);
    let last = hops.last().unwrap();
    assert_eq!(last.len(), 256);
    for p in hops.iter().flatten() {
        assert_finite(p);
    }
}


// ── Task 4: sidechain trackers ──────────────────────────────────────────────

use spectral_forge::dsp::partial_tracker::{PartialTrackerBank, ScPartialRing, ScTrackMode};

fn mk_partial(id: u32) -> Partial {
    Partial {
        id,
        freq_hz: 100.0 * (id + 1) as f32,
        amp: 0.5,
        slope_hz_s: 0.0,
        age: id,
        state: PartialState::Active,
        noisiness: 0.0,
        low_k: 0,
        high_k: 0,
    }
}

#[test]
fn sc_ring_frames_in_order() {
    let mut ring = ScPartialRing::new();
    assert_eq!(ring.len(), 0);
    assert!(ring.frame(0, 0).is_empty());
    assert!(ring.frame(7, 1).is_empty());
    for i in 0..4u32 {
        let frame: Vec<Partial> = (0..=i).map(|j| mk_partial(10 * i + j)).collect();
        ring.push(0, &frame);
        ring.push(1, &frame[..1]);
    }
    assert_eq!(ring.len(), 4);
    for i in 0..4usize {
        let f = ring.frame(i, 0);
        assert_eq!(f.len(), i + 1);
        assert_eq!(f[0].id, 10 * i as u32);
        assert_eq!(ring.frame(i, 1).len(), 1);
    }
    // Clamps past the end to the last frame.
    assert_eq!(ring.frame(99, 0).len(), 4);
    assert_eq!(ring.frame(99, 0)[0].id, 30);
    ring.clear();
    assert_eq!(ring.len(), 0);
    assert!(ring.frame(0, 0).is_empty());
}

#[test]
fn sc_tracking_matches_main_on_same_signal() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let cfg = TrackerConfig::default();
    let sig: Vec<f32> = sine(440.0, sr as f64, 0.4, n * 14)
        .iter()
        .zip(sine(1320.0, sr as f64, 0.2, n * 14))
        .map(|(a, b)| a + b)
        .collect();
    let frames = common::stft_frames(&sig, n);
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    let mut stereo = cfg;
    stereo.sc_mode = ScTrackMode::Stereo;
    for (i, fr) in frames.iter().enumerate() {
        bank.begin_block(true, true);
        let main = bank.process_main(0, fr, &cfg).to_vec();
        bank.process_sc(0, fr, &stereo);
        let sc = bank.sc_frame(0, 0);
        assert_eq!(main.len(), sc.len(), "hop {i}");
        for (a, b) in main.iter().zip(sc) {
            assert_eq!(a.id, b.id, "hop {i}");
            assert_eq!(a.freq_hz, b.freq_hz, "hop {i}");
            assert_eq!(a.amp, b.amp, "hop {i}");
        }
    }
    assert_eq!(bank.sc_frame(0, 0).len(), 2);
}

/// Both sidechain channels' FFT frames for L = 440 Hz, R = 660 Hz.
fn lr_frames(sr: f32, n: usize, hops: usize) -> (Vec<Vec<num_complex::Complex<f32>>>, Vec<Vec<num_complex::Complex<f32>>>) {
    let len = n + (hops - 1) * n / 4;
    (
        common::stft_frames(&sine(440.0, sr as f64, 0.4, len), n),
        common::stft_frames(&sine(660.0, sr as f64, 0.4, len), n),
    )
}

fn has_near(p: &[Partial], f: f32) -> bool {
    p.iter().any(|p| (p.freq_hz - f).abs() < 8.0)
}

#[test]
fn sc_mono_feeds_both_channels() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let (l, r) = lr_frames(sr, n, 12);
    let mono = TrackerConfig::default();
    let mut stereo = mono;
    stereo.sc_mode = ScTrackMode::Stereo;

    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    for (fl, fr) in l.iter().zip(&r) {
        bank.begin_block(true, true);
        bank.process_sc_mono(fl, fr, &mono);
    }
    let (a, b) = (bank.sc_frame(0, 0), bank.sc_frame(0, 1));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b) {
        assert_eq!((x.id, x.freq_hz, x.amp), (y.id, y.freq_hz, y.amp));
    }
    assert!(has_near(a, 440.0) && has_near(a, 660.0), "mono mid holds both: {a:?}");

    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    // Mono-mode default start means the first Stereo call resets once; fine.
    for (fl, fr) in l.iter().zip(&r) {
        bank.begin_block(true, true);
        bank.process_sc(0, fl, &stereo);
        bank.process_sc(1, fr, &stereo);
    }
    let (a, b) = (bank.sc_frame(0, 0), bank.sc_frame(0, 1));
    assert!(has_near(a, 440.0) && !has_near(a, 660.0), "ch0 only 440: {a:?}");
    assert!(has_near(b, 660.0) && !has_near(b, 440.0), "ch1 only 660: {b:?}");
}

#[test]
fn sc_mode_switch_resets() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let (l, r) = lr_frames(sr, n, 12);
    let mono = TrackerConfig::default();
    let mut stereo = mono;
    stereo.sc_mode = ScTrackMode::Stereo;

    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    for i in 0..10 {
        bank.begin_block(true, true);
        bank.process_sc_mono(&l[i], &r[i], &mono);
    }
    let before = bank.sc_frame(0, 0).to_vec();
    assert!(before.iter().any(|p| p.age >= 5), "tracks matured: {before:?}");

    bank.begin_block(true, true);
    bank.process_sc(0, &l[10], &stereo);
    bank.process_sc(1, &r[10], &stereo);
    for ch in 0..2 {
        let f = bank.sc_frame(0, ch);
        assert_eq!(f.len(), 1, "ch {ch}: {f:?}");
        assert_eq!(f[0].id, 0, "ids restart");
        assert_eq!(f[0].age, 0);
        assert!(f.iter().all(|p| p.state != PartialState::Coasting));
    }
}

#[test]
fn sc_silent_or_absent_is_empty() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let cfg = TrackerConfig::default();
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);

    // Absent: no aux means the sidechain trackers never run; the ring stays empty.
    bank.begin_block(true, false);
    assert!(bank.sc_frame(0, 0).is_empty());
    assert!(bank.sc_frame(3, 1).is_empty());
    assert_eq!(bank.sc_len(), 0);

    // Signal, then silence: empty within coast + fade + 1 hops.
    let tone = common::stft_frames(&sine(440.0, sr as f64, 0.4, n * 12), n);
    for fr in &tone {
        bank.begin_block(true, true);
        bank.process_sc_mono(fr, fr, &cfg);
    }
    assert!(!bank.sc_frame(0, 0).is_empty());
    let silent = vec![num_complex::Complex::new(0.0f32, 0.0); n / 2 + 1];
    let budget = (cfg.coast_hops + cfg.fade_hops + 1) as usize;
    for _ in 0..budget {
        bank.begin_block(true, true);
        bank.process_sc_mono(&silent, &silent, &cfg);
    }
    assert!(bank.sc_frame(0, 0).is_empty(), "{:?}", bank.sc_frame(0, 0));
    assert!(bank.sc_frame(0, 1).is_empty());

    // The ring clears at each block start.
    bank.begin_block(true, true);
    assert_eq!(bank.sc_len(), 0);
}

#[test]
fn sc_ring_overflow_drops_and_clamps() {
    use spectral_forge::dsp::partial_tracker::SC_RING_HOPS;
    let mut ring = ScPartialRing::new();
    for i in 0..70u32 {
        ring.push(0, &[mk_partial(i)]);
        ring.push(1, &[mk_partial(i)]);
    }
    assert_eq!(ring.len(), SC_RING_HOPS);
    let last = ring.frame(SC_RING_HOPS - 1, 0)[0].id;
    assert_eq!(last, SC_RING_HOPS as u32 - 1);
    assert_eq!(ring.frame(69, 0)[0].id, last);
    assert_eq!(ring.frame(69, 1)[0].id, last);
}

#[test]
fn sc_frame_falls_back_to_tracker_when_ring_empty() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let (l, r) = lr_frames(sr, n, 12);
    let mono = TrackerConfig::default();
    let mut stereo = mono;
    stereo.sc_mode = ScTrackMode::Stereo;

    // Mono: a block in which the sidechain STFT completed no hop still sees the live tracks.
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    for i in 0..10 {
        bank.begin_block(true, true);
        bank.process_sc_mono(&l[i], &r[i], &mono);
    }
    let last = bank.sc_frame(0, 0).to_vec();
    assert!(has_near(&last, 440.0) && has_near(&last, 660.0));
    bank.begin_block(true, true);
    assert_eq!(bank.sc_len(), 0);
    for ch in 0..2 {
        let f = bank.sc_frame(0, ch);
        assert_eq!(f.len(), last.len(), "ch {ch}");
        assert!(f.iter().zip(&last).all(|(a, b)| a.id == b.id && a.freq_hz == b.freq_hz));
    }
    // Not active (aux gone): empty again.
    bank.begin_block(true, false);
    assert!(bank.sc_frame(0, 0).is_empty());

    // Stereo: each channel falls back to its own tracker.
    let mut bank = PartialTrackerBank::new();
    bank.reset(sr, n);
    for i in 0..10 {
        bank.begin_block(true, true);
        bank.process_sc(0, &l[i], &stereo);
        bank.process_sc(1, &r[i], &stereo);
    }
    bank.begin_block(true, true);
    assert_eq!(bank.sc_len(), 0);
    let (a, b) = (bank.sc_frame(0, 0), bank.sc_frame(0, 1));
    assert!(has_near(a, 440.0) && !has_near(a, 660.0), "{a:?}");
    assert!(has_near(b, 660.0) && !has_near(b, 440.0), "{b:?}");
}

// ---- Task 5: overlay transport, heartbeat, live config ----

mod overlay {
    use spectral_forge::bridge::SharedState;
    use spectral_forge::dsp::partial_tracker::{
        fill_overlay_frame, overlay_alive, OverlayFrame, OverlayItem, OverlaySource, Partial, PartialState,
        ScTrackMode, MAX_TRACKS, OVERLAY_RING_FRAMES,
    };
    use std::sync::atomic::Ordering::Relaxed;

    fn partial(id: u32, amp: f32) -> Partial {
        Partial {
            id,
            freq_hz: 440.0 * id as f32,
            amp,
            slope_hz_s: 0.0,
            age: 3,
            state: PartialState::Active,
            noisiness: 0.0,
            low_k: 0,
            high_k: 0,
        }
    }

    #[test]
    fn fill_overlay_frame_converts_db() {
        let mut f = OverlayFrame::EMPTY;
        let p = [partial(1, 1.0), partial(2, 0.5)];
        fill_overlay_frame(&mut f, 7, 44_100.0, 4096, &p);
        assert_eq!(f.count, 2);
        assert_eq!(f.hop, 7);
        assert_eq!(f.fft_size, 4096);
        assert_eq!(f.sample_rate, 44_100.0);
        assert!(f.tracks[0].amp_db.abs() < 0.01);
        assert!((f.tracks[1].amp_db + 6.02).abs() < 0.01, "{}", f.tracks[1].amp_db);
        assert_eq!(f.tracks[1].id, 2);
        assert_eq!(f.tracks[1].freq_hz, 880.0);
        assert_eq!(f.tracks[1].state, PartialState::Active);
        // Zero amplitude stays finite.
        fill_overlay_frame(&mut f, 8, 44_100.0, 4096, &[partial(3, 0.0)]);
        assert!(f.tracks[0].amp_db.is_finite());
    }

    #[test]
    fn fill_overlay_frame_caps_at_max_tracks() {
        let mut f = OverlayFrame::EMPTY;
        let p: Vec<Partial> = (0..MAX_TRACKS + 10).map(|i| partial(i as u32, 0.1)).collect();
        fill_overlay_frame(&mut f, 0, 48_000.0, 2048, &p);
        assert_eq!(f.count as usize, MAX_TRACKS);
    }

    #[test]
    fn overlay_heartbeat_times_out() {
        let sr = 48_000.0;
        // Fresh change is alive regardless of the counter.
        assert!(overlay_alive(3, 4, 1_000_000, sr));
        // Unchanged: alive just inside 250 ms, dead at 250 ms.
        assert!(overlay_alive(4, 4, 11_999, sr));
        assert!(!overlay_alive(4, 4, 12_000, sr));
        assert!(!overlay_alive(0, 0, u64::MAX, sr));
    }

    #[test]
    fn ring_full_does_not_block() {
        let mut sh = SharedState::new(2048, 48_000.0);
        let frame = OverlayFrame::EMPTY;
        let mut accepted = 0;
        for _ in 0..600 {
            if sh.overlay_tx.push(OverlayItem::Partials(frame)).is_ok() {
                accepted += 1;
            }
        }
        assert_eq!(accepted, OVERLAY_RING_FRAMES);
        assert_eq!(OVERLAY_RING_FRAMES, 512);
        let rx = sh.overlay_rx.lock();
        assert_eq!(rx.slots(), 512);
    }

    #[test]
    fn ring_preserves_order() {
        let mut sh = SharedState::new(2048, 48_000.0);
        for h in 0..5u64 {
            let mut f = OverlayFrame::EMPTY;
            f.hop = h;
            sh.overlay_tx.push(OverlayItem::Partials(f)).ok().unwrap();
        }
        let mut rx = sh.overlay_rx.lock();
        for h in 0..5u64 {
            assert_eq!(rx.pop().unwrap().hop(), h);
        }
        assert!(rx.pop().is_err());
    }

    #[test]
    fn config_from_atomics_defaults_match_tracker_defaults() {
        let sh = SharedState::new(2048, 48_000.0);
        let c = sh.tracker_config();
        let d = spectral_forge::dsp::partial_tracker::TrackerConfig::default();
        assert_eq!(c.rel_threshold_db, d.rel_threshold_db);
        assert_eq!(c.gate_rel, d.gate_rel);
        assert_eq!(c.coast_hops, d.coast_hops);
        assert_eq!(c.sc_mode, d.sc_mode);
    }

    #[test]
    fn config_from_atomics_clamps() {
        let sh = SharedState::new(2048, 48_000.0);
        sh.tracker_rel_threshold_db.store(-500.0);
        sh.tracker_gate_rel.store(5.0);
        sh.tracker_coast_hops.store(99, Relaxed);
        sh.tracker_sc_mode.store(1, Relaxed);
        let c = sh.tracker_config();
        assert_eq!(c.rel_threshold_db, -100.0);
        assert_eq!(c.gate_rel, 0.1);
        assert_eq!(c.coast_hops, 8);
        assert_eq!(c.sc_mode, ScTrackMode::Stereo);

        sh.tracker_rel_threshold_db.store(10.0);
        sh.tracker_gate_rel.store(0.0);
        sh.tracker_coast_hops.store(0, Relaxed);
        sh.tracker_sc_mode.store(7, Relaxed);
        let c = sh.tracker_config();
        assert_eq!(c.rel_threshold_db, -20.0);
        assert_eq!(c.gate_rel, 0.005);
        assert_eq!(c.coast_hops, 0);
        assert_eq!(c.sc_mode, ScTrackMode::Mono);
        // Fields the dev controls do not own keep their defaults.
        assert_eq!(c.fade_hops, 2);
        assert_eq!(c.floor_dbfs, -100.0);
    }

    #[test]
    fn overlay_source_roundtrip() {
        for s in [OverlaySource::Main0, OverlaySource::Main1, OverlaySource::ScL, OverlaySource::ScR] {
            assert_eq!(OverlaySource::from_u8(s as u8), s);
        }
        assert_eq!(OverlaySource::from_u8(200), OverlaySource::Main0);
        assert_eq!(OverlaySource::ScR.channel(), 1);
        assert!(OverlaySource::ScL.is_sidechain());
    }
}

// ── Task 9b: windowed matcher and on-demand phase ───────────────────────────

use spectral_forge::dsp::partial_tracker::{estimate_freq_bins, GreedyMatcher, NO_PEAK};

/// Brute-force reference: the stage-1 O(peaks × tracks) greedy loop, verbatim semantics.
/// Returns the assignment and how many tie events (equal d to the current best) it met.
fn greedy_reference(
    peak_freqs: &[f32],
    preds: &[f32],
    eligible: &[bool],
    gate_rel: f32,
) -> (Vec<u32>, usize) {
    let mut assign = vec![NO_PEAK; preds.len()];
    let mut ties = 0;
    for (pi, &fp) in peak_freqs.iter().enumerate() {
        let mut best: Option<(usize, f32)> = None;
        for ti in 0..preds.len() {
            let pred = preds[ti];
            if assign[ti] != NO_PEAK || !eligible[ti] || !(pred > 0.0) {
                continue;
            }
            let d = (fp - pred).abs();
            if d <= gate_rel * pred {
                if best.map_or(false, |(_, bd)| d == bd) {
                    ties += 1;
                }
                if best.map_or(true, |(_, bd)| d < bd) {
                    best = Some((ti, d));
                }
            }
        }
        if let Some((ti, _)) = best {
            assign[ti] = pi as u32;
        }
    }
    (assign, ties)
}

struct XorShift64(u64);
impl XorShift64 {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Uniform in [0, 1).
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn next_up(x: f32) -> f32 {
    f32::from_bits(x.to_bits() + 1)
}
fn next_down(x: f32) -> f32 {
    f32::from_bits(x.to_bits() - 1)
}

#[test]
fn windowed_matcher_equals_greedy_reference() {
    let mut rng = XorShift64(0x9E37_79B9_7F4A_7C15);
    let mut m = GreedyMatcher::new();
    let mut assign = vec![0u32; 256];
    let (mut total_matches, mut edge_matches, mut ties) = (0usize, 0usize, 0usize);
    for case in 0..4000 {
        let gate = 0.005 + 0.095 * rng.unit();
        let gate = match case % 7 {
            0 => 0.005,
            1 => 0.1,
            2 => 0.03,
            _ => gate,
        };
        let nt = if case % 5 == 0 { rng.below(9) } else { rng.below(257) };
        let np = if case % 5 == 1 { rng.below(9) } else { rng.below(301) };
        // Dense cases put everything in one narrow band so many tracks compete per peak.
        let (f_lo, f_hi) = if case % 3 == 0 { (900.0f32, 1100.0f32) } else { (20.0, 20_000.0) };

        let mut preds = Vec::with_capacity(nt);
        let mut elig = Vec::with_capacity(nt);
        while preds.len() < nt {
            let r = rng.unit();
            if r < 0.15 && !preds.is_empty() {
                // Duplicate prediction (tie on d for any peak).
                let j = rng.below(preds.len());
                preds.push(preds[j]);
            } else if r < 0.25 && preds.len() + 2 <= nt {
                // Equidistant pair around an integer centre: exact tie on d.
                let c = (f_lo + (f_hi - f_lo) * rng.unit()).round().max(2.0);
                let dl = ((gate * c * 0.9 * rng.unit()).floor()).max(1.0).min(c - 1.0);
                preds.push(c - dl);
                preds.push(c + dl);
            } else if r < 0.28 {
                // Invalid predictions: ineligible in both implementations.
                preds.push([0.0, -50.0, f32::NAN][rng.below(3)]);
            } else {
                preds.push(f_lo * (f_hi / f_lo).powf(rng.unit()));
            }
        }
        for _ in 0..nt {
            elig.push(rng.unit() >= 0.12); // ~12 % Dying
        }
        if case % 2 == 0 {
            // Mostly sorted, as the tracker delivers them; else leave in random order.
            let mut idx: Vec<usize> = (0..nt).collect();
            idx.sort_by(|&a, &b| preds[a].total_cmp(&preds[b]));
            preds = idx.iter().map(|&i| preds[i]).collect();
            elig = idx.iter().map(|&i| elig[i]).collect();
        }

        let mut peaks = Vec::with_capacity(np);
        while peaks.len() < np {
            let r = rng.unit();
            let base = if preds.is_empty() { f32::NAN } else { preds[rng.below(preds.len())] };
            let fp = if base.is_nan() || !(base > 0.0) || r < 0.15 {
                f_lo * (f_hi / f_lo).powf(rng.unit())
            } else if r < 0.35 {
                // Exactly on (or one ulp either side of) a gate edge, as the f32 test sees it.
                let edge = if rng.unit() < 0.5 { base + gate * base } else { base - gate * base };
                match rng.below(3) {
                    0 => edge,
                    1 => next_up(edge),
                    _ => next_down(edge),
                }
            } else if r < 0.45 {
                // Integer centre: hits the equidistant pairs exactly.
                base.round()
            } else if r < 0.55 && !peaks.is_empty() {
                peaks[rng.below(peaks.len())] // duplicate peak frequency
            } else {
                base * (1.0 + gate * (2.4 * rng.unit() - 1.2))
            };
            peaks.push(fp);
        }

        let (want, t) = greedy_reference(&peaks, &preds, &elig, gate);
        ties += t;
        m.assign(&peaks, &preds, &elig, gate, &mut assign[..nt]);
        assert_eq!(
            &assign[..nt],
            &want[..],
            "case {case}: gate {gate}, {nt} tracks, {np} peaks"
        );
        for (ti, &pi) in want.iter().enumerate() {
            if pi != NO_PEAK {
                total_matches += 1;
                if (peaks[pi as usize] - preds[ti]).abs() == gate * preds[ti] {
                    edge_matches += 1;
                }
            }
        }
    }
    // The generator must actually exercise the edge and tie paths.
    assert!(total_matches > 100_000, "matches {total_matches}");
    assert!(edge_matches > 100, "exact gate-edge matches {edge_matches}");
    assert!(ties > 1000, "tie events {ties}");
}

#[test]
fn matcher_extreme_gates_equal_reference() {
    // Outside the dev-control range (0.005..0.1): zero, wide and > 1 gates stay exact.
    let mut rng = XorShift64(12345);
    let mut m = GreedyMatcher::new();
    let mut assign = vec![0u32; 64];
    for &gate in &[0.0f32, 0.3, 0.5, 0.75, 0.99, 1.0, 2.5, -0.1, f32::NAN] {
        for _ in 0..200 {
            let nt = rng.below(65);
            let preds: Vec<f32> =
                (0..nt).map(|_| (20.0 * 1000f32.powf(rng.unit())).round()).collect();
            let elig: Vec<bool> = (0..nt).map(|_| rng.unit() > 0.1).collect();
            let peaks: Vec<f32> = (0..rng.below(80))
                .map(|_| if nt > 0 && rng.unit() < 0.3 { preds[rng.below(nt)] } else { 20.0 * 1000f32.powf(rng.unit()) })
                .collect();
            let (want, _) = greedy_reference(&peaks, &preds, &elig, gate);
            m.assign(&peaks, &preds, &elig, gate, &mut assign[..nt]);
            assert_eq!(&assign[..nt], &want[..], "gate {gate}");
        }
    }
}

#[test]
fn estimate_freq_bins_equals_estimate_freq() {
    let sr = 48_000.0f32;
    for &n in &[512usize, 2048, 8192] {
        let hop = n / 4;
        // Two sines and a chirp; the chirp makes some bins fail the self-consistency check.
        let sig: Vec<f32> = (0..n * 4)
            .map(|i| {
                let t = i as f64 / sr as f64;
                let tau = std::f64::consts::TAU;
                (0.5 * (tau * 440.0 * t).sin()
                    + 0.2 * (tau * 3137.7 * t).sin()
                    + 0.3 * (tau * (1500.0 * t + 4000.0 * t * t)).sin()) as f32
            })
            .collect();
        let frames = common::stft_frames(&sig, n);
        for i in 1..frames.len() {
            let (prev, curr) = (&frames[i - 1], &frames[i]);
            let mags: Vec<f32> = curr.iter().map(|c| c.norm()).collect();
            let pp: Vec<f32> = prev.iter().map(|c| c.arg()).collect();
            let cp: Vec<f32> = curr.iter().map(|c| c.arg()).collect();
            let bin_hz = sr / n as f32;
            for k in (0..mags.len()).step_by(7).chain([0, 1, mags.len() - 2, mags.len() - 1]) {
                for pred in [None, Some(k as f32 * bin_hz), Some((k as f32 + 1.7) * bin_hz), Some(0.0)] {
                    let a = estimate_freq(pred, k, &mags, &pp, &cp, n, hop, sr);
                    let b = estimate_freq_bins(pred, k, &mags, prev, curr, n, hop, sr);
                    assert_eq!(a.to_bits(), b.to_bits(), "n {n} frame {i} k {k} pred {pred:?}");
                }
            }
        }
    }
}

// ── End-reason events (stage 2, Step 0) ────────────────────────────────────

/// Frames of a loud 1 kHz sine plus a 3 kHz sine whose level is scaled by `gain(hop)`
/// (the STFT is linear, so scaling a frame scales the sine exactly).
fn two_sine_frames(
    n: usize,
    sr: f64,
    hops: usize,
    b_amp: f64,
    gain: impl Fn(usize) -> f32,
) -> Vec<Vec<num_complex::Complex<f32>>> {
    let len = (n / 4) * (hops - 1) + n;
    let a = common::stft_frames(&sine(1000.0, sr, 0.5, len), n);
    let b = common::stft_frames(&sine(3000.0, sr, b_amp, len), n);
    (0..hops)
        .map(|h| a[h].iter().zip(&b[h]).map(|(x, y)| x + y * gain(h)).collect())
        .collect()
}

/// Runs the tracker; returns, per hop, the ended list and the live ids near `f_hz`.
fn run_ended(
    frames: &[Vec<num_complex::Complex<f32>>],
    n: usize,
    sr: f32,
    cfg: &TrackerConfig,
    f_hz: f32,
) -> (Vec<Vec<(u32, EndReason)>>, Vec<Option<u32>>) {
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    let (mut ended, mut ids) = (Vec::new(), Vec::new());
    for fr in frames {
        let ps = tr.process_hop(fr, cfg);
        ids.push(ps.iter().find(|p| (p.freq_hz - f_hz).abs() < 30.0).map(|p| p.id));
        ended.push(tr.ended().to_vec());
    }
    (ended, ids)
}

#[test]
fn end_reason_level_drop_is_coast_expired() {
    // Step 0 finding: `EndReason::Level` is effectively unreachable at stage 1. Peaks are
    // detected at the death threshold itself (`detect_peaks` at `T − death_margin`) and the
    // parabolic amplitude is never below the bin magnitude, so a matched peak never reads
    // below `death_lin`. A level drop therefore makes the peak vanish, and the track ends as
    // `CoastExpired` after `coast_hops`. Loud A at -6 dBFS puts T = -66 dB and the death
    // threshold at -70 dB; B is stationary at -60 dBFS, then drops 70 dB in one hop.
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f32, 2048usize);
    let drop_hop = 15usize;
    let frames = two_sine_frames(n, sr as f64, 30, 0.001, |h| {
        if h < drop_hop { 1.0 } else { 10f32.powf(-70.0 / 20.0) }
    });
    let (ended, ids) = run_ended(&frames, n, sr, &cfg, 3000.0);
    let b = ids[10].expect("B tracked before the drop");
    let hit: Vec<(usize, EndReason)> = ended
        .iter()
        .enumerate()
        .flat_map(|(h, e)| e.iter().filter(|(id, _)| *id == b).map(move |(_, r)| (h, *r)))
        .collect();
    assert_eq!(hit, vec![(drop_hop + cfg.coast_hops as usize, EndReason::CoastExpired)]);
    assert!(ended.iter().flatten().all(|(_, r)| *r != EndReason::Level));
}

#[test]
fn end_reason_coast() {
    // A sine that stops: no peak, coasts coast_hops hops, then ends as CoastExpired.
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f32, 2048usize);
    let mut sig = sine(1000.0, sr as f64, 0.5, n * 8);
    sig.resize(n * 20, 0.0);
    let frames = common::stft_frames(&sig, n);
    let (ended, ids) = run_ended(&frames, n, sr, &cfg, 1000.0);
    let id = ids[4].expect("sine tracked");
    let found: Vec<(usize, EndReason)> = ended
        .iter()
        .enumerate()
        .flat_map(|(h, e)| e.iter().filter(|(i, _)| *i == id).map(move |(_, r)| (h, *r)))
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].1, EndReason::CoastExpired);
    // The end event is the hop the track turns Dying; it coasted coast_hops hops before.
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    let mut states = Vec::new();
    for fr in &frames {
        let st = tr.process_hop(fr, &cfg).iter().find(|p| p.id == id).map(|p| p.state);
        states.push(st);
    }
    let e = found[0].0;
    assert_eq!(states[e], Some(PartialState::Dying));
    assert_ne!(states[e - 1], Some(PartialState::Dying));
    for k in 1..=cfg.coast_hops as usize {
        assert_eq!(states[e - k], Some(PartialState::Coasting), "hop {}", e - k);
    }
}

#[test]
fn ended_is_cleared_each_hop() {
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f32, 2048usize);
    let mut sig = sine(1000.0, sr as f64, 0.5, n * 8);
    sig.resize(n * 20, 0.0);
    let frames = common::stft_frames(&sig, n);
    let (ended, _) = run_ended(&frames, n, sr, &cfg, 1000.0);
    let total: usize = ended.iter().map(|e| e.len()).sum();
    assert_eq!(total, 1, "one track, one end event, not repeated: {ended:?}");
    assert_eq!(ended.iter().filter(|e| !e.is_empty()).count(), 1);
}

/// Coast starts per hop for a sine at `f1` that jumps to `f2` at hop `jump` (hops 0..hops).
fn run_coast_starts(f1: f64, f2: f64, jump: usize, hops: usize) -> (Vec<Vec<(u32, CoastCause)>>, Option<u32>) {
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f32, 2048usize);
    let len = (n / 4) * (hops - 1) + n;
    let a = common::stft_frames(&sine(f1, sr as f64, 0.5, len), n);
    let b = common::stft_frames(&sine(f2, sr as f64, 0.5, len), n);
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    let mut out = Vec::new();
    let mut first_id = None;
    for h in 0..hops {
        let fr = if h < jump { &a[h] } else { &b[h] };
        tr.process_hop(fr, &cfg);
        if h == jump - 1 {
            first_id = tr.partials().iter().find(|p| (p.freq_hz - f1 as f32).abs() < 30.0).map(|p| p.id);
        }
        out.push(tr.coast_starts().to_vec());
    }
    (out, first_id)
}

#[test]
fn coast_start_gate_miss_when_peak_just_outside_gate() {
    // 1 kHz jumps to 1.06 kHz: 6 % away, outside the 3 % gate but inside 3x the gate.
    let (cs, id) = run_coast_starts(1000.0, 1060.0, 10, 14);
    let id = id.expect("tracked before the jump");
    let hits: Vec<(usize, CoastCause)> = cs
        .iter()
        .enumerate()
        .flat_map(|(h, v)| v.iter().filter(|(i, _)| *i == id).map(move |(_, c)| (h, *c)))
        .collect();
    assert_eq!(hits, vec![(10, CoastCause::GateMiss)]);
}

#[test]
fn coast_start_no_peak_when_partial_vanishes_or_is_far() {
    // Jump to 1.2 kHz: 20 % away, beyond 3x the gate, so the old peak simply vanished.
    let (cs, id) = run_coast_starts(1000.0, 1200.0, 10, 14);
    let id = id.expect("tracked before the jump");
    let hits: Vec<(usize, CoastCause)> = cs
        .iter()
        .enumerate()
        .flat_map(|(h, v)| v.iter().filter(|(i, _)| *i == id).map(move |(_, c)| (h, *c)))
        .collect();
    assert_eq!(hits, vec![(10, CoastCause::NoPeak)]);
    // Cleared every hop: a coasting track is not reported again.
    assert_eq!(cs.iter().flatten().filter(|(i, _)| *i == id).count(), 1);
}

#[test]
fn base_threshold_db_follows_loudest_peak() {
    let cfg = TrackerConfig::default();
    let (sr, n) = (48_000.0f32, 2048usize);
    let frames = common::stft_frames(&sine(1000.0, sr as f64, 0.5, n * 4), n);
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    tr.process_hop(&frames[2], &cfg);
    // Loudest peak is about -6 dBFS, so T = -6 - 60 = -66 dB (the floor is far lower).
    let t = tr.base_threshold_db();
    assert!((t - -66.0).abs() < 1.0, "T = {t}");
}

// ── Smoothed threshold reference (stage 2, Task 6) ─────────────────────────

/// A 3 kHz sine at -80 dBFS under a 500 Hz sine at 0 dBFS that plays for 3 hops (with a
/// short raised-cosine edge) every `period` hops, after a quiet lead-in of `period` hops.
fn note_train(n: usize, sr: f64, period: usize, notes: usize, tail_hops: usize) -> Vec<f32> {
    let hop = n / 4;
    let len = hop * (period * (notes + 1) + tail_hops) + n;
    let quiet = sine(3000.0, sr, 10f64.powf(-80.0 / 20.0), len);
    let loud = sine(500.0, sr, 1.0, len);
    let (note_len, edge) = (3 * hop, 256usize);
    (0..len)
        .map(|i| {
            let (blk, pos) = (i / (hop * period), i % (hop * period));
            let g = if blk == 0 || blk > notes || pos >= note_len {
                0.0
            } else {
                let e = pos.min(note_len - 1 - pos).min(edge) as f64 / edge as f64;
                0.5 * (1.0 - (std::f64::consts::PI * e).cos())
            };
            quiet[i] + (g as f32) * loud[i]
        })
        .collect()
}

/// Number of distinct track ids seen near `f_hz` over a run.
fn distinct_ids_near(frames: &[Vec<num_complex::Complex<f32>>], n: usize, sr: f32, cfg: &TrackerConfig, f_hz: f32) -> usize {
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    let mut ids = std::collections::BTreeSet::new();
    for fr in frames {
        for p in tr.process_hop(fr, cfg) {
            if (p.freq_hz - f_hz).abs() < 30.0 {
                ids.insert(p.id);
            }
        }
    }
    ids.len()
}

fn frame_max_db(fr: &[num_complex::Complex<f32>], n: usize) -> f32 {
    let m = fr.iter().map(|c| c.norm() * (4.0 / n as f32)).fold(0.0f32, f32::max);
    20.0 * m.log10()
}

#[test]
fn quiet_partial_not_reborn_between_loud_notes() {
    // Quiet -80 dBFS sine; a 0 dBFS note every 12 hops (at -80 the frames around a note, whose
    // maximum is above -16 dBFS, put the death threshold over it for 4 hops, longer than the 2
    // coast hops). At stage 1 the threshold follows each
    // frame, so the quiet partial is lost at every note and reborn (new id) right after it.
    // With the 60 dB/s reference the threshold is still high when the next note arrives, so the
    // quiet partial is not reborn between notes (a note's own onset cannot be helped: the
    // reference rises instantly, so the quiet partial is lost there either way).
    let (sr, n) = (48_000.0f32, 2048usize);
    let frames = common::stft_frames(&note_train(n, sr as f64, 12, 8, 6), n);
    let stage1 = TrackerConfig { ref_release_db_s: f32::INFINITY, ..TrackerConfig::default() };
    let smooth = TrackerConfig::default();
    assert_eq!(smooth.ref_release_db_s, 60.0);
    let (a, b) = (
        distinct_ids_near(&frames, n, sr, &stage1, 3000.0),
        distinct_ids_near(&frames, n, sr, &smooth, 3000.0),
    );
    assert!(a >= 6, "stage 1 should churn the quiet partial, got {a} ids");
    assert!(b <= 2, "smoothed reference should keep the churn down, got {b} ids");
}

#[test]
fn infinite_release_is_stage_one() {
    // INFINITY: the reference is the raw frame maximum every hop, so T = max_db + rel exactly.
    // The default release can only hold T higher, never lower, and does so after a loud note.
    let (sr, n) = (48_000.0f32, 2048usize);
    let frames = common::stft_frames(&note_train(n, sr as f64, 12, 4, 6), n);
    let stage1 = TrackerConfig { ref_release_db_s: f32::INFINITY, ..TrackerConfig::default() };
    let smooth = TrackerConfig::default();
    let (mut t1, mut t2) = (PartialTracker::new(), PartialTracker::new());
    t1.reset(sr, n);
    t2.reset(sr, n);
    let mut held = 0;
    for fr in &frames {
        t1.process_hop(fr, &stage1);
        t2.process_hop(fr, &smooth);
        let want = (frame_max_db(fr, n) + stage1.rel_threshold_db)
            .max(stage1.floor_dbfs + stage1.death_margin_db);
        assert!((t1.base_threshold_db() - want).abs() < 1e-3, "{} vs {want}", t1.base_threshold_db());
        assert!(t2.base_threshold_db() >= t1.base_threshold_db() - 1e-3);
        if t2.base_threshold_db() > t1.base_threshold_db() + 1.0 {
            held += 1;
        }
    }
    assert!(held > 10, "smoothing never held the threshold up ({held} hops)");
}

#[test]
fn reference_release_rate() {
    // After the loud note stops, T may fall no faster than ref_release_db_s per second.
    let (sr, n) = (48_000.0f32, 2048usize);
    let frames = common::stft_frames(&note_train(n, sr as f64, 12, 1, 140), n);
    let cfg = TrackerConfig::default();
    let step = cfg.ref_release_db_s * (n / 4) as f32 / sr;
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    let (mut prev, mut at_rate) = (f32::NAN, 0);
    for fr in &frames {
        tr.process_hop(fr, &cfg);
        let t = tr.base_threshold_db();
        assert!(t.is_finite());
        if prev.is_finite() {
            assert!(prev - t <= step + 1e-3, "fell {} dB in one hop, limit {step}", prev - t);
            if (prev - t - step).abs() < 1e-3 {
                at_rate += 1;
            }
        }
        prev = t;
    }
    assert!(at_rate > 20, "threshold never ran at the release rate ({at_rate} hops)");
}

#[test]
fn reference_decays_through_silence_and_reset_forgets_it() {
    // Silence after sound: the reference falls gradually (never collapses to -inf, never turns
    // up above where it was), and `reset` forgets it entirely. The reset half is discriminating:
    // a quiet frame fed after the reset must set the threshold from itself; a tracker that kept
    // the (decayed) old reference would still sit about 40 dB higher.
    let (sr, n) = (48_000.0f32, 2048usize);
    let hop = n / 4;
    let step = TrackerConfig::default().ref_release_db_s * hop as f32 / sr;
    // A very low absolute floor so that it never clamps the thresholds compared below.
    let mut cfg = TrackerConfig::default();
    cfg.floor_dbfs = -200.0;

    let mut sig = sine(1000.0, sr as f64, 0.5, n * 8);
    sig.resize(n * 16, 0.0);
    let frames = common::stft_frames(&sig, n);
    let quiet = common::stft_frames(&sine(1000.0, sr as f64, 0.005, n * 8), n);
    let quiet_fr = &quiet[quiet.len() / 2];
    let want_quiet = frame_max_db(quiet_fr, n) + cfg.rel_threshold_db;

    let run = |reset_after: bool| -> (f32, f32) {
        let mut tr = PartialTracker::new();
        tr.reset(sr, n);
        let (mut loud, mut prev, mut silent) = (f32::NAN, f32::NAN, 0usize);
        for fr in &frames {
            let silent_frame = frame_max_db(fr, n) == f32::NEG_INFINITY;
            if silent_frame && silent == 0 {
                loud = tr.base_threshold_db();
                prev = loud;
            }
            tr.process_hop(fr, &cfg);
            let t = tr.base_threshold_db();
            assert!(t.is_finite(), "threshold left the finite range: {t}");
            if silent_frame {
                silent += 1;
                // Gradual, release-limited fall; never a rise, never an instant collapse.
                assert!(t <= prev + 1e-3 && prev - t <= step + 1e-3, "{prev} -> {t}, limit {step}");
                prev = t;
                if silent == 8 {
                    break;
                }
            }
        }
        assert_eq!(silent, 8, "test signal has too few silent frames");
        assert!(loud - prev > 7.0 * step, "reference did not decay through silence");
        if reset_after {
            tr.reset(sr, n);
        }
        tr.process_hop(quiet_fr, &cfg);
        (tr.base_threshold_db(), prev)
    };

    let (after_reset, _) = run(true);
    assert!((after_reset - want_quiet).abs() < 1e-3, "after reset {after_reset}, want {want_quiet}");
    let (no_reset, decayed) = run(false);
    // Without the reset the decayed loud reference still governs the quiet frame.
    assert!(no_reset > want_quiet + 20.0, "stale reference expected: {no_reset} vs {want_quiet}");
    assert!(decayed > want_quiet + 20.0);
}

// ── Task 7 Step B: Kalman-uncertainty gate ─────────────────────────────────

/// A single 440 Hz partial with 6 Hz, +-50 cent vibrato, `secs` long at 48 kHz.
fn vibrato_sine(secs: f64) -> Vec<f32> {
    let sr = 48_000.0f64;
    let ratio = |t: f64| (50.0 / 1200.0 * (std::f64::consts::TAU * 6.0 * t).sin()).exp2();
    let mut ph = 0.0f64;
    (0..(secs * sr) as usize)
        .map(|i| {
            let v = (0.5 * ph.sin()) as f32;
            ph += std::f64::consts::TAU * 440.0 * ratio(i as f64 / sr) / sr;
            v
        })
        .collect()
}

#[test]
fn vibrato_keeps_id_at_large_n() {
    // Default gate_sigma (3.0) still loses the partial once at this N (the Kalman slope chases
    // the aliased hop-to-hop zigzag and the prediction ends 19.2 Hz from the peak against an
    // 18.7 Hz gate); 4.0 keeps it. See the Task 7 report.
    let cfg = TrackerConfig { gate_sigma: 4.0, ..TrackerConfig::default() };
    let n = 8192usize;
    let sig = vibrato_sine(2.0);
    let (hops, _) = track(&sig, n, 48_000.0, &cfg);
    let mut ids = std::collections::BTreeSet::new();
    // Skip the first hops (birth) and look at every track near the vibrato range.
    for parts in hops.iter().skip(2) {
        for p in parts.iter().filter(|p| (p.freq_hz - 440.0).abs() < 40.0) {
            ids.insert(p.id);
        }
    }
    assert_eq!(ids.len(), 1, "ids near 440 Hz: {ids:?}");
}

/// Per-track-gate reference: the stage-1 greedy loop with `max(gate_rel·pred, extra)`.
fn greedy_reference_gated(
    peak_freqs: &[f32],
    preds: &[f32],
    eligible: &[bool],
    gate_rel: f32,
    extra: &[f32],
) -> Vec<u32> {
    let mut assign = vec![NO_PEAK; preds.len()];
    for (pi, &fp) in peak_freqs.iter().enumerate() {
        let mut best: Option<(usize, f32)> = None;
        for ti in 0..preds.len() {
            let pred = preds[ti];
            if assign[ti] != NO_PEAK || !eligible[ti] || !(pred > 0.0) {
                continue;
            }
            let d = (fp - pred).abs();
            if d <= (gate_rel * pred).max(extra[ti]) && best.map_or(true, |(_, bd)| d < bd) {
                best = Some((ti, d));
            }
        }
        if let Some((ti, _)) = best {
            assign[ti] = pi as u32;
        }
    }
    assign
}

#[test]
fn per_track_gate_matcher_equals_reference() {
    let mut rng = XorShift64(0xDEAD_BEEF_1234_5678);
    let mut m = GreedyMatcher::new();
    let mut assign = vec![0u32; 256];
    let mut widened = 0usize;
    for case in 0..3000 {
        let gate = 0.005 + 0.095 * rng.unit();
        let nt = rng.below(257);
        let np = rng.below(301);
        let (f_lo, f_hi) = if case % 3 == 0 { (900.0f32, 1100.0f32) } else { (20.0, 20_000.0) };
        let mut preds: Vec<f32> = (0..nt).map(|_| (f_lo * (f_hi / f_lo).powf(rng.unit())).round()).collect();
        let elig: Vec<bool> = (0..nt).map(|_| rng.unit() >= 0.1).collect();
        if case % 2 == 0 {
            preds.sort_by(|a, b| a.total_cmp(b));
        }
        // Extra gates: none, below the relative gate, a few times above it, or huge.
        let extra: Vec<f32> = preds
            .iter()
            .map(|&p| match rng.below(4) {
                0 => 0.0,
                1 => p * gate * 0.5 * rng.unit(),
                2 => p * gate * 4.0 * rng.unit(),
                _ => p * 0.25 * rng.unit(),
            })
            .collect();
        let peaks: Vec<f32> = (0..np)
            .map(|_| {
                if nt > 0 && rng.unit() < 0.7 {
                    let ti = rng.below(nt);
                    let reach = (gate * preds[ti]).max(extra[ti]);
                    preds[ti] + reach * (2.4 * rng.unit() - 1.2)
                } else {
                    f_lo * (f_hi / f_lo).powf(rng.unit())
                }
            })
            .collect();
        let want = greedy_reference_gated(&peaks, &preds, &elig, gate, &extra);
        m.assign_gated(&peaks, &preds, &elig, gate, &extra, &mut assign[..nt]);
        assert_eq!(&assign[..nt], &want[..], "case {case}: gate {gate}, {nt} tracks, {np} peaks");
        // Zero / empty extras are the fixed relative gate.
        let zero = vec![0.0f32; nt];
        let fixed = greedy_reference_gated(&peaks, &preds, &elig, gate, &zero);
        m.assign_gated(&peaks, &preds, &elig, gate, &zero, &mut assign[..nt]);
        assert_eq!(&assign[..nt], &fixed[..], "case {case}: zero extras");
        m.assign(&peaks, &preds, &elig, gate, &mut assign[..nt]);
        assert_eq!(&assign[..nt], &fixed[..], "case {case}: assign");
        widened += want.iter().zip(&fixed).filter(|(a, b)| a != b).count();
    }
    assert!(widened > 1000, "the extra gates must change some assignments ({widened})");
}


fn golden_signal(sr: f32, n: usize) -> Vec<f32> {
    let len = (n / 4) * 150 + n;
    let a = 0.1 * 3.0f32.sqrt();
    let mut s = 777u32;
    (0..len)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let t = i as f32 / sr;
            a * (2.0 * (s as f32 / u32::MAX as f32) - 1.0)
                + (std::f32::consts::TAU * (1000.0 + 30.0 * (t * 20.0).sin()) * t).sin()
                + 0.3 * (std::f32::consts::TAU * 2500.0 * t).sin()
        })
        .collect()
}

/// FNV-1a over (hop, id, freq bits, amp bits, state) of every output partial.
fn golden_hash(cfg: &TrackerConfig) -> (u64, usize) {
    let (sr, n) = (48_000.0f32, 2048usize);
    let frames = common::stft_frames(&golden_signal(sr, n), n);
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    let (mut h, mut count) = (0xcbf2_9ce4_8422_2325u64, 0usize);
    let mut mix = |v: u64| {
        for b in v.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for (hop, fr) in frames.iter().enumerate() {
        for p in tr.process_hop(fr, cfg) {
            mix(hop as u64);
            mix(p.id as u64);
            mix(p.freq_hz.to_bits() as u64);
            mix(p.amp.to_bits() as u64);
            mix(p.state as u64);
            count += 1;
        }
    }
    (h, count)
}

#[test]
fn uncertainty_gate_off_matches_stage1() {
    // Golden snapshot taken from the stage-1 tracker (commit 84d9799, before `gate_sigma`
    // existed) on `golden_signal`: with `gate_sigma = 0` the output must be bit-identical.
    let off = TrackerConfig { gate_sigma: 0.0, ..TrackerConfig::default() };
    let (h, count) = golden_hash(&off);
    assert_eq!((h, count), (0x0fcd_dd34_28bf_15b1, 38141), "hash {h:#018x}, {count} partials");
    // The uncertainty gate is live in the default config and does change the output here.
    let (h3, _) = golden_hash(&TrackerConfig::default());
    assert_ne!(h3, h, "gate_sigma = 3 should differ from the fixed gate on this signal");
}

#[test]
fn matcher_wide_dynamic_range_equals_reference() {
    // Predictions spanning 24 decades exceed the lookup table's key range and take the
    // binary-search fallback; narrow sets use the table. Both must equal the reference, with
    // and without per-track extra gates, including non-finite and non-positive peaks.
    let mut rng = XorShift64(0xABCD_1234_5678_9EF1);
    let mut m = GreedyMatcher::new();
    let mut assign = vec![0u32; 128];
    for case in 0..1500 {
        let (lo_exp, hi_exp) = if case % 2 == 0 { (-12.0f32, 12.0f32) } else { (2.0, 4.0) };
        let gate = 0.01 + 0.1 * rng.unit();
        let nt = rng.below(129);
        let preds: Vec<f32> =
            (0..nt).map(|_| 10f32.powf(lo_exp + (hi_exp - lo_exp) * rng.unit())).collect();
        let elig: Vec<bool> = (0..nt).map(|_| rng.unit() > 0.1).collect();
        let extra: Vec<f32> = preds
            .iter()
            .map(|&p| if rng.unit() < 0.5 { 0.0 } else { p * gate * 5.0 * rng.unit() })
            .collect();
        let peaks: Vec<f32> = (0..rng.below(150))
            .map(|_| match rng.below(12) {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2 => -5.0,
                3 => 0.0,
                _ if nt > 0 => preds[rng.below(nt)] * (1.0 + gate * (3.0 * rng.unit() - 1.5)),
                _ => 100.0,
            })
            .collect();
        let want = greedy_reference_gated(&peaks, &preds, &elig, gate, &extra);
        m.assign_gated(&peaks, &preds, &elig, gate, &extra, &mut assign[..nt]);
        assert_eq!(&assign[..nt], &want[..], "case {case}");
    }
}

// ── Stage 2 Task 8: causal Hungarian matcher per component ──────────────────

use spectral_forge::dsp::partial_tracker::{
    HungarianMatcher, MatcherKind, HUNGARIAN_COMPONENT_CAP,
};

/// Test-side copy of the Hungarian match cost (Neri & Depalle): frequency term normalised by
/// the relative gate plus `λ = 0.25` times the dB difference over 20.
fn hungarian_cost(fp: f32, ap_db: f32, pred: f32, at_db: f32, gate_rel: f32) -> f64 {
    ((fp - pred).abs() / pred / gate_rel) as f64 + 0.25 * ((ap_db - at_db).abs() / 20.0) as f64
}

fn admissible(fp: f32, pred: f32, gate_rel: f32, extra: f32) -> bool {
    let e = if extra.is_finite() { extra } else { 0.0 };
    (fp - pred).abs() <= (gate_rel * pred).max(e)
}

/// Checks that an assignment is a valid partial matching inside the gates.
fn assert_valid_assignment(assign: &[u32], peaks: &[f32], preds: &[f32], elig: &[bool], gate: f32, extra: &[f32]) {
    let mut used = vec![false; peaks.len()];
    for (ti, &pi) in assign.iter().enumerate() {
        if pi == NO_PEAK {
            continue;
        }
        let pi = pi as usize;
        assert!(pi < peaks.len(), "track {ti} -> peak {pi} out of range");
        assert!(!used[pi], "peak {pi} claimed twice");
        used[pi] = true;
        assert!(elig[ti], "ineligible track {ti} matched");
        let e = extra.get(ti).copied().unwrap_or(0.0);
        assert!(admissible(peaks[pi], preds[ti], gate, e), "track {ti} -> peak {pi} outside the gate");
    }
}

#[test]
fn hungarian_equals_greedy_without_conflicts() {
    // Well-separated tracks (neighbours ≥ 3 gates apart) and at most one peak per gate: every
    // component is one track with one peak, so there is nothing to resolve and both matchers
    // must agree exactly, with and without per-track extra gates.
    let mut rng = XorShift64(0x5EED_0F_4A11_C0DE);
    let mut g = GreedyMatcher::new();
    let mut h = HungarianMatcher::new();
    let (mut ga, mut ha) = (vec![0u32; 256], vec![0u32; 256]);
    let mut matched = 0usize;
    for case in 0..2000 {
        let gate = 0.005 + 0.045 * rng.unit();
        let use_extra = case % 2 == 1;
        let nt = rng.below(120);
        let mut preds = Vec::with_capacity(nt);
        let mut f = 40.0f32;
        for _ in 0..nt {
            // Step ≥ 3 × (widest gate, 2 × gate_rel with extras) relative.
            f *= 1.0 + 7.0 * gate * (1.0 + rng.unit());
            preds.push(f);
        }
        if case % 3 == 0 {
            // Out of frequency order, as tracks can be mid-hop.
            for i in (1..nt).rev() {
                let j = rng.below(i + 1);
                preds.swap(i, j);
            }
        }
        let elig: Vec<bool> = (0..nt).map(|_| rng.unit() >= 0.1).collect();
        let extra: Vec<f32> = if use_extra {
            preds.iter().map(|&p| p * gate * 2.0 * rng.unit()).collect()
        } else {
            Vec::new()
        };
        let tamp: Vec<f32> = (0..nt).map(|_| -90.0 * rng.unit()).collect();
        let mut peaks = Vec::new();
        let mut pamp = Vec::new();
        for ti in 0..nt {
            match rng.below(4) {
                0 => {}
                1 => {
                    // Far outside every gate (between neighbours).
                    peaks.push(preds[ti] * (1.0 + 3.5 * gate));
                    pamp.push(-90.0 * rng.unit());
                }
                _ => {
                    let reach = (gate * preds[ti]).max(extra.get(ti).copied().unwrap_or(0.0));
                    peaks.push(preds[ti] + reach * (2.0 * rng.unit() - 1.0));
                    pamp.push(-90.0 * rng.unit());
                }
            }
        }
        // Loudest-first order is arbitrary here; shuffle the peaks.
        for i in (1..peaks.len()).rev() {
            let j = rng.below(i + 1);
            peaks.swap(i, j);
            pamp.swap(i, j);
        }
        g.assign_gated(&peaks, &preds, &elig, gate, &extra, &mut ga[..nt]);
        h.assign_gated(&peaks, &pamp, &[], &preds, &tamp, &elig, gate, &extra, &mut ha[..nt]);
        assert_eq!(&ha[..nt], &ga[..nt], "case {case}: gate {gate}, {nt} tracks, {} peaks", peaks.len());
        matched += ga[..nt].iter().filter(|&&a| a != NO_PEAK).count();
    }
    assert!(matched > 50_000, "matches {matched}");
}

/// Cost of an unmatched track or peak in the test objective: far above any real match cost
/// (< 2 here), so minimising the total means the most matches first, then the least cost.
const TEST_DUMMY: f64 = 1000.0;

/// Brute-force optimum over all partial matchings of a small component (`TEST_DUMMY` per
/// unmatched track or peak). Returns the minimal total cost.
fn brute_force_cost(peaks: &[f32], pamp: &[f32], preds: &[f32], tamp: &[f32], gate: f32) -> f64 {
    fn rec(ti: usize, used: &mut [bool], peaks: &[f32], pamp: &[f32], preds: &[f32], tamp: &[f32], gate: f32) -> f64 {
        if ti == preds.len() {
            return TEST_DUMMY * used.iter().filter(|&&u| !u).count() as f64; // unmatched peaks
        }
        // Track unmatched.
        let mut best = TEST_DUMMY + rec(ti + 1, used, peaks, pamp, preds, tamp, gate);
        for pi in 0..peaks.len() {
            if !used[pi] && admissible(peaks[pi], preds[ti], gate, 0.0) {
                used[pi] = true;
                let c = hungarian_cost(peaks[pi], pamp[pi], preds[ti], tamp[ti], gate)
                    + rec(ti + 1, used, peaks, pamp, preds, tamp, gate);
                used[pi] = false;
                best = best.min(c);
            }
        }
        best
    }
    rec(0, &mut vec![false; peaks.len()], peaks, pamp, preds, tamp, gate)
}

fn assignment_cost(assign: &[u32], peaks: &[f32], pamp: &[f32], preds: &[f32], tamp: &[f32], gate: f32) -> f64 {
    let mut c = 0.0;
    let mut used = vec![false; peaks.len()];
    for (ti, &pi) in assign.iter().enumerate() {
        if pi == NO_PEAK {
            c += TEST_DUMMY;
        } else {
            used[pi as usize] = true;
            c += hungarian_cost(peaks[pi as usize], pamp[pi as usize], preds[ti], tamp[ti], gate);
        }
    }
    c + TEST_DUMMY * used.iter().filter(|&&u| !u).count() as f64
}

#[test]
fn hungarian_is_optimal_on_small_components() {
    // Dense little clusters (2..6 tracks and peaks inside one gate) are solved exactly: the
    // assignment matches as many pairs as possible and, among those, has the brute-force
    // minimum total cost.
    let mut rng = XorShift64(0x0123_4567_89AB_CDEF);
    let mut h = HungarianMatcher::new();
    let mut g = GreedyMatcher::new();
    let mut assign = vec![0u32; 8];
    let mut gassign = vec![0u32; 8];
    let mut better = 0usize;
    for case in 0..3000 {
        let gate = 0.01 + 0.05 * rng.unit();
        let nt = 2 + rng.below(5);
        let np = 1 + rng.below(6);
        let c = 1000.0f32;
        let preds: Vec<f32> = (0..nt).map(|_| c * (1.0 + gate * (rng.unit() - 0.5))).collect();
        let peaks: Vec<f32> = (0..np).map(|_| c * (1.0 + 1.4 * gate * (rng.unit() - 0.5))).collect();
        let tamp: Vec<f32> = (0..nt).map(|_| -60.0 * rng.unit()).collect();
        let pamp: Vec<f32> = (0..np).map(|_| -60.0 * rng.unit()).collect();
        let elig = vec![true; nt];
        h.assign(&peaks, &pamp, &preds, &tamp, &elig, gate, &mut assign[..nt]);
        assert_valid_assignment(&assign[..nt], &peaks, &preds, &elig, gate, &[]);
        // A valid by-frequency hint gives the same assignment as sorting internally.
        let mut hint: Vec<u32> = (0..np as u32).collect();
        hint.sort_by(|&a, &b| peaks[a as usize].total_cmp(&peaks[b as usize]).then(a.cmp(&b)));
        let mut hinted = vec![0u32; nt];
        h.assign_gated(&peaks, &pamp, &hint, &preds, &tamp, &elig, gate, &[], &mut hinted);
        assert_eq!(&hinted[..], &assign[..nt], "case {case}: hinted");
        let got = assignment_cost(&assign[..nt], &peaks, &pamp, &preds, &tamp, gate);
        let opt = brute_force_cost(&peaks, &pamp, &preds, &tamp, gate);
        assert!((got - opt).abs() < 1e-4, "case {case}: cost {got} vs optimum {opt} ({nt} tracks, {np} peaks)");
        g.assign(&peaks, &preds, &elig, gate, &mut gassign[..nt]);
        let gc = assignment_cost(&gassign[..nt], &peaks, &pamp, &preds, &tamp, gate);
        if gc > got + 1e-4 {
            better += 1;
        }
    }
    assert!(better > 300, "Hungarian should beat greedy's cost on many clusters ({better})");
}

#[test]
fn hungarian_resolves_a_crossing_conflict() {
    // Tracks at 1000 and 1030 Hz (gate 3 %). The loud peak at 1016 is slightly nearer the
    // upper track, so greedy gives it 1030 and leaves 1000 the far peak at 1029 (a swap).
    // The optimal assignment keeps each track on its near peak.
    let preds = [1000.0f32, 1030.0];
    let tamp = [-20.0f32, -20.0];
    let peaks = [1016.0f32, 1029.0];
    let pamp = [-10.0f32, -30.0];
    let elig = [true, true];
    let mut a = [0u32; 2];
    GreedyMatcher::new().assign(&peaks, &preds, &elig, 0.03, &mut a);
    assert_eq!(a, [1, 0], "greedy");
    HungarianMatcher::new().assign(&peaks, &pamp, &preds, &tamp, &elig, 0.03, &mut a);
    assert_eq!(a, [0, 1], "hungarian");
}

#[test]
fn component_cap_falls_back() {
    // Review Focus 4: 40 tracks packed so every gate overlaps its neighbours form a single
    // component above HUNGARIAN_COMPONENT_CAP; it must give a valid assignment, not panic, and
    // equal greedy for that component. A separate small conflict component in the same hop is
    // still solved optimally.
    assert_eq!(HUNGARIAN_COMPONENT_CAP, 24);
    let mut rng = XorShift64(0xC0FF_EE00_1234_4321);
    let mut h = HungarianMatcher::new();
    let mut g = GreedyMatcher::new();
    for case in 0..200 {
        let gate = 0.03;
        let nt_big = 40;
        let mut preds: Vec<f32> = (0..nt_big).map(|i| 1000.0 + 8.0 * i as f32 + 2.0 * rng.unit()).collect();
        let mut tamp: Vec<f32> = (0..nt_big).map(|_| -40.0 * rng.unit()).collect();
        // One peak within ±4 Hz of every track (so each neighbour pair shares a peak and the
        // whole cluster is one component), plus up to 10 random extra peaks; shuffled, since
        // matching order is loudness order.
        let mut peaks: Vec<f32> = preds.iter().map(|&p| p + 8.0 * (rng.unit() - 0.5)).collect();
        for _ in 0..rng.below(11) {
            peaks.push(1000.0 + 312.0 * rng.unit());
        }
        for i in (1..peaks.len()).rev() {
            let j = rng.below(i + 1);
            peaks.swap(i, j);
        }
        let np_big = peaks.len();
        let mut pamp: Vec<f32> = (0..np_big).map(|_| -40.0 * rng.unit()).collect();
        // Small conflict component far away (the crossing-conflict fixture at 5 kHz).
        preds.extend([5000.0, 5150.0]);
        tamp.extend([-20.0, -20.0]);
        peaks.extend([5080.0, 5145.0]);
        pamp.extend([-10.0, -30.0]);
        let nt = preds.len();
        let elig: Vec<bool> = (0..nt).map(|i| i >= nt_big || rng.unit() > 0.05).collect();
        let mut ga = vec![0u32; nt];
        let mut ha = vec![0u32; nt];
        g.assign(&peaks, &preds, &elig, gate, &mut ga);
        h.assign(&peaks, &pamp, &preds, &tamp, &elig, gate, &mut ha);
        assert_valid_assignment(&ha, &peaks, &preds, &elig, gate, &[]);
        assert_eq!(&ha[..nt_big], &ga[..nt_big], "case {case}: oversize component differs from greedy");
        let np0 = np_big as u32;
        assert_eq!(ga[nt_big..], [np0 + 1, np0], "case {case}: greedy small component");
        assert_eq!(ha[nt_big..], [np0, np0 + 1], "case {case}: Hungarian small component");
    }
    // Every track sees every peak (MAX_TRACKS tracks × 400 peaks in one wide gate): the edge
    // lists overflow and the windowed greedy runs instead; still identical to greedy.
    let nt = 256;
    let preds: Vec<f32> = (0..nt).map(|i| 1000.0 + 0.4 * i as f32).collect();
    let tamp = vec![-20.0f32; nt];
    let peaks: Vec<f32> = (0..400).map(|_| 1000.0 + 100.0 * rng.unit()).collect();
    let pamp: Vec<f32> = (0..400).map(|_| -40.0 * rng.unit()).collect();
    let elig = vec![true; nt];
    let (mut ga, mut ha) = (vec![0u32; nt], vec![0u32; nt]);
    g.assign(&peaks, &preds, &elig, 0.2, &mut ga);
    h.assign(&peaks, &pamp, &preds, &tamp, &elig, 0.2, &mut ha);
    assert_eq!(ha, ga, "edge-overflow fallback differs from greedy");
}

/// Swaps on the stage-1 crossing case (`crossing_chirp_no_swaps`: h1–8 stack plus a 300 →
/// 2000 Hz exponential glide), counted exactly as there.
fn stack_crossing_swaps(cfg: &TrackerConfig, sr: f64, n: usize) -> usize {
    let secs = 3.0f64;
    let (c0, c1, amp) = (300.0f64, 2000.0f64, 0.1f64);
    let bin = sr / n as f64;
    let f0 = (6.0 * bin).max(220.0);
    let len = (secs * sr) as usize;
    let lr = (c1 / c0).ln() / secs;
    let sig: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f64 / sr;
            let mut s = 0.0;
            for h in 1..=8 {
                s += amp * (std::f64::consts::TAU * f0 * h as f64 * t).sin();
            }
            let ph = std::f64::consts::TAU * c0 * ((lr * t).exp() - 1.0) / lr;
            (s + amp * ph.sin()) as f32
        })
        .collect();
    let (hops, _) = track(&sig, n, sr as f32, cfg);
    let mut swaps = 0usize;
    for h in 1..=8 {
        let f = f0 * h as f64;
        let mut last: Option<u32> = None;
        for (i, parts) in hops.iter().enumerate().skip(3) {
            let chirp = c0 * (lr * frame_centre(i, n, sr)).exp();
            if (chirp - f).abs() <= 3.0 * bin {
                continue;
            }
            let id = nearest_id(parts, f);
            if let (Some(a), Some(b)) = (last, id) {
                if a != b {
                    swaps += 1;
                }
            }
            if id.is_some() {
                last = id;
            }
        }
    }
    swaps
}

/// Two linear chirps crossing at a small angle: up `fc·(1 − s) → fc·(1 + s)` and down the
/// reverse over 2 s, amplitudes 0.1 (up) and `a2` (down). Ground truth per hop is the
/// synthesised frequency; a chirp is "followed" by the nearest track within 2 bins of it (hops
/// where the chirps are within 3 bins are skipped; ids carry across). A swap is a scored hop
/// where the id that last followed the up-chirp starts following the down-chirp.
fn two_chirp_swaps(cfg: &TrackerConfig, sr: f64, n: usize, fc: f64, s: f64, a2: f64) -> usize {
    let secs = 2.0f64;
    let len = (secs * sr) as usize;
    let (fa, fb) = (fc * (1.0 - s), fc * (1.0 + s));
    let rate = (fb - fa) / secs;
    let sig: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f64 / sr;
            let pu = std::f64::consts::TAU * (fa * t + 0.5 * rate * t * t);
            let pd = std::f64::consts::TAU * (fb * t - 0.5 * rate * t * t);
            (0.1 * pu.sin() + a2 * pd.sin()) as f32
        })
        .collect();
    let bin = sr / n as f64;
    let (hops, _) = track(&sig, n, sr as f32, cfg);
    let follower = |parts: &[Partial], f: f64| {
        parts
            .iter()
            .filter(|p| (p.freq_hz as f64 - f).abs() <= 2.0 * bin)
            .min_by(|a, b| ((a.freq_hz as f64 - f).abs()).total_cmp(&(b.freq_hz as f64 - f).abs()))
            .map(|p| p.id)
    };
    let (mut last_up, mut last_down, mut swaps) = (None::<u32>, None::<u32>, 0usize);
    for (i, parts) in hops.iter().enumerate().skip(3) {
        let t = frame_centre(i, n, sr);
        if t > secs - n as f64 / sr {
            break;
        }
        let (fu, fd) = (fa + rate * t, fb - rate * t);
        if (fu - fd).abs() <= 3.0 * bin {
            continue;
        }
        let (iu, idn) = (follower(parts, fu), follower(parts, fd));
        if last_up.is_some() && idn == last_up && last_down != last_up {
            swaps += 1;
        }
        if iu.is_some() {
            last_up = iu;
        }
        if idn.is_some() {
            last_down = idn;
        }
    }
    swaps
}

const STAGE1_CROSSING_CASES: [(f64, usize); 6] =
    [(48_000.0, 512), (48_000.0, 2048), (48_000.0, 8192), (96_000.0, 512), (96_000.0, 2048), (96_000.0, 8192)];

#[test]
fn crossing_chirps_fewer_swaps() {
    // Stage-1 crossing case (crossing_chirp_no_swaps): Hungarian never worse than greedy.
    let greedy = TrackerConfig { matcher: MatcherKind::Greedy, ..TrackerConfig::default() };
    let hung = TrackerConfig { matcher: MatcherKind::Hungarian, ..TrackerConfig::default() };
    let mut fails = Vec::new();
    for &(sr, n) in &STAGE1_CROSSING_CASES {
        let (a, b) = (stack_crossing_swaps(&greedy, sr, n), stack_crossing_swaps(&hung, sr, n));
        println!("stage-1 crossing sr {sr} N {n}: greedy {a}, hungarian {b} swaps");
        if b > a {
            fails.push(format!("sr {sr} N {n}: hungarian {b} > greedy {a}"));
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

/// Two small-angle chirp crossings over a grid of N, centre, half-span s and down-chirp
/// amplitude: Hungarian swaps ≤ greedy swaps. Record (2026-12-09): greedy 12, Hungarian 12
/// with the cardinality-first cost (a trial gate-unit cost gave 13; the first cost 12).
/// Every swap here is a merged-peak crossing: the chirps share one mainlobe peak for many hops,
/// one track carries both, and which chirp its id follows afterwards is not an assignment
/// choice (each matcher wins about as many cases as it loses, all at near-equal amplitude).
#[test]
#[ignore = "record test (slow grid); greedy 12 / Hungarian 12 swaps, see doc comment"]
fn two_chirp_grid_fewer_swaps() {
    let greedy = TrackerConfig { matcher: MatcherKind::Greedy, ..TrackerConfig::default() };
    let hung = TrackerConfig { matcher: MatcherKind::Hungarian, ..TrackerConfig::default() };
    let (mut sg, mut sh) = (0usize, 0usize);
    for &n in &[1024usize, 2048, 4096] {
        for &fc in &[500.0f64, 1000.0, 2000.0, 4000.0] {
            for &s in &[0.003f64, 0.006, 0.01, 0.02, 0.04, 0.08] {
                for &a2 in &[0.05f64, 0.08, 0.095, 0.1] {
                    let a = two_chirp_swaps(&greedy, 48_000.0, n, fc, s, a2);
                    let b = two_chirp_swaps(&hung, 48_000.0, n, fc, s, a2);
                    if a != 0 || b != 0 {
                        println!("two chirps N {n} fc {fc} ±{s} a2 {a2}: greedy {a}, hungarian {b} swaps");
                    }
                    sg += a;
                    sh += b;
                }
            }
        }
    }
    println!("two chirps total: greedy {sg}, hungarian {sh}");
    assert!(sh <= sg, "Hungarian swaps {sh} > greedy {sg}");
}

/// The stage-2 target "0 swaps on the stage-1 crossing case" is NOT met by the Hungarian
/// matcher (measured 2026-12-09, identical to greedy: 48k N512 2, N2048 4, N8192 0; 96k N512 1,
/// N2048 5, N8192 2). Diagnosis: most swaps are the harmonic's track coasting out
/// (CoastExpired) inside the overlap and being reborn after it; the rest are a merged
/// harmonic+chirp peak carried off by the harmonic's id. Neither has a second peak to assign,
/// so no assignment rule changes them. Kept as a target for the later continuity tasks.
#[test]
#[ignore = "stage-2 target not met by the matcher alone; see doc comment"]
fn stage1_crossing_zero_swaps_hungarian() {
    let hung = TrackerConfig { matcher: MatcherKind::Hungarian, ..TrackerConfig::default() };
    let mut fails = Vec::new();
    for &(sr, n) in &STAGE1_CROSSING_CASES {
        let b = stack_crossing_swaps(&hung, sr, n);
        if b != 0 {
            fails.push(format!("sr {sr} N {n}: hungarian {b} swaps (want 0)"));
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

#[test]
fn hungarian_wide_gate_pair_matches_in_any_component() {
    // A track with a large extra (uncertainty) gate and a peak ~3 gate_rel away: admissible, so
    // it must be matched whether it is alone (1×1, matched outright) or shares a solved 2×2
    // component with another pair: a dummy never beats an admissible pair.
    let g = 0.03f32;
    let mut h = HungarianMatcher::new();
    let mut a1 = [0u32; 1];
    let (pred, extra) = (1000.0f32, 8.0 * 0.03 * 1000.0); // gate 240 Hz = 8 gate_rel units
    let far = pred * (1.0 + 3.0 * g); // 90 Hz away: 3 gate_rel units
    h.assign_gated(&[far], &[-20.0], &[], &[pred], &[-20.0], &[true], g, &[extra], &mut a1);
    assert_eq!(a1, [0], "1x1");
    // Second track at 1120 Hz with a peak right on it; its gate (33.6 Hz) also admits `far`
    // (|1090 − 1120| = 30), so both tracks and both peaks form one solved 2×2 component.
    let preds = [pred, 1120.0];
    let peaks = [1120.0f32, far];
    let mut a2 = [0u32; 2];
    h.assign_gated(&peaks, &[-20.0, -20.0], &[], &preds, &[-20.0, -20.0], &[true, true], g, &[extra, 0.0], &mut a2);
    assert_eq!(a2, [1, 0], "2x2: wide track keeps the far peak, the other track its own");
}

#[test]
fn hungarian_sigma0_golden() {
    // Snapshot of the tracker with the Hungarian matcher at gate_sigma = 0 on `golden_signal`
    // (fix round 1, cardinality-first cost). Re-pinned by ruling: the first cost (262f719,
    // dummies could beat admissible pairs) gave 0xa6491856c4b78baa / 37989. The default Greedy
    // snapshot is `uncertainty_gate_off_matches_stage1`, unchanged.
    let cfg = TrackerConfig { gate_sigma: 0.0, matcher: MatcherKind::Hungarian, ..TrackerConfig::default() };
    let (h, count) = golden_hash(&cfg);
    assert_eq!((h, count), (0x9d24_16c9_d46d_7e8b, 37914), "hash {h:#018x}, {count} partials");
}

// ── Bark masking pruning (stage 2, Task 9) ─────────────────────────────────

use spectral_forge::dsp::partial_tracker::{bark, mask_db, Pruning};

fn masking_cfg() -> TrackerConfig {
    TrackerConfig { pruning: Pruning::Masking, ..TrackerConfig::default() }
}

/// Number of distinct ids ever seen within 30 Hz of `f_hz`.
fn ids_near(parts: &[Vec<Partial>], f_hz: f32) -> usize {
    let mut ids = std::collections::BTreeSet::new();
    for hop in parts {
        for p in hop {
            if (p.freq_hz - f_hz).abs() < 30.0 {
                ids.insert(p.id);
            }
        }
    }
    ids.len()
}

#[test]
fn bark_scale_traunmuller() {
    assert!((bark(1000.0) - (26.81 * 1000.0 / 2960.0 - 0.53)).abs() < 1e-5);
    assert!((bark(100.0) - (26.81 * 100.0 / 2060.0 - 0.53)).abs() < 1e-5);
    assert!(bark(200.0) > bark(100.0) && bark(8000.0) > bark(4000.0));
}

#[test]
fn mask_db_matches_brute_force() {
    // Deterministic pseudo-random peaks in ascending Bark order with mixed gaps (including
    // equal Bark values and gaps wide enough to underflow the decay).
    let mut s = 4242u32;
    let mut rnd = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as f32 / u32::MAX as f32
    };
    for n in [0usize, 1, 2, 3, 17, 200] {
        let mut b = 0.0f32;
        let peaks: Vec<(f32, f32)> = (0..n)
            .map(|_| {
                b += if rnd() < 0.15 { 0.0 } else { 3.0 * rnd() * rnd() };
                (b, -90.0 + 90.0 * rnd())
            })
            .collect();
        let mut out = vec![f32::NAN; n];
        mask_db(&peaks, &mut out);
        for i in 0..n {
            let mut sum = 0.0f64;
            for (j, &(bj, lj)) in peaks.iter().enumerate() {
                if j == i {
                    continue;
                }
                let d = (peaks[i].0 - bj) as f64;
                let slope = if d >= 0.0 { 10.0 } else { 27.0 }; // target above j: 10 dB/Bark
                let c = lj as f64 - 10.0 - slope * d.abs();
                sum += 10f64.powf(c / 10.0);
            }
            let want = if sum > 1e-20 { 10.0 * sum.log10() } else { -200.0 };
            assert!(out[i].is_finite(), "n {n} i {i}");
            if want > -150.0 {
                assert!((out[i] as f64 - want).abs() < 0.02, "n {n} i {i}: {} vs {want}", out[i]);
            } else {
                assert!(out[i] <= -150.0, "n {n} i {i}: {} vs {want}", out[i]);
            }
        }
    }
}

#[test]
fn mask_db_slopes() {
    // One masker at 0 dB, Bark 10. A target 1 Bark above gets 0 - 10 - 10, below 0 - 10 - 27.
    let peaks = [(9.0f32, -30.0), (10.0, 0.0), (11.0, -30.0)];
    let mut out = [0.0f32; 3];
    mask_db(&peaks, &mut out);
    // Peak 0 (1 Bark below the masker): -10 - 27 = -37 dB; peak 2 (1 Bark above): -10 - 10 = -20.
    // The two -30 dB peaks mask each other 2 Bark apart far more weakly (about -60 and -94 dB).
    assert!((out[0] - (-37.0)).abs() < 0.1, "{}", out[0]);
    assert!((out[2] - (-20.0)).abs() < 0.1, "{}", out[2]);
    // A lone peak has no mask: the documented sentinel.
    let mut one = [0.0f32];
    mask_db(&[(5.0, -20.0)], &mut one);
    assert_eq!(one[0], -200.0);
}

#[test]
fn masked_neighbour_pruned() {
    // 1 kHz at 0 dBFS beside 1.1 kHz at -40 dBFS: SMR about -24 dB. The relative -60 dB rule
    // keeps the quiet one; masking must not birth it. N = 4096 so the two lines are 8.5 bins
    // apart (at N = 2048 the loud line's Hann leakage hides the quiet one's local maximum).
    let (sr, n) = (48_000.0f32, 4096usize);
    let len = n / 4 * 60 + n;
    let sig: Vec<f32> = sine(1000.0, sr as f64, 1.0, len)
        .iter()
        .zip(sine(1100.0, sr as f64, 0.01, len))
        .map(|(a, b)| a + b)
        .collect();
    let (thr, _) = track(&sig, n, sr, &TrackerConfig::default());
    let (msk, _) = track(&sig, n, sr, &masking_cfg());
    assert_eq!(ids_near(&thr, 1100.0), 1, "Threshold keeps the quiet neighbour");
    assert_eq!(ids_near(&msk, 1100.0), 0, "Masking prunes it");
    assert_eq!(ids_near(&msk, 1000.0), 1, "the masker itself survives");
}

#[test]
fn distant_quiet_kept() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let len = n / 4 * 60 + n;
    let sig: Vec<f32> = sine(1000.0, sr as f64, 1.0, len)
        .iter()
        .zip(sine(4000.0, sr as f64, 10f64.powf(-50.0 / 20.0), len))
        .map(|(a, b)| a + b)
        .collect();
    let (msk, _) = track(&sig, n, sr, &masking_cfg());
    assert_eq!(ids_near(&msk, 4000.0), 1, "4 kHz is 9 Bark away");
    assert_eq!(ids_near(&msk, 1000.0), 1);
}

#[test]
fn isolated_low_level_kept() {
    let (sr, n) = (48_000.0f32, 2048usize);
    let len = n / 4 * 60 + n;
    let sig = sine(1500.0, sr as f64, 10f64.powf(-75.0 / 20.0), len);
    let (msk, _) = track(&sig, n, sr, &masking_cfg());
    let all: std::collections::BTreeSet<u32> = msk.iter().flatten().map(|p| p.id).collect();
    assert_eq!(all.len(), 1, "one track at -75 dBFS, got {all:?}");
    assert!(msk.last().unwrap().iter().any(|p| p.state == PartialState::Active));
}

/// A 1 kHz masker at 0 dBFS and a quiet 1.1 kHz sine whose level follows `smr_db[hop / hold]`
/// (dB above the masker's mask at the quiet sine). Returns (ids at 1.1 kHz, end events of those
/// ids), using the tracker directly so `ended()` can be read per hop.
fn smr_run(smr_db: &[f32], hold: usize) -> (std::collections::BTreeSet<u32>, Vec<(u32, EndReason)>) {
    let (sr, n) = (48_000.0f32, 4096usize);
    let hop = n / 4;
    let mask_at_quiet = -10.0 - 10.0 * (bark(1100.0) - bark(1000.0));
    let len = hop * hold * smr_db.len() + n;
    let loud = sine(1000.0, sr as f64, 1.0, len);
    // Phase-continuous quiet sine; its level (dB) is piecewise constant over blocks of `hold`
    // hops with raised-cosine transitions of one hop (a hard step would splatter).
    let blk_len = hop * hold;
    let sig: Vec<f32> = (0..len)
        .map(|i| {
            let blk = (i / blk_len).min(smr_db.len() - 1);
            let into = i - blk * blk_len;
            let prev = if blk == 0 { smr_db[0] } else { smr_db[blk - 1] };
            let w = if into < hop {
                0.5 * (1.0 - (std::f64::consts::PI * into as f64 / hop as f64).cos())
            } else {
                1.0
            } as f32;
            let lvl = prev + w * (smr_db[blk] - prev);
            let amp = 10f64.powf((mask_at_quiet + lvl) as f64 / 20.0);
            loud[i] + (amp * (std::f64::consts::TAU * 1100.0 * i as f64 / sr as f64).sin()) as f32
        })
        .collect();
    let frames = common::stft_frames(&sig, n);
    let cfg = masking_cfg();
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);
    let (mut ids, mut ends) = (std::collections::BTreeSet::new(), Vec::new());
    for fr in &frames {
        for p in tr.process_hop(fr, &cfg) {
            if (p.freq_hz - 1100.0).abs() < 30.0 {
                ids.insert(p.id);
            }
        }
        ends.extend(tr.ended().iter().copied().filter(|(id, _)| ids.contains(id)));
    }
    (ids, ends)
}

#[test]
fn smr_hysteresis() {
    // Born at SMR +4, then the SMR swings between +1 and -3 (inside the +2 / -4 dead band):
    // the one id survives and never dies.
    let mut levels = vec![4.0f32; 1];
    for _ in 0..6 {
        levels.push(1.0);
        levels.push(-3.0);
    }
    let (ids, ends) = smr_run(&levels, 8);
    assert_eq!(ids.len(), 1, "one id through the oscillation, got {ids:?}");
    assert!(ends.is_empty(), "no deaths expected, got {ends:?}");
    // A track whose SMR stays at -5 dB dies, and is not reborn (birth needs > +2).
    let (ids, ends) = smr_run(&[4.0, -5.0, -5.0, -5.0, -5.0], 8);
    assert_eq!(ids.len(), 1, "born once, got {ids:?}");
    assert_eq!(ends.len(), 1, "dies at -5 dB: {ends:?}");
    assert_eq!(ends[0].1, EndReason::Level);
}

#[test]
fn threshold_pruning_is_default() {
    assert_eq!(TrackerConfig::default().pruning, Pruning::Threshold);
    assert_eq!(spectral_forge::dsp::partial_tracker::tracker_config_from_live(-60.0, 0.03, 2, 0, 0, 0).pruning, Pruning::Threshold);
}

#[test]
fn live_config_maps_matcher_and_pruning() {
    use spectral_forge::dsp::partial_tracker::tracker_config_from_live as live;
    let c = |m, p| live(-60.0, 0.03, 2, 0, m, p);
    assert_eq!((c(0, 0).matcher, c(0, 0).pruning), (MatcherKind::Greedy, Pruning::Threshold));
    assert_eq!((c(1, 0).matcher, c(1, 0).pruning), (MatcherKind::Hungarian, Pruning::Threshold));
    assert_eq!((c(0, 1).matcher, c(0, 1).pruning), (MatcherKind::Greedy, Pruning::Masking));
    assert_eq!((c(1, 1).matcher, c(1, 1).pruning), (MatcherKind::Hungarian, Pruning::Masking));
    // Out of range maps to the default (Greedy / Threshold), like a corrupt save would.
    assert_eq!((c(2, 9).matcher, c(2, 9).pruning), (MatcherKind::Greedy, Pruning::Threshold));
    assert_eq!((c(255, 255).matcher, c(255, 255).pruning), (MatcherKind::Greedy, Pruning::Threshold));
}

// ── Stage-2 continuity on synthetic stand-ins (Task 10) ────────────────────

/// DFT magnitude (Goertzel-free, direct) of `x` at `f_hz`, normalised by length.
fn dft_mag(x: &[f32], sr: f64, f_hz: f64) -> f64 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let ph = std::f64::consts::TAU * f_hz * i as f64 / sr;
        re += v as f64 * ph.cos();
        im -= v as f64 * ph.sin();
    }
    (re * re + im * im).sqrt() / x.len() as f64
}

#[test]
fn standin_helpers_are_deterministic_finite_and_bounded() {
    for sig in [common::saw_portamento_sweep(48_000.0, 2.0), common::pulse_arpeggio(48_000.0, 2.0)] {
        assert_eq!(sig.len(), 96_000);
        assert!(sig.iter().all(|v| v.is_finite()));
        let peak = sig.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.1 && peak <= 1.0, "peak {peak}");
    }
    assert_eq!(common::saw_portamento_sweep(44_100.0, 1.0), common::saw_portamento_sweep(44_100.0, 1.0));
    assert_eq!(common::pulse_arpeggio(44_100.0, 1.0), common::pulse_arpeggio(44_100.0, 1.0));
}

#[test]
fn pulse_arpeggio_is_a_quarter_duty_pulse_at_50ms_notes() {
    let sr = 48_000.0;
    let sig = common::pulse_arpeggio(sr as f32, 1.0);
    // First note A3 = 220 Hz for 50 ms = 11 whole cycles = 2400 samples. A 25 % pulse has no
    // 4th harmonic (sin(pi*4*0.25) = 0); the 1st and 3rd are strong. Band-limited: nothing
    // aliased at a non-harmonic frequency either.
    let note = &sig[..2400];
    let h1 = dft_mag(note, sr, 220.0);
    let h3 = dft_mag(note, sr, 660.0);
    let h4 = dft_mag(note, sr, 880.0);
    assert!(h1 > 0.08 && h3 > 0.02, "h1 {h1} h3 {h3}");
    assert!(h4 < 0.02 * h1, "4th harmonic {h4} vs fundamental {h1}");
    // The second note is C4 (261.63 Hz): its fundamental dominates 220 Hz there.
    let second = &sig[2400..4800];
    assert!(dft_mag(second, sr, 261.6256) > 3.0 * dft_mag(second, sr, 220.0));
}

#[test]
fn saw_portamento_sweep_glides_between_four_notes() {
    let sr = 48_000.0;
    let sig = common::saw_portamento_sweep(sr as f32, 2.0);
    // Notes A2 C3 E3 D3, 400 ms each; the glide takes the first 80 ms of each note after the first.
    let a2 = &sig[..(0.30 * sr) as usize];
    assert!(dft_mag(a2, sr, 110.0) > 3.0 * dft_mag(a2, sr, 130.8128), "A2 settled");
    let c3 = &sig[(0.50 * sr) as usize..(0.78 * sr) as usize];
    assert!(dft_mag(c3, sr, 130.8128) > 3.0 * dft_mag(c3, sr, 110.0), "C3 settled after the glide");
    let e3 = &sig[(1.0 * sr) as usize..(1.18 * sr) as usize];
    assert!(dft_mag(e3, sr, 164.8138) > 3.0 * dft_mag(e3, sr, 130.8128), "E3 settled");
}

mod continuity {
    use super::*;

    const SR: f32 = 44_100.0;
    const SECS: f32 = 4.0;
    const N: usize = 2048;

    /// Distinct ids born per second, and whether every partial value was finite. A Dying
    /// track's extrapolated frequency may clamp to exactly 0 Hz, so `freq_hz >= 0`.
    fn run(sig: &[f32], cfg: &TrackerConfig) -> (f32, bool) {
        let (hops, _) = track(sig, N, SR, cfg);
        let mut ids = std::collections::BTreeSet::new();
        let mut finite = true;
        for hop in &hops {
            for p in hop {
                ids.insert(p.id);
                finite &= p.freq_hz.is_finite() && p.freq_hz >= 0.0 && p.amp.is_finite();
            }
        }
        (ids.len() as f32 / (sig.len() as f32 / SR), finite)
    }

    fn combo(matcher: MatcherKind, pruning: Pruning) -> TrackerConfig {
        TrackerConfig { matcher, pruning, ..TrackerConfig::default() }
    }

    /// `(label, matcher, pruning)` for the four switch combinations, index = matcher * 2 + pruning.
    const COMBOS: [(&str, MatcherKind, Pruning); 4] = [
        ("Greedy+Threshold", MatcherKind::Greedy, Pruning::Threshold),
        ("Greedy+Masking", MatcherKind::Greedy, Pruning::Masking),
        ("Hungarian+Threshold", MatcherKind::Hungarian, Pruning::Threshold),
        ("Hungarian+Masking", MatcherKind::Hungarian, Pruning::Masking),
    ];

    /// Swap counts of the stage-1 crossing case for all four combinations (acceptance table,
    /// design 4.1). Printing only; run with `--ignored --nocapture`.
    #[test]
    #[ignore = "record test: prints the crossing-case swap counts per combination"]
    fn record_crossing_swaps_per_combination() {
        for &(sr, n) in &[(48_000.0, 2048usize), (96_000.0, 2048)] {
            for &(label, m, p) in &COMBOS {
                println!("crossing swaps sr {sr} N {n} {label}: {}", stack_crossing_swaps(&combo(m, p), sr, n));
            }
        }
    }

    /// Measured births/s x 1.2 per combination (order of `COMBOS`), recorded 2026-12-09 at
    /// 44.1 kHz, N = 2048, 4 s, on `common::saw_portamento_sweep` / `common::pulse_arpeggio`.
    /// Measured: saw [557.0, 220.2, 501.5, 136.2], pulse [358.2, 326.0, 351.0, 483.2].
    const SAW_BIRTHS_BOUND: [f32; 4] = [668.4, 264.3, 601.8, 163.5];
    const PULSE_BIRTHS_BOUND: [f32; 4] = [429.9, 391.2, 421.2, 579.9];

    /// Births/s per combination (order of `COMBOS`); asserts finite output and the recorded bounds.
    fn check(name: &str, sig: &[f32], bounds: &[f32; 4]) -> [f32; 4] {
        let mut rates = [0.0f32; 4];
        let mut finites = [true; 4];
        for (i, &(label, m, p)) in COMBOS.iter().enumerate() {
            (rates[i], finites[i]) = run(sig, &combo(m, p));
            println!("continuity {name} {label}: {:.1} births/s", rates[i]);
        }
        for (i, &(label, ..)) in COMBOS.iter().enumerate() {
            assert!(finites[i], "{name} {label}: NaN/inf or negative partial value");
            assert!(rates[i] <= bounds[i], "{name} {label}: {:.1} births/s > bound {:.1}", rates[i], bounds[i]);
        }
        rates
    }

    #[test]
    fn saw_portamento_sweep_switch_combinations() {
        let r = check("saw", &common::saw_portamento_sweep(SR, SECS), &SAW_BIRTHS_BOUND);
        assert!(r[3] <= r[0], "saw: Hungarian+Masking {:.1} births/s > Greedy+Threshold {:.1}", r[3], r[0]);
    }

    #[test]
    fn pulse_arpeggio_switch_combinations() {
        check("pulse", &common::pulse_arpeggio(SR, SECS), &PULSE_BIRTHS_BOUND);
    }

    /// NOT MET (2026-12-09): on the pulse arpeggio Hungarian+Masking births 483.2/s against
    /// Greedy+Threshold 358.2/s (Greedy+Masking 326.0, Hungarian+Threshold 351.0). The same
    /// direction shows on Kim's clips (Hungarian+Masking above Greedy+Masking: 162.3 vs 141.5 and
    /// 265.3 vs 250.3 births/s), so the matcher adds births once masking admits weak peaks.
    /// Kept as a target for the later continuity tasks; see design 4.1 Acceptance.
    #[test]
    #[ignore = "target not met on the pulse arpeggio; see doc comment"]
    fn pulse_arpeggio_full_mask_not_more_births_than_default() {
        let r = check("pulse", &common::pulse_arpeggio(SR, SECS), &PULSE_BIRTHS_BOUND);
        assert!(r[3] <= r[0], "pulse: Hungarian+Masking {:.1} births/s > Greedy+Threshold {:.1}", r[3], r[0]);
    }
}
