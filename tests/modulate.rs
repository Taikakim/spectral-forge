use spectral_forge::dsp::modules::{module_spec, ModuleType};

#[test]
fn modulate_module_spec_present() {
    let spec = module_spec(ModuleType::Modulate);
    assert_eq!(spec.display_name, "Modulate");
    assert_eq!(spec.num_curves, 6);
    assert_eq!(spec.curve_labels.len(), 6);
    assert_eq!(spec.curve_labels, &["Amount", "Reach", "Rate", "Threshold", "Amp Gate", "Mix"]);
    assert!(spec.supports_sidechain, "Modulate must support sidechain (RM/Diode RM modes)");
    assert!(spec.wants_sidechain, "RM/Diode RM modes need sidechain auto-routed");
}

#[test]
fn modulate_module_constructs_and_passes_through() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::{create_module, ModuleContext, ModuleType};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = create_module(ModuleType::Modulate, 48_000.0, 2048);
    assert_eq!(module.module_type(), ModuleType::Modulate);
    assert_eq!(module.num_curves(), 6);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> =
        (0..num_bins).map(|k| Complex::new((k as f32 * 0.01).sin(), 0.0)).collect();
    let dry: Vec<Complex<f32>> = bins.clone();

    // All curves neutral — kernel stub passthrough.
    let zeros = vec![0.0_f32; num_bins];
    let neutral = vec![1.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&zeros, &neutral, &neutral, &neutral, &zeros, &zeros];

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
fn modulate_mode_default_is_phase_phaser() {
    use spectral_forge::dsp::modules::modulate::ModulateMode;
    assert_eq!(ModulateMode::default(), ModulateMode::PhasePhaser);
}

#[test]
fn modulate_set_mode_round_trip() {
    use spectral_forge::dsp::modules::modulate::{ModulateMode, ModulateModule};
    use spectral_forge::dsp::modules::SpectralModule;
    let mut m = ModulateModule::new();
    m.reset(48_000.0, 2048);
    assert_eq!(m.current_mode(), ModulateMode::PhasePhaser);
    m.set_mode(ModulateMode::DiodeRm);
    assert_eq!(m.current_mode(), ModulateMode::DiodeRm);
}

#[test]
fn modulate_phase_phaser_rotates_phase_and_preserves_magnitude() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::PhasePhaser);

    let num_bins = 1025;
    // Pure cosines (phase = 0) at unit magnitude.
    let mut bins: Vec<Complex<f32>> = (0..num_bins).map(|_| Complex::new(1.0, 0.0)).collect();

    // AMOUNT=2 (max rotation), RATE=1, THRESH=1, AMPGATE=0 (gate disabled), MIX=2 (full wet).
    let amount  = vec![2.0_f32; num_bins];
    let reach   = vec![1.0_f32; num_bins];
    let rate    = vec![1.0_f32; num_bins];
    let thresh  = vec![1.0_f32; num_bins];
    let ampgate = vec![0.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &reach, &rate, &thresh, &ampgate, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    // Run a couple of hops so the animator advances away from hop_count=0
    // (where every rotation goes through 0).
    for _ in 0..3 {
        // Re-seed bins each hop so we test rotation, not accumulated drift.
        for b in bins.iter_mut() { *b = Complex::new(1.0, 0.0); }
        module.process(0, StereoLink::Linked, FxChannelTarget::All,
                       &mut bins, None, &curves, &mut suppression, None, &ctx);
    }

    // Magnitudes preserved (rotation is unit-modulus).
    for k in 0..num_bins {
        let mag = bins[k].norm();
        assert!((mag - 1.0).abs() < 1e-3, "bin {} magnitude drifted to {}", k, mag);
    }
    // At least some phases must have rotated away from 0.
    let max_im: f32 = bins.iter().map(|b| b.im.abs()).fold(0.0_f32, f32::max);
    assert!(max_im > 0.1, "Phase Phaser did not rotate phase (max im = {})", max_im);
}

#[test]
fn modulate_phase_phaser_amount_zero_passthrough() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::PhasePhaser);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> =
        (0..num_bins).map(|k| Complex::new((k as f32 * 0.03).cos(), (k as f32 * 0.03).sin())).collect();
    let dry = bins.clone();

    // AMOUNT=0 → zero rotation regardless of MIX.
    let zeros = vec![0.0_f32; num_bins];
    let neutral = vec![1.0_f32; num_bins];
    let mix = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&zeros, &neutral, &neutral, &neutral, &zeros, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression, None, &ctx);

    for k in 0..num_bins {
        let diff = (bins[k] - dry[k]).norm();
        assert!(diff < 1e-5, "bin {} drifted by {} with AMOUNT=0", k, diff);
    }
}

#[test]
fn modulate_bin_swapper_blends_to_offset_neighbour() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::BinSwapper);

    let num_bins = 1025;
    // Spike at bin 100, silence elsewhere.
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    bins[100] = Complex::new(2.0, 0.0);

    // AMOUNT=2 (full swap), REACH=1 (offset = 5 bins), THRESH=0 (no floor), MIX=2 (full wet).
    let amount = vec![2.0_f32; num_bins];
    let reach  = vec![1.0_f32; num_bins];
    let zeros  = vec![0.0_f32; num_bins];
    let thresh = vec![0.0_f32; num_bins];
    let mix    = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &reach, &zeros, &thresh, &zeros, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression, None, &ctx);

    // Bin 100: AMOUNT=1 means it pulls fully from bin 105 which was 0 → bin 100 should be 0.
    assert!(bins[100].norm() < 1.0, "bin 100 still hot ({}) — swap did not pull silence in", bins[100].norm());
    // Bin 95 = bin 95 + offset 5 → reads from bin 100 (which had magnitude 2 in the snapshot) → grows.
    assert!(bins[95].norm() > 0.5, "bin 95 silent ({}) — swap did not land", bins[95].norm());
}

#[test]
fn modulate_bin_swapper_amount_zero_passthrough() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::BinSwapper);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> =
        (0..num_bins).map(|k| Complex::new((k as f32 * 0.03).cos(), 0.1)).collect();
    let dry = bins.clone();

    // MIX=0 → wet inactive regardless of AMOUNT.
    let amount = vec![2.0_f32; num_bins];
    let reach  = vec![1.0_f32; num_bins];
    let zeros  = vec![0.0_f32; num_bins];
    let thresh = vec![0.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &reach, &zeros, &thresh, &zeros, &zeros];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression, None, &ctx);

    for k in 0..num_bins {
        let diff = (bins[k] - dry[k]).norm();
        assert!(diff < 1e-5, "bin {} drifted by {} with MIX=0", k, diff);
    }
}

#[test]
fn modulate_rm_fm_matrix_amplifies_at_sidechain_spike() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    // Pure RM weights each bin by REACH x (the sidechain bin relative to the sidechain's loudest
    // bin), capped at 2: the loudest sidechain bin is boosted, whatever the sidechain's level.
    for sc_level in [4.0_f32, 0.4, 400.0] {
        let mut module = ModulateModule::new();
        module.reset(48_000.0, 2048);
        module.set_mode(ModulateMode::RmFmMatrix);

        let num_bins = 1025;
        let mut bins: Vec<Complex<f32>> = vec![Complex::new(1.0, 0.0); num_bins];
        let dry: Vec<Complex<f32>> = bins.clone();

        // Sidechain: spike at bin 200.
        let mut sc = vec![0.0_f32; num_bins];
        sc[200] = sc_level;

        // AMOUNT=0 (pure RM), REACH=2, RATE=1, THRESH=0, MIX=2 (full wet).
        let amount = vec![0.0_f32; num_bins];
        let reach  = vec![2.0_f32; num_bins];
        let rate   = vec![1.0_f32; num_bins];
        let thresh = vec![0.0_f32; num_bins];
        let zeros  = vec![0.0_f32; num_bins];
        let mix    = vec![2.0_f32; num_bins];
        let curves: Vec<&[f32]> = vec![&amount, &reach, &rate, &thresh, &zeros, &mix];

        let mut suppression = vec![0.0_f32; num_bins];
        let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

        module.process(0, StereoLink::Linked, FxChannelTarget::All,
                       &mut bins, Some(&sc), &curves, &mut suppression, None, &ctx);

        // Bin 200: RM = dry x min(reach x 1, 2) = 2, at any sidechain level.
        assert!((bins[200].norm() - 2.0).abs() < 0.05,
            "sidechain level {}: bin 200 = {} (expected 2 from RM)", sc_level, bins[200].norm());

        // Bin 50: sc[50] = 0 → THRESH guard skips. With MIX > 0, bin should remain near dry.
        let dist = (bins[50] - dry[50]).norm();
        assert!(dist < 0.1, "sidechain level {}: bin 50 drifted by {} (sidechain was 0)", sc_level, dist);
    }
}

#[test]
fn modulate_rm_fm_pure_fm_preserves_magnitude() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::RmFmMatrix);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.5, 0.0); num_bins];

    // Sidechain at all bins, magnitude 0.5.
    let sc = vec![0.5_f32; num_bins];

    // AMOUNT=2 (pure FM), REACH=1, THRESH=0, MIX=2.
    let amount = vec![2.0_f32; num_bins];
    let reach  = vec![1.0_f32; num_bins];
    let rate   = vec![1.0_f32; num_bins];
    let thresh = vec![0.0_f32; num_bins];
    let zeros  = vec![0.0_f32; num_bins];
    let mix    = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &reach, &rate, &thresh, &zeros, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, Some(&sc), &curves, &mut suppression, None, &ctx);

    // Pure FM rotates phase but magnitude must remain ≈ 0.5.
    for k in 0..num_bins {
        let mag = bins[k].norm();
        assert!((mag - 0.5).abs() < 0.05, "bin {} magnitude {} drifted from 0.5 in pure FM", k, mag);
    }
}

#[test]
fn modulate_rm_fm_no_sidechain_passes_through() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::RmFmMatrix);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> =
        (0..num_bins).map(|k| Complex::new((k as f32 * 0.01).sin(), 0.2)).collect();
    let dry = bins.clone();

    let amount = vec![1.0_f32; num_bins];
    let neutral = vec![1.0_f32; num_bins];
    let mix = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &neutral, &neutral, &neutral, &neutral, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression, None, &ctx);

    for k in 0..num_bins {
        let diff = (bins[k] - dry[k]).norm();
        assert!(diff < 1e-6, "bin {} drifted by {} with no sidechain", k, diff);
    }
}

#[test]
fn modulate_diode_rm_leaks_carrier_when_input_quiet() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let num_bins = 1025;

    let mut module_quiet = ModulateModule::new();
    module_quiet.reset(48_000.0, 2048);
    module_quiet.set_mode(ModulateMode::DiodeRm);

    let mut module_loud = ModulateModule::new();
    module_loud.reset(48_000.0, 2048);
    module_loud.set_mode(ModulateMode::DiodeRm);

    // Same sidechain (carrier) for both: spike at bin 300, far above the carrier's RMS level.
    let mut sc = vec![0.0_f32; num_bins];
    sc[300] = 2.0;

    // Both inputs sit at magnitude 1 (RMS ~1), the diode closes at 2x the input's RMS level.
    // Quiet input: bin 300 magnitude = 0.05, well below the closure level.
    let mut bins_quiet: Vec<Complex<f32>> = vec![Complex::new(1.0, 0.0); num_bins];
    bins_quiet[300] = Complex::new(0.05, 0.0);

    // Loud input: bin 300 magnitude = 6, well above the closure level.
    let mut bins_loud: Vec<Complex<f32>> = vec![Complex::new(1.0, 0.0); num_bins];
    bins_loud[300] = Complex::new(6.0, 0.0);

    // AMOUNT=2 (max RM), REACH=1, RATE=neutral, THRESH=1, AMPGATE=0, MIX=2.
    let amount  = vec![2.0_f32; num_bins];
    let reach   = vec![1.0_f32; num_bins];
    let rate    = vec![1.0_f32; num_bins];
    let thresh  = vec![1.0_f32; num_bins];
    let ampgate = vec![0.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &reach, &rate, &thresh, &ampgate, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    module_quiet.process(0, StereoLink::Linked, FxChannelTarget::All,
                         &mut bins_quiet, Some(&sc), &curves, &mut suppression, None, &ctx);
    module_loud.process(0, StereoLink::Linked, FxChannelTarget::All,
                        &mut bins_loud, Some(&sc), &curves, &mut suppression, None, &ctx);

    let quiet_out = bins_quiet[300].norm();
    let loud_out  = bins_loud[300].norm();

    // Quiet input → diode "open" → carrier leaks through, in units of the input's RMS level:
    // leak ≈ 1 x 0.975 ≈ 1.0 plus RM = 0.05 x 2 = 0.1, from an input of 0.05.
    assert!(quiet_out > 0.8, "quiet path bin 300 = {} (expected leak-dominant > 0.8)", quiet_out);

    // Loud input → diode "closed" → carrier leak = 0. Output = pure RM = 6 x 1 x 2 = 12 (the carrier
    // is far above its own RMS, so tanh is 1). Leak-only would give ~1.
    assert!(loud_out > 10.0 && loud_out < 13.0, "loud path bin 300 = {} (expected RM-dominant ≈ 12)", loud_out);
}

#[test]
fn modulate_diode_rm_no_sidechain_passes_through() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::DiodeRm);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> =
        (0..num_bins).map(|k| Complex::new((k as f32 * 0.02).cos(), 0.1)).collect();
    let dry = bins.clone();

    let amount  = vec![2.0_f32; num_bins];
    let neutral = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &neutral, &neutral, &neutral, &neutral, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression, None, &ctx);

    for k in 0..num_bins {
        let diff = (bins[k] - dry[k]).norm();
        assert!(diff < 1e-6, "bin {} drifted by {} with no sidechain", k, diff);
    }
}

#[test]
fn modulate_ground_loop_injects_mains_harmonics() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::GroundLoop);

    let num_bins = 1025;
    // Loud programme: every bin at magnitude 0.5 → high RMS → triggers sag.
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.5, 0.0); num_bins];

    // AMOUNT=2 (max hum), REACH=2 (5 harmonics), RATE=0.5 (50 Hz), THRESH=0.1 (low so sag active), AMPGATE=0, MIX=2.
    let amount  = vec![2.0_f32; num_bins];
    let reach   = vec![2.0_f32; num_bins];
    let rate    = vec![0.5_f32; num_bins];
    let thresh  = vec![0.1_f32; num_bins];
    let zeros   = vec![0.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &reach, &rate, &thresh, &zeros, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    // Run several hops to fill RMS history and let injection accumulate.
    for _ in 0..20 {
        module.process(0, StereoLink::Linked, FxChannelTarget::All,
                       &mut bins, None, &curves, &mut suppression, None, &ctx);
        // Re-seed bins each hop to keep RMS high.
        for b in bins.iter_mut() { *b = Complex::new(0.5, 0.0); }
    }

    // One more process with no re-seed so we can read the injected magnitudes.
    module.process(0, StereoLink::Linked, FxChannelTarget::All,
                   &mut bins, None, &curves, &mut suppression, None, &ctx);

    let mains_bin = ((50.0_f32 * 2048.0 / 48_000.0).round() as usize).max(1);
    assert_eq!(mains_bin, 2, "mains_bin should be 2 at 48kHz/2048 for 50Hz");

    assert!(bins[mains_bin].norm() > 0.6,
        "mains bin {} = {} (expected > 0.6 with hum injected)",
        mains_bin, bins[mains_bin].norm());
    let h2 = mains_bin * 2;
    assert!(bins[h2].norm() > 0.5,
        "2nd harmonic bin {} = {} (expected > 0.5)", h2, bins[h2].norm());
    let h3 = mains_bin * 3;
    assert!(bins[h3].norm() > 0.5,
        "3rd harmonic bin {} = {} (expected > 0.5)", h3, bins[h3].norm());
}

#[test]
fn modulate_ground_loop_silent_input_no_injection() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::GroundLoop);

    let num_bins = 1025;
    // Completely silent input: zero RMS → sag_factor below threshold → no injection.
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); num_bins];
    let dry = bins.clone();

    let amount = vec![2.0_f32; num_bins];
    let reach  = vec![2.0_f32; num_bins];
    let rate   = vec![0.5_f32; num_bins];
    // High threshold = sag stays below 0.05 → early-return.
    let thresh = vec![1.0_f32; num_bins];
    let zeros  = vec![0.0_f32; num_bins];
    let mix    = vec![2.0_f32; num_bins];
    let curves: Vec<&[f32]> = vec![&amount, &reach, &rate, &thresh, &zeros, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    for _ in 0..10 {
        module.process(0, StereoLink::Linked, FxChannelTarget::All,
                       &mut bins, None, &curves, &mut suppression, None, &ctx);
    }

    for k in 0..num_bins {
        let diff = (bins[k] - dry[k]).norm();
        assert!(diff < 1e-6, "bin {} drifted by {} despite silent input", k, diff);
    }
}

#[test]
fn modulate_mode_dispatch_via_trait_setter() {
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::SpectralModule;

    // Construct as Box<dyn SpectralModule> to exercise the trait-method path.
    let mut module: Box<dyn SpectralModule> = Box::new(ModulateModule::new());
    module.reset(48_000.0, 2048);

    // Default after reset is PhasePhaser.
    module.set_modulate_mode(ModulateMode::DiodeRm);
    // Reset after set_mode preserves mode.
    module.reset(48_000.0, 4096);

    // Re-construct concrete and verify default-vs-set semantics still hold.
    let mut concrete = ModulateModule::new();
    concrete.reset(48_000.0, 2048);
    assert_eq!(concrete.current_mode(), ModulateMode::PhasePhaser);
    concrete.set_modulate_mode(ModulateMode::GroundLoop);
    assert_eq!(concrete.current_mode(), ModulateMode::GroundLoop);
    // Reset preserves mode.
    concrete.reset(48_000.0, 4096);
    assert_eq!(concrete.current_mode(), ModulateMode::GroundLoop);
}

/// End-to-end finite/bounded regression guard: 200 hops × 2 channels × 7 modes.
/// Hammers every ModulateMode with a non-trivial complex spectrum and verifies
/// every output bin is finite and below the runaway threshold (1e6), and every
/// suppression entry is finite and non-negative.
///
/// GravityPhaser requires Some(physics) and exercises Repel + SidechainPositioned.
/// PllTear exercises the PLPV consumer path via a synthetic unwrapped_phase.
#[test]
fn modulate_finite_bounded_all_modes_dual_channel() {
    use std::cell::Cell;
    use num_complex::Complex;
    use spectral_forge::dsp::bin_physics::BinPhysics;
    use spectral_forge::dsp::modules::modulate::{ModulateMode, ModulateModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let num_bins = 1025;

    // Synthetic unwrapped-phase target: smooth ramp across bins.
    // Built once (fft size is fixed across all modes) and handed to PllTear
    // so its PLPV consumer path (ctx.unwrapped_phase Some branch) is exercised.
    let unwrapped_cells: Vec<Cell<f32>> = (0..num_bins)
        .map(|k| Cell::new((k as f32) * 0.05))
        .collect();

    for mode in [
        ModulateMode::PhasePhaser,
        ModulateMode::BinSwapper,
        ModulateMode::RmFmMatrix,
        ModulateMode::DiodeRm,
        ModulateMode::GroundLoop,
        ModulateMode::GravityPhaser,
        ModulateMode::PllTear,
    ] {
        let mut module = ModulateModule::new();
        module.reset(48_000.0, 2048);
        module.set_mode(mode);

        // GravityPhaser: enable Repel so bins push apart, and SidechainPositioned
        // so the sidechain drives attractor positions — both are non-trivial paths.
        if mode == ModulateMode::GravityPhaser {
            module.set_modulate_repel(true);
            module.set_modulate_sc_positioned(true);
        }

        // Non-trivial complex spectrum with varying magnitudes across bins.
        let mut bins_l: Vec<Complex<f32>> = (0..num_bins)
            .map(|k| Complex::new(
                ((k as f32 * 0.07).sin() + 0.1).abs(),
                (k as f32 * 0.13).cos() * 0.5,
            ))
            .collect();
        // Right channel slightly quieter so left != right.
        let mut bins_r: Vec<Complex<f32>> = bins_l.iter().map(|b| b * 0.6).collect();

        // Sidechain: used by RmFmMatrix and DiodeRm kernels.
        let sc: Vec<f32> = (0..num_bins)
            .map(|k| ((k as f32 * 0.05).sin() + 0.2).abs())
            .collect();

        // AMOUNT=1.5 pushes kernels noticeably; all other curves nominal; MIX=1.0 full wet.
        let amount     = vec![1.5_f32; num_bins];
        let neutral    = vec![1.0_f32; num_bins];
        let mix        = vec![1.0_f32; num_bins];
        // curves: [AMOUNT, REACH, RATE, THRESH, AMPGATE, MIX]
        let curves: Vec<&[f32]> = vec![&amount, &neutral, &neutral, &neutral, &neutral, &mix];

        let mut suppression = vec![0.0_f32; num_bins];
        let ctx_base = ModuleContext::new(
            48_000.0, 2048, num_bins,
            10.0, 100.0, 1.0,
            0.5, false, false,
        );

        // GravityPhaser and PllTear write phase_momentum so require Some(physics).
        let needs_physics = matches!(mode, ModulateMode::GravityPhaser | ModulateMode::PllTear);
        let mut physics = BinPhysics::new();
        if needs_physics {
            physics.reset_active(num_bins, 48_000.0, 2048);
        }

        // The pristine spectra: DiodeRm's gain exceeds 1 at AMOUNT 1.5 (a stateless gain, +3.5 dB at the
        // loudest carrier bins), so feeding its output back in as the next hop's input would compound
        // that gain 200 times, which no signal path does. It is re-seeded every hop; the modes with
        // state (Gravity, PLL, Ground Loop, ...) keep running on their own output as before.
        let pristine = (bins_l.clone(), bins_r.clone());

        for hop in 0..200 {
            if mode == ModulateMode::DiodeRm {
                bins_l.copy_from_slice(&pristine.0);
                bins_r.copy_from_slice(&pristine.1);
            }
            for ch in 0..2_usize {
                // PllTear: provide unwrapped_phase so the PLPV consumer branch is
                // taken rather than the local-unwrap fallback.
                let mut ctx = ctx_base;
                if mode == ModulateMode::PllTear {
                    ctx.unwrapped_phase = Some(&unwrapped_cells[..]);
                }

                let bins = if ch == 0 { &mut bins_l } else { &mut bins_r };
                let phys_arg = if needs_physics { Some(&mut physics) } else { None };
                module.process(
                    ch,
                    StereoLink::Independent,
                    FxChannelTarget::All,
                    bins,
                    Some(&sc),
                    &curves,
                    &mut suppression,
                    phys_arg,
                    &ctx,
                );
                for (i, b) in bins.iter().enumerate() {
                    assert!(
                        b.norm().is_finite(),
                        "NaN/Inf: mode={:?} hop={} ch={} bin={} norm={}",
                        mode, hop, ch, i, b.norm()
                    );
                    assert!(
                        b.norm() < 1e6,
                        "runaway: mode={:?} hop={} ch={} bin={} norm={}",
                        mode, hop, ch, i, b.norm()
                    );
                }
                for (i, s) in suppression.iter().enumerate() {
                    assert!(
                        s.is_finite() && *s >= 0.0,
                        "bad suppression: mode={:?} hop={} ch={} idx={} val={}",
                        mode, hop, ch, i, s
                    );
                }
                // Physics bound: momentum must remain finite and bounded.
                // The kernel decay factor is 0.95 with bounded force, so 100.0 is
                // a generous ceiling; runaway here indicates an integration bug.
                if needs_physics {
                    for k in 0..num_bins {
                        assert!(
                            physics.phase_momentum[k].is_finite(),
                            "physics NaN: mode={:?} hop={} ch={} bin={}",
                            mode, hop, ch, k
                        );
                        assert!(
                            physics.phase_momentum[k].abs() < 100.0,
                            "physics runaway: mode={:?} hop={} ch={} bin={} m={}",
                            mode, hop, ch, k, physics.phase_momentum[k]
                        );
                    }
                }
            }
        }
    }
}

// ── Phase 6.6 Task 1 ───────────────────────────────────────────────────────

#[test]
fn fm_network_detects_loudest_partials() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateMode, ModulateModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut m = ModulateModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(ModulateMode::FmNetwork);

    let n = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    bins[40]  = Complex::new(1.0, 0.0);
    bins[80]  = Complex::new(0.7, 0.0);
    bins[120] = Complex::new(0.5, 0.0);

    let if_buf: Vec<f32> = (0..n).map(|k| (k as f32) * 48_000.0 / 2048.0).collect();
    let if_static: &'static [f32] = Box::leak(if_buf.into_boxed_slice());

    // curves: [AMOUNT, REACH(=threshold), RATE(=stability), THRESH(=spread), AMPGATE(=coefficient), MIX]
    // AMOUNT=1.0 (non-zero so detection runs), threshold=0.4 (bins 40+80 pass at 1.0+0.7, bin 120 at 0.5 might be below)
    // coefficient=0.0 (no modulation depth) → bins approximately preserved
    let amount      = vec![1.0_f32; n];
    let threshold   = vec![0.4_f32; n]; // bins 40(1.0) and 80(0.7) pass; 120(0.5) also passes
    let stability   = vec![0.0_f32; n];
    let spread      = vec![0.0_f32; n];
    let coefficient = vec![0.0_f32; n]; // mod depth = 0 → no modulation
    let mix         = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0_f32; n];

    let ctx = ModuleContext::new(
        48_000.0, 2048, n,
        10.0, 100.0, 1.0,
        0.5, false, false,
    );
    // Patch in the instantaneous_freq — we can't do this via new() so we use a
    // mutable ctx and set the field directly.
    let mut ctx = ctx;
    ctx.instantaneous_freq = Some(if_static);

    let snapshot = bins.clone();
    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curves, &mut sup, None, &ctx,
    );

    // With mod depth = 0, detection runs but no modulation is applied.
    // Bins at spike locations should be approximately preserved.
    assert!(
        (bins[40] - snapshot[40]).norm() < 0.05,
        "bin 40 drifted by {} (expected <0.05 with coefficient=0)",
        (bins[40] - snapshot[40]).norm()
    );
    assert!(
        (bins[80] - snapshot[80]).norm() < 0.05,
        "bin 80 drifted by {} (expected <0.05 with coefficient=0)",
        (bins[80] - snapshot[80]).norm()
    );
    // suppression must be finite and non-negative.
    for s in &sup {
        assert!(s.is_finite() && *s >= 0.0, "suppression not finite/non-negative: {}", s);
    }
}

#[test]
fn fm_network_mode_passthrough_when_amount_zero() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut module = ModulateModule::new();
    module.reset(48_000.0, 2048);
    module.set_mode(ModulateMode::FmNetwork);

    let num_bins = 1025;
    let mut bins: Vec<Complex<f32>> =
        (0..num_bins).map(|k| Complex::new((k as f32 * 0.07).sin(), (k as f32 * 0.07).cos())).collect();
    let snapshot = bins.clone();

    // AMOUNT=0 → stub must passthrough regardless of other curve values.
    let zeros   = vec![0.0_f32; num_bins];
    let neutral = vec![1.0_f32; num_bins];
    let mix     = vec![2.0_f32; num_bins];
    // curves: [AMOUNT, REACH, RATE, THRESH, AMPGATE, MIX]
    let curves: Vec<&[f32]> = vec![&zeros, &neutral, &neutral, &neutral, &zeros, &mix];

    let mut suppression = vec![0.0_f32; num_bins];
    // ctx_default matches the helper used across other modulate tests.
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

    module.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curves, &mut suppression, None, &ctx,
    );

    for k in 0..num_bins {
        assert!(
            (bins[k] - snapshot[k]).norm() < 1e-6,
            "FmNetwork AMOUNT=0: bin {} drifted by {}",
            k,
            (bins[k] - snapshot[k]).norm()
        );
    }

    // suppression must be finite and non-negative.
    for s in &suppression {
        assert!(s.is_finite() && *s >= 0.0, "suppression not finite/non-negative: {}", s);
    }
}

// ── Phase 6.6 Task 4 ───────────────────────────────────────────────────────

#[test]
fn modulate_module_spec_declares_needs_instantaneous_freq() {
    use spectral_forge::dsp::modules::{ModuleType, module_spec};
    let spec = module_spec(ModuleType::Modulate);
    assert!(
        spec.needs_instantaneous_freq,
        "Modulate must opt into IF compute for FmNetwork mode (Phase 6.6)",
    );
}

// ── Phase 6.6 Task 3 ───────────────────────────────────────────────────────

#[test]
fn fm_network_emits_sidebands_when_coefficient_nonzero() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateMode, ModulateModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut m = ModulateModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(ModulateMode::FmNetwork);

    let n = 1025;
    // Two partials: bin 100 (carrier, magnitude 1.0), bin 50 (modulator, magnitude 0.5).
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    bins[100] = Complex::new(1.0, 0.0);
    bins[50]  = Complex::new(0.5, 0.0);
    let snapshot = bins.clone();

    // IF buffer: bin k → frequency k * sample_rate / fft_size.
    // bin 100 → 100 * 48000 / 2048 ≈ 2343.75 Hz
    // bin 50  →  50 * 48000 / 2048 ≈ 1171.875 Hz
    // upper sideband: (2343.75 + 1171.875) / (48000/2048) = 150.0 → bin 150
    let if_buf: Vec<f32> = (0..n).map(|k| (k as f32) * 48_000.0 / 2048.0).collect();
    let if_static: &'static [f32] = Box::leak(if_buf.into_boxed_slice());

    // curves: [AMOUNT, REACH(=threshold), RATE(=stability), THRESH(=spread), AMPGATE(=coefficient), MIX]
    let amount      = vec![1.0_f32; n];
    let threshold   = vec![0.4_f32; n]; // both bins 50 (0.5) and 100 (1.0) pass
    let stability   = vec![0.0_f32; n];
    let spread      = vec![0.0_f32; n];
    let coefficient = vec![1.0_f32; n]; // full modulation depth
    let mix         = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0_f32; n];

    let ctx = ModuleContext::new(
        48_000.0, 2048, n,
        10.0, 100.0, 1.0,
        0.5, false, false,
    );
    let mut ctx = ctx;
    ctx.instantaneous_freq = Some(if_static);

    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curves, &mut sup, None, &ctx,
    );

    // Upper sideband at bin 150 (carrier_bin + modulator_bin = 100 + 50).
    assert!(
        bins[150].norm() > 0.05,
        "upper sideband at bin 150 missing, got {}",
        bins[150].norm(),
    );
    // Carrier at bin 100 must be modulated (changed from snapshot).
    assert!(
        (bins[100] - snapshot[100]).norm() > 0.01,
        "carrier at bin 100 must be modulated, delta {}",
        (bins[100] - snapshot[100]).norm(),
    );
}

// ── Audible defaults (2026-12-27): phase goes onto the unwrapped trajectory ──────────

/// With PLPV on, the pipeline rebuilds every bin's phase from `ctx.unwrapped_phase` and discards what a
/// module wrote into `bins`. The phase-rotating modes must therefore put their rotation on that
/// trajectory and leave the bins' own phase and magnitude alone.
#[test]
fn modulate_phase_modes_rotate_the_unwrapped_trajectory_not_the_bins() {
    use std::cell::Cell;
    use num_complex::Complex;
    use spectral_forge::dsp::bin_physics::BinPhysics;
    use spectral_forge::dsp::modules::modulate::{ModulateMode, ModulateModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let num_bins = 1025;
    for mode in [ModulateMode::PhasePhaser, ModulateMode::GravityPhaser, ModulateMode::PllTear, ModulateMode::RmFmMatrix] {
        let mut module = ModulateModule::new();
        module.reset(48_000.0, 2048);
        module.set_mode(mode);
        let mut physics = BinPhysics::new();
        physics.reset_active(num_bins, 48_000.0, 2048);

        let orig: Vec<Complex<f32>> = (0..num_bins)
            .map(|k| Complex::from_polar(20.0 + (k % 7) as f32, (k as f32 * 0.37).sin() * 3.0))
            .collect();
        // A sidechain with a different level per bin (RM/FM follows its level).
        let sc: Vec<f32> = (0..num_bins).map(|k| 1.0 + (k % 11) as f32).collect();
        let ones = vec![1.0_f32; num_bins];
        let curves: Vec<&[f32]> = vec![&ones, &ones, &ones, &ones, &ones, &ones];
        let mut suppression = vec![0.0_f32; num_bins];
        let ctx_base = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);

        let mut moved = 0usize;
        for hop in 0..40 {
            // The trajectory as the pipeline hands it out: it differs from hop to hop and bin to bin
            // (PLL Tear needs the target to move), and is recomputed from the input every hop.
            let cells: Vec<Cell<f32>> = (0..num_bins).map(|k| Cell::new(((k as f32) * 0.37 + hop as f32 * 1.9).sin() * 3.0)).collect();
            let before: Vec<f32> = cells.iter().map(|c| c.get()).collect();
            let mut ctx = ctx_base;
            ctx.unwrapped_phase = Some(&cells[..]);
            let mut bins = orig.clone();
            module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins,
                           if mode == ModulateMode::RmFmMatrix { Some(&sc[..]) } else { None },
                           &curves, &mut suppression, Some(&mut physics), &ctx);
            for k in 0..num_bins {
                assert!((bins[k] - orig[k]).norm() < 1e-3,
                    "{:?} hop {}: bin {} was rewritten ({} -> {}); with PLPV only the trajectory may change", mode, hop, k, orig[k], bins[k]);
                if hop >= 20 && (cells[k].get() - before[k]).abs() > 1e-3 { moved += 1; }
            }
        }
        assert!(moved > 20 * num_bins / 20, "{:?}: the trajectory moved on only {} bin-hops of {}", mode, moved, 20 * num_bins);
    }
}

/// The hum is a steady tone: its level follows the programme (so silence stays silent and a quiet
/// passage gets a quiet hum) and its phase advances by 2 pi f dt every hop.
#[test]
fn modulate_ground_loop_hum_follows_the_programme_and_is_phase_coherent() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let num_bins = 1025;
    let one = vec![1.0_f32; num_bins];
    let rate = vec![0.5_f32; num_bins]; // 50 Hz
    let curves: Vec<&[f32]> = vec![&one, &one, &rate, &one, &one, &one];
    let ctx = ModuleContext::new(48_000.0, 2048, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);
    let mut suppression = vec![0.0_f32; num_bins];

    let mut hum_at_level = |level: f32| -> Vec<Complex<f32>> {
        let mut module = ModulateModule::new();
        module.reset(48_000.0, 2048);
        module.set_mode(ModulateMode::GroundLoop);
        let input: Vec<Complex<f32>> = (0..num_bins).map(|_| Complex::new(level, 0.0)).collect();
        let mut hums = Vec::new();
        for hop in 0..40 {
            let mut bins = input.clone();
            module.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut suppression, None, &ctx);
            if hop >= 30 { hums.push(bins[2] - input[2]); }
        }
        hums
    };
    let loud = hum_at_level(10.0);
    let quiet = hum_at_level(1.0);
    let ratio = loud[0].norm() / quiet[0].norm();
    assert!((ratio - 10.0).abs() < 0.5, "hum should scale with the programme (10x), got {}x", ratio);

    // 50 Hz at a hop of 512 samples / 48 kHz: 2 pi * 50 * 0.010667 = 3.351 rad per hop.
    let expected = 2.0 * std::f32::consts::PI * 50.0 * 512.0 / 48_000.0;
    for w in loud.windows(2) {
        let adv = (w[1].arg() - w[0].arg() - expected + std::f32::consts::PI).rem_euclid(2.0 * std::f32::consts::PI) - std::f32::consts::PI;
        assert!(adv.abs() < 0.05, "hum phase advance off by {} rad per hop", adv);
    }
}

// ── Tones added after another slot's trajectory-only rotation ────────────────────────

/// With PLPV on, an earlier slot's rotation (Phase Phaser, ...) exists only on `ctx.unwrapped_phase`. The
/// tone-adding modes must add to the bin at the trajectory's phase and leave bins they do not touch alone.
#[test]
fn modulate_ground_loop_keeps_an_earlier_slots_rotation() {
    use std::cell::Cell;
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateMode, ModulateModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let n = 1025;
    let one = vec![1.0_f32; n];
    let rate = vec![0.5_f32; n];
    let curves: Vec<&[f32]> = vec![&one, &one, &rate, &one, &one, &one];
    let ctx = ModuleContext::new(48_000.0, 2048, n, 10.0, 100.0, 1.0, 0.5, false, false);
    let input: Vec<Complex<f32>> = (0..n).map(|k| Complex::from_polar(2.0, (k as f32 * 0.9).sin() * 3.0)).collect();
    let rot = 1.0_f32; // the earlier slot's rotation, only on the trajectory
    let mut sup = vec![0.0_f32; n];

    let mut plain = ModulateModule::new();
    plain.reset(48_000.0, 2048);
    plain.set_mode(ModulateMode::GroundLoop);
    let mut on_traj = ModulateModule::new();
    on_traj.reset(48_000.0, 2048);
    on_traj.set_mode(ModulateMode::GroundLoop);

    for _ in 0..30 {
        // Reference without PLPV: the hum is `output - input` (it does not depend on the phase).
        let mut b_plain = input.clone();
        plain.process(0, StereoLink::Linked, FxChannelTarget::All, &mut b_plain, None, &curves, &mut sup, None, &ctx);

        let cells: Vec<Cell<f32>> = input.iter().map(|b| Cell::new(b.arg() + rot)).collect();
        let mut ctx_p = ctx;
        ctx_p.unwrapped_phase = Some(&cells[..]);
        let mut b = input.clone();
        on_traj.process(0, StereoLink::Linked, FxChannelTarget::All, &mut b, None, &curves, &mut sup, None, &ctx_p);

        // A bin far from the hum: untouched, its rotated trajectory intact.
        let k = 400;
        assert!((cells[k].get() - (input[k].arg() + rot)).abs() < 1e-5, "bin {k}: the trajectory was rewritten where there is no hum");
        // A hum bin: the sum of the rotated bin and the hum.
        let k = 2;
        let hum = b_plain[k] - input[k];
        let expect = Complex::from_polar(input[k].norm(), input[k].arg() + rot) + hum;
        assert!((b[k] - expect).norm() < 1e-3 * expect.norm().max(1.0), "bin {k}: {} vs expected {}", b[k], expect);
        let d = (cells[k].get() - expect.arg() + std::f32::consts::PI).rem_euclid(2.0 * std::f32::consts::PI) - std::f32::consts::PI;
        assert!(d.abs() < 1e-3, "bin {k}: trajectory phase off by {d} rad");
    }
}

#[test]
fn modulate_fm_network_keeps_an_earlier_slots_rotation() {
    use std::cell::Cell;
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateMode, ModulateModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let n = 1025;
    let mut m = ModulateModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(ModulateMode::FmNetwork);
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    bins[100] = Complex::new(1.0, 0.0);
    bins[50] = Complex::new(0.5, 0.0);
    let if_buf: Vec<f32> = (0..n).map(|k| (k as f32) * 48_000.0 / 2048.0).collect();
    let if_static: &'static [f32] = Box::leak(if_buf.into_boxed_slice());
    let one = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![&one, &one, &one, &one, &one, &one];
    let mut sup = vec![0.0_f32; n];
    let mut ctx = ModuleContext::new(48_000.0, 2048, n, 10.0, 100.0, 1.0, 0.5, false, false);
    ctx.instantaneous_freq = Some(if_static);

    // The earlier slot rotated the trajectory (not `bins`) of the partials by 1 rad each.
    let cells: Vec<Cell<f32>> = (0..n).map(|_| Cell::new(0.0)).collect();
    cells[100].set(1.0);
    cells[50].set(1.0);
    cells[700].set(0.7);
    ctx.unwrapped_phase = Some(&cells[..]);
    m.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut sup, None, &ctx);

    // The upper sideband at bin 150 has the phase of carrier + modulator on the trajectory (1 + 1 rad).
    assert!(bins[150].norm() > 0.05, "no sideband at 150");
    // (Within 0.2 rad: the first pair's lower sideband lands on the second pair's carrier and shifts its phase.
    // `bins` themselves have phase 0, so without the trajectory the phase would be about 0.)
    assert!((cells[150].get() - 2.0).abs() < 0.2, "sideband phase {} (expected about 2.0 = carrier + modulator trajectory)", cells[150].get());
    // Bins it does not touch keep their trajectory.
    assert_eq!(cells[700].get(), 0.7);
    assert_eq!(cells[300].get(), 0.0);
}

/// Swap Reach is a distance in Hz (about 117 Hz at Reach 1): 5 bins at FFT 2048 / 48 kHz, 20 bins
/// at 8192, 1 bin at 512. A fixed bin count moved the spectrum 4x further at 512 than at 2048.
#[test]
fn modulate_bin_swapper_reach_is_the_same_distance_at_every_fft_size() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    for (fft, offset) in [(512usize, 1usize), (2048, 5), (8192, 20)] {
        let mut module = ModulateModule::new();
        module.reset(48_000.0, fft);
        module.set_mode(ModulateMode::BinSwapper);
        let num_bins = fft / 2 + 1;
        let mut bins = vec![Complex::new(0.0f32, 0.0); num_bins];
        bins[100] = Complex::new(2.0, 0.0);
        let full = vec![2.0_f32; num_bins];
        let one = vec![1.0_f32; num_bins];
        let zeros = vec![0.0_f32; num_bins];
        let curves: Vec<&[f32]> = vec![&full, &one, &zeros, &zeros, &zeros, &full];
        let mut supp = vec![0.0_f32; num_bins];
        let ctx = ModuleContext::new(48_000.0, fft, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);
        module.process(0, StereoLink::Linked, FxChannelTarget::All,
                       &mut bins, None, &curves, &mut supp, None, &ctx);
        assert!(bins[100 - offset].norm() > 1.9, "FFT {fft}: bin {} should hold the spike", 100 - offset);
    }
}

/// At 192 kHz with FFT 512 a bin is 375 Hz wide, more than the reach: the partner is still one bin
/// away, not the bin itself (which made the mode do nothing). Reach 0 stays a no-op.
#[test]
fn modulate_bin_swapper_reaches_at_least_one_bin() {
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateModule, ModulateMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    for (reach, lands_at) in [(1.0f32, 99usize), (0.0, 100)] {
        let mut module = ModulateModule::new();
        module.reset(192_000.0, 512);
        module.set_mode(ModulateMode::BinSwapper);
        let num_bins = 257;
        let mut bins = vec![Complex::new(0.0f32, 0.0); num_bins];
        bins[100] = Complex::new(2.0, 0.0);
        let full = vec![2.0_f32; num_bins];
        let reach_c = vec![reach; num_bins];
        let zeros = vec![0.0_f32; num_bins];
        let curves: Vec<&[f32]> = vec![&full, &reach_c, &zeros, &zeros, &zeros, &full];
        let mut supp = vec![0.0_f32; num_bins];
        let ctx = ModuleContext::new(192_000.0, 512, num_bins, 10.0, 100.0, 1.0, 0.5, false, false);
        module.process(0, StereoLink::Linked, FxChannelTarget::All,
                       &mut bins, None, &curves, &mut supp, None, &ctx);
        assert!(bins[lands_at].norm() > 1.9, "reach {reach}: bin {lands_at} should hold the spike");
    }
}

/// FM Network's amplitude modulation is magnitude only. With PLPV the trajectory phase differs from
/// the bin's analysis phase; a complex blend of the two at partial Mix would dip (to zero when they
/// are opposed).
#[test]
fn modulate_fm_network_partial_mix_keeps_the_carrier_magnitude() {
    use std::cell::Cell;
    use num_complex::Complex;
    use spectral_forge::dsp::modules::modulate::{ModulateMode, ModulateModule};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let n = 1025;
    let mut m = ModulateModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(ModulateMode::FmNetwork);
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    bins[100] = Complex::new(1.0, 0.0);
    bins[50] = Complex::new(0.5, 0.0);
    let if_buf: Vec<f32> = (0..n).map(|k| (k as f32) * 48_000.0 / 2048.0).collect();
    let if_static: &'static [f32] = Box::leak(if_buf.into_boxed_slice());
    let one = vec![1.0_f32; n];
    let zero = vec![0.0_f32; n]; // depth 0: amplitude factor 1, no sidebands
    let half = vec![0.5_f32; n];
    let curves: Vec<&[f32]> = vec![&one, &one, &one, &one, &zero, &half];
    let mut sup = vec![0.0_f32; n];
    let mut ctx = ModuleContext::new(48_000.0, 2048, n, 10.0, 100.0, 1.0, 0.5, false, false);
    ctx.instantaneous_freq = Some(if_static);
    let cells: Vec<Cell<f32>> = (0..n).map(|_| Cell::new(std::f32::consts::PI)).collect();
    ctx.unwrapped_phase = Some(&cells[..]);
    m.process(0, StereoLink::Linked, FxChannelTarget::All, &mut bins, None, &curves, &mut sup, None, &ctx);

    for (k, want) in [(100, 1.0_f32), (50, 0.5)] {
        assert!((bins[k].norm() - want).abs() < 1e-3, "bin {k}: magnitude {} (want {want})", bins[k].norm());
    }
}
