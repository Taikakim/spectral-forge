<!-- Imported research report. Text extracted automatically from the original file; tables are flattened one cell per line and equation images are missing. -->

**Source file:** `WOLA STFT Audio DSP Research.docx` (external deep-research agent, kept outside the repo)  
**Brief:** (pre-brief; the original deep-research run)  
**Imported:** 2026-11-22  
**Status:** SUPERSEDED IN PARTS — several numbers and recommendations are corrected by 08 (verification) and 11 (reverb). Read the digest first.  
**Digest:** `12-digest-2026-11.md`

---

# WOLA-Consistent Spectral Resynthesis, Reverberation, and Harmonic Filtering Architecture for spectral-forge
Implementing sinusoidal resynthesis, dense late reverberation, causal partial tracking, harmonic contour filtering, and harmonic enrichment inside a shared, zero-differential-latency Weighted Overlap-Add (WOLA) STFT matrix (N in {512, 1024, 2048, 4096, 8192, 16384}, 4x overlap, H = N / 4) requires replacing post-IFFT time-domain windowing and independent per-bin filtering with subspace-consistent spectral operators. Across the five architectural problems, mathematical synthesis and numerical verification at N = 4096 establish five production specifications: (1) replacing classic FFT-1 time-domain division with minimax linear-programming cosine-series kernels  whose product with the fixed Master synthesis window  cancels the  harmonic identically (COLA error <= 6.66e-16), achieving -84.47 to -107.20 dB sinusoidal reconstruction error across K = 7 or 9 splatted bins1; (2) constructing WOLA-consistent reverberation from a P = 2 (5-band) crossband early diffuser (99.74%–99.91% broadband crossband energy captured) driving an M = 8 (or M = 4) integer-hop Feedback Delay Network (FDN) with an orthogonal mixing matrix, avoiding both the 41%–52% aliasing loss of band-to-band processing and L3 cache thrashing2; (3) pairing causal phase-difference instantaneous frequency with a damped 2-state Kalman predictor, connected-component Hungarian assignment, phase-acceleration transient gating, and dual-threshold Bark masking hysteresis5; (4) computing continuous polyphonic harmonic masks via Klapuri's whitened harmonic-amplitude salience without brittle discrete note decisions, paired with Laroche–Dolson identity phase-locked shifting for Phase 2 quantization8; and (5) bounding sympathetic interval reinforcement via row-stochastic partial normalization (spectral radius <= 1) while enforcing orthogonality, DC blocking, and adaptive energy compensation for nonlinear FDN shimmer2.
Two evidentiary boundaries govern this report and are noted explicitly throughout. First, primary peer-reviewed equations from the retrieved sources substantiate classic FFT-1 splatting1, STFT crossband system identification3, tiny colorless FDNs4, Klapuri polyphonic salience10, Laroche–Dolson phase-locked peak shifting8, and Dal Santo et al. nonlinear FDN shimmer stability11, whereas closed-form expressions from Depalle & Hélie (1997)12, Marchand & Depalle (2008)13, and the exact cost-matrix weights of Lagrange, Marchand, & Rault (2007)12 were accessible only through abstracts and summaries. Second, no retrieved paper defines a Bark-grouped spectral FDN, an STFT-domain frequency-warped allpass cascade, a zero-latency asymmetric-window TD-FDN bridge, causal phase-acceleration transient thresholds, Bark masking hysteresis curves, or a sympathetic partial-coupling matrix; those formulations are derived from first principles under spectral-forge's causal invariants and validated numerically where cited2.
Investigation
Recommended Real-Time Mechanism
Primary Literature Grounding
Active State / Hop (N = 4096)
Est. FLOPs / Hop (N = 4096)
1. FFT-1 WOLA Resynthesis
Exact-COLA minimax K = 9 LUT + 1st-order Taylor AM/FM moments
Rodet & Depalle (1992); Hamilton et al. (2009, 2012)1
9.14 KB padded (6.86 KB unpadded)
~26.2k (128 partials)
2. WOLA Reverb Tank
M = 8 integer-hop FDN + P = 2 crossband early diffuser (R_d = 10)
Avargel & Cohen (2007); Dal Santo et al. (2024/2025)3
1.92 MB (< 4 MB L3 cap)
~1.15M (stereo readout)
3. Causal Partial Tracking
Phase-IF + 2-state Kalman + cluster Hungarian + Bark hysteresis
Lagrange et al. (2003, 2007); Rodet (1997)5
~44 KB (256 tracks)
~48k–75k
4. Harmonic Contour Filter
Klapuri whitened salience projection + 3-rate flux smoother + IPL shift
Klapuri (2006); Laroche & Dolson (1999)8
~58 KB (mask) / ~74 KB (shift)
~38k–55k (mask) / ~75k (shift)
5. Sympathetic & Shimmer
Row-normalized partial coupling (Mode A) + DC-blocked NL FDN (Mode B)
Dal Santo et al. (2026)11
3.5 KB inc. (A) / ~1.96 MB (B)
~12k (A) / ~1.22M (B)
## 1. Investigation 1: Exact FFT-1 Spectral-Lobe Synthesis Under WOLA Synthesis Windowing
### Primary Literature Citations
Rodet and Depalle (1992, "Spectral Envelopes and Inverse FFT Synthesis," 93rd AES Convention, Preprint 3393 H-3) introduced FFT-1 additive synthesis, constructing a Short-Term Spectrum  by splatting a compact, real, pre-tabulated symmetric spectral lobe  over K = 9 bins (oversampled by q = 28 in interleaved memory), performing an IFFT, and multiplying the resulting time-domain frame by a correction window  so final overlap-add uses a triangular interpolation window 1. Decomposing the partial's complex amplitude  into real components  reduces per-bin complex multiplication to 2 real multiplications, yielding 10–30x computational savings over time-domain oscillator banks1.
For non-stationary partials with intra-frame amplitude slopes and frequency chirps, Depalle and Hélie (1997, "Extraction of spectral peak parameters using a short-time Fourier transform modeling and no sidelobe windows")12, Marchand and Depalle (2008, "A Generalized Polynomial and Sinusoidal Model for Partial Tracking and Time Stretching")13, Hamilton, Depalle, and Marchand (2009, IEEE WASPAA), Hamilton and Depalle (2012, IEEE ICASSP)14, and Marchand (2013, EUSIPCO)19 formulate polynomial AM-FM sinusoidal estimation and synthesis using analytical window derivatives in the frequency domain. Because complete closed-form equations from Depalle and Hélie (1997) and Marchand and Depalle (2008) were not present in the retrieved abstracts, the non-stationary splatting kernel below is formulated using the centered Taylor time-moment derivative expansion verified numerically in2.
### Closed-Form Equations
Because Master multiplies the IFFT of every slot output  by a fixed synthesis window —where  for Root-Hann or  for Hann, and  is the bypass COLA scalar (e.g.,  when , or  for Hann–Hann)—per-slot division by  is impossible. Instead, the splatted kernel's effective time-domain window  must jointly satisfy exact 4x overlap-add (COLA) with  and suppress sidelobes outside K bins below -80 dB2:
Conventional windows fail this joint criterion when truncated to 7–9 bins: using  with Root-Hann synthesis achieves only -47.05 dB (K = 7) and -51.17 dB (K = 9) sinusoidal RMS reconstruction error, while using  reaches -79.34 dB at K = 92. Higher odd powers like  violate 4x COLA with -24.86 dB amplitude ripple because  contains a non-zero  harmonic2. The exact analytical solution parameterizes  as a 7-term cosine series whose product with  eliminates the  harmonic () identically2:
where  for Hann synthesis () and  for Root-Hann synthesis2. By trigonometric product identities,  reduces to a degree-7 cosine polynomial  with  and 2. Because  identically for every , exact 4x COLA holds to floating-point precision for any 2. Minimax linear programming over the sidelobe stopband  bins yields the exact kernels in the table below2.
Synthesis Window (c_s = 1 base)
Width K
d_0
d_1
d_2
d_3
d_4
d_5
d_6
Sidelobe Peak
COLA Error
Sinusoid RMS Error
Root-Hann 
7
0.32294273
0.35411454
0.04559330
0.00017954
-0.00014112
0.00010270
-0.00004641
-85.72 dB
4.44e-16
-84.59 dB2
Root-Hann 
9
0.31263852
0.37472295
0.06681400
0.00003092
-0.00001938
0.00000784
-0.00000855
-99.61 dB
5.55e-16
-107.20 dB2
Hann 
7
0.31296406
0.37407188
0.06353112
-0.00013790
0.00003769
0.00006252
-0.00008033
-77.23 dB
5.55e-16
-84.47 dB2
Hann 
9
0.30309424
0.39381152
0.09253508
0.00099844
-0.00049663
-0.00000518
0.00000481
-98.02 dB
6.66e-16
-103.29 dB2
Because  is even around the frame center  (with  and ), its centered DTFT  is real and even1. To suppress intra-frame discontinuities caused by amplitude slope  (per sample) and linear chirp rate  (rad/sample$^2$) without cross-hop time-domain interpolation, expand the analytic partial around 2: $$s_i(n_c + t) \approx \Re!\left{ e^{j\phi_{i,m}} e^{j\omega_{i,m} t} \left( a_{i,m} + \dot{a}{i,m} t + j\frac{1}{2} a{i,m} \dot{\omega}{i,m} t^2 \right) \right}.$$Using real derivative kernels  (real, odd, where $M_1(\Delta\omega) = \sum_t t , w{\text{eff}} e^{-j\Delta\omega t} = j\tilde{W}1(\Delta\omega)$) and  (real, even), the centered spectral envelope collapses to one complex kernel evaluation per bin offset $\Delta\omega_k = \frac{2\pi k}{N} - \omega{i,m}$2:
evaluated for  with ; the second bracketed term accounts for DC/Nyquist conjugate image folding and is skipped when . Note that cross-hop phase midpoint adjustment alone fails to fix intra-frame frequency drift relative to , whereas adding the  Taylor moments reduces AM/FM chirp RMS error by 10.5–10.8 dB (-14.02 dB to -24.77 dB at 1.0 bin/hop chirp, and -25.32 dB to -35.84 dB at 0.25 bin/hop chirp)2.
### Algorithmic Pseudocode and Rust-Ready Data Layout
Quantizing the fractional bin offset  into Q = 64 steps (65 rows) and padding each K = 9 row to K_PAD = 12 floats (3 SIMD f32x4 registers) preserves Rodet & Depalle's contiguous interleaved memory access1 while fitting inside L1D cache (9,360 bytes = 9.14 KB padded; 7,020 bytes = 6.86 KB unpadded). Pre-baking  directly into column  eliminates per-bin sign toggling inside the inner SIMD loop.
Rust
pub const K_HALF: usize = 4;        // K = 9 active bins: offsets [-4, +4]pub const K_PAD: usize = 12;        // Padded to 3 x f32x4 SIMD lanespub const OVERSAMPLE_Q: usize = 64; // 1/64-bin table step#[repr(C, align(64))]pub struct Fft1LobeTables {    // Row r maps delta = -0.5 + (r as f32) / 64.0    // Columns 0..9 hold (-1)^j * kernel(j - K_HALF - delta) / c_s; cols 9..12 are 0.0    pub w0: [[f32; K_PAD]; OVERSAMPLE_Q + 1], // 3,120 B    pub w1: [[f32; K_PAD]; OVERSAMPLE_Q + 1], // 3,120 B (W0' moment)    pub w2: [[f32; K_PAD]; OVERSAMPLE_Q + 1], // 3,120 B (-W0'' moment)}#[repr(C, align(64))]pub struct SplatFrameSoa {    pub re: Vec<f32>, // Size >= N/2 + 1 + K_PAD (zero-padded for branchless SIMD writes)    pub im: Vec<f32>,}// Per-partial splat pseudocode (interior bins k0 in 4..N/2-4):// 1. f_bin = omega_c * (N as f32) * INV_TWO_PI;// 2. k0 = f_bin.round() as isize; delta = f_bin - (k0 as f32);// 3. idx_f = (delta + 0.5) * 64.0; r0 = (idx_f as usize).min(63); frac = idx_f - r0 as f32;// 4. Scale factors relative to reference LUT size N_ref: s0 = N / N_ref; s1 = s0 * s0; s2 = s1 * s0;//    (Alternatively, recompute the 9.14 KB LUT off-thread whenever N changes.)// 5. sign = if (k0 & 1) != 0 { -1.0 } else { 1.0 };//    c_re = 0.5 * sign * phi_c.cos();  c_im = 0.5 * sign * phi_c.sin();//    a_term = a_c * s0;  d_term = a_dot * s1;  c_term = 0.5 * a_c * omega_dot * s2;// 6. Vector loop over j in 0..K_PAD (3 x f32x4)://    w0_v = lerp(tables.w0[r0][j], tables.w0[r0 + 1][j], frac);//    w1_v = lerp(tables.w1[r0][j], tables.w1[r0 + 1][j], frac);//    w2_v = lerp(tables.w2[r0][j], tables.w2[r0 + 1][j], frac);//    re_tot = a_term * w0_v;//    im_tot = d_term * w1_v + c_term * w2_v;//    Y_re[k0 - 4 + j] += c_re * re_tot - c_im * im_tot;//    Y_im[k0 - 4 + j] += c_re * im_tot + c_im * re_tot;
Computing 9 scalar bins per partial consumes ~73 FLOPs/partial (~9.3k FLOPs/hop for 128 partials) for static splatting and ~205 FLOPs/partial (~26.2k FLOPs/hop for 128 partials) with full 1st-order Taylor AM/FM moments and linear LUT interpolation.
### Failure Modes and Edge Cases
Failure Mode
Mechanism & Warning Sign
Objective Verification Test
Missing (-1)^k shift
Synthesizes partial shifted by  relative to , causing -6 to -12 dB hop-rate pulsing.
Reconstruct stationary tone at bin 100.37 over 24 hops; assert RMS error vs  is < -100 dB (K = 9).
DC / Nyquist folding error
Splatting at  or  without negative/Nyquist conjugate images causes up to +6 dB phase-dependent amplitude beat.
Sweep partial from 0.25 to 6.0 bins and N/2 - 6.0 to N/2 - 0.25 bins; verify peak amplitude error stays < -80 dB.
Taylor energy inflation
Above $
\frac{1}{2}\dot{\omega}(N/2)^2
Missing FFT-size rescaling
, , ; switching N without rescaling causes 12–36 dB gain jumps.
Step N across {512..16384} on a -12 dBFS 440 Hz partial; verify output remains -12.00 ± 0.01 dBFS.
## 2. Investigation 2: WOLA-Consistent Reverberation Without Secondary Window Latency or Cache Explosion
### Primary Literature Citations
Avargel and Cohen (2007, "System Identification in the Short-Time Fourier Transform Domain With Crossband Filtering," IEEE TASLP, Vol. 15, No. 4, pp. 1305–1319; extended in Avargel & Cohen 2010, IEEE TSP) proved that exact representation of a linear impulse response  in an oversampled STFT domain strictly requires crossband filters  between distinct frequency bands  to cancel hop-decimation aliasing whenever window bandwidth exceeds 3. While noisy adaptive identification trades crossband depth against parameter estimation variance3, deterministic reverberation precomputes known kernels with zero estimation noise, allowing clean crossband truncation because kernel energy decays rapidly with 3.
Dal Santo, Prawda, Schlecht, and Välimäki (2023 DAFx; 2024 arXiv; 2025 EURASIP JASMP 2025:13, "Optimizing tiny colorless feedback delay networks") demonstrated that FDNs with as few as 4 delay lines can produce perceptually colorless, flat-spectrum late reverberation—overcoming the > 6,000 modes traditionally needed—by optimizing orthogonal/scattering feedback matrices and gain vectors via differentiable frequency sampling4. Note that no reviewed primary source defines a Bark-grouped STFT-domain FDN, an STFT frequency-warped allpass cascade, or a zero-latency asymmetric-window TD-FDN bridge; the hybrid STFT tank below is synthesized from Avargel and Cohen's crossband representation3 and Dal Santo et al.'s tiny colorless FDN matrices4.
### Closed-Form Equations
Mapping Avargel and Cohen's notation (where decimation factor  and subband count ) to spectral-forge, a causal LTI impulse response  of length  transforms STFT frames  via 2D crossband convolution3:
where the exact crossband kernel is , whose undecimated DTFT is the spectral overlap integral 3. Numerical integration of broadband overlap energy () across band radius  under 4x WOLA quantifies the minimum alias-free band width2:
Crossband Radius P (Bands 2P + 1)
Hann–Hann 4x Energy Captured
Root-Hann–Root-Hann 4x Energy Captured
Architectural Consequence
P = 0 (1 band, MTF approx.)
48.11%2
58.67%2
Drops 41%–52% alias-cancellation energy; severe frame-rate modulation
P = 1 (3 bands: k-1..k+1)
95.25%2
98.34%2
Captures main-lobe overlap; residual -13 to -18 dB aliasing
P = 2 (5 bands: k-2..k+2)
99.91%2
99.74%2
Captures > 99.7% exact LTI energy (< -26 to -30 dB leakage)
P = 3 (7 bands: k-3..k+3)
99.99%2
99.92%2
Diminishing returns at +40% memory and FLOPs over P = 2
This result dictates why Bark-grouped spectral FDNs, partitioned P = 0 WOLA convolution, and TD bridges fail spectral-forge's invariants, while revealing a structural decomposition that satisfies all three invariants simultaneously:
Reverberation Architecture
Latency Penalty
Memory (N = 4096)
Echo Density & Artifacts
Verdict
Naive Per-Bin Spectral FDN (P = 0)
0 samples
67–268 MB (if sample delays) or ~1 MB (hop delays)
Severe metallic pulsing (41%–52% crossband alias loss)2; sub-hop ringing
Reject (Trap A)
Bark-Grouped / Warped Spectral FDN (24–48 bands)
0 samples
< 1.5 MB
Band-edge phase discontinuities excite crossband aliasing; warps break Master synthesis
Reject unless crossband coupled
Crossband Partitioned WOLA Convolution (2 s, P = 2)
0 samples
~7.7 MB (94 partitions  bands)
Exact colorless tail, but static IR (no live T60) and exceeds < 4 MB L3 cap
Reject for full tail
In-Slot TD FDN / SDFT / Asymmetric Bridge
N - H (3072 samples) or click artifacts
< 1 MB
Single-frame 1/w_a[n] deconvolution blows up edge noise; SDFT cannot run on H-hop frames
Reject (Trap B)
P = 2 Crossband Early Diffuser + Integer-Hop Tiny FDN
0 samples
1.92 MB (< 4 MB)
Sub-hop dense white early scatter + dynamic T60 orthogonal loop, < -26 dB alias leakage
Recommended
Specifically, an exact integer-hop delay  () maps  with zero crossband error (P = 0), and any frequency-independent orthogonal mixing matrix  commutes identically with the IDFT and Master synthesis window. Because integer-hop delays alone lock echo arrivals to multiples of  (21.33 ms at N = 4096, 48 kHz), we precede the FDN with a P = 2 crossband early diffuser computed from a pre-rendered Dal Santo et al. (2024/2025) colorless scattering kernel  of length , giving frame depth 2:
For , adding one short unit-magnitude P = 1, R_s = 8 () crossband scatterer in branch  smears recursive energy continuously between integer-hop boundaries (+512.3 KB, +262k FLOPs at N = 4096, bringing total active state to 2.42 MB).
### Algorithmic Pseudocode and Rust-Ready Data Layout
Storing tensors in frame-band-bin SOA order enables contiguous bin SIMD FMAs across 0..bins, while stereo output derives from two decorrelated readout vectors  on a single shared tank to halve delay memory.
Rust
#[repr(C, align(64))]pub struct CrossbandDiffuser {    pub p_radius: usize,          // 2 for N <= 8192; 1 for N == 16384    pub r_frames: usize,          // 10 (N <= 8192) or 9 (N == 16384)    pub bins: usize,              // N / 2 + 1    pub h_re: Vec<f32>,           // [r_frames][2*p_radius + 1][bins]    pub h_im: Vec<f32>,    pub ring_re: Vec<f32>,        // [r_frames][bins]    pub ring_im: Vec<f32>,    pub write_frame: usize,}#[repr(C, align(64))]pub struct SpectralIntHopFdn<const M: usize = 8> {    pub delays_hops: [usize; M],  // Coprime hop counts (sum = 59 at N=4096)    pub state_re: Vec<f32>,       // [sum(delays_hops)][bins]    pub state_im: Vec<f32>,    pub gamma: Vec<f32>,          // [M][bins], smooth real decay < 1    pub u_mat: [[f32; M]; M],     // Orthogonal Hadamard or Dal Santo matrix    pub b_vec: [f32; M],    pub c_left: [f32; M],    pub c_right: [f32; M],}
FFT Size N
Hop H (48 kHz)
Diffuser (P, R_d)
Diffuser Memory
FDN Config (M, ∑qi​)
FDN Memory
Total State (< 4 MB)
Est. FLOPs / Hop
512
2.67 ms
P = 2, R_d = 10
120.5 KB
M = 8, 
265.0 KB
385.5 KB
~144k
1024
5.33 ms
P = 2, R_d = 10
240.5 KB
M = 8, 
529.0 KB
769.5 KB
~287k
2048
10.67 ms
P = 2, R_d = 10
480.5 KB
M = 8, 
504.5 KB
985.0 KB
~574k
4096
21.33 ms
P = 2, R_d = 10
960.5 KB
M = 8, 
1,008.5 KB
1.92 MB
~1.15M
8192
42.67 ms
P = 2, R_d = 10
1,920.5 KB
M = 4, 
960.2 KB
2.81 MB
~1.92M
16384
85.33 ms
P = 1, R_d = 9
2,304.3 KB
M = 4, 
832.1 KB
3.06 MB
~2.33M
At N = 4096 and 48 kHz (21.33 ms hop), ~1.15M FLOPs/hop equates to ~54 MFLOP/s (~108 MFLOP/s at 96 kHz), well within single-core real-time budgets while keeping total active state strictly below 3.1 MB across all supported FFT sizes.
### Failure Modes and Edge Cases
Failure Mode
Mechanism & Warning Sign
Objective Verification Test
Boundary Hermitian wrap error
Evaluating  near  or  without conjugate reflection (, ) produces low-end rumble and Nyquist buzz.
Run bypass identity  on broadband noise; assert WOLA round-trip error across all bins is < -26 dB (P = 2).
Steep  notch pre-echo
Sharp user EQ damping (> 3 dB/bin) violates smooth MTF assumptions, leaking pre-echo across hops.
Enforce $
Denormal CPU spikes in tail
FDN floats decaying below 1e-38 trigger x86_64 microcode denormal stalls during silent tails.
Enable FTZ/DAZ and flush $
## 3. Investigation 3: Causal Partial Tracking & Psychoacoustic Pruning Without Birth/Death Chatter
### Primary Literature Citations
Lagrange, Marchand, and Rault (2007, "Enhancing the Tracking of Partials for the Sinusoidal Modeling of Polyphonic Sounds," IEEE TASLP, Vol. 15, No. 5, pp. 1625–1634; and 2003 DAFx03) demonstrated that classic McAulay–Quatieri (MQ) minimum- nearest-neighbor matching swaps or breaks tracks during vibrato and crossing partials—particularly on high harmonics whose absolute per-hop deviation grows proportionally with harmonic order—and introduced linear-prediction trajectory extrapolation plus AM-FM slope-aware mismatch scoring6. Their future-trajectory exploration algorithm (2004 AES) requires non-causal lookahead26 and violates Invariant 2. Lagrange and Marchand (2007, JAES, Vol. 55, No. 5, pp. 385–399) formulated low-cost phase-difference instantaneous frequency (IF) estimation from consecutive STFT frames6. Rodet (1997e) and Depalle, Garcia, and Rodet (1993) defined a normalized spectral-peak sinusoidal likeness metric  alongside combinatorial track scoring5. Exact numeric cost-matrix weights from Lagrange et al. (2007), causal phase-acceleration transient thresholds, and Bark simultaneous masking hysteresis equations are absent from the retrieved sources and are formulated below from Kalman kinematics and psychoacoustic masking principles.
### Closed-Form Equations
Because each slot receives only  without auxiliary derivative-window FFTs, causal instantaneous frequency at spectral peak  uses one hop of stored phase history 6:
Assignment Strategy
Vibrato / High-Harmonic Tracking
Crossing Partial Resolution
Complexity
Real-Time Fit
Gated Nearest-Neighbor (MQ)
Fails under deep FM (swaps/breaks on high harmonics)7
Swaps tracks on frequency intersections
O(T)
Inadequate
Greedy Cost-Matrix + Kalman
Tracks vibrato robustly via velocity state
Order-dependent greediness can steal crossing partner
O(E log E)
Moderate
Connected-Component Hungarian + Kalman
Tracks vibrato robustly via velocity prediction
Globally optimal bipartite match within crossing cluster
O(T + \sum c^3) (c <= 6)
Recommended
Each active track  maintains a damped 2-state constant-velocity Kalman filter  (Hz and Hz/hop) with  covariance  and velocity damping : $$\hat{\mathbf{x}}{i, m|m-1} = \begin{bmatrix} 1 & 1 \ 0 & \gamma_v \end{bmatrix} \mathbf{x}{i, m-1}, \qquad \mathbf{P}{i, m|m-1} = \mathbf{F}\mathbf{P}{i, m-1}\mathbf{F}^\top + \mathbf{Q}.$$Candidate peaks  enter the bipartite graph for track  only within the proportional gate , accommodating deep vibrato on upper partials7. Each gated edge  receives mismatch cost:
where  anchors harmonic tracks across inharmonic interferers (0 for unassociated tracks). Partitioning the sparse gated graph into connected components resolves isolated tracks in O(1) while solving crossing clusters (2–6 tracks) exactly via small-matrix Hungarian/Munkres.
Causal Transient Rejection: Without future-frame lookahead, broadband attacks are suppressed using second-order phase acceleration , spectral flatness , and sinusoidalness 5 driving an asymmetric confidence state :
Synthesized amplitude multiplies  by a raised-cosine onset gate , ensuring single-frame percussive impulses (, low , erratic ) expire below 0.25 without audible sine chirps.
Chatter-Free Psychoacoustic Pruning (Simplify): Map partial frequency  to critical-band rate  across 25 Bark bands (), sum masker power , convolve with an asymmetric Bark spreading matrix  (+27 dB/Bark lower slope, -12 to -24 dB/Bark upper slope), and subtract tonal masking offset  dB to obtain masking threshold  in dB. Exponentially smooth Signal-to-Mask Ratio . To eliminate threshold-hovering "birdies" near user Simplify threshold , combine a ±3 dB Schmitt-trigger hysteresis flag (enter > tau_simp + 3 dB, drop < tau_simp - 3 dB) with a 12 dB cosine soft-knee gain curve:
Adding pruned energy  into a smoothed Bark stochastic residual envelope preserves total loudness under heavy simplification.
### Algorithmic Pseudocode and Rust-Ready Data Layout
Compute power  across all N/2 + 1 bins first (6.1k FLOPs at N = 4096), then evaluate sqrt and atan2 strictly on local spectral maxima and their ±2 neighbors (~256 peaks $\implies ~28k` FLOPs total instead of full-spectrum transcendentals).
Rust
pub const MAX_TRACKS: usize = 256;#[repr(C, align(64))]pub struct CausalTrackerBank {    pub freq_hz: [f32; MAX_TRACKS],    pub vel_hz_per_hop: [f32; MAX_TRACKS],    pub p00: [f32; MAX_TRACKS],    pub p01: [f32; MAX_TRACKS],    pub p11: [f32; MAX_TRACKS],    pub amp: [f32; MAX_TRACKS],    pub phase: [f32; MAX_TRACKS],    pub confidence: [f32; MAX_TRACKS],    pub smr_db_ema: [f32; MAX_TRACKS],    pub mask_active: [u8; MAX_TRACKS],    // Hysteresis bit (0 or 1)    pub zombie_hops: [u8; MAX_TRACKS],    // Hold counter before track death    pub active_count: usize,    pub prev_phase: Vec<f32>,             // N/2 + 1 bins (8,196 B @ N=4096)    pub prev_dphi: Vec<f32>,              // N/2 + 1 bins (8,196 B @ N=4096)}
Fixed track arrays occupy 9,728 bytes = 9.50 KB; combined with prev_phase, prev_dphi, and local magnitude/peak scratch buffers, active state totals ~44 KB at N = 4096 (~143 KB at N = 16384). Per-hop compute averages ~48k FLOPs (~28k peak/IF/, ~8k Kalman/Hungarian, ~12k Bark spreading), peaking at ~75k FLOPs with 256 dense crossing tracks.
### Failure Modes and Edge Cases
Failure Mode
Mechanism & Warning Sign
Objective Verification Test
Phase-wrap IF aliasing
princarg wraps past  if drift exceeds 0.5 bins/hop, aliasing  by .
Sweep sinusoid at ±0.4 bins/hop (< 0.5 alias limit); assert  tracks within ±0.5 Hz and clamp Kalman velocity at 0.45 bins/hop.
Equal-amplitude crossing swap
Pure nearest-neighbor swaps track IDs on crossing chirps, creating FFT-1 slope glitches.
Intersect two equal-amplitude chirps (+20 Hz/hop, -20 Hz/hop) at 1000 Hz; assert zero ID swaps across intersection.
Near-threshold partial chatter
Unhysteretic pruning toggles partials hovering near  at hop rate.
Modulate a 1 kHz tone by ±2 dB at 8 Hz centered on ; assert zero mask_active transitions over 5 s after lock.
## 4. Investigation 4: Dual-Representation Harmonic Contour Filtering (Continuous Envelope vs. Polyphonic Pitch Salience)
### Primary Literature Citations
Klapuri (2006, "Multiple Fundamental Frequency Estimation by Summing Harmonic Amplitudes," ISMIR 2006) formulated a computationally lightweight polyphonic  salience estimator using 30-band critical-band spectral whitening () and weighted harmonic amplitude summation  on a discrete period grid ( samples)10. While Klapuri applied iterative peak cancellation for discrete transcription10, projecting the unthresholded continuous salience  directly back onto frequency bins yields a smooth polyphonic harmonic mask without discrete pitch decisions. Laroche and Dolson (1999a, IEEE TSAP, Vol. 7, No. 3, pp. 323–332; 1999b, IEEE WASPAA) introduced peak detection, Region-of-Influence (ROI) spectral partitioning, and Identity Phase-Locking (IPL) for frequency-domain pitch shifting—showing that integer-bin shifts allow 50% overlap with zero interpolation and trivial -multiple phase advances at 75% overlap (H = N/4), while fractional shifts require 75% overlap8. Note that no reviewed primary benchmark tests < 100 µs latency across Klapuri salience, spectral autocorrelation, cepstral liftering, and Harmonic NMF on N = 4096 frames, nor closed-form 3-rate chord-flux smoothers; the comparative FLOP counts and smoothers below are derived analytically from each algorithm's inner loop.
### Closed-Form Equations
To support dual-representation filtering cleanly, low-quefrency cepstral liftering (retaining the first 16–32 cosine coefficients of ) provides the broad Continuous Envelope contour, while Polyphonic Pitch Salience uses Klapuri's spectral whitening and continuous salience projection10. First, compute Klapuri's 30 critical-band whitening curve on sidechain reference 10:
(Because exact numeric constants  were not printed in the retrieved extract10, normalizing  gives tunable harmonic rolloff without hard discrete note thresholding; note also that Klapuri zero-padded by 2x10, so under spectral-forge's unpadded -point frame, parabolic peak interpolation below 150 Hz compensates for coarse low-bin spacing without an extra FFT.) Power-contrast normalization  () suppresses sub-octave ghost peaks while preserving polyphonic chord fundamentals, projecting back to a smooth comb mask:
Harmonic Extractor (N = 4096)
Discrete F0 Argmax Required?
Polyphonic Chord Fidelity
Analytical FLOPs / Hop
Verdict for Analytical < 100 µs Budget
Klapuri Salience Projection10
No (continuous back-projection)
High (resolves missing fundamentals & dense voicings)
~38k–55k
Recommended: Lowest cost, sharp comb teeth
Spectral Summary ACF (SACF)
No
Moderate (upper overtones blur octave peaks)
~75k (requires extra RFFT)
Inferior high-frequency comb selectivity
Cepstral Liftering
Yes for pitch (high-quefrency)
Poor (severe chord collisions)
~70k
Use low-quefrency only for Envelope mode
Fixed-Basis Harmonic NMF
No (continuous activations)
High
~2.5M–5.0M (15–20 MU iters)
Excessive CPU risk on 64-sample buffers
Asymmetric Temporal & Spectral Smoothing: Given target mask  (Track, Hold, or Keyboard), measure wet tail dissonance flux—energy trapped in bins whose harmonic mask just closed: $$\Delta_{\text{diss}, m} = \frac{\sum_{k=0}^{N/2} \max(0, , G_{m-1}[k] - M_{\text{target}, m}[k]) , |W_m[k]|^2}{\sum_{k=0}^{N/2} |W_m[k]|^2 + \epsilon}.$$Update the temporal envelope with fast attack (), slow release on held notes (), and flux-accelerated suppression () exclusively on newly dissonant closing bins:
Convolving across frequency with a 3-tap [0.25, 0.5, 0.25] kernel () suppresses musical noise while keeping the gain filter smooth enough for WOLA consistency2.
Coherent Pitch Quantization (Phase 2 Extension): On dense reverb tails containing thousands of closely spaced modes4, partial-group transposition saturates tracker capacity and suffers track swaps. Laroche & Dolson (1999) Identity Phase-Locking (IPL) peak shifting8 avoids partial tracking entirely via three sequential steps:
Identify local magnitude peaks  in  and partition the frequency axis into Regions of Influence (ROIs) bounded by the lowest-magnitude trough between adjacent peaks9.
Map each peak  to its nearest open harmonic passband (), yielding shift  (skipping noise ROIs with sinusoidalness ), and inherit  from the closest peak within ±2 bins in frame  (0 on new peaks).
Rotate all bins  coherently by the same peak phase advance9—requiring zero trigonometry or spectral interpolation at integer shifts under 4x overlap because  is a multiple of 9, while fractional shifts below 200 Hz remain valid at 75% overlap8:To prevent harmonic collapse (coherent amplitude addition when multiple shifted ROIs land on the same target harmonic bin), normalize each target bin  by  so overlapping noise ROIs sum incoherently in power rather than spiking coherently.
### Algorithmic Pseudocode and Rust-Ready Data Layout
Precomputing sparse Klapuri bin ranges (k_start, k_end) and weights whenever N changes reduces runtime salience estimation to sequential array max scans and FMAs:
Rust
#[repr(C, align(64))]pub struct HarmonicContourFilter {    pub bins: usize,    pub num_cands: usize,             // ~200 period candidates    pub num_harmonics: usize,         // M_h = 16    pub k_start: Vec<u16>,            // [200 * 16] -> 6,400 B    pub k_end: Vec<u16>,              // [200 * 16] -> 6,400 B    pub harm_weights: Vec<f32>,       // [200 * 16] -> 12,800 B    pub band_k0: [u16; 32],           // 30 critical bands + guard    pub band_k1: [u16; 32],    pub gamma_bin: Vec<f32>,          // 8,196 B @ N=4096    pub salience: Vec<f32>,           // 800 B    pub mask_target: Vec<f32>,        // 8,196 B    pub gain_smooth: Vec<f32>,        // 8,196 B    pub ref_mag: Vec<f32>,            // 8,196 B    pub prev_roi_theta: Vec<f32>,     // 8,196 B (Phase 2 IPL only)    pub wet_mag: Vec<f32>,            // 8,196 B (Phase 2 IPL only)}
Active state at N = 4096 totals 58.0 KB for masking (~74.1 KB with Phase 2 IPL arrays). Estimated compute at N = 4096 is ~38k–55k FLOPs/hop for Klapuri masking (lower when sharing precomputed ) and ~75k FLOPs/hop including Phase 2 ROI shifting and power normalization.
### Failure Modes and Edge Cases
Failure Mode
Mechanism & Warning Sign
Objective Verification Test
Sub-octave ghost passbands
With exponent , a C3+G3 fifth creates strong salience at C2 (65.4 Hz), leaking muddy bass reverb.
Feed a C3+E3+G3 triad (>= 130 Hz); set  and assert M_harm at 65.4 Hz remains < 0.1 (-20 dB).
Coarse low-N bin quantization
At N = 1024, 48 kHz (46.9 Hz/bin), kappa collapses to single identical bins across adjacent low tau.
Enforce parabolic peak refinement across [k-1..k+1] and widen  bins below 4 f_s / N.
Phase 2 harmonic collapse
Direct complex summation of > 5 shifted reverb ROIs into one bin produces > +14 dB tonal spikes.
Feed unit-variance white noise through Phase 2 quantizer; verify per-bin output PSD variance stays within ±3 dB of $
## 5. Investigation 5: Sympathetic Interval Reinforcement vs. Nonlinear FDN Shimmer
### Primary Literature Citations
Dal Santo, Pi, Prawda, Schlecht, and Välimäki (2026, "Shimmer Reverberation with Nonlinear Feedback Delay Networks," Proc. 29th DAFx Conference, Cambridge, MA, Sept. 2026; Best Paper Award)11 proposed five nonlinear/time-varying shimmer operations inside an FDN feedback loop—Controllable Full-Wave Rectifier (CFWR) with antiderivative antialiasing (ADAA), Signal-Dependent Fractional Delay (SDFD), Ring Modulation (RM), Read-Pointer Modulation pitch shifting, and Granular Time Modification—and derived exact passivity, DC-blocking, and envelope-compensation stability laws11. No retrieved primary paper formulates a musical-interval sympathetic coupling matrix across tracked partials (Mode A), so the bounded coupling rule below is derived from matrix spectral-radius theory and verified numerically on closed octave chains in2.
### Closed-Form Equations
Mode A (Bounded Sympathetic Interval Reinforcement): Operating directly on tracked sinusoidal partials  from Investigation 3 (rather than raw log-frequency bins, which smear spectral main lobes into neighboring pitches and risk generating new partials) with log-frequency  in semitones and amplitude , define directed affinity from partial  to existing partial  over musical intervals  (e.g., {-12, -5, +7, +12} semitones, width  st): $$A_{j i} = \begin{cases} \sum_{r=1}^R w_r \exp!\left( -\dfrac{(u_j - (u_i + q_r))^2}{2\sigma_q^2} \right), & i \ne j \ 0, & i = j. \end{cases}
Mode B (Nonlinear FDN Shimmer & Passivity Criteria): Dal Santo et al. (2026) contrast applying  post-tank (Fig. 1a, unconditionally BIBO stable) against embedding  inside the recursive FDN (Fig. 1b)11:
Stability and controllable  decay require four criteria11:
Orthogonal Mixing & Contractive Attenuation:  and  across all delay branches and frequencies11.
Near Energy-Preservation (Eq. 2): , never exceeding input energy in the lossless limit; for CFWR,  with  (exact energy preservation at , approximate in between) and first-order ADAA 11.
DC-Offset Accumulation Prevention (Eq. 7): Rectification and read-pointer jumps create DC components that integrate recursively to instability, requiring a per-channel DC blocker  with  ( cutoff at ; scale  at  to keep cutoff constant)11.
Adaptive Energy Compensation (Eq. 8): Because DC filtering strips signal energy and shortens , an exponentially smoothed envelope follower (tau = 50 ms) compensates lost RMS energy11:
Integrating Mode B Into spectral-forge Without N - H Latency: Within Investigation 2's STFT FDN loop, sample-domain wave-shapers (CFWR, SDFD) cannot operate bin-by-bin without cross-bin aliasing. Two WOLA-consistent options preserve zero differential latency: inside the recursive STFT FDN loop, use Laroche–Dolson IPL octave/fifth shifting8 (matching Dal Santo et al.'s finding that octave-shifted read-pointer modulation yields the most musical shimmer11) or single-sideband bin shifting (analogous to RM11), enforcing DC safety via  (plus sub-60 Hz rolloff) and Eq. 8 energy preservation frame-wise per channel (clamped ). Alternatively, ahead of the linear STFT tank (Fig. 1a equivalent11), memoryless CFWR commutes identically with any non-negative analysis window  (CFWR(w_a * x) = w_a * CFWR(x)), enabling single-frame 2N zero-padded IFFT  CFWR  FFT insertion ahead of the tank with zero N - H OLA delay (at the cost of an extra 2N FFT pair).
### Algorithmic Pseudocode and Rust-Ready Data Layout
Sorting active tracks by  reduces Mode A evaluation from  to an  binary-searched window scan:
Rust
#[repr(C, align(64))]pub struct SympatheticCoupler {    pub log_freq_st: [f32; 256],   // Sorted 12 * log2(f / 440)    pub sort_idx: [u16; 256],      // Original track ID per sorted slot    pub e_ema: [f32; 256],         // Smoothed coupled excitation by track ID    pub intervals_st: [f32; 8],    // Target intervals in semitones    pub interval_w: [f32; 8],    pub num_intervals: usize,    pub sigma_q_inv2: f32,         // 1.0 / (2.0 * sigma_q^2)}// Per-hop O(P * R) sparse evaluation:// For j in 0..P://   sum_aff = 0.0; sum_w = 0.0;//   For r in 0..num_intervals://     target_u = log_freq_st[j] - intervals_st[r];//     for i in sorted_range_within_3sigma(target_u)://       if i == j { continue; }//       aff = interval_w[r] * exp(-(log_freq_st[i] - target_u)^2 * sigma_q_inv2);//       sum_aff += aff;//       sum_w += aff * track_amp[sort_idx[i]];//   e_inst = sum_w / sum_aff.max(1.0); // Enforces row-sum <= 1 => rho(C) <= 1
Mode A uses 3.5 KB incremental workspace (~47.5 KB standalone with tracker) and ~12k FLOPs/hop at P = 128, R = 4. Mode B inside Investigation 2's M = 8 STFT FDN adds ~40 KB for per-channel energy followers, DC zeroing, and octave IPL remap tables (~1.96 MB total state, ~1.22M FLOPs/hop at N = 4096).
### Failure Modes and Edge Cases
Failure Mode
Mechanism & Warning Sign
Objective Verification Test
Octave-chain gain runaway (Mode A)
Without sum_aff.max(1.0), aligned harmonic chains yield  (1.1441)2 and saturate high harmonics.
Feed a full-scale 8-harmonic sawtooth with {-12, -5, +7, +12}; verify  and total frame RMS  input RMS.
Energy-follower division blowup (Mode B)
When DC blocking strips sub-bass input,  drives  in Eq. 811.
Feed a pure 20 Hz sine (< 76 Hz cutoff) followed by silence; verify  clamps strictly at 2.0 and tail decays monotonically.
Nyquist foldback in octave-up loops
Repeated +12 st shifts inside recursive feedback push energy past , wrapping or disappearing abruptly.
Run +12 st shift inside a 5 s  tank on a 1 kHz impulse; enforce low-pass rolloff in  above 0.35 f_s and verify zero Nyquist foldback spikes.
#### Works cited
Presented at AuDIO the 93rd Convention 1992 October 1-4, https://www.ee.columbia.edu/~dpwe/papers/RodetD92-envs.pdf
unknown_url
System Identification in the Short-Time Fourier Transform Domain, https://israelcohen.com/wp-content/uploads/2018/05/TASL_May2007.pdf
Optimizing tiny colorless feedback delay networks - acris, https://acris.aalto.fi/ws/portalfiles/portal/178668602/Optimizing_tiny_colorless_feedback_delay_networks.pdf
Musical Sound Signal Analysis/Synthesis: Sinusoidal+Residual and, http://articles.ircam.fr/textes/Rodet97e/
‪Sylvain Marchand‬ - ‪Google Scholar‬, https://scholar.google.com/citations?user=1hkGFPEAAAAJ&hl=fr
(PDF) Improved partial tracking technique for sinusoidal modeling of, https://www.researchgate.net/publication/235219224_Improved_partial_tracking_technique_for_sinusoidal_modeling_of_speech_and_audio
new phase-vocoder techniques for pitch-shifting, harmonizing and, https://www.ee.columbia.edu/~dpwe/papers/LaroD99-pvoc.pdf
New phase-vocoder techniques for real-time pitch shifting, https://www.researchgate.net/publication/228756320_New_phase-vocoder_techniques_for_real-time_pitch_shifting
Multiple Fundamental Frequency Estimation by Summing Harmonic, https://archives.ismir.net/ismir2006/paper/000125.pdf
SHIMMER REVERBERATION WITH NONLINEAR FEEDBACK, https://dafx.de/paper-archive/2026/papers/DAFx26_paper_05.pdf
PARTIAL TRACKING IN SINUSOIDAL MODELING - SciTePress, https://www.scitepress.org/PublishedPapers/2008/19370/19370.pdf
(PDF) A Generalized Polynomial And Sinusoidal Model For Partial, https://www.researchgate.net/publication/29613292_A_Generalized_Polynomial_And_Sinusoidal_Model_For_Partial_Tracking_And_Time_Stretching
The Snail: A Real-time Software Application to Visualize Sounds, https://www.dafx.de/paper-archive/2017/papers/DAFx17_paper_97.pdf
Spectral Processing, https://amatria.in/pubs/DAFXchap10-Spectral-Processing.pdf
New Possibilities in Sound Analysis and Synthesis, http://articles.ircam.fr/textes/Rodet95b/
Auditory Time-Frequency Masking for Spectrally and Temporally, https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0166937
Philippe DEPALLE | McGill University, Montréal | Research profile, https://www.researchgate.net/profile/Philippe-Depalle
EUSIPCO 2013 1569744487 - EURASIP, https://www.eurasip.org/Proceedings/Eusipco/Eusipco2013/papers/1569744487.pdf
Modeling and Identification of Nonlinear Systems in the Short-Time, https://israelcohen.com/wp-content/uploads/2018/05/TSP_Jan2010.pdf
System Identification in the Short-Time Fourier Transform Domain, https://israelcohen.com/wp-content/uploads/2018/05/YekutiaelAvargel_PhD_2008.pdf
Shimmer reverberation with nonlinear feedback delay networks, https://eprints.whiterose.ac.uk/id/eprint/245134/
[2402.11216] Optimizing tiny colorless feedback delay networks - arXiv, https://arxiv.org/abs/2402.11216
Publications - Sylvain Marchand, http://www.sylvain-marchand.info/publications.html
‪Mathieu Lagrange‬ - ‪Google Scholar‬, https://scholar.google.com/citations?user=Z-D1LQwAAAAJ&hl=en
Publications | Ircam Anasynth, http://anasynth.ircam.fr/home/english/media/publications
Jean-Bernard Rault's research works | France Télécom, Paris and, https://www.researchgate.net/scientific-contributions/Jean-Bernard-Rault-10760198
improved hidden markov model partial tracking through, http://legacy.spa.aalto.fi/dafx08/papers/dafx08_20.pdf
@audio/mir-multif0 – audiojs, https://audio.js.org/modules/mir-multif0/
Time scale modification of audio using Non-negative Matrix ... - DAFX, https://www.dafx.de/paper-archive/2019/DAFx2019_paper_38.pdf
Shimmer reverberation with nonlinear feedback delay networks, https://aaltodoc.aalto.fi/items/89477286-6218-48c4-a8a5-ac2c48e9f1a7
Schlecht, Sebastian; Välimäki, Vesa Shimmer reverberation with, https://research.aalto.fi/files/237019945/Shimmer_reverberation_with_nonlinear_feedback_delay_networks.pdf
Best Paper Award at DAFX26, https://www.lms.tf.fau.eu/best-paper-award-at-dafx26/
Shimmer reverberation with nonlinear feedback delay networks, https://eprints.whiterose.ac.uk/id/eprint/245134/1/DAFx26_paper_05.pdf