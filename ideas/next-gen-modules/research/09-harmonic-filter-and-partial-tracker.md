<!-- Imported research report. Text extracted automatically from the original file; tables are flattened one cell per line and equation images are missing. -->

**Source file:** `Harmonic Filter and Partial Tracker.docx` (external deep-research agent, kept outside the repo)  
**Brief:** `briefs/2026-11-21-03-harmonic-module-and-tracker-prior-art-brief.md`  
**Imported:** 2026-11-22  
**Status:** CURRENT — prior art, artefacts and test battery for the tracker and Harmonic module.  
**Digest:** `12-digest-2026-11.md`

---

# Harmonic Contour Filtering and Causal Partial Tracking: Prior Art, Artefacts, and Evaluation for Spectral Forge
Building Spectral Forge's Harmonic module and causal partial tracker inside a zero-extra-latency, 4× overlap periodic Hann² WOLA engine (N ∈ {512, 1024, 2048, 4096, 8192, 16384}, H = N/4, zero audio-thread allocation) runs directly into four recurring failure modes documented across commercial tools and academic prototypes: sub-octave bass leakage, "watery" musical noise, high-harmonic vibrato breakage, and circular-convolution time-aliasing1. Among shipped tools, real-time polyphonic pitch-selective filtering (Zynaptiq PITCHMAP) requires 4096 samples of latency and still trades transient accuracy against pitch stability, whereas monophonic harmonic EQs (Bitwig Harmonic Split, MeldaProduction MCharacter, Sound Radix SurferEQ) sidestep polyphonic octave ambiguity by tracking only a single fundamental7.
Three engineering verdicts shape the implementation. First, no 2018–2026 neural polyphonic pitch model meets a 50–100 µs/hop single-core CPU budget inside an STFT-only slot: the latest strictly causal multi-pitch neural benchmark (JIT-MPE, Oct 2026, 86K parameters) peaks at 4.15 ms per frame on one CPU thread, and the ultra-lightweight Harmonica nano model (Sept 2026, 26.3K parameters) depends on a separate 16 kHz Constant-Q Transform (CQT) frontend with multi-frame convolutions11. Reusing Spectral Forge's existing instantaneous-frequency (IF) peaks and real cepstrum in a Combined Frequency and Periodicity (CFP) plus odd-to-even (o2e) harmonic-summation estimator suppresses sub-octave ghosts well inside the 50–100 µs ceiling1. Second, for causal partial tracking (≤ 256 tracks), pairing Neri & Depalle's (DAFx 2018) midpoint-extrapolated Hungarian cost matrix with Csound partials-style missing-frame coasting and frequency-proportional gates prevents crossing swaps and vibrato fragmentation17. Third, locking each peak's soft mask gain uniformly across its existing Voronoi skirt while enforcing a minimum lobe width at or above the 4-bin Hann mainlobe curbs STFT phase inconsistency and circular time-aliasing without adding latency1.
Throughout this brief, verified facts (from peer-reviewed papers, patents, official manuals, and repositories) are separated explicitly from engineering inference, and commercial plugin behaviours known only from vendor marketing or user forums are labeled accordingly.
## 1. Shipped Prior Art for Harmonic and Tonal Spectral Filtering
No commercial plugin combines zero-extra-latency modular STFT routing with polyphonic continuous-salience harmonic masking, but ten shipped tools clarify practical latency expectations, UI guardrails, user-reported artefacts, and patent boundaries.
### Ranked Prior Art
Zynaptiq PITCHMAP (Quick Start Manual; KVR Developer Thread; FAQ) — What to take from it: Pair pitch-selective Mute/Solo masks with an explicit unpitched/transient bypass path and an adjustable A4 tuning reference to curb pitch jumping on slightly detuned sources10.
Bitwig Studio Harmonic Split (Spectral Suite) (User Guide; Learning Overview; r/Bitwig Latency Thread) — What to take from it: Expose interactive Low-Cut and High-Cut fundamental tracking bounds plus an amplitude Detection Threshold that routes low-level frames cleanly to a non-harmonic residual path7.
Eventide SplitEQ (Product Page; Patent US10430154B2; Reddit User Thread) — What to take from it: Protect transient attacks from pre-echo under aggressive harmonic masking, while avoiding Eventide's patented normalized-subband-peak plus temporal-centroid gate25.
iZotope RX (Spectral De-noise, De-hum, Deconstruct) (Product Overview; Third-Party RX Manual Walkthrough; RX 12 Retailer Spec) — What to take from it: Treat tonal and broadband noise separately, expose a dedicated musical-noise smoothing control, and bound high-frequency harmonic boosts so background hiss does not pump with the signal3.
Sound Radix SurferEQ (v1/v2) (Retailer Product Spec; EQ Overview Blog) — What to take from it: Pair harmonic-series EQ curves with automatic gain compensation plus Pitch Threshold and Pitch Tolerance controls so percussive bleed does not hijack pitch tracking9.
MeldaProduction MCharacter (Official Manual) — What to take from it: Visually anchor power-of-two octave harmonics in the UI and separate gain-shaping of existing partials from additive synthesis of missing harmonics8.
Celemony Melodyne 5 (DNA + Sound Editor) (Reference Manual; Quick Start / ARA Guide; Patent CA2790650A1 citing EP2099024) — What to take from it: Because even an offline polyphonic editor misclassifies prominent overtones as separate notes and faces doubled-octave ambiguity, a causal live harmonic filter should use soft, forgiving masks rather than brittle discrete-note gates29.
Sonible entropy:EQ+ (Product Page; Retailer Spec; Reddit Latency Report) — What to take from it: Commercial linear-phase harmonic/inharmonic separation carries roughly 40–50 ms of latency in user reports, placing Spectral Forge's N = 2048–4096 WOLA latency (~43–85 ms at 48 kHz) squarely within studio norms1.
Zynaptiq UNFILTER (Official Manual; Vendor Overview; Reddit Discussion) — What to take from it: Cap maximum spectral boost near the noise floor so adaptive contour shaping does not exhume low-level hiss on absent overtones33.
Kilohearts Resonator (and Phase Plant Poly Lanes) (Retailer Product Spec; Changelog; Review) — What to take from it: MIDI-keyed comb resonators validate the musical utility of Spectral Forge's Keyboard mode, while implementing the comb as a bounded STFT gain mask avoids the resonant blow-up and metallic feedback ring of IIR combs35.
### Commercial Comparison Matrix
Tool
Paradigm & Harmonic Capability
Polyphonic?
Latency (Verified / Reported)
Known Artefacts & Operational Limits
Evidence Tier
Zynaptiq PITCHMAP
Real-time pitch mapping, tuning, and pitch-indexed Mute/Solo filtering (MAP engine)23
Yes (full mixes & chords)23
4096 samples (confirmed by Zynaptiq developer on KVR); recommends host I/O buffer ≥ 102410
Pitch jumping if A4 reference mismatches; very short pitched sounds misclassified as drums/noise under STRICT; synthetic coloration via Electrify/Purify10
Official manual + developer forum post
Bitwig Harmonic Split
Tracks incoming fundamental and splits harmonics across Channels A/B + Nonharmonics7
No (single fundamental)7
High latency widely criticized by users for live performance; exact sample count not verified in docs41
Narrower Channel A patterns advised to avoid "getting into trouble" under extreme FX; detailed artefact profile not documented in retrieved sources7
Official user guide + Reddit user forum
Eventide SplitEQ
Pure-DSP tonal vs. transient separation (Structural Split) feeding dual 8-band parametric EQs25
Yes (tonal/transient, not pitch-indexed)25
3592 samples (reported in Reddit user thread; undisputed by Eventide rep replying in thread)42
Natural at moderate settings; users report audible artefacts when pushed toward surgical transient isolation42
Vendor marketing + Patent US10430154B2 + Reddit forum
Sonible entropy:EQ+
Linear-phase 8-band EQ adjusting harmonic vs. inharmonic energy per band32
Yes (harmonic/inharmonic, not pitch-indexed)43
~40–50 ms (Reddit user estimate; official sample count not retrieved)31
Requires fixed-size host buffers in FL Studio to avoid freezes/lagging GUI; detailed sonic artefacts not verified45
Vendor marketing + retailer spec + support KB / forum
iZotope RX (De-hum / Spectral De-noise)
Static 16-harmonic or Dynamic 1024-notch De-hum; tonal/broadband Spectral De-noise with MNS3
Yes (complex mixtures)27
Small latency in Simple per-bin mode; higher latency in Advanced/Extreme joint T-F modes (exact samples not verified)3
"Watery" musical-noise ripples if per-bin gating is under-smoothed; high Harmonic Enhancement modulates HF noise with the signal3
Vendor product docs + third-party manual walkthrough
Sound Radix SurferEQ
Pitch-tracking 7-band time-domain EQ + 8 Harmonic Filter curves + MIDI & sidechain9
No (monophonic pitch tracking)9
Marketed as "low latency" / minimal group delay; exact samples not verified9
Requires tuning Pitch Threshold and Pitch Tolerance to avoid false triggers on percussive or background noise9
Retailer/vendor marketing + trade press
MeldaProduction MCharacter
Direct gain control over first 32 harmonics + additive harmonic/octave synthesis8
No (monophonic only)8
User-adjustable latency/detail control (exact sample range not printed in retrieved manual excerpts)8
Official manual cautions that higher latency/detail does not always improve sound quality, and wide stereo (> 66%) risks phase-coherence problems8
Official manual
Celemony Melodyne 5 (DNA)
Polyphonic note decomposition + Sound Editor overtone shaping29
Yes29
Offline / ARA (non-real-time analysis; first insert slot)49
Prominent overtones misidentified as separate notes; doubled-octave ambiguity; technical analyses note hollow/phasey artefacts on breath or distortion29
Official manual + patent prior-art refs + technical blog/SE
Zynaptiq UNFILTER
Adaptive tonal contour linearization / resonance & comb-filter removal33
Yes (source-agnostic)51
Recommends host I/O buffer ≥ 1024; exact plugin latency not verified53
Forum users note finicky results on unwieldy material and potential noise-floor exposure when recovering steep roll-offs34
Official manual + FAQ + Reddit forum
Kilohearts Resonator
Resonant sustaining filter/comb snapin; MIDI keytrackable (polyphonic only inside Phase Plant poly lanes)35
Host-dependent (mono standalone, poly in Phase Plant)35
Time-domain filter (low/zero latency; exact samples not verified)35
Review notes basic comb filter peak count/strength is fixed; metallic ringing at high resonance (inference)37
Vendor changelog + retailer spec + review
### Patent Safety Check for Spectral Forge
Consistent with Spectral Forge's patent-safe design mandate1, five commercial patent families verified in the patent record mark technical boundaries to respect (note: technical prior-art mapping only, not formal legal counsel). Oeksound Oy holds granted US10587238 (Mar 2020: computing a magnitude spectrum, generating a spectral outline indicating peaks, and deriving a suppression filter55), granted US12682914B2 (Jul 14, 2026: splitting an incoming block into ≥ 2 sub-bands, subsampling at least one sub-band, and running FFT resonance analysis per sub-band55), and published application US20260057866 (Feb 26, 2026: combining a shape-dependent magnitude response—smoothing, weighting, and detrending—with a level-dependent response and convolving the input55). Spectral Forge's single-rate WOLA harmonic-series salience mask avoids sub-band subsampling, spectral-outline detrending, and impulse-response convolution.
Four additional vendor boundaries warrant the same discipline. Eventide Inc. holds US10430154B2, which gates tonal/transient spectral peaks jointly by (1) magnitude normalized by a smoothed sub-band kernel and (2) the frame's temporal centroid exceeding a threshold to suppress pre-echo26; if Spectral Forge adds transient protection, use standard spectral-flux onset damping or a depth floor rather than a frame-temporal-centroid peak gate. Zynaptiq GmbH holds US11079418 (Aug 2021), claiming cross-frequency phase coupling between adjacent bins to form sample-accurate time-frequency matrices57; standard phase-difference IF and Laroche–Dolson Voronoi skirts stay cleanly outside this claim1. Celemony Software GmbH's note-based polyphonic separation (DNA) is linked to patent application EP2099024 (cited in CA2790650A1 and discussed as prior art in US8022286B258), and Soundtheory Ltd holds US10142760B1 / US11373665B2 on adaptive frequency-response equalization60. Grounding Spectral Forge's Harmonic module strictly in pre-2015 academic primitives—Klapuri (2003/2006) and Salamon–Gómez (2012) harmonic summation, CFP periodicity gating, and Ephraim–Malah / Cohen (2004) gain smoothing—keeps the DSP anchored in established public prior art2.
## 2. Continuous Pitch-Salience Masks: Failure Modes and Smoothing Schemes
A notable gap in the published literature is that audio-DSP and MIR papers almost never feed a raw, unthresholded polyphonic pitch-salience vector directly into a real-time musical EQ mask. Published systems instead split into (1) model-mediated soft harmonic masks—such as NMF partial co-factorization applying a Gaussian soft mask around detected f0 and harmonics65 or source-filter SIMM combining sparse pitch activations with harmonic summation4—and (2) continuous tonalness or statistical speech-enhancement gain masks64. Comparative studies explain why: even on purely monophonic signals, raw harmonic summation produces dense, smeared salience surfaces riddled with sub-harmonic ridges4.
### Ranked Prior Art
Combined Frequency and Periodicity (CFP) (ISMIR 2019 Adoption; arXiv:1804.09202 Formulation) — What to take from it: Combine a frequency-domain representation (peaking at f0 and harmonics nf0) with a cepstral/time-lag periodicity representation (peaking at f0 and sub-harmonics f0/n) so their product suppresses both harmonic and sub-harmonic ghosts prior to masking15.
Israel Cohen — Causal Recursive A Priori SNR Estimator (ICASSP 2004) (Paper PDF) — What to take from it: Replace a fixed smoothing coefficient with an adaptive, signal-dependent factor (stronger temporal smoothing during low-energy/noise frames to kill musical noise, weaker smoothing when signal energy rises to avoid onset and chord-change lag) plus a lower floor ξ_min ≈ −25 dB64.
Harmonic Feature Scoring for Pitch Candidates (PMC6786892) (Open-Access Article) — What to take from it: Score pitch candidates with an odd-to-even harmonic energy ratio (o2e) and harmonic frequency deviation (hd) to suppress half-pitch (f0/2) sub-octave errors continuously without hard note thresholding14.
Salamon & Gómez (TASLP 2012) & Bosch & Gómez — Harmonic Summation vs. Source-Filter Salience (TASLP 2012 PDF; SMC Postprint; Source-Filter Comparison) — What to take from it: Build harmonic summation from IF-refined sinusoidal peaks mapped onto a cent-spaced grid (e.g., 600 bins at 10 cents/bin over 55 Hz–1.76 kHz) with exponentially decaying weights, recognizing that raw HS is smoother than NMF/SIMM but far more prone to octave ghosts4.
Kraft et al. (2013) — The Tonalness Spectrum (Paper PDF) & ISMIR 2014 Soft Harmonic Masking (Paper PDF) — What to take from it: Use continuous tonal-likelihood weighting with an amplitude threshold and Gaussian harmonic lobes rather than binary masks to preserve natural timbre and avoid gating artefacts65.
Pitch Salience from Harmonic Frequency Deviations (2014) (ResearchGate Record) — What to take from it: Because a harmonic's wrapped cent deviation from equal temperament depends only on harmonic index h and not on spectral magnitude, correlating observed IF-peak deviations helps separate fundamentals from overtones without amplitude bias68.
### Artefact Mechanics and Published Remedies
Failure Mode
Verified Root Cause
Published Mitigation
Engineering Inference for Spectral Forge
Octave ghosts (sub-octave bass leakage)
In harmonic summation, a real tone at f0 matches every even harmonic (2, 4, 6…) of candidate f0/2, generating dense sub-harmonic ridges even on monophonic audio4.
CFP multiplies spectral (f0, nf0) and periodicity (f0, f0/n) views to cancel both ghosts15; o2e ratio penalizes candidates lacking odd-harmonic energy14.
Reuse Spectral Forge's existing cepstrum1 to gate Klapuri harmonic summation via a soft CFP product, multiplied by a continuous o2e weight  so f0/2 ghosts fade smoothly without hard note decisions.
Musical noise ("watery" random chirps)
Independent bin-wise gain fluctuations isolate stochastic noise peaks into narrowband ringing3.
Ephraim–Malah decision-directed smoothing with floor ξ_min ≈ −25 dB64; Cohen (2004) adaptive smoothing64; temporal/spectral mask smoothing3.
Clamp the mask floor strictly to the user's cut depth and smooth the salience vector temporally with Cohen-style adaptive weighting before projecting harmonic lobes onto FFT bins.
Vibrato smearing
Upper harmonic h swings by h times the fundamental's Hz deviation6; narrow fixed-Hz combs slice through moving upper partials.
Gaussian harmonic masks around h·f065; frequency-proportional tolerance Δf = 0.03·f (~quarter-tone)19; cent-spaced salience bins (10 cents/bin)62.
Parameterize projected harmonic lobe width in cents (constant-Q, e.g., ±25–40 cents) with a hard lower floor of ≥ 3–4 FFT bins so low fundamentals do not narrow below the Hann mainlobe and upper partials ride cleanly through vibrato.
Chord-change lag
Heavy fixed temporal smoothing (needed to quiet musical noise in steady sections) smears transitions and dulls new chord onsets64.
Cohen (2004) shows lowering temporal inertia monotonically as instantaneous a posteriori SNR rises preserves onsets while keeping low-SNR frames smooth64.
Use asymmetric salience smoothing driven by positive salience jumps (fast attack ~1–2 hops on chord change, slower release ~4–12 hops on decay), exposed through one user "Smooth / Response" control.
## 3. Lightweight Polyphonic Pitch Salience (2018–2026) Under a 50–100 µs Budget
At 48 kHz and N = 4096, Spectral Forge's hop is H = 1024 samples (21.33 ms). Fitting inside 50–100 µs per hop on one CPU core demands 0.23%–0.47% CPU utilization—equivalent to 213×–427× real-time unbatched, worst-case single-frame CPU execution with zero heap allocation and STFT-only input1. Evaluating 2018–2026 algorithms against that envelope yields a decisive conclusion: classical IF-peak DSP upgrades remain the only architecture that fits all constraints today, though a September 2026 neural architecture (Harmonica) establishes the cleanest blueprint if a tiny STFT-native model is ever trained later.
### Ranked Prior Art
Harmonica (nano, 26.3K params, Sept 2026) (arXiv:2609.04640 HTML; PDF) — What to take from it: Multi-depth harmonic convolution (7 harmonics + 7 subharmonics, 28.5% fewer parameters than HD-Conv) jumps +14.6 percentage points in dev-set Frame F1 over Basic Pitch at 26.3K parameters and runs at 1,622.5× RT in its benchmark suite, proving multi-depth harmonic conv is the strongest lightweight neural inductive bias—even though its 16 kHz CQT + 5×5 ResNet + FGLSTM stack cannot drop directly into an STFT-only zero-latency slot11.
CFP + Band-Limited Sparse-Peak Harmonic Summation (ISMIR 2019 Paper; 2018 Real-Time Polyphonic Peak Reduction) — What to take from it: Band-limiting candidates (60 Hz–16 kHz), summing only over IF-refined peaks, and gating with Spectral Forge's existing cepstrum fits comfortably inside tens of microseconds with zero allocation1.
JIT-MPE (Oct 2026 — indexed via ResearchGate citations)12 — What to take from it: The late-2026 benchmark for strictly causal polyphonic neural MPE (86K parameters for mixed ensembles) records a slowest measured frame of 4.15 ms on one CPU thread, roughly 40×–80× slower than Spectral Forge's 50–100 µs hop budget (note: direct paper PDF URL was not retrieved; figures come from indexed abstract text)13.
Basic Pitch (Bittner et al., ICASSP 2022) (ResearchGate Record; Benchmarked in arXiv:2609.04640) — What to take from it: At 16.8K parameters with CQT harmonic stacking, it reaches 392.7× RT in the Harmonica benchmark, but its CQT frontend, temporal receptive field, and weaker dense-mix accuracy (0.502 Slakh-stem Frame F1) make it superseded by Harmonica and unsuitable for zero-extra-latency STFT slots69.
PESTO v2 (Riou et al., ISMIR 2023 / extended Aug 2025) (arXiv:2508.01488 PDF; GitHub; Summary) — What to take from it: Demonstrates causal cached-convolution Variable-Q Transform (VQT) streaming (< 10 ms latency, 130K parameters, Toeplitz transposition-equivariant layer, CPU RTF 0.0354  354 µs per 10 ms hop in the paper, or ~830 µs per 10 ms hop at the GitHub README's ~12× RT PyTorch benchmark on an Intel i7-1185G7), but is monophonic only and exceeds the 50–100 µs ceiling72.
Robust Sigmoid-Weighted Harmonic Summation (arXiv:2509.16480, Sept 2025) (HTML; PDF) — What to take from it: Although built for monophonic speech, its adaptive sigmoid normalization (centered on the local mean and scaled by spread) before harmonic summation is a cheap, allocation-free way to reject noise-floor salience in reverberant mixes75.
### Why Classical DSP Wins the 50–100 µs STFT Slot (Facts vs. Inference)
Headline xRT benchmarks such as Harmonica nano's 1,622.5× or Basic Pitch's 392.7× reflect offline file throughput over a 16 kHz CQT frontend (3 bins/semitone, 32 ms frame step) with 2D temporal convolutions (5×5 ResNet blocks + FGLSTM)11, and the retrieved Harmonica excerpts do not establish unbatched single-thread CPU worst-case latency. By contrast, verified single-thread real-time benchmarks—JIT-MPE at ≤ 4.15 ms slowest frame (causal, polyphonic) and PESTO v2 at 0.0354 CPU RTF (causal, monophonic)—sit well above Spectral Forge's 50–100 µs target13. Even fast streaming Rust CQT crates such as cqt-rs (whose README reports 9.3 µs/frame streaming77) require time-domain audio samples that Spectral Forge's spectral slots never receive1.
Engineering inference: To stay well inside 50–100 µs/hop at N = 4096, build the Harmonic salience estimator directly on Spectral Forge's already-computed STFT magnitudes, IF-refined peaks, and cepstrum1. Summing only over the top K ≤ 128 IF-refined peaks across 10–16 sub-harmonics into a preallocated 300–480-bin cent grid (~55 Hz–1.76 kHz62) requires only ~1,300–2,000 multiply-adds per hop—roughly 15–30 µs in SIMD-friendly Rust with zero allocation. Multiplying that salience vector by linearly interpolated lags from the existing real cepstrum (CFP) plus the o2e odd/even ratio suppresses sub-octave ghosts for ~5–10 µs more1. If a neural salience upgrade is ever explored later, borrowing Harmonica's multi-depth harmonic convolution11 as a strictly causal, frame-independent 1D frequency CNN (~10K–20K FP32 weights on log-resampled STFT bins) is the only plausible neural route, though no pretrained STFT-only checkpoint exists today.
## 4. Open-Source Causal Partial Trackers and Failure Modes
Most classic sinusoidal-modeling suites are offline tools built around file-level editing, non-causal interpolation, and SDIF export78. Only a small subset implement strictly causal frame-by-frame tracking directly instructive for Spectral Forge's ≤ 256-track audio-thread engine.
### Ranked Prior Art
Neri & Depalle — Fast Partial Tracking through Linear Programming (DAFx 2018) (Paper; DAFx 2020/21 Reference) — What to take from it: Estimate local short-term frequency and amplitude slopes per peak, score continuity at the midpoint between frames k − 1 and k, and include explicit spurious-peak (birth/death) assignments inside the Hungarian matrix17.
Csound partials Opcode / fsig Streaming Framework (Victor Lazzarini) (DAFx 2006 Paper PDF; Csound Analysis Manual) — What to take from it: Clean, strictly causal streaming architecture converting (amp, freq, phase) phase-vocoder frames directly into partial tracks governed by three minimal controls: amplitude threshold, minimum track length, and maximum missing-frame gap18.
Adaptive Prediction-Based RLS Lattice Tracking (SCITEPRESS 2008, extending Nunes et al. 2007) (Paper PDF) & Lagrange, Marchand & Rault (ICASSP 2005) (Paper PDF) — What to take from it: Use a frequency-proportional gate (Δf = 0.03·f, ~quarter-tone) plus a vanishing/coasting state (S hops before track termination) so partials survive brief destructive interference at crossings without swapping19.
SMS-tools (MTG/sms-tools, AGPL-3.0) & libsms (UPF Page; Licence noted in sound-to-serum) — What to take from it: Study (do not copy, due to AGPL-3.0) its parabolic peak refinement and stochastic residual model, and treat its nearest-frequency McAulay–Quatieri (MQ) matcher as the baseline failure mode for crossings and deep vibrato6.
ATS (Juan Pampin) (Perceptual Evaluation Reference; Maynooth Thesis Review; Csound atsa Docs) — What to take from it: Run psychoacoustic masking-threshold peak rejection before partial matching to prune inaudible noise peaks and shrink the bipartite assignment graph84.
Loris (Fitz & Haken, GNU GPL) (Sound Morphing Paper PDF; ICMC Comparison) — What to take from it: Study (do not copy, due to GPL) its "bandwidth-enhanced" sine-plus-noise partial model: carrying a continuous noisiness/stability weight per track stops downstream sympathetic resonators from ringing on noisy pseudo-peaks86.
Rust Audio Crates: cathar, flucoma-rs, and sdif (cathar; flucoma-rs; sdif) — What to take from it: Read cathar's pure-Rust sms module for realfft peak-picking ergonomics, use flucoma-rs (SineExtraction) only as an offline C++ comparison baseline, and use sdif (1TRC) to export Spectral Forge tracks for visual inspection during debugging88.
SPEAR (Michael Klingbeil — Closed-Source Freeware) (Downloads & Dissertation; Dissertation PDF) — What to take from it: Confirm SPEAR is closed-source binary freeware (not open source), while consulting Klingbeil's D.M.A. dissertation for crossing-partial and threshold design notes78.
Coverage note on SuperCollider: No primary source documenting SuperCollider's streaming partial-tracking UGens (e.g., TPV / SMS extensions) was verified in the available material; check sc3-plugins directly before citing their assignment strategies.
### Partial Tracker Comparison Matrix
Codebase / Paper
Licence (Verified Status)
Strictly Causal?
Assignment Strategy
Known Failure Modes
Neri & Depalle (DAFx 2018)
Paper algorithm (no code licence verified)17
Yes (frame k − 1 → k)17
Non-stationary AM-FM midpoint cost + Hungarian with spurious-peak birth/death option17
Sensitive to spurious-assignment preference parameter; O(M³) worst-case cost unless decomposed into connected components (inference)17
Csound partials
Csound upstream (licence not printed in retrieved PDF; verify LGPL upstream)
Yes (streaming fsig)18
Local frame-to-frame peak matching with amplitude gate + max missing-frame gap18
Classic MQ-lineage track swaps at crossings and breakage under rapid FM/vibrato (inference from MQ lineage)6
SMS-tools (MTG/sms-tools)
AGPL-3.0 (cited via third-party repo; verify upstream)83
Core loop frame-wise; suite is offline80
McAulay–Quatieri nearest-frequency matching83
Severe high-harmonic vibrato breakage, crossing swaps, and noise chatter6
Loris (Fitz & Haken)
GNU GPL (verified)87
No (offline reassigned analysis + distillation)79
Reassigned time-frequency peaks + bandwidth-enhanced (sine+noise) partials86
Degrades when forcing stable partials onto fast transients or dense inharmonic attacks87
ATS (Pampin)
Open source (licence not printed in retrieved sources; verify upstream)
No (offline atsa utility)81
Psychoacoustic masking-filtered peak tracking + Bark residual84
Offline-only; not directly usable for zero-lookahead streaming81
SPEAR (Klingbeil)
Closed-source freeware (verified)78
No (offline editor)78
MQ-based sinusoidal partial analysis78
Sensitive to minimum amplitude threshold in dense polyphonic passages with many simultaneous partials94
cathar (Rust)
Pure Rust repo (verify licence in repo)89
No (offline &[f32] buffer processing)89
Parabolic peak picking + naive nearest-frequency tracking89
Same crossing-swap and high-harmonic vibrato limits as naive MQ6
flucoma-rs (Rust/C++)
Wrapper over flucoma-core (verify licence in repo)88
Offline CLI (SineExtraction); C++17/Eigen backend88
Partial-tracking sinusoidal/residual decomposition88
C++17/Eigen dependency; unsuitable for zero-alloc pure-Rust audio thread1
### Hardening Spectral Forge's 2-State Kalman + Connected-Component Hungarian Tracker
Synthesizing the failure modes in6 onto Spectral Forge's planned tracker points to three concrete safeguards (engineering inference). First, to stop crossing track swaps, mainlobe interference briefly merges two crossing partials into one distorted peak for 1–3 hops; letting unmatched tracks enter a coasting state (propagating the 2-state Kalman (f, df/dt) prediction for 2–3 hops with decaying confidence, as in Csound partials and the 2008 RLS lattice tracker18) while including Neri & Depalle's amplitude-continuity term in the Hungarian cost17 allows both tracks to reconnect cleanly past the intersection. Second, to prevent high-harmonic vibrato breakage, because harmonic h swings by h times the fundamental's Hz deviation6, replace any fixed-Hz matching gate with a relative/log-frequency gate (Δf / f ≤ 0.03, ~50 cents19) and scale Kalman process noise proportionally to f². Third, to eliminate birth/death chatter, run Bark-masking pruning before graph construction (ATS principle84), enforce dual-threshold hysteresis (stricter dB-above-masking threshold to birth than to continue), and fade newborn tracks in over 1–2 hops for downstream additive or sympathetic consumers.
## 5. Evaluation: Automated Rust Test Battery and Listening Checklist
Full-reference perceptual audio metrics are heavily domain-dependent: Torcoli, Kastner & Herre (2021) demonstrated that PEAQ, ViSQOL, and PEMO-Q lose predictive reliability outside their calibrated speech/codec domains95. Spectral Forge should therefore avoid using ViSQOL or PEAQ as pass/fail oracles for creative harmonic shaping, and instead pair deterministic, pure-Rust DSP metrics in cargo test—spectral kurtosis ratio (musical noise), conditional tracking error (track swaps), Reconstruction SNR (R-SNR), STFT consistency, and Multi-Resolution STFT Loss (MSS)—with a 5-minute critical listening checklist.
### Ranked Prior Art
Torcoli, Kastner & Herre (2021) — Objective Measures of Perceptual Audio Quality Reviewed (arXiv:2110.11438 PDF; ResearchGate; Fraunhofer Publica) — What to take from it: Track LKR-PI / spectral kurtosis ratio (Torcoli, building on Uemura, Takahashi et al.) to quantify musical noise directly in CI tests, reserving PEAQ/ViSQOL/PEMO-Q only for neutral/transparency sanity checks95.
Improved Partial Tracking Paper (Conditional Error Rate) (ResearchGate) & Lagrange, Marchand & Rault (ICASSP 2005) (PDF) — What to take from it: Count track swaps and fragmentations against synthetic ground-truth trajectories using crossing chirps (e.g., a 200 Hz–4 kHz linear chirp crossing a steady 440 Hz tone) and deep-FM high harmonics6.
Neri & Depalle (DAFx 2018) (Paper; Figure 11 Caption) & DAFx 2008 HMM Partial Tracking (PDF) — What to take from it: Measure R-SNR (15 dB benchmark reported on dense polyphonic audio at 44.1 kHz) and stress-test crossing linear chirps and crossing FM signals in white Gaussian noise down to 2 dB SNR98.
Vincent (2012) — SAR/SIR & STFT Consistency (ESI Slides PDF) & Multi-Resolution STFT Loss (MSS) (arXiv:2512.16318; Aalto FDN Paper) — What to take from it: Compute STFT consistency error (), SAR/SIR on synthetic tone+noise mixtures, and MSS (spectral convergence + log-magnitude L1 across N ∈ {512, 1024, 2048, 4096} at 75% overlap Hann) to detect coloration and onset smearing automatically5.
### Automatable Rust Unit-Test Battery (cargo test)
The seven pure-Rust tests below run deterministically without external binaries or audio files directly over Spectral Forge's hop loop (test suite assembled from verified metrics in5; numeric thresholds are engineering starting points to calibrate against your first baseline):
Test Case
Synthetic Stimulus
Automated Metric
Target / Regression Guard
1. Crossing Partials (Tracker)
Steady 440 Hz harmonic stack (5 partials) + constant-amplitude linear chirp 200 Hz → 4 kHz82
Conditional track-swap count & fragmentation count against ground truth6
0 swaps on clean crossing; ≤ 1 fragment per crossing at 10 dB WGN99
2. High-Harmonic Vibrato (Tracker)
10-harmonic sawtooth at f0 = 220 Hz with ±50 cent, 6 Hz sinusoidal FM + 30 dB SNR WGN6
Track continuity ratio across harmonics h = 1…10; R-SNR of sinusoidal resynthesis98
≥ 95% continuous track coverage on h = 6…10; R-SNR regression ≤ 0.5 dB
3. Birth/Death Chatter (Tracker)
Pure pink/white noise (2 s) + 1 steady tone at 6 dB SNR
Short-track birth rate (tracks lasting < 4 hops)17; active tracks ≤ 2562
Zero panics; chatter rate below calibrated ceiling; allocation-abort check passes1
4. Octave-Ghost Rejection (Harmonic)
Monophonic harmonic tone (A3 = 220 Hz, 8 harmonics) + −30 dB pink noise
Ratio of mask boost at sub-octave odd harmonics (110, 330, 550 Hz) vs. true harmonics (220, 440, 660 Hz)4
Sub-octave mask boost ≤ 15% of true fundamental boost (verifies CFP + o2e gating)
5. Musical-Noise Kurtosis (Harmonic)
Low-level white/pink noise alone and major triad + −18 dB noise under −18 dB inter-harmonic cut
Log Spectral Kurtosis Ratio (processed residual spectral kurtosis minus input kurtosis, after Torcoli / Uemura95)
Kurtosis rise bounded below calibrated "watery" ceiling; monotone drop as Smooth increases
6. Time-Aliasing & STFT Consistency (Harmonic)
Impulse train (every 200 ms) + broadband noise through Hold-mode harmonic mask (+6 dB / −12 dB)
Pre-echo energy in the 10 ms before each impulse; STFT consistency error20; MSS5
Pre-echo ≤ −40 dB relative to peak; consistency error strictly lower with Voronoi skirt locking enabled
7. Chord-Change Lag & Real-Time Budget
Abrupt step from C major triad to F# minor triad at t = 1.0 s, benchmarked at N = 4096
90% settling time (hops to reach 90% target mask on new chord); 99th-percentile single-hop wall time
Settling ≤ 3–4 hops on fast response; p99 hop time ≤ 100 µs (allocation-abort active)1
### Short Critical Listening Checklist
Run this 5-minute A/B and Delta (processed − dry) check whenever adjusting salience weights, smoothing times, or Kalman noise parameters:
Octave-ghost check (Solo flute, cello, or sine-heavy electric piano): Engage Track mode with +6 dB harmonic boost and solo below 150 Hz; listen for phantom sub-octave rumble or muddy low-mid bloom an octave below played pitches.
Musical-noise tail check (Reverb tail or noisy acoustic guitar): Apply −12 dB to −24 dB inter-harmonic cut (isolating harmonics) and monitor quiet decays at elevated gain for "watery," bubbling, or birdie chirps.
Vibrato & glissando check (Expressive solo violin or vocal): Audition both Track mode and tracker resynthesis; verify upper harmonics stay continuous and glassy rather than fluttering or dropping out at vibrato peaks.
Chord-change & transient check (Dry strummed acoustic guitar + drum loop): Switch rapidly between chords and audition both normal and Delta outputs for pre-echo ahead of pick attacks, smeared snare transients, or sluggish overhang from the outgoing chord.
Hold & Keyboard playability check (Broadband noise or drum bus into Keyboard mode): Trigger low bass notes (< 100 Hz) and triads via MIDI; verify low notes stay musical without circular-convolution thumps and note-on/note-off transitions remain click-free.
Stereo mode check (Wide pad + centered vocal): Switch between Linked, Independent, and Mid-Side modes1; confirm Independent mode does not induce stereo-image swimming on narrow panned sources when left and right salience cross thresholds on different hops.
## 6. Interaction with Phase and Soft Masking Artefacts at 4× Overlap
Spectral Forge's phase rules—never linearly blending audible phases, performing dry/wet blends in complex space, and wrapping phase accumulators every hop2—cleanly avoid phase-wrap discontinuities. However, even a purely real, non-negative soft gain mask M[k, m] ≥ 0 generates phase and temporal artefacts whenever it varies sharply across neighbouring frequency bins or hops inside an unpadded 4× overlap Hann² WOLA engine.
### Ranked Prior Art
Julius O. Smith III — Spectral Audio Signal Processing (OLA / Time-Aliasing & Filter Length) (OLA STFT Processing; PARSHL / COLA; STFT Applications) — What to take from it: Pointwise frequency multiplication without zero-padding performs circular convolution; any mask whose equivalent impulse response exceeds the unaliased window span wraps modulo N, injecting pre-echo and frame-boundary distortion22.
Le Roux & Vincent — Consistent Wiener Filtering & STFT Consistency (Vincent 2012 ESI Slides PDF; 2023 Consistency Projection Paper; Consistent ILRMA 2020) — What to take from it: Independent per-bin masking pushes the spectrogram off the consistent STFT subspace (); overlap-add synthesis then forces an implicit least-squares projection that introduces inter-bin phase cancellation and metallic phasiness unless gains remain smooth across overlapping mainlobes20.
Frequency-Sampling Time-Aliasing Analysis (arXiv:2512.16318, Dec 2025) (HTML) — What to take from it: Confirms that directly sampling sharp filter responses on a DFT grid incurs time-aliasing whenever effective filter IR length exceeds the transform length, and demonstrates multi-resolution STFT loss (MSS) at 75% overlap Hann windows for quantifying the resulting onset error5.
### Concrete Phase & Masking Rules for Spectral Forge
Three implementation rules translate these findings directly into zero-extra-latency WOLA behaviour (engineering inference grounded in1). First, enforce a Hann-mainlobe minimum width: because Spectral Forge uses unpadded periodic Hann analysis and synthesis windows (L_win = N, H = N/4), a windowed sinusoid's mainlobe spans 4 bins (±2 bins to the first zeros)1. Never allow 1-bin spikes or step edges in M[k]; synthesize harmonic lobes as smooth raised-cosine or Gaussian shapes at least 3–4 bins wide (or run a 3-to-5-bin binomial smoothing pass on M[k] before applying it). At N = 4096 and 48 kHz (Δf = 11.7 Hz), a 4-bin lobe (~47 Hz full width) stays compact enough in time that the Hann² taper suppresses circular wrap-around while still resolving harmonics cleanly above ~100 Hz, and smoothly merges into a gentle bass contour below 100 Hz.
Second, lock mask gain across each peak's Voronoi skirt: Spectral Forge already assigns every bin around a sinusoidal peak to its Laroche–Dolson Voronoi skirt1. Evaluating the harmonic mask at each peak's IF-refined frequency and applying that single scalar gain uniformly across the peak's entire Voronoi skirt preserves the exact inter-bin phase curvature of the windowed sinusoid. This sharply reduces STFT inconsistency without requiring non-causal iterative Consistent Wiener Filtering20.
Third, distinguish complex wet/dry blending from future pitch-snapping: because the inverse STFT is linear, blending dry and masked spectra in complex space ((1 − β)X + β(M ⊙ X)) is mathematically identical to applying the softened real mask ((1 − β) + βM) ⊙ X with zero phase distortion. By contrast, when optional Laroche–Dolson pitch-snapping is added later, complex-space blending between dry and slightly shifted partials will create comb beating; control pitch-snapping continuously via shift amount (0% → 100% snap) rather than dry/wet complex crossfade, keeping phase accumulators wrapped every hop2.
#### Works cited
_shared-context.md
2026-11-21-03-harmonic-module-and-tracker-prior-art-brief.md
Izotope Rx Spectral Denoise - urtree, https://urtree.weebly.com/izotope-rx-spectral-denoise.html
(PDF) A Comparison of Melody Extraction Methods Based on, https://www.researchgate.net/publication/303566450_A_Comparison_of_Melody_Extraction_Methods_Based_on_Source-Filter_Modelling
Learning Filters in Feedback Delay Networks from Noisy Room, https://arxiv.org/html/2512.16318
(PDF) Improved partial tracking technique for sinusoidal modeling of, https://www.researchgate.net/publication/235219224_Improved_partial_tracking_technique_for_sinusoidal_modeling_of_speech_and_audio
Spectral - Userguide | Bitwig, https://www.bitwig.com/userguide/latest/spectral/
MCharacter - MeldaProduction, https://www.meldaproduction.com/download/documentation/MCharacter.pdf
Sound Radix SurferEQ at Gear4music, https://www.gear4music.com/Recording-and-Computers/Sound-Radix-SurferEQ/4ZPL
Zynaptiq Pitchmap? - Page 3 - Effects Forum - KVR Audio, https://www.kvraudio.com/forum/viewtopic.php?t=459399&start=30
Accurate and Lightweight Instrument-Agnostic Music Transcription, https://arxiv.org/pdf/2609.04640
A Lightweight Instrument-Agnostic Model for Polyphonic Note, https://www.researchgate.net/publication/360792948_A_Lightweight_Instrument-Agnostic_Model_for_Polyphonic_Note_Transcription_and_Multipitch_Estimation
(PDF) Creating a Multitrack Classical Music Performance Dataset for, https://www.researchgate.net/publication/311926000_Creating_a_Multitrack_Classical_Music_Performance_Dataset_for_Multimodal_Music_Analysis_Challenges_Insights_and_Applications
Speech enhancement for cochlear implant recipients - PMC - NIH, https://pmc.ncbi.nlm.nih.gov/articles/PMC6786892/
HIERARCHICAL CLASSIFICATION NETWORKS FOR SINGING, https://archives.ismir.net/ismir2019/paper/000111.pdf
Vocal melody extraction using patch-based CNN - arXiv, https://arxiv.org/html/1804.09202v1
(PDF) Fast Partial Tracking of Audio with Real-Time Capability, https://www.researchgate.net/publication/343969012_Fast_Partial_Tracking_of_Audio_with_Real-Time_Capability_through_Linear_Programming
Streaming Frequency-Domain DAFx in Csound 5, https://mural.maynoothuniversity.ie/id/eprint/4114/1/dafx2006p_275.pdf
PARTIAL TRACKING IN SINUSOIDAL MODELING - SciTePress, https://www.scitepress.org/PublishedPapers/2008/19370/19370.pdf
Covariance smoothing and consistent Wiener filtering for artifact, https://nuhagphp.univie.ac.at/dateien/talks/Vincent_2012-12_slidesESI12.pdf
(PDF) Consistent independent low-rank matrix analysis for, https://www.researchgate.net/publication/346532862_Consistent_independent_low-rank_matrix_analysis_for_determined_blind_source_separation
Overlap-Add (OLA) STFT Processing - DSPRelated.com, https://www.dsprelated.com/freebooks/sasp/Overlap_Add_OLA_STFT_Processing.html
PITCHMAP, https://www.bhphotovideo.com/lit_files/90430.pdf
Zynaptiq PITCHMAP Manual | PDF | Pitch (Music) | Mac Os - Scribd, https://www.scribd.com/document/372946986/Zynaptiq-PITCHMAP-Manual
SplitEQ | Transient / Tonal Equalizer VST Plug-in | Eventide Audio, https://www.eventideaudio.com/plug-ins/spliteq/
Tonal/transient structural separation for audio effects - Google Patents, https://patents.google.com/patent/US10430154B2/en
iZotope RX Advanced, Repair & Restore Audio. - - Toolfarm, https://www.toolfarm.com/store/demos/process?requireLogin=1&product=21648&22793=on
Best EQ plugins for music production 2026 - RouteNote, https://routenote.com/blog/best-eq-plugins-2026/
Melodyne 5 Studio Reference Manual, Stand-Alone, English - Scribd, https://www.scribd.com/document/603811843/Melodyne-5-studio-Reference-Manual-Stand-alone-English
How do polyphonic pitch-shifting algorithms handle doubled/tripled, https://music.stackexchange.com/questions/106717/how-do-polyphonic-pitch-shifting-algorithms-handle-doubled-tripled-octaves
Eventide Pluginpalooza Mega Sale - Select plugins deeply ... - Reddit, https://www.reddit.com/r/AudioProductionDeals/comments/v76v0n/eventide_pluginpalooza_mega_sale_select_plugins/
Sonible entropy EQ+ – Thomann Ireland, https://www.thomann.ie/sonible_entropy_eq.htm
UNFILTER - Equipboard, https://images.equipboard.com/uploads/item/manual/52232/zynaptiq-unfilter-manual.pdf
Zynaptiq UNFILTER, new plug in that can remove filtering ... - Reddit, https://www.reddit.com/r/WeAreTheMusicMakers/comments/1g1on0/zynaptiq_unfilter_new_plug_in_that_can_remove/
Kilohearts Toolbox Ultimate Plug-In Bundle with Complete - B&H, https://www.bhphotovideo.com/c/product/1647446-REG/kilohearts_11_30439_toolbox_ultimate_all.html
Bitwig Production Techniques Handbook | PDF - Scribd, https://www.scribd.com/document/476653982/The-Bitwig-Handbook-by-Baphometrix
Kilohearts Phase Plant 2.1 - the Synth and Software Review, https://synthandsoftware.com/2023/09/kilohearts-phase-plant-2-1-the-synth-and-software-review/
PITCHMAP - zynaptiq, https://www.zynaptiq.com/support/pitchmap/1fff7bbed408b569053ae328c6c790d0/?tx_irfaq_pi1%5BshowUid%5D=15
Userguide - Bitwig Studio, https://www.bitwig.com/userguide/bws44-504/
Watch Bitwig's Spectral Suite Video Tutorials, https://www.bitwig.com/learnings/get-to-know-the-spectral-suite-devices-226/
Why do the Spectral Suite devices add so much latency? : r/Bitwig, https://www.reddit.com/r/Bitwig/comments/17ozbn3/why_do_the_spectral_suite_devices_add_so_much/
Eventide Audio "SplitEQ" Transient/Tonal Equalizer Plugin designed, https://www.reddit.com/r/AudioProductionDeals/comments/qpxxv6/eventide_audio_spliteq_transienttonal_equalizer/
entropy:EQ by sonible - The frequency-selective transient shaper, https://www.sonible.com/products/entropyeq/
Sonible Entropy:EQ+ - PluginFox, https://pluginfox.com/products/sonible-entropy-eq
Problems with VST / AU Plugins in FL Studio and Solutions using, https://support.image-line.com/action/knowledgebase?ans=145
Award-winning audio restoration software to fix every flaw - iZotope, https://www.izotope.com/products/rx-advanced
From Studio to Stage: Live Prep Guide | PDF | Electronic Music, https://www.scribd.com/document/900397403/MusicTech-2017-11
20 Best Plugin Bundles For Mixing, Mastering & Composing, https://integraudio.com/12-best-plugin-bundles/
Melodyne 5 assistant - user manual, https://www.bhphotovideo.com/lit_files/1071709.pdf
The Auto-Tune Algorithm: Science and Engineering - TechOpt.io, https://www.techopt.io/music-production/the-auto-tune-algorithm-science-and-engineering
UNFILTER Overview - zynaptiq, http://www.zynaptiq.com/unfilter/unfilter-overview/
audio plug-ins - zynaptiq, https://www.zynaptiq.com/audio-plug-ins/
UNFILTER - zynaptiq, https://www.zynaptiq.com/support/unfilter/b13aea8a2081a67571294e68e5b1463d/?tx_irfaq_pi1%5BshowUid%5D=25
Download Kilohearts Installer, https://kilohearts.com/download
Patents Assigned to Oeksound Oy, https://patents.justia.com/assignee/oeksound-oy
Processing resonances in a digital sound signal using sub-band sub, https://eureka.patsnap.com/patent/US12682914B2
Patents Assigned to ZYNAPTIQ GMBH - Justia, https://patents.justia.com/assignee/zynaptiq-gmbh
Apparatus and method for modifying an audio signal using harmonic, https://patents.google.com/patent/CA2790650A1/en
US8022286B2 - Sound-object oriented analysis and note-object, https://patents.google.com/patent/US8022286B2/en
EP2326108B1 - Audio system phase equalizion - Google Patents, https://patents.google.com/patent/EP2326108B1/no
CN102473405B - 用于自适应主动噪声消除的系统、方法与设备, https://patents.google.com/patent/CN102473405B/zh
Melody Extraction from Polyphonic Music Signals using Pitch, https://www.justinsalamon.com/uploads/4/3/9/4/4394963/salamongomezmelodytaslp2012.pdf
Polyphonic Pitch Tracking with Deep Layered Learning, https://www.researchgate.net/publication/324387815_Polyphonic_Pitch_Tracking_with_Deep_Layered_Learning
On the Decision-Directed Estimation Approach of Ephraim and Malah, https://israelcohen.com/wp-content/uploads/2018/05/icassp04.pdf
VOCAL SEPARATION USING SINGER-VOWEL PRIORS OBTAINED, https://www.ee.iitb.ac.in/student/~daplab/ISMIR_webpage/ISMIR2014template.pdf
MELODY EXTRACTION BASED ON A SOURCE-FILTER MODEL, http://mtg.upf.edu/system/files/publications/SMC-postprint-bosch.pdf
Feature-Based Estimation of Tonal Components, https://musicinformatics.gatech.edu/wp-content_nondefault/uploads/2015/04/Kraft%20et%20al_2013_The%20Tonalness%20Spectrum.pdf
(PDF) A Pitch Salience Function Derived from Harmonic Frequency, https://www.researchgate.net/publication/265519905_A_Pitch_Salience_Function_Derived_from_Harmonic_Frequency_Deviations_for_Polyphonic_Music_Analysis
Harmonica: Accurate and Lightweight Instrument-Agnostic Music, https://arxiv.org/html/2609.04640v1
Accurate and Lightweight Instrument-Agnostic Music Transcription, https://www.researchgate.net/publication/414038914_Harmonica_Accurate_and_Lightweight_Instrument-Agnostic_Music_Transcription
Real-Time Polyphonic Pitch Detection on Acoustic Musical Signals, https://www.researchgate.net/publication/331205992_Real-Time_Polyphonic_Pitch_Detection_on_Acoustic_Musical_Signals
PESTO: Real-Time Pitch Estimation with Self-supervised ... - alphaXiv, https://www.alphaxiv.org/abs/2508.01488
(PDF) PESTO: Real-Time Pitch Estimation with Self-supervised, https://www.researchgate.net/publication/394292833_PESTO_Real-Time_Pitch_Estimation_with_Self-supervised_Transposition-equivariant_Objective
pesto - Self-supervised learning for real-time pitch estimation - GitHub, https://github.com/SonyCSLParis/pesto
Harmonic Summation-Based Robust Pitch Estimation in Noisy and, https://arxiv.org/pdf/2509.16480
Harmonic Summation-Based Robust Pitch Estimation in Noisy and, https://arxiv.org/html/2509.16480
GitHub - F0rty-Tw0/cqt-rs: Blazingly fast Rust Constant-Q Transform, https://github.com/F0rty-Tw0/cqt-rs
SPEAR Downloads, https://www.klingbeil.com/spear/downloads/
Sound Morphing Using Loris and the Reassigned Bandwidth, https://scispace.com/pdf/cell-utes-and-flutter-tongued-cats-sound-morphing-using-3x6qxkzpuv.pdf
Spectral Modeling Synthesis Tools - MTG - Music Technology Group, https://www.upf.edu/web/mtg/sms-tools
Analysis - The Csound FLOSS Manual, https://flossmanual.csound.com/csound-utilities/analysis
tracking partials for the sinusoidal modeling of polyphonic sounds, http://recherche.ircam.fr/equipes/analyse-synthese/lagrange/research/papers/lagrangeIcassp05.pdf
Sound to Serum - Akurganow - GitHub, https://github.com/Akurganow/sound-to-serum
Perceptual Evaluation of Synthesized Sound Effects - ResearchGate, https://www.researchgate.net/publication/324460753_Perceptual_Evaluation_of_Synthesized_Sound_Effects
Sinusoids, noise and transients - MURAL - Maynooth University, https://mural.maynoothuniversity.ie/id/eprint/4523/1/thesis.pdf
(PDF) Analysis/synthesis comparison - ResearchGate, https://www.researchgate.net/publication/231787302_Analysissynthesis_comparison
Analysis/Synthesis Comparison - Barcelona - e-Repositori UPF, https://repositori.upf.edu/bitstreams/b576fade-080f-444f-8d92-9fde63ae00d8/download
GitHub - emuell/flucoma-rs, https://github.com/emuell/flucoma-rs
GitHub - vbasky/cathar: Restore, enhance & level audio from any file, https://github.com/vbasky/cathar
oxur/sdif: A Rust wrapper for the IRCAM SDIF C library - GitHub, https://github.com/oxur/sdif
Music analyzing features - Audio Processing - Audacity Forum, https://forum.audacityteam.org/t/music-analyzing-features/11238
Spectral Analysis, Editing, and Resynthesis: Methods and Applications, https://www.klingbeil.com/data/Klingbeil_Dissertation_web.pdf
SPEAR Fast Resynthesis — Interactive Partial Editor - Mashav, https://mashav.com/sha/praat/scripts/SPEAR_Fast_Resynthesis.html
GitHub - stephenjbradshaw/SPEAR-to-MIDI: A utility that parses, https://github.com/stephenjbradshaw/SPEAR-to-MIDI
(PDF) Objective Measures of Perceptual Audio Quality Reviewed, https://www.researchgate.net/publication/350475455_Objective_Measures_of_Perceptual_Audio_Quality_Reviewed_An_Evaluation_of_Their_Application_Domain_Dependence
Objective Measures of Perceptual Audio Quality Reviewed - arXiv, https://arxiv.org/pdf/2110.11438
Convention Paper 9951 - Fraunhofer-Publica, https://publica.fraunhofer.de/bitstreams/350130ca-4594-4918-b781-ac4d530ac2d5/download
Assignments represented as bold lines in a bipartite graph (left) and, https://www.researchgate.net/figure/Assignments-represented-as-bold-lines-in-a-bipartite-graph-left-and-as-bold-elements-in_fig1_343969012
improved hidden markov model partial tracking through, http://legacy.spa.aalto.fi/dafx08/papers/dafx08_20.pdf
Välimäki, Vesa Learning Filters in Feedback Delay Networks From, https://research.aalto.fi/files/243089703/Learning_filters_in_feedback_delay_networks_from_noisy_room_impulse_responses.pdf
The PARSHL Program | Spectral Audio Signal Processing, https://www.dsprelated.com/freebooks/sasp/PARSHL_Program.html
Spectrogram Inversion for Audio Source Separation via Consistency, https://arxiv.org/pdf/2303.01864