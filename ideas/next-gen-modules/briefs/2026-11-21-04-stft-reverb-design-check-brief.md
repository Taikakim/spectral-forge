# STFT-domain reverb for Spectral Forge: is the crossband + integer-hop FDN design right for a sound-design tool?

*Draft for Kim to send to an external deep-research agent. 2026-11-21. Prepend `_shared-context.md`.
Goal: challenge the previous report's reverb recommendation against prior art and against our real
constraints. Verify existing designs; do not invent new ones unless nothing published fits.*

## The previous recommendation (to be challenged)
A P = 2 crossband early diffuser (each output bin draws on bins k−2..k+2 over ~10 past frames, from a
pre-rendered colourless scattering kernel) feeding an **M = 8 FDN whose delays are whole hops** (coprime hop
counts, orthogonal mixing matrix, per-bin decay γ for frequency-dependent T60), stereo via two readout
vectors on one shared tank. ~1.9 MB state at N = 4096, up to ~3.1 MB at N = 16384, ~1.15 M FLOPs/hop.
It **rejects** a plain per-bin (P = 0) spectral FDN because ignoring crossband terms loses 41–52% of the
energy an exact LTI reverb would have, causing "metallic pulsing".

## Why we doubt parts of it
- **Exactness may be the wrong goal.** The report's rejection of P = 0 is an argument about reproducing a
  linear time-invariant room exactly. We are building a creative effect, not a convolution reverb. Is
  hop-rate modulation actually audible once phases are decorrelated per hop (random or IF-driven phase),
  and what does prior art in STFT/phase-vocoder reverbs do about it?
- **Hop granularity.** Integer-hop delays quantise echo times to H (21.3 ms at N = 4096, 85 ms at N = 16384).
  How do existing spectral reverbs get dense, smooth tails at large N?
- **Our architecture.** Independent and Mid/Side stereo call the module once per channel, so a "single shared
  tank" means either two tanks (double memory) or cross-channel state. Up to 8 slots could each hold a reverb,
  and the matrix already allows feedback between slots (one-hop delay). Memory is preallocated for N = 16384.
- **Musical controls we want:** per-bin decay drawn as a curve, freeze/infinite hold, pre-delay, damping,
  modulation/shimmer, and stable behaviour when the user changes N at runtime.

## Questions
1. **Prior art.** Published or shipped STFT/phase-vocoder-domain reverbs and "spectral freeze reverbs":
   algorithms, how they build density and decorrelation, how they handle hop granularity. Verify candidates
   rather than assume: phase-vocoder reverb papers (DAFx, ICMC, AES), Csound/SuperCollider/Max spectral
   reverb examples, commercial spectral reverbs.
2. **Simple baseline vs crossband design.** Compare (a) per-bin recursive magnitude decay with per-hop phase
   randomisation or IF-coherent phase advance, (b) per-bin FDN with hop delays, (c) the report's crossband
   diffuser + FDN, (d) partitioned uniform convolution in the STFT domain with a short crossband kernel.
   For each: perceived density, metallic or pulsing artefacts, CPU, memory, latency.
3. **Frequency-dependent decay and stability** for a per-bin feedback network with a user-drawn decay curve:
   stable parameterisation, avoiding pre-echo with sharp decay changes across bins, denormal handling.
4. **Shimmer in the STFT domain.** Octave/fifth shifting inside the feedback loop (bin remapping vs phase-
   locked shifting): known artefacts (Nyquist build-up, smearing, runaway energy) and published fixes.
5. **Stereo** decorrelation strategies that work when each channel is processed independently.

## Ask
A ranked recommendation (a–d or a better published option) for **our** constraints, with the evidence behind
it, the expected artefacts of each, and the cheapest experiment that would discriminate between the top two
(something we can render offline and A/B). Separate verified facts from inference.
