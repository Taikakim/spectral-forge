/// xorshift64 PRNG — advances state and returns the new value.
/// State must never be zero; callers are responsible for a non-zero seed.
#[inline(always)]
pub fn xorshift64(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// Convert a linear amplitude to dBFS. Returns -120.0 for values at or below the
/// noise floor threshold (1e-10 ≈ -200 dBFS), preventing log(0) and denormals.
#[inline(always)]
pub fn linear_to_db(linear: f32) -> f32 {
    if linear > 1e-10 { 20.0 * linear.log10() } else { -120.0 }
}

/// Convert a time constant in milliseconds to a one-pole IIR coefficient for an
/// envelope follower running at the STFT hop rate.
/// Returns a value in [0.0, 1.0): 0.0 = instantaneous, values near 1.0 = very slow.
#[inline(always)]
pub fn ms_to_coeff(ms: f32, sample_rate: f32, hop_size: usize) -> f32 {
    if ms < 0.001 { return 0.0; }
    let hops_per_sec = sample_rate / hop_size as f32;
    let time_hops = ms * 0.001 * hops_per_sec;
    (-1.0_f32 / time_hops).exp()
}

/// Periodic Hann window of length `n`: `0.5·(1 − cos(2πi/n))`.
///
/// Periodic (denominator `n`), not symmetric (`n − 1`): only the periodic form
/// satisfies exact constant-overlap-add for Hann² at 4× overlap (sum = 1.5),
/// which the pipeline's `NORM = 2 / (3·fft_size)` assumes. Allocates — call
/// only from `new()` / `reset()`, never from the audio path.
pub fn hann_periodic(n: usize) -> Vec<f32> {
    // Compute in f64 so the window itself contributes no f32 rounding ripple.
    (0..n)
        .map(|i| (0.5 * (1.0 - (std::f64::consts::TAU * i as f64 / n as f64).cos())) as f32)
        .collect()
}
