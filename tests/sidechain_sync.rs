//! The sidechain frames stay in step with the main STFT: what a slot keys off does not depend
//! on the host block size or on when the aux input appeared.

mod common;

use std::sync::atomic::Ordering;

use common::pipeline_rig::{process_block, rig, tone, Rig, B2, D3, FFT, G2, SR};
use nih_plug::prelude::{ParamPtr, Params};
use spectral_forge::bridge::SharedState;
use spectral_forge::dsp::modules::ModuleType;
use spectral_forge::dsp::pipeline::{Pipeline, MAX_NUM_BINS};
use spectral_forge::dsp::pitch_hub::{ChordSnap, PitchSource};
use spectral_forge::dsp::sc_stft::ScStft;
use spectral_forge::params::SpectralForgeParams;

const HOP: usize = FFT / 4;
const CHORD: [f32; 3] = [130.8, 164.8, 196.0];
/// Main stays under Dynamics' -20 dBFS threshold, the sidechain is well over it: any ducking
/// comes from the sidechain.
const MAIN_GAIN: f32 = 0.03;
const SC_GAIN: f32 = 4.0;
const TOTAL: usize = 2 * 48_000;

fn big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// Dynamics with its default curves in slot 0, Master in slot 8.
fn dynamics_rig() -> Rig {
    let params = SpectralForgeParams::default();
    let mut types = [ModuleType::Empty; 9];
    types[0] = ModuleType::Dynamics;
    types[8] = ModuleType::Master;
    *params.slot_module_types.lock() = types;
    params.migrate_legacy_if_needed();
    for (_, ptr, _) in params.param_map() {
        if let ParamPtr::FloatParam(p) = ptr {
            // SAFETY: the pointer refers into `params`, which is alive here.
            let p = unsafe { &*p };
            p.smoothed.reset(p.value());
        }
    }
    params.mix.smoothed.reset(1.0);
    let pipeline = Pipeline::new(SR, 2, FFT, &types, 1.0);
    let shared = SharedState::new(FFT, SR);
    for c in 0..7 {
        let nodes = spectral_forge::editor::curve::default_nodes_for_module_curve(ModuleType::Dynamics, c);
        let g = spectral_forge::editor::curve::compute_curve_response(&nodes, MAX_NUM_BINS, SR, FFT);
        let mut tx = shared.curve_tx[0][c].lock();
        tx.input_buffer_mut().copy_from_slice(&g);
        tx.publish();
    }
    Rig { pipeline, params, shared }
}

/// One stretch of the run: `block` samples from `pos`, with or without the sidechain.
/// Returns the (output, input) energy of the main channel 0.
fn step(r: &mut Rig, pos: usize, block: usize, with_aux: bool) -> (f64, f64) {
    let m: Vec<f32> = tone(&CHORD, pos, block).iter().map(|v| v * MAIN_GAIN).collect();
    let mut main = [m.clone(), m.clone()];
    if with_aux {
        let a: Vec<f32> = tone(&CHORD, pos, block).iter().map(|v| v * SC_GAIN).collect();
        let mut aux = [a.clone(), a];
        process_block(r, &mut main, Some(&mut aux));
    } else {
        process_block(r, &mut main, None);
    }
    let energy = |x: &[f32]| x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>();
    (energy(&main[0]), energy(&m))
}

fn db(out: f64, inp: f64) -> f32 {
    (10.0 * (out / inp.max(1e-30)).log10()) as f32
}

/// Output level against input over the second half, with the aux input appearing at sample
/// `aux_from` (`None` = never). The block that would straddle `aux_from` is cut short there.
fn gain_db(block: usize, aux_from: Option<usize>) -> f32 {
    let mut r = dynamics_rig();
    let (mut pos, mut eo, mut ei) = (0, 0.0, 0.0);
    while pos < TOTAL {
        let mut n = block.min(TOTAL - pos);
        let with_aux = aux_from.is_some_and(|s| pos >= s);
        if let Some(s) = aux_from {
            if pos < s {
                n = n.min(s - pos);
            }
        }
        let (o, i) = step(&mut r, pos, n, with_aux);
        if pos >= TOTAL / 2 {
            eo += o;
            ei += i;
        }
        pos += n;
    }
    db(eo, ei)
}

#[test]
fn ducking_does_not_depend_on_block_size_or_aux_start() {
    big_stack(|| {
        let reference = gain_db(512, Some(0));
        let dry = gain_db(512, None);
        assert!(dry - reference > 2.0, "the sidechain does not duck: {reference} dB, without {dry} dB");
        let mut bad = Vec::new();
        for block in [64usize, 128, 256, 512] {
            // Aligned, three blocks late, and late by a count that is no multiple of the hop.
            for start in [0, 3 * block, 1234] {
                let got = gain_db(block, Some(start));
                if (got - reference).abs() > 0.5 {
                    bad.push(format!("block {block} start {start}: {got:.2} dB"));
                }
            }
        }
        assert!(bad.is_empty(), "reference {reference:.2} dB, without sidechain {dry:.2} dB; {bad:#?}");
    });
}

#[test]
fn active_flag_does_not_flicker() {
    big_stack(|| {
        for block in [64usize, 128] {
            for start in [0, 3 * block, 1234] {
                let mut r = dynamics_rig();
                let mut pos = 0;
                let mut off = Vec::new();
                while pos < 48_000 / 2 {
                    let n = if pos < start { block.min(start - pos) } else { block };
                    step(&mut r, pos, n, pos >= start);
                    pos += n;
                    // A hop's worth of sidechain is in: the flag must hold from here on.
                    if pos >= start + HOP && !r.shared.sidechain_active.load(Ordering::Relaxed) {
                        off.push(pos);
                    }
                }
                assert!(off.is_empty(), "block {block} start {start}: flag off at {} blocks, first {}", off.len(), off[0]);
            }
        }
    });
}

#[test]
fn disconnecting_the_aux_returns_to_self_keying() {
    big_stack(|| {
        for block in [64usize, 512] {
            let dry = gain_db(block, None);
            let mut r = dynamics_rig();
            let mut pos = 0;
            while pos < 48_000 {
                step(&mut r, pos, block, true);
                pos += block;
            }
            // Disconnected: the flag clears at once, the level is back after the release time.
            step(&mut r, pos, block, false);
            pos += block;
            assert!(!r.shared.sidechain_active.load(Ordering::Relaxed), "block {block}: stuck active");
            let (mut eo, mut ei) = (0.0, 0.0);
            while pos < 3 * 48_000 {
                let (o, i) = step(&mut r, pos, block, false);
                if pos >= 2 * 48_000 {
                    eo += o;
                    ei += i;
                }
                pos += block;
            }
            let got = db(eo, ei);
            assert!((got - dry).abs() < 0.5, "block {block}: {got:.2} dB after disconnect, self-keyed {dry:.2} dB");
        }
    });
}

/// The sidechain tracker's frames stay in step with the main hops when the aux input comes and
/// goes between small blocks (`Pipeline::process` debug-asserts it). This is a guard for that
/// exact assert, not a regression test: it also passes on the code from before the sync fix,
/// whose assert allowed a slack of one hop, and it checks nothing in release builds.
#[test]
fn sidechain_tracker_frames_stay_in_step() {
    big_stack(|| {
        for block in [64usize, 128, 384] {
            let mut r = rig(&[(0, PitchSource::SidechainNotes, ChordSnap::ByBin)]);
            for b in 0..600usize {
                let x = tone(&[G2, B2, D3], b * block, block);
                let mut main = [x.clone(), x.clone()];
                if (b >= 3 && b < 300) || b >= 317 {
                    let mut aux = [x.clone(), x];
                    process_block(&mut r, &mut main, Some(&mut aux));
                } else {
                    process_block(&mut r, &mut main, None);
                }
            }
        }
    });
}

/// An aux buffer shorter than the block does not put the sidechain out of phase: the framer still
/// advances by the whole block (the exact step assert in `Pipeline::process`, debug builds).
#[test]
fn short_aux_buffer_stays_in_step() {
    big_stack(|| {
        let mut r = rig(&[(0, PitchSource::SidechainNotes, ChordSnap::ByBin)]);
        for b in 0..100usize {
            let x = tone(&[G2, B2, D3], b * HOP, HOP);
            let mut main = [x.clone(), x.clone()];
            let n = if b % 7 == 3 { HOP - 100 } else { HOP };
            let mut aux = [x[..n].to_vec(), x[..n].to_vec()];
            process_block(&mut r, &mut main, Some(&mut aux));
        }
    });
}

/// `ScStft::advance` leaves the framer where the same stretch of silence through `process` would.
#[test]
fn advancing_equals_processing_silence() {
    let signal: Vec<f32> = (0..64).map(|i| i as f32 + 1.0).collect();
    for skip in [1usize, 3, 4, 15, 16, 17, 40] {
        let run = |advance: bool| {
            let mut s = ScStft::new(16);
            let mut blocks: Vec<Vec<f32>> = Vec::new();
            s.process(Some([&signal[..], &signal[..]]), 21, 4, |_, _| {});
            if advance {
                s.advance(skip);
            } else {
                s.process(None, skip, 4, |_, _| {});
            }
            s.process(Some([&signal[..], &signal[..]]), 30, 4, |_, b| blocks.push(b.to_vec()));
            blocks
        };
        assert_eq!(run(true), run(false), "skip {skip}");
    }
}
