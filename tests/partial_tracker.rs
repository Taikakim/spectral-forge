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
