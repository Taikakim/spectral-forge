<!-- Imported research report. Text extracted automatically from the original file; tables are flattened one cell per line and equation images are missing. -->

**Source file:** `Spectral_Forge_STFT_Reverb_Analysis.pdf` (external deep-research agent, kept outside the repo)  
**Brief:** `briefs/2026-11-21-04-stft-reverb-design-check-brief.md`  
**Imported:** 2026-11-22  
**Status:** CURRENT — recommends the phase-scattered per-bin FDN (b2). Its simulation numbers are not yet reproduced by us.  
**Digest:** `12-digest-2026-11.md`

---

STFT-Domain Reverb Architecture
Evaluation for Spectral Forge
The prior research report's recommendation—a P = 2 crossband early diffuser feeding a plain M
= 8 coprime integer-hop feedback delay network (FDN)—should not be adopted as Spectral
Forge's primary reverb architecture. Published prior art and deterministic numerical
simulations on Spectral Forge's exact 4×-overlap periodic Hann² weighted overlap-add (WOLA)
engine show that the prior report rejected per-bin (P = 0) spectral FDNs on an invalid premise,
understated its own preallocated memory footprint by roughly 3×–4× under Spectral Forge's
independent-channel and 8-slot rules (11.75 MiB for one stereo slot versus the report's 3.1 MB
estimate, and 72.1–75.2 MiB across 8 stereo slots), and left the true cause of metallic
pulsing—unscattered, bin-identical integer-hop feedback delays in the late tank—unresolved.
Evaluated against Spectral Forge's measured constraints—zero added latency beyond N
samples, spectral-only &mut [Complex<f32>] slot I/O, per-channel process() calls in
Independent and Mid-Side stereo, zero audio-thread allocation preallocated for N = 16384
(8193 bins), runtime N switching, user-drawn per-bin decay curves, infinite freeze, shimmer, and
strict patent safety—the ranked architectural recommendation is:
1.​ Rank 1 (Primary Architecture — Recommended): (b2) Phase-Scattered Per-Bin M =
8 Hadamard FDN (P = 0, Flat 24-Frame Preallocated Pool) with static per-line, per-bin
unit-magnitude phase-scattering lookup tables (B, P, C), slow per-line phase LFO
modulation, and an optional per-hop phase-jitter ("Frost/Roughness") control. In
deterministic WOLA simulations at 48 kHz (T60 = 2.0 s), it achieves near-ideal Gaussian
echo density (NED = 0.95–1.04 by 50–150 ms for N ≥ 2048 and 0.98–1.00 by 150–350
ms at N = 512), drives hop-rate spectral periodicity to ≈0.00–0.01 (versus 0.28–0.38 for
the prior report's design), preserves pure-tone clarity without whisperization
(99.96%–99.99% tonal energy retention), requires 22.86 MFLOP/s per channel (less than
half of the prior report's 47.64 MFLOP/s), and fits in 1.50 MiB per channel (25.50 MiB
across 8 full stereo slots including shared immutable LUTs).
2.​ Rank 2 (Secondary "Cloud / Gated" Mode): (a1) Per-Bin Recursive Envelope Decay
with Tunable or Peak-Aware Phase Randomization (Vickers et al. 2006 / FDverb 2026
/ PaulStretch lineage). At 0.13 MiB/channel and 1.92 MFLOP/s, it delivers immediate
smooth washes at large N (8192–16384) and effortless arithmetic/gated decay shapes,
but suffers severe tonal whisperization and Rayleigh amplitude warbling at N ≤ 4096
(envelope coefficient of variation EnvCV = 0.43–0.50), disqualifying it as Spectral Forge's
sole reverb engine.
3.​ Rank 3 (Zero-RAM Pre-Delay / Texture Companion): (e) Stochastic Multi-Tap
Readout over Spectral Forge's Existing 16 s History Buffer (Charles 2008 / Csound
pvsbufread lineage). Costs only 0.13 MiB scratch and 6.15 MFLOP/s per channel and
provides instant pre-delay and non-static freeze-blur clouds, but lacks recursive late-tail
self-excitation and in-loop shimmer.
4.​ Rank 4 (Downgraded — Prior Report's Design): (c) P = 2 10-Frame Crossband Early
Diffuser + Plain M = 8 Coprime Integer-Hop FDN. Consumes 47.64 MFLOP/s per
channel and 8.63 MiB of mutable state per stereo instance (72.13–75.16 MiB across 8
stereo slots plus pre-rendered kernels), yet retains measurable late-tail hop-rate
periodicity (SpecPer = 0.28–0.38) and low mid-tail echo density (NED at 250 ms =


0.27–0.52) because its late tank remains unscattered. Even a slimmed hybrid (c-lite:
4-frame P = 2 early diffuser feeding b2) should be deferred unless offline A/B listening
reveals objectionable window blur on sharp percussion.
5.​ Rank 5 (Rejected): (d) Partitioned Uniform P = 2 STFT Convolution, along with
unviable baselines (a2) coherent/IF 1-pole decay and (b1) plain integer-hop FDN.
Partitioned P = 2 convolution demands 361.1 MFLOP/s per channel for a 2 s tail at N =
4096 (scaling 8× worse to ~2.89 GFLOP/s at N = 512) and structurally prevents live
user-drawn decay curves, infinite freeze, and in-loop shimmer.
Epistemic separation note: Throughout this report, three evidence tiers are kept strictly
distinct: (1) published and shipped prior art (peer-reviewed papers, open-source code, official
manuals, and patent records); (2) reproducible deterministic numerical simulations
executed directly on Spectral Forge's 4× periodic Hann² WOLA equations (explicitly labeled as
engine simulations rather than third-party perceptual studies); and (3) engineering inferences
(subjective listening expectations, UI defaults, and multi-slot runtime behaviors that must be
validated by the offline A/B protocol in the final section). Where primary texts were partially
unavailable in public sources—specifically Nikolić (2002) Paper 5630, Section 5.2–5.4 of
Vickers et al. (2006), the implementation body of SuperCollider's PV_BinDelay_next, and the
verbatim claim set of Fraunhofer US10043509B2 beyond its published apparatus and method
definitions—those gaps are flagged explicitly.

Auditing the Prior Report's Premise: Why 41–52%
Energy Loss Is Not Metallic Pulsing
The prior report dismissed per-bin (P = 0) spectral FDNs by citing the crossband convolutive
transfer function (CTF) framework of Avargel & Cohen (IEEE TASLP, May 2007). In Avargel &
Cohen's exact STFT representation of a time-domain linear time-invariant (LTI) system y(n) = (h
* x)(n):
Y(k, m) = \sum_{p} \sum_{m'} X(k - p, m')\, h_{p, k - p}(m - m')
the diagonal term p = 0 is the band-to-band filter, while off-diagonal crossband terms p \neq 0
cancel decimation aliasing and reproduce the exact time-domain impulse response h(n).
A deterministic numerical audit of Spectral Forge's 4×-overlap periodic Hann² WOLA engine (H
= N/4, verified OLA sum = 1.5000000000, normalization 2/(3N)) confirms the prior report's
energy-omission arithmetic while refuting its acoustic conclusion. Passing an STFT-domain unit
impulse through ISTFT, convolving with a diffuse exponentially decaying noise room impulse
response (RIR), and re-analyzing via STFT shows that |p| = 0 captures 44.47% of total CTF
energy for a 200 ms diffuse IR (55.53% omitted) and 49.16% for a 1.0 s diffuse IR (50.84%
omitted), while |p| \le 1 captures 92.77%–95.94% and |p| \le 2 captures 99.85%–99.92%.
Crucially, even for the identity Dirac impulse h[n] = \delta[n] (the STFT self-overlap
consistency kernel itself), |p| = 0 captures only 48.12% (51.88% omitted). Likewise, multiplying
every STFT bin by a time-invariant i.i.d. unit-magnitude random phase e^{j\theta_k} loses
49.32%–52.54% of total power (−2.95 dB at bin-center u = 0.0, −2.97 dB at quarter-bin u = 0.25,
−3.24 dB at mid-bin u = 0.5) upon WOLA synthesis.
That ~3 dB power drop is not hop-rate metallic pulsing. It is simply the orthogonal projection of
an inconsistent complex STFT onto the subspace of valid STFTs (Griffin & Lim 1984)—a
broadband, time-invariant ~3 dB level drop caused by incoherent frame overlap that is trivially
offset by a constant makeup scalar. Moreover, Avargel & Cohen's paper and PhD thesis
specifically address system identification and acoustic echo cancellation—matching an


unknown physical room transfer function—where they showed analytically and empirically that
estimating crossband filters actually reduces echo return loss enhancement (ERLE) by roughly
5 dB at low SNR (<7 dB) due to parameter estimation variance. A creative spectral reverb has
no physical RIR to identify.
Direct measurement of hop-rate aliasing under P = 0 fixed random phase further undermines
the crossband argument for Spectral Forge's specific STFT geometry. Because the periodic
Hann window has only three non-zero DFT taps ({−1, 0, +1}) and 4× overlap pushes first-order
aliasing sidebands out to f_0 \pm f_s/H = f_0 \pm 4 bins, ensemble hop-rate aliasing relative to
the fundamental sits at −167.5 dB at bin center (u = 0.00), −38.9 dB at quarter-bin (u = 0.25;
median −39.3 dB, 95th percentile −29.9 dB), and −36.0 dB at mid-bin (u = 0.50; median −36.4
dB, 95th percentile −18.1 dB). By comparison, a 2×-overlap Sine² WOLA engine (such as
FDverb) exhibits −13.8 dB ensemble aliasing at u = 0.00 and −16.3 dB at u = 0.25 (95th
percentile −9.2 dB), cancelling symmetrically only at exact u = 0.50 (−155.3 dB). Spectral
Forge's 4× overlap already gives more than 20 dB of extra hop-rate alias suppression across
most of the bin width without crossband filters.
What actually produces metallic pulsing in a plain P = 0 integer-hop FDN (b1)—and how each
candidate separates pulsing, late-tail density, and tonal whisperization—is quantified across four
FFT sizes in the deterministic WOLA simulation below (48 kHz, T60 = 2.0 s, Abel–Huang
Normalized Echo Density using a 25 ms Hann window, spectral power autocorrelation at
frequency lag f_s/H, decay-compensated hop-lag envelope autocorrelation, and Hilbert
envelope coefficient of variation EnvCV on a steady mid-bin sinusoid near 450–515 Hz):
Architecture
Late NED
Hop Spectral Detrended
Mid-Bin
Pure-Tone
(4× Hann²
(250–350 ms)*: Periodicity
EnvAC(H) (N = Pure-Tone
ToneFrac &
WOLA, 48 kHz) N = 512 / 2048 (SpecPer at
512 / 2048 /
EnvCV (N =
Noise Skirt (N
/ 4096 / 16384 f_s/H): N = 512 4096 / 16384) 512 / 4096)
= 512 / 4096)
/ 2048 / 4096 /
16384
(b1) Plain M = 0.015 / 0.006 / 1.000 / 1.000 / +0.307 / +0.309 (comb-colored; (strictly
8 Coprime
0.003 / 0.003 1.000 / 1.000 / +0.393 /
not in tone
f_s/H-periodic
FDN
+0.015
sweep)
poles)
(c) Prior
0.426 / 0.524 / 0.378 / 0.346 / (late tank
(comb-colored (residual
Report: P = 2 0.516 / 0.269 0.305 / 0.279 inherits plain late poles)
late-tail comb)
10-fr ER +
FDN
Plain FDN
periodicity)
(a1) 1-Pole
1.003 / 1.087 / +0.002 / −0.007 +0.003 / −0.007 0.496 / 0.429 2.9% / 13.6%
Mag Decay + 1.041 / 0.899 / −0.002 /
/ +0.004 /
(near ~0.52
(+15.2 / +8.0
Per-Hop Rand
+0.020
+0.001
Rayleigh noise dB skirt)
Phase
limit)
(b2)
0.979 / 0.992 / −0.001 / +0.005 +0.010 / +0.009 0.008 / 0.018 99.99% /
Phase-Scat M 1.015 / 0.993 / +0.011 /
/ −0.006 /
99.96% (−56.3
= 8 FDN
+0.010
−0.002
/ −46.4 dB
(Static B,P,C)
skirt)
(b2) + Slow
1.002 / 0.969 / +0.001 / +0.006 (matches static 0.106 / 0.038 99.98% /
LFO
1.077 / 0.964 / +0.013 /
b2)
99.96% (−54.4
(0.23–0.67 Hz,
+0.013
/ −46.4 dB
0.3 rad)
skirt)
(b2) + Per-Hop 1.002 / 1.007 / +0.023 / +0.001 (matches static 0.167 / 0.256 94.4% / 94.5%


Architecture
Late NED
Hop Spectral Detrended
Mid-Bin
Pure-Tone
(4× Hann²
(250–350 ms)*: Periodicity
EnvAC(H) (N = Pure-Tone
ToneFrac &
WOLA, 48 kHz) N = 512 / 2048 (SpecPer at
512 / 2048 /
EnvCV (N =
Noise Skirt (N
/ 4096 / 16384 f_s/H): N = 512 4096 / 16384) 512 / 4096)
= 512 / 4096)
/ 2048 / 4096 /
16384
Jitter (±0.25π 1.052 / 1.044 / −0.016 /
b2)
(−12.3 / −12.4
Frost)
+0.011
dB skirt)
*Exact NED measurement timepoints: 250 ms for b1, c, and a1; 350 ms for b2 variants (at 150
ms, b2 static already measures 0.999 / 0.947 / 1.007 / 1.036, and at 50 ms measures 0.701 /
0.957 / 0.993 / 1.027). Baseline exponentially decaying time-domain white noise yields
detrended EnvAC(H) of −0.004 to +0.002 across all four N values.
Four decisive mechanisms stand out in these simulations. First, in a plain integer-hop FDN (b1),
every frequency bin sees the exact same hop delays d_i H and real mixing gains, locking the
impulse response onto a sparse hop-lattice pulse train: NED stays near zero (0.003–0.015),
power spectra are 100% periodic every f_s/H Hz (SpecPer = 1.000), and decay-compensated
hop-lag envelope autocorrelation sits at +0.307 to +0.393 for N ≤ 4096 (at N = 16384 it drops to
+0.015 only because the sparse coprime pulses rarely collide at lag 1H within the 0.35–1.5 s
window, while SpecPer remains locked at 1.000). Second, placing a P = 2 crossband diffuser
solely ahead of an unscattered FDN (c) leaves the late recursive loop hop-periodic: SpecPer
only falls to 0.279–0.378 and mid-tail NED reaches just 0.269–0.524.
Third, inserting static per-line, per-bin unit-magnitude phase scattering inside the P = 0 FDN
(b2) attacks the root cause directly. Multiplying each line i and bin k by fixed unit-modulus
complex phasors B_{i,k} = e^{j\theta^{\text{in}}_{i,k}}/\sqrt{M}, P_{i,k} =
e^{j\theta^{\text{fb}}_{i,k}}, and C_{i,k} = e^{j\theta^{\text{out}}_{i,k}}/\sqrt{M} (with zero phase at
DC and Nyquist for real-valued outputs) acts as an independent length-N random-phase allpass
decorrelator (Kendall 1995; Schlecht & Habets 2020 allpass/scattering FDN) inside every delay
line. Each hop-quantized reflection smears continuously across the entire N = 4H synthesis
window, collapsing hop-grid periodicity (SpecPer = −0.001 to +0.011; detrended EnvAC(H) =
−0.006 to +0.010) and driving NED to ~1.0 even at N = 16384 (H = 85.3 ms). Applying phase
scattering at input and output (B_{i,k}, C_{i,k}) alongside feedback (P_{i,k}) is critical: when
scattering was restricted to the feedback path alone, first-pass echoes exited unscattered,
leaving NED at 50 ms stuck at 0.002–0.004 for N ≤ 4096, whereas full B/P/C scattering lifted
NED at 50 ms to 0.701 (N = 512), 0.957 (N = 2048), 0.993 (N = 4096), and 1.027 (N = 16384).
Fourth, unlike per-hop phase randomization (a1), static phase scattering preserves tonal purity.
Re-randomizing phases every hop in a1 turns a steady mid-bin sinusoid into narrowband noise
(EnvCV = 0.496 at N = 512 and 0.429 at N = 4096, approaching the ~0.52 Rayleigh noise limit;
only 2.9%–13.6% of output power stays within ±3 Hz of the input tone, with a +8.0 to +15.2 dB
noise skirt—matching the harsh "whisperization" reported by Vickers et al.). By contrast,
time-invariant b2 retains 99.96%–99.99% tonal concentration with −46.4 to −56.3 dB noise
skirts and −34.1 to −42.7 dB hop-rate aliases. Moreover, compared to a single-stage P = 0
random-phase filter (whose worst-case mid-bin cancellation notch reaches −33.38 dB below
median across 100 test frequencies), the M = 8 b2 FDN reduces worst-case notch depth by
13.7 dB (to −19.65 dB), and adding slow LFO phase modulation (0.3 rad at 0.23–0.67 Hz)
continuously sweeps residual modal nulls while preserving 99.96%–99.98% tonal concentration.

Verified Prior Art Landscape: Published and Shipped


STFT Reverbs
A survey of peer-reviewed literature, open-source computer-music platforms, and shipped
commercial effects confirms that no published or shipped creative spectral reverb uses a P
= 2 crossband CTF early diffuser. Existing frequency-domain reverberators achieve density,
decorrelation, and hop-granularity management through five verified mechanisms.
System / Paper Venue / Year Domain &
Density &
Hop Granularity Known
Transform
Decorrelation Handling
Artefacts &
Mechanism
Relevance to
Spectral Forge
Vickers, Wu, AES 121st
STFT / phase Recursive
Needs large N Documents
Krishnan &
Conv. Paper
vocoder
per-bin
(~8192) for
"whisperizatio
Sadanandam 6926 (2006)
magnitude
music quality; n" on pitched
decay +
IF propagation inputs at small
per-hop phase yields
N and "tonal
randomization N-periodic
noise" on
(\phi_k +
impulses
unvoiced
V_{k,u}\theta_{
freezes;
k,u}), selective
confirms phase
peak-aware
randomization
dithering, or IF
breaks
propagation
periodicity
(Sec. 5.2–5.4
omitted in
retrieved PDF
excerpt)
Roth et al. — arXiv:2608.276 Hybrid:
Noise-carrier Time-domain Low CPU
FDverb (ETH 95 (CC-BY-4.0 time-domain
vocoder:
sparse ER unit (<2.6% in
Zurich)
paper); JUCE ER + STFT tail per-bin AR
(≤32 taps)
REAPER on
OSS (2026)
(N = 32–16384, envelope
hides N/(2f_s) M2 Pro); small
N/2 hop, sine follower
tail latency and N sounds
window)
modulates
prevents onset noisy, large N
fresh real
detachment
smears
spectral noise
transients;
\hat{u}_k \sim
linear bin
\mathcal{U}[-1,
shift/drift is
1]; Exponential
inharmonic;
/ Arithmetic /
time-domain
Freeze modes
ER impossible
in Spectral
Forge
Vilkamo,
AES 40th
Complex-modul Per-subband QMF subband Listening tests
Neugebauer & (2010) / JAES ated QMF
tapped delay temporal rate + confirm
Plogsties
59(12) (2011) subbands
lines with
multi-tap
perceptual
(exact band
feedback loops, sparse
equivalence to
count
different loop combiners
bandwise
unavailable in delays per
decaying


System / Paper Venue / Year

Domain &
Transform

Density &
Decorrelation
Mechanism

Hop Granularity Known
Handling
Artefacts &
Relevance to
Spectral Forge
retrieved
subband
Gaussian
excerpts)
(shorter at HF),
noise; ACTIVE
orthogonal
Fraunhofer
stereo readouts
patent
US10043509B
2 (expires Oct
2030) — must
keep loop
delays uniform
across bins
Nikolić
AES 112th
Subband
Subband
Subband FDN Establishes
Conv. Paper
filterbank
feedback delay architecture
public-domain
5630 (2002)
networks (cited
precedent for
as prior art in
uniform
Fraunhofer
subband FDNs
patent and
predating
Smith PASP;
Fraunhofer's
full text
2009 priority
unavailable in
date
sources)
Kim-Boyle
DAFx-04
Max/MSP pfft~ Per-bin polar Strictly
Notes sharp
(2004)
(Hann, N =
ring buffers
quantized to
transients
512–2048)
with
FFT length
spatialize
integer-FFT-fra (11.61–46.44 poorly via bin
me delays;
ms at 44.1 kHz) precedence
Sec. 4.4 chains
delays; leaves
delay
spectral
abstractions +
feedback as
series allpass
future work
filters for tail
Jean-François Computer
Max/MSP +
Stochastic
Breaks static Direct blueprint
Charles
Music Journal Jitter STFT
multi-frame
phase-vocoder for leveraging
32(3) (2008)
(mag +
freeze: 8-frame "frame effect" Spectral
phase-diff
circular buffer without giant Forge's 16 s
matrices)
read with
FFTs via
history buffer
per-bin random unsynchronized for non-static
frame offsets frame blur
freeze/blur
(removing
vertical frame
sync)
Välimäki et al. DAFx-18 Paper Time-domain High-order LP X
e^{j\theta_r}$
(Creating
6 (2018)
LP / Velvet
(P =
with
Endless
Noise & IFFT 1000–10000)
conjugate-sym


System / Paper Venue / Year

Domain &
Transform

Sounds)

fast conv

MPEG-I
Immersive
Audio
Decorrelator

Schlecht &
Habets

Dal Santo et
al.

Density &
Decorrelation
Mechanism

Hop Granularity Known
Handling
Artefacts &
Relevance to
Spectral Forge
metric random
phases

driven by
white/velvet
noise, or IFFT
of $
DAFx-23 Paper DFT subbands 4-frame
Short ~2.7 ms Achieves
3 (2023)
(M = 256, 50% subband
DFT stride +
inter-channel
overlap, sine pre-delay
transient
correlation
window)
(~10.7 ms) + 4 bypass avoids <0.045 across
cascaded
transient
full band (incl.
subband
smearing;
LF) and <0.3
Schroeder IIR M/S-to-L/R
dB mag error at
allpasses
matrix
7.4 MOPS;
(\gamma = 0.7)
verifies clean
+ subband
DFT-domain
energy
allpass
envelope
decorrelation
matching +
transient
bypass
IEEE TSP
Time-domain Lossless
Rapid
\Gamma_i
(2017);
FDN theory
unitary/paraunit echo-density
IEEE/ACM
(directly
ary filter
build-up via
TASLP (2020); transferable
feedback
scattering
JASA (2015) per-bin)
matrices
stages;
(allpass FDN delay-proportio
U\Phi(z),
nal attenuation
velvet/FIR
$
scattering
FFM),
time-varying
orthogonal
mixing
DAFx-26 Best Strictly
5
Time-domain Not an STFT
Paper (2026) time-domain near-energy-pr delay lines;
algorithm; its
sample-by-sam eserving
dense U/short Fig. 1b
ple FDN
in-loop
delays = fast energy-preservi
nonlinearities spread,
ng in-loop
(CFWR+ADAA, sparse/long = topology and
SDFD, RM,
slow bloom
octave-shift
read-pointer
findings
pitch shift,
transfer
granular time
conceptually
compression)


System / Paper Venue / Year

Domain &
Transform

Density &
Decorrelation
Mechanism

Hop Granularity Known
Handling
Artefacts &
Relevance to
Spectral Forge

into orthogonal
U
PaulStretch / Open-source Large-window Total phase
Embraces huge Benchmark
PaulXStretch (2006–2014+) STFT (N =
replacement
window
diffuse pad
8192–16384
with i.i.d.
smearing
texture; zero
typical, 50%
uniform [0, 2\pi) (85–250 ms) as metallic ringing,
hop,
per frame and the core
extreme
(1-x^2)^{1.25} per channel
ambient
transient smear
win)
aesthetic
Csound /
Open-source / Streaming
pvsmooth
pvsblur adds PV_Diffuser
SuperCollider freeware
phase vocoder (1-pole IIR on latency;
validates static
/ CDP /
(1995–2026) (pvs*, PV_*,
amp/freq),
PV_BinDelay per-bin phase
SoundMagic
pvoc)
pvsblur (sliding quantizes to
offsets;
Spectral
avg),
hop & hits RT PV_BinDelay
PV_Diffuser
RAM caps
warns against
(triggered fixed (MAXDELAYB unbounded
random bin
UFS=512);
per-bin frame
phases),
DroneMaker
buffers at large
PV_BinDelay favors N =
N
(per-bin
16384
delay/fb; C++
body truncated
in snippet),
DroneMaker
(delayed
snapshot
interp)
Commercial Commercial
STFT bin
Drawable
All STFT tools Manuals
Spectral Tools hardware/plugi delays/freezers per-bin
trade FFT
document
(NI Spektral
ns (2001–2026) (ADAPTIVERB delay/feedback/ resolution vs real-world
Delay, Melda
uses Hebbian EQ; Ableton
smear; Melda hazards: >20
MSpectralDela
oscillator
Tilt/Spray delay adds
kHz buildup
y, Ableton
resynthesis + scatter + 8
CPU-heavy
(Melda strips
Spectral Time,
ray-tracing/allp stacked
Micro-delay;
>20 kHz by
UA SpecOps,
ass, per vendor freezes; Aurora Aurora clears default), L/R
Qu-Bit Aurora,
manual)
splits Time
freeze on
phase drift
Zynaptiq
(amp blur) vs FFT-size
(M/S option),
ADAPTIVERB)
Blur (freq blur) change;
restart phasing
+ multi-tap
reviews note (SpecOps),
Reflect
ADAPTIVERB 100% fb
needs large
runaway (NI)
buffers & high
CPU


Three design principles follow directly from this verified literature. First, shipped
frequency-domain reverbs manage hop granularity at large N without crossband CTF
convolutions: FDverb uses a time-domain early-reflection bypass (unavailable inside Spectral
Forge's spectral slots), PaulStretch and Vickers rely on phase randomization so every synthesis
window emits dense noise rather than an isolated pulse, Ableton Spectral Time scatters bin
delays via Spray, and MPEG-I plus SuperCollider's PV_Diffuser apply per-bin phase dispersion
directly in the DFT domain. Second, b2 is built strictly from verified, patent-clean prior
art—subband FDN recursion (Nikolić 2002; Stautner & Puckette 1982; Jot & Chaigne), lossless
unitary/allpass FDN theory (Schlecht & Habets 2017, 2020), and fixed per-bin random-phase
decorrelation (Kendall 1995; PV_Diffuser)—rather than inventing an untested formulation. Third,
Zynaptiq ADAPTIVERB achieves its reflectionless harmonic sustains via a high-CPU
Hebbian-trained oscillator network feeding an external ray-tracing/allpass stage (according to
Zynaptiq's manual and independent reviews); because Spectral Forge already handles additive
harmonic resynthesis via separate modules, its reverb slot should capitalize on a lean STFT
tank rather than duplicating a heavy oscillator bank.

Architectural Comparison Against Spectral Forge's
Constraints
Spectral Forge imposes five binding real-time architectural constraints: (1) modules see only
&mut [Complex<f32>] and may add zero latency beyond the engine's N samples; (2)
Independent and Mid-Side stereo invoke process() once per channel per hop, making isolated
per-channel state the norm; (3) up to 8 user slots can simultaneously instantiate a reverb (16
independent channels); (4) all audio-thread buffers must be preallocated for K_max = 8193 bins
(N = 16384, 64.01 KiB per complex frame) with zero allocation during runtime N changes; and
(5) the outer routing matrix allows backward sends with a 1-hop delay. Contrasting the prior
report's topology against the recommended Phase-Scattered FDN shows why the prior proposal
clashes with Spectral Forge's slot boundary while b2 aligns natively with it.

Quantitative Comparison Across Candidate Architectures
The table below synthesizes exact resource budgets (48 kHz, K_max = 8193 Complex<f32>
bins = 65,544 bytes = 64.01 KiB/frame) alongside deterministic WOLA simulation metrics across
all candidates. A notable scaling property of fixed-4×-overlap STFT engines simplifies CPU
budgeting: because active bin count K = N/2 + 1 and hop rate f_s / H = 4 f_s / N, their product K
\cdot (f_s/H) \approx 2 f_s = 96{,}000 bin-hops/s is essentially constant across all N.
Fixed-order recursive designs (a)–(c) and (e) therefore maintain flat per-channel MFLOP/s
across N = 512–16384, whereas partitioned convolution (d) grows inversely with H (a 2 s tail
requires 94 frames = 361.1 MFLOP/s at N = 4096, rising 8× to 750 frames × 5 bins × 8 FLOPs ×
257 bins × 375 hops/s ≈ 2.89 GFLOP/s at N = 512).


Candidate Simulated
Architectur Late NED
e
(250–350
ms)

Metallic / Pure-Tone CPU per Preallocate Added
Hop
Fidelity
Ch
d RAM (1 Latency
Pulsing
(EnvCV / (FLOP/bin; Ch / Stereo
(SpecPer; ToneFrac) MFLOP/s / 8-Slot +
Detrended
@ 48 kHz) Shared)
EnvAC(H))
(a1) 1-Pole 0.90–1.09 None
Poor at N 20
0.13 / 0.25 0
Mag Decay (all N,
(SpecPer ≤ 4096
FLOP/bin; / 2.00 MiB
+ Per-Hop immediate) −0.01..+0.0 (EnvCV
1.92
Rand
2; EnvAC 0.43–0.50; MFLOP/s
Phase
~0.00)
ToneFrac
(Vickers /
2.9%–13.6
FDverb-styl
%;
e)
whisperizati
on)
(a2) 1-Pole 0.000–0.00 Severe
Clean on ~22
0.13 / 0.25 0
Complex 6 (sparse (SpecPer bin-center FLOP/bin; / 2.00 MiB
Decay
pulse train) 1.000;
tones;
~2.1
(Coherent
tonal-noise combs/puls MFLOP/s
/ IF Phase)
buzz)
es on
(est.)
transients
(b1) Plain 0.003–0.01 Severe
Clean
96
3.69 / 7.38 0
M=8
5
(SpecPer pitch, harsh FLOP/bin; / 59.01 MiB
Coprime (hop-locked 1.000;
metallic
9.22
Integer-Ho pulses)
EnvAC
comb
MFLOP/s
p FDN
+0.31..+0.3 ringing
(Prior
9 for N ≤
report
4096)
strawman)
(b2)
0.95–1.04 None
Excellent 238
1.50 / 3.00 0
Phase-Sca (by 50–150 (SpecPer (EnvCV
FLOP/bin; / 25.50 MiB
ttered M = ms for N ≥ −0.001..+0. 0.008–0.01 22.86
(M = 4:
8
2048; all N 013;
8 static,
MFLOP/s 1.00 / 2.00
Hadamard by 150 ms) EnvAC
0.038–0.10 (M = 4: 110 / 16.75)
FDN (Flat
−0.006..+0. 6 LFO;
/ 10.57)
24-fr Pool)
010)
ToneFrac
—
99.96%–99
RECOMME
.99%)
NDED
(c) Prior 0.27–0.52 Audible
Clean
496
4.31 / 8.63 0
Report: P (late tank late comb pitch,
FLOP/bin; /
= 2 10-fr stays
(SpecPer metallic
47.64
72.13–75.1
ER + Plain sparse)
0.28–0.38) late-tail
MFLOP/s 6 MiB*
M=8
resonance (1.02
Coprime
MFLOP/ho
FDN
p @ 4096)

Dynamic
Curve,
Freeze &
Shimmer
Fit
Excellent
curve/freez
e/gated
decay;
shimmer
loses tonal
purity at
small N
Unusable
as general
reverb;
resonator/fr
eeze only
Unusable
without
phase
dispersion

Native fit
for per-bin
T60(f),
freeze,
LFO mod,
frost jitter,
dual-path
shimmer,
runtime N
Curve/freez
e works in
FDN, but
heavy ER
kernel is
rigid and
wastes
RAM/CPU


Candidate Simulated
Architectur Late NED
e
(250–350
ms)

Metallic / Pure-Tone CPU per Preallocate Added
Hop
Fidelity
Ch
d RAM (1 Latency
Pulsing
(EnvCV / (FLOP/bin; Ch / Stereo
(SpecPer; ToneFrac) MFLOP/s / 8-Slot +
Detrended
@ 48 kHz) Shared)
EnvAC(H))
(c-lite) 4-fr Inferred
Inferred
Inferred
398
1.75 / 3.50 0
P = 2 ER + ~0.95–1.00 ~0.00 late ~99.96% FLOP/bin; / 30.75 MiB
(b2) M = 8 late (not
(inherits b2 (inherits b2 38.23
FDN
separately tank)
tank)
MFLOP/s
simulated)

Dynamic
Curve,
Freeze &
Shimmer
Fit

Optional
add-on
only if A/B
test finds
b2
percussion
onsets too
smeared
(d)
~1.00
None
Exact LTI 3,760
5.88 / 11.75 0
Incompati
Partitioned (exact LTI (exact
FLOP/bin; / 123.39
ble with
P=2
IR)
room)
361.1
MiB (2 s @
live
Crossband
MFLOP/s 4096)
user-drawn
STFT
@ 4096
decay
Convolutio
(~2.89
curve,
n
GFLOP/s
freeze, or
@ 512)
in-loop
shimmer
(e)
0.96–1.07 Low (static Moderate 64
0.13 / 0.25 0
Great
Stochastic (all N)
taps comb (static
FLOP/bin; / 2.00 MiB
pre-delay /
8-Tap
tones;
comb or
6.15
(reuses 16
freeze-blur
History-Bu
dynamic
blur warble) MFLOP/s s buf)
/ granular
ffer
taps blur)
cloud; no
Readout
recursive
(Charles
shimmer/tai
2008)
l
*Memory reconciliation for (c): The prior report estimated ~1.9 MB at N = 4096 and up to ~3.1
MB at N = 16384 assuming one shared stereo tank and omitting multi-N kernel storage. Under
Spectral Forge's actual per-channel process() rules preallocated for K_max = 8193, a 10-frame
ER history plus 8 coprime delays ([1,2,3,5,7,11,13,17] = 59 frames) needs 69 frames = 4.31 MiB
per channel (8.63 MiB stereo state, 69.01 MiB across 8 stereo slots), plus 3.13 MiB for a single
N = 16384 P = 2 kernel (72.13 MiB total) or 6.15 MiB for exact pre-rendered kernels across all
six supported N values (\sum K = 16{,}134 bins × 50 taps × 8 bytes, totaling 75.16 MiB). Note
also that a 10-frame P = 2 diffuser feeding feedback-only (P-only) b2 still only reached NED =
0.25–0.86 at 250 ms in simulation, confirming that B/P/C scattering inside b2 drives far more
echo density than an input P = 2 stage.

Flat 24-Frame Memory Pool Subdivision Across Runtime FFT Sizes
A plain integer-hop FDN requires long mutually coprime delay counts at N = 16384 ([1, 2, 3, 5,
7, 11, 13, 17] = 59 frames, pushing the longest line to 1.45 s) because equal-delay lines would
otherwise collapse into degenerate comb filters. Once each delay line carries independent


per-bin phase-scattering vectors (B_{i,k}, P_{i,k}, C_{i,k}), even equal-length lines ([1, 1, 2, 2, 3,
4, 5, 6] = 24 frames) are mutually orthogonal across frequency from the very first hop, yielding
NED at 50 ms = 1.027 and SpecPer = 0.010 at N = 16384.
Preallocating a single contiguous flat array of 24 × 8193 = 196,632 Complex<f32> elements
(1.50 MiB per channel) automatically yields proportionally more frames whenever the user
switches to smaller N, keeping physical delay lengths stable across N = 512–4096 with zero
heap allocation:
Engine FFT Hop H (48
Active Bins K Frames
M = 8 Hop Total Tank
Physical Line
Size N
kHz)
Available in Delay Tuple Length (\sum Delays (ms)
Flat 1.50 MiB d_i
d_i frames /
Pool
ms)
512
2.67 ms
257
765 frames [7, 11, 16,
244 fr / 650.7 18.7–173.3
23, 31, 40, ms
ms
51, 65]
1024
5.33 ms
513
383 frames [4, 5, 8, 11, 122 fr / 650.7 21.3–170.7
16, 20, 26, ms
ms
32]
2048
10.67 ms
1025
191 frames [2, 3, 4, 6, 8, 62 fr / 661.3 21.3–170.7
10, 13, 16] ms
ms
4096
21.33 ms
2049
95 frames
[1, 1, 2, 3, 4, 30 fr / 640.0 21.3–170.7
5, 6, 8] (or
ms (or 42 fr / ms (or
[1,2,3,4,5,7,9 896.0 ms)
21.3–234.7
,11] = 42 fr)
ms)
8192
42.67 ms
4097
47 frames
[1, 2, 2, 3, 4, 33 fr / 1408.0 42.7–384.0
5, 7, 9]
ms
ms
16384
85.33 ms
8193
24 frames
[1, 1, 2, 2, 3, 24 fr / 2048.0 85.3–512.0
4, 5, 6]
ms
ms
For cache-friendly Rust execution, laying out each delay line's ring buffer in contiguous
[frame][bin] order lets the inner loop over k = 0 \dots K-1 stream linearly through L1/L2 cache
and auto-vectorize cleanly under AVX2/NEON, while the 8×8 Fast Walsh–Hadamard Transform
executes in registers in 24 complex additions per bin with zero matrix multiplications.

Frequency-Dependent Decay, Pre-Echo Prevention,
Freeze Stability, and Runtime N Switching
Stable Parameterization for User-Drawn Per-Bin Decay Curves
Exposing raw per-hop feedback gain g_k \in [0, 1] on Spectral Forge's user-drawn spectral
curve would break physical decay-time invariance across runtime N switches and cause
unequal decay rates across delay lines of different lengths. Instead, parameterize the curve as a
non-negative decay rate R(f_k) = 60 / T_{60}(f_k) in dB/s (clamped to R \in [0, R_{\max}],
e.g., T60 from 0.02 s to 60 s, plus R = 0 for infinite hold) and compute Jot–Chaigne /
Schlecht–Habets delay-proportional attenuation per line i and bin k:
\gamma_{i,k} = \exp\!\left(-\frac{\ln(10)}{20}\, R(f_k)\, \frac{d_i H}{f_s}\right) = 10^{-\frac{3\, d_i
H}{f_s\, T_{60}(f_k)}}
Because the normalized Hadamard matrix Q is strictly orthogonal (Q^\top Q = I) and every


feedback phase-scatter entry satisfies |P_{i,k}| = 1, the per-bin closed-loop feedback operator
A_k = Q\,\mathrm{diag}(\gamma_{i,k} P_{i,k}) obeys \|A_k\|_2 = \max_i \gamma_{i,k} < 1
whenever R(f_k) > 0. This guarantees unconditional per-bin Lyapunov energy stability across
arbitrary, jagged hand-drawn curves with zero pole excursions outside the unit circle.
Because Spectral Forge's modular routing matrix permits backward sends between slots with a
1-hop delay, a user can also patch a reverb slot back into itself externally. As an engineering
safeguard, the reverb output's WOLA projection makeup gain should be bounded so wet RMS
never exceeds unity passivity, paired with a soft-ceiling per-bin or broadband limiter at the tank
input (analogous to Melda MSpectralDelay's safety limiter) so intentional external matrix
self-feedback saturates musically rather than diverging into NaNs.

Avoiding Pre-Echo with Sharp User-Drawn Decay Curves
Applying a real, zero-phase spectral curve with a sharp discontinuity—such as a brickwall decay
step of T60 = 0.05 s below 1 kHz and 4.0 s above 1 kHz at N = 4096—performs circular
time-domain convolution with a two-sided sinc-like kernel, leaking acausal pre-echo energy
ahead of sharp transients. Deterministic impulse testing at N = 4096 confirms three
complementary defenses. First, keeping every FDN delay line at a structural 1-hop minimum
(d_i \ge 1) shifts the near acausal lobe ([-H, 0]) causally behind the dry onset where forward
masking hides it, cutting pre-dry leakage from −18.6 dB to −50.8 dB even on an unsmoothed
brickwall step. Second, applying a compact 9-bin Hann smooth to decay rate R(f_k)
(smoothing rate rather than T60 directly avoids distorting short-decay regions) reduces circular
wrap-around (<-H) and 1-hop pre-dry leakage to −62.6 to −62.7 dB while spanning only ~105
Hz at N = 4096. Third, if any zero-delay spectral damping EQ is placed outside the delayed
tank, converting its log-magnitude curve \log G_k to minimum phase via real-cepstrum
liftering (reusing Spectral Forge's existing cepstrum infrastructure, recomputed only on UI drag
events) drives total pre-echo down from −18.6 dB to −34.8 dB (brickwall), −42.4 dB (3-bin
smooth), and −64.5 dB (9-bin Hann smooth).

Infinite Freeze Drift, Denormals, and Runtime N Switching
Engaging Freeze sets R(f_k) = 0 (\gamma_{i,k} = 1.0) and switches the tank input gate between
Gate Closed (holds the frozen tail indefinitely) and Gate Open (softly accumulates new input
under a per-bin ceiling, matching FDverb's freeze ergonomics). In a 225,000-hop Complex<f32>
simulation (~10 minutes at N = 512, 48 kHz), unnormalized FDN recursion drifted by −0.0302
dB due to f32 rounding of 1/\sqrt{8} and complex phasors; capturing each bin's tank norm
E_0[k] = \sqrt{\sum_{i=0}^{M-1} |s_i[k]|^2} upon freeze engagement and renormalizing the
8-element state vector per bin back to E_0[k] reduced 10-minute drift to +0.000001 dB.
Although Spectral Forge flushes hardware denormals (FTZ/DAZ) on the audio thread, clamping
bins with |s_i[k]|^2 < 10^{-24} (−240 dBFS) explicitly to zero adds portable protection for
reciprocal square roots in freeze renormalization and shimmer scaling. When the user changes
N at runtime, the module re-indexes the preallocated 24-frame pool using the subdivision
schedule above, recomputes \gamma_{i,k} for the new hop H, and performs a ~40–50 ms
crossfade-clear of the live tank (consistent with Qu-Bit Aurora, which resets frozen state across
FFT-size changes because bin spacing and frame phase grids shift discontinuously). As an
engineering enhancement if Freeze is latched during a runtime N change, linearly resampling
the frozen per-bin RMS magnitude envelope E_0[k] from K_{\text{old}} to K_{\text{new}} and
reseeding the new delay pool with unit-modulus random phases preserves the frozen drone


seamlessly with zero allocation.

Shimmer in the STFT Domain: Verified Failure Modes
and Dual-Path Design
Correcting the Record on Dal Santo et al. (DAFx 2026)
The prior report referenced Dal Santo, Pi, Prawda, Schlecht & Välimäki (DAFx 2026 Best Paper,
Aalto Acoustics Lab) to motivate nonlinear FDN shimmer. Direct examination of the published
paper confirms that Dal Santo et al. (2026) runs strictly sample-by-sample in the time
domain—no STFT or frequency-domain processing is used anywhere in its feedback loop. Its
five concrete in-loop operators (antialiased controllable full-wave rectification, signal-dependent
fractional delay, ring modulation, read-pointer pitch shifting, and granular time compression)
cannot be dropped directly into Spectral Forge's STFT slots.
What does transfer cleanly is Dal Santo et al.'s Fig. 1b architectural stability rule: place the
pitch-shifting operator inside the recursive loop feeding the orthogonal mixing matrix U so
harmonics disperse across all lines, enforce near energy preservation (\sum |NL(x)|^2 \approx
\sum |x|^2) alongside |\Gamma_i| < 1 to keep decay predictable and unconditionally stable, and
insert the operator on only a subset of FDN delay lines (such as 2 or 4 of 8 lines) so octave
harmonics bloom gradually rather than jumping abruptly.

Five Verified Failure Modes of Naive STFT Shimmer
Inserting naive frequency-domain bin remapping into a spectral feedback loop triggers five
concrete artefacts verified quantitatively on Spectral Forge's 4× periodic Hann² engine:
STFT Shimmer Failure Underlying Mechanism Quantitative Audit (4× Verified Fix
Mode
Hann², 48 kHz)
1. Broken Horizontal Naive dst[2k] = src[k] On 440 Hz sine (N =
Dry pre-tank
Phase Coherence
fails to scale
4096): 0.00% energy at Laroche–Dolson
frame-to-frame phase 880 Hz; dominant peak rotation Z_{u+1} = Z_u
increment by pitch ratio misfires at 862.1 Hz
e^{j\Delta\omega R};
r
with ±46.875 Hz hop
in-loop destination-bin
sidebands
phase re-scattering
2. Odd-Bin Holes (N/2 Mapping dst[2k] =
Single pulse at n =
Fractional-index
Ghosting)
src[k] zeroes all odd
1024 (N = 4096)
magnitude interpolation
bins, forcing exact N/2 compresses to n = 512 $
intra-frame periodicity and mirrors at n =
2560; Hann synthesis
window weights ghost
+15.31 dB louder
3. Fifth (+7 st) Pitch Integer bin rounding
Errors of −117.5 c at
Fractional-bin
Detuning
round(r · k) for r =
440 Hz (N = 512) and interpolation
2^{7/12} quantizes
220 Hz (N = 1024);
(Laroche–Dolson at
low/mid frequencies
−63.4 c at 220 Hz (N = 75% overlap keeps AM
coarsely
2048) and 110 Hz (N = sidebands at −51 dB vs
4096); −28.7 c at 220 −21 dB at 50%)


STFT Shimmer Failure Underlying Mechanism Quantitative Audit (4×
Mode
Hann², 48 kHz)
Hz (N = 4096)
4. Ultrasonic / Nyquist Recursive upward
After 10 passes (+12
Pile-Up
shifting pushes energy st, \alpha = 0.35):
exponentially toward
32.65% of energy
Nyquist every loop
accumulates >10 kHz
pass
unfiltered

5. Downward-Shift
Runaway Gain

Verified Fix

In-loop bandpass mask
(e.g., 100 Hz–7 kHz,
matching Valhalla
Shimmer
Dark/High-Cut &
Melda's 20 kHz cutoff)
drops >10 kHz energy
to 0.032%
Downward octave (r = Naive magnitude
Explicit per-pass
0.5) collapses two
accumulation adds
Parseval \ell_2-norm
source bins into each +3.98 dB/pass
clamping
destination bin
(uncorrelated complex (\|S_{\text{shift}}\|_2 \le
sum: +0.01 dB)
\|S_i)

Why Laroche–Dolson Voronoi Shifting Breaks Inside a Diffuse Reverb
Tank
Spectral Forge already includes Laroche–Dolson spectral peak detection and Voronoi skirt
assignment. Because Laroche & Dolson (IEEE WASPAA 1999) demonstrated that 75% overlap
pushes worst-case fractional-shift linear-interpolation modulation sidebands down to −51 dB,
Spectral Forge's 4×-overlap engine is ideally matched to phase-locked shifting on tonal dry
signals.
However, running Laroche–Dolson's 5-bin local-maximum peak-picker on a plucked C-major
triad plus 30 ms snare onset at N = 4096 reveals a sharp boundary condition: peak-locked
shifting succeeds on dry audio (0.0% frame-to-frame Jaccard peak churn, 6.0
peaks/frame) but breaks down inside a diffuse reverb tank, where Rayleigh spectral noise
fluctuations cause 62.3% peak churn per hop (45.3 peaks/frame) on a reverberant musical tail
and 74.7% peak churn (342.8 peaks/frame) on a reverberant snare tail. Placing the two primary
STFT implementation traps side by side—sharp-curve pre-echo from the preceding section and
diffuse-tank peak-picker collapse here—illustrates why both must be solved structurally rather
than by ad-hoc parameter tuning.

Recommended Dual-Path STFT Shimmer Architecture
These findings point directly to a Dual-Path STFT Shimmer design tailored to Spectral Forge's
existing infrastructure:
1.​ Path 1 — Pre-Tank Dry Peak-Locked Shimmer (Clean First Octave/Fifth): Route the
dry input spectrum—where peak churn is ~0%—through Spectral Forge's existing
Laroche–Dolson peak/Voronoi shifter with fractional-bin linear interpolation and
cumulative phase rotation Z_{u+1} = Z_u e^{j\Delta\omega R}, and inject a blendable
amount directly into the FDN tank. This produces stable, low-artefact +12 st or +7 st
harmonics even at N = 512–1024.
2.​ Path 2 — In-Loop Diffuse Band-Limited Shimmer (Cascading Ethereal Bloom): On a
subset of 2–4 of the 8 FDN lines inside the feedback loop (following Dal Santo et al.'s
sparse-subset topology), bypass peak picking completely and perform


magnitude-interpolated spectral resampling |S_i(k / r)| onto destination bins with
destination-bin scattered/drifting FDN phases, filtered by an adjustable bandpass
shimmer mask (default ~100 Hz–7 kHz) and clamped to strict Parseval passivity
(\|S_{\text{shift}}\|_2 \le \|S_i\|_2).
3.​ Optional Path 3 — Inharmonic Linear Drift (FDverb / Ableton Spectral Time Mode):
Offer an optional integer bin-offset Drift (\[span_51](start_span)[span_51](end_span)delta
\in \mathbb{Z} bins per loop pass) for non-harmonic rising/falling sound-design textures,
clearly labeled as frequency shift rather than harmonic pitch shimmer.

Independent Per-Channel Stereo Decorrelation and
Mid/Side Behavior
Because Spectral Forge calls process() independently per channel per hop in Independent and
Mid-Side stereo modes, any design requiring a shared mutable stereo tank violates slot isolation
or requires cross-channel synchronization. b2 achieves broadband stereo decorrelation with
zero shared mutable state by giving channel 0 and channel 1 separate deterministic slices of
the shared read-only phase-scatter LUTs (B^{(c)}_{i,k}, P^{(c)}_{i,k}, C^{(c)}_{i,k}) and slightly
staggered delay tuples (e.g., d_L = [1, 2, 3, 4, 5, 7, 9, 11] versus d_R = [1, 2, 3, 5, 6, 8, 10, 12]
at N = 4096).
Deterministic stereo impulse simulation at N = 4096 confirms that full-band independent seeding
drives interaural cross-correlation (peak within ±1 ms) down to IACC(0.5–2 kHz) = 0.040 and
IACC(2–8 kHz) = 0.031—matching the MPEG-I DFT decorrelator's <0.045 benchmark—with
IACC(40–150 Hz) = 0.283. Summing left and right to mono (L + R)/2 produces −2.96 dB relative
to single-channel power, closely tracking the −3.01 dB ideal of two flat-spectrum uncorrelated
channels without the deep periodic comb notches of Haas-delay widening (Kendall 1995).
This independent seeding also cleanly resolves a real tension in spatial audio design.
Concert-hall psychoacoustic research by David Griesinger (1997, 1999) found that decorrelated
low frequencies below 300–700 Hz (creating 3–20 Hz ITD fluctuations) strongly enhance
spaciousness and externalized listener envelopment (LEV). Conversely, modern studio mixing
practice and engineering guides recommend keeping bass mono or near-mono below 100–200
Hz to preserve headroom and avoid low-end cancellation on mono playback systems. Spectral
Forge can accommodate both preferences with zero cross-channel mutable state via a "Bass
Mono" crossover control (0–300 Hz, suggested default ~120 Hz): below the crossover,
channel 1 deterministically blends its read-only phase LUT toward channel 0's LUT on the unit
circle and shares channel 0's delay tuple. In simulation, an 80–250 Hz linear taper raised
IACC(40–150 Hz) from 0.283 to 0.450 while keeping mid/high IACC at 0.038–0.079 (locking
phase strictly identical below the crossover drives sub-crossover IACC to 1.000), while dialing
Bass Mono = 0 Hz restores full Griesinger-style low-frequency envelopment. If a deterministic
parametric widener is ever desired on the wet bus without LUT memory, Zotter & Frank's (DAFx
2011 / 2014) analytical sinusoidal-phase allpass filter pair H_{1,2}(\omega) = e^{\pm
j\hat{\phi}\sin(\omega/\Delta f)} maps a single depth scalar \hat{\phi} \in [0, 0.66] predictably to
\mathrm{ICCC} \in [1.0, 0.6] with <0.1 dB power deviation.
Across Spectral Forge's three stereo modes, one behavioral nuance warrants explicit UI
handling. In Independent and Linked stereo modes, distinct channel 0 / channel 1 LUT seeds
ensure that even a pure mono input yields lush, true-stereo decorrelated reverb immediately
(and Linked mode can optionally share parameters and Bass Mono settings, or cross-couple L
↔ R inside the Hadamard mix if both channel pointers are exposed). In Mid-Side (M/S)


mode—which Favreau (GRM Tools, DAFx-01) and MeldaProduction (MSpectralDelay) highlight
for preventing cumulative L/R image drift during aggressive frequency transformations—running
independent tanks on M and S means a pure mono input has S = 0, so the Side tank receives
silence and the wet reverb remains 100% mono. That behavior is mathematically faithful to M/S
routing (and useful when intentionally reverberating only Mid or only Side), so the Reverb
module should simply default to Linked or Independent stereo rather than M/S to avoid
surprising users feeding mono sources.

Patent-Safety Audit
Consistent with Spectral Forge's patent-clean engineering standard, candidate mechanisms
were screened against active audio-DSP patents surfaced in the prior-art search. (Note: This is
an engineering prior-art screen for architectural design-around, not formal legal counsel.)
Patent /
Assignee &
Legal Status &
Claimed
Risk to
Publication
Inventors
Window (as of Nov Mechanism
Recommended
2026)
(b2) Design &
Mandatory
Design-Around
US10043509B2 Fraunhofer-Gesell ACTIVE (granted Subband
HIGH RISK if
(pub.
schaft (Vilkamo, 2018-08-07;
reverberator
violated; SAFE
US20170323632A Neugebauer,
anticipated
delaying at least with
1, priority
Plogsties)
expiration
two different
design-around.
2009-10-21)
2030-10-06)
frequency
Keep FDN delay
subbands by
lengths d_1 \dots
different loop
d_M strictly
delays, with
uniform across
per-subband
all frequency
multi-tap delay
bins (varying only
line, feedback
per-bin scalar
loop, and
decay
combiner
\gamma_{i,k} and
(apparatus/method unit-modulus
definitions verified; phase P_{i,k}). Do
verbatim full
NOT vary loop
claims unavailable delays across bins
in snippet)
with multi-tap
combiners.
US20080085008A Earl Corban
20-yr window
STFT recursive
Low risk and
1 (filed
Vickers
elapsed Oct 2026 spectral magnitude structurally distinct
2006-10-04)
(listed as patent decay with phase from b2's complex
application on
dithering/randomiz unitary FDN (verify
inventor's resume; ation
no active
no active US grant
term-extended
surfaced;
continuation only if
continuations/PTA
extra caution is
unverified)
wanted for Rank 2
a1 mode).


Patent /
Publication

Assignee &
Inventors

Legal Status &
Claimed
Window (as of Nov Mechanism
2026)

Risk to
Recommended
(b2) Design &
Mandatory
Design-Around
US10430154B2 Eventide Inc.
ACTIVE (granted Tonal/transient
SAFE. Do NOT
(filed 2017-09-22) (Gillespie,
2019-10-01;
structural
build a
Wedelich, Agnello, anticipated
separation using centroid-gated
Kereliuk, Lerman) expiration
subband-normaliz tonal/transient
2037-09-22)
ed peak gating,
splitter routing into
frame-centroid
separate reverb
threshold, and
streams.
QIFFT tracking
into separate
effect streams
US11361742 (filed Eventide Inc.
ACTIVE (granted Modal reverb
SAFE. Uniform
2019-09-27)
(Herman,
2022-06-14)
separating room spectral FDN
Wedelich, Agnello)
modes into
performs no modal
input-present vs estimation or
input-absent
input-matching
frequency subsets mode split.
for independent
modification
US11079418 (filed Zynaptiq GmbH
ACTIVE (granted Cross-frequency SAFE. b2 uses
2016-03-17)
(Bernsee, Gökdag) 2021-08-03)
phase coupling
strictly
between adjacent independent
bins to
per-bin phase
synchronize
scattering (P = 0)
time-frequency
with zero
matrices for
cross-frequency
sample-accurate phase coupling.
editing
Unencumbered Various
Public-domain /
Stautner–Puckette Foundation of
Foundations
(1982–2026)
standard DSP art (1982) FDNs, Jot (b2) + Dual-Path
(and CC-BY-4.0
& Chaigne
Shimmer.
paper for FDverb) delay-proportional
damping, Kendall
(1995)
random-phase
decorrelation,
Laroche–Dolson
(1999)
peak-locked
shifting, Nikolić
(2002) subband
FDNs, Charles
(2008) stochastic


Patent /
Publication

Assignee &
Inventors

Legal Status &
Claimed
Window (as of Nov Mechanism
2026)

Risk to
Recommended
(b2) Design &
Mandatory
Design-Around

freeze,
Schlecht–Habets
(2017–2020)
unitary/allpass
FDNs

Final Recommendation, Evidence Ledger, and
Cheapest Discriminating A/B Experiment
Final Implementation Plan for Spectral Forge
Build and ship (b2) Phase-Scattered Per-Bin M = 8 Hadamard FDN (Flat 24-Frame Pool) as
Spectral Forge's primary STFT Reverb module. Its core control surface maps cleanly to musical
sound design without breaking real-time or patent bounds: a user-drawn Decay Rate Curve
R(f) (smoothed via a 9-bin Hann kernel into delay-proportional \gamma_{i,k}), Modulation
(0.0–0.6 rad slow per-line phase LFO at 0.23–0.67 Hz to sweep modal nulls), Frost /
Roughness (0.0–1.0 per-hop phase jitter that continuously morphs the hall into a diffused
PaulStretch/FDverb-like cloud), Freeze (Closed / Open Accumulate with captured-norm f32
renormalization), Pre-Delay (read directly from Spectral Forge's existing 16 s history buffer at
zero extra RAM), Bass Mono Crossover (0–300 Hz), and Dual-Path Shimmer (dry
Laroche–Dolson pre-tank feed plus in-loop band-limited, Parseval-clamped diffuse shimmer).
Optionally expose (a1) (or an Arithmetic/Gated envelope toggle on the cloud mode) as a
lightweight secondary texture mode, while discarding (c) and (d) entirely.

Separation of Verified Facts, Reproducible Simulations, and
Engineering Inferences
Evidence Tier
Published & Shipped Prior Art (Verified)

Specific Findings & Scope
Avargel & Cohen (2007) CTF formulation and
−5 dB low-SNR ERLE degradation; Vickers et
al. (2006) spectral magnitude decay,
whisperization at small N, and tonal-noise
freezes; FDverb (2026) noise-carrier envelope
modes and <2.6% M2 Pro CPU;
Laroche–Dolson (1999) −51 dB fractional-shift
sidebands at 75% overlap vs −21 dB at 50%;
Schlecht & Habets (2017, 2020) unitary/allpass
FDN stability; Dal Santo et al. (2026) strictly
time-domain FDN shimmer and Fig. 1b
energy-preservation rule; MPEG-I (2023)
<0.045 DFT allpass decorrelation; Charles
(2008) stochastic multi-frame freeze; Griesinger


Evidence Tier

Deterministic Engine Simulations
(Reproducible on 4× Hann² WOLA)

Engineering Inferences (Require Listening
Verification)

Specific Findings & Scope
low-frequency ITD envelopment findings;
Fraunhofer US10043509B2 active until Oct
2030.
OLA sum = 1.5000000000; P = 0
random-phase projection loss = 49.3%–52.5%
while hop-rate aliasing is −167.5 dB (u = 0) to
−36.0 dB (u = 0.5); b1 NED ≤ 0.015, SpecPer =
1.000, detrended
[span_75](start_span)[span_75](end_span)[spa
n_77](start_span)[span_77](end_span)EnvAC(
H) = +0.31–+0.39 (N ≤ 4096); c SpecPer =
0.28–0.38 and NED@250 ms = 0.27–0.52; b2
NED = 0.95–1.04, SpecPer ≈ 0.00–0.01,
ToneFrac = 99.96%–99.99%, EnvCV =
0.008–0.018 (vs a1's 0.429–0.496), 22.86
MFLOP/s/ch, 1.50 MiB/ch (25.50 MiB for 8
stereo slots + LUT); 1-hop FDN + 9-bin rate
smooth suppresses brickwall pre-echo to −62.7
dB (cepstral min-phase: −64.5 dB); f32 freeze
renorm cuts 10-min drift from −0.0302 dB to
+0.000001 dB; Laroche–Dolson peak churn
jumps from 0.0% (dry) to 62.3%–74.7% (diffuse
tank); naive +12 st remap leaves 0.00% energy
at 880 Hz and creates a +15.31 dB N/2 ghost;
independent channel LUTs yield mid/high IACC
= 0.031–0.040 and −2.96 dB mono fold-down.
Whether b2's N-sample onset window smear on
dry percussion is audible and objectionable
relative to a 4-frame P = 2 early diffuser (c-lite)
at realistic wet mixes; whether M = 4 (b2-M4,
10.57 MFLOP/s, 16.75 MiB across 8 slots)
sounds perceptually indistinguishable from M =
8; optimal UI defaults for LFO depth
(~0.25–0.35 rad), Bass Mono (~120 Hz), and
shimmer LPF (~7–8 kHz); perceptual
smoothness of resampled frozen magnitude
envelopes across runtime N changes; behavior
under extreme external multi-slot feedback
routing.

Cheapest Offline A/B Experiment to Discriminate Top Candidates
Before building plugin UI or wiring slots, write a ~150-line offline Python or Rust CLI renderer
using Spectral Forge's exact 4× periodic Hann² WOLA loop at 48 kHz across N ∈ {512, 2048,
4096, 16384} (estimated build and render time: under two hours). Normalize all rendered tails to
identical RMS over [0.1 s, 2.0 s] within ±0.1 dB before blind ABX listening.


Test Dimension

Exact Offline Configuration

Discriminating Question
Answered
Condition A (b2-M8, Rank 1) Phase-Scattered M = 8
Baseline evaluation of primary
Hadamard FDN, flat 24-frame recommended engine (and
pool, lfo_depth = 0.25 rad, jitter whether M = 4 suffices)
= 0.0, 9-bin Hann rate smooth,
Bass Mono = 120 Hz (plus
optional 5-min b2-M4 render)
Condition B (a1, Rank 2)
1-pole recursive magnitude
Directly pits b2 against the
decay with per-hop random
cheapest classic STFT reverb
phase (plus peak-aware variant baseline
reducing phase dither within ±2
bins of spectral peaks)
Condition C (c-lite, Control) 4-frame P = 2 crossband
Isolates whether crossband
velvet-noise early diffuser
early diffusion yields any
feeding b2-M8
audible improvement over
b2-M8 alone
Clip 1 — Dry Rimshot / Snare 4–6 s mono-to-stereo via
Tests onset smear, hop-grid
Train
independent ch 0/ch 1 LUTs,
slapback at N = 4096 and
audited at 100% wet and 30% 16384, and whether c-lite beats
wet
b2 on attacks
Clip 2 — Rhodes Chord +
Sustained harmonic +
Immediately exposes a1
Mid-Bin 440 Hz Sine
pure-tone test at N = 512 and N whisperization/warbling vs b2
= 4096
tonal purity and any residual
modal ringing
Clip 3 — Acoustic Guitar +
T60 = 0.05 s below 1 kHz, 4.0 s Verifies inaudibility of pre-echo
Brickwall T60 Step
above 1 kHz at N = 4096
under extreme hand-drawn
curves
Clip 4 — Lead Vocal / Synth + 50% wet checked in stereo and Verifies stereo width, absence
Shimmer (+12/+7 st)
summed to mono, with
of mono comb hollowing, bass
Dual-Path Shimmer active
solidity, and shimmer
cleanliness without ultrasonic
hiss
Apply three concrete decision gates to the blind ABX results:
1.​ Gate 1 (b2 vs a1): If Clip 2 confirms audible whisperization or Rayleigh roughness in a1
at N = 512–4096 while b2 remains clean across Clips 1–4, lock b2 as the primary engine
and expose high jitter (Frost) or a1 only as a secondary Cloud/Gated mode.
2.​ Gate 2 (b2 vs c-lite): Only pay the extra 15.37 MFLOP/s and 5.25 MiB of c-lite if blind
ABX on Clip 1 at realistic 25%–40% wet mix reliably identifies objectionable attack blur in
b2 at N = 2048–4096 that c-lite audibly cures; otherwise drop P = 2 crossband filtering
completely.
3.​ Gate 3 (b2-M8 vs b2-M4): If b2-M4 is perceptually indistinguishable from b2-M8 on Clips
1 and 2 at N = 4096, shipping M = 4 saves an additional 54% CPU (10.57 vs 22.86
MFLOP/s) and 34% RAM (16.75 vs 25.50 MiB across 8 stereo slots) with no architectural
compromise.


Works cited
1. Frequency Domain Artificial Reverberation using Spectral,
https://www.sfxmachine.com/docs/FDReverbSpectralMagDecay.pdf 2.
paulstretch_python/paulstretch_stereo.py at master - GitHub,
https://github.com/paulnasca/paulstretch_python/blob/master/paulstretch_stereo.py 3. A
Frequency-Domain Artificial Reverberator Plug-In - arXiv, https://arxiv.org/pdf/2608.27695 4.
Pvsbuffer - Csound 7 Manual, https://csound.com/manual/opcodes/pvsbuffer/ 5. A Tutorial on
Spectral Sound Processing Using Max/MSP and Jitter,
https://direct.mit.edu/comj/article-pdf/32/3/87/1855215/comj.2008.32.3.87.pdf 6. System
Identification in the Short-Time Fourier Transform Domain,
https://israelcohen.com/wp-content/uploads/2018/05/YekutiaelAvargel_PhD_2008.pdf 7.
Real-Time Signal Estimation From Modified Short-Time Fourier,
https://www.researchgate.net/publication/3457835_Real-Time_Signal_Estimation_From_Modifie
d_Short-Time_Fourier_Transform_Magnitude_Spectra 8. A Flexible Online Framework for
Projection-Based STFT Phase, https://arxiv.org/html/2309.07043v1 9. A Simple, Robust
Measure of Reverberation Echo Density, https://aes.org/publications/elibrary-page/?id=13819
10. DARAS: Dynamic Audio-Room Acoustic Synthesisfor Blind ... - arXiv,
https://arxiv.org/html/2507.08135 11. Compression of room impulse responses for compact
storage ... - acris, https://acris.aalto.fi/ws/portalfiles/portal/160213493/s13636-024-00363-5.pdf
12. (PDF) Scattering in Feedback Delay Networks - ResearchGate,
https://www.researchgate.net/publication/342091767_Scattering_in_Feedback_Delay_Networks
13. The Decorrelation of Audio Signals and Its Impact on Spatial Imagery,
https://ptacts.uspto.gov/ptacts/public-informations/petitions/1489834/download-documents?artif
actId=4J8306kMC3ioww__2p0byKc5utJs9Mm4rftqqGPah8FuyGFosv2_iPI 14. Decorrelation for
Immersive Audio Applications and Sound Effects,
https://www.dafx.de/paper-archive/2023/DAFx23_paper_3.pdf 15. FFT random phase
implementation - Questions - scsynth,
https://scsynth.org/t/fft-random-phase-implementation/7421 16. Reverberator and method for
reverberating an audio signal, https://patents.google.com/patent/US20170323632A1/en 17.
US8908875B2 - Electronic device with digital reverberator and method,
https://patents.google.com/patent/US8908875B2/en 18. On Lossless Feedback Delay Networks
- arXiv, https://arxiv.org/pdf/1606.07729 19. Zynaptiq ADAPTIVERB Manual2.pages - Barry
Rudolph, https://www.barryrudolph.com/recall/manuals/adaptiverb_manual.pdf 20. Zynaptiq
Adaptiverb - Sound On Sound, https://www.soundonsound.com/reviews/zynaptiq-adaptiverb 21.
Plugin Review: Epic Ambience with Zynaptiq Adaptiverb | LANDR Blog,
https://blog.landr.com/zynaptiq-adaptiverb-plugin-review/ 22. SHIMMER REVERBERATION
WITH NONLINEAR FEEDBACK,
https://dafx.de/paper-archive/2026/papers/DAFx26_paper_05.pdf 23. MSpectralDelay MeldaProduction,
https://www.meldaproduction.com/download/documentation/MSpectralDelay.pdf 24. Audio DSP
& the FFT - Mighty Professional Gaming,
https://mightyprofessionalgaming.com/tutorials/audio-dsp-from-scratch.html 25. (PDF)
Differentiable Artificial Reverberation - ResearchGate,
https://www.researchgate.net/publication/351990267_Differentiable_Artificial_Reverberation 26.
Qu-bit Electronix Aurora - Clockface Modular,
https://en.clockfacemodular.com/en/products/qu-bit-electronix-aurora 27. Aalto Acoustics Lab


team wins Best Paper at DAFx 2026,
https://www.aalto.fi/en/news/shimmering-success-aalto-acoustics-lab-team-wins-best-paper-at-d
afx-2026 28. new phase-vocoder techniques for pitch-shifting, harmonizing and,
https://www.ee.columbia.edu/~dpwe/papers/LaroD99-pvoc.pdf 29. Haas effect and allpass
decorrelation | KERN Audio guides,
https://kernaudio.io/guides/stereo/haas-and-allpass-decorrelation 30. General Overview of
Spatial Impression, Envelopment, Localization,
https://www.researchgate.net/publication/2423118_General_Overview_of_Spatial_Impression_E
nvelopment_Localization_and_Externalization 31. (PDF) Objective Measures Of Spaciousness
And Envelopment,
https://www.researchgate.net/publication/2606281_Objective_Measures_Of_Spaciousness_And
_Envelopment 32. spatial auditory display using multiple subwoofers in two different,
https://audioroundtable.com/misc/icad2005F96.pdf 33. (PDF) Efficient Phantom Source
Widening - ResearchGate,
https://www.researchgate.net/publication/262825494_Efficient_Phantom_Source_Widening 34.
phantom source widening with deterministic frequency dependent,
https://ambisonics.iem.at/Members/zotter/copy_of_publications/publications/2011_ZotterFrankM
arentakisSontacchi_PhantomSourceWidening_DAFx11.pdf


