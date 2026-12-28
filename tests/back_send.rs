//! A send from a later slot back to an earlier one (a cell below the matrix diagonal) is settable in
//! the UI and by automation, and the UI says it is silent: the engine is forward-only. It was not:
//! the earlier slot read the later slot's output of the previous call (in stereo, the other
//! channel's), an unbounded feedback loop at sends near or above 1.

mod common;

use common::pipeline_rig::{process_block, Rig, BLOCK, SR};
use spectral_forge::bridge::SharedState;
use spectral_forge::dsp::modules::ModuleType as T;
use spectral_forge::dsp::pipeline::Pipeline;
use spectral_forge::params::SpectralForgeParams;

/// Slot 0 (Gain) -> slot 1 (Gain) -> Master, plus `back` from slot 1 into slot 0. Returns the
/// output of 200 blocks of a tone on the left only.
fn run(back: f32) -> Vec<[Vec<f32>; 2]> {
    let params = SpectralForgeParams::default();
    let mut types = [T::Empty; 9];
    types[0] = T::Gain;
    types[1] = T::Gain;
    types[8] = T::Master;
    *params.slot_module_types.lock() = types;
    {
        let mut m = params.route_matrix.lock();
        m.send[1][2] = 0.0;
        m.send[1][8] = 1.0;
        m.send[1][0] = back;
    }
    params.migrate_legacy_if_needed();
    params.mix.smoothed.reset(1.0);
    let pipeline = Pipeline::new(SR, 2, 2048, &types, 1.0);
    let shared = SharedState::new(2048, SR);
    for s in 0..2 {
        for c in 0..7 {
            let mut tx = shared.curve_tx[s][c].lock();
            tx.input_buffer_mut().fill(1.0);
            tx.publish();
        }
    }
    let mut rig = Rig { pipeline, params, shared };
    (0..200).map(|b| {
        let l: Vec<f32> = (0..BLOCK).map(|i| 0.1 * ((b * BLOCK + i) as f32 * 0.05).sin()).collect();
        let mut x = [l, vec![0.0; BLOCK]];
        process_block(&mut rig, &mut x, None);
        x
    }).collect()
}

#[test]
fn back_send_is_silent() {
    std::thread::Builder::new().stack_size(256 << 20).spawn(|| {
        let plain = run(0.0);
        let peak = |v: &[[Vec<f32>; 2]]| v.iter().flatten().flatten().fold(0.0f32, |a, x| {
            if x.is_finite() { a.max(x.abs()) } else { f32::INFINITY }
        });
        assert!(peak(&plain) > 0.01, "the forward chain passes the tone");
        for back in [0.5f32, 1.0, 2.0] {
            let out = run(back);
            eprintln!("back send {back}: peak {} (without: {})", peak(&out), peak(&plain));
            assert!(out == plain, "back send {back} changed the output: peak {} vs {}", peak(&out), peak(&plain));
        }
    }).unwrap().join().unwrap();
}
