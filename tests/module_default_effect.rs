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
#[ignore = "pending: Task 3: Circuit"]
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
#[ignore = "pending: Task 2: Kinetics"]
fn defaults_kinetics() {
    big_stack(|| check_module(T::Kinetics));
}

#[test]
#[ignore = "pending: Task 7: Harmony"]
fn defaults_harmony() {
    big_stack(|| check_module(T::Harmony));
}
