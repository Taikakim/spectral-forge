use num_complex::Complex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::params::{FxChannelTarget, StereoLink};
use crate::dsp::note_tracker::MAX_NOTES;
use crate::dsp::partial_tracker::{PartialState, MAX_TRACKS};
use crate::dsp::pipeline::MAX_NUM_BINS;
use crate::dsp::plpv::principal_arg;
use super::{ModuleContext, ModuleType, SpectralModule};

/// By note: one note's phase accumulator on one channel.
#[derive(Clone, Copy)]
struct NotePhase {
    live: bool,
    id: u32,
    theta: f32,
}

impl NotePhase {
    const FREE: NotePhase = NotePhase { live: false, id: 0, theta: 0.0 };
}

/// By note: one owned partial span to move, as decided by channel 0 (and replayed by channel 1 in
/// Linked stereo). `rot` is `e^(i wrap(h theta))` of the note's harmonic number.
#[derive(Clone, Copy)]
struct NoteSpan {
    lo: usize,
    hi: usize,
    r: f32,
    mix: f32,
    rot: Complex<f32>,
}

impl NoteSpan {
    const NONE: NoteSpan = NoteSpan { lo: 0, hi: 0, r: 1.0, mix: 0.0, rot: Complex { re: 1.0, im: 0.0 } };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HarmonyMode {
    #[default]
    Chordification,
    Undertone,
    Companding,
    FormantRotation,
    Lifter,
    Inharmonic,
    HarmonicGenerator,
    Shuffler,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HarmonyInharmonicSubmode {
    #[default]
    Stiffness,
    Bessel,
    Prime,
}

pub struct HarmonyModule {
    mode:               HarmonyMode,
    inharmonic_submode: HarmonyInharmonicSubmode,
    pitch_source:       crate::dsp::pitch_hub::PitchSource,
    chord_snap:         crate::dsp::pitch_hub::ChordSnap,
    /// Chordification: the tones last snapped to, per channel. When the target is lost the snap
    /// fades out over one hop with these (spec 5.5) instead of stopping dead.
    snap_prev:          [Option<[bool; 12]>; 2],
    /// By note: per channel, the phase accumulator of every note being moved. Each is wrapped to
    /// (-pi, pi] after every update (phase-handling spec, section 1).
    note_phase:         [[NotePhase; MAX_NOTES]; 2],
    /// By note: the moved energy, built up at full size and added into the bins at the end. Kept
    /// all zero between calls (the add-back clears what it reads).
    note_scratch:       Vec<Complex<f32>>,
    /// By note, Linked stereo (spec 7): channel 0's plan for this hop, applied again by channel 1.
    /// One entry per moved partial span (a partial is claimed once, so at most MAX_TRACKS).
    linked_spans:       [NoteSpan; MAX_TRACKS],
    linked_span_n:      usize,
    /// True from channel 0 finishing its By note plan until channel 1 has used it (or the next hop).
    linked_plan_fresh:  bool,
    sample_rate:        f32,
    fft_size:           usize,
    num_bins:           usize,
    /// Scratch buffer for per-bin magnitude (shared across modes).
    scratch_mag:        Vec<f32>,
    /// Scratch buffer for output bins built additively (shared across modes).
    scratch_out:        Vec<Complex<f32>>,
    /// xorshift32 RNG state for Shuffler mode; seeded deterministically.
    rng_state:          u32,
    /// Pre-allocated peak buffer for HarmonicGenerator mode (K=5).
    peaks_buf:          [crate::dsp::modules::harmony_helpers::PeakRecord; 5],
    /// Per-bin classification scratch for Companding mode (Phase 6.5 Task 11).
    /// 0 = inharmonic, 1 = fundamental, 2 = harmonic overtone.
    class_buf:          Vec<u8>,

    // ── Calibration probe (probe feature / test only) ─────────────────────────
    #[cfg(any(test, feature = "probe"))]
    last_probe: crate::dsp::modules::ProbeSnapshot,

    // ── Lifter mode — cepstrum-domain envelope/pitch shaping (Phase 6.5 Task 8) ──
    /// Forward real-FFT used by Lifter to round-trip edited cepstrum → log-magnitude.
    /// `None` until `reset()` is called; Arc::clone is ref-count only (RT-safe).
    fwd_fft:        Option<Arc<dyn realfft::RealToComplex<f32>>>,
    /// Real-valued input buffer for the forward FFT (length = fft_size).
    /// Written in-place with the edited cepstrum; realfft reads+scratches it.
    fwd_input:      Vec<f32>,
    /// Complex output of the forward FFT (length = num_bins).
    fwd_output:     Vec<Complex<f32>>,
    /// realfft internal scratch area (length = get_scratch_len()).
    fwd_scratch:    Vec<Complex<f32>>,
    /// Extracted .re values from fwd_output (length = num_bins): the edited log-magnitude.
    log_mag_edited: Vec<f32>,
}

impl HarmonyModule {
    pub fn new() -> Self {
        Self {
            mode: HarmonyMode::default(),
            inharmonic_submode: HarmonyInharmonicSubmode::default(),
            pitch_source: crate::dsp::pitch_hub::PitchSource::default(),
            chord_snap: crate::dsp::pitch_hub::ChordSnap::default(),
            snap_prev: [None; 2],
            note_phase: [[NotePhase::FREE; MAX_NOTES]; 2],
            note_scratch: vec![Complex::new(0.0, 0.0); MAX_NUM_BINS],
            linked_spans: [NoteSpan::NONE; MAX_TRACKS],
            linked_span_n: 0,
            linked_plan_fresh: false,
            sample_rate: 48_000.0,
            fft_size: 2048,
            num_bins: 1025,
            scratch_mag: Vec::new(),
            scratch_out: Vec::new(),
            rng_state: 0xC0FFEE_u32,
            peaks_buf: [crate::dsp::modules::harmony_helpers::PeakRecord::default(); 5],
            class_buf:      Vec::new(),
            #[cfg(any(test, feature = "probe"))]
            last_probe: crate::dsp::modules::ProbeSnapshot::default(),
            // Lifter fields — allocated in reset().
            fwd_fft:        None,
            fwd_input:      Vec::new(),
            fwd_output:     Vec::new(),
            fwd_scratch:    Vec::new(),
            log_mag_edited: Vec::new(),
        }
    }

    pub fn set_mode(&mut self, m: HarmonyMode) {
        if m != self.mode {
            // A snap left over from another mode must not fade in when Chordification returns.
            self.snap_prev = [None; 2];
            self.note_phase = [[NotePhase::FREE; MAX_NOTES]; 2];
        }
        self.mode = m;
    }
    pub fn set_inharmonic_submode(&mut self, m: HarmonyInharmonicSubmode) {
        self.inharmonic_submode = m;
    }
    pub fn mode(&self) -> HarmonyMode { self.mode }
    pub fn pitch_source(&self) -> crate::dsp::pitch_hub::PitchSource { self.pitch_source }
    pub fn chord_snap(&self) -> crate::dsp::pitch_hub::ChordSnap { self.chord_snap }
    pub fn inharmonic_submode(&self) -> HarmonyInharmonicSubmode {
        self.inharmonic_submode
    }
    /// By note: the phase accumulator of note `note_id` on `channel` (wrapped to (-pi, pi]),
    /// `None` when the note has none. For tests and diagnostics.
    pub fn note_phase(&self, channel: usize, note_id: u32) -> Option<f32> {
        self.note_phase.get(channel)?.iter().find(|e| e.live && e.id == note_id).map(|e| e.theta)
    }
}

impl Default for HarmonyModule {
    fn default() -> Self { Self::new() }
}

impl HarmonyModule {
    fn process_shuffler(
        &mut self,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
    ) {
        let n = self.num_bins;
        let amount    = curves.get(0).copied().unwrap_or(&[]);
        let threshold = curves.get(1).copied().unwrap_or(&[]);
        let spread    = curves.get(3).copied().unwrap_or(&[]);
        let mix       = curves.get(5).copied().unwrap_or(&[]);

        // xorshift32 RNG state lives in self.rng_state.
        let rng = &mut self.rng_state;

        for k in 1..n - 1 {
            let amt = amount.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            if amt < 1e-9 { continue; }

            let mag = bins[k].norm();
            let thr = threshold.get(k).copied().unwrap_or(0.0);
            if mag < thr { continue; }

            // SPREAD curve in [0,2] → reach in [1, 16].
            let s = spread.get(k).copied().unwrap_or(1.0).clamp(0.0, 2.0);
            let reach = (1.0 + s * 7.5) as usize; // 1..=16
            if k + reach >= n { continue; }

            // xorshift32 rand in [0,1).
            *rng ^= *rng << 13;
            *rng ^= *rng >> 17;
            *rng ^= *rng << 5;
            let r = (*rng as f32 / u32::MAX as f32).clamp(0.0, 1.0);
            if r >= amt { continue; }

            let m = mix.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            // Linear blend swap: out[k] = (1-m)*bins[k] + m*bins[k+reach];
            let a = bins[k];
            let b = bins[k + reach];
            bins[k] = a * (1.0 - m) + b * m;
            bins[k + reach] = b * (1.0 - m) + a * m;
        }
    }
}

impl HarmonyModule {
    fn process_undertone(
        &mut self,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext,
    ) {
        use crate::dsp::modules::harmony_helpers::find_top_k_peaks;

        let n = self.num_bins;
        let amount      = curves.get(0).copied().unwrap_or(&[]);
        let threshold   = curves.get(1).copied().unwrap_or(&[]);
        let spread      = curves.get(3).copied().unwrap_or(&[]);
        let coefficient = curves.get(4).copied().unwrap_or(&[]);
        let mix         = curves.get(5).copied().unwrap_or(&[]);

        for k in 0..n { self.scratch_mag[k] = bins[k].norm(); }
        let thr_centre = threshold.get(n / 2).copied().unwrap_or(0.1);
        let n_peaks = find_top_k_peaks(&self.scratch_mag[..n], thr_centre, &mut self.peaks_buf);

        let bin_freq = ctx.sample_rate / ctx.fft_size as f32;
        let nyquist  = ctx.sample_rate * 0.5;

        // COEFFICIENT ∈ [0,2] → hum freq selector:
        //   0.0–0.5 = off, 0.5–1.0 = 50Hz, 1.0–1.5 = 60Hz, 1.5–2.0 = 120Hz.
        // The hum modulates the undertone amplitudes per partial.
        let hum_centre = coefficient.get(n / 2).copied().unwrap_or(0.0).clamp(0.0, 2.0);
        let hum_hz = if      hum_centre < 0.5 { 0.0   }
                     else if hum_centre < 1.0 { 50.0  }
                     else if hum_centre < 1.5 { 60.0  }
                     else                     { 120.0 };

        for p in 0..n_peaks {
            let pk = self.peaks_buf[p];
            let f0 = match ctx.instantaneous_freq {
                Some(if_buf) => if_buf.get(pk.bin).copied().unwrap_or(0.0),
                None => (pk.bin as f32) * bin_freq,
            };
            if f0 <= 0.0 { continue; }

            let amt = amount.get(pk.bin).copied().unwrap_or(0.0).clamp(0.0, 4.0);
            if amt < 1e-9 { continue; }
            let mix_v = mix.get(pk.bin).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            let s = spread.get(pk.bin).copied().unwrap_or(1.0).clamp(0.0, 2.0);
            let decay = 0.95 - 0.275 * s; // same shape as Harmonic Generator.
            let phase = bins[pk.bin].arg();

            // Hum amplitude weight: closer to a hum-multiple → higher weight.
            // For the ground-loop hum, undertones near hum_hz get +30% boost.
            let hum_weight = |freq: f32| -> f32 {
                if hum_hz <= 0.0 || freq <= 0.0 { 1.0 }
                else {
                    let octaves_off = ((freq / hum_hz).log2()).abs().min(2.0);
                    1.0 + 0.3 * (1.0 - octaves_off * 0.5).max(0.0)
                }
            };

            let mut amp = pk.mag;
            for div in 2..=8 {
                amp *= decay;
                let f_under = f0 / div as f32;
                if f_under < 20.0 { break; }
                if f_under >= nyquist { continue; }
                let target_bin = (f_under / bin_freq + 0.5) as usize;
                if target_bin == 0 || target_bin >= n - 1 { break; }
                let w = hum_weight(f_under);
                let added = Complex::from_polar(amp * amt * mix_v * w, phase);
                bins[target_bin] += added;
            }
        }
    }
}

impl HarmonyModule {
    fn process_harmonic_generator(
        &mut self,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext,
    ) {
        use crate::dsp::modules::harmony_helpers::find_top_k_peaks;

        let n = self.num_bins;
        let amount      = curves.get(0).copied().unwrap_or(&[]);
        let threshold   = curves.get(1).copied().unwrap_or(&[]);
        let spread      = curves.get(3).copied().unwrap_or(&[]);
        let coefficient = curves.get(4).copied().unwrap_or(&[]);
        let mix         = curves.get(5).copied().unwrap_or(&[]);

        // Pre-compute magnitudes into scratch.
        for k in 0..n { self.scratch_mag[k] = bins[k].norm(); }

        // Threshold is sampled at centre-of-spectrum to keep peak detection one-shot.
        let thr_centre = threshold.get(n / 2).copied().unwrap_or(0.1);
        let n_peaks = find_top_k_peaks(&self.scratch_mag[..n], thr_centre, &mut self.peaks_buf);

        // For each detected peak, generate its harmonic series.
        for p in 0..n_peaks {
            let pk = self.peaks_buf[p];
            let f0 = match ctx.instantaneous_freq {
                Some(if_buf) => if_buf.get(pk.bin).copied().unwrap_or(0.0),
                None => (pk.bin as f32) * ctx.sample_rate / ctx.fft_size as f32,
            };
            if f0 <= 0.0 { continue; }

            let amp_root = pk.mag;
            let amt      = amount.get(pk.bin).copied().unwrap_or(0.0).clamp(0.0, 4.0);
            if amt < 1e-9 { continue; }
            let mix_v    = mix.get(pk.bin).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            // SPREAD ∈ [0,2] → decay ∈ [0.95, 0.40] (slow → fast).
            let s = spread.get(pk.bin).copied().unwrap_or(1.0).clamp(0.0, 2.0);
            let decay = 0.95 - 0.275 * s;
            // COEFFICIENT ∈ [0,2] → harmonic count ∈ [2, 32].
            let c = coefficient.get(pk.bin).copied().unwrap_or(1.0).clamp(0.0, 2.0);
            let hcount = 2 + (c * 15.0) as usize; // 2..=32

            let phase = bins[pk.bin].arg();
            let bin_freq = ctx.sample_rate / ctx.fft_size as f32;

            let mut amp = amp_root;
            for h in 2..=hcount {
                amp *= decay;
                let target_freq = f0 * h as f32;
                if target_freq >= ctx.sample_rate * 0.5 { break; }
                let target_bin = (target_freq / bin_freq + 0.5) as usize;
                if target_bin == 0 || target_bin >= n - 1 { break; }
                let added = Complex::from_polar(amp * amt * mix_v, phase);
                bins[target_bin] += added;
            }
        }
    }
}

impl HarmonyModule {
    fn process_inharmonic(
        &mut self,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext,
    ) {
        use crate::dsp::modules::harmony_helpers::{
            find_top_k_peaks, BESSEL_J0_ZEROS, SMALL_PRIMES,
        };

        let n = self.num_bins;
        let amount      = curves.get(0).copied().unwrap_or(&[]);
        let threshold   = curves.get(1).copied().unwrap_or(&[]);
        let coefficient = curves.get(4).copied().unwrap_or(&[]);
        let mix         = curves.get(5).copied().unwrap_or(&[]);

        for k in 0..n { self.scratch_mag[k] = bins[k].norm(); }
        let thr_centre = threshold.get(n / 2).copied().unwrap_or(0.1);
        let n_peaks = find_top_k_peaks(&self.scratch_mag[..n], thr_centre, &mut self.peaks_buf);
        if n_peaks == 0 { return; }

        let bin_freq = ctx.sample_rate / ctx.fft_size as f32;
        let nyquist  = ctx.sample_rate * 0.5;

        // The first peak (loudest) is treated as fundamental; remaining peaks are partials.
        let pk0 = self.peaks_buf[0];
        let f0 = match ctx.instantaneous_freq {
            Some(if_buf) => if_buf.get(pk0.bin).copied().unwrap_or(0.0),
            None => (pk0.bin as f32) * bin_freq,
        };
        if f0 <= 0.0 { return; }

        // COEFFICIENT ∈ [0, 2] in all sub-modes — interpretation depends on submode.
        let coef_centre = coefficient.get(n / 2).copied().unwrap_or(1.0).clamp(0.0, 2.0);

        // Copy submode to a local to avoid borrow-checker conflict with &mut self in closure.
        let submode = self.inharmonic_submode;

        let target_freq_for_n = |n_idx: usize| -> f32 {
            match submode {
                HarmonyInharmonicSubmode::Stiffness => {
                    // B ∈ [0, 0.001] for COEFFICIENT ∈ [0, 2]. Piano-like B ≈ 0.0004.
                    let b = coef_centre * 0.0005;
                    let n_f = n_idx as f32;
                    f0 * n_f * (1.0 + b * n_f * n_f).sqrt()
                }
                HarmonyInharmonicSubmode::Bessel => {
                    // n_idx = 1 → 2nd partial uses BESSEL_J0_ZEROS[1] / [0].
                    let idx = (n_idx - 1).min(BESSEL_J0_ZEROS.len() - 1);
                    f0 * BESSEL_J0_ZEROS[idx] / BESSEL_J0_ZEROS[0]
                }
                HarmonyInharmonicSubmode::Prime => {
                    let idx = (n_idx - 1).min(SMALL_PRIMES.len() - 1);
                    f0 * SMALL_PRIMES[idx] as f32 / SMALL_PRIMES[0] as f32
                }
            }
        };

        // For partials 2..n_peaks: estimate which harmonic n the source peak is,
        // then move it to the target frequency.
        for p in 1..n_peaks {
            let pk = self.peaks_buf[p];
            let amt = amount.get(pk.bin).copied().unwrap_or(0.0).clamp(0.0, 4.0);
            if amt < 1e-9 { continue; }
            let mix_v = mix.get(pk.bin).copied().unwrap_or(1.0).clamp(0.0, 1.0);

            let pk_freq = match ctx.instantaneous_freq {
                Some(if_buf) => if_buf.get(pk.bin).copied().unwrap_or(0.0),
                None => (pk.bin as f32) * bin_freq,
            };
            if pk_freq <= 0.0 { continue; }
            let n_idx = (pk_freq / f0).round().max(1.0) as usize;
            if n_idx <= 1 { continue; }

            let target_freq = target_freq_for_n(n_idx);
            if target_freq <= 0.0 || target_freq >= nyquist { continue; }
            let target_bin = (target_freq / bin_freq + 0.5) as usize;
            if target_bin == 0 || target_bin >= n - 1 { continue; }

            // Move energy: attenuate source by amt, add same amt to target.
            let attn = (1.0 - amt * mix_v).max(0.0);
            let original = bins[pk.bin];
            bins[pk.bin] = original * attn;
            bins[target_bin] += original * (amt * mix_v);
        }
    }
}

impl HarmonyModule {
    /// Lifter mode: cepstrum-domain envelope/pitch shaping.
    ///
    /// Reads `ctx.cepstrum_buf` (Phase 6.4 lazy infra). Edits the cepstrum
    /// by scaling low-quefrency samples with SPREAD (envelope shaping) and
    /// high-quefrency samples with COEFFICIENT (pitch shaping), through `lifter_gain`
    /// (quefrency 0, the mean level, is left alone). Forward-FFTs the edited cepstrum back to
    /// log-magnitude, exponentiates, rescales to the hop's input energy, and re-applies with the
    /// original phase (magnitude-only: the PLPV trajectory is not touched). Wet/dry blend by
    /// AMOUNT × MIX.
    ///
    /// RT-safe: uses pre-allocated `fwd_input`, `fwd_output`, `fwd_scratch`
    /// buffers. `Arc::clone` on `fwd_fft` only increments a refcount — no heap.
    fn process_lifter(
        &mut self,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext,
    ) {
        let n = self.num_bins;
        let cepstrum = match ctx.cepstrum_buf {
            Some(c) if c.len() == self.fft_size => c,
            _ => return, // Phase 6.4 not active or wrong size; passthrough.
        };

        let amount  = curves.get(0).copied().unwrap_or(&[]);
        let spread  = curves.get(3).copied().unwrap_or(&[]); // envelope-quefrency gain
        let coef    = curves.get(4).copied().unwrap_or(&[]); // pitch-quefrency gain
        let mix     = curves.get(5).copied().unwrap_or(&[]);

        let amt_centre = amount.get(n / 2).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        if amt_centre < 1e-9 { return; }

        // Quefrency boundary: low-quefrency = first fft_size/8 samples (envelope),
        // the rest (mirrored) = pitch. This is a coarse v1 split; future tasks can
        // expose env_cutoff as a curve.
        let env_cutoff = self.fft_size / 8;
        // SPREAD and COEFFICIENT sampled at spectrum centre, mapped to cepstral gains (see
        // `lifter_gain`: a flat 1.0 curve already emphasises both regions; 0.75 leaves them alone).
        let env_gain   = lifter_gain(spread.get(n / 2).copied().unwrap_or(1.0));
        let pitch_gain = lifter_gain(coef.get(n / 2).copied().unwrap_or(1.0));

        // Edit cepstrum into fwd_input directly — no clone of the Vec.
        // qf is the folded quefrency index (symmetric for real signals). Quefrency 0 is the
        // mean log level: it is left alone, so the gains reshape the spectrum, not its loudness.
        for q in 0..self.fft_size {
            let qf = if q <= self.fft_size / 2 { q } else { self.fft_size - q };
            let g = if qf == 0 { 1.0 } else if qf < env_cutoff { env_gain } else { pitch_gain };
            self.fwd_input[q] = cepstrum[q] * g;
        }

        // Forward real-FFT → complex log-magnitude. Arc::clone = refcount bump only.
        let fft = match self.fwd_fft.as_ref() { Some(f) => f.clone(), None => return };
        let _ = fft.process_with_scratch(
            &mut self.fwd_input,
            &mut self.fwd_output,
            &mut self.fwd_scratch,
        );
        // realfft inverse FFT (used by CepstrumBuf) does NOT normalize — it scales
        // by fft_size. The forward FFT here undoes that, so we divide by fft_size to
        // recover the original log-magnitude values.
        let inv_n = 1.0 / self.fft_size as f32;
        for k in 0..n {
            self.log_mag_edited[k] = self.fwd_output[k].re * inv_n;
        }

        // Re-apply: target_mag = exp(log_mag_edited[k]), kept within LIFTER_MAX_BOOST of the
        // bin's own magnitude (the edit reshapes what is there; it never invents sound from
        // a floor-level bin), then scaled so the hop keeps its energy.
        let (mut e_in, mut e_out) = (0.0f32, 0.0f32);
        for k in 0..n {
            let m = bins[k].norm();
            let t = self.log_mag_edited[k].exp().min(m * LIFTER_MAX_BOOST);
            self.scratch_mag[k] = t;
            e_in += m * m;
            e_out += t * t;
        }
        if !(e_out > 1e-20) || !(e_in > 1e-20) { return; }
        let norm = (e_in / e_out).sqrt();
        let mix_centre = mix.get(n / 2).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        let blend = (amt_centre * mix_centre).clamp(0.0, 1.0);
        for k in 0..n {
            // Same phase in and out, so the blend is a magnitude blend (phase-handling spec, 3).
            let m = bins[k].norm();
            if m < 1e-30 { continue; }
            let target = self.scratch_mag[k] * norm;
            bins[k] = bins[k] * ((1.0 - blend) + blend * target / m);
        }
    }
}

/// Lifter: the largest gain, relative to the bin's own magnitude, the edited cepstrum may ask for
/// (+30 dB). Keeps a flat-2.0 curve and floor-level bins from blowing up.
const LIFTER_MAX_BOOST: f32 = 31.6;

/// Lifter: curve value (0..2, clamped) -> gain on a cepstrum region. 0 = flatten the region away,
/// 0.75 = 1.0 (unchanged, the same neutral point as Formant Rotation's Shift Ratio), 1.0 = 1.4
/// (what a fresh slot loads with: the region's contour is exaggerated by 40 %), 2.0 = 1.8.
fn lifter_gain(c: f32) -> f32 {
    let c = c.clamp(0.0, 2.0);
    if c <= 0.75 {
        c / 0.75
    } else if c <= 1.0 {
        1.0 + 1.6 * (c - 0.75)
    } else {
        1.4 + 0.4 * (c - 1.0)
    }
}

/// Weight of the last chord on the one hop after the target is lost (spec 5.5): a linear
/// one-hop ramp from 1 to 0 sampled at its middle, then the module passes the audio through.
const SNAP_FADE_WEIGHT: f32 = 0.5;

/// By note ignores notes whose f0 is below A0 (27.5 Hz), the bottom of the piano: a lower f0
/// is a tracker artefact, and a snap that deep would move bins at the edge of the FFT's resolution.
const BY_NOTE_MIN_F0_HZ: f32 = 27.5;

impl HarmonyModule {
    /// The chord tones for `channel` from the selected pitch source, `None` when it has none.
    /// Spectrum without a hub (unit-test contexts) reads the chromagram directly, with the same
    /// template pick the hub makes.
    fn chord_tones(&self, channel: usize, ctx: &ModuleContext) -> Option<[bool; 12]> {
        use crate::dsp::modules::harmony_helpers::{best_chord_template, CHORD_TEMPLATES_24};
        use crate::dsp::pitch_hub::PitchSource;

        if let Some(t) = ctx.pitch.and_then(|h| h.target(self.pitch_source, channel)) {
            return Some(t.tones);
        }
        if self.pitch_source == PitchSource::Spectrum {
            let (i, _) = best_chord_template(ctx.chromagram?);
            let mut tones = [false; 12];
            for (t, &v) in tones.iter_mut().zip(CHORD_TEMPLATES_24[i].iter()) {
                *t = v > 0.5;
            }
            return Some(tones);
        }
        None
    }

    fn process_chordification(
        &mut self,
        channel: usize,
        stereo_link: StereoLink,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext,
    ) {
        let ch = channel.min(1);
        // By note, Linked: channel 0 drives both channels (spec 7); channel 1 only replays its plan.
        if ch == 1
            && stereo_link == StereoLink::Linked
            && self.chord_snap == crate::dsp::pitch_hub::ChordSnap::ByNote
        {
            self.apply_linked_plan(bins, ctx);
            return;
        }
        // No target: pass through, except for one fading hop with the last chord after a loss.
        let (tones, weight) = match self.chord_tones(ch, ctx) {
            Some(t) => {
                self.snap_prev[ch] = Some(t);
                (t, 1.0)
            }
            None => match self.snap_prev[ch].take() {
                Some(t) => (t, SNAP_FADE_WEIGHT),
                None => {
                    // Pass-through: a shift that stops starts again from zero phase.
                    self.clear_note_phases(ch);
                    return;
                }
            },
        };
        match self.chord_snap {
            crate::dsp::pitch_hub::ChordSnap::ByBin => self.snap_by_bin(bins, curves, ctx, &tones, weight),
            crate::dsp::pitch_hub::ChordSnap::ByNote => self.snap_by_note(ch, bins, curves, ctx, &tones, weight),
        }
    }

    /// By bin: every bin whose pitch class is not in `tones` moves toward the nearest tone.
    /// `weight` scales MIX (1.0 = as the curves say).
    fn snap_by_bin(
        &mut self,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext,
        tones: &[bool; 12],
        weight: f32,
    ) {
        let n = self.num_bins;

        let amount    = curves.get(0).copied().unwrap_or(&[]);
        let threshold = curves.get(1).copied().unwrap_or(&[]);
        let spread    = curves.get(3).copied().unwrap_or(&[]);
        let mix       = curves.get(5).copied().unwrap_or(&[]);

        let bin_freq = ctx.sample_rate / ctx.fft_size as f32;

        for k in 1..n {
            let mag = bins[k].norm();
            let thr = threshold.get(k).copied().unwrap_or(0.0);
            if mag < thr { continue; }
            let amt = amount.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            if amt < 1e-9 { continue; }

            // Estimate pitch class from bin's IF-refined frequency.
            let f = match ctx.instantaneous_freq {
                Some(if_buf) => if_buf.get(k).copied().unwrap_or(0.0),
                None => k as f32 * bin_freq,
            };
            if f < 27.5 { continue; } // below A0
            let midi = 12.0 * (f / 440.0).log2() + 69.0;
            let pc = ((midi.round() as i32).rem_euclid(12)) as usize;

            // If already in chord, skip.
            if tones[pc] { continue; }

            // Find nearest in-chord PC.
            let mut nearest_d = 12_i32;
            for cpc in 0..12 {
                if !tones[cpc] { continue; }
                let d = ((pc as i32 - cpc as i32) + 6).rem_euclid(12) - 6; // signed −6..=5
                if d.abs() < nearest_d.abs() { nearest_d = d; }
            }
            let delta_semitones = -(nearest_d as f32);
            // SPREAD ∈ [0,2] → snap radius ∈ [0.0, 1.0] of full snap.
            let s = spread.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            let snap = amt * s;

            let new_midi = midi + snap * delta_semitones;
            let new_freq = 440.0 * 2.0_f32.powf((new_midi - 69.0) / 12.0);
            let target_bin = (new_freq / bin_freq + 0.5) as usize;
            if target_bin == 0 || target_bin >= n - 1 { continue; }
            if target_bin == k { continue; }

            let mix_v = mix.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0) * weight;
            let original = bins[k];
            bins[k] = original * (1.0 - mix_v);
            bins[target_bin] += original * mix_v;
        }
    }
}

/// The chord tone nearest to `midi` (a fractional MIDI note) as a signed distance in semitones in
/// `[-6, 6)`; ties go to the lower tone. `None` when `tones` is empty.
fn nearest_tone_delta(midi: f32, tones: &[bool; 12]) -> Option<f32> {
    let mut best: Option<f32> = None;
    for (pc, &on) in tones.iter().enumerate() {
        if !on {
            continue;
        }
        let x = pc as f32 - midi;
        let d = x - 12.0 * ((x + 6.0) / 12.0).floor();
        best = match best {
            Some(b) if b.abs() < d.abs() || (b.abs() == d.abs() && b <= d) => Some(b),
            _ => Some(d),
        };
    }
    best
}

impl HarmonyModule {
    fn clear_note_phases(&mut self, ch: usize) {
        self.note_phase[ch.min(1)] = [NotePhase::FREE; MAX_NOTES];
    }

    /// The accumulator slot of note `id` on `ch`, taking a free one for a new note.
    fn note_phase_slot(table: &mut [NotePhase; MAX_NOTES], id: u32) -> Option<&mut NotePhase> {
        if let Some(i) = table.iter().position(|e| e.live && e.id == id) {
            return Some(&mut table[i]);
        }
        let i = table.iter().position(|e| !e.live)?;
        table[i] = NotePhase { live: true, id, theta: 0.0 };
        Some(&mut table[i])
    }

    /// By note: every Born / Active note of the main input moves as one harmonic series toward
    /// its nearest chord tone (spec 5.4, 7).
    ///
    /// Per note (curves read at its f0 bin): level above THRESHOLD, `snap_cents` = distance to the
    /// nearest tone x AMOUNT x SPREAD, skipped under 1 cent; `r = 2^(snap_cents / 1200)`.
    /// Each member partial (harmonic h = its index in `Note::members` + 1) owned by the note has
    /// its span `low_k..=high_k` placed at `k * r`, split linearly between the two nearest bins,
    /// rotated by `wrap(h * theta)` where `theta` accumulates `2 pi f0 (r - 1) hop / sr` per hop
    /// and is wrapped to (-pi, pi] after every update. A partial listed by several notes belongs
    /// to the one with the lowest f0, moved or not. The moved share (MIX) is added at the
    /// destination; the source bins keep the rest. Bins outside every owned span are untouched.
    ///
    /// The frame-centre phase of a Hann frame alternates in sign from bin to bin, which would make
    /// a linear split between neighbouring bins cancel. The sign `(-1)^k` is therefore taken out
    /// at the source bin and put back at the destination bin.
    ///
    /// With PLPV on, the pipeline rebuilds each bin from its magnitude and `ctx.unwrapped_phase`,
    /// so every bin that received energy gets its new phase written there too.
    ///
    /// Linked stereo (spec 7): channel 0 runs this and records every span it moves in
    /// `linked_spans`; channel 1 does not plan at all, `apply_linked_plan` replays those spans
    /// (same r, MIX and rotation, so one accumulator serves both channels).
    fn snap_by_note(
        &mut self,
        ch: usize,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext,
        tones: &[bool; 12],
        weight: f32,
    ) {
        let (Some(notes), Some(partials)) = (ctx.notes, ctx.partials) else {
            self.clear_note_phases(ch);
            return;
        };
        let n = self.num_bins.min(bins.len()).min(self.note_scratch.len());
        if n < 4 {
            return;
        }

        // Drop the accumulators of notes that are gone (a coasting note keeps its own).
        for e in self.note_phase[ch].iter_mut() {
            if e.live && !notes.iter().any(|nt| nt.id == e.id) {
                *e = NotePhase::FREE;
            }
        }

        // Born / Active notes, lowest f0 first (insertion sort in a fixed array).
        let mut order = [0usize; MAX_NOTES];
        let mut count = 0usize;
        for (i, nt) in notes.iter().enumerate() {
            if count == MAX_NOTES {
                break;
            }
            if !matches!(nt.state, PartialState::Born | PartialState::Active) {
                continue;
            }
            let mut p = count;
            while p > 0 && notes[order[p - 1]].f0_hz > nt.f0_hz {
                order[p] = order[p - 1];
                p -= 1;
            }
            order[p] = i;
            count += 1;
        }

        let amount    = curves.get(0).copied().unwrap_or(&[]);
        let threshold = curves.get(1).copied().unwrap_or(&[]);
        let spread    = curves.get(3).copied().unwrap_or(&[]);
        let mix       = curves.get(5).copied().unwrap_or(&[]);

        let bin_hz = ctx.sample_rate / ctx.fft_size as f32;
        let hop_s = (ctx.fft_size / 4) as f32 / ctx.sample_rate;
        // Raw bin magnitude of a full-scale sine is N / 4 (the Dynamics convention).
        let to_bin_mag = ctx.fft_size as f32 / 4.0;

        let mut claimed = [false; MAX_TRACKS];
        let mut moved_any = false;

        for &ni in &order[..count] {
            let nt = &notes[ni];
            let f0 = nt.f0_hz;
            let level_ok = nt.level_db.is_finite() && f0.is_finite() && f0 >= BY_NOTE_MIN_F0_HZ;

            // The move this note asks for, if any.
            let mut plan: Option<(f32, f32)> = None; // (r, mix)
            if level_ok {
                let kf = ((f0 / bin_hz + 0.5) as usize).clamp(1, n - 1);
                let amt = amount.get(kf).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                let thr = threshold.get(kf).copied().unwrap_or(0.0);
                let level = 10.0_f32.powf(nt.level_db / 20.0) * to_bin_mag;
                let mix_v = mix.get(kf).copied().unwrap_or(1.0).clamp(0.0, 1.0) * weight;
                if amt >= 1e-9 && level >= thr && mix_v > 0.0 {
                    let midi = 12.0 * (f0 / 440.0).log2() + 69.0;
                    if let Some(delta) = nearest_tone_delta(midi, tones) {
                        let s = spread.get(kf).copied().unwrap_or(1.0).clamp(0.0, 1.0);
                        let snap_cents = delta * 100.0 * amt * s;
                        if snap_cents.abs() >= 1.0 {
                            plan = Some((2.0_f32.powf(snap_cents / 1200.0), mix_v));
                        }
                    }
                }
            }

            // Advance this note's accumulator only when it moves (it holds while it does not).
            let theta = match plan {
                Some((r, _)) => Self::note_phase_slot(&mut self.note_phase[ch], nt.id).map(|e| {
                    e.theta = principal_arg(e.theta + std::f32::consts::TAU * f0 * (r - 1.0) * hop_s);
                    e.theta
                }),
                None => None,
            };

            for h in 1..=nt.members.len() {
                let m = nt.members[h - 1];
                if m == 0 {
                    continue;
                }
                let Some(pi) = partials.iter().position(|p| p.id == m - 1) else { continue };
                if pi >= MAX_TRACKS || claimed[pi] {
                    continue; // owned by a note with a lower f0
                }
                claimed[pi] = true;
                let (Some((r, mix_v)), Some(theta)) = (plan, theta) else { continue };

                let rot = Complex::from_polar(1.0, principal_arg(h as f32 * theta));
                let p = &partials[pi];
                let span = NoteSpan {
                    lo: (p.low_k as usize).max(1),
                    hi: (p.high_k as usize).min(n - 1),
                    r,
                    mix: mix_v,
                    rot,
                };
                if ch == 0 && self.linked_span_n < MAX_TRACKS {
                    self.linked_spans[self.linked_span_n] = span;
                    self.linked_span_n += 1;
                }
                moved_any |= Self::move_span(&mut self.note_scratch, bins, n, &span);
            }
        }

        if ch == 0 {
            self.linked_plan_fresh = true;
        }
        if !moved_any {
            return;
        }
        Self::flush_note_scratch(&mut self.note_scratch, bins, n, ctx);
    }

    /// Moves one span of `bins` to `k * r` (split between the two nearest bins, `(-1)^k`
    /// demodulated, rotated by `span.rot`), scaled by `span.mix`, into `scratch`. The source bins
    /// keep `1 - mix`. Returns whether any bin moved.
    fn move_span(scratch: &mut [Complex<f32>], bins: &mut [Complex<f32>], n: usize, span: &NoteSpan) -> bool {
        let mut moved_any = false;
        for k in span.lo..=span.hi.min(n - 1) {
            let x = k as f32 * span.r;
            let j = x as usize; // x >= 0
            let frac = x - j as f32;
            let ok_lo = (1..n - 1).contains(&j);
            let ok_hi = frac > 0.0 && (1..n - 1).contains(&(j + 1));
            if !ok_lo && !ok_hi {
                continue;
            }
            let original = bins[k];
            bins[k] = original * (1.0 - span.mix);
            let moved = original * span.rot * span.mix;
            if ok_lo {
                let sign = if (k ^ j) & 1 == 1 { -1.0 } else { 1.0 };
                scratch[j] += moved * ((1.0 - frac) * sign);
            }
            if ok_hi {
                let sign = if (k ^ (j + 1)) & 1 == 1 { -1.0 } else { 1.0 };
                scratch[j + 1] += moved * (frac * sign);
            }
            moved_any = true;
        }
        moved_any
    }

    /// Adds the moved energy into `bins` and clears `scratch`; with PLPV, every bin that gained
    /// energy gets its new phase written to `ctx.unwrapped_phase` (this channel's own cells).
    fn flush_note_scratch(scratch: &mut [Complex<f32>], bins: &mut [Complex<f32>], n: usize, ctx: &ModuleContext) {
        let zero = Complex::new(0.0, 0.0);
        for k in 0..n {
            let add = scratch[k];
            if add == zero {
                continue;
            }
            scratch[k] = zero;
            bins[k] += add;
            if let Some(cells) = ctx.unwrapped_phase {
                if let Some(c) = cells.get(k) {
                    c.set(bins[k].arg());
                }
            }
        }
    }

    /// By note, Linked stereo, channel 1: apply channel 0's plan of this hop to this channel's
    /// bins (same notes, spans, r, MIX and rotation) so L and R never disagree (spec 7). Without a
    /// fresh plan from channel 0 the bins pass through.
    fn apply_linked_plan(&mut self, bins: &mut [Complex<f32>], ctx: &ModuleContext) {
        // This channel keeps no accumulators of its own while it follows channel 0.
        self.clear_note_phases(1);
        if !self.linked_plan_fresh {
            return;
        }
        self.linked_plan_fresh = false;
        let n = self.num_bins.min(bins.len()).min(self.note_scratch.len());
        if n < 4 {
            return;
        }
        let mut moved_any = false;
        for i in 0..self.linked_span_n {
            let span = self.linked_spans[i];
            moved_any |= Self::move_span(&mut self.note_scratch, bins, n, &span);
        }
        if moved_any {
            Self::flush_note_scratch(&mut self.note_scratch, bins, n, ctx);
        }
    }
}

impl HarmonyModule {
    /// Formant Rotation mode: cepstrum-domain envelope preservation + harmonic shift.
    ///
    /// Extracts the spectral envelope from the low-quefrency portion of the cepstrum,
    /// computes the residual (log_mag - envelope), shifts the residual by the COEFFICIENT
    /// ratio (`formant_ratio`, [0.5, 2.0]), then recombines shifted-residual + original envelope.
    /// Magnitude-only: the PLPV trajectory is not touched.
    /// This preserves formants while shifting harmonics.
    ///
    /// RT-safe: reuses `fwd_input`, `fwd_output`, `fwd_scratch` pre-allocated in Task 8.
    /// `Arc::clone` on `fwd_fft` only increments a refcount — no heap.
    fn process_formant_rotation(
        &mut self,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext,
    ) {
        let n = self.num_bins;
        let cepstrum = match ctx.cepstrum_buf {
            Some(c) if c.len() == self.fft_size => c,
            _ => return, // Phase 6.4 not active or wrong size; passthrough.
        };

        let amount      = curves.get(0).copied().unwrap_or(&[]);
        let coefficient = curves.get(4).copied().unwrap_or(&[]);
        let mix         = curves.get(5).copied().unwrap_or(&[]);

        let amt_centre = amount.get(n / 2).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        if amt_centre < 1e-9 { return; }

        // COEFFICIENT curve -> shift ratio in [0.5, 2.0] (see `formant_ratio`). A flat 1.0 curve
        // is a major third up; the identity sits at 0.75.
        let ratio = formant_ratio(coefficient.get(n / 2).copied().unwrap_or(1.0));
        if (ratio - 1.0).abs() < 1e-3 {
            // Identity rotation; nothing to do.
            return;
        }

        // Step 1: extract envelope from cepstrum (low-quefrency window only).
        // Fold index qf is symmetric for real signals.
        let env_cutoff = self.fft_size / 8;
        for q in 0..self.fft_size {
            let qf = if q <= self.fft_size / 2 { q } else { self.fft_size - q };
            self.fwd_input[q] = if qf < env_cutoff { cepstrum[q] } else { 0.0 };
        }

        // Forward real-FFT → complex log-magnitude. Arc::clone = refcount bump only.
        let fft = match self.fwd_fft.as_ref() { Some(f) => f.clone(), None => return };
        let _ = fft.process_with_scratch(
            &mut self.fwd_input,
            &mut self.fwd_output,
            &mut self.fwd_scratch,
        );
        // realfft inverse FFT (used by CepstrumBuf) does NOT normalize — it scales by
        // fft_size. The forward FFT here undoes that, so divide by fft_size to recover
        // the original log-magnitude values. (Mirrors Lifter mode normalization.)
        let inv_n = 1.0 / self.fft_size as f32;
        for k in 0..n {
            self.log_mag_edited[k] = self.fwd_output[k].re * inv_n;
        }

        // Step 2: residual[k] = log|bins[k]| - log_envelope[k].
        // Step 3: shift residual: residual'[k] = residual[round(k / ratio)].
        // Step 4: log_mag_target[k] = log_envelope[k] + residual'[k].
        let mix_centre = mix.get(n / 2).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        let blend = (amt_centre * mix_centre).clamp(0.0, 1.0);
        // Read the source magnitudes from a copy: bins below k are rewritten as the loop goes.
        for k in 0..n { self.scratch_mag[k] = bins[k].norm(); }
        for k in 0..n {
            let env = self.log_mag_edited[k];
            let src_k = ((k as f32) / ratio).round() as usize;
            let src_full = if src_k < n {
                self.scratch_mag[src_k].max(1e-10).ln()
            } else {
                env // no source → use envelope only (residual = 0)
            };
            let src_env = if src_k < n { self.log_mag_edited[src_k] } else { env };
            let residual = src_full - src_env;
            let log_target = env + residual;
            let target_mag = log_target.exp();
            let phase = bins[k].arg();
            let edited = Complex::from_polar(target_mag, phase);
            bins[k] = edited * blend + bins[k] * (1.0 - blend);
        }
    }
}

/// Formant Rotation: curve value (0..2, clamped) -> harmonic shift ratio. Piecewise linear in
/// octaves: 0 -> 0.5x, 0.75 -> 1.0x (identity), 1.0 -> 2^(1/3) (a major third up, what a fresh
/// slot loads with), 2.0 -> 2.0x. The whole 0.5x..2.0x range stays reachable.
fn formant_ratio(c: f32) -> f32 {
    let c = c.clamp(0.0, 2.0);
    let octaves = if c <= 1.0 { -1.0 + c * (4.0 / 3.0) } else { 1.0 / 3.0 + (c - 1.0) * (2.0 / 3.0) };
    octaves.exp2()
}

impl HarmonyModule {
    /// Companding mode: classify bins as fundamental / harmonic overtone / inharmonic via
    /// ctx.harmonic_groups, then attenuate harmonic-class bins by COEFFICIENT.
    ///
    /// RT-safe: uses pre-allocated `class_buf` scratch (sized in reset()). Iterates the
    /// `groups` slice borrow — no allocation.
    fn process_companding(
        &mut self,
        bins: &mut [Complex<f32>],
        curves: &[&[f32]],
        ctx: &ModuleContext,
    ) {
        let n = self.num_bins;
        let groups = match ctx.harmonic_groups {
            Some(g) => g,
            None => return,
        };

        // Clear classification scratch.
        for c in self.class_buf.iter_mut() { *c = 0; }

        // Classify bins from harmonic-group detector output.
        // class 1 = fundamental bin, class 2 = harmonic overtone bin.
        for g in groups {
            if g.harmonic_count == 0 { continue; }
            let f_bin = g.harmonic_bins[0] as usize;
            if f_bin < n { self.class_buf[f_bin] = 1; }
            for hi in 1..(g.harmonic_count as usize).min(g.harmonic_bins.len()) {
                let hb = g.harmonic_bins[hi] as usize;
                if hb < n && self.class_buf[hb] == 0 {
                    self.class_buf[hb] = 2;
                }
            }
        }

        let amount      = curves.get(0).copied().unwrap_or(&[]);
        let coefficient = curves.get(4).copied().unwrap_or(&[]);
        let mix         = curves.get(5).copied().unwrap_or(&[]);

        // COEFFICIENT sampled at centre bin in [0,2]: cut = 1 - 0.4^c, so 1.0 takes the
        // overtones down by 60 % (-8 dB) and 2.0 by 84 %; fundamentals get 40 % of that.
        // Always in [0, 1), so the factor below never goes negative.
        let coef_centre = coefficient.get(n / 2).copied().unwrap_or(0.0).clamp(0.0, 2.0);
        let harm_attn = 1.0 - 0.4_f32.powf(coef_centre);
        let fund_attn = 0.4 * harm_attn;

        for k in 0..n {
            let amt = amount.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            if amt < 1e-9 { continue; }
            let attn = match self.class_buf[k] {
                1 => fund_attn,
                2 => harm_attn,
                _ => 0.0,
            };
            if attn < 1e-9 { continue; }
            let mix_v = mix.get(k).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            let factor = 1.0 - attn * amt * mix_v;
            bins[k] = bins[k] * factor;
        }
    }
}

impl SpectralModule for HarmonyModule {
    fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        self.rng_state   = 0xC0FFEE_u32;
        self.snap_prev   = [None; 2];
        self.note_phase  = [[NotePhase::FREE; MAX_NOTES]; 2];
        self.sample_rate = sample_rate;
        self.fft_size    = fft_size;
        self.num_bins    = fft_size / 2 + 1;
        self.scratch_mag.resize(self.num_bins, 0.0);
        self.scratch_out.resize(self.num_bins, Complex::new(0.0, 0.0));
        self.peaks_buf   = [crate::dsp::modules::harmony_helpers::PeakRecord::default(); 5];
        // Companding (Phase 6.5 Task 11): pre-size per-bin classification scratch.
        self.class_buf.resize(self.num_bins, 0);

        // Lifter: allocate forward real-FFT + scratch buffers (off the audio thread).
        let mut planner = realfft::RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(fft_size);
        let scratch_len = fwd.get_scratch_len();
        self.fwd_input.resize(fft_size, 0.0);
        self.fwd_output.resize(self.num_bins, Complex::new(0.0, 0.0));
        self.fwd_scratch.resize(scratch_len, Complex::new(0.0, 0.0));
        self.log_mag_edited.resize(self.num_bins, 0.0);
        self.fwd_fft = Some(fwd);
    }

    fn process(
        &mut self,
        channel: usize,
        stereo_link: StereoLink,
        _target: FxChannelTarget,
        bins: &mut [Complex<f32>],
        _sidechain: Option<&[f32]>,
        curves: &[&[f32]],
        suppression_out: &mut [f32],
        _physics: Option<&mut crate::dsp::bin_physics::BinPhysics>,
        ctx: &ModuleContext<'_>,
    ) {
        suppression_out.fill(0.0);

        // Channel 0 runs first in every hop: its By note plan (Linked stereo) starts empty.
        if channel == 0 {
            self.linked_plan_fresh = false;
            self.linked_span_n = 0;
        }

        // AMOUNT = 0 ⇒ pure passthrough for every mode.
        // The curve is sampled at the centre bin to avoid expensive per-bin
        // dispatch; per-bin AMOUNT scaling lives inside each mode method.
        let amount_centre = curves.get(0)
            .and_then(|c| c.get(self.num_bins / 2)).copied().unwrap_or(0.0);
        if amount_centre.abs() < 1e-9 {
            // Silent Chordification must not leave the last chord armed: when AMOUNT rises again
            // with no target there is nothing to fade in.
            if self.mode == HarmonyMode::Chordification {
                self.snap_prev[channel.min(1)] = None;
                self.clear_note_phases(channel.min(1));
            }
            return;
        }

        match self.mode {
            HarmonyMode::Chordification    => self.process_chordification(channel, stereo_link, bins, curves, ctx),
            HarmonyMode::Undertone         => self.process_undertone(bins, curves, ctx),
            HarmonyMode::Companding        => self.process_companding(bins, curves, ctx),
            HarmonyMode::FormantRotation   => self.process_formant_rotation(bins, curves, ctx),
            HarmonyMode::Lifter            => self.process_lifter(bins, curves, ctx),
            HarmonyMode::Inharmonic        => self.process_inharmonic(bins, curves, ctx),
            HarmonyMode::HarmonicGenerator => self.process_harmonic_generator(bins, curves, ctx),
            HarmonyMode::Shuffler          => self.process_shuffler(bins, curves),
        }

        #[cfg(any(test, feature = "probe"))]
        {
            let k = self.num_bins / 2;
            let amt_pct = curves.get(0).and_then(|c| c.get(k)).map(|v| v.clamp(0.0, 1.0) * 100.0);
            let mix_pct = curves.get(5).and_then(|c| c.get(k)).map(|v| v.clamp(0.0, 1.0) * 100.0);
            self.last_probe = crate::dsp::modules::ProbeSnapshot {
                amount_pct: amt_pct,
                mix_pct,
                ..Default::default()
            };
        }
    }

    fn module_type(&self) -> ModuleType { ModuleType::Harmony }
    fn num_curves(&self) -> usize { 6 }

    fn set_harmony_mode(&mut self, m: crate::dsp::modules::harmony::HarmonyMode) {
        self.set_mode(m);
    }
    fn set_harmony_inharmonic_submode(&mut self, m: crate::dsp::modules::harmony::HarmonyInharmonicSubmode) {
        self.set_inharmonic_submode(m);
    }
    fn set_pitch_source(&mut self, s: crate::dsp::pitch_hub::PitchSource) {
        self.pitch_source = s;
    }
    fn set_chord_snap(&mut self, s: crate::dsp::pitch_hub::ChordSnap) {
        if s != self.chord_snap {
            // Per-note phase accumulators belong to By note; they must start from zero when it returns.
            self.note_phase = [[NotePhase::FREE; MAX_NOTES]; 2];
        }
        self.chord_snap = s;
    }

    #[cfg(any(test, feature = "probe"))]
    fn last_probe(&self) -> crate::dsp::modules::ProbeSnapshot { self.last_probe }
}

/// Per-mode `CurveLayout` for Harmony.
///
/// Curves: 0=AMOUNT, 1=THRESHOLD, 2=STABILITY, 3=SPREAD, 4=COEFFICIENT, 5=MIX.
///
/// Kernel inspection:
/// - Chordification:    reads 0, 1, 3, 5       — no STABILITY(2), no COEFFICIENT(4).
/// - Undertone:         reads 0, 1, 3, 4, 5    — no STABILITY(2).
/// - Companding:        reads 0, 4, 5           — no THRESHOLD(1), no STABILITY(2), no SPREAD(3).
/// - FormantRotation:   reads 0, 4, 5           — COEFFICIENT(4) is the harmonic-shift ratio.
/// - Lifter:            reads 0, 3, 4, 5        — SPREAD=envelope gain; COEFFICIENT=pitch gain.
/// - Inharmonic:        reads 0, 1, 4, 5        — no STABILITY(2), no SPREAD(3).
/// - HarmonicGenerator: reads 0, 1, 3, 4, 5    — no STABILITY(2).
/// - Shuffler:          reads 0, 1, 3, 5        — no STABILITY(2), no COEFFICIENT(4).
///
/// STABILITY(2) is not used by any current kernel — it is reserved for a future mode.
///
/// Wired via `active_layout: Some(crate::dsp::modules::harmony::active_layout)` on HARM2.
pub fn active_layout(mode_byte: u8) -> super::CurveLayout {
    match mode_byte {
        0 => super::CurveLayout {
            // Chordification: AMOUNT × magnitude threshold; THRESHOLD gates bins;
            // SPREAD controls snap radius (full snap vs partial); MIX blends.
            // STABILITY(2) and COEFFICIENT(4) not read.
            active:          &[0, 1, 3, 5],
            label_overrides: &[(0, "Pull Strength"), (1, "Threshold"), (3, "Snap Depth"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Chordification: snaps out-of-chord bins (or whole notes) toward the chord from the chosen Pitch source; SPREAD controls snap radius."),
        },
        1 => super::CurveLayout {
            // Undertone: peak detection via THRESHOLD; AMOUNT scales partial amplitudes;
            // SPREAD sets decay; COEFFICIENT selects hum frequency (off/50/60/120 Hz).
            // STABILITY(2) not read.
            active:          &[0, 1, 3, 4, 5],
            label_overrides: &[(0, "Sub Level"), (1, "Threshold"), (3, "Sub Decay"), (4, "Hum Freq"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Undertone: generates sub-octave partials below detected peaks; COEFFICIENT selects hum-frequency weighting."),
        },
        2 => super::CurveLayout {
            // Companding: classifies bins via ctx.harmonic_groups; AMOUNT gates per-bin;
            // COEFFICIENT sets attenuation depth for fundamentals/harmonics; MIX blends.
            // THRESHOLD(1), STABILITY(2), and SPREAD(3) not read.
            active:          &[0, 4, 5],
            label_overrides: &[(0, "Depth"), (4, "Overtone Cut"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Companding: attenuates harmonic overtone bins relative to fundamentals; COEFFICIENT sets attenuation depth."),
        },
        3 => super::CurveLayout {
            // FormantRotation: extracts spectral envelope from cepstrum; COEFFICIENT is
            // the harmonic-shift ratio [0.5, 2.0]; AMOUNT × MIX blends. No THRESHOLD,
            // STABILITY, or SPREAD.
            active:          &[0, 4, 5],
            label_overrides: &[(0, "Depth"), (4, "Shift Ratio"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Formant Rotation: preserves formants while shifting harmonics by the COEFFICIENT ratio."),
        },
        4 => super::CurveLayout {
            // Lifter: cepstrum-domain envelope/pitch shaping. SPREAD gates low-quefrency
            // (envelope); COEFFICIENT gates high-quefrency (pitch). AMOUNT × MIX blend.
            // THRESHOLD(1) and STABILITY(2) not read.
            active:          &[0, 3, 4, 5],
            label_overrides: &[(0, "Depth"), (3, "Envelope Gain"), (4, "Pitch Gain"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Lifter: cepstrum-domain shaping; SPREAD scales the envelope quefrency window; COEFFICIENT scales the pitch quefrency."),
        },
        5 => super::CurveLayout {
            // Inharmonic: moves partials toward stiffness/Bessel/prime frequency grids.
            // AMOUNT × MIX per-partial; THRESHOLD gates detection; COEFFICIENT picks
            // the inharmonicity model / parameter. STABILITY(2) and SPREAD(3) not read.
            active:          &[0, 1, 4, 5],
            label_overrides: &[(0, "Depth"), (1, "Threshold"), (4, "Inharmonicity"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Inharmonic: remaps partials to stiffness, Bessel, or prime frequency grids; COEFFICIENT selects the inharmonicity model."),
        },
        6 => super::CurveLayout {
            // HarmonicGenerator: generates overtone series from detected peaks.
            // AMOUNT × MIX per-partial; THRESHOLD gates detection; SPREAD sets decay;
            // COEFFICIENT sets harmonic count. STABILITY(2) not read.
            active:          &[0, 1, 3, 4, 5],
            label_overrides: &[(0, "Harmonic Level"), (1, "Threshold"), (3, "Harmonic Decay"), (4, "Harmonic Count"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Harmonic Generator: adds an overtone series above each detected peak; COEFFICIENT controls harmonic count."),
        },
        _ => super::CurveLayout {
            // Shuffler: randomly swaps bins with a reach-distance neighbour above THRESHOLD.
            // AMOUNT × probability; SPREAD sets reach; MIX blends. STABILITY(2) and
            // COEFFICIENT(4) not read.
            active:          &[0, 1, 3, 5],
            label_overrides: &[(0, "Swap Chance"), (1, "Threshold"), (3, "Swap Reach"), (5, "Mix")],
            help_for:        |_| "",
            mode_overview:   Some("Shuffler: probabilistically swaps bin energy with a SPREAD-reach neighbour above THRESHOLD."),
        },
    }
}
