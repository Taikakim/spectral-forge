use num_complex::Complex;
use crate::params::{FxChannelTarget, StereoLink};
use super::{ModuleContext, ModuleType, SpectralModule};

/// Map a per-bin threshold curve gain (linear, 1.0 = neutral) to dBFS threshold.
/// Piecewise anchors: y=-1 (t_db=-18) → -160 dBFS, y=0 → -20 dBFS, y=+1 → 0 dBFS.
/// Mirrors the idx=9 arm of `gain_to_display` in `editor::curve` for WYSIWYG display.
pub fn curve_to_threshold_db(curve_gain: f32) -> f32 {
    let t_db = if curve_gain > 1e-10 { 20.0 * curve_gain.log10() } else { -120.0 };
    let v = if t_db <= 0.0 { -20.0 + (140.0 / 18.0) * t_db } else { -20.0 + (20.0 / 18.0) * t_db };
    v.clamp(-160.0, 0.0)
}

/// Map a per-bin threshold curve gain to a linear magnitude floor, matching
/// the dBFS shown by the UI for threshold curves (display indices 0 and 9).
/// Compare a bin's magnitude (not magnitude-squared) directly against the
/// return value, or compare squared magnitude against `lin * lin`.
#[inline]
pub fn curve_gain_to_threshold_lin(curve_gain: f32) -> f32 {
    10.0_f32.powf(curve_to_threshold_db(curve_gain) / 20.0)
}

/// Peak amplitude (dBFS -80) below which a hop counts as silent for the first capture.
const CAPTURE_FLOOR_AMP: f32 = 1e-4;

/// Freeze state of one channel. `process` runs once per channel per hop, so every counter,
/// snapshot and phase trajectory is kept per channel.
#[derive(Default)]
struct FreezeChannel {
    frozen_bins:      Vec<Complex<f32>>,
    freeze_target:    Vec<Complex<f32>>,
    freeze_port_t:    Vec<f32>,
    freeze_hold_hops: Vec<u32>,
    freeze_accum:     Vec<f32>,
    freeze_captured:  bool,
    /// Consecutive hops with signal seen before the first capture.
    signal_hops:      usize,
    /// Captured unwrapped phase, advanced every hop and snapped to the live unwrapped phase on
    /// first capture and on each per-bin retrigger.
    frozen_unwrapped: Vec<f32>,
}

impl FreezeChannel {
    fn new(n: usize) -> Self {
        Self {
            frozen_bins:      vec![Complex::new(0.0, 0.0); n],
            freeze_target:    vec![Complex::new(0.0, 0.0); n],
            freeze_port_t:    vec![1.0; n],
            freeze_hold_hops: vec![0; n],
            freeze_accum:     vec![0.0; n],
            freeze_captured:  false,
            signal_hops:      0,
            frozen_unwrapped: vec![0.0; n],
        }
    }

    fn clear(&mut self) {
        self.frozen_bins.fill(Complex::new(0.0, 0.0));
        self.freeze_target.fill(Complex::new(0.0, 0.0));
        self.freeze_port_t.fill(1.0);
        self.freeze_hold_hops.fill(0);
        self.freeze_accum.fill(0.0);
        self.frozen_unwrapped.fill(0.0);
        self.freeze_captured = false;
        self.signal_hops = 0;
    }
}

pub struct FreezeModule {
    channels:         [FreezeChannel; 2],
    fft_size:         usize,
    sample_rate:      f32,
    /// Phase 4.3c — per-module PLPV unwrapped-phase advance enable. Mirrors
    /// `params.plpv_freeze_enable`; written each audio block by the Pipeline
    /// via `FxMatrix::set_plpv_freeze_enable`. Default `true` matches the
    /// param default so a freshly-constructed module behaves identically to
    /// one with the param applied.
    plpv_enabled:     bool,
    #[cfg(any(test, feature = "probe"))]
    last_probe: crate::dsp::modules::ProbeSnapshot,
}

impl FreezeModule {
    pub fn new() -> Self {
        Self {
            channels:         Default::default(),
            fft_size:         2048,
            sample_rate:      44100.0,
            plpv_enabled:     true,
            #[cfg(any(test, feature = "probe"))]
            last_probe: Default::default(),
        }
    }
}

impl Default for FreezeModule {
    fn default() -> Self { Self::new() }
}

impl SpectralModule for FreezeModule {
    fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate    = sample_rate;
        self.fft_size       = fft_size;
        let n               = fft_size / 2 + 1;
        self.channels       = [FreezeChannel::new(n), FreezeChannel::new(n)];
    }

    fn process(
        &mut self,
        channel: usize,
        _stereo_link: StereoLink,
        _target: FxChannelTarget,
        bins: &mut [Complex<f32>],
        _sidechain: Option<&[f32]>,
        curves: &[&[f32]],
        suppression_out: &mut [f32],
        _physics: Option<&mut crate::dsp::bin_physics::BinPhysics>,
        ctx: &ModuleContext<'_>,
    ) {
        let plpv_enabled = self.plpv_enabled;
        let ch = &mut self.channels[channel.min(1)];
        debug_assert_eq!(bins.len(), ch.frozen_bins.len(),
            "FreezeModule: bins/buffer size mismatch — call reset() before process()");

        use crate::dsp::pipeline::OVERLAP;
        let hop_ms = ctx.fft_size as f32 / (OVERLAP as f32 * self.sample_rate) * 1000.0;
        // Loop-invariant per-hop phase advance (per k=1): matches the constant
        // used by the Pipeline's unwrap/damp stages — see src/dsp/pipeline.rs.
        let two_pi_hop_over_n = 2.0 * std::f32::consts::PI
            * (ctx.fft_size as f32 / OVERLAP as f32)
            / ctx.fft_size as f32;

        // Phase 4.3c — bind the PLPV trajectory once. When this is `Some`, the
        // Pipeline's re-wrap stage afterwards recomputes
        //   bins[k] = polar(|bins[k]|, principal_arg(unwrapped[k]))
        // so we mutate the unwrapped trajectory directly. The complex-space
        // mix into `bins[k]` below still controls magnitude end-to-end (the
        // rewrap reads its norm), but its phase is discarded. When `None`,
        // the legacy complex-mix algorithm runs verbatim and bin phase is
        // whatever the existing algorithm produces.
        //
        // v1 simplification: PLPV-on path snaps phase on retrigger (no phase
        // portamento). Magnitude portamento via `freeze_port_t` is unaffected.
        // Full phase-portamento can land in a later phase if needed.
        let plpv = if plpv_enabled { ctx.unwrapped_phase } else { None };

        // The first capture waits for OVERLAP hops with signal: the first hops after a reset are
        // mostly zeros, and a bin that never crosses the threshold holds its first capture for
        // good (which cost up to 11 dB at large FFT sizes). The first of those hops may hold only
        // a tail, so the window is at least about 3/4 full. Waiting one hop more captured a
        // louder frame and broke the level rule (+4.2 dB at FFT 2048). Until then the input passes.
        if !ch.freeze_captured {
            let floor = CAPTURE_FLOOR_AMP * ctx.fft_size as f32 / 4.0;
            let has_signal = bins.iter().any(|b| b.norm_sqr() > floor * floor);
            ch.signal_hops = if has_signal { ch.signal_hops + 1 } else { 0 };
        }
        if !ch.freeze_captured && ch.signal_hops >= OVERLAP {
            // Capture the current frame as initial frozen state.
            ch.frozen_bins.copy_from_slice(bins);
            ch.freeze_target.copy_from_slice(bins);
            ch.freeze_port_t.fill(1.0);
            ch.freeze_hold_hops.fill(0);
            ch.freeze_accum.fill(0.0);
            // PLPV: capture the unwrapped-phase trajectory at the same moment
            // as the magnitude capture. Subsequent hops will advance it by
            // the canonical 2π·k·hop/N step until a per-bin retrigger.
            if let Some(unwrapped) = plpv {
                for k in 0..ch.frozen_unwrapped.len() {
                    ch.frozen_unwrapped[k] = unwrapped[k].get();
                }
            }
            ch.freeze_captured = true;
        }

        // Calibrate threshold to raw FFT bin magnitudes.
        // Raw bins for a 0 dBFS sine ≈ fft_size/4, matching the Dynamics compressor convention.
        let norm_factor = ctx.fft_size as f32 / 4.0;

        let n = bins.len();

        #[cfg(any(test, feature = "probe"))]
        let mut probe_length_ms:     f32 = 0.0;
        #[cfg(any(test, feature = "probe"))]
        let mut probe_threshold_db:  f32 = 0.0;
        #[cfg(any(test, feature = "probe"))]
        let mut probe_portamento_ms: f32 = 0.0;
        #[cfg(any(test, feature = "probe"))]
        let mut probe_resistance:    f32 = 0.0;
        #[cfg(any(test, feature = "probe"))]
        let mut probe_mix_pct:       f32 = 0.0;

        for k in 0..n {
            let dry = bins[k];
            let mix = curves.get(4).and_then(|c| c.get(k)).copied().unwrap_or(1.0).clamp(0.0, 1.0);

            // Map per-bin curve gains to physical parameter values.
            let length_ms   = (curves.get(0).and_then(|c| c.get(k)).copied().unwrap_or(1.0)
                               * 500.0).clamp(0.0, 4000.0);
            let length_hops = ((length_ms / hop_ms).ceil() as u32).max(1);

            let thr_gain      = curves.get(1).and_then(|c| c.get(k)).copied().unwrap_or(1.0);
            // Multiply by norm_factor so threshold_lin is on the same scale as bins[k].norm().
            let threshold_lin = curve_gain_to_threshold_lin(thr_gain) * norm_factor;
            #[cfg(any(test, feature = "probe"))]
            let threshold_db  = curve_to_threshold_db(thr_gain);

            // Range adjusted on 2026-05-07 (D-1b): the previous 0..1000 ms
            // ceiling at curve gain * 200 made even the neutral position
            // (200 ms) feel sluggish on percussive freezes. New mapping:
            // neutral = 150 ms, ceiling = 750 ms, floor = 1 ms (not 0:
            // a true-zero portamento was rejected by the user — freezes
            // need at least one hop of glide so the capture doesn't snap
            // visibly).
            let port_ms   = (curves.get(2).and_then(|c| c.get(k)).copied().unwrap_or(1.0)
                             * 150.0).clamp(1.0, 750.0);
            let port_hops = (port_ms / hop_ms).max(0.5);

            // Resistance is a dimensionless relative-excess threshold (0–2).
            // Accumulation uses normalised excess (mag/threshold − 1), so the value
            // is independent of signal level and FFT size.
            let resistance = curves.get(3).and_then(|c| c.get(k)).copied().unwrap_or(1.0)
                             .clamp(0.0, 2.0);

            #[cfg(any(test, feature = "probe"))]
            if k == n / 2 {
                probe_length_ms     = length_ms;
                probe_threshold_db  = threshold_db;
                probe_portamento_ms = port_ms;
                probe_resistance    = resistance;
                probe_mix_pct       = mix * 100.0;
            }

            if !ch.freeze_captured {
                continue; // the input passes until the first capture
            }

            if ch.freeze_port_t[k] < 1.0 {
                // Portamento in progress: advance and interpolate.
                ch.freeze_port_t[k] = (ch.freeze_port_t[k] + 1.0 / port_hops).min(1.0);
                let t = ch.freeze_port_t[k];
                ch.frozen_bins[k] = Complex::new(
                    ch.frozen_bins[k].re * (1.0 - t) + ch.freeze_target[k].re * t,
                    ch.frozen_bins[k].im * (1.0 - t) + ch.freeze_target[k].im * t,
                );
            } else {
                // Settled: hold and accumulate excess energy toward next transition.
                ch.freeze_hold_hops[k] += 1;
                let mag = bins[k].norm();
                if mag > threshold_lin && threshold_lin > 0.0 {
                    // Per-hop accumulation: log-scaled excess (dB above
                    // threshold) divided by 20 (so +20 dB = 1.0/hop equiv),
                    // CAPPED at 0.1 per hop. The cap is what makes
                    // resistance audibly meaningful — without it, typical
                    // mixes sit 20–30 dB above threshold and the prior
                    // linear `mag/threshold - 1` formula added 10–30 per
                    // hop, blowing through any resistance ≤ 2 in a single
                    // hop. With the cap, resistance maps to a real time
                    // range:
                    //   resistance 0   → instant (next hop crossing thr)
                    //   resistance 1   → ~10 hops  (~120 ms @ fft 2048 / 44.1k)
                    //   resistance 2   → ~20 hops  (~240 ms)
                    // and faint excess (+0.5 dB) takes proportionally
                    // longer at any resistance.
                    let excess_db = 20.0 * (mag / threshold_lin).log10();
                    let increment = (excess_db / 20.0).clamp(0.0, 0.1);
                    ch.freeze_accum[k] += increment;
                }
                // Trigger when hold duration AND accumulated excess both met.
                if ch.freeze_hold_hops[k] >= length_hops && ch.freeze_accum[k] >= resistance {
                    ch.freeze_target[k]    = bins[k];
                    ch.freeze_port_t[k]    = 0.0;
                    ch.freeze_hold_hops[k] = 0;
                    ch.freeze_accum[k]     = 0.0;
                    // PLPV: re-snap the frozen unwrapped phase for THIS bin.
                    // Magnitude enters portamento via freeze_port_t; phase
                    // snaps instantly (v1 simplification — see top of process()).
                    if let Some(unwrapped) = plpv {
                        ch.frozen_unwrapped[k] = unwrapped[k].get();
                    }
                }
            }

            let wet = ch.frozen_bins[k];

            bins[k] = Complex::new(
                dry.re * (1.0 - mix) + wet.re * mix,
                dry.im * (1.0 - mix) + wet.im * mix,
            );

            // Phase 4.3c — PLPV phase trajectory.
            // The Pipeline's re-wrap stage will overwrite bins[k]'s phase with
            // the principal arg of `unwrapped[k]`, so we must steer the
            // unwrapped slice here rather than touching bins[k]'s phase. The
            // magnitude path above is preserved end-to-end (the rewrap reads
            // `bins[k].norm()` only).
            //
            // Mix in unwrapped (continuous) phase space — smooth across 2π
            // wraps, no glitches. This intentionally differs from the
            // complex-space mix used on the PLPV-off path (same trade-off as
            // 4.3b PhaseSmear).
            if let Some(unwrapped) = plpv {
                // Canonical phase-vocoder advance. Matches the Pipeline's
                // own `two_pi_hop_over_n * k` constant used in the unwrap
                // damping step (src/dsp/pipeline.rs). Wrap to (-π, π] so
                // the accumulator stays in the same modulo space as the
                // pipeline's unwrapped phase — required for indefinite
                // numerical stability.
                ch.frozen_unwrapped[k] = crate::dsp::plpv::principal_arg(
                    ch.frozen_unwrapped[k] + two_pi_hop_over_n * (k as f32)
                );
                let dry_p    = unwrapped[k].get();
                let frozen_p = ch.frozen_unwrapped[k];
                // Geodesic phase blend on the unit circle, the same shape
                // the pvx reference uses for ambient phase mixing
                // (`xp.angle((1-mix)·e^{iφ₁} + mix·e^{iφ₂})`). This is
                // wraparound-correct: equal-but-opposite wrapped phases
                // average to π (the long way around), not 0.
                let blend_c = num_complex::Complex::<f32>::from_polar(1.0, dry_p) * (1.0 - mix)
                            + num_complex::Complex::<f32>::from_polar(1.0, frozen_p) * mix;
                unwrapped[k].set(blend_c.arg());
            }
        }

        #[cfg(any(test, feature = "probe"))]
        {
            self.last_probe = crate::dsp::modules::ProbeSnapshot {
                length_ms:     Some(probe_length_ms),
                threshold_db:  Some(probe_threshold_db),
                portamento_ms: Some(probe_portamento_ms),
                resistance:    Some(probe_resistance),
                mix_pct:       Some(probe_mix_pct),
                ..Default::default()
            };
        }

        suppression_out.fill(0.0);
    }

    fn clear_state(&mut self) {
        // Zero all captured/interpolation state and release any frozen snapshot.
        // The next process() call will re-capture from live audio, as if the module
        // was freshly instantiated.
        for ch in self.channels.iter_mut() { ch.clear(); }
    }

    fn tail_length(&self) -> u32 { self.fft_size as u32 }
    fn module_type(&self) -> ModuleType { ModuleType::Freeze }
    fn num_curves(&self) -> usize { 5 }

    /// Phase 4.3c — propagated each block by `FxMatrix::set_plpv_freeze_enable`.
    fn set_plpv_freeze_enabled(&mut self, enabled: bool) {
        self.plpv_enabled = enabled;
    }

    #[cfg(any(test, feature = "probe"))]
    fn last_probe(&self) -> crate::dsp::modules::ProbeSnapshot { self.last_probe }
}
