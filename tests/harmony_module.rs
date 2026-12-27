use num_complex::Complex;
use spectral_forge::dsp::modules::{
    create_module, ModuleContext, ModuleType, SpectralModule,
    HarmonyModule, HarmonyMode,
};
use spectral_forge::dsp::harmonic_groups::HarmonicGroup;
use spectral_forge::dsp::modules::harmony_helpers::{find_top_k_peaks, PeakRecord, best_chord_template};
use spectral_forge::dsp::modules::harmony::HarmonyInharmonicSubmode;
use spectral_forge::dsp::cepstrum::CepstrumBuf;
use spectral_forge::params::{FxChannelTarget, StereoLink};

fn ctx_default<'a>() -> ModuleContext<'a> {
    ModuleContext::new(48_000.0, 2048, 1025, 10.0, 100.0, 0.5, 0.0, false, false)
}

fn ctx_with_if<'a>(if_buf: &'a [f32]) -> ModuleContext<'a> {
    let mut c = ctx_default();
    c.instantaneous_freq = Some(if_buf);
    c
}

#[test]
fn harmony_mode_dispatch_passthrough_when_amount_zero() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Shuffler);
    let mut bins: Vec<Complex<f32>> = (0..1025)
        .map(|k| Complex::new(k as f32 * 0.01, 0.0))
        .collect();
    let snapshot = bins.clone();
    let curves: Vec<f32> = vec![0.0; 1025]; // AMOUNT = 0 means passthrough
    let one: Vec<f32> = vec![1.0; 1025];
    let curve_refs: Vec<&[f32]> = vec![
        &curves, &one, &one, &one, &one, &one,
    ];
    let mut sup = vec![0.0; 1025];
    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curve_refs, &mut sup, None, &ctx_default(),
    );
    for k in 0..1025 {
        assert!(
            (bins[k] - snapshot[k]).norm() < 1e-6,
            "amount=0 must be exact passthrough at bin {}: got {:?}, want {:?}",
            k, bins[k], snapshot[k]
        );
    }
}

#[test]
fn harmony_create_module_roundtrip() {
    // Verify create_module wires Harmony correctly and num_curves matches spec.
    let mut m = create_module(ModuleType::Harmony, 48_000.0, 2048);
    assert_eq!(m.module_type(), ModuleType::Harmony);
    assert_eq!(m.num_curves(), 6);
    let mut bins = vec![Complex::new(1.0f32, 0.0); 1025];
    let zero = vec![0.0f32; 1025];
    let one = vec![1.0f32; 1025];
    let curve_refs: Vec<&[f32]> = vec![&zero, &one, &one, &one, &one, &one];
    let mut sup = vec![0.0f32; 1025];
    let ctx = ctx_default();
    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curve_refs, &mut sup, None, &ctx,
    );
    // All bins finite after passthrough.
    for b in &bins {
        assert!(b.re.is_finite() && b.im.is_finite());
    }
}

#[test]
fn find_top_k_peaks_returns_strongest_above_threshold() {
    let mag: Vec<f32> = vec![
        0.0, 0.1, 0.5, 0.2, 0.0,   // peak at 2 with mag 0.5
        0.0, 0.0, 0.9, 0.1, 0.0,   // peak at 7 with mag 0.9
        0.0, 0.4, 0.7, 0.3, 0.0,   // peak at 12 with mag 0.7
        0.0, 0.2, 0.6, 0.1, 0.0,   // peak at 17 with mag 0.6
        0.0, 0.05, 0.08, 0.03, 0.0 // below threshold
    ];
    let mut out: Vec<PeakRecord> = vec![PeakRecord::default(); 4];
    let n = find_top_k_peaks(&mag, /* threshold = */ 0.1, &mut out);
    assert_eq!(n, 4);
    assert_eq!(out[0].bin, 7);  assert!((out[0].mag - 0.9).abs() < 1e-6);
    assert_eq!(out[1].bin, 12); assert!((out[1].mag - 0.7).abs() < 1e-6);
    assert_eq!(out[2].bin, 17); assert!((out[2].mag - 0.6).abs() < 1e-6);
    assert_eq!(out[3].bin, 2);  assert!((out[3].mag - 0.5).abs() < 1e-6);
}

#[test]
fn find_top_k_peaks_skips_below_threshold() {
    let mag: Vec<f32> = vec![0.0, 0.05, 0.08, 0.03, 0.0, 0.0, 0.5, 0.0];
    let mut out: Vec<PeakRecord> = vec![PeakRecord::default(); 4];
    let n = find_top_k_peaks(&mag, /* threshold = */ 0.1, &mut out);
    assert_eq!(n, 1, "only bin 6 (mag=0.5) is above threshold");
    assert_eq!(out[0].bin, 6);
}

#[test]
fn find_top_k_peaks_zeros_unused_slots() {
    let mag: Vec<f32> = vec![0.0, 0.0, 0.5, 0.0];
    let mut out: Vec<PeakRecord> = vec![PeakRecord { bin: 999, mag: 99.0 }; 4];
    let n = find_top_k_peaks(&mag, 0.1, &mut out);
    assert_eq!(n, 1);
    for slot in &out[1..] {
        assert_eq!(slot.bin, 0);
        assert_eq!(slot.mag, 0.0);
    }
}

#[test]
fn shuffler_mode_swaps_some_bins_when_amount_high() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Shuffler);

    let mut bins: Vec<Complex<f32>> = (0..1025)
        .map(|k| Complex::new(k as f32 * 0.1 + 1.0, 0.0)) // unique mag per bin
        .collect();
    let snapshot = bins.clone();
    let amount: Vec<f32> = vec![1.0; 1025]; // 100% swap probability
    let threshold: Vec<f32> = vec![0.0; 1025]; // never skip
    let stability: Vec<f32> = vec![0.0; 1025];
    let spread: Vec<f32> = vec![0.5; 1025]; // -> offset = 1
    let coefficient: Vec<f32> = vec![0.0; 1025];
    let mix: Vec<f32> = vec![1.0; 1025];

    let curve_refs: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0; 1025];
    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curve_refs, &mut sup, None, &ctx_default(),
    );

    let changed = (0..1025).filter(|&k| (bins[k] - snapshot[k]).norm() > 1e-6).count();
    assert!(
        changed > 100,
        "shuffler at AMOUNT=1 must change a substantial fraction of bins, got {}",
        changed
    );
}

#[test]
fn harmonic_generator_adds_partials() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::HarmonicGenerator);

    let n = 1025;
    // One loud peak at bin 50, rest near zero.
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    bins[50] = Complex::new(1.0, 0.0);

    // IF buffer: bin centre frequencies (no IF refinement).
    let if_buf: Vec<f32> = (0..n).map(|k| (k as f32) * 48_000.0 / 2048.0).collect();
    let ctx = ctx_with_if(&if_buf);

    let amount: Vec<f32> = vec![1.0; n];
    let threshold: Vec<f32> = vec![0.5; n]; // only bin 50 passes (mag=1.0 > 0.5)
    let stability: Vec<f32> = vec![0.0; n];
    let spread: Vec<f32> = vec![1.0; n]; // mid decay
    let coefficient: Vec<f32> = vec![1.5; n]; // ~24 harmonics
    let mix: Vec<f32> = vec![1.0; n];
    let curve_refs: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0; n];

    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curve_refs, &mut sup, None, &ctx,
    );

    // Original peak preserved.
    assert!(bins[50].norm() >= 0.99, "bin 50 must remain >= 1.0, got {}", bins[50].norm());
    // 2nd, 3rd, 4th harmonics added at bins 100, 150, 200.
    assert!(bins[100].norm() > 0.05, "2nd harmonic missing at bin 100");
    assert!(bins[150].norm() > 0.02, "3rd harmonic missing at bin 150");
    assert!(bins[200].norm() > 0.01, "4th harmonic missing at bin 200");
    // No phantom energy at non-harmonic bins.
    assert!(bins[75].norm() < 1e-6, "phantom energy at non-harmonic bin 75");
    assert!(bins[125].norm() < 1e-6, "phantom energy at non-harmonic bin 125");
}

#[test]
fn shuffler_mode_passes_through_when_amount_zero() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Shuffler);

    let mut bins: Vec<Complex<f32>> = (0..1025)
        .map(|k| Complex::new(k as f32 * 0.1 + 1.0, 0.0))
        .collect();
    let snapshot = bins.clone();
    let curves: Vec<f32> = vec![0.0; 1025];
    let one: Vec<f32> = vec![1.0; 1025];
    let curve_refs: Vec<&[f32]> = vec![
        &curves, &one, &one, &one, &one, &one,
    ];
    let mut sup = vec![0.0; 1025];
    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curve_refs, &mut sup, None, &ctx_default(),
    );
    for k in 0..1025 {
        assert!((bins[k] - snapshot[k]).norm() < 1e-6);
    }
}

#[test]
fn undertone_generator_adds_partials_below_loud_peak() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Undertone);

    let n = 1025;
    // Loud peak at bin 200 (≈ 4.7 kHz at 48k/2048).
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    bins[200] = Complex::new(1.0, 0.0);
    let if_buf: Vec<f32> = (0..n).map(|k| (k as f32) * 48_000.0 / 2048.0).collect();
    let ctx = ctx_with_if(&if_buf);

    let amount = vec![1.0_f32; n];
    let threshold = vec![0.5_f32; n];
    let stability = vec![0.0_f32; n];
    let spread = vec![1.0_f32; n];
    let coefficient = vec![0.0_f32; n]; // hum disabled
    let mix = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0_f32; n];

    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curves, &mut sup, None, &ctx,
    );
    // Sub-octave at bin 100, sub-third at bin ~67, sub-fourth at bin 50.
    assert!(bins[100].norm() > 0.05, "f/2 undertone missing at bin 100");
    assert!(bins[67].norm() > 0.02 || bins[66].norm() > 0.02,
            "f/3 undertone missing near bin 67");
    assert!(bins[50].norm() > 0.01, "f/4 undertone missing at bin 50");
}

#[test]
fn inharmonic_stiffness_shifts_high_partials_upward() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Inharmonic);
    m.set_inharmonic_submode(HarmonyInharmonicSubmode::Stiffness);

    let n = 1025;
    // Two peaks: fundamental at bin 50, 5th harmonic at bin 250.
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    bins[50]  = Complex::new(1.0, 0.0);
    bins[250] = Complex::new(0.5, 0.0);
    let snapshot = bins.clone();

    let if_buf: Vec<f32> = (0..n).map(|k| (k as f32) * 48_000.0 / 2048.0).collect();
    let ctx = ctx_with_if(&if_buf);

    let amount      = vec![1.0_f32; n];
    let threshold   = vec![0.4_f32; n];
    let stability   = vec![0.0_f32; n];
    let spread      = vec![0.0_f32; n];
    let coefficient = vec![1.0_f32; n]; // moderate B
    let mix         = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0_f32; n];
    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curves, &mut sup, None, &ctx,
    );

    // Bin 250 (5th harmonic) must have moved upward (stiffness pushes high partials up).
    let mut energy_above = 0.0_f32;
    for k in 251..n { energy_above += bins[k].norm(); }
    assert!(energy_above > 0.1, "expected stiffness to push energy above bin 250, got {}", energy_above);
    // Original bin 250 should be reduced.
    assert!(
        bins[250].norm() < snapshot[250].norm() * 0.9,
        "original 5th-harmonic peak must be attenuated, got {} vs {}",
        bins[250].norm(), snapshot[250].norm(),
    );
}

#[test]
fn lifter_mode_unity_when_curves_neutral() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Lifter);

    let n = 1025;
    // Construct a magnitude-rich spectrum to lift.
    let mut bins: Vec<Complex<f32>> = (0..n)
        .map(|k| Complex::from_polar(1.0 + 0.5 * (k as f32 * 0.1).sin().abs(), 0.0))
        .collect();
    let snapshot = bins.clone();

    // Pre-compute cepstrum from the input. In production Pipeline does this; the test
    // does it manually to exercise Lifter in isolation.
    let mut cep_buf = CepstrumBuf::new(2048);
    cep_buf.compute_from_bins(&bins);
    let cep_owned: Vec<f32> = cep_buf.quefrency().to_vec();
    let mut ctx = ctx_default();
    ctx.cepstrum_buf = Some(&cep_owned);

    // Curves: AMOUNT=1, both gains at their neutral point (0.75).
    let amount      = vec![1.0_f32; n];
    let threshold   = vec![0.0_f32; n];
    let stability   = vec![0.0_f32; n];
    let spread      = vec![0.75_f32; n];     // envelope gain 1.0 (unchanged) is at 0.75
    let coefficient = vec![0.75_f32; n];     // pitch gain 1.0 (unchanged) is at 0.75
    let mix         = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0_f32; n];

    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curves, &mut sup, None, &ctx,
    );

    // Round-trip cepstrum → spectrum should preserve magnitudes within ~10%.
    let mut max_err = 0.0_f32;
    for k in 1..n - 1 {
        let err = (bins[k].norm() - snapshot[k].norm()).abs() / snapshot[k].norm().max(1e-6);
        if err > max_err { max_err = err; }
    }
    assert!(max_err < 0.10, "neutral lifter must preserve magnitude, max relative error {}", max_err);
}

#[test]
fn formant_rotation_passthrough_at_the_neutral_curve() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::FormantRotation);

    let n = 1025;
    let mut bins: Vec<Complex<f32>> = (0..n)
        .map(|k| Complex::from_polar(0.5 + 0.5 * (k as f32 * 0.05).sin().abs(), 0.0))
        .collect();
    let snapshot = bins.clone();

    let mut cep_buf = CepstrumBuf::new(2048);
    cep_buf.compute_from_bins(&bins);
    let cep_owned: Vec<f32> = cep_buf.quefrency().to_vec();
    let mut ctx = ctx_default();
    ctx.cepstrum_buf = Some(&cep_owned);

    let amount = vec![1.0_f32; n];
    let threshold = vec![0.0_f32; n];
    let stability = vec![0.0_f32; n];
    let spread = vec![0.0_f32; n];
    let coefficient = vec![0.75_f32; n]; // curve 0.75 = ratio 1.0 = no rotation
    let mix = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0_f32; n];

    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curves, &mut sup, None, &ctx,
    );

    let mut max_err = 0.0_f32;
    for k in 1..n - 1 {
        let err = (bins[k].norm() - snapshot[k].norm()).abs() / snapshot[k].norm().max(1e-6);
        if err > max_err { max_err = err; }
    }
    assert!(max_err < 0.15, "ratio=1 must approximately passthrough, max err {}", max_err);
}

#[test]
fn chord_template_matches_c_major() {
    let mut chroma = [0.0_f32; 12];
    chroma[0] = 1.0;  // C
    chroma[4] = 1.0;  // E
    chroma[7] = 1.0;  // G
    let (best, score) = best_chord_template(&chroma);
    assert_eq!(best, 0, "C major template should win, got idx {} score {}", best, score);
    assert!(score > 0.99, "exact match must score near 1.0, got {}", score);
}

#[test]
fn chord_template_matches_a_minor() {
    let mut chroma = [0.0_f32; 12];
    chroma[9] = 1.0;  // A
    chroma[0] = 1.0;  // C
    chroma[4] = 1.0;  // E
    let (best, score) = best_chord_template(&chroma);
    assert_eq!(best, 12 + 9, "A minor (template idx 21) should win, got {}", best);
    assert!(score > 0.99);
}

#[test]
fn chordification_snaps_off_chord_partial_toward_chord_tone() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Chordification);

    let n = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    bins[40] = Complex::new(1.0, 0.0); // arbitrary bin

    // Chromagram = pure C major: C, E, G all max.
    let chroma_arr: [f32; 12] = {
        let mut a = [0.0_f32; 12];
        a[0] = 1.0; a[4] = 1.0; a[7] = 1.0;
        a
    };

    let mut ctx = ctx_default();
    ctx.chromagram = Some(&chroma_arr);

    let amount      = vec![1.0_f32; n];
    let threshold   = vec![0.5_f32; n];
    let stability   = vec![0.0_f32; n];
    let spread      = vec![1.0_f32; n];
    let coefficient = vec![0.0_f32; n];
    let mix         = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0_f32; n];

    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curves, &mut sup, None, &ctx,
    );

    // The original bin should be reduced; some bin in the C/E/G class above
    // it should be increased.
    assert!(bins[40].norm() < 0.99, "off-chord partial must be attenuated, got {}", bins[40].norm());
}

#[test]
fn companding_attenuates_harmonic_class_when_coefficient_high() {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Companding);

    let n = 1025;
    let mut bins: Vec<Complex<f32>> = vec![Complex::new(0.01, 0.0); n];
    bins[50]  = Complex::new(1.0, 0.0);
    bins[100] = Complex::new(0.5, 0.0);
    bins[333] = Complex::new(0.7, 0.0);

    let snapshot = bins.clone();

    let groups_arr: [HarmonicGroup; 1] = [HarmonicGroup {
        fundamental_hz:  50.0 * 48_000.0 / 2048.0,
        harmonic_count:  2,
        harmonic_bins:   { let mut b = [0u16; 16]; b[0] = 50; b[1] = 100; b },
        total_magnitude: 1.5,
    }];
    let mut ctx = ctx_default();
    ctx.harmonic_groups = Some(&groups_arr);

    let amount      = vec![1.0_f32; n];
    let threshold   = vec![0.0_f32; n];
    let stability   = vec![0.0_f32; n];
    let spread      = vec![0.0_f32; n];
    let coefficient = vec![2.0_f32; n];
    let mix         = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![
        &amount, &threshold, &stability, &spread, &coefficient, &mix,
    ];
    let mut sup = vec![0.0_f32; n];

    m.process(
        0, StereoLink::Linked, FxChannelTarget::All,
        &mut bins, None, &curves, &mut sup, None, &ctx,
    );

    assert!(
        bins[100].norm() < snapshot[100].norm() * 0.95,
        "harmonic bin 100 must be attenuated, got {} vs {}",
        bins[100].norm(), snapshot[100].norm(),
    );
    assert!(
        (bins[333].norm() - snapshot[333].norm()).abs() < 1e-3,
        "inharmonic bin 333 must be untouched, got {} vs {}",
        bins[333].norm(), snapshot[333].norm(),
    );
}

// ── Pitch source / chord snap push (pitch hub, Task 2) ───────────────────────

use std::sync::{Arc, Mutex};
use spectral_forge::dsp::fx_matrix::FxMatrix;
use spectral_forge::dsp::pitch_hub::{ChordSnap, PitchSource};

/// Records the pitch settings FxMatrix pushes into it.
struct PitchSpy {
    seen: Arc<Mutex<(PitchSource, ChordSnap)>>,
}
impl SpectralModule for PitchSpy {
    fn process(
        &mut self,
        _channel: usize,
        _stereo_link: StereoLink,
        _target: FxChannelTarget,
        _bins: &mut [Complex<f32>],
        _sidechain: Option<&[f32]>,
        _curves: &[&[f32]],
        suppression_out: &mut [f32],
        _physics: Option<&mut spectral_forge::dsp::bin_physics::BinPhysics>,
        _ctx: &ModuleContext<'_>,
    ) {
        suppression_out.fill(0.0);
    }
    fn reset(&mut self, _sample_rate: f32, _fft_size: usize) {}
    fn module_type(&self) -> ModuleType { ModuleType::Harmony }
    fn num_curves(&self) -> usize { 0 }
    fn set_pitch_source(&mut self, s: PitchSource) { self.seen.lock().unwrap().0 = s; }
    fn set_chord_snap(&mut self, s: ChordSnap) { self.seen.lock().unwrap().1 = s; }
}

#[test]
fn harmony_module_stores_pitch_source_and_snap() {
    let mut m = HarmonyModule::new();
    assert_eq!(m.pitch_source(), PitchSource::Spectrum);
    assert_eq!(m.chord_snap(), ChordSnap::ByBin);
    SpectralModule::set_pitch_source(&mut m, PitchSource::SidechainNotes);
    SpectralModule::set_chord_snap(&mut m, ChordSnap::ByNote);
    assert_eq!(m.pitch_source(), PitchSource::SidechainNotes);
    assert_eq!(m.chord_snap(), ChordSnap::ByNote);
}

#[test]
fn fx_matrix_pushes_pitch_source_and_snap_to_harmony_slots() {
    let mut types = [ModuleType::Empty; 9];
    types[8] = ModuleType::Master;
    let mut fm = FxMatrix::new(48_000.0, 2048, &types);
    let seen: Vec<_> = (0..2)
        .map(|_| Arc::new(Mutex::new((PitchSource::Spectrum, ChordSnap::ByBin))))
        .collect();
    fm.slots[1] = Some(Box::new(PitchSpy { seen: seen[0].clone() }));
    fm.slots[4] = Some(Box::new(PitchSpy { seen: seen[1].clone() }));

    let mut sources = [PitchSource::Spectrum; 9];
    let mut snaps = [ChordSnap::ByBin; 9];
    sources[1] = PitchSource::Notes;
    snaps[1] = ChordSnap::ByNote;
    sources[4] = PitchSource::Midi;
    fm.set_pitch_sources(&sources);
    fm.set_chord_snaps(&snaps);

    assert_eq!(*seen[0].lock().unwrap(), (PitchSource::Notes, ChordSnap::ByNote));
    assert_eq!(*seen[1].lock().unwrap(), (PitchSource::Midi, ChordSnap::ByBin));
}

// ── Chordification By bin follows the pitch hub ──────────────────────────────────────────────

use spectral_forge::dsp::modules::harmony_helpers::CHORD_TEMPLATES_24;
use spectral_forge::dsp::pitch_hub::{HubRequests, PitchHub};

const N: usize = 1025;
const BIN_HZ: f32 = 48_000.0 / 2048.0;

/// Today's `process_chordification`, copied verbatim from before the hub (the test oracle).
fn old_chordification(bins: &mut [Complex<f32>], curves: &[&[f32]], ctx: &ModuleContext) {
    let n = 1025;
    let chroma = match ctx.chromagram {
        Some(c) => c,
        None => return,
    };
    let (chord_idx, _score) = best_chord_template(chroma);
    let chord = &CHORD_TEMPLATES_24[chord_idx];

    let amount    = curves.get(0).copied().unwrap_or(&[]);
    let threshold = curves.get(1).copied().unwrap_or(&[]);
    let spread    = curves.get(3).copied().unwrap_or(&[]);
    let mix       = curves.get(5).copied().unwrap_or(&[]);
    let bin_freq = ctx.sample_rate / ctx.fft_size as f32;
    for k in 1..n {
        let mag = bins[k].norm();
        let thr = threshold.get(k).copied().unwrap_or(0.0);
        if mag < thr { continue; }
        let amt = amount.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        if amt < 1e-9 { continue; }
        let f = match ctx.instantaneous_freq {
            Some(if_buf) => if_buf.get(k).copied().unwrap_or(0.0),
            None => k as f32 * bin_freq,
        };
        if f < 27.5 { continue; }
        let midi = 12.0 * (f / 440.0).log2() + 69.0;
        let pc = ((midi.round() as i32).rem_euclid(12)) as usize;
        if chord[pc] > 0.5 { continue; }
        let mut nearest_d = 12_i32;
        for cpc in 0..12 {
            if chord[cpc] < 0.5 { continue; }
            let d = ((pc as i32 - cpc as i32) + 6).rem_euclid(12) - 6;
            if d.abs() < nearest_d.abs() { nearest_d = d; }
        }
        let delta_semitones = -(nearest_d as f32);
        let s = spread.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        let snap = amt * s;
        let new_midi = midi + snap * delta_semitones;
        let new_freq = 440.0 * 2.0_f32.powf((new_midi - 69.0) / 12.0);
        let target_bin = (new_freq / bin_freq + 0.5) as usize;
        if target_bin == 0 || target_bin >= n - 1 { continue; }
        if target_bin == k { continue; }
        let mix_v = mix.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        let original = bins[k];
        bins[k] = original * (1.0 - mix_v);
        bins[target_bin] += original * mix_v;
    }
}

struct Curves {
    amount: Vec<f32>,
    threshold: Vec<f32>,
    stability: Vec<f32>,
    spread: Vec<f32>,
    coefficient: Vec<f32>,
    mix: Vec<f32>,
}

impl Curves {
    fn flat(amount: f32, threshold: f32, spread: f32, mix: f32) -> Self {
        Self {
            amount: vec![amount; N],
            threshold: vec![threshold; N],
            stability: vec![0.0; N],
            spread: vec![spread; N],
            coefficient: vec![0.0; N],
            mix: vec![mix; N],
        }
    }
    fn refs(&self) -> Vec<&[f32]> {
        vec![&self.amount, &self.threshold, &self.stability, &self.spread, &self.coefficient, &self.mix]
    }
}

fn chord_module() -> HarmonyModule {
    let mut m = HarmonyModule::new();
    m.reset(48_000.0, 2048);
    m.set_mode(HarmonyMode::Chordification);
    m
}

fn run(m: &mut HarmonyModule, ch: usize, bins: &mut [Complex<f32>], curves: &Curves, ctx: &ModuleContext) {
    let mut sup = vec![0.0_f32; N];
    m.process(ch, StereoLink::Linked, FxChannelTarget::All, bins, None, &curves.refs(), &mut sup, None, ctx);
}

/// A busy, deterministic spectrum with an IF buffer that puts every bin off its own centre.
fn busy_fixture() -> (Vec<Complex<f32>>, Vec<f32>) {
    let mut bins = vec![Complex::new(0.0_f32, 0.0); N];
    let mut if_buf = vec![0.0_f32; N];
    for k in 1..N - 1 {
        let ph = (k as f32 * 0.37).sin() * 3.0;
        let mag = ((k * 7919) % 101) as f32 / 40.0;
        bins[k] = Complex::from_polar(mag, ph);
        if_buf[k] = (k as f32 + ((k * 31) % 17) as f32 / 17.0 - 0.5) * BIN_HZ;
    }
    (bins, if_buf)
}

fn bits(b: &[Complex<f32>]) -> Vec<(u32, u32)> {
    b.iter().map(|c| (c.re.to_bits(), c.im.to_bits())).collect()
}

/// A hub whose MIDI target is the given held keys.
fn midi_hub(keys: &[usize]) -> PitchHub {
    let mut h = PitchHub::new();
    h.begin_block(HubRequests { midi: true, ..Default::default() });
    let mut held = [false; 128];
    for &k in keys {
        held[k] = true;
    }
    h.update_midi(&held);
    h
}

#[test]
fn spectrum_by_bin_is_bit_identical_to_before() {
    let (bins0, if_buf) = busy_fixture();
    let mut curves = Curves::flat(0.8, 0.3, 0.7, 0.6);
    for k in 0..N {
        curves.amount[k] = 0.4 + 0.6 * ((k % 13) as f32 / 12.0);
        curves.spread[k] = 0.3 + 0.7 * ((k % 7) as f32 / 6.0);
        curves.mix[k] = 0.5 + 0.5 * ((k % 5) as f32 / 4.0);
    }
    let chromas: [&[usize]; 4] = [&[0, 4, 7], &[9, 0, 4], &[6, 10, 1], &[2, 5, 9, 0]];
    for pcs in chromas {
        let mut chroma = [0.0_f32; 12];
        for &p in pcs {
            chroma[p] = 1.0;
        }
        // Oracle: today's function on the chromagram.
        let mut ctx = ctx_with_if(&if_buf);
        ctx.chromagram = Some(&chroma);
        let mut want = bins0.clone();
        old_chordification(&mut want, &curves.refs(), &ctx);
        assert_ne!(bits(&want), bits(&bins0), "the fixture must make the snap move something");

        // Hub path: Spectrum source, the hub's Spectrum target.
        let mut hub = PitchHub::new();
        hub.begin_block(HubRequests { spectrum: true, ..Default::default() });
        hub.update_spectrum(0, &chroma);
        let mut hub_ctx = ctx_with_if(&if_buf);
        hub_ctx.chromagram = Some(&chroma);
        hub_ctx.pitch = Some(&hub);
        let mut m = chord_module();
        let mut got = bins0.clone();
        run(&mut m, 0, &mut got, &curves, &hub_ctx);
        assert_eq!(bits(&got), bits(&want), "hub path, chroma {pcs:?}");

        // No hub (unit-test context): the chromagram path, still identical.
        let mut m = chord_module();
        let mut got = bins0.clone();
        run(&mut m, 0, &mut got, &curves, &ctx);
        assert_eq!(bits(&got), bits(&want), "chromagram fallback, chroma {pcs:?}");
    }
}

/// The D5 bin of the 48 kHz / 2048 grid and the C5 bin the snap should move it to.
const D5_BIN: usize = 100;
const D5_HZ: f32 = 587.33;
const C5_BIN: usize = 22; // 523.25 Hz / 23.4375

fn d5_bins() -> (Vec<Complex<f32>>, Vec<f32>) {
    let mut bins = vec![Complex::new(0.0_f32, 0.0); N];
    bins[D5_BIN] = Complex::new(1.0, 0.5);
    let mut if_buf = vec![0.0_f32; N];
    if_buf[D5_BIN] = D5_HZ;
    (bins, if_buf)
}

#[test]
fn midi_target_snaps_toward_held_pitch_classes() {
    let (bins0, if_buf) = d5_bins();
    let hub = midi_hub(&[60]); // C only
    let mut ctx = ctx_with_if(&if_buf);
    ctx.pitch = Some(&hub);
    let mut m = chord_module();
    SpectralModule::set_pitch_source(&mut m, PitchSource::Midi);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &Curves::flat(1.0, 0.0, 1.0, 1.0), &ctx);
    assert_eq!(bins[D5_BIN].norm(), 0.0, "the off-target bin is emptied (mix 1)");
    assert_eq!(bins[C5_BIN], bins0[D5_BIN], "and lands on C5, no chromagram involved");
}

#[test]
fn no_target_is_passthrough() {
    // [RF 3] MIDI selected, no key held: bins unchanged; keys pressed: snapping on the next call.
    let (bins0, if_buf) = d5_bins();
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let mut m = chord_module();
    SpectralModule::set_pitch_source(&mut m, PitchSource::Midi);

    let empty = midi_hub(&[]);
    let mut ctx = ctx_with_if(&if_buf);
    ctx.pitch = Some(&empty);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &curves, &ctx);
    assert_eq!(bits(&bins), bits(&bins0), "no keys held: pass-through");

    // No hub at all behaves the same for a non-Spectrum source.
    let mut no_hub = ctx_with_if(&if_buf);
    no_hub.pitch = None;
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &curves, &no_hub);
    assert_eq!(bits(&bins), bits(&bins0), "no hub: pass-through");

    let held = midi_hub(&[60]);
    ctx.pitch = Some(&held);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &curves, &ctx);
    assert_eq!(bins[C5_BIN], bins0[D5_BIN], "key held: snapping");
}

#[test]
fn source_switch_has_no_stale_chord() {
    // [RF 1] A slot switched from MIDI to Notes does not keep snapping to the MIDI chord: it snaps
    // to the Notes target, or (none there) fades the old snap for one hop and then passes through.
    let (bins0, if_buf) = d5_bins();
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);

    // (a) The new source has no target.
    let hub = midi_hub(&[60]);
    let mut ctx = ctx_with_if(&if_buf);
    ctx.pitch = Some(&hub);
    let mut m = chord_module();
    SpectralModule::set_pitch_source(&mut m, PitchSource::Midi);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &curves, &ctx);
    assert_eq!(bins[C5_BIN], bins0[D5_BIN]);
    SpectralModule::set_pitch_source(&mut m, PitchSource::Notes);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &curves, &ctx); // the fade hop
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &curves, &ctx);
    assert_eq!(bits(&bins), bits(&bins0), "stale MIDI chord one hop after the switch");

    // (b) The new source has another chord: D is in it, so the D5 bin is left alone.
    let mut hub = PitchHub::new();
    hub.begin_block(HubRequests { midi: true, notes: true, ..Default::default() });
    let mut held = [false; 128];
    held[60] = true;
    hub.update_midi(&held);
    // Make the Notes target D major by driving the chord logic with D F# A notes.
    use spectral_forge::dsp::note_tracker::Note;
    use spectral_forge::dsp::partial_tracker::PartialState;
    let n = |f: f32| Note { f0_hz: f, level_db: -20.0, confidence: 0.9, age: 50, state: PartialState::Active, ..Note::EMPTY };
    let d_major = [n(146.83), n(185.0), n(220.0)];
    for _ in 0..80 {
        hub.begin_block(HubRequests { midi: true, notes: true, ..Default::default() });
        hub.update_midi(&held);
        hub.update_notes(PitchSource::Notes, 0, &d_major, &[]);
    }
    assert!(hub.target(PitchSource::Notes, 0).is_some(), "Notes target for the fixture");
    let mut ctx = ctx_with_if(&if_buf);
    ctx.pitch = Some(&hub);
    let mut m = chord_module();
    SpectralModule::set_pitch_source(&mut m, PitchSource::Midi);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &curves, &ctx);
    assert_eq!(bins[C5_BIN], bins0[D5_BIN], "MIDI: C only, D5 moves to C5");
    SpectralModule::set_pitch_source(&mut m, PitchSource::Notes);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &curves, &ctx);
    assert_eq!(bits(&bins), bits(&bins0), "Notes: D5 is a chord tone of D major, left alone");
}

#[test]
fn target_loss_fades_over_one_hop() {
    // Spec 5.5: when the target goes from some to none the snap does not stop dead: the next hop
    // snaps at half weight with the last target, then nothing.
    let (bins0, if_buf) = d5_bins();
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let mut m = chord_module();
    SpectralModule::set_pitch_source(&mut m, PitchSource::Midi);

    let held = midi_hub(&[60]);
    let mut ctx = ctx_with_if(&if_buf);
    ctx.pitch = Some(&held);
    let mut full = bins0.clone();
    run(&mut m, 0, &mut full, &curves, &ctx);
    assert_eq!(full[C5_BIN].norm(), bins0[D5_BIN].norm());

    let none = midi_hub(&[]);
    ctx.pitch = Some(&none);
    let mut fade = bins0.clone();
    run(&mut m, 0, &mut fade, &curves, &ctx);
    let want_half = bins0[D5_BIN] * 0.5;
    assert_eq!(fade[C5_BIN], want_half, "half of the energy has moved");
    assert_eq!(fade[D5_BIN], want_half, "and half stayed");

    let mut after = bins0.clone();
    run(&mut m, 0, &mut after, &curves, &ctx);
    assert_eq!(bits(&after), bits(&bins0), "then pass-through");

    // The two channels fade independently.
    let mut m = chord_module();
    SpectralModule::set_pitch_source(&mut m, PitchSource::Midi);
    ctx.pitch = Some(&held);
    let mut b = bins0.clone();
    run(&mut m, 0, &mut b, &curves, &ctx);
    ctx.pitch = Some(&none);
    let mut b = bins0.clone();
    run(&mut m, 1, &mut b, &curves, &ctx);
    assert_eq!(bits(&b), bits(&bins0), "channel 1 never had a target, so nothing to fade");
}

#[test]
fn amount_zero_clears_the_fade_state() {
    // The AMOUNT = 0 early return must not leave the last chord armed: when AMOUNT rises again
    // with no target there is nothing to fade in.
    let (bins0, if_buf) = d5_bins();
    let on = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let off = Curves::flat(0.0, 0.0, 1.0, 1.0);
    let mut m = chord_module();
    SpectralModule::set_pitch_source(&mut m, PitchSource::Midi);

    let held = midi_hub(&[60]);
    let mut ctx = ctx_with_if(&if_buf);
    ctx.pitch = Some(&held);
    let mut b = bins0.clone();
    run(&mut m, 0, &mut b, &on, &ctx); // arms the fade state with the C chord

    let none = midi_hub(&[]);
    ctx.pitch = Some(&none);
    let mut b = bins0.clone();
    run(&mut m, 0, &mut b, &off, &ctx); // AMOUNT 0: early return
    assert_eq!(bits(&b), bits(&bins0));

    let mut b = bins0.clone();
    run(&mut m, 0, &mut b, &on, &ctx); // AMOUNT back up, still no target
    assert_eq!(bits(&b), bits(&bins0), "a stale chord faded in after AMOUNT came back");
}

// ── Chordification By note ───────────────────────────────────────────────────────────────────

use spectral_forge::dsp::note_tracker::Note;
use spectral_forge::dsp::partial_tracker::{Partial, PartialState};

const SR: f32 = 48_000.0;
const FFT: usize = 2048;
const HOP: usize = FFT / 4;

fn partial(id: u32, freq_hz: f32, low_k: u32, high_k: u32) -> Partial {
    Partial {
        id,
        freq_hz,
        amp: 0.1,
        slope_hz_s: 0.0,
        age: 20,
        state: PartialState::Active,
        noisiness: 0.0,
        low_k,
        high_k,
    }
}

/// A note whose harmonic `h` (1-based) is the partial with `ids[h - 1]` (`None` = absent).
fn note(id: u32, f0_hz: f32, state: PartialState, ids: &[Option<u32>]) -> Note {
    let mut members = [0u32; 32];
    for (i, m) in ids.iter().enumerate() {
        members[i] = m.map_or(0, |p| p + 1);
    }
    Note { id, f0_hz, level_db: -20.0, confidence: 0.9, age: 50, state, members, ..Note::EMPTY }
}

fn by_note_module(src: PitchSource) -> HarmonyModule {
    let mut m = chord_module();
    SpectralModule::set_pitch_source(&mut m, src);
    SpectralModule::set_chord_snap(&mut m, ChordSnap::ByNote);
    m
}

/// `f0` shifted by `cents`.
fn detuned(f0: f32, cents: f32) -> f32 {
    f0 * 2.0_f32.powf(cents / 1200.0)
}

/// Spectrum of a Hann-windowed tone of `nh` harmonics of `f0` (frame starting at sample `t0`),
/// with the matching partials (Voronoi spans) and one Active note.
fn harmonic_frame(f0: f32, nh: usize, t0: usize) -> (Vec<Complex<f32>>, Vec<Partial>, Note) {
    use realfft::RealFftPlanner;
    let w = |n: usize| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * n as f32 / FFT as f32).cos();
    let mut frame = vec![0.0_f32; FFT];
    for (n, o) in frame.iter_mut().enumerate() {
        let t = (t0 + n) as f64;
        let mut s = 0.0_f64;
        for h in 1..=nh {
            s += 0.2 * (2.0 * std::f64::consts::PI * (f0 as f64 * h as f64) * t / SR as f64).sin();
        }
        *o = s as f32 * w(n);
    }
    let mut spec = vec![Complex::new(0.0_f32, 0.0); FFT / 2 + 1];
    RealFftPlanner::<f32>::new().plan_fft_forward(FFT).process(&mut frame, &mut spec).unwrap();
    let mut partials = Vec::new();
    let mut ids = Vec::new();
    for h in 1..=nh {
        let f = f0 * h as f32;
        let lo_f = if h == 1 { 0.0 } else { f0 * (h as f32 - 0.5) };
        let hi_f = f0 * (h as f32 + 0.5);
        let low_k = ((lo_f / BIN_HZ).ceil() as u32).max(1);
        let high_k = (hi_f / BIN_HZ).floor() as u32;
        partials.push(partial(h as u32 - 1, f, low_k, high_k));
        ids.push(Some(h as u32 - 1));
    }
    (spec, partials, note(7, f0, PartialState::Active, &ids))
}

/// Magnitude centroid (in bins) of `bins` around `centre_hz`, +- `half` bins.
fn centroid(bins: &[Complex<f32>], centre_hz: f32, half: usize) -> f32 {
    let c = (centre_hz / BIN_HZ).round() as usize;
    let (mut num, mut den) = (0.0_f32, 0.0_f32);
    for k in c - half..=c + half {
        num += k as f32 * bins[k].norm();
        den += bins[k].norm();
    }
    num / den
}

#[test]
fn by_note_keeps_harmonic_ratios() {
    let f0 = detuned(220.0, 50.0);
    let (bins0, partials, n) = harmonic_frame(f0, 6, 0);
    let notes = [n];
    let hub = midi_hub(&[57]); // A only
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    ctx.pitch = Some(&hub);
    let mut m = by_note_module(PitchSource::Midi);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &Curves::flat(1.0, 0.0, 1.0, 1.0), &ctx);
    for h in 1..=6 {
        let want = 220.0 * h as f32 / BIN_HZ;
        let before = centroid(&bins0, f0 * h as f32, 4);
        let after = centroid(&bins, 220.0 * h as f32, 4);
        assert!(
            (before - f0 * h as f32 / BIN_HZ).abs() < 0.2,
            "harmonic {h}: the fixture itself is off ({before})"
        );
        assert!((after - want).abs() < 0.5, "harmonic {h}: centroid {after} bins, want {want}");
    }
}

#[test]
fn note_on_a_chord_tone_is_not_moved() {
    let (bins0, partials, n) = harmonic_frame(220.0, 6, 0);
    let notes = [n];
    let hub = midi_hub(&[57]);
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    ctx.pitch = Some(&hub);
    let mut m = by_note_module(PitchSource::Midi);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &Curves::flat(1.0, 0.0, 1.0, 1.0), &ctx);
    assert_eq!(bits(&bins), bits(&bins0));
}

#[test]
fn coasting_note_is_not_moved() {
    for state in [PartialState::Coasting, PartialState::Dying] {
        let (bins0, partials, mut n) = harmonic_frame(detuned(220.0, 50.0), 6, 0);
        n.state = state;
        let notes = [n];
        let hub = midi_hub(&[57]);
        let mut ctx = ctx_default();
        ctx.partials = Some(&partials);
        ctx.notes = Some(&notes);
        ctx.pitch = Some(&hub);
        let mut m = by_note_module(PitchSource::Midi);
        let mut bins = bins0.clone();
        run(&mut m, 0, &mut bins, &Curves::flat(1.0, 0.0, 1.0, 1.0), &ctx);
        assert_eq!(bits(&bins), bits(&bins0), "{state:?}");
    }
}

/// One partial of harmonic 10 of a note 40 cents flat of A3, a one-bin span at bin 100.
/// r = 2^(40/1200) puts bin 100 at 102.337: bins 102 (0.663) and 103 (0.337).
fn dest_fixture() -> (Vec<Complex<f32>>, [Partial; 1], [Note; 1], f32) {
    let f0 = detuned(220.0, -40.0);
    let partials = [partial(3, 100.0 * BIN_HZ, 100, 100)];
    let mut ids = [None; 10];
    ids[9] = Some(3);
    let notes = [note(1, f0, PartialState::Active, &ids)];
    let mut bins = vec![Complex::new(0.0_f32, 0.0); N];
    bins[100] = Complex::new(1.0, 0.5);
    bins[102] = Complex::new(0.3, -0.2);
    bins[103] = Complex::new(-0.1, 0.4);
    (bins, partials, notes, f0)
}

#[test]
fn moved_energy_adds_at_destination() {
    let (bins0, partials, notes, f0) = dest_fixture();
    let hub = midi_hub(&[57]);
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    ctx.pitch = Some(&hub);
    let mut m = by_note_module(PitchSource::Midi);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &Curves::flat(1.0, 0.0, 1.0, 1.0), &ctx);

    // The documented placement: the (-1)^k frame-centre alternation is taken out before the
    // linear split and put back at the destination bin; the rotation is wrap(h * theta).
    let r = 2.0_f32.powf(40.0 / 1200.0);
    let theta = std::f32::consts::TAU * f0 * (r - 1.0) * HOP as f32 / SR;
    let rot = Complex::from_polar(1.0, spectral_forge::dsp::plpv::principal_arg(10.0 * theta));
    let x = 100.0 * r;
    let frac = x - x.floor();
    let moved = bins0[100] * rot;
    let want102 = bins0[102] + moved * (1.0 - frac);       // 100 -> 102: same parity
    let want103 = bins0[103] - moved * frac;               // 100 -> 103: opposite parity
    assert_eq!(bins[100], Complex::new(0.0, 0.0), "mix 1: the source bin is emptied");
    // (f0 and r come from f32 pow / log2 round trips: a few 1e-5 of slack.)
    assert!((bins[102] - want102).norm() < 1e-4, "102: {:?} want {:?}", bins[102], want102);
    assert!((bins[103] - want103).norm() < 1e-4, "103: {:?} want {:?}", bins[103], want103);

    // MIX 0.25 keeps three quarters of the source.
    let mut m = by_note_module(PitchSource::Midi);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &Curves::flat(1.0, 0.0, 1.0, 0.25), &ctx);
    assert!((bins[100] - bins0[100] * 0.75).norm() < 1e-6);
    assert!((bins[102] - (bins0[102] + moved * (0.25 * (1.0 - frac)))).norm() < 1e-4);
}

#[test]
fn shared_partial_moves_with_the_lower_note() {
    // Octave partial shared by a low note (40 cents flat of A3) and a high note (30 cents sharp
    // of A4): it belongs to the lower one whichever way round the notes arrive.
    let partials = [
        partial(0, 10.0 * BIN_HZ, 10, 10),   // low note only
        partial(5, 40.0 * BIN_HZ, 40, 40),   // shared: low note's h2, high note's h1
        partial(9, 80.0 * BIN_HZ, 80, 80),   // high note only
    ];
    let low = note(1, detuned(220.0, -40.0), PartialState::Active, &[Some(0), Some(5)]);
    let high = note(2, detuned(440.0, 30.0), PartialState::Active, &[Some(5), Some(9)]);
    let hub = midi_hub(&[57]);
    for notes in [[low, high], [high, low]] {
        let mut ctx = ctx_default();
        ctx.partials = Some(&partials);
        ctx.notes = Some(&notes);
        ctx.pitch = Some(&hub);
        let mut bins0 = vec![Complex::new(0.0_f32, 0.0); N];
        bins0[40] = Complex::new(1.0, 0.0);
        let mut m = by_note_module(PitchSource::Midi);
        let mut bins = bins0.clone();
        run(&mut m, 0, &mut bins, &Curves::flat(1.0, 0.0, 1.0, 1.0), &ctx);
        // Low note: +40 cents -> 40 * 1.0234 = 40.93, bins 40 (0.07) and 41 (0.93).
        // High note would have gone -30 cents -> 39.3, bins 39 (0.7) and 40 (0.3).
        assert_eq!(bins[39].norm(), 0.0, "moved by the higher note");
        assert!(bins[41].norm() > 0.9, "not moved by the lower note: {:?}", bins[41]);
    }
}

#[test]
fn phase_accumulator_stays_wrapped() {
    let (bins0, partials, notes, f0) = dest_fixture();
    let hub = midi_hub(&[57]);
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    ctx.pitch = Some(&hub);
    let mut m = by_note_module(PitchSource::Midi);
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let r = 2.0_f64.powf(40.0 / 1200.0);
    let step = std::f64::consts::TAU * f0 as f64 * (r - 1.0) * HOP as f64 / SR as f64;
    let mut exact = 0.0_f64;
    let mut last = 0.0_f32;
    for hop in 0..10_000 {
        let mut bins = bins0.clone();
        run(&mut m, 0, &mut bins, &curves, &ctx);
        let theta = m.note_phase(0, 1).expect("the note has an accumulator");
        assert!(theta > -std::f32::consts::PI - 1e-6 && theta <= std::f32::consts::PI + 1e-6,
            "hop {hop}: theta {theta} left (-pi, pi]");
        exact += step;
        let want = exact.rem_euclid(std::f64::consts::TAU);
        let d = ((theta as f64 - want) + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        assert!(d.abs() < 0.05, "hop {hop}: theta {theta} drifted from {want}");
        last = theta;
    }
    assert!(last != 0.0);
    assert!(m.note_phase(1, 1).is_none(), "channel 1 has its own table");
}

#[test]
fn note_phase_is_dropped_with_its_note_and_new_notes_start_at_zero() {
    let (bins0, partials, notes, _) = dest_fixture();
    let hub = midi_hub(&[57]);
    let mut m = by_note_module(PitchSource::Midi);
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    ctx.pitch = Some(&hub);
    for _ in 0..5 {
        let mut b = bins0.clone();
        run(&mut m, 0, &mut b, &curves, &ctx);
    }
    assert!(m.note_phase(0, 1).unwrap().abs() > 0.0);
    // The note disappears: its accumulator goes.
    let empty: [Note; 0] = [];
    ctx.notes = Some(&empty);
    let mut b = bins0.clone();
    run(&mut m, 0, &mut b, &curves, &ctx);
    assert!(m.note_phase(0, 1).is_none());
    // A note with the same id again starts from zero: its first hop is one step.
    ctx.notes = Some(&notes);
    let mut b = bins0.clone();
    run(&mut m, 0, &mut b, &curves, &ctx);
    let mut fresh = by_note_module(PitchSource::Midi);
    let mut b = bins0.clone();
    run(&mut fresh, 0, &mut b, &curves, &ctx);
    assert_eq!(m.note_phase(0, 1), fresh.note_phase(0, 1));
}

#[test]
fn by_note_without_notes_is_passthrough() {
    let (bins0, partials, notes, _) = dest_fixture();
    let hub = midi_hub(&[57]);
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let empty: [Note; 0] = [];
    for (p, n) in [
        (Some(&partials[..]), None),
        (None, Some(&notes[..])),
        (Some(&partials[..]), Some(&empty[..])),
        (None, None),
    ] {
        let mut ctx = ctx_default();
        ctx.partials = p;
        ctx.notes = n;
        ctx.pitch = Some(&hub);
        let mut m = by_note_module(PitchSource::Midi);
        let mut bins = bins0.clone();
        run(&mut m, 0, &mut bins, &curves, &ctx);
        assert_eq!(bits(&bins), bits(&bins0));
    }
}

#[test]
fn by_note_follows_the_curves() {
    let (bins0, partials, notes, _) = dest_fixture();
    let hub = midi_hub(&[57]);
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    ctx.pitch = Some(&hub);
    let go = |curves: &Curves| {
        let mut m = by_note_module(PitchSource::Midi);
        let mut bins = bins0.clone();
        run(&mut m, 0, &mut bins, curves, &ctx);
        bins
    };
    // AMOUNT 0 at the f0 bin: nothing moves (the bin-100 value is not what is read).
    assert_eq!(bits(&go(&Curves::flat(0.0, 0.0, 1.0, 1.0))), bits(&bins0));
    // SPREAD 0: nothing moves.
    assert_eq!(bits(&go(&Curves::flat(1.0, 0.0, 0.0, 1.0))), bits(&bins0));
    // MIX 0: nothing moves.
    assert_eq!(bits(&go(&Curves::flat(1.0, 0.0, 1.0, 0.0))), bits(&bins0));
    // THRESHOLD above the note's level (-20 dBFS = 0.1 * 2048/4 = 51 bin units): nothing moves.
    assert_eq!(bits(&go(&Curves::flat(1.0, 60.0, 1.0, 1.0))), bits(&bins0));
    assert_ne!(bits(&go(&Curves::flat(1.0, 40.0, 1.0, 1.0))), bits(&bins0));
    // AMOUNT 0.01 moves 0.4 cents: under the 1 cent floor.
    assert_eq!(bits(&go(&Curves::flat(0.01, 0.0, 1.0, 1.0))), bits(&bins0));
}

#[test]
fn by_note_fades_over_one_hop_when_the_target_is_lost() {
    let (bins0, partials, notes, _) = dest_fixture();
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let held = midi_hub(&[57]);
    let none = midi_hub(&[]);
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    let mut m = by_note_module(PitchSource::Midi);
    ctx.pitch = Some(&held);
    let mut b = bins0.clone();
    run(&mut m, 0, &mut b, &curves, &ctx);
    assert_eq!(b[100].norm(), 0.0);
    ctx.pitch = Some(&none);
    let mut fade = bins0.clone();
    run(&mut m, 0, &mut fade, &curves, &ctx);
    assert!((fade[100] - bins0[100] * 0.5).norm() < 1e-6, "half stays: {:?}", fade[100]);
    let mut after = bins0.clone();
    run(&mut m, 0, &mut after, &curves, &ctx);
    assert_eq!(bits(&after), bits(&bins0), "then pass-through");
    assert!(m.note_phase(0, 1).is_none(), "and the accumulators are gone");
}

#[test]
fn changing_the_snap_clears_the_note_phases() {
    let (bins0, partials, notes, _) = dest_fixture();
    let hub = midi_hub(&[57]);
    let mut m = by_note_module(PitchSource::Midi);
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    ctx.pitch = Some(&hub);
    for _ in 0..5 {
        let mut b = bins0.clone();
        run(&mut m, 0, &mut b, &curves, &ctx);
    }
    assert!(m.note_phase(0, 1).is_some());
    // Setting the same snap again keeps the accumulator.
    SpectralModule::set_chord_snap(&mut m, ChordSnap::ByNote);
    assert!(m.note_phase(0, 1).is_some(), "an unchanged snap must not reset");
    // A real change drops it, so By note starts from zero when it returns.
    SpectralModule::set_chord_snap(&mut m, ChordSnap::ByBin);
    assert!(m.note_phase(0, 1).is_none(), "the old snap's phases are gone");
    SpectralModule::set_chord_snap(&mut m, ChordSnap::ByNote);
    assert!(m.note_phase(0, 1).is_none());
}

#[test]
fn by_note_writes_the_phase_plpv_will_read() {
    // With PLPV on the pipeline rebuilds every bin from |bin| and ctx.unwrapped_phase, so the
    // moved bins must carry their phase there.
    use std::cell::Cell;
    let (bins0, partials, notes, _) = dest_fixture();
    let hub = midi_hub(&[57]);
    let cells: Vec<Cell<f32>> = bins0.iter().map(|_| Cell::new(0.0)).collect();
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    ctx.pitch = Some(&hub);
    ctx.unwrapped_phase = Some(&cells);
    let mut m = by_note_module(PitchSource::Midi);
    let mut bins = bins0.clone();
    run(&mut m, 0, &mut bins, &Curves::flat(1.0, 0.0, 1.0, 1.0), &ctx);
    for k in [102usize, 103] {
        assert!((cells[k].get() - bins[k].arg()).abs() < 1e-6, "bin {k}");
    }
    for (k, c) in cells.iter().enumerate() {
        if k != 102 && k != 103 {
            assert_eq!(c.get(), 0.0, "bin {k} untouched");
        }
    }
}

/// Runs `x` through a Hann/Hann STFT (hop N/4) with the module between, optionally the way the
/// pipeline's PLPV stage treats the bins afterwards (phase replaced by the unwrapped-phase cell).
fn stft_through(
    m: &mut HarmonyModule,
    x: &[f32],
    partials: &[Partial],
    notes: &[Note],
    hub: &PitchHub,
    plpv: bool,
) -> Vec<f32> {
    use realfft::RealFftPlanner;
    use std::cell::Cell;
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(FFT);
    let inv = planner.plan_fft_inverse(FFT);
    let w: Vec<f32> = (0..FFT)
        .map(|n| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * n as f32 / FFT as f32).cos())
        .collect();
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let mut out = vec![0.0_f32; x.len()];
    let mut start = 0;
    while start + FFT <= x.len() {
        let mut frame: Vec<f32> = (0..FFT).map(|n| x[start + n] * w[n]).collect();
        let mut spec = vec![Complex::new(0.0_f32, 0.0); N];
        fwd.process(&mut frame, &mut spec).unwrap();
        let cells: Vec<Cell<f32>> = spec.iter().map(|b| Cell::new(b.arg())).collect();
        let mut ctx = ctx_default();
        ctx.partials = Some(partials);
        ctx.notes = Some(notes);
        ctx.pitch = Some(hub);
        if plpv {
            ctx.unwrapped_phase = Some(&cells);
        }
        run(m, 0, &mut spec, &curves, &ctx);
        if plpv {
            for (b, c) in spec.iter_mut().zip(&cells) {
                *b = Complex::from_polar(b.norm(), c.get());
            }
        }
        spec[0].im = 0.0;
        spec[N - 1].im = 0.0;
        let mut y = vec![0.0_f32; FFT];
        inv.process(&mut spec, &mut y).unwrap();
        for n in 0..FFT {
            out[start + n] += y[n] * w[n] / (FFT as f32 * 1.5);
        }
        start += HOP;
    }
    out
}

/// Peak frequency (Hz) and amplitude of the spectral line nearest `near_hz` in `seg`.
fn line(seg: &[f32], near_hz: f32) -> (f32, f32) {
    use realfft::RealFftPlanner;
    let n = seg.len();
    let mut buf: Vec<f32> = seg
        .iter()
        .enumerate()
        .map(|(i, v)| v * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()))
        .collect();
    let mut spec = vec![Complex::new(0.0_f32, 0.0); n / 2 + 1];
    RealFftPlanner::<f32>::new().plan_fft_forward(n).process(&mut buf, &mut spec).unwrap();
    let bin_hz = SR / n as f32;
    let c = (near_hz / bin_hz).round() as usize;
    let mut k = c;
    for j in c - 4..=c + 4 {
        if spec[j].norm() > spec[k].norm() {
            k = j;
        }
    }
    let (a, b, d) = (spec[k - 1].norm().ln(), spec[k].norm().ln(), spec[k + 1].norm().ln());
    let off = 0.5 * (a - d) / (a - 2.0 * b + d);
    (((k as f32) + off) * bin_hz, spec[k].norm() * 2.0 / (n as f32 * 0.5))
}

#[test]
fn by_note_makes_a_steady_shifted_tone() {
    // The real test of the phase handling: through an overlap-add STFT the six harmonics come out
    // as six steady lines at the chord-tone multiples, full level, with nothing left at the old
    // frequencies. Both without and with the pipeline's PLPV phase replacement.
    let f0 = detuned(220.0, 50.0);
    let len = HOP * 90;
    let x: Vec<f32> = (0..len)
        .map(|n| {
            (1..=6).map(|h| 0.2 * (std::f64::consts::TAU * (f0 as f64 * h as f64) * n as f64 / SR as f64).sin()).sum::<f64>() as f32
        })
        .collect();
    let (_, partials, n) = harmonic_frame(f0, 6, 0);
    let notes = [n];
    let hub = midi_hub(&[57]);
    for plpv in [false, true] {
        let mut m = by_note_module(PitchSource::Midi);
        let y = stft_through(&mut m, &x, &partials, &notes, &hub, plpv);
        let seg = &y[FFT * 2..FFT * 2 + 16384];
        for h in 1..=6 {
            let want = 220.0 * h as f32;
            let (f, a) = line(seg, want);
            assert!((f - want).abs() < 1.0, "plpv {plpv}, harmonic {h}: {f} Hz, want {want}");
            assert!(a > 0.15 && a < 0.24, "plpv {plpv}, harmonic {h}: amplitude {a}, want about 0.2");
            let (fo, ao) = line(seg, f0 * h as f32);
            if (fo - want).abs() > 5.0 {
                assert!(ao < 0.02, "plpv {plpv}, harmonic {h}: {ao} left at {fo} Hz");
            }
        }
    }
}

// ── By note, stereo (spec 7: in Linked, channel 0 drives both channels) ─────────────────────

fn run_link(m: &mut HarmonyModule, ch: usize, link: StereoLink, bins: &mut [Complex<f32>], curves: &Curves, ctx: &ModuleContext) {
    let mut sup = vec![0.0_f32; N];
    m.process(ch, link, FxChannelTarget::All, bins, None, &curves.refs(), &mut sup, None, ctx);
}

#[test]
fn linked_by_note_channels_agree() {
    let f0 = detuned(220.0, 50.0);
    let (bins0, partials, loud) = harmonic_frame(f0, 6, 0);
    let mut quiet = loud;
    quiet.level_db = -120.0; // far below THRESHOLD in this channel's own tracker
    let (loud, quiet) = ([loud], [quiet]);
    let hub = midi_hub(&[57]);
    let curves = Curves::flat(1.0, 10.0, 1.0, 1.0);

    let mut ctx0 = ctx_default();
    ctx0.partials = Some(&partials);
    ctx0.notes = Some(&loud);
    ctx0.pitch = Some(&hub);
    let mut ctx1 = ctx_default();
    ctx1.partials = Some(&partials);
    ctx1.notes = Some(&quiet);
    ctx1.pitch = Some(&hub);

    // Linked: channel 0 decides, channel 1 follows although its own note is too quiet.
    let mut m = by_note_module(PitchSource::Midi);
    let (mut l, mut r) = (bins0.clone(), bins0.clone());
    run_link(&mut m, 0, StereoLink::Linked, &mut l, &curves, &ctx0);
    run_link(&mut m, 1, StereoLink::Linked, &mut r, &curves, &ctx1);
    assert_ne!(bits(&l), bits(&bins0), "channel 0 should have moved the note");
    assert_eq!(bits(&l), bits(&r), "L and R must agree in Linked");
    assert!(m.note_phase(1, 7).is_none(), "channel 1 advances no accumulator of its own");

    // Independent: each channel decides alone, so the quiet channel stays as it was.
    let mut m = by_note_module(PitchSource::Midi);
    let (mut l, mut r) = (bins0.clone(), bins0.clone());
    run_link(&mut m, 0, StereoLink::Independent, &mut l, &curves, &ctx0);
    run_link(&mut m, 1, StereoLink::Independent, &mut r, &curves, &ctx1);
    assert_ne!(bits(&l), bits(&bins0));
    assert_eq!(bits(&r), bits(&bins0), "Independent: channel 1 judges its own note");
}

#[test]
fn linked_by_note_follows_channel_zero_every_hop() {
    let f0 = detuned(220.0, 50.0);
    let (bins0, partials, base) = harmonic_frame(f0, 6, 0);
    let hub = midi_hub(&[57]);
    let curves = Curves::flat(1.0, 10.0, 1.0, 1.0);
    let mut m = by_note_module(PitchSource::Midi);
    let mut was_moving = false;
    for hop in 0..60 {
        // Channel 0's note becomes loud at hop 20 and falls quiet again at hop 40.
        let mut n0 = base;
        n0.level_db = if (20..40).contains(&hop) { -20.0 } else { -120.0 };
        // Channel 1 sees something else entirely: a loud note at another pitch.
        let mut n1 = base;
        n1.level_db = -20.0;
        n1.f0_hz = detuned(f0, 30.0);
        let (n0, n1) = ([n0], [n1]);
        let mut ctx0 = ctx_default();
        ctx0.partials = Some(&partials);
        ctx0.notes = Some(&n0);
        ctx0.pitch = Some(&hub);
        let mut ctx1 = ctx_default();
        ctx1.partials = Some(&partials);
        ctx1.notes = Some(&n1);
        ctx1.pitch = Some(&hub);
        let (mut l, mut r) = (bins0.clone(), bins0.clone());
        run_link(&mut m, 0, StereoLink::Linked, &mut l, &curves, &ctx0);
        run_link(&mut m, 1, StereoLink::Linked, &mut r, &curves, &ctx1);
        assert_eq!(bits(&l), bits(&r), "hop {hop}: L and R differ");
        let moving = bits(&l) != bits(&bins0);
        assert_eq!(moving, (20..40).contains(&hop), "hop {hop}: moving = {moving}");
        was_moving |= moving;
    }
    assert!(was_moving);
}

#[test]
fn linked_channel_one_passes_through_without_a_fresh_plan() {
    let f0 = detuned(220.0, 50.0);
    let (bins0, partials, n) = harmonic_frame(f0, 6, 0);
    let notes = [n];
    let hub = midi_hub(&[57]);
    let curves = Curves::flat(1.0, 0.0, 1.0, 1.0);
    let mut ctx = ctx_default();
    ctx.partials = Some(&partials);
    ctx.notes = Some(&notes);
    ctx.pitch = Some(&hub);
    let mut m = by_note_module(PitchSource::Midi);

    // Channel 1 alone: nothing to follow.
    let mut r = bins0.clone();
    run_link(&mut m, 1, StereoLink::Linked, &mut r, &curves, &ctx);
    assert_eq!(bits(&r), bits(&bins0));

    // One plan serves one channel-1 call; a second call in the same hop passes through.
    let mut l = bins0.clone();
    run_link(&mut m, 0, StereoLink::Linked, &mut l, &curves, &ctx);
    let mut r1 = bins0.clone();
    run_link(&mut m, 1, StereoLink::Linked, &mut r1, &curves, &ctx);
    assert_eq!(bits(&l), bits(&r1));
    let mut r2 = bins0.clone();
    run_link(&mut m, 1, StereoLink::Linked, &mut r2, &curves, &ctx);
    assert_eq!(bits(&r2), bits(&bins0));

    // Channel 0 passing through (AMOUNT 0) leaves channel 1 with no plan either.
    let off = Curves::flat(0.0, 0.0, 1.0, 1.0);
    let mut l = bins0.clone();
    run_link(&mut m, 0, StereoLink::Linked, &mut l, &off, &ctx);
    let mut r = bins0.clone();
    run_link(&mut m, 1, StereoLink::Linked, &mut r, &curves, &ctx);
    assert_eq!(bits(&r), bits(&bins0));
}
