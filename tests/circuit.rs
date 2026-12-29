use spectral_forge::dsp::modules::{module_spec, ModuleContext, ModuleType};

/// Raw bin magnitude of one reference amplitude at FFT 2048 (`unit_mag` in circuit.rs: a sine of
/// 0.01 full scale peaks at 0.01 * 2048 / 4). Knee, Top Rail, Deadzone and Drive are in these units.
const UNIT: f32 = 0.01 * 2048.0 / 4.0;

fn circuit_test_ctx(num_bins: usize) -> ModuleContext<'static> {
    ModuleContext::new(
        48_000.0, 2048, num_bins,
        10.0, 100.0, 1.0,
        0.5, false, false,
    )
}

#[test]
fn circuit_slew_distortion_caps_rate_of_change_and_scrambles_phase() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{StereoLink, FxChannelTarget};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::SlewDistortion);

    let num_bins = 1025;
    // Strong rate cap: thresh=0.1 means max delta-mag per hop = 0.1*(0.5+0.5*1.0)=0.1
    let amount  = vec![2.0_f32; num_bins];
    let thresh  = vec![0.1_f32; num_bins]; // rate cap = 0.1 per hop
    let spread  = vec![0.0_f32; num_bins]; // unused
    let release = vec![1.0_f32; num_bins]; // scramble_gain = 0.5
    let mix     = vec![2.0_f32; num_bins]; // full wet
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    // Hop 1: settle prev_mag = 0 baseline.
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);

    // Hop 2: introduce a large transient at bin 100.
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    bins[100] = Complex::new(2.0, 0.0); // sudden jump from 0 to 2.0
    let phase_in = bins[100].arg();
    module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);

    let after_mag = bins[100].norm();
    let after_phase = bins[100].arg();
    // Magnitude should be capped exactly at allowed = rate_cap * (0.5 + 0.5*amount)
    //                                              = 0.1   * (0.5 + 0.5*1.0) = 0.1.
    // With prev=0 and a +2.0 jump, capped_mag = 0 + 1.0 * 0.1 = 0.1.
    assert!((after_mag - 0.1).abs() < 1e-4,
            "mag should be slew-capped to ~0.1 (got {})", after_mag);
    // Phase should differ from input phase (scramble from excess slew).
    let phase_diff = (after_phase - phase_in).abs();
    assert!(phase_diff > 0.01, "phase should be scrambled by excess slew (diff={})", phase_diff);
}

#[test]
fn circuit_slew_distortion_writes_bin_physics_slew() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::dsp::bin_physics::BinPhysics;
    use spectral_forge::params::{StereoLink, FxChannelTarget};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::SlewDistortion);

    let num_bins = 1025;
    let amount  = vec![1.0_f32; num_bins];
    let thresh  = vec![0.5_f32; num_bins]; // rate cap = 0.5
    let spread  = vec![0.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    let mut bins: Vec<Complex<f32>> = vec![Complex::new(1.0, 0.0); num_bins];
    let mut physics = BinPhysics::new();

    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression,
                   Some(&mut physics), &ctx);

    // The kernel writes thresh_c[k].clamp(0.001, 4.0) into slew[k].
    // With thresh=0.5, all slew[k] in [0..num_bins] should be ~0.5.
    for k in 0..num_bins {
        let s = physics.slew[k];
        assert!(s > 0.0, "slew[{}] should be non-zero after writeback (got {})", k, s);
        assert!((s - 0.5).abs() < 0.01, "slew[{}] should be ~0.5 (got {})", k, s);
    }
}

#[test]
fn circuit_bias_fuzz_clips_against_top_rail() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{StereoLink, FxChannelTarget};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::BiasFuzz);

    let num_bins = 1025;
    // AMOUNT=2 (max clip), THRESHOLD=1.0 (top rail = 1 reference amplitude), SPREAD=0,
    // RELEASE=0.1 (fast bias env), MIX=2.
    let amount  = vec![2.0_f32; num_bins];
    let thresh  = vec![1.0_f32; num_bins];
    let spread  = vec![0.0_f32; num_bins];
    let release = vec![0.1_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    // Sustained input, loud even bins (2 reference amplitudes) among quiet odd bins (0.4):
    // builds the bias envelope and clips the loud bins toward the rail.
    let (loud, quiet) = (2.0 * UNIT, 0.4 * UNIT);
    let fill = |bins: &mut Vec<Complex<f32>>| {
        for (k, b) in bins.iter_mut().enumerate() {
            *b = Complex::new(if k % 2 == 0 { loud } else { quiet }, 0.0);
        }
    };
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    // 400 hops: the make-up gain rises toward the energy ratio over about 0.3 s.
    for _ in 0..400 {
        fill(&mut bins);
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }

    // The loud/quiet ratio is squeezed (5:1 in, under 3.5:1 out) ...
    let ratio = bins[100].norm() / bins[101].norm();
    assert!(ratio < 3.5, "loud bins should be clipped toward the quiet ones (ratio {})", ratio);
    assert!(bins[100].norm() > bins[101].norm(), "clipping must not invert the order");
    // ... and the make-up gain keeps the frame's energy, so it is colour, not a level drop.
    let e_in  = (num_bins as f32 / 2.0) * (loud * loud + quiet * quiet);
    let e_out: f32 = bins.iter().map(|b| b.norm_sqr()).sum();
    assert!((e_out / e_in - 1.0).abs() < 0.1, "energy should be matched (out/in = {})", e_out / e_in);
    let probe = module.probe_state(0);
    assert!(probe.bias_lp_avg > 0.1, "bias env should build (got {})", probe.bias_lp_avg);
}

#[test]
fn circuit_module_spec_present() {
    let spec = module_spec(ModuleType::Circuit);
    assert_eq!(spec.display_name, "Circuit");
    assert_eq!(spec.num_curves, 5);
    assert_eq!(spec.curve_labels.len(), 5);
    assert_eq!(spec.curve_labels, &["Amount", "Threshold", "Spread", "Release", "Mix"]);
    assert!(!spec.supports_sidechain, "Circuit v1 has no sidechain modes");
    assert!(!spec.wants_sidechain);
}

#[test]
fn circuit_module_constructs_and_passes_through() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::{create_module, ModuleContext, ModuleType};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = create_module(ModuleType::Circuit, 48_000.0, 2048);
    assert_eq!(module.module_type(), ModuleType::Circuit);
    assert_eq!(module.num_curves(), 5);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> =
        (0..num_bins).map(|k| Complex::new((k as f32 * 0.01).sin(), 0.0)).collect();
    let dry: Vec<Complex<f32>> = bins.clone();

    // AMOUNT=0, THRESH=1, SPREAD=1, RELEASE=1, MIX=0 → passthrough.
    let zeros = vec![0.0_f32; num_bins];
    let neutral = vec![1.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&zeros, &neutral, &neutral, &neutral, &zeros];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(
        48_000.0, 2048, num_bins,
        10.0, 100.0, 1.0,
        0.5, false, false,
    );

    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression, None, &ctx);

    for k in 0..num_bins {
        let diff = (bins[k] - dry[k]).norm();
        assert!(diff < 1e-5, "bin {} drifted by {}", k, diff);
    }
    for s in &suppression {
        assert!(s.is_finite() && *s >= 0.0);
    }
}

#[test]
fn circuit_mode_dispatch_via_trait_setter() {
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::SpectralModule;

    let mut m = CircuitModule::new();
    assert_eq!(m.current_mode(), CircuitMode::CrossoverDistortion);

    // Trait setter must update the operating mode.
    m.set_circuit_mode(CircuitMode::BbdBins);
    assert_eq!(m.current_mode(), CircuitMode::BbdBins);

    m.set_circuit_mode(CircuitMode::SpectralSchmitt);
    assert_eq!(m.current_mode(), CircuitMode::SpectralSchmitt);
}

#[test]
fn circuit_mode_default_is_crossover_distortion() {
    use spectral_forge::dsp::modules::circuit::CircuitMode;
    assert_eq!(CircuitMode::default(), CircuitMode::CrossoverDistortion);
}

#[test]
fn circuit_set_mode_round_trip() {
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    let mut m = CircuitModule::new();
    assert_eq!(m.current_mode(), CircuitMode::CrossoverDistortion);
    m.set_mode(CircuitMode::BbdBins);
    assert_eq!(m.current_mode(), CircuitMode::BbdBins);
    m.set_mode(CircuitMode::SpectralSchmitt);
    assert_eq!(m.current_mode(), CircuitMode::SpectralSchmitt);
}

#[test]
fn circuit_bbd_delays_and_lowpasses() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(CircuitMode::BbdBins);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    bins[100] = Complex::new(4.0, 0.0); // single-bin impulse

    // AMOUNT=2 (max stage-3 gain), THRESHOLD=1 (mild dither), SPREAD=1 (neutral),
    // RELEASE=1 (mid LP), MIX=2 (full wet)
    let amount = vec![2.0_f32; num_bins];
    let thresh = vec![1.0_f32; num_bins];
    let spread = vec![1.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(
        48_000.0, 2048, num_bins,
        10.0, 100.0, 1.0,
        0.5, false, false,
    );

    // Hop 1: input enters stage 0; output (stage 3) is still small.
    module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    let after_hop_1 = bins[100].norm();
    assert!(after_hop_1 < 4.0, "BBD must delay (bin 100 still at {} after hop 1)", after_hop_1);

    // Drive zero-input hops so the previously-injected energy propagates through stages.
    for _ in 0..4 {
        for b in bins.iter_mut() { *b = Complex::new(0.0, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }
    let final_mag = bins[100].norm();
    assert!(final_mag > 0.05, "BBD did not propagate signal through stages (final={})", final_mag);

    for b in &bins {
        assert!(b.norm().is_finite() && b.norm() < 100.0);
    }
}

#[test]
fn circuit_schmitt_hysteresis_latches_above_threshold() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(CircuitMode::SpectralSchmitt);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    bins[100] = Complex::new(2.0, 0.0); // above on-threshold (high = 1.0)
    bins[101] = Complex::new(0.05, 0.0); // far below off-threshold

    // AMOUNT=2 (full attenuation when OFF), THRESHOLD=1 (high=1.0), SPREAD=1 (neutral),
    // RELEASE=1 (gap=0.5 → low=0.5), MIX=2 (full wet).
    let amount = vec![2.0_f32; num_bins];
    let thresh = vec![1.0_f32; num_bins];
    let spread = vec![1.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(
        48_000.0, 2048, num_bins,
        10.0, 100.0, 1.0,
        0.5, false, false,
    );

    module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);

    assert!((bins[100].norm() - 2.0).abs() < 0.1, "bin 100 should latch ON (got {})", bins[100].norm());
    assert!(bins[101].norm() < 0.04, "bin 101 should latch OFF (got {})", bins[101].norm());

    // Drop bin 100 to 0.6 — inside hysteresis band [0.5, 1.0]. Should hold ON.
    bins[100] = Complex::new(0.6, 0.0);
    module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    assert!(bins[100].norm() > 0.5, "bin 100 should hold ON in hysteresis band (got {})", bins[100].norm());

    // Drop bin 100 to 0.3 — below low (0.5). Should latch OFF.
    bins[100] = Complex::new(0.3, 0.0);
    module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    assert!(bins[100].norm() < 0.1, "bin 100 should latch OFF after falling below low (got {})", bins[100].norm());
}

#[test]
fn circuit_crossover_smooth_deadzone() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(CircuitMode::CrossoverDistortion);

    let num_bins = 1025;
    // The deadzone is 6 % of the frame level at AMOUNT = 100 % (level = sqrt(E / 1.5), the sine
    // peak the frame's energy corresponds to). First hop: the level follower and the make-up gain
    // start at the frame's own values.
    let loud = 100.0 * UNIT;
    let frame = |bins: &mut Vec<Complex<f32>>, dz: f32| {
        bins[10]  = Complex::new(0.5 * dz, 0.0);  // well below the deadzone
        bins[50]  = Complex::new(1.5 * dz, 0.0);  // just above dz (50% above)
        bins[100] = Complex::new(loud, 0.0);      // well above dz
    };
    // Solve dz = 0.06 * sqrt(E / 1.5) for the frame above (E depends on dz through the two small bins).
    let mut dz = 0.06 * (loud * loud / 1.5).sqrt();
    for _ in 0..5 {
        let e = loud * loud + (0.5 * dz).powi(2) + (1.5 * dz).powi(2);
        dz = 0.06 * (e / 1.5).sqrt();
    }
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    frame(&mut bins, dz);
    let e_in: f32 = bins.iter().map(|b| b.norm_sqr()).sum();

    // AMOUNT=1, MIX=2 → full wet. THRESH/SPREAD/RELEASE unused.
    let amount = vec![1.0_f32; num_bins];
    let thresh = vec![1.0_f32; num_bins];
    let spread = vec![1.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(
        48_000.0, 2048, num_bins,
        10.0, 100.0, 1.0,
        0.5, false, false,
    );

    module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);

    assert!(bins[10].norm() < 0.005 * dz, "bin 10 should be deadzoned (got {})", bins[10].norm());
    assert!(bins[50].norm() > 0.0 && bins[50].norm() < 0.5 * dz,
        "bin 50 should re-emerge gently (got {})", bins[50].norm());
    assert!(bins[100].norm() > 0.9 * loud, "bin 100 should pass mostly through (got {})", bins[100].norm());

    // C¹ check: at mag=1.5 dz → (0.5 dz)^2 / (1.5 dz) = dz / 6; the loud bin gives (M - dz)^2 / M.
    // The make-up gain scales both alike, so the ratio of the two is exact.
    let expected_ratio = (dz / 6.0) / ((loud - dz).powi(2) / loud);
    let ratio = bins[50].norm() / bins[100].norm();
    assert!((ratio - expected_ratio).abs() < 0.01 * expected_ratio,
        "bin 50 / bin 100 = {} not within tolerance of {}", ratio, expected_ratio);

    // After the make-up gain has settled (rise time 0.3 s) it keeps the frame's energy.
    for _ in 0..400 {
        frame(&mut bins, dz);
        bins[100] = Complex::new(loud, 0.0);
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }
    let e_out: f32 = bins.iter().map(|b| b.norm_sqr()).sum();
    assert!((e_out / e_in - 1.0).abs() < 0.05, "energy out {} vs in {}", e_out, e_in);
}

#[test]
fn circuit_finite_bounded_all_modes_dual_channel() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let num_bins = 1025;

    for mode in [
        CircuitMode::CrossoverDistortion,
        CircuitMode::SpectralSchmitt,
        CircuitMode::BbdBins,
        CircuitMode::Vactrol,
        CircuitMode::TransformerSaturation,
        CircuitMode::PowerSag,
        CircuitMode::ComponentDrift,
        CircuitMode::PcbCrosstalk,
        CircuitMode::SlewDistortion,
        CircuitMode::BiasFuzz,
    ] {
        let mut module = CircuitModule::new();
        module.reset(48_000.0, 2048);
        module.set_mode(mode);

        let mut bins_l: Vec<Complex<f32>> = (0..num_bins).map(|k|
            Complex::new(((k as f32 * 0.07).sin() + 0.1).abs(),
                         (k as f32 * 0.11).cos() * 0.5)
        ).collect();
        let mut bins_r: Vec<Complex<f32>> = bins_l.iter().map(|b| b * 0.6).collect();

        let initial_l = bins_l.clone();
        let initial_r = bins_r.clone();

        let amount = vec![1.5_f32; num_bins];
        let mid = vec![1.0_f32; num_bins];
        let mix = vec![1.0_f32; num_bins];
        // [AMOUNT, THRESH, SPREAD, RELEASE, MIX]
        let curves: Vec<&[f32]> = vec![&amount, &mid, &mid, &mid, &mix];

        let mut suppression = vec![0.0_f32; num_bins];
        let ctx = ModuleContext::new(
            48_000.0, 2048, num_bins,
            10.0, 100.0, 1.0,
            0.5, false, false,
        );

        for hop in 0..200 {
            bins_l.copy_from_slice(&initial_l);
            bins_r.copy_from_slice(&initial_r);
            for ch in 0..2 {
                let bins = if ch == 0 { &mut bins_l } else { &mut bins_r };
                module.process(ch, StereoLink::Independent, FxChannelTarget::All,
                               bins, None, &curves, &mut suppression, None, &ctx);
                for (i, b) in bins.iter().enumerate() {
                    assert!(b.norm().is_finite(),
                        "mode={:?} hop={} ch={} bin={} norm={}",
                        mode, hop, ch, i, b.norm());
                    assert!(b.norm() < 1e6,
                        "runaway: mode={:?} hop={} ch={} bin={} norm={}",
                        mode, hop, ch, i, b.norm());
                }
                for (i, s) in suppression.iter().enumerate() {
                    assert!(s.is_finite() && *s >= 0.0,
                        "suppression: mode={:?} hop={} ch={} bin={} val={}",
                        mode, hop, ch, i, s);
                }
            }
        }
    }
}

#[test]
fn circuit_vactrol_smooths_flux_input_with_release_envelope() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::Vactrol);

    let num_bins = 1025;
    // 3 reference amplitudes: a strong bin that fully charges the cell.
    let level = 3.0 * UNIT;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(level, 0.0); num_bins];

    let amount  = vec![1.0_f32; num_bins];
    let thresh  = vec![1.0_f32; num_bins];
    let spread  = vec![0.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins]; // full wet
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    // Hop 1: vactrol caps empty → strong attenuation.
    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression, None, &ctx);
    let first_hop_mag = bins[100].norm();
    assert!(first_hop_mag < 0.5 * level, "first hop should be attenuated by empty cap (got {})", first_hop_mag);

    // 200 hops: caps charge → output approaches input.
    for _ in 0..200 {
        for b in bins.iter_mut() { *b = Complex::new(level, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All,
                       &mut bins, None, &curves, &mut suppression, None, &ctx);
    }
    let charged_mag = bins[100].norm();
    assert!(charged_mag > 0.7 * level, "after charge, output should approach input (got {})", charged_mag);

    // Drop input to zero: slow cap should still hold charge.
    for b in bins.iter_mut() { *b = Complex::new(0.0, 0.0); }
    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression, None, &ctx);
    #[cfg(any(test, feature = "probe"))]
    {
        let probe = module.probe_state(0);
        assert!(probe.vactrol_slow_avg > 0.1, "slow cap should still hold charge (got {})", probe.vactrol_slow_avg);
    }
}

#[test]
fn circuit_transformer_saturates_high_magnitudes_softly() {
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{FxChannelTarget, StereoLink};
    use num_complex::Complex;

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::TransformerSaturation);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    bins[100] = Complex::new(0.5 * UNIT, 0.0);  // sub-knee
    bins[200] = Complex::new(3.0 * UNIT, 0.0);  // above knee — should saturate

    // AMOUNT=2 (max drive), THRESHOLD=1 (knee at unity), SPREAD=0 (test isolation), RELEASE=1, MIX=2 wet.
    let amount  = vec![2.0_f32; num_bins];
    let thresh  = vec![1.0_f32; num_bins];
    let spread  = vec![0.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    // Several hops to let the magnitude smoother settle, then the make-up gain (rise time 0.3 s,
    // about 28 hops).
    for _ in 0..400 {
        bins[100] = Complex::new(0.5 * UNIT, 0.0);
        bins[200] = Complex::new(3.0 * UNIT, 0.0);
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }

    // The saturator squeezes the 6:1 level difference between the two bins (sub-knee 0.5,
    // above-knee 3.0 reference amplitudes) to under 3:1 ...
    let ratio = bins[200].norm() / bins[100].norm();
    assert!(ratio > 1.0 && ratio < 3.0, "above-knee bin should saturate toward the sub-knee one (ratio {})", ratio);
    // ... and the make-up gain keeps the frame's energy (the two bins carried all of it).
    let e_in = (0.5 * UNIT).powi(2) + (3.0 * UNIT).powi(2);
    let e_out: f32 = bins.iter().map(|b| b.norm_sqr()).sum();
    assert!((e_out / e_in - 1.0).abs() < 0.05, "energy should be matched (out/in = {})", e_out / e_in);
}

#[test]
fn circuit_transformer_spread_leaks_to_neighbours() {
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{FxChannelTarget, StereoLink};
    use num_complex::Complex;

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::TransformerSaturation);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    bins[200] = Complex::new(3.0 * UNIT, 0.0);

    // SPREAD = 2 (full leak), drive on, neighbours start at zero.
    let amount  = vec![2.0_f32; num_bins];
    let thresh  = vec![1.0_f32; num_bins];
    let spread  = vec![2.0_f32; num_bins]; // 1.0 leak strength after clamp/scale
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    // Settle several hops to let the magnitude smoother + spread reach steady state.
    for _ in 0..20 {
        bins[200] = Complex::new(3.0 * UNIT, 0.0);
        bins[199] = Complex::new(0.0, 0.0);
        bins[201] = Complex::new(0.0, 0.0);
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }

    // Neighbours should have *non-zero* magnitude after the leak.
    assert!(bins[199].norm() > 0.05 * UNIT, "bin 199 should receive leak (got {})", bins[199].norm());
    assert!(bins[201].norm() > 0.05 * UNIT, "bin 201 should receive leak (got {})", bins[201].norm());
}

#[test]
fn circuit_power_sag_attenuates_under_high_energy() {
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{StereoLink, FxChannelTarget};
    use num_complex::Complex;

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::PowerSag);

    let num_bins = 1025;

    // AMOUNT=2 (deep sag), THRESHOLD=0.1 (low energy threshold), SPREAD=0, RELEASE=1, MIX=2.
    let amount  = vec![2.0_f32; num_bins];
    let thresh  = vec![0.1_f32; num_bins];
    let spread  = vec![0.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    // High-energy input: every bin at magnitude 2.0.
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(2.0, 0.0); num_bins];
    let initial_total: f32 = bins.iter().map(|b| b.norm()).sum();

    // Settle 100 hops.
    for _ in 0..100 {
        for b in bins.iter_mut() { *b = Complex::new(2.0, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }

    let final_total: f32 = bins.iter().map(|b| b.norm()).sum();
    assert!(final_total < initial_total * 0.95, "sag should attenuate (initial={}, final={})", initial_total, final_total);
    assert!(final_total > initial_total * 0.05, "sag should not zero out (final={})", final_total);
}

#[test]
fn circuit_power_sag_recovers_when_energy_drops() {
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{StereoLink, FxChannelTarget};
    use num_complex::Complex;

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::PowerSag);

    let num_bins = 1025;
    let amount  = vec![2.0_f32; num_bins];
    let thresh  = vec![0.1_f32; num_bins];
    let spread  = vec![0.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];
    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    let mut bins: Vec<Complex<f32>> = vec![Complex::new(2.0, 0.0); num_bins];
    // High-energy ramp-up.
    for _ in 0..50 {
        for b in bins.iter_mut() { *b = Complex::new(2.0, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }
    let probe_high = module.probe_state(0);
    // Now drop energy to silence.
    for _ in 0..200 {
        for b in bins.iter_mut() { *b = Complex::new(0.0, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }
    let probe_low = module.probe_state(0);
    assert!(probe_low.sag_envelope < probe_high.sag_envelope * 0.5,
        "sag envelope should recover (high={}, low={})", probe_high.sag_envelope, probe_low.sag_envelope);
}

#[test]
fn circuit_component_drift_modulates_magnitudes_slowly() {
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{FxChannelTarget, StereoLink};
    use num_complex::Complex;

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::ComponentDrift);

    let num_bins = 1025;
    let amount  = vec![1.0_f32; num_bins]; // default drift depth
    let thresh  = vec![0.0_f32; num_bins];
    let spread  = vec![0.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];
    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    let baseline = 1.0_f32;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(baseline, 0.0); num_bins];

    // With release=1: drift_tau=1.8 s, alpha≈0.006/hop. The per-bin drift is an
    // Ornstein-Uhlenbeck walk with stationary std 0.25 (DRIFT DEPTH 100 %): after 500 hops
    // (several time constants) the mean absolute deviation is about 0.8 × 0.25.
    let mut max_dev = 0.0_f32;
    let mut mean_dev = 0.0_f32;
    for _ in 0..500 {
        for b in bins.iter_mut() { *b = Complex::new(baseline, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
        mean_dev = 0.0;
        for b in &bins {
            let dev = (b.norm() - baseline).abs();
            mean_dev += dev / num_bins as f32;
            if dev > max_dev { max_dev = dev; }
        }
    }
    // ±2 dB wander: audible, but slow and bounded (gain stays within 0..2 whatever the draws).
    assert!(mean_dev > 0.1 && mean_dev < 0.3, "drift should settle near 0.2 (got {})", mean_dev);
    assert!(max_dev > 0.3, "some bins should drift well away (got {})", max_dev);
    assert!(max_dev <= 1.0 + 1e-6, "drift should remain bounded (got {})", max_dev);
}

#[test]
fn circuit_pcb_crosstalk_leaks_to_neighbours() {
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{StereoLink, FxChannelTarget};
    use num_complex::Complex;

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::PcbCrosstalk);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    bins[200] = Complex::new(1.0, 0.0);

    // AMOUNT=2 (full wet contribution), THRESH=0, SPREAD=1.0 (50% leak), RELEASE=0, MIX=2.
    let amount  = vec![2.0_f32; num_bins];
    let thresh  = vec![0.0_f32; num_bins];
    let spread  = vec![1.0_f32; num_bins];
    let release = vec![0.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);

    // Centre bin retains some energy; neighbours pick up.
    assert!(bins[200].norm() < 1.0, "centre should bleed (got {})", bins[200].norm());
    assert!(bins[199].norm() > 0.05, "left neighbour should pick up (got {})", bins[199].norm());
    assert!(bins[201].norm() > 0.05, "right neighbour should pick up (got {})", bins[201].norm());
    // Distant bins should remain zero.
    assert!(bins[150].norm() < 1e-6);
    assert!(bins[250].norm() < 1e-6);
}

#[test]
fn circuit_pcb_crosstalk_amount_zero_disables_leak() {
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{StereoLink, FxChannelTarget};
    use num_complex::Complex;

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::PcbCrosstalk);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    bins[200] = Complex::new(1.0, 0.0);

    // AMOUNT=0 (raw passthrough), SPREAD=1.0 (would otherwise leak), MIX=2 (full wet).
    let amount  = vec![0.0_f32; num_bins];
    let thresh  = vec![0.0_f32; num_bins];
    let spread  = vec![1.0_f32; num_bins];
    let release = vec![0.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);
    module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);

    // out_mag = workspace2 * 0 + in_mag * 1 = in_mag — neighbours stay silent, centre intact.
    assert!((bins[200].norm() - 1.0).abs() < 1e-6, "centre should pass through (got {})", bins[200].norm());
    assert!(bins[199].norm() < 1e-6, "left neighbour should not leak (got {})", bins[199].norm());
    assert!(bins[201].norm() < 1e-6, "right neighbour should not leak (got {})", bins[201].norm());
}

#[test]
fn circuit_pcb_crosstalk_spread_average_scales_leak() {
    use spectral_forge::dsp::modules::circuit::{CircuitModule, CircuitMode};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{StereoLink, FxChannelTarget};
    use num_complex::Complex;

    // Two passes with the same module: first SPREAD=1.0 uniform (avg 0.5),
    // second SPREAD=0.5 uniform (avg 0.25). Lower average → smaller leak.
    let amount  = vec![2.0_f32; 1025];
    let thresh  = vec![0.0_f32; 1025];
    let release = vec![0.0_f32; 1025];
    let mix     = vec![2.0_f32; 1025];

    let leak_for_spread = |s: f32| -> f32 {
        let mut module = CircuitModule::new();
        module.reset(48_000.0, 2048);
        module.set_circuit_mode(CircuitMode::PcbCrosstalk);

        let num_bins = 1025;
        let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
        bins[200] = Complex::new(1.0, 0.0);
        let spread = vec![s; num_bins];
        let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];
        let mut suppression = vec![0.0_f32; num_bins];
        let ctx = circuit_test_ctx(num_bins);
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
        bins[199].norm()
    };

    let leak_full = leak_for_spread(1.0);
    let leak_half = leak_for_spread(0.5);

    assert!(leak_full > leak_half, "leak at SPREAD=1.0 ({}) should exceed leak at SPREAD=0.5 ({})", leak_full, leak_half);
    assert!(leak_half > 0.0, "leak should still be positive at SPREAD=0.5 (got {})", leak_half);
}

#[test]
fn circuit_vactrol_finite_after_long_run() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::Vactrol);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> = (0..num_bins)
        .map(|k| Complex::new((k as f32 * 0.05).sin().abs(), 0.0))
        .collect();
    let amount  = vec![1.5_f32; num_bins];
    let thresh  = vec![1.0_f32; num_bins];
    let spread  = vec![0.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![1.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    for _ in 0..500 {
        module.process(0, StereoLink::Linked, FxChannelTarget::All,
                       &mut bins, None, &curves, &mut suppression, None, &ctx);
        for b in &bins {
            assert!(b.norm().is_finite() && b.norm() < 100.0);
        }
    }
}

#[test]
fn circuit_bbd_dither_makes_no_sound_from_silence() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(CircuitMode::BbdBins);

    let num_bins = 1025;
    // Maximum dither, default everything else, full wet.
    let amount  = vec![1.0_f32; num_bins];
    let thresh  = vec![2.0_f32; num_bins];
    let spread  = vec![1.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];
    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    // A burst of signal, then silence: the delay tail must die away completely (the dither is
    // a share of the stage's own level, so an empty stage stays empty).
    let mut bins = vec![Complex::new(3.0 * UNIT, 0.0); num_bins];
    for _ in 0..10 {
        for b in bins.iter_mut() { *b = Complex::new(3.0 * UNIT, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }
    for _ in 0..400 {
        for b in bins.iter_mut() { *b = Complex::new(0.0, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
    }
    let peak = bins.iter().map(|b| b.norm()).fold(0.0_f32, f32::max);
    assert!(peak < 1e-6 * UNIT, "BBD must not make sound from silence (peak {})", peak);
}

#[test]
fn circuit_vactrol_passes_loud_bins_when_flux_is_zero() {
    use num_complex::Complex;
    use spectral_forge::dsp::bin_physics::BinPhysics;
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    // A Circuit slot always gets a BinPhysics slice (it writes physics); with no writer upstream
    // the flux is zero. The cell must still be driven by the bins' own level, not close down.
    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_circuit_mode(CircuitMode::Vactrol);

    let num_bins = 1025;
    let amount  = vec![1.0_f32; num_bins];
    let thresh  = vec![1.0_f32; num_bins];
    let spread  = vec![1.0_f32; num_bins];
    let release = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &thresh, &spread, &release, &mix];
    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);
    let mut physics = BinPhysics::new();
    physics.reset_active(num_bins, 48_000.0, 2048);

    let mut bins = vec![Complex::new(0.0, 0.0); num_bins];
    for _ in 0..200 {
        for b in bins.iter_mut() { *b = Complex::new(3.0 * UNIT, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, Some(&mut physics), &ctx);
    }
    assert!(bins[100].norm() > 0.7 * 3.0 * UNIT, "loud bins must pass (got {})", bins[100].norm());
}

/// A chord (harmonic peaks plus a faint floor), optionally with a loud low-band kick on 3 hops of
/// every 47 (0.5 s at FFT 2048). Returns the mean background level (bins 20 and up, dB, hops 300..600)
/// and the largest make-up gain seen on the calm hops (10+ hops after a kick).
fn chord_background(mode: spectral_forge::dsp::modules::circuit::CircuitMode, with_kick: bool) -> (f32, f32) {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::CircuitModule;
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = CircuitModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(mode);

    let num_bins = 1025;
    // Defaults: every curve 1.0 except SPREAD 0 (test isolation) and MIX 2.0 (full wet).
    let one    = vec![1.0_f32; num_bins];
    let spread = vec![0.0_f32; num_bins];
    let mix    = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&one, &one, &spread, &one, &mix];
    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = circuit_test_ctx(num_bins);

    let (mut sum_db, mut n, mut calm_gain_max) = (0.0_f32, 0, 0.0_f32);
    let mut bins = vec![Complex::new(0.0, 0.0); num_bins];
    for hop in 0..600 {
        let kick = with_kick && hop % 47 < 3;
        for (k, b) in bins.iter_mut().enumerate() {
            let mut m = 0.05 * UNIT; // floor
            if k >= 20 && k % 20 == 0 && k <= 400 { m += 1.5 * UNIT / (k / 20) as f32; } // chord
            if (1..10).contains(&k) && kick { m = 40.0 * UNIT; }
            *b = Complex::new(m, 0.0);
        }
        module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
        if hop >= 300 {
            let e: f32 = bins[20..].iter().map(|b| b.norm_sqr()).sum();
            sum_db += 10.0 * e.log10();
            n += 1;
            if !with_kick || hop % 47 >= 10 {
                calm_gain_max = calm_gain_max.max(module.probe_state(0).makeup_gain);
            }
        }
    }
    (sum_db / n as f32, calm_gain_max)
}

#[test]
fn circuit_saturators_do_not_pump_the_background_on_a_kick() {
    use spectral_forge::dsp::modules::circuit::{CircuitMode, MAKEUP_MAX};
    for mode in [CircuitMode::TransformerSaturation, CircuitMode::BiasFuzz, CircuitMode::CrossoverDistortion] {
        let (with_kick, gain) = chord_background(mode, true);
        let (without, _) = chord_background(mode, false);
        // The make-up gain sits at what the calm hops need, not pinned at the cap by the kick
        // (a pinned gain would also make "no change" trivially true).
        assert!(gain < 0.9 * MAKEUP_MAX, "{:?}: make-up gain {:.2} pinned near the cap {}", mode, gain, MAKEUP_MAX);
        // The chord is as loud with the kicks as without them.
        let diff = with_kick - without;
        assert!(diff.abs() <= 3.0, "{:?}: kicks move the background by {:.1} dB", mode, diff);
    }
}

/// One hop of silence-or-quiet must not move the make-up gain, at any FFT size: the gap hold is
/// 40 ms but at least one hop (at FFT 8192 a hop is 42.7 ms).
#[cfg(feature = "probe")]
#[test]
fn circuit_makeup_gain_holds_through_a_one_hop_gap_at_every_fft_size() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::circuit::{CircuitMode, CircuitModule};
    use spectral_forge::dsp::modules::SpectralModule;
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    for fft in [1024usize, 2048, 4096, 8192, 16384] {
        let num_bins = fft / 2 + 1;
        let unit = 0.01 * fft as f32 / 4.0;
        let mut module = CircuitModule::new();
        module.reset(48_000.0, fft);
        module.set_mode(CircuitMode::TransformerSaturation);
        let one = vec![1.0_f32; num_bins];
        let spread = vec![0.0_f32; num_bins];
        let mix = vec![2.0_f32; num_bins];
        let curves: Vec<&[f32]> = vec![&one, &one, &spread, &one, &mix];
        let mut supp = vec![0.0_f32; num_bins];
        let ctx = ModuleContext::new(48_000.0, fft, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);
        let mut hop = |level: f32| {
            let mut bins = vec![Complex::new(0.0, 0.0); num_bins];
            for k in (20..200).step_by(20) { bins[k] = Complex::new(level * unit, 0.0); }
            module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut supp, None, &ctx);
            module.probe_state(0).makeup_gain
        };
        let mut loud = 1.0;
        for _ in 0..100 { loud = hop(20.0); }
        assert!(loud > 1.1, "FFT {fft}: the loud passage needs make-up, got {loud}");
        let gap = hop(0.1); // 46 dB under: a gap
        assert!((gap - loud).abs() < 1e-4, "FFT {fft}: gain moved in a one-hop gap: {loud} -> {gap}");
    }
}
