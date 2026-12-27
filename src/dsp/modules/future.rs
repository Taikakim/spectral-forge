use num_complex::Complex;
use serde::{Deserialize, Serialize};
use crate::params::{FxChannelTarget, StereoLink};
use super::{ModuleContext, ModuleType, SpectralModule};

pub const MAX_ECHO_FRAMES: usize = 64;
/// Print-Through: most a bin may grow over the louder of its dry level and its delayed leak (+3 dB).
const PRINT_THROUGH_CEILING: f32 = 1.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FutureMode {
    #[default]
    PrintThrough,
    PreEcho,
}

impl FutureMode {
    pub fn label(self) -> &'static str {
        match self {
            FutureMode::PrintThrough => "Print-Through",
            FutureMode::PreEcho      => "Pre-Echo",
        }
    }
}

pub struct FutureModule {
    mode:        FutureMode,
    fft_size:    usize,
    sample_rate: f32,
    /// Ring buffer of write-ahead frames per channel. `[channel][frame_idx][bin]`.
    ring:        [Vec<Vec<Complex<f32>>>; 2],
    write_pos:   [usize; 2],
    /// Per-channel scratch for the PrintThrough two-pass spread: pass 1 stores
    /// the complex side-bleed value here so pass 2 can `+=` it to ring neighbours
    /// without losing dry phase. Allocated in `reset()`, contents are transient
    /// per `process()` call.
    spread_scratch: [Vec<Complex<f32>>; 2],
    #[cfg(any(test, feature = "probe"))]
    last_probe: crate::dsp::modules::ProbeSnapshot,
}

impl FutureModule {
    pub fn new() -> Self {
        Self {
            mode:        FutureMode::default(),
            fft_size:    2048,
            sample_rate: 44100.0,
            ring:        [Vec::new(), Vec::new()],
            write_pos:   [0; 2],
            spread_scratch: [Vec::new(), Vec::new()],
            #[cfg(any(test, feature = "probe"))]
            last_probe: Default::default(),
        }
    }

    pub fn set_mode(&mut self, mode: FutureMode) { self.mode = mode; }
    pub fn mode(&self) -> FutureMode { self.mode }
}

impl Default for FutureModule {
    fn default() -> Self { Self::new() }
}

impl SpectralModule for FutureModule {
    fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.sample_rate = sample_rate;
        self.fft_size    = fft_size;
        let n = fft_size / 2 + 1;
        for ch in 0..2 {
            self.ring[ch] = (0..MAX_ECHO_FRAMES)
                .map(|_| vec![Complex::new(0.0, 0.0); n])
                .collect();
            self.write_pos[ch] = 0;
            self.spread_scratch[ch] = vec![Complex::new(0.0, 0.0); n];
        }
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
        _ctx: &ModuleContext<'_>,
    ) {
        let ch = channel.min(1);
        let n  = bins.len();
        debug_assert_eq!(self.ring[ch][0].len(), n,
            "FutureModule: bins/ring size mismatch — call reset() before process()");

        let probe_k = n / 2;
        let amount_curve = curves.get(0).copied().unwrap_or(&[][..]);
        let time_curve   = curves.get(1).copied().unwrap_or(&[][..]);
        let spread_curve = curves.get(3).copied().unwrap_or(&[][..]);
        let mix_curve    = curves.get(4).copied().unwrap_or(&[][..]);

        #[cfg(any(test, feature = "probe"))]
        let mut probe_amount_pct = 0.0f32;
        #[cfg(any(test, feature = "probe"))]
        let mut probe_time_hops  = 0u32;
        #[cfg(any(test, feature = "probe"))]
        let mut probe_mix_pct    = 0.0f32;

        match self.mode {
            FutureMode::PrintThrough => {
                // Slot-wide TIME (read once at probe_k).
                let time_gain  = time_curve.get(probe_k).copied().unwrap_or(1.0).clamp(0.0, 2.0);
                let delay_hops = ((time_gain * 8.0).round() as usize).clamp(1, MAX_ECHO_FRAMES - 1);
                let read_pos   = (self.write_pos[ch] + MAX_ECHO_FRAMES - delay_hops) % MAX_ECHO_FRAMES;

                // Pass 1: mix wet→bins; write centre leaked values; store full complex
                // side-bleed in spread_scratch so pass 2 can accumulate to neighbours
                // without losing the original dry phase.
                for k in 0..n {
                    let amount_gain = amount_curve.get(k).copied().unwrap_or(1.0).clamp(0.0, 4.0);
                    let leak_pct    = (amount_gain * 0.8).clamp(0.0, 1.0);
                    let spread_gain = spread_curve.get(k).copied().unwrap_or(0.0).clamp(0.0, 2.0);
                    let spread_pct  = (spread_gain * 0.20).clamp(0.0, 0.50);
                    let mix_gain    = mix_curve.get(k).copied().unwrap_or(1.0).clamp(0.0, 2.0);
                    let mix         = mix_gain.clamp(0.0, 1.0);

                    let dry = bins[k];
                    let wet = self.ring[ch][read_pos][k];
                    // Print-through is additive: the dry signal stays and the delayed leak
                    // is laid over it. Mix scales the leak that is heard.
                    let wet_heard = wet * mix;
                    let mut sum = dry + wet_heard;
                    // A sustained tone returns in phase with itself (a bin-centred sine every hop
                    // multiple), which would comb it up by 5 dB at full leak: hold the sum to
                    // +3 dB over the louder of the dry bin and the print-through.
                    let ceiling = PRINT_THROUGH_CEILING * dry.norm().max(wet_heard.norm());
                    let sum_norm = sum.norm();
                    if sum_norm > ceiling && sum_norm > 1e-12 { sum *= ceiling / sum_norm; }
                    bins[k] = sum;

                    #[cfg(any(test, feature = "probe"))]
                    if k == probe_k {
                        probe_amount_pct = leak_pct * 100.0;
                        probe_time_hops  = delay_hops as u32;
                        probe_mix_pct    = mix * 100.0;
                    }

                    let dry_norm   = dry.norm();
                    let leaked_mag = dry_norm * leak_pct;
                    let phase_unit = if dry_norm > 1e-12 { dry / dry_norm } else { Complex::new(1.0, 0.0) };
                    // Write centre into ring (ring slot was pre-cleared at end of last hop).
                    self.ring[ch][self.write_pos[ch]][k] = phase_unit * (leaked_mag * (1.0 - 2.0 * spread_pct));
                    // Store full complex side value — preserves dry phase even when centre is zero.
                    self.spread_scratch[ch][k] = phase_unit * (leaked_mag * spread_pct);
                }
                // Pass 2: accumulate side bleeds into neighbours (all centres are now written).
                for k in 0..n {
                    let side = self.spread_scratch[ch][k];
                    if side.norm_sqr() < 1e-48 { continue; }
                    if k > 0     { self.ring[ch][self.write_pos[ch]][k - 1] += side; }
                    if k + 1 < n { self.ring[ch][self.write_pos[ch]][k + 1] += side; }
                }
            }
            FutureMode::PreEcho => {
                // Slot-wide TIME (read once at probe_k).
                let time_gain  = time_curve.get(probe_k).copied().unwrap_or(1.0).clamp(0.0, 2.0);
                let delay_hops = ((time_gain * 8.0).round() as usize).clamp(1, MAX_ECHO_FRAMES - 1);
                let read_pos   = (self.write_pos[ch] + MAX_ECHO_FRAMES - delay_hops) % MAX_ECHO_FRAMES;

                // PreEcho needs the THRESHOLD curve (PrintThrough doesn't); declare it here so it
                // doesn't pollute PrintThrough scope.
                let thresh_curve = curves.get(2).copied().unwrap_or(&[][..]);

                for k in 0..n {
                    let amount_gain = amount_curve.get(k).copied().unwrap_or(1.0).clamp(0.0, 4.0);
                    let echo_amp    = amount_gain.clamp(0.0, 2.0);                          // 1.0 nominal
                    let thresh_gain = thresh_curve.get(k).copied().unwrap_or(1.0).clamp(0.0, 2.0);
                    // 0.4 nominal. Cap at 0.4 keeps echo_amp (max 2.0) × feedback ≤ 0.8 < 1.0,
                    // guaranteeing the ring buffer converges to a bounded steady state
                    // (r* = dry / (1 − 2×0.4) = 5) even under sustained input.
                    let feedback    = (thresh_gain * 0.4).clamp(0.0, 0.4);
                    let spread_gain = spread_curve.get(k).copied().unwrap_or(0.0).clamp(0.0, 2.0);
                    let hf_damp     = (spread_gain * 0.20).clamp(0.0, 1.0);                  // 0 nominal, 1.0 = max damping
                    let mix_gain    = mix_curve.get(k).copied().unwrap_or(1.0).clamp(0.0, 2.0);
                    let mix         = mix_gain.clamp(0.0, 1.0);

                    // High-frequency damping factor: 1.0 at bin 0, (1 - hf_damp) at Nyquist.
                    let bin_norm    = k as f32 / (n - 1).max(1) as f32;
                    let damp_factor = 1.0 - hf_damp * bin_norm;

                    let dry = bins[k];
                    let wet = self.ring[ch][read_pos][k] * echo_amp;
                    bins[k] = dry * (1.0 - mix) + wet * mix;

                    #[cfg(any(test, feature = "probe"))]
                    if k == probe_k {
                        probe_amount_pct = echo_amp * 50.0;   // 1.0 nominal → 50%, matching MIX convention
                        probe_time_hops  = delay_hops as u32;
                        probe_mix_pct    = mix * 100.0;
                    }

                    // Write into ring: dry signal + feedback × ring-read, both damped.
                    let to_write = (dry + wet * feedback) * damp_factor;
                    self.ring[ch][self.write_pos[ch]][k] = to_write;
                }
            }
        }

        // Advance write_pos.
        self.write_pos[ch] = (self.write_pos[ch] + 1) % MAX_ECHO_FRAMES;
        // Pre-clear the next slot so the += spread accumulators on the next hop start from zero.
        let next_pos = self.write_pos[ch];
        for k in 0..n { self.ring[ch][next_pos][k] = Complex::new(0.0, 0.0); }

        suppression_out.fill(0.0);

        #[cfg(any(test, feature = "probe"))]
        {
            let hop_size = (self.fft_size as f32) / 4.0;
            let length_ms = (probe_time_hops as f32) * hop_size / self.sample_rate * 1000.0;
            self.last_probe = crate::dsp::modules::ProbeSnapshot {
                amount_pct: Some(probe_amount_pct),
                length_ms:  Some(length_ms),
                mix_pct:    Some(probe_mix_pct),
                ..Default::default()
            };
        }
    }

    fn clear_state(&mut self) {
        for ch in 0..2 {
            for frame in self.ring[ch].iter_mut() {
                frame.fill(Complex::new(0.0, 0.0));
            }
            self.spread_scratch[ch].fill(Complex::new(0.0, 0.0));
        }
        self.write_pos = [0; 2];
    }

    #[cfg(any(test, feature = "probe"))]
    fn last_probe(&self) -> crate::dsp::modules::ProbeSnapshot { self.last_probe }

    fn set_future_mode(&mut self, mode: FutureMode) { self.set_mode(mode); }

    fn tail_length(&self) -> u32 { (self.fft_size as u32) * (MAX_ECHO_FRAMES as u32) / 4 }
    fn module_type(&self) -> ModuleType { ModuleType::Future }
    fn num_curves(&self) -> usize { 5 }
}

/// Per-mode `CurveLayout` for Future.
///
/// Curves: 0=AMOUNT, 1=TIME, 2=THRESHOLD, 3=SPREAD, 4=MIX.
///
/// - PrintThrough: does not read THRESHOLD (curve 2); exposes [0, 1, 3, 4].
/// - PreEcho: reads all 5 curves including THRESHOLD; exposes [0, 1, 2, 3, 4].
///
/// Wired via `active_layout: Some(crate::dsp::modules::future::active_layout)` on the
/// FUT `ModuleSpec`.
pub fn active_layout(mode_byte: u8) -> super::CurveLayout {
    let mode = if mode_byte == 0 { FutureMode::PrintThrough } else { FutureMode::PreEcho };
    match mode {
        FutureMode::PrintThrough => super::CurveLayout {
            active:          &[0, 1, 3, 4],
            label_overrides: &[(0, "Leak"), (1, "Delay"), (3, "Smear"), (4, "Mix")],
            help_for:        print_through_help_for,
            mode_overview:   Some("Print-Through: writes a delayed copy of the input through the FFT history."),
        },
        FutureMode::PreEcho => super::CurveLayout {
            active:          &[0, 1, 2, 3, 4],
            label_overrides: &[(0, "Echo Level"), (1, "Delay"), (2, "Feedback"), (3, "HF Damping"), (4, "Mix")],
            help_for:        pre_echo_help_for,
            mode_overview:   Some("Pre-Echo: feedback-driven pre-echo with HF damping and threshold gating."),
        },
    }
}

fn print_through_help_for(curve_idx: u8) -> &'static str {
    match curve_idx {
        0 => "Leak: per-bin level of the delayed print-through added to the dry signal. 0 = none, 100% = 80% of the dry level (before Smear). The sum never grows more than 3 dB.",
        1 => "Delay: delay length in hops (read at Nyquist/2). 1.0 = 8 hops.",
        3 => "Smear: per-bin spread of the leaked signal into neighbouring bins. 0 = none, 100% = 20% of it to each neighbour.",
        4 => "Mix: per-bin share of the delayed print-through laid over the dry signal. 0 = dry only, 100% = the full leak.",
        _ => "",
    }
}

fn pre_echo_help_for(curve_idx: u8) -> &'static str {
    match curve_idx {
        0 => "Echo Level: per-bin echo amplitude applied to the ring read (1.0 = nominal).",
        1 => "Delay: delay length in hops (read at Nyquist/2). 1.0 = 8 hops.",
        2 => "Feedback: per-bin feedback level. 1.0 = 40% feedback (max safe). Controls echo density.",
        3 => "HF Damping: per-bin high-frequency damping. 0 = no damping, 1 = full HF roll-off at Nyquist.",
        4 => "Mix: per-bin wet/dry crossfade between dry bin and echo output.",
        _ => "",
    }
}
