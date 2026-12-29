//! Kinetics at the curve values a fresh slot loads with (all 1.0): bounded, audible kernels.
//! The end-to-end rule lives in `module_default_effect.rs` (`defaults_kinetics`); these pin the
//! kernel-level guarantees it cannot see.

use num_complex::Complex;
use spectral_forge::dsp::bin_physics::BinPhysics;
use spectral_forge::dsp::modules::kinetics::{KineticsMode, KineticsModule, MassSource, WellSource};
use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
use spectral_forge::params::{FxChannelTarget, StereoLink};
use std::cell::Cell;

const SR: f32 = 48_000.0;
const FFT: usize = 2048;
const NB: usize = FFT / 2 + 1;

fn ctx<'a>() -> ModuleContext<'a> {
    ModuleContext::new(SR, FFT, NB, 10.0, 100.0, 1.0, 1.0, false, false)
}

/// Harmonic comb: peaks every 8 bins, valleys between, with a fixed alternating phase.
fn comb() -> Vec<Complex<f32>> {
    (0..NB)
        .map(|k| {
            let m = if k % 8 == 0 { 10.0 } else if k % 8 == 1 || k % 8 == 7 { 4.0 } else { 0.2 };
            Complex::from_polar(m, 0.3 * k as f32)
        })
        .collect()
}

fn module(mode: KineticsMode) -> KineticsModule {
    let mut m = KineticsModule::new();
    m.reset(SR, FFT);
    m.set_mode(mode);
    m
}

fn run(
    m: &mut KineticsModule, bins: &mut [Complex<f32>], sc: Option<&[f32]>, unwrapped: Option<&[Cell<f32>]>,
) {
    let one = vec![1.0_f32; NB];
    let curves: Vec<&[f32]> = vec![&one; 5];
    let mut supp = vec![0.0_f32; NB];
    let mut c = ctx();
    c.unwrapped_phase = unwrapped;
    let mut phys = BinPhysics::new();
    phys.reset_active(NB, SR, FFT);
    m.process(0, StereoLink::Linked, FxChannelTarget::All, bins, sc, &curves, &mut supp, Some(&mut phys), &c);
}

fn energy(b: &[Complex<f32>]) -> f32 {
    b.iter().map(|c| c.norm_sqr()).sum()
}

#[test]
fn hooke_default_settles_instead_of_running_away() {
    let mut m = module(KineticsMode::Hooke);
    let dry = comb();
    let (mut first, mut last) = (0.0, 0.0);
    for hop in 0..600 {
        let mut b = dry.clone();
        run(&mut m, &mut b, None, None);
        let e = energy(&b) / energy(&dry);
        assert!(e.is_finite() && e > 0.1 && e < 3.0, "hop {hop}: energy ratio {e}");
        if hop == 100 { first = e; }
        last = e;
    }
    assert!((first - last).abs() < 0.05, "still drifting: {first} -> {last}");
}

#[test]
fn gravity_well_static_default_pulls_toward_input_peaks_and_holds_energy() {
    let mut m = module(KineticsMode::GravityWell);
    m.set_well_source(WellSource::Static);
    let dry = comb();
    let mut b = dry.clone();
    for _ in 0..80 {
        b = dry.clone();
        run(&mut m, &mut b, None, None);
    }
    let r = energy(&b) / energy(&dry);
    assert!((0.8..=1.01).contains(&r), "energy ratio {r}");
    let diff: f32 = b.iter().zip(&dry).map(|(x, y)| (x - y).norm_sqr()).sum();
    assert!(diff > 0.01 * energy(&dry), "no audible change: {diff}");
}

#[test]
fn gravity_well_sidechain_boosts_bins_at_the_sidechain_peak() {
    let mut m = module(KineticsMode::GravityWell);
    m.set_well_source(WellSource::Sidechain);
    let dry: Vec<Complex<f32>> = (0..NB).map(|_| Complex::new(1.0, 0.0)).collect();
    let mut sc = vec![0.0_f32; NB];
    sc[300] = 5.0;
    let mut b = dry.clone();
    for _ in 0..80 {
        b = dry.clone();
        run(&mut m, &mut b, Some(&sc), None);
    }
    assert!(b[300].norm() > 1.3, "well centre {}", b[300].norm());
    assert!(b[900].norm() < b[300].norm());
    assert!(b.iter().all(|c| c.norm().is_finite()));
}

#[test]
fn inertial_mass_output_follows_a_step_slowly() {
    let mut m = module(KineticsMode::InertialMass);
    m.set_mass_source(MassSource::Static);
    let quiet: Vec<Complex<f32>> = vec![Complex::new(1.0, 0.0); NB];
    let loud: Vec<Complex<f32>> = vec![Complex::new(4.0, 0.0); NB];
    for _ in 0..60 {
        let mut b = quiet.clone();
        run(&mut m, &mut b, None, None);
    }
    let mut b = loud.clone();
    run(&mut m, &mut b, None, None);
    let after_one = b[100].norm();
    assert!(after_one > 1.0 && after_one < 3.5, "one hop after the step: {after_one}");
    for _ in 0..80 {
        b = loud.clone();
        run(&mut m, &mut b, None, None);
    }
    assert!((b[100].norm() - 4.0).abs() < 0.2, "settled at {}", b[100].norm());
}

#[test]
fn phase_modes_write_the_plpv_trajectory_and_leave_bins_alone() {
    for mode in [KineticsMode::OrbitalPhase, KineticsMode::Ferromagnetism, KineticsMode::TuningFork,
                 KineticsMode::ThermalExpansion] {
        let mut m = module(mode);
        let dry = comb();
        let cells: Vec<Cell<f32>> = dry.iter().map(|c| Cell::new(c.arg())).collect();
        let before: Vec<f32> = cells.iter().map(Cell::get).collect();
        let mut moved = 0;
        for _ in 0..40 {
            let mut b = dry.clone();
            for (c, v) in cells.iter().zip(&before) { c.set(*v); }
            run(&mut m, &mut b, None, Some(&cells));
            for (x, y) in b.iter().zip(&dry) {
                assert!((x - y).norm() < 1e-4, "{mode:?} touched bins with PLPV on");
            }
            moved = cells.iter().zip(&before).filter(|(c, v)| (c.get() - **v).abs() > 1e-3).count();
        }
        assert!(moved > 4, "{mode:?} moved only {moved} trajectory cells");
    }
}

#[test]
fn diamagnet_default_hollows_peaks_into_the_gaps() {
    let mut m = module(KineticsMode::Diamagnet);
    let dry = comb();
    let mut b = dry.clone();
    for _ in 0..30 {
        b = dry.clone();
        run(&mut m, &mut b, None, None);
    }
    assert!(b[80].norm() < 0.8 * dry[80].norm(), "peak {}", b[80].norm());
    assert!(b[84].norm() > dry[84].norm(), "gap {}", b[84].norm());
}

#[test]
fn thermal_heat_after_a_silent_intro_stays_in_the_calibrated_range() {
    let mut m = module(KineticsMode::ThermalExpansion);
    let one = vec![1.0_f32; NB];
    let curves: Vec<&[f32]> = vec![&one; 5];
    let mut supp = vec![0.0_f32; NB];
    let mut phys = BinPhysics::new();
    phys.reset_active(NB, SR, FFT);
    let c = ctx();
    // ~2 s of silence first, then the rich spectrum.
    for _ in 0..200 {
        let mut b = vec![Complex::new(0.0, 0.0); NB];
        m.process(0, StereoLink::Linked, FxChannelTarget::All, &mut b, None, &curves, &mut supp, Some(&mut phys), &c);
    }
    let dry = comb();
    let mut hottest = 0.0_f32;
    for _ in 0..60 {
        let mut b = dry.clone();
        m.process(0, StereoLink::Linked, FxChannelTarget::All, &mut b, None, &curves, &mut supp, Some(&mut phys), &c);
        hottest = phys.temperature[..NB].iter().cloned().fold(hottest, f32::max);
    }
    // The loudest bin settles at about 3 (HEAT_RATE / COOL_RATE_SCALE); the ceiling is 10.
    assert!(hottest > 0.5, "nothing heated: {hottest}");
    assert!(hottest < 4.5, "heat pinned near the ceiling after a silent intro: {hottest}");
}

/// Runs one hop on every module and checks the first against the second: level within -6..+3 dB
/// and, since both start the target mode from empty state, no residual beyond -40 dB.
fn assert_matches_fresh(switched: &mut KineticsModule, fresh: &mut KineticsModule, input: &[Complex<f32>]) {
    for hop in 0..12 {
        let mut a = input.to_vec();
        let mut b = input.to_vec();
        run(switched, &mut a, None, None);
        run(fresh, &mut b, None, None);
        let level = 10.0 * (energy(&a) / energy(&b)).log10();
        let diff: f32 = a.iter().zip(&b).map(|(x, y)| (x - y).norm_sqr()).sum();
        let residual = 10.0 * (diff.max(1e-30) / energy(&b)).log10();
        assert!((-6.0..=3.0).contains(&level), "hop {hop}: level {level:.1} dB vs fresh");
        assert!(residual < -40.0, "hop {hop}: residual {residual:.1} dB vs fresh");
    }
}

#[test]
fn mode_change_from_hooke_to_gravity_well_starts_from_empty_state() {
    // Orbital Phase keeps no integrator state, so `fresh` has settled curves and empty state.
    let mut switched = module(KineticsMode::Hooke);
    let mut fresh = module(KineticsMode::OrbitalPhase);
    for _ in 0..100 {
        run(&mut switched, &mut comb(), None, None);
        run(&mut fresh, &mut comb(), None, None);
    }
    switched.set_mode(KineticsMode::GravityWell);
    fresh.set_mode(KineticsMode::GravityWell);
    assert_matches_fresh(&mut switched, &mut fresh, &comb());
}

#[test]
fn inertial_mass_round_trip_does_not_replay_the_loud_passage() {
    let quiet: Vec<Complex<f32>> = comb().iter().map(|c| c * 0.01).collect();
    let mut switched = module(KineticsMode::InertialMass);
    let mut fresh = module(KineticsMode::OrbitalPhase);
    for _ in 0..100 {
        run(&mut switched, &mut comb(), None, None);
        run(&mut fresh, &mut comb(), None, None);
    }
    switched.set_mode(KineticsMode::OrbitalPhase);
    for _ in 0..10 {
        run(&mut switched, &mut quiet.clone(), None, None);
        run(&mut fresh, &mut quiet.clone(), None, None);
    }
    switched.set_mode(KineticsMode::InertialMass);
    fresh.set_mode(KineticsMode::InertialMass);
    assert_matches_fresh(&mut switched, &mut fresh, &quiet);
}
