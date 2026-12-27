//! How much each Harmony mode changes the sound, measured through the real `Pipeline::process`
//! against the same pipeline with the slot empty. `harmony_modes_at_default_curves` prints the
//! table at default curves (every curve at neutral gain 1.0; run with `--nocapture`). Since
//! 2026-12-27 (audible defaults) Formant Rotation, Lifter and Companding are audible at those
//! curves too (Formant Rotation 1.0 = a major third up, Lifter 1.0 = envelope and pitch gains
//! 1.4, Companding 1.0 = overtones -8 dB); the full rules live in `module_default_effect.rs`.
//! `every_mode_changes_the_sound_once_moved` asserts each mode does something once its main curve
//! is moved (Lifter Pitch Gain needs fine structure the three-tone chord lacks: it is checked on
//! the survey signal in `module_default_effect.rs`, as a residual against the default-curve Lifter
//! output), and `formant_rotation_shift_ratio_mapping` pins the Shift Ratio mapping.

mod common;

use common::pipeline_rig::{process_block, rig, tone, BLOCK, B2, D3, G2};
use spectral_forge::dsp::modules::harmony::{HarmonyInharmonicSubmode, HarmonyMode};
use spectral_forge::dsp::modules::ModuleType;
use spectral_forge::dsp::pitch_hub::{ChordSnap, PitchSource};

const MODES: [HarmonyMode; 8] = [
    HarmonyMode::Chordification, HarmonyMode::Undertone, HarmonyMode::Companding,
    HarmonyMode::FormantRotation, HarmonyMode::Lifter, HarmonyMode::Inharmonic,
    HarmonyMode::HarmonicGenerator, HarmonyMode::Shuffler,
];

/// Residual energy (Harmony output minus empty-slot output) relative to the empty-slot output, in
/// dB, over blocks 20..80 of the G2-B2-D3 chord. -inf = bit-identical.
fn change_db(mode: HarmonyMode, sub: HarmonyInharmonicSubmode) -> f32 {
    change_db_with(mode, sub, &[])
}

/// Like `change_db`, with some curves of slot 0 set to a flat gain: `(curve, gain)`.
fn change_db_with(mode: HarmonyMode, sub: HarmonyInharmonicSubmode, set: &[(usize, f32)]) -> f32 {
    let mut wet = rig(&[(0, PitchSource::Spectrum, ChordSnap::ByBin)]);
    for &(c, g) in set {
        let mut tx = wet.shared.curve_tx[0][c].lock();
        tx.input_buffer_mut().iter_mut().for_each(|v| *v = g);
        tx.publish();
    }
    wet.params.slot_harmony_mode.lock()[0] = mode;
    wet.params.slot_harmony_inharmonic_submode.lock()[0] = sub;
    let mut dry = rig(&[(0, PitchSource::Spectrum, ChordSnap::ByBin)]);
    dry.params.slot_module_types.lock()[0] = ModuleType::Empty;
    let (mut e_ref, mut e_diff) = (0.0f64, 0.0f64);
    for b in 0..80 {
        let x = tone(&[G2, B2, D3], b * BLOCK, BLOCK);
        let mut a = [x.clone(), x.clone()];
        let mut c = [x.clone(), x];
        process_block(&mut wet, &mut a, None);
        process_block(&mut dry, &mut c, None);
        if b >= 20 {
            for (p, q) in a[0].iter().zip(&c[0]) {
                e_ref += (*q as f64).powi(2);
                e_diff += (*p as f64 - *q as f64).powi(2);
            }
        }
    }
    (10.0 * (e_diff / e_ref.max(1e-30)).log10()) as f32
}

#[test]
fn harmony_modes_at_default_curves() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        for m in MODES {
            let subs: &[HarmonyInharmonicSubmode] = if m == HarmonyMode::Inharmonic {
                &[HarmonyInharmonicSubmode::Stiffness, HarmonyInharmonicSubmode::Bessel,
                  HarmonyInharmonicSubmode::Prime]
            } else { &[HarmonyInharmonicSubmode::Stiffness] };
            for &s in subs {
                eprintln!("{:<20} {:<10} change {:>8.1} dB", format!("{m:?}"), format!("{s:?}"), change_db(m, s));
            }
        }
    }).unwrap().join().unwrap();
}

#[test]
fn every_mode_changes_the_sound_once_moved() {
    use HarmonyInharmonicSubmode::Stiffness as S;
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let cases: &[(&str, HarmonyMode, &[(usize, f32)])] = &[
            ("Formant  COEF 0.5",  HarmonyMode::FormantRotation, &[(4, 0.5)]),
            ("Formant  COEF 2.0",  HarmonyMode::FormantRotation, &[(4, 2.0)]),
            ("Lifter   SPREAD 0",  HarmonyMode::Lifter, &[(3, 0.0)]),
            ("Lifter   SPREAD 2",  HarmonyMode::Lifter, &[(3, 2.0)]),
            ("Lifter   COEF 0",    HarmonyMode::Lifter, &[(4, 0.0)]),
            ("Lifter   COEF 2",    HarmonyMode::Lifter, &[(4, 2.0)]),
            ("Compand  COEF 2",    HarmonyMode::Companding, &[(4, 2.0)]),
            ("Undertone AMT 4",    HarmonyMode::Undertone, &[(0, 4.0)]),
            ("HarmGen  AMT 4",     HarmonyMode::HarmonicGenerator, &[(0, 4.0)]),
            ("Inharm   COEF 2",    HarmonyMode::Inharmonic, &[(4, 2.0)]),
            ("Inharm   AMT 4",     HarmonyMode::Inharmonic, &[(0, 4.0)]),
        ];
        for (name, m, set) in cases {
            eprintln!("{:<20} change {:>8.1} dB", name, change_db_with(*m, S, set));
        }
        // Every mode, with its main curve moved off neutral, must change the output clearly.
        let moved: &[(HarmonyMode, &[(usize, f32)])] = &[
            (HarmonyMode::Chordification, &[]), (HarmonyMode::Undertone, &[]),
            (HarmonyMode::Companding, &[(4, 2.0)]), (HarmonyMode::FormantRotation, &[(4, 2.0)]),
            (HarmonyMode::Lifter, &[(3, 0.0)]), (HarmonyMode::Inharmonic, &[]),
            (HarmonyMode::HarmonicGenerator, &[]), (HarmonyMode::Shuffler, &[]),
        ];
        for (m, set) in moved {
            let db = change_db_with(*m, S, set);
            assert!(db > -20.0, "{m:?} with {set:?}: change {db:.1} dB, expected an audible change");
        }
    }).unwrap().join().unwrap();
}

/// Formant Rotation's Shift Ratio curve: 0.75 is the identity (ratio 1.0, bit-identical output),
/// and both ends of the 0.5x..2.0x range stay reachable (curve 0 and curve 2), as does the default
/// 1.0 (a major third up).
#[test]
fn formant_rotation_shift_ratio_mapping() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        use HarmonyInharmonicSubmode::Stiffness as S;
        let at = |c: f32| change_db_with(HarmonyMode::FormantRotation, S, &[(4, c)]);
        assert_eq!(at(0.75), f32::NEG_INFINITY, "curve 0.75 must be the identity");
        for c in [0.0, 1.0, 2.0] {
            let db = at(c);
            assert!(db > -20.0, "Shift Ratio curve {c}: change {db:.1} dB, expected an audible shift");
        }
    }).unwrap().join().unwrap();
}
