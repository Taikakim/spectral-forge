//! Contrast THRESHOLD bypass + mode + scalars regression suite.
use spectral_forge::dsp::engines::spectral_contrast::SpectralContrastEngine;
use spectral_forge::dsp::engines::{BinParams, SpectralEngine};
use num_complex::Complex;

#[test]
fn contrast_threshold_bins_below_floor_bypass() {
    let mut engine = SpectralContrastEngine::new();
    engine.reset(48_000.0, 1024);
    let n = 513;

    // bin[0..256] sit at -60 dBFS, bin[256..] sit at 0 dBFS.
    // THRESHOLD set to -40 dBFS: bins below it should bypass, above should be processed.
    let mut bins: Vec<Complex<f32>> = (0..n)
        .map(|k| if k < 256 { Complex::new(1e-3, 0.0) } else { Complex::new(1.0, 0.0) })
        .collect();
    let original: Vec<Complex<f32>> = bins.clone();
    let threshold: Vec<f32> = vec![-40.0; n];
    let ratio:     Vec<f32> = vec![5.0; n];
    let attack:    Vec<f32> = vec![10.0; n];
    let release:   Vec<f32> = vec![100.0; n];
    let knee:      Vec<f32> = vec![0.0; n];
    let makeup:    Vec<f32> = vec![0.0; n];
    let mix:       Vec<f32> = vec![1.0; n];
    let mut suppression: Vec<f32> = vec![0.0; n];

    let params = BinParams {
        threshold_db: &threshold, ratio: &ratio, attack_ms: &attack, release_ms: &release,
        knee_db: &knee, makeup_db: &makeup, mix: &mix, smoothing_semitones: 1.0,
        sensitivity: 1.0, auto_makeup: false,
        peaks: None, plpv_dynamics_enabled: false,
    };
    engine.process_bins(&mut bins, None, &params, 48_000.0, &mut suppression);

    // Bins below threshold (k < 256) must be untouched.
    for k in 0..256 {
        assert!((bins[k].re - original[k].re).abs() < 1e-6,
            "bin {k}: expected unchanged (below threshold), got {:?}", bins[k]);
    }

    // Above-threshold bins MUST be processed (not just the below-threshold bins
    // bypassed). With ratio=5.0 and mix=1.0, bins at 0 dBFS should differ
    // measurably from input. This catches an inverted-condition regression
    // where bypass would erroneously apply to the wrong half.
    let mut at_least_one_changed = false;
    for k in 256..n {
        if (bins[k].re - original[k].re).abs() > 0.01 {
            at_least_one_changed = true;
            break;
        }
    }
    assert!(at_least_one_changed,
        "above-threshold bins should be processed; if NONE changed, bypass was applied to wrong half");
}

#[test]
fn contrast_temporal_converges_to_unity_on_steady_input() {
    // Temporal mode: each bin compared against its own long-running mean.
    // After enough blocks for the time-constant to converge, current = mean
    // → zero deviation → unity gain. Output magnitudes should match input
    // magnitudes (within tolerance).
    let mut engine = SpectralContrastEngine::new();
    engine.reset(48_000.0, 1024);
    let n = 513;

    let attack:  Vec<f32> = vec![10.0;  n];
    let release: Vec<f32> = vec![100.0; n];
    let knee:    Vec<f32> = vec![0.0;   n];
    let makeup:  Vec<f32> = vec![0.0;   n];
    let mix:     Vec<f32> = vec![1.0;   n];
    let thresh:  Vec<f32> = vec![-200.0; n];  // bypass disabled
    let ratio:   Vec<f32> = vec![5.0;   n];   // strong expand

    let original_input: Vec<Complex<f32>> = (0..n).map(|k| {
        if k == 200 { Complex::new(1.0, 0.0) } else { Complex::new(0.1, 0.0) }
    }).collect();

    let mut suppression: Vec<f32> = vec![0.0; n];
    let mut output_after = original_input.clone();

    for _ in 0..500 {
        let mut bins = original_input.clone();
        let params = BinParams {
            threshold_db: &thresh, ratio: &ratio, attack_ms: &attack, release_ms: &release,
            knee_db: &knee, makeup_db: &makeup, mix: &mix, smoothing_semitones: 1.0,
            sensitivity: 1.0, auto_makeup: false,
            peaks: None, plpv_dynamics_enabled: false,
        };
        engine.process_bins_temporal(&mut bins, &params, 48_000.0, 1.0, &mut suppression);
        output_after = bins;
    }

    for k in 0..n {
        let in_mag  = original_input[k].norm();
        let out_mag = output_after[k].norm();
        assert!((out_mag - in_mag).abs() < 0.05,
            "bin {k}: in={in_mag:.4} out={out_mag:.4} (Temporal should converge to unity gain)");
    }
}

#[test]
#[cfg(feature = "probe")]
fn contrast_scalars_round_trip_through_fx_matrix() {
    use spectral_forge::dsp::fx_matrix::FxMatrix;
    use spectral_forge::dsp::modules::ModuleType;
    use spectral_forge::dsp::modules::contrast::ContrastScalars;

    let mut fxm = FxMatrix::new(48_000.0, 1024, &[
        ModuleType::Contrast, ModuleType::Empty, ModuleType::Empty,
        ModuleType::Empty,   ModuleType::Empty, ModuleType::Empty,
        ModuleType::Empty,   ModuleType::Empty, ModuleType::Empty,
    ]);

    let custom = ContrastScalars {
        mean_window_st: 6.0,
        tilt_slope_db_per_oct: -3.0,
        gr_smoothing_st: 4.0,
    };
    let mut arr = [ContrastScalars::safe_default(); 9];
    arr[0] = custom;

    fxm.set_contrast_scalars(&arr);
    let read_back = fxm.test_contrast_scalars(0).expect("slot 0 should hold Contrast");
    assert!((read_back.mean_window_st - 6.0).abs() < 1e-6);
    assert!((read_back.tilt_slope_db_per_oct - (-3.0)).abs() < 1e-6);
    assert!((read_back.gr_smoothing_st - 4.0).abs() < 1e-6);
}

/// Tilt's level match is one broadband offset per hop, so a kick must not duck the hats and the
/// rest of the top end: above 4 kHz each hop stays within 3 dB of the same material without kicks.
#[test]
fn tilt_level_match_does_not_duck_the_top_end_on_a_kick() {
    const N: usize = 2048;
    const HOP: usize = N / 4;
    const SR: f32 = 48_000.0;
    const BINS: usize = N / 2 + 1;

    // Saw chord and noise bed with a hat every 0.25 s; `kick` adds a kick every 0.5 s.
    let signal = |kick: bool| -> Vec<f32> {
        let mut rng = 0x1234_5678u32;
        (0..SR as usize * 2)
            .map(|i| {
                let t = i as f32 / SR;
                let mut s = 0.0f32;
                for f in [130.81f32, 164.81, 196.0, 261.63] {
                    for h in 1..=40 {
                        s += (std::f32::consts::TAU * f * h as f32 * t).sin() / h as f32;
                    }
                }
                rng ^= rng << 13; rng ^= rng >> 17; rng ^= rng << 5;
                let noise = rng as f32 / u32::MAX as f32 - 0.5;
                let hat = noise * (-(t % 0.25) * 60.0).exp() * 1.5;
                let mut v = s * 0.25 + noise * 0.3 + hat;
                if kick {
                    let kt = t % 0.5;
                    v += (-kt * 30.0).exp()
                        * (std::f32::consts::TAU * (50.0 + 80.0 * (-kt * 40.0).exp()) * kt).sin()
                        * 3.0;
                }
                v * 0.088
            })
            .collect()
    };

    // Per-hop output energy above 4 kHz.
    let fft = realfft::RealFftPlanner::<f32>::new().plan_fft_forward(N);
    let top = |x: &[f32]| -> Vec<f32> {
        let mut engine = SpectralContrastEngine::new();
        engine.reset(SR, N);
        let (threshold, ratio, attack) = (vec![-20.0f32; BINS], vec![2.0f32; BINS], vec![10.0f32; BINS]);
        let (release, knee, zero, mix) =
            (vec![100.0f32; BINS], vec![6.0f32; BINS], vec![0.0f32; BINS], vec![1.0f32; BINS]);
        let params = BinParams {
            threshold_db: &threshold, ratio: &ratio, attack_ms: &attack, release_ms: &release,
            knee_db: &knee, makeup_db: &zero, mix: &mix,
            sensitivity: 0.0, auto_makeup: false, smoothing_semitones: 0.5,
            peaks: None, plpv_dynamics_enabled: false,
        };
        let mut supp = vec![0.0f32; BINS];
        let lo = (4_000.0 * N as f32 / SR) as usize;
        let mut out = Vec::new();
        for start in (0..x.len() - N).step_by(HOP) {
            let mut frame: Vec<f32> = (0..N)
                .map(|i| {
                    let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos();
                    x[start + i] * w
                })
                .collect();
            let mut bins = fft.make_output_vec();
            fft.process(&mut frame, &mut bins).unwrap();
            engine.process_bins_tilt(&mut bins, &params, N, SR, 0.0, 1.0, &mut supp);
            out.push(bins[lo..].iter().map(|c| c.norm_sqr()).sum());
        }
        out
    };

    let without = top(&signal(false));
    let with = top(&signal(true));
    let worst = without.iter().zip(&with)
        .map(|(a, b)| 10.0 * (b / a).log10())
        .fold(0.0f32, |w, d| if d.abs() > w.abs() { d } else { w });
    eprintln!("Tilt top end, kick vs no kick: worst hop {worst:.2} dB");
    assert!(worst.abs() <= 3.0, "a kick moves the top end by {worst:.1} dB");
}
