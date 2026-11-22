// tests/stft_roundtrip.rs
// Verifies that identity processing through the STFT → ISTFT pipeline
// preserves a sine wave with max error < 1e-3.

use approx::assert_abs_diff_eq;

#[test]
fn sine_roundtrip_identity() {
    use spectral_forge::dsp::pipeline::process_block_for_test;

    let sample_rate = 44100.0f32;
    let freq = 440.0f32;
    let n_samples = 8192usize;

    let input: Vec<f32> = (0..n_samples)
        .map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / sample_rate).sin())
        .collect();

    let output = process_block_for_test(&input, sample_rate);

    // Skip first FFT_SIZE samples (pipeline latency)
    let latency = spectral_forge::dsp::pipeline::FFT_SIZE;
    for i in latency..n_samples {
        assert_abs_diff_eq!(
            output[i], input[i - latency],
            epsilon = 1e-3,
        );
    }
}

/// The analysis/synthesis window must be the *periodic* Hann (denominator N,
/// not N-1). Only periodic Hann² sums to an exact constant (1.5) at 4× overlap;
/// symmetric Hann leaves −75 dB (N=512) … −105 dB (N=16384) of hop-rate ripple,
/// which caps every downstream resynthesis/reverb error budget.
#[test]
fn hann_squared_ola_is_exactly_constant_at_4x() {
    use spectral_forge::dsp::utils::hann_periodic;
    for &n in &[512usize, 1024, 2048, 4096, 8192, 16384] {
        let w = hann_periodic(n);
        assert_eq!(w.len(), n);
        let hop = n / 4;
        for t in 0..hop {
            let s: f32 = (0..4).map(|k| w[t + k * hop] * w[t + k * hop]).sum();
            assert!((s - 1.5).abs() < 1e-6, "N={n} t={t}: Hann² OLA sum {s} ≠ 1.5");
        }
    }
}

/// Steady-state identity round-trip must be limited by f32 FFT noise, not by
/// window ripple. Symmetric Hann at N=2048 gives ~4e-5 relative ripple.
#[test]
fn sine_roundtrip_identity_is_ripple_free() {
    use spectral_forge::dsp::pipeline::{process_block_for_test, FFT_SIZE};
    let sr = 48000.0f32;
    let n_samples = 16384usize;
    let input: Vec<f32> = (0..n_samples)
        .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 997.0 * i as f32 / sr).sin())
        .collect();
    let output = process_block_for_test(&input, sr);
    let mut max_err = 0.0f32;
    // Skip latency + one extra frame of OLA ramp-up; stop before the tail.
    for i in (2 * FFT_SIZE)..(n_samples - FFT_SIZE) {
        max_err = max_err.max((output[i] - input[i - FFT_SIZE]).abs());
    }
    assert!(max_err < 5e-6, "max round-trip error {max_err:e} (expect f32 noise floor)");
}
