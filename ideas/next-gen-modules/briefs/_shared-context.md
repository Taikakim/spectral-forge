# Shared system context — paste above any Spectral Forge research brief

*Kept separate so every brief carries the same, current facts. Last verified against code 2026-11-21.*

## The plugin (measured / as built)
- **Spectral Forge** — Rust CLAP plugin (nih-plug), Linux/Windows (+ signed macOS builds). Primary host Bitwig.
- **STFT engine:** user-selectable N ∈ {512, 1024, 2048, 4096, 8192, 16384}; **4× overlap, H = N/4**;
  **periodic Hann analysis AND synthesis** (Hann² WOLA, OLA sum exactly 1.5, normalisation 2/(3N)).
  Reported latency = N samples; **no module may add latency beyond that** (no lookahead frames, no secondary
  OLA stage with its own N − H delay).
- **Modular slots:** up to 8 user slots + a fixed Master. Each slot runs one module per hop per channel on
  `&mut [Complex<f32>]` (N/2+1 bins), plus per-bin control curves drawn by the user. A routing matrix sums
  slot outputs into slot inputs in the spectral domain; **backward sends (feedback) are allowed with a
  one-hop delay**. Master applies the IFFT + synthesis window; modules never see time-domain samples.
- **Stereo:** Linked / Independent / Mid-Side. In Independent and M/S the module's `process()` is called
  **once per channel per hop**, so per-channel state is the norm.
- **Hard real-time rules:** zero allocation, zero locks, zero I/O on the audio thread (enforced by an
  allocation-abort feature). All buffers preallocated for the max N (8193 bins). Denormals flushed (FTZ/DAZ).
- **Existing analysis infrastructure (reusable):** per-bin instantaneous frequency (phase-difference),
  phase-locked vocoder peak detection + Voronoi "skirt" bin assignment (Laroche–Dolson style), cepstrum,
  IF-refined chromagram + harmonic-group detection, MIDI note-on state, a per-bin physics carrier
  (mass/velocity/etc.), a history buffer of past spectra (up to 16 s), sidechain spectra.
- **Patent constraint:** the product is designed to be patent-safe (it deliberately avoids oeksound's patented
  Hilbert/convolution resonance-suppression approach). New mechanisms must be checked the same way.

## The prior research report this follows on from
"WOLA-Consistent Spectral Resynthesis, Reverberation, and Harmonic Filtering Architecture for spectral-forge"
(deep-research report, received 2026-11). It proposes: (1) FFT⁻¹ lobe-splat additive resynthesis with
minimax kernels designed jointly with the fixed synthesis window; (2) a P = 2 crossband early diffuser +
integer-hop 8-line FDN reverb in the STFT domain; (3) causal partial tracking (phase-IF + 2-state Kalman +
connected-component Hungarian + Bark-masking hysteresis); (4) a Klapuri-salience harmonic contour mask
(+ Laroche–Dolson identity-phase-locked shifting); (5) bounded sympathetic interval reinforcement over
tracked partials, and nonlinear FDN shimmer after Dal Santo et al. (DAFx 2026).
**Known weaknesses of that report:** its key numeric tables cite its own sandbox computations, several
formulations are self-derived (it says so), and some primary equations were read from abstracts only.
