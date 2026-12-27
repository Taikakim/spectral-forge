//! Shared test signal helpers for Phase 4.9 audio-render regression tests.
//!
//! All functions produce deterministic, allocation-friendly vectors suitable for
//! use as synthetic test stimuli. None of these run on the audio thread, so
//! standard Vec allocation is fine here.

use std::f32::consts::PI;
use num_complex::Complex;
use realfft::RealFftPlanner;

/// Synthesize a linear frequency sweep (chirp) from `start_hz` to `end_hz`.
///
/// Uses the linear instantaneous-frequency formula:
///   φ(n) = 2π · (start_hz · n + (end_hz - start_hz) / (2 · num_samples) · n²) / sample_rate
///
/// Linear (not log) because the dominant quality metric here is frame-to-frame
/// spectral centroid stability, not perceptual frequency resolution.
pub fn sine_sweep(
    start_hz: f32,
    end_hz: f32,
    sample_rate: f32,
    num_samples: usize,
) -> Vec<f32> {
    let mut out = Vec::with_capacity(num_samples);
    let k = (end_hz - start_hz) / (2.0 * num_samples as f32);
    for n in 0..num_samples {
        let nf = n as f32;
        let phase = 2.0 * PI * (start_hz * nf + k * nf * nf) / sample_rate;
        out.push(phase.sin());
    }
    out
}

/// Synthesize a sum of pure sines (a chord).
///
/// `freqs`: slice of frequencies in Hz; each partial has unit amplitude.
/// Output is normalised by the number of partials to keep peak level ≤ 1.0.
pub fn chord(freqs: &[f32], sample_rate: f32, num_samples: usize) -> Vec<f32> {
    if freqs.is_empty() {
        return vec![0.0; num_samples];
    }
    let inv = 1.0 / freqs.len() as f32;
    let mut out = vec![0.0f32; num_samples];
    for &f in freqs {
        let omega = 2.0 * PI * f / sample_rate;
        for (n, s) in out.iter_mut().enumerate() {
            *s += (omega * n as f32).sin() * inv;
        }
    }
    out
}

/// Synthesize a synthetic drum loop: kick + snare + hi-hat.
///
/// All components are deterministic (no RNG). Sharp amplitude envelopes are
/// used to stress transient preservation under PLPV.
///
/// Pattern (16ths at ~120 BPM, period = 22050 samples at 44100 Hz):
///   - Kick:  beats 1, 3 — pitched sine with exponential decay (~40 ms)
///   - Snare: beats 2, 4 — noise burst approximated with a sum of co-prime partials
///   - Hi-hat: every 8th at half the period — very short burst (~5 ms)
///
/// Deterministic "noise" for snare: sum of 32 co-prime high-frequency sines.
pub fn drum_loop(sample_rate: f32, num_samples: usize) -> Vec<f32> {
    // 16th-note grid at 120 BPM: period_16th = 60s/(120*4) = 125 ms
    let period_16th = (sample_rate * 0.125) as usize;

    // Exponential decay envelopes (in samples)
    let kick_decay   = (sample_rate * 0.040) as usize; // 40 ms
    let snare_decay  = (sample_rate * 0.025) as usize; // 25 ms
    let hat_decay    = (sample_rate * 0.005) as usize; //  5 ms

    let kick_freq    = 60.0_f32;   // Hz
    let kick_omega   = 2.0 * PI * kick_freq / sample_rate;

    let mut out = vec![0.0f32; num_samples];

    for (n, s) in out.iter_mut().enumerate() {
        let beat = n / period_16th; // which 16th-note we're on
        let off  = n % period_16th; // sample offset within that 16th

        // Kick on beats 0, 8 (i.e., quarter-notes 1 and 3 of a bar)
        let is_kick  = beat % 8 == 0 || beat % 8 == 4;
        // Snare on beats 4, 12 (quarter-notes 2 and 4)
        let is_snare = beat % 8 == 2 || beat % 8 == 6;
        // Hi-hat on every 2nd 16th
        let is_hat   = beat % 2 == 1;

        if is_kick && off < kick_decay {
            let env = (-3.0 * off as f32 / kick_decay as f32).exp();
            *s += (kick_omega * off as f32).sin() * env;
        }

        if is_snare && off < snare_decay {
            let env = (-4.0 * off as f32 / snare_decay as f32).exp();
            // Deterministic "noise": sum 8 inharmonic sines at co-prime frequencies
            let mut noise = 0.0f32;
            for i in 1u32..=8 {
                let f = sample_rate / 4.0 * (2 * i + 1) as f32 / 17.0;
                noise += (2.0 * PI * f / sample_rate * off as f32).sin();
            }
            *s += noise * env * 0.25; // scale down to avoid clipping
        }

        if is_hat && off < hat_decay {
            let env = (-5.0 * off as f32 / hat_decay as f32).exp();
            // Hat: 4 very high frequency sines
            let mut hiss = 0.0f32;
            for i in 1u32..=4 {
                let f = sample_rate * 0.45 * i as f32 / 4.0;
                hiss += (2.0 * PI * f / sample_rate * off as f32).sin();
            }
            *s += hiss * env * 0.15;
        }
    }

    out
}

/// Compute one forward FFT frame from a time-domain slice of length `fft_size`.
///
/// Applies a Hann window before the FFT.
/// Returns `fft_size / 2 + 1` complex bins (positive frequencies only).
///
/// Useful for building a single spectral frame from a time-domain signal
/// without running the full STFT pipeline.
pub fn forward_fft(frame: &[f32]) -> Vec<Complex<f32>> {
    let fft_size = frame.len();
    let num_bins = fft_size / 2 + 1;

    // Hann window
    let mut windowed: Vec<f32> = frame
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let w = 0.5 * (1.0 - (2.0 * PI * i as f32 / fft_size as f32).cos()); // periodic Hann, matches pipeline
            s * w
        })
        .collect();

    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(fft_size);
    let mut spectrum = fft.make_output_vec();
    fft.process(&mut windowed, &mut spectrum).unwrap();

    // plan_fft_forward returns num_bins bins
    debug_assert_eq!(spectrum.len(), num_bins);
    spectrum
}

/// Spectral centroid in bin units: Σ(k · |X[k]|) / Σ|X[k]|.
///
/// Returns 0.0 if all magnitudes are zero (degenerate case).
pub fn spectral_centroid(bins: &[Complex<f32>]) -> f32 {
    let mut num = 0.0_f32;
    let mut den = 0.0_f32;
    for (k, b) in bins.iter().enumerate() {
        let m = b.norm();
        num += k as f32 * m;
        den += m;
    }
    if den < 1e-12 { 0.0 } else { num / den }
}

/// Variance of a float slice (population variance, no Bessel correction).
/// Returns 0.0 if the slice has fewer than 2 elements.
pub fn variance(xs: &[f32]) -> f32 {
    if xs.len() < 2 {
        return 0.0;
    }
    let mean = xs.iter().sum::<f32>() / xs.len() as f32;
    xs.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / xs.len() as f32
}

/// Short-time Fourier transform: periodic Hann window, hop `fft_size / 4`
/// (75 % overlap), realfft. Frame `i` covers samples `[i·hop, i·hop + fft_size)`;
/// only complete frames are returned. Each frame has `fft_size / 2 + 1` bins,
/// with phase referenced to the frame start (as the pipeline's STFT does).
pub fn stft_frames(signal: &[f32], fft_size: usize) -> Vec<Vec<Complex<f32>>> {
    let hop = fft_size / 4;
    let window: Vec<f32> = (0..fft_size)
        .map(|i| (0.5 * (1.0 - (std::f64::consts::TAU * i as f64 / fft_size as f64).cos())) as f32)
        .collect();
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(fft_size);
    let mut frames = Vec::new();
    let mut start = 0;
    while start + fft_size <= signal.len() {
        let mut buf: Vec<f32> = signal[start..start + fft_size]
            .iter()
            .zip(&window)
            .map(|(s, w)| s * w)
            .collect();
        let mut spectrum = fft.make_output_vec();
        fft.process(&mut buf, &mut spectrum).unwrap();
        frames.push(spectrum);
        start += hop;
    }
    frames
}

// ── Synthetic stand-ins for Kim's clips (partial-tracker stage-2 acceptance) ──────────────

/// Sum over harmonics `1..=K` of `weight(k) * sin(2*pi*k*phase)`, evaluated by an angle-addition
/// recurrence (no per-harmonic `sin`). `phase` is in cycles; `weight` receives the harmonic number.
fn harmonic_sum(phase: f64, k_max: usize, weight: impl Fn(usize) -> f64) -> f64 {
    let th = std::f64::consts::TAU * phase;
    let (s1, c1) = th.sin_cos();
    let (mut s, mut c) = (s1, c1);
    let mut acc = 0.0;
    for k in 1..=k_max {
        acc += weight(k) * s;
        let ns = s * c1 + c * s1;
        c = c * c1 - s * s1;
        s = ns;
    }
    acc
}

/// Legato saw lead with a low-pass sweep (stand-in for the "AVP Lead" saw clip).
///
/// - **Saw:** band-limited by additive synthesis, `-(2/pi) * sum_k sin(2 pi k phi) / k` over all
///   harmonics below `0.45 * sr` (not PolyBLEP). Phase is accumulated, so it is continuous
///   through glides.
/// - **Notes:** the phrase A2 (110 Hz), C3, E3, D3 repeats, 400 ms per note.
/// - **Portamento:** at the start of every note after the first, the pitch moves from the previous
///   note to the new one linearly in log-frequency over 80 ms (legato: no gap, no re-trigger).
/// - **Filter:** one-pole low-pass, cutoff swept 500 -> 4000 -> 500 Hz (exponentially in
///   frequency, a triangle in log-cutoff over the whole clip).
///
/// Output is scaled by 0.5 (peak below 0.7). Deterministic; no RNG.
pub fn saw_portamento_sweep(sr: f32, secs: f32) -> Vec<f32> {
    const NOTES_HZ: [f64; 4] = [110.0, 130.8128, 164.8138, 146.8324];
    const NOTE_S: f64 = 0.4;
    const GLIDE_S: f64 = 0.08;
    let sr = sr as f64;
    let len = (secs as f64 * sr).round() as usize;
    let total = len as f64 / sr;
    let (mut phase, mut lp) = (0.0f64, 0.0f64);
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f64 / sr;
        let k = (t / NOTE_S) as usize;
        let into = t - k as f64 * NOTE_S;
        let cur = NOTES_HZ[k % 4];
        let f = if k > 0 && into < GLIDE_S {
            let prev = NOTES_HZ[(k - 1) % 4];
            (prev.ln() + (cur.ln() - prev.ln()) * into / GLIDE_S).exp()
        } else {
            cur
        };
        phase = (phase + f / sr).fract();
        let k_max = ((0.45 * sr / f) as usize).max(1);
        let saw = -2.0 / std::f64::consts::PI * harmonic_sum(phase, k_max, |k| 1.0 / k as f64);
        let x = (t / total).clamp(0.0, 1.0);
        let tri = 1.0 - (2.0 * x - 1.0).abs();
        let fc = 500.0 * 8.0f64.powf(tri);
        let a = 1.0 - (-std::f64::consts::TAU * fc / sr).exp();
        lp += a * (saw - lp);
        out.push((0.5 * lp) as f32);
    }
    out
}

/// 25 % duty pulse arpeggio (stand-in for the "SID-ish backing" clip).
///
/// - **Pulse:** band-limited by additive synthesis, `sum_k (2 sin(pi k d) / (pi k)) cos(2 pi k
///   (phi - d/2))` with `d = 0.25` (no 4th, 8th, ... harmonic), over harmonics below `0.45 * sr`.
/// - **Arpeggio:** A3 (220 Hz), C4, E4, A4 repeating, 50 ms per note, phase-continuous, hard
///   note changes (no portamento, no envelope).
///
/// Output is scaled by 0.5. Deterministic; no RNG.
pub fn pulse_arpeggio(sr: f32, secs: f32) -> Vec<f32> {
    const NOTES_HZ: [f64; 4] = [220.0, 261.6256, 329.6276, 440.0];
    const NOTE_S: f64 = 0.05;
    const DUTY: f64 = 0.25;
    let sr = sr as f64;
    let len = (secs as f64 * sr).round() as usize;
    let mut phase = 0.0f64;
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f64 / sr;
        let f = NOTES_HZ[((t / NOTE_S) as usize) % 4];
        phase = (phase + f / sr).fract();
        let k_max = ((0.45 * sr / f) as usize).max(1);
        // Cosine of each harmonic of the shifted phase, by the same angle-addition recurrence.
        let x = phase - DUTY / 2.0;
        let th = std::f64::consts::TAU * x;
        let (s1, c1) = th.sin_cos();
        let (mut s, mut c) = (s1, c1);
        let mut acc = 0.0;
        for k in 1..=k_max {
            let kf = k as f64;
            acc += 2.0 * (std::f64::consts::PI * kf * DUTY).sin() / (std::f64::consts::PI * kf) * c;
            let ns = s * c1 + c * s1;
            c = c * c1 - s * s1;
            s = ns;
        }
        out.push((0.5 * acc) as f32);
    }
    out
}

// ── Note-tracker stimuli ─────────────────────────────────────────────────────────────────────

/// Waveform of `voice`.
#[derive(Clone, Copy, Debug)]
pub enum Wave {
    /// All harmonics, weight `1/k`.
    Saw,
    /// Odd harmonics only, weight `1/k`.
    Square,
}

/// Log-frequency ramp: `a` before `t0`, `b` after `t0 + dur`, linear in log-frequency between.
pub fn log_ramp(t: f64, t0: f64, dur: f64, a: f64, b: f64) -> f64 {
    let x = ((t - t0) / dur).clamp(0.0, 1.0);
    (a.ln() + (b.ln() - a.ln()) * x).exp()
}

/// One additive band-limited voice with an arbitrary fundamental trajectory.
///
/// - `f_of_t(t)`: fundamental in Hz at time `t` seconds; the phase is accumulated, so glides and
///   steps are phase-continuous.
/// - Harmonics below `0.45 * sr` only: saw `-(2/pi) sum sin(2 pi k phi)/k`, square
///   `(4/pi) sum_odd sin(2 pi k phi)/k`; both scaled by `amp`.
/// - `fc_of_t`: optional one-pole low-pass cutoff (Hz) per time.
///
/// Deterministic; no RNG.
pub fn voice(
    sr: f32,
    secs: f32,
    wave: Wave,
    amp: f64,
    f_of_t: impl Fn(f64) -> f64,
    fc_of_t: Option<&dyn Fn(f64) -> f64>,
) -> Vec<f32> {
    let sr = sr as f64;
    let len = (secs as f64 * sr).round() as usize;
    let (mut phase, mut lp) = (0.0f64, 0.0f64);
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f64 / sr;
        let f = f_of_t(t);
        phase = (phase + f / sr).fract();
        let k_max = ((0.45 * sr / f) as usize).max(1);
        let mut x = match wave {
            Wave::Saw => -2.0 / std::f64::consts::PI * harmonic_sum(phase, k_max, |k| 1.0 / k as f64),
            Wave::Square => {
                4.0 / std::f64::consts::PI
                    * harmonic_sum(phase, k_max, |k| if k % 2 == 1 { 1.0 / k as f64 } else { 0.0 })
            }
        };
        if let Some(fc) = fc_of_t {
            let a = 1.0 - (-std::f64::consts::TAU * fc(t) / sr).exp();
            lp += a * (x - lp);
            x = lp;
        }
        out.push((amp * x) as f32);
    }
    out
}

pub mod pipeline_rig;
pub mod module_survey;
