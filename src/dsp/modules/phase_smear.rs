use num_complex::Complex;
use crate::params::{FxChannelTarget, StereoLink};
use crate::dsp::utils::xorshift64;
use crate::dsp::pipeline::{MAX_NUM_BINS, OVERLAP};
use super::{ModuleContext, ModuleType, SpectralModule};

/// Power of the decorrelated part of randomised frames relative to the coherent part after
/// overlap-add. Randomised phases spread a frame's energy evenly over the frame, so the ratio is
/// mean(w^2) / sum over the overlapping frames of w^2 = 0.375 / 1.5 for Hann at 4x overlap
/// (-6 dB), for tones and noise alike.
const INCOHERENT_POWER: f32 = 0.25;

/// Mean of cos(theta) for theta uniform in [-a, a]: the share of a bin that stays coherent.
#[inline]
fn coherent_share(a: f32) -> f32 {
    if a.abs() < 1e-3 { 1.0 } else { a.sin() / a }
}

/// Static per-bin gain that restores the level randomisation loses in the overlap-add, for an
/// output of expected amplitude `coherent` plus a random part of amplitude `random` (relative
/// to the input bin).
#[inline]
fn smear_makeup(coherent: f32, random_sq: f32) -> f32 {
    (coherent * coherent + INCOHERENT_POWER * random_sq).max(INCOHERENT_POWER).recip().sqrt()
}

pub struct PhaseSmearModule {
    rng_state: u64,
    peak_env: Vec<f32>,
    sample_rate: f32,
    fft_size: usize,
    /// Phase 4.3b — per-module PLPV unwrapped-phase randomization enable. Mirrors
    /// `params.plpv_phase_smear_enable`; written each audio block by the Pipeline
    /// via `FxMatrix::set_plpv_phase_smear_enable`. Default `true` matches the
    /// param default so a freshly-constructed module behaves identically to one
    /// with the param applied.
    plpv_enabled: bool,
    #[cfg(any(test, feature = "probe"))]
    last_probe: crate::dsp::modules::ProbeSnapshot,
}

impl PhaseSmearModule {
    pub fn new() -> Self {
        Self {
            rng_state: 0x123456789abcdef0,
            peak_env: vec![0.0f32; MAX_NUM_BINS],
            sample_rate: 44100.0,
            fft_size: 2048,
            plpv_enabled: true,
            #[cfg(any(test, feature = "probe"))]
            last_probe: Default::default(),
        }
    }

}

impl Default for PhaseSmearModule {
    fn default() -> Self { Self::new() }
}

impl SpectralModule for PhaseSmearModule {
    fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.fft_size = fft_size;
        for v in &mut self.peak_env { *v = 0.0; }
    }

    fn clear_state(&mut self) {
        self.peak_env.fill(0.0);
    }

    fn process(
        &mut self,
        _channel: usize,
        _stereo_link: StereoLink,
        _target: FxChannelTarget,
        bins: &mut [Complex<f32>],
        sidechain: Option<&[f32]>,
        curves: &[&[f32]],
        suppression_out: &mut [f32],
        _physics: Option<&mut crate::dsp::bin_physics::BinPhysics>,
        ctx: &ModuleContext<'_>,
    ) {
        if bins.is_empty() { suppression_out.fill(0.0); return; }
        let last = bins.len() - 1;
        let hop_ms = self.fft_size as f32 / (OVERLAP as f32 * self.sample_rate) * 1000.0;
        #[cfg(any(test, feature = "probe"))]
        let probe_k = bins.len() / 2;

        #[cfg(any(test, feature = "probe"))]
        let mut probe_amount_pct:  f32 = 0.0;
        #[cfg(any(test, feature = "probe"))]
        let mut probe_peak_hold_ms: f32 = 0.0;
        #[cfg(any(test, feature = "probe"))]
        let mut probe_mix_pct:     f32 = 0.0;

        // Phase 4.3b — bind the PLPV trajectory once. When this is `Some`, the
        // Pipeline's re-wrap stage afterwards recomputes
        //   bins[k] = polar(|bins[k]|, principal_arg(unwrapped[k]))
        // so on that path we must not write phase into bins[k] (it would be
        // discarded): the phase goes onto the unwrapped trajectory and bins[k]'s
        // magnitude carries the make-up. When `None`, we fall through to the
        // legacy wrapped-phase + complex-space mix.
        // LLVM hoists the per-iteration `match` into a single ptr-or-null check.
        let plpv = if self.plpv_enabled { ctx.unwrapped_phase } else { None };

        for k in 0..bins.len() {
            // Always advance PRNG to keep the sequence independent of skipping.
            let rand = xorshift64(&mut self.rng_state);
            // DC (k=0) and Nyquist (k=last) must stay real for IFFT correctness.
            if k == 0 || k == last { continue; }

            // ── Per-bin compute (shared) ────────────────────────────────────
            let sc_raw = sidechain.and_then(|s| s.get(k)).copied().unwrap_or(0.0).max(0.0);
            let hold_c = curves.get(1).and_then(|c| c.get(k)).copied().unwrap_or(1.0);
            let hold_ms = super::peak_hold_curve_to_ms(hold_c);
            let rel = (-hop_ms / hold_ms.max(0.1)).exp();
            if sc_raw > self.peak_env[k] {
                self.peak_env[k] = sc_raw;
            } else {
                self.peak_env[k] = rel * self.peak_env[k] + (1.0 - rel) * sc_raw;
            }
            let sc_mod = self.peak_env[k].min(1.0);

            let amount_curve = curves.get(0).and_then(|c| c.get(k))
                               .copied().unwrap_or(1.0).clamp(0.0, 2.0);
            let per_bin    = (amount_curve * (1.0 + sc_mod)).clamp(0.0, 2.0);
            let phase_range_g = curves.get(3).and_then(|c| c.get(k)).copied().unwrap_or(1.0);
            let max_phase  = phase_range_g * std::f32::consts::PI;
            let scale      = per_bin * max_phase;
            let rand_phase = (rand as f32 / u64::MAX as f32 * 2.0 - 1.0) * scale;
            let mix = curves.get(2).and_then(|c| c.get(k))
                            .copied().unwrap_or(1.0).clamp(0.0, 1.0);

            // ── Write site (PLPV vs. legacy) ────────────────────────────────
            // PLPV path uses a phase-space lerp:
            //   out_phase = (1 - mix)·unwrapped[k] + mix·(unwrapped[k] + rand_phase)
            //             = unwrapped[k] + mix·rand_phase
            // The legacy path uses a complex-space lerp on (re, im). These are
            // intentionally different audible algorithms — the phase-space lerp
            // keeps each bin's magnitude (up to the static make-up) and is discarded
            // after this hop.
            match plpv {
                Some(unwrapped) => {
                    // Only modify the global phase accumulator when the bin has signal.
                    // With zero-magnitude bins (no routing to this slot), writing a random
                    // phase delta would corrupt the pipeline's unwrapped_phase buffer and
                    // apply phase smear to the master output regardless of routing.
                    if bins[k].norm_sqr() > 1e-20 {
                        unwrapped[k].set(crate::dsp::plpv::principal_arg(
                            unwrapped[k].get() + rand_phase * mix));
                        // The re-wrap stage takes the magnitude from bins[k].
                        let c = coherent_share(scale * mix);
                        bins[k] *= smear_makeup(c, 1.0 - c * c);
                    }
                }
                None => {
                    let dry = bins[k];
                    let (mag, phase) = (dry.norm(), dry.arg());
                    let wet = Complex::from_polar(mag, phase + rand_phase);
                    let c = coherent_share(scale);
                    // With only this module's toggle off, the pipeline's re-wrap still runs
                    // and replaces the phase written here: there is no smear to make up for.
                    let makeup = if ctx.unwrapped_phase.is_some() {
                        1.0
                    } else {
                        smear_makeup(1.0 - mix + mix * c, mix * mix * (1.0 - c * c))
                    };
                    bins[k] = Complex::new(
                        dry.re * (1.0 - mix) + wet.re * mix,
                        dry.im * (1.0 - mix) + wet.im * mix,
                    ) * makeup;
                }
            }

            // ── Probe (shared) ──────────────────────────────────────────────
            #[cfg(any(test, feature = "probe"))]
            if k == probe_k {
                probe_amount_pct   = amount_curve * 100.0;
                probe_peak_hold_ms = hold_ms;
                probe_mix_pct      = mix * 100.0;
            }
        }

        #[cfg(any(test, feature = "probe"))]
        {
            self.last_probe = crate::dsp::modules::ProbeSnapshot {
                amount_pct:    Some(probe_amount_pct),
                peak_hold_ms:  Some(probe_peak_hold_ms),
                mix_pct:       Some(probe_mix_pct),
                ..Default::default()
            };
        }

        suppression_out.fill(0.0);
    }

    fn module_type(&self) -> ModuleType { ModuleType::PhaseSmear }
    fn num_curves(&self) -> usize { 4 }

    /// Phase 4.3b — propagated each block by `FxMatrix::set_plpv_phase_smear_enable`.
    fn set_plpv_phase_smear_enabled(&mut self, enabled: bool) {
        self.plpv_enabled = enabled;
    }

    #[cfg(any(test, feature = "probe"))]
    fn last_probe(&self) -> crate::dsp::modules::ProbeSnapshot { self.last_probe }
}
