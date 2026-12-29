//! Module survey harness: does every module mode audibly change a rich signal with the curves it
//! loads with, and does it stay well behaved at the extremes? Used by `module_default_effect.rs`.
//! Kim, 2026-12-27: "every module does something at a rich signal peaking at around -10 dB".
//!
//! Each (module, mode) runs in slot 0 of the real `Pipeline::process` (the head of the default
//! serial chain). The rig publishes the curves a freshly assigned slot loads with (Dynamics'
//! Ratio loads at about 2:1; every other module flat = gain 1.0); slot 0's transform defaults are
//! zero apart from offset +1 on curve 5, a no-op on every module's 6th curve (Mix,
//! natural-at-max). The output is compared with the same pipeline with slot 0 empty.
//! `change` = residual energy / reference energy in dB; `level` = output energy / reference
//! energy in dB.
//!
//! The pipeline is built at the requested FFT size. `Pipeline::process` never reads
//! `params.fft_size` (only `lib.rs` does, and it resets the pipeline), so no param is set.
#![allow(dead_code, unused_imports)]

use super::pipeline_rig::{process_block, Rig, BLOCK, SR};
use spectral_forge::bridge::SharedState;
use spectral_forge::dsp::modules::ModuleType as T;
use spectral_forge::dsp::modules::*;
use spectral_forge::dsp::pipeline::{Pipeline, MAX_NUM_BINS};
use nih_plug::prelude::{EnumParam, Params};
use spectral_forge::params::StereoLink;
use spectral_forge::params::SpectralForgeParams;

pub const SLOT: usize = 0;
/// Minimum change (residual vs the empty-slot output) for a mode that must be audible.
pub const CHANGE_MIN_DB: f32 = -20.0;
pub const LEVEL_MIN_DB: f32 = -6.0;
pub const LEVEL_MAX_DB: f32 = 3.0;
pub const EXTREME_MAX_DB: f32 = 9.0;
pub const SILENCE_MAX_DBFS: f32 = -80.0;

const BLOCKS: usize = 240;
const SKIP: usize = 80;
const SILENCE_BLOCKS: usize = 120;
const SILENCE_SKIP: usize = 40;
pub const DEFAULT_FFT: usize = 2048;
const BIG_FFT: usize = 8192;
const SMALL_FFT: usize = 512;

/// How the rig publishes slot 0's curves.
#[derive(Clone, Copy)]
enum Curves {
    /// What a freshly assigned slot loads with.
    Defaults,
    /// Every one of the 7 curves flat at this gain.
    Flat(f32),
    /// The defaults, with one curve (index) flat at this gain.
    DefaultsWith(usize, f32),
}

fn make_rig(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), fft: usize, curves: Curves) -> Rig {
    make_rig_linked(ty, set_mode, fft, curves, StereoLink::Linked)
}

fn make_rig_linked(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), fft: usize, curves: Curves, link: StereoLink) -> Rig {
    let mut params = SpectralForgeParams::default();
    // The only way to set an enum param without a host is to build it with the value.
    params.stereo_link = EnumParam::new("Stereo Link", link);
    let mut types = [T::Empty; 9];
    types[SLOT] = ty;
    types[8] = T::Master;
    *params.slot_module_types.lock() = types;
    set_mode(&params);
    params.migrate_legacy_if_needed();
    // A host resets every smoother to its parameter's value when the plugin initialises; a bare
    // `SpectralForgeParams::default()` leaves them at 0, which zeroes every per-slot scalar
    // (Kinetics peak windows, Life and Circuit tuning, ...) and makes those modes do nothing.
    for (_, ptr, _) in params.param_map() {
        if let nih_plug::prelude::ParamPtr::FloatParam(p) = ptr {
            let p = unsafe { &*p };
            p.smoothed.reset(p.value());
        }
    }
    params.mix.smoothed.reset(1.0);
    let pipeline = Pipeline::new(SR, 2, fft, &types, 1.0);
    let shared = SharedState::new(fft, SR);
    for c in 0..7 {
        let gains = match curves {
            Curves::Defaults => {
                let nodes = spectral_forge::editor::curve::default_nodes_for_module_curve(ty, c);
                spectral_forge::editor::curve::compute_curve_response(&nodes, MAX_NUM_BINS, SR, fft)
            }
            Curves::Flat(g) => vec![g; MAX_NUM_BINS],
            Curves::DefaultsWith(ci, g) if ci == c => vec![g; MAX_NUM_BINS],
            Curves::DefaultsWith(..) => {
                let nodes = spectral_forge::editor::curve::default_nodes_for_module_curve(ty, c);
                spectral_forge::editor::curve::compute_curve_response(&nodes, MAX_NUM_BINS, SR, fft)
            }
        };
        let mut tx = shared.curve_tx[SLOT][c].lock();
        tx.input_buffer_mut().copy_from_slice(&gains);
        tx.publish();
    }
    Rig { pipeline, params, shared }
}

/// Rich test signal: three detuned saw voices (C3 E3 G3 + octave), soft noise and a kick every
/// 0.5 s; peak normalised to about -10 dBFS. Deterministic.
pub fn rich(from: usize, n: usize, seed: u32) -> [Vec<f32>; 2] {
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let voices = [130.81f32, 164.81, 196.0, 261.63];
    let mut rng = seed.wrapping_mul(2654435761).wrapping_add(from as u32 | 1);
    for i in 0..n {
        let t = (from + i) as f32 / SR;
        let mut s = 0.0f32;
        for (vi, &f) in voices.iter().enumerate() {
            let det = 1.0 + 0.002 * vi as f32;
            for h in 1..=40 {
                let fh = f * det * h as f32;
                if fh > 18_000.0 { break; }
                s += (2.0 * std::f32::consts::PI * fh * t).sin() / h as f32;
            }
        }
        rng ^= rng << 13; rng ^= rng >> 17; rng ^= rng << 5;
        let noise = (rng as f32 / u32::MAX as f32 - 0.5) * 0.3;
        let kt = t % 0.5;
        let kick = (-kt * 30.0).exp() * (2.0 * std::f32::consts::PI * (50.0 + 80.0 * (-kt * 40.0).exp()) * kt).sin() * 3.0;
        let v = (s * 0.25 + noise + kick) * 0.088;
        l[i] = v;
        r[i] = v * 0.9 + noise * 0.02;
    }
    [l, r]
}

/// Runs `ty` + mode and an empty slot side by side on the rich signal; returns
/// (change dB, level dB, all output finite).
fn run(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), sc: bool, fft: usize, curves: Curves, input_gain: f32) -> (f32, f32, bool) {
    run_vs(ty, set_mode, sc, fft, curves, input_gain, None)
}

/// `run`, with the reference being the same module and mode with `reference` curves instead of an
/// empty slot (so `change` is how far `curves` moved the output from `reference`'s).
fn run_vs(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), sc: bool, fft: usize, curves: Curves, input_gain: f32, reference: Option<Curves>) -> (f32, f32, bool) {
    let wet = make_rig(ty, set_mode, fft, curves);
    let dry = match reference {
        Some(r) => make_rig(ty, set_mode, fft, r),
        None => make_rig(T::Empty, &|_| {}, fft, Curves::Defaults),
    };
    run_rigs(wet, dry, sc, input_gain)
}

/// The measurement loop of `run_vs` on two prepared rigs.
fn run_rigs(mut wet: Rig, mut dry: Rig, sc: bool, input_gain: f32) -> (f32, f32, bool) {
    let (mut e_ref, mut e_diff, mut e_wet) = (0.0f64, 0.0f64, 0.0f64);
    let mut finite = true;
    for b in 0..BLOCKS {
        let mut x = rich(b * BLOCK, BLOCK, 1);
        for v in x.iter_mut().flatten() { *v *= input_gain; }
        let mut a = x.clone();
        let mut c = x;
        if sc {
            let s = rich(b * BLOCK + 7_919, BLOCK, 7);
            let (mut s1, mut s2) = (s.clone(), s);
            process_block(&mut wet, &mut a, Some(&mut s1));
            process_block(&mut dry, &mut c, Some(&mut s2));
        } else {
            process_block(&mut wet, &mut a, None);
            process_block(&mut dry, &mut c, None);
        }
        finite &= a.iter().all(|ch| ch.iter().all(|v| v.is_finite()));
        if b >= SKIP {
            for ch in 0..2 {
                for (p, q) in a[ch].iter().zip(&c[ch]) {
                    e_ref += (*q as f64).powi(2);
                    e_diff += (*p as f64 - *q as f64).powi(2);
                    e_wet += (*p as f64).powi(2);
                }
            }
        }
    }
    ((10.0 * (e_diff / e_ref.max(1e-30)).log10()) as f32,
     (10.0 * (e_wet / e_ref.max(1e-30)).log10()) as f32,
     finite)
}

/// (change dB, output level relative to the empty-slot output in dB) with the module's default
/// curves at `fft`. `sc`: feed a sidechain (a different signal) as aux input 1.
pub fn measure(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), sc: bool, fft: usize) -> (f32, f32) {
    let (change, level, _) = run(ty, set_mode, sc, fft, Curves::Defaults, 1.0);
    (change, level)
}

/// Like `measure` (no sidechain) with the rich signal scaled by `input_db` dB (-20: quiet, +10: peaks
/// at 0 dBFS). The empty-slot reference is scaled the same, so `level` is the module's own gain.
pub fn measure_scaled(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), input_db: f32, fft: usize) -> (f32, f32) {
    let g = 10f32.powf(input_db / 20.0);
    let (change, level, _) = run(ty, set_mode, false, fft, Curves::Defaults, g);
    (change, level)
}

/// Like `measure_scaled` with the sidechain (a different signal, at its normal level) connected as
/// aux input 1: only the main input is scaled. For sidechain modes' -20/+10 dB level checks.
pub fn measure_scaled_sc(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), input_db: f32, fft: usize) -> (f32, f32) {
    let g = 10f32.powf(input_db / 20.0);
    let (change, level, _) = run(ty, set_mode, true, fft, Curves::Defaults, g);
    (change, level)
}

/// Loud-to-quiet step: 1 s of the rich signal at `hi_db`, then 4.5 s of it at `lo_db`. Returns the
/// level (wet / empty-slot energy, dB) as the mean of the per-block levels over the 0.3 s that start
/// after the pipeline latency (`fft / BLOCK` blocks plus one: until then the output is still the
/// loud passage), and over the last 100 blocks of the quiet run (settled). Per-block dB, so a short
/// overshoot counts by its duration, not by its energy.
pub fn measure_step(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), hi_db: f32, lo_db: f32) -> (f32, f32) {
    measure_step_at(ty, set_mode, hi_db, lo_db, DEFAULT_FFT)
}

/// `measure_step` at FFT size `fft`.
pub fn measure_step_at(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), hi_db: f32, lo_db: f32, fft: usize) -> (f32, f32) {
    const HI: usize = 94;       // 1 s
    const LO: usize = 420;      // 4.5 s
    const EARLY: usize = 28;    // 0.3 s
    let latency: usize = fft / BLOCK + 1;
    const SETTLED: usize = 100;
    let mut wet = make_rig(ty, set_mode, fft, Curves::Defaults);
    let mut dry = make_rig(T::Empty, &|_| {}, fft, Curves::Defaults);
    let (mut sum_e, mut n_e, mut sum_s, mut n_s) = (0.0f64, 0usize, 0.0f64, 0usize);
    for b in 0..HI + LO {
        let g = 10f32.powf(if b < HI { hi_db } else { lo_db } / 20.0);
        let mut x = rich(b * BLOCK, BLOCK, 1);
        for v in x.iter_mut().flatten() { *v *= g; }
        let mut a = x.clone();
        let mut c = x;
        process_block(&mut wet, &mut a, None);
        process_block(&mut dry, &mut c, None);
        let early = b >= HI + latency && b < HI + latency + EARLY;
        let settled = b >= HI + LO - SETTLED;
        if early || settled {
            let (mut ew, mut er) = (0.0f64, 0.0f64);
            for ch in 0..2 {
                for (p, q) in a[ch].iter().zip(&c[ch]) {
                    ew += (*p as f64).powi(2);
                    er += (*q as f64).powi(2);
                }
            }
            let db = 10.0 * (ew.max(1e-30) / er.max(1e-30)).log10();
            if early { sum_e += db; n_e += 1; } else { sum_s += db; n_s += 1; }
        }
    }
    ((sum_e / n_e as f64) as f32, (sum_s / n_s as f64) as f32)
}

/// Per-block level (wet / empty-slot energy, dB; NaN where the reference block is silent) of `ty` +
/// mode on the rich signal multiplied sample by sample by `gain(sample_index)`, default curves,
/// FFT `DEFAULT_FFT`. For tests that shape the input over time (gaps, steps, silence). The output
/// lags the input by `DEFAULT_FFT` samples.
pub fn block_levels(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), blocks: usize, gain: &dyn Fn(usize) -> f32) -> Vec<f32> {
    block_levels_at(ty, set_mode, blocks, gain, DEFAULT_FFT)
}

/// `block_levels` at FFT size `fft` (the output then lags by `fft` samples).
pub fn block_levels_at(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), blocks: usize, gain: &dyn Fn(usize) -> f32, fft: usize) -> Vec<f32> {
    let mut wet = make_rig(ty, set_mode, fft, Curves::Defaults);
    let mut dry = make_rig(T::Empty, &|_| {}, fft, Curves::Defaults);
    let mut out = Vec::with_capacity(blocks);
    for b in 0..blocks {
        let mut x = rich(b * BLOCK, BLOCK, 1);
        for ch in x.iter_mut() {
            for (i, v) in ch.iter_mut().enumerate() { *v *= gain(b * BLOCK + i); }
        }
        let mut a = x.clone();
        let mut c = x;
        process_block(&mut wet, &mut a, None);
        process_block(&mut dry, &mut c, None);
        let (mut ew, mut er) = (0.0f64, 0.0f64);
        for ch in 0..2 {
            for (p, q) in a[ch].iter().zip(&c[ch]) {
                ew += (*p as f64).powi(2);
                er += (*q as f64).powi(2);
            }
        }
        out.push(if er > 1e-12 { (10.0 * (ew.max(1e-30) / er).log10()) as f32 } else { f32::NAN });
    }
    out
}

/// Per-channel level (wet / empty-slot energy, dB) of `ty` + mode over blocks `SKIP..BLOCKS` for a
/// stereo input of your own (`input(block)` returns that block's L and R), with the given stereo
/// mode (the empty-slot reference stays Linked: Linked and Mid/Side are transparent when the slot
/// is empty). For checks that the two channels do not influence each other.
pub fn measure_channels(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), link: StereoLink, input: &dyn Fn(usize) -> [Vec<f32>; 2]) -> [f32; 2] {
    let mut wet = make_rig_linked(ty, set_mode, DEFAULT_FFT, Curves::Defaults, link);
    let mut dry = make_rig(T::Empty, &|_| {}, DEFAULT_FFT, Curves::Defaults);
    let (mut ew, mut er) = ([0.0f64; 2], [0.0f64; 2]);
    for b in 0..BLOCKS {
        let x = input(b);
        let mut a = x.clone();
        let mut c = x;
        process_block(&mut wet, &mut a, None);
        process_block(&mut dry, &mut c, None);
        if b >= SKIP {
            for ch in 0..2 {
                for (p, q) in a[ch].iter().zip(&c[ch]) {
                    er[ch] += (*q as f64).powi(2);
                    ew[ch] += (*p as f64).powi(2);
                }
            }
        }
    }
    [0, 1].map(|ch| (10.0 * (ew[ch].max(1e-30) / er[ch].max(1e-30)).log10()) as f32)
}

/// (change dB, level dB) like `measure_with_curve` without a sidechain, with `tweak` applied to
/// the module rig's params (for settings `set_mode` cannot reach, such as a non-default bool).
pub fn measure_with_params(ty: T, tweak: &dyn Fn(&mut SpectralForgeParams), curve: usize, gain: f32, fft: usize) -> (f32, f32) {
    let mut wet = make_rig(ty, &|_| {}, fft, Curves::DefaultsWith(curve, gain));
    tweak(&mut wet.params);
    let dry = make_rig(T::Empty, &|_| {}, fft, Curves::Defaults);
    let (change, level, _) = run_rigs(wet, dry, false, 1.0);
    (change, level)
}

/// Every curve of slot 0 flat at `gain`: (all output finite, level dB against the empty slot).
pub fn measure_flat(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), gain: f32, fft: usize) -> (bool, f32) {
    measure_flat_sc(ty, set_mode, false, gain, fft)
}

/// `measure_flat`, optionally with the sidechain connected.
pub fn measure_flat_sc(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), sc: bool, gain: f32, fft: usize) -> (bool, f32) {
    let (_, level, finite) = run(ty, set_mode, sc, fft, Curves::Flat(gain), 1.0);
    (finite, level)
}

/// (change dB, level dB) with the default curves except curve `curve`, flat at `gain`.
pub fn measure_with_curve(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), curve: usize, gain: f32, fft: usize) -> (f32, f32) {
    let (change, level, _) = run(ty, set_mode, false, fft, Curves::DefaultsWith(curve, gain), 1.0);
    (change, level)
}

/// How far curve `curve` flat at `gain` moves the output from the same module's output at default
/// curves: residual energy / default-curve output energy, in dB. Unlike `change` this cannot be
/// satisfied by the module already differing from an empty slot, so it proves the curve is read.
pub fn curve_effect_db(ty: T, set_mode: &dyn Fn(&SpectralForgeParams), curve: usize, gain: f32, fft: usize) -> f32 {
    run_vs(ty, set_mode, false, fft, Curves::DefaultsWith(curve, gain), 1.0, Some(Curves::Defaults)).0
}

/// Peak output (dBFS) of `ty` + mode fed 120 blocks of silence, over blocks 40..120. Zero output
/// is -inf; any non-finite output is +inf.
pub fn silence_peak_dbfs(ty: T, set_mode: &dyn Fn(&SpectralForgeParams)) -> f32 {
    let mut rig = make_rig(ty, set_mode, DEFAULT_FFT, Curves::Defaults);
    let mut peak = 0.0f32;
    for b in 0..SILENCE_BLOCKS {
        let mut x = [vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]];
        process_block(&mut rig, &mut x, None);
        for v in x.iter().flatten() {
            if !v.is_finite() { return f32::INFINITY; }
            if b >= SILENCE_SKIP { peak = peak.max(v.abs()); }
        }
    }
    20.0 * peak.log10()
}

macro_rules! modes {
    ($field:ident, $($v:expr),+ $(,)?) => {
        vec![$( (format!("{:?}", $v), Box::new(move |p: &SpectralForgeParams| { p.$field.lock()[SLOT] = $v; }) as Box<dyn Fn(&SpectralForgeParams)>) ),+]
    };
}

pub fn all_cases() -> Vec<(T, String, Box<dyn Fn(&SpectralForgeParams)>)> {
    use contrast::ContrastMode as Cm; use future::FutureMode as Fm; use punch::PunchMode as Pm;
    use rhythm::RhythmMode as Rm; use geometry::GeometryMode as Gm; use modulate::ModulateMode as Mm;
    use circuit::CircuitMode as Cr; use life::LifeMode as Lm; use past::PastMode as Pa;
    use kinetics::KineticsMode as Km; use harmony::HarmonyMode as Hm; use GainMode as Ga;
    let none = || vec![("-".to_string(), Box::new(|_: &SpectralForgeParams| {}) as Box<dyn Fn(&SpectralForgeParams)>)];
    let groups: Vec<(T, Vec<(String, Box<dyn Fn(&SpectralForgeParams)>)>)> = vec![
        (T::Dynamics, none()), (T::Freeze, none()), (T::PhaseSmear, none()),
        (T::Contrast, modes!(slot_contrast_mode, Cm::Spatial, Cm::Temporal, Cm::Tilt)),
        (T::Gain, modes!(slot_gain_mode, Ga::Add, Ga::Subtract, Ga::Pull, Ga::Match)),
        (T::MidSide, none()), (T::TransientSustainedSplit, none()),
        (T::Future, modes!(slot_future_mode, Fm::PrintThrough, Fm::PreEcho)),
        (T::Punch, modes!(slot_punch_mode, Pm::Direct, Pm::Inverse)),
        (T::Rhythm, modes!(slot_rhythm_mode, Rm::Euclidean, Rm::Arpeggiator, Rm::PhaseReset)),
        (T::Geometry, modes!(slot_geometry_mode, Gm::Chladni, Gm::Helmholtz)),
        (T::Modulate, modes!(slot_modulate_mode, Mm::PhasePhaser, Mm::BinSwapper, Mm::RmFmMatrix,
            Mm::DiodeRm, Mm::GroundLoop, Mm::GravityPhaser, Mm::PllTear, Mm::FmNetwork)),
        (T::Circuit, modes!(slot_circuit_mode, Cr::BbdBins, Cr::SpectralSchmitt, Cr::CrossoverDistortion,
            Cr::Vactrol, Cr::TransformerSaturation, Cr::PowerSag, Cr::ComponentDrift, Cr::PcbCrosstalk,
            Cr::SlewDistortion, Cr::BiasFuzz)),
        (T::Life, modes!(slot_life_mode, Lm::Viscosity, Lm::SurfaceTension, Lm::Crystallization,
            Lm::Archimedes, Lm::NonNewtonian, Lm::Stiction, Lm::Yield, Lm::Capillary, Lm::Sandpaper,
            Lm::Brownian)),
        (T::Past, modes!(slot_past_mode, Pa::Granular, Pa::DecaySorter, Pa::Convolution, Pa::Reverse, Pa::Stretch)),
        (T::Kinetics, modes!(slot_kinetics_mode, Km::Hooke, Km::GravityWell, Km::InertialMass,
            Km::OrbitalPhase, Km::Ferromagnetism, Km::ThermalExpansion, Km::TuningFork, Km::Diamagnet)),
        (T::Harmony, modes!(slot_harmony_mode, Hm::Chordification, Hm::Undertone, Hm::Companding,
            Hm::FormantRotation, Hm::Lifter, Hm::Inharmonic, Hm::HarmonicGenerator, Hm::Shuffler)),
    ];
    let mut out = Vec::new();
    for (ty, ms) in groups { for (n, f) in ms { out.push((ty, n, f)); } }
    out
}


/// Every mode of `ty` (one `("-", no-op)` entry for modules without modes).
pub fn modes_of(ty: T) -> Vec<(String, Box<dyn Fn(&SpectralForgeParams)>)> {
    all_cases().into_iter().filter(|(t, _, _)| *t == ty).map(|(_, n, f)| (n, f)).collect()
}

/// Modes whose `change >= CHANGE_MIN_DB` rule does not apply (level, extreme and silence rules
/// still do). Gain, Mid/Side, T/S Split, Dynamics and Rhythm (transport) are exempt in every mode;
/// sidechain-only modes are exempt only while no sidechain is connected.
pub fn exempt_from_audibility(ty: T, mode: &str, sc: bool) -> bool {
    match ty {
        T::Gain | T::MidSide | T::TransientSustainedSplit | T::Dynamics | T::Rhythm => true,
        T::Punch => !sc && matches!(mode, "Direct" | "Inverse"),
        T::Modulate => !sc && matches!(mode, "RmFmMatrix" | "DiodeRm"),
        _ => false,
    }
}

/// Sidechain runs exempt from the level rule too. Gain Add/Subtract mix the sidechain in by
/// design, so its level with a sidechain says nothing (spec 2026-12-27-audible-defaults-design.md,
/// "Calls made by Claude": Gain > Add with a sidechain is outside this work). Gain's no-sidechain
/// level, extreme and silence rules still apply.
pub fn exempt_from_level(ty: T, sc: bool) -> bool {
    sc && ty == T::Gain
}

/// Runs every rule for every mode of `ty` and panics once with a table of all failures:
/// default change + level at FFT 2048 (and with a sidechain when the module supports one),
/// level at FFT 512 and 8192, extremes (every curve flat at 0.0 and at 2.0, FFT 2048; also with a
/// sidechain when the module supports one), silence.
pub fn check_module(ty: T) {
    let mut fails: Vec<(String, String, String)> = Vec::new();
    let in_range = |v: f32, lo: f32, hi: f32| v >= lo && v <= hi; // false for NaN
    for (mode, f) in modes_of(ty) {
        let mut note = |rule: &str, value: String| fails.push((mode.clone(), rule.to_string(), value));
        let default_run = |sc: bool, tag: &str, note: &mut dyn FnMut(&str, String)| {
            let (change, level) = measure(ty, &*f, sc, DEFAULT_FFT);
            if !exempt_from_audibility(ty, &mode, sc) && !(change >= CHANGE_MIN_DB) {
                note(&format!("change{tag} >= {CHANGE_MIN_DB} dB"), format!("{change:.1} dB"));
            }
            if !exempt_from_level(ty, sc) && !in_range(level, LEVEL_MIN_DB, LEVEL_MAX_DB) {
                note(&format!("level{tag} in {LEVEL_MIN_DB}..{LEVEL_MAX_DB} dB"), format!("{level:.1} dB"));
            }
        };
        default_run(false, "", &mut note);
        if module_spec(ty).supports_sidechain {
            default_run(true, " (SC)", &mut note);
        }
        for fft in [SMALL_FFT, BIG_FFT] {
            let (_, level) = measure(ty, &*f, false, fft);
            if !in_range(level, LEVEL_MIN_DB, LEVEL_MAX_DB) {
                note(&format!("level @FFT{fft} in {LEVEL_MIN_DB}..{LEVEL_MAX_DB} dB"), format!("{level:.1} dB"));
            }
        }
        let sc_runs: &[bool] = if module_spec(ty).supports_sidechain { &[false, true] } else { &[false] };
        for &sc in sc_runs {
            let tag = if sc { " (SC)" } else { "" };
            for gain in [0.0f32, 2.0] {
                let (finite, level) = measure_flat_sc(ty, &*f, sc, gain, DEFAULT_FFT);
                // Gain's sidechain runs keep only the finite rule (see `exempt_from_level`).
                if !finite || !(exempt_from_level(ty, sc) || level <= EXTREME_MAX_DB) {
                    note(&format!("extreme flat {gain}{tag} finite, level <= {EXTREME_MAX_DB} dB"),
                         format!("finite={finite}, level {level:.1} dB"));
                }
            }
        }
        let peak = silence_peak_dbfs(ty, &*f);
        if !(peak <= SILENCE_MAX_DBFS) {
            note(&format!("silence peak <= {SILENCE_MAX_DBFS} dBFS"), format!("{peak:.1} dBFS"));
        }
    }
    if !fails.is_empty() {
        let mut t = format!("{ty:?}: {} failing check(s)\n{:<22} {:<46} {}\n", fails.len(), "mode", "rule", "value");
        for (m, r, v) in &fails { t += &format!("{m:<22} {r:<46} {v}\n"); }
        panic!("{t}");
    }
}
