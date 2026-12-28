//! Block-by-block driver for `Pipeline::process` (nih-plug buffers, an optional sidechain input)
//! and the synthetic chord the pitch-hub tests play. Shared by `pitch_hub_pipeline.rs` and
//! `pitch_hub_alloc.rs`.
#![allow(dead_code)]

use nih_plug::buffer::Buffer;
use nih_plug::context::process::Transport;
use nih_plug::prelude::AuxiliaryBuffers;

use spectral_forge::bridge::SharedState;
use spectral_forge::dsp::modules::harmony::HarmonyMode;
use spectral_forge::dsp::modules::ModuleType;
use spectral_forge::dsp::pipeline::Pipeline;
use spectral_forge::dsp::pitch_hub::{ChordSnap, PitchSource};
use spectral_forge::params::SpectralForgeParams;

pub const SR: f32 = 48_000.0;
pub const FFT: usize = 2048;
pub const BLOCK: usize = 512; // one hop per block

pub struct Rig {
    pub pipeline: Pipeline,
    pub params: SpectralForgeParams,
    pub shared: SharedState,
}

/// A pipeline with a Harmony slot (Chordification) in slot 0 and the Master in slot 8.
pub fn rig(sources: &[(usize, PitchSource, ChordSnap)]) -> Rig {
    let params = SpectralForgeParams::default();
    let mut types = [ModuleType::Empty; 9];
    types[0] = ModuleType::Harmony;
    types[8] = ModuleType::Master;
    for &(s, _, _) in sources {
        types[s] = ModuleType::Harmony;
    }
    *params.slot_module_types.lock() = types;
    for &(s, src, snap) in sources {
        params.slot_harmony_mode.lock()[s] = HarmonyMode::Chordification;
        params.slot_pitch_source.lock()[s] = src;
        params.slot_chord_snap.lock()[s] = snap;
    }
    // The plugin wrapper initialises the smoothers and `initialize()` migrates the routing matrix;
    // without both the wet path is silent (matrix cells and Mix at 0) and the output is the dry
    // signal.
    params.migrate_legacy_if_needed();
    params.mix.smoothed.reset(1.0);
    let pipeline = Pipeline::new(SR, 2, FFT, &types, 1.0);
    let shared = SharedState::new(FFT, SR);
    Rig { pipeline, params, shared }
}

/// A transport with nothing set. All-zero is a valid `Transport` (bools false, `Option`s `None`);
/// its constructor is crate-private.
fn transport() -> Transport {
    unsafe { std::mem::zeroed() }
}

/// Runs one block through `rig`. `aux` is the sidechain input (`None` = not connected).
pub fn process_block(rig: &mut Rig, main: &mut [Vec<f32>; 2], aux: Option<&mut [Vec<f32>; 2]>) {
    process_block_with(rig, main, aux, |run| run());
}

/// Like `process_block`, with the `Pipeline::process` call itself handed to `guard` (the
/// allocation tests run it inside their no-allocation scope; building the buffers stays outside).
pub fn process_block_with(
    rig: &mut Rig,
    main: &mut [Vec<f32>; 2],
    aux: Option<&mut [Vec<f32>; 2]>,
    guard: impl FnOnce(&mut dyn FnMut()),
) {
    let n = main[0].len();
    let mut buffer = Buffer::default();
    unsafe {
        buffer.set_slices(n, |s| {
            let (a, b) = main.split_at_mut(1);
            *s = vec![&mut a[0][..], &mut b[0][..]];
        });
    }
    let mut aux_buf = Buffer::default();
    let mut aux_in: Vec<Buffer> = Vec::new();
    if let Some(aux) = aux {
        unsafe {
            // Its own length: a test may hand in an aux shorter than the block.
            aux_buf.set_slices(aux[0].len(), |s| {
                let (a, b) = aux.split_at_mut(1);
                *s = vec![&mut a[0][..], &mut b[0][..]];
            });
        }
        aux_in.push(aux_buf);
    }
    let mut aux_out: Vec<Buffer> = Vec::new();
    let mut aux_bufs = AuxiliaryBuffers { inputs: &mut aux_in, outputs: &mut aux_out };
    let t = transport();
    let Rig { pipeline, params, shared } = rig;
    guard(&mut || pipeline.process(&mut buffer, &mut aux_bufs, shared, params, &t));
}

/// A note: a few harmonics with falling amplitude, so the series finder sees a pitched sound.
pub fn tone(freqs: &[f32], from: usize, n: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; n];
    for &f in freqs {
        for h in 1..=12 {
            let amp = 0.08 / h as f32;
            let w = 2.0 * std::f32::consts::PI * f * h as f32 / SR;
            for (i, o) in out.iter_mut().enumerate() {
                *o += amp * (w * (from + i) as f32).sin();
            }
        }
    }
    out
}

// G2 B2 D3: of the triads tried, the one the tracker resolves into several notes.
pub const G2: f32 = 98.0;
pub const B2: f32 = 123.47;
pub const D3: f32 = 146.83;

/// Plays the chord until `src` shows a target on channel 0 (at most `max_blocks` blocks); returns
/// the next block index. Which chord the tracker reads out of the synthetic voices is its own
/// business (it settles on a B minor-ish reading here); these tests are about the plumbing.
pub fn play_until_target(rig: &mut Rig, start_block: usize, max_blocks: usize, with_aux: bool, src: PitchSource) -> usize {
    for b in start_block..start_block + max_blocks {
        play_chord(rig, b, 1, with_aux);
        if rig.pipeline.pitch_hub().target(src, 0).is_some() {
            return b + 1;
        }
    }
    panic!("no target on {src:?} after {max_blocks} blocks");
}

/// Plays the chord for `blocks` blocks (main input; `aux` too when `with_aux`).
pub fn play_chord(rig: &mut Rig, start_block: usize, blocks: usize, with_aux: bool) {
    for b in start_block..start_block + blocks {
        let x = tone(&[G2, B2, D3], b * BLOCK, BLOCK);
        let mut main = [x.clone(), x.clone()];
        if with_aux {
            // The sidechain tracker reads the mid (L+R)/sqrt(2); this gain is one at which it
            // resolves the synthetic voices into a chord (it is sensitive to the level).
            let quiet: Vec<f32> = x.iter().map(|v| v * 0.25).collect();
            let mut aux = [quiet.clone(), quiet];
            process_block(rig, &mut main, Some(&mut aux));
        } else {
            process_block(rig, &mut main, None);
        }
    }
}

pub fn has_target(rig: &Rig, src: PitchSource, ch: usize) -> bool {
    rig.pipeline.pitch_hub().target(src, ch).is_some()
}
