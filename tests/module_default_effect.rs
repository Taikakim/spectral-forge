//! Does every module mode audibly change a rich signal with the curves it loads with?
//! Kim, 2026-12-27: "every module does something at a rich signal peaking at around -10 dB".
//!
//! The harness (rig, signal, rules, exemptions) lives in `common/module_survey.rs`; see its header
//! and the plan `docs/superpowers/plans/2026-12-27-audible-defaults.md`. One test per module runs
//! every rule for every mode (`check_module`); a failing module is `#[ignore]`d with the task
//! that fixes it. Run `cargo test --release --test module_default_effect -- --include-ignored
//! --nocapture` for the failure tables, and `survey_default_effect` for the per-mode survey.

mod common;

use common::module_survey::*;
use common::pipeline_rig::BLOCK;
use spectral_forge::dsp::modules::ModuleType as T;
use spectral_forge::dsp::modules::module_spec;

/// Runs `f` on a thread with a 256 MB stack (the pipeline and its modules are large).
fn big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

#[test]
#[ignore = "survey: prints the table; run explicitly"]
fn survey_default_effect() {
    big_stack(|| {
        let mut peak = 0.0f32; let mut e = 0.0f64; let mut n = 0usize;
        for b in 0..240 { for v in &rich(b * BLOCK, BLOCK, 1)[0] { peak = peak.max(v.abs()); e += (*v as f64).powi(2); n += 1; } }
        eprintln!("signal: peak {:.1} dBFS, rms {:.1} dBFS", 20.0 * peak.log10(), 10.0 * (e / n as f64).log10());
        for (ty, mode, f) in all_cases() {
            let (a, lvl) = measure(ty, &*f, false, DEFAULT_FFT);
            let s = if module_spec(ty).supports_sidechain {
                let (c, l) = measure(ty, &*f, true, DEFAULT_FFT); format!("{:>8.1} (level {:>6.1})", c, l)
            } else { "       -".into() };
            eprintln!("{:<24} {:<22} {:>8.1} dB (level {:>6.1})   with SC {}", format!("{ty:?}"), mode, a, lvl, s);
        }
    });
}

#[test]
fn defaults_dynamics() {
    big_stack(|| check_module(T::Dynamics));
}

#[test]
#[ignore = "pending: Task 9 triage (level at FFT 8192 -9.2 dB)"]
fn defaults_freeze() {
    big_stack(|| check_module(T::Freeze));
}

#[test]
#[ignore = "pending: triage (level -6.0 dB at FFT 2048, -6.1 dB at 8192)"]
fn defaults_phase_smear() {
    big_stack(|| check_module(T::PhaseSmear));
}

#[test]
#[ignore = "pending: Task 8: Contrast and Past"]
fn defaults_contrast() {
    big_stack(|| check_module(T::Contrast));
}

#[test]
fn defaults_gain() {
    big_stack(|| check_module(T::Gain));
}

#[test]
fn defaults_mid_side() {
    big_stack(|| check_module(T::MidSide));
}

#[test]
fn defaults_ts_split() {
    big_stack(|| check_module(T::TransientSustainedSplit));
}

#[test]
#[ignore = "pending: Task 6: Future, Geometry and Punch"]
fn defaults_future() {
    big_stack(|| check_module(T::Future));
}

#[test]
#[ignore = "pending: Task 6: Future, Geometry and Punch"]
fn defaults_punch() {
    big_stack(|| check_module(T::Punch));
}

#[test]
fn defaults_rhythm() {
    big_stack(|| check_module(T::Rhythm));
}

#[test]
#[ignore = "pending: Task 6: Future, Geometry and Punch"]
fn defaults_geometry() {
    big_stack(|| check_module(T::Geometry));
}

#[test]
#[ignore = "pending: Task 5: Modulate"]
fn defaults_modulate() {
    big_stack(|| check_module(T::Modulate));
}

#[test]
fn defaults_circuit() {
    big_stack(|| check_module(T::Circuit));
}

#[test]
#[ignore = "pending: Task 4: Life"]
fn defaults_life() {
    big_stack(|| check_module(T::Life));
}

#[test]
#[ignore = "pending: Task 8: Contrast and Past"]
fn defaults_past() {
    big_stack(|| check_module(T::Past));
}

#[test]
fn defaults_kinetics() {
    big_stack(|| check_module(T::Kinetics));
}

#[test]
#[ignore = "pending: Task 7: Harmony"]
fn defaults_harmony() {
    big_stack(|| check_module(T::Harmony));
}

/// Circuit's default level must not depend on how loud the input is (the survey signal peaks at
/// -10 dBFS; here -30 dBFS and 0 dBFS): the saturating modes and Power Sag stay within -6..+3 dB of
/// the dry output, Vactrol (a level-dependent expander by nature) within -9..+3 dB when quiet.
#[test]
fn circuit_level_holds_across_input_levels() {
    big_stack(|| {
        let mut fails = Vec::new();
        for (mode, f) in modes_of(T::Circuit) {
            let checks: &[(f32, f32)] = match mode.as_str() {
                "TransformerSaturation" | "BiasFuzz" | "CrossoverDistortion" | "PowerSag" =>
                    &[(-20.0, -6.0), (10.0, -6.0)],
                "Vactrol" => &[(-20.0, -9.0)],
                _ => &[],
            };
            for &(db, lo) in checks {
                let (_, level) = measure_scaled(T::Circuit, &*f, db, DEFAULT_FFT);
                if !(level >= lo && level <= 3.0) {
                    fails.push(format!("{mode} at {db:+} dB: level {level:.1} dB (want {lo}..3)"));
                }
            }
        }
        assert!(fails.is_empty(), "{}", fails.join("\n"));
    });
}

/// After a drop from loud (+10 dB, peak 0 dBFS) to quiet (-20 dB), the saturating modes' level
/// within the first 0.3 s must be within 3 dB of their settled level at -20 dB: the make-up gain
/// and Crossover's deadzone must not hold on to the loud passage's values (a breakdown or a
/// reverb tail must not jump up or vanish).
#[test]
fn circuit_level_recovers_quickly_after_a_loud_to_quiet_step() {
    big_stack(|| {
        let mut fails = Vec::new();
        for (mode, f) in modes_of(T::Circuit) {
            if !matches!(mode.as_str(), "TransformerSaturation" | "BiasFuzz" | "CrossoverDistortion") { continue; }
            let (early, settled) = measure_step(T::Circuit, &*f, 10.0, -20.0);
            // The steady state at -20 dB, from a run that never saw the loud passage.
            let (_, steady) = measure_scaled(T::Circuit, &*f, -20.0, DEFAULT_FFT);
            if !((early - settled).abs() <= 3.0 && (settled - steady).abs() <= 3.0) {
                fails.push(format!("{mode}: first 0.3 s after the drop {early:.1} dB, settled {settled:.1} dB, steady state at -20 dB {steady:.1} dB"));
            }
        }
        assert!(fails.is_empty(), "{}", fails.join("\n"));
    });
}
