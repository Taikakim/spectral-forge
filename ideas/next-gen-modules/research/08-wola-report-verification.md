<!-- Imported research report. Text extracted automatically from the original file; tables are flattened one cell per line and equation images are missing. -->

**Source file:** `Spectral Forge DSP Verification.docx` (external deep-research agent, kept outside the repo)  
**Brief:** `briefs/2026-11-21-01-wola-report-verification-brief.md`  
**Imported:** 2026-11-22  
**Status:** CURRENT — corrections to 07. Klapuri α/β were left unverified here; resolved from the paper in the digest.  
**Digest:** `12-digest-2026-11.md`

---

# Verification Audit of the Spectral Forge WOLA Architecture Report
This audit verifies all eight claims from the November 2026 WOLA resynthesis, reverberation, and harmonic-filtering proposal against primary full-text papers and independent mathematical checks tailored to Spectral Forge's fixed STFT engine (periodic Hann analysis and synthesis, 4× overlap with H = N/4, N ∈ {512, 1024, 2048, 4096, 8192, 16384}, zero extra latency, and zero audio-thread allocations)1. Across the eight items, one core claim is directly contradicted (Item 3's 0.5 bins/hop instantaneous-frequency alias limit), two primary-literature citations are confirmed with major STFT-porting caveats (Items 6 and 7), four rely on self-derived extensions beyond published literature that require strict bounds to prevent audible artefacts (Items 1, 2, 4, and 5), and one primary constant pair remains unverified in the retrieved excerpt (Klapuri's numerical α and β in Section 3, which must be read directly from the linked open-access PDF before hard-coding)3.
Four implementation hazards would cause audible artefacts or instability if shipped verbatim from the prior report: (1) clamping Kalman partial velocity at 0.45 bins/hop fractures vibrato and glissando tracking at N ≥ 1024 because musical chirp rates in bins/hop scale as N²4; (2) using the unclamped first-order Taylor-moment FM kernel (−W₀″) inflates frame-edge envelopes by +2.98 dB at 0.50 bins/hop and +12.24 dB at 2.00 bins/hop4; (3) optimizing a 7-term COLA splat kernel for −107 to −109 dB stopband sidelobes at f_stop = 5.0 bins and truncating to K = 9 bins degrades realized OLA amplitude ripple by 29.2 dB (from −97.3 dB to −68.1 dB)4; and (4) porting Dal Santo et al.'s time-domain DC blocker and raw envelope-ratio gain (Eqs. 7–8) directly across STFT hops high-passes bin envelopes and risks divide-by-zero gain blow-up inside feedback loops5.
## Master Verification Matrix
Item
Verdict
Primary Reference & Equations
Audible Artefact Risk (As-Is)
Required Design Change
1. Non-stationary Hann sinusoid spectrum & Taylor-moment splat
Unsupported-but-plausible (small chirps only); Unsupported-and-doubtful unclamped above 0.50 bins/hop
Marchand & Depalle (DAFx 2008, Eqs. 1–4, 28, PDF); Marchand (EUSIPCO 2013, Eqs. 2–5, PDF); Depalle & Hélie (WASPAA 1997, Eqs. 12–14)6
High. Unclamped −W₀″ FM term inflates time-domain envelope by +2.98 dB at 0.50 bins/hop and +12.24 dB at 2.00 bins/hop (L2 error −3.07 dB, worse than stationary)4
Retain quadrature j factors on both W₀′ and −W₀″; smoothly saturate/taper FM sweep so effective |c| ≤ 0.25–0.35 bins/hop (+0.96 dB blow-up at 0.25 bins/hop) and fall back to stationary splat on fast glides4.
2. Joint COLA cosine splat kernel with fixed Hann synthesis
Unsupported-but-plausible (Hann at f_stop = 4.5); Contradicted (root-Hann exact COLA & −107 dB at K = 9)
Rodet & Depalle (AES 1992); Freed, Rodet & Depalle (ICMC 1993)9; no published joint-COLA splat paper found10
High if f_stop = 5.0 used at K = 9. Chasing −107 to −109 dB sidelobes collapses K = 9 OLA ripple to −68.1 dB (vs. −97.3 dB at f_stop = 4.5). Unconstrained 4-term Blackman-Harris gives −34.26 dB buzz4
Enforce 2a₄ = a₃ + a₅ (b₄ = 0) with periodic Hann at f_stop = 4.5 bins (−97.89 dB sidelobe, −97.3 dB K = 9 OLA ripple; M = 5 gives −95.99 dB / −96.3 dB)4. Disregard root-Hann claim.
3. Phase-difference IF alias limit & 0.45 bins/hop clamp
Contradicted
Laroche & Dolson (WASPAA 1997, Eqs. 1–3; IEEE TSAP 1999)11; Lagrange & Marchand (JAES 2007)13; Puckette & Brown (IEEE TSAP 1998)15
Severe. Report conflates static offset (±N/(2H) = ±2.0 bins) with chirp rate. A 0.45 bins/hop clamp fractures violin vibrato upper partials at N ≥ 1024 and all glides at N ≥ 20484
Remove fixed 0.45 bins/hop clamp; express Kalman velocity bounds in Hz/s (or octaves/s). Evaluate phase-difference IF at the midpoint bin (38–57% less bias) with log-magnitude parabolic fallback when |c| > 0.75 bins/hop4.
4. Partial-tracking cost function & Kalman + Hungarian
Unsupported-but-plausible (causal Kalman + Hungarian); Contradicted if claiming Lagrange 2003/2007 is causal
Lagrange et al. (DAFx 2003, Eqs. 3–16, PDF)17; Lagrange et al. (IEEE TASLP 2007, paywalled)18; Neri & Depalle (DAFx 2018)20
Moderate (latency violation). DAFx 2003 uses 4-frame "zombie" back-fill lookahead, and the authors' AES 2004/TASLP 2007 lineage uses future frames—forbidden by Spectral Forge1
Use strictly causal Neri & Depalle (DAFx 2018) midpoint-continuity Hungarian assignment with dummy birth/death costs20 paired with a causal 2-state Kalman predictor and zero back-filling.
5. Psychoacoustic SMR pruning & hysteresis
Confirmed (SMR & Bark slopes); Unsupported-but-plausible (hysteresis)
Pampin (ATS 2004, PDF)21; Lagrange & Marchand (DAFx 2001)22; ISO/IEC 11172-3 & 13818-3 (MPEG-1 Models 1/2)23
Moderate. Hard binary pruning (even with hysteresis) clicks whenever a marginal partial cuts off abruptly on a single frame
Use asymmetric Bark slopes (+25 to +27 dB/Bark downward; −10 dB/Bark or level-dependent −(17 − 0.15L) dB/Bark upward)21, pairing SMR hysteresis with a 1–2 hop fade-out or 6 dB soft knee.
6. Crossband STFT filtering energy (P = 0/1/2/3)
Confirmed mathematically; Unsupported as a published table in Avargel & Cohen
Avargel & Cohen (IEEE TASLP 2007, Eqs. 7–11, PDF); Avargel & Cohen (IEEE TSP 2010, PDF)25
Low-to-Moderate. Exact values are 48.11% / 95.25% / 99.91% / 99.9915%, but 99.91% at P = 2 leaves a −30.59 dB white-LTI residual (−44.93 dB tone NMSE)4
Keep P = 2 strictly in the feedforward early diffuser—never inside the FDN feedback loop where −31 to −45 dB error compounds; consider P = 3 (−51.05 dB tone NMSE) if pure-tone transparency is prioritized4.
7. Nonlinear FDN shimmer (Dal Santo et al., DAFx 2026)
Confirmed (Eqs. 2, 7, 8 verbatim); Unsupported-and-doubtful for direct STFT porting
Dal Santo et al. (DAFx 2026, Eqs. 1–4, 7–8, PDF)5
Severe if ported naively. Paper is strictly time-domain; running Eq. 7 across hops high-passes bin envelopes, and raw Eq. 8 () divides by zero on silence5
Remove DC in STFT by zeroing bin k = 0 (never an IIR across hops). Replace Eq. 8 with a regularized Parseval frame-energy ratio clamped to g_env ≤ 1.0 inside the FDN loop.
8. Klapuri (ISMIR 2006) salience constants
Confirmed (Eqs. 1–4, 7; ν = 0.33; filterbank & grid); Unverified (numerical α, β cut off in excerpt)
Klapuri (ISMIR 2006, Eqs. 1–4, 7, PDF)3
High at N ≤ 1024. Without Klapuri's 93 ms 2× zero-padded frame, N = 512 leaves 1/30 bands empty (divide-by-zero in whitening) and merges 50 Hz harmonics into 0.53 bins4
Read exact α, β from Section 3 of 000125.pdf (or Essentia's multipitchklapuri.cpp27); evaluate salience on existing IF-refined peaks1, floor empty bands, and enforce f₀_min(N) ≥ max(40 Hz, 2.5 f_s / N).
## Item 1: Non-Stationary Sinusoid Spectra Under a Hann Window
Verdict: Unsupported-but-plausible as a self-derived small-chirp special case; unsupported-and-doubtful above 0.50 bins/hop without clamping. None of the five cited papers provides a closed-form Hann-windowed spectrum for frequency-domain additive synthesis (splatting). All five address parameter estimation/analysis rather than synthesis, and those modeling AM/FM adopt an exponential amplitude model rather than a linear one6.
In Marchand & Depalle (DAFx 2008) (open-access PDF), a single non-stationary partial centered at t = 0 is modeled by Eq. (2) with a degree-1 log-amplitude polynomial  and a degree-2 phase polynomial 7:
Under the STFT defined in Eq. (3) and Eq. (28), the complex amplitude  is multiplied by the exact spectral kernel of Eq. (4)7:
Marchand & Depalle explicitly state that an analytic closed-form evaluation of  exists for a Gaussian window, not a Hann window, and do not discuss spectral splatting7. Marchand (EUSIPCO 2013) (open-access PDF) likewise treats analysis only, simplifying Eq. (2) and Eq. (5) to stationary frequency with exponential AM ()8. Depalle & Hélie (WASPAA 1997) models stationary sinusoids and uses a first-order Taylor expansion of the window transform W around a rough frequency estimate in Eqs. (12)–(14) purely to linearize iterative least-squares analysis, paired with custom zero-sidelobe windows A(a, b)6. Hamilton, Depalle & Marchand (WASPAA 2009) and Hamilton & Depalle (ICASSP 2012) remain behind IEEE paywalls; secondary bibliographic verification confirms both exclusively compare derivative and reassignment parameter estimators rather than spectral synthesis28.
### Sanity Check of the First-Order Taylor-Moment Kernel
Evaluating the prior report's (W₀, W₀′, −W₀″) kernel on a centered periodic Hann window  for u ∈ [−0.5, 0.5) shows that it is a first-order Taylor expansion of  under linear AM and small linear FM4. Setting —where α = 4c is the total frequency sweep in bins across the N-sample frame for chirp rate c bins/hop at H = N/4—and replacing  while dropping the  cross-term yields4:
where  and 4.
Two implementation hazards follow directly from this derivation. First, because W₀(Δf) is real and even, W₀′(Δf) is real and odd, and −W₀″(Δf) is real and even, both the AM correction (+j(a₁/2π)W₀′) and the FM correction (−j(a₀α/4π)W₀″) are purely imaginary (90° in quadrature with the carrier phase )4; omitting the j factor on either table produces severe phase distortion rather than AM/FM synthesis. Second, replacing unit-modulus  with  inflates the synthesized amplitude envelope by  toward the frame edges4. Direct simulation on a Hann-windowed chirp (N = 1024, H = 256) shows that while the Taylor-moment kernel cuts L2 spectral error by 25.3 dB at c = 0.10 bins/hop (−53.11 dB vs. −27.82 dB stationary) and 17.3 dB at c = 0.25 bins/hop (−37.22 dB vs. −19.88 dB, +0.96 dB edge blow-up), it degrades rapidly by c = 0.50 bins/hop (+2.98 dB edge blow-up, −25.28 dB L2 error), reaches +6.94 dB blow-up (−13.63 dB error) at c = 1.00 bins/hop, and performs worse than stationary splatting at c = 2.00 bins/hop (−3.07 dB vs. −3.33 dB, with +12.24 dB edge blow-up)4. At c = 4.00 bins/hop, L2 error explodes to +4.72 dB (172.2% relative error) with +18.07 dB gain inflation4.
Design change: Keep the (W₀, jW₀′, −jW₀″) tables for small-to-moderate modulation, but apply a smooth gain taper or saturation on the FM sweep parameter so effective |c| ≤ 0.25–0.35 bins/hop (where edge blow-up remains around +0.96 dB at 0.25 bins/hop and well below the +2.98 dB level seen at 0.50 bins/hop)4. For partials sweeping faster than 0.50 bins/hop, smoothly fade out the −jW₀″ correction rather than letting it amplify frame edges.
## Item 2: FFT⁻¹ Synthesis With a Fixed, Non-Removable Synthesis Window
Verdict: Unsupported-but-plausible for periodic Hann at f_stop = 4.5 bins; contradicted on root-Hann exact COLA and on achieving −107 dB sidelobes at K = 9. Classic FFT⁻¹ additive synthesis—Rodet & Depalle (AES 1992) and Freed, Rodet & Depalle (ICMC 1993) (conference PDFs paywalled/unavailable open-access; verified via secondary reviews2)—synthesizes windowed partials via IFFT and divides out the splat window in the time domain after the IFFT. Spectral Forge cannot divide out the window because Master unconditionally applies periodic Hann to every slot's output1. No published paper was found designing a frequency-domain splat kernel jointly with a fixed synthesis window to enforce 4× COLA; Klingbeil's dissertation (2009, PDF) similarly notes that inverse-FFT synthesis remains an open research area10.
### Mathematical Verification of the 7-Term Cosine Kernel and the K = 9 Truncation Trap
Let the splat kernel's time-domain window be an M-term cosine series  on u ∈ [0, 1), multiplied by Master's periodic Hann window 4. The effective synthesis window  has cosine harmonics:
For exact 4× COLA at H = N/4,  is constant if and only if every multiple-of-4 harmonic vanishes (b₄ = b₈ = b₁₂ = ⋯ = 0)4. This explains why an unconstrained 4-term Blackman-Harris splat kernel (M = 4) fails audibly under Master's Hann window: its nonzero a₃ creates , yielding a 1.94% (−34.26 dB) COLA amplitude ripple—an audible frame-rate AM buzz at f_s / H4. Conversely, a standard 3-term Blackman window (M = 3) has maximum product harmonic k = 3 and achieves exact COLA (8.29 × 10⁻¹⁶ ripple), albeit with weaker stopband sidelobes4.
For a 7-term cosine kernel (M = 7, a₀…a₆) multiplied by periodic Hann, the highest harmonic of p(u) is k = 7, making k = 4 the sole multiple of 44. Imposing the single linear constraint 2a₄ = a₃ + a₅ (b₄ = 0) yields exact continuous COLA to double-precision machine epsilon (1.08 × 10⁻¹⁵, −299.4 dB)4. However, minimax linear-programming verification across stopband edges f_stop ∈ {4.5, 5.0} and direct K = 9 bin truncation tests at the worst-case half-bin frequency (f₀ = k₀ + 0.5) expose two material discrepancies in the prior report's claims4:
Why does the −107 dB claim break down at K = 9? For a K = 9 bin splat centered on the nearest integer bin k₀ = round(f₀) (bins [k₀ − 4, k₀ + 4]), a partial at half-bin offset f₀ = k₀ + 0.5 places the first omitted bin at |Δf| = 4.5 bins4. Minimizing sidelobes beyond f_stop = 4.5 yields −97.89 dB at M = 7 (coefficients a₀…a₆ = [1.0, −1.299029, 0.305004, −0.003275, −0.001629, 0.000018, 0.000016]) and a realized K = 9 OLA amplitude ripple of −97.3 dB (L2 truncation error −81.46 dB)4. Reaching −107 to −109 dB requires relaxing the stopband edge to f_stop = 5.0 bins (−107.21 dB at M = 5; −108.98 dB at M = 7), which pushes mainlobe skirt energy past 4.5 bins; truncating that kernel to K = 9 clips the skirt and collapses realized OLA ripple to −68.1 dB (L2 error −71.14 dB)4. Achieving −107 dB cleanly requires widening the splat to K = 10 or K = 11 bins.
Second, cancelling b₄ = 0 does not give exact COLA for root-Hann: root-Hann  has an infinite cosine Fourier series (,  for r ≥ 1), leaving nonzero b₈, b₁₂, … harmonics and a −99.4 dB (1.07 × 10⁻⁵) continuous COLA ripple even before truncation4. Constraining both b₄ = b₈ = 0 sacrifices 4.4 dB of sidelobe suppression (to −96.91 dB) while still leaving b₁₂ nonzero4. Because Spectral Forge uses periodic Hann rather than root-Hann1, use the M = 7 (or nearly identical M = 5, −95.99 dB sidelobe / −96.3 dB OLA ripple) periodic-Hann kernel designed strictly for f_stop = 4.5 bins4.
## Item 3: Instantaneous-Frequency Alias Limit and Kalman Velocity Clamp
Verdict: Contradicted. The prior report's claim that phase-difference instantaneous frequency (IF) "aliases if drift exceeds 0.5 bins/hop" and its resulting 0.45 bins/hop Kalman velocity clamp conflate static frequency-offset phase wrapping, bin-crossing rate, and chirp-induced mainlobe exit2.
In standard phase-vocoder theory—analyzed across Laroche & Dolson (WASPAA 1997, Eqs. 1–3; IEEE TSAP 1999)11, Puckette & Brown (IEEE TSAP 1998)15, and Lagrange & Marchand (JAES 2007)13 (note that Laroche & Dolson's open-access WASPAA 1999 PDF skips phase-unwrapping formulas in favor of peak phase-locking33)—the heterodyned phase increment at bin k over hop H is wrapped to the principal argument , yielding the IF estimate in bins:
Under Spectral Forge's 4× overlap (H = N/4), the two distinct physical limits are much wider than 0.5 bins/hop. First, for a static frequency offset,  gives an unambiguous frequency range of  from bin center k—confirming your calculation and refuting the 0.5-bin figure (which applies only to non-overlapping H = N frames)2. Second, for a linear chirp sweeping c bins/hop, the two-frame phase difference measures the midpoint frequency f_mid = f_m − c/24. Evaluated at the current peak bin k₁ = round(f_m), , so phase wrapping does not occur until |c| ≥ 3.0 bins/hop4. The tighter dynamic limit arises from Hann mainlobe overlap: a periodic Hann window hits its first null (and a π phase flip in the first sidelobe) at ±2.0 bins, so  pushes bin k₁ out of the previous frame's mainlobe once |c| ≥ 1.5 bins/hop4. Direct simulation at N = 1024, H = 256 confirms zero aliasing at 0.50 bins/hop: worst-case error across all fractional bin positions is 0.079 bins at c = 0.45 and 0.101 bins at c = 0.50, growing smoothly to 0.487 bins at c = 1.00 and 0.852 bins at c = 1.504. Evaluating the phase difference at the midpoint bin k_mid = round(f_mid) reduces worst-case chirp bias by 38–57% across 0.50–1.50 bins/hop (0.063 vs. 0.101 bins at c = 0.50; 0.230 vs. 0.487 bins at c = 1.00; 0.370 vs. 0.852 bins at c = 1.50)4.
### Why the 0.45 Bins/Hop Clamp Ships a Severe Bug Across Spectral Forge's FFT Sizes
For any musical pitch rate R = df/dt in Hz/s, the chirp rate in bins/hop at H = N/4 scales quadratically with FFT length:
Doubling N quadruples the partial's per-hop bin drift4. The compound chart below links this N² scaling directly to both Item 3's clamp and Item 1's Taylor-moment breakdown.
At N = 2048 (48 kHz), ordinary 6 Hz ±50-cent violin vibrato moves the 5th harmonic at 1.132 bins/hop and the 10th harmonic at 2.265 bins/hop; at N = 4096, even the 440 Hz fundamental reaches 0.906 bins/hop4. A hard 0.45 bins/hop Kalman clamp will force partials to lose track and break into continuous birth/death transients, causing audible warbling and zipper artefacts.
Design change: Remove the fixed 0.45 bins/hop clamp. Parameterize Kalman maximum frequency velocity in physical units (Hz/s or octaves/s, scaled to bins/hop via N² / (4 f_s²)). For fast-moving partials (|c| > 0.75 bins/hop), evaluate the two-frame phase difference at the Kalman-predicted midpoint bin k_mid4, and fall back to single-frame quadratic log-magnitude peak interpolation whenever phase-IF disagrees with peak-bin motion by more than 0.75 bins so mainlobe-exit wraps never corrupt the Kalman state. (Single-frame reassignment IF , Marchand 2013 Eq. 168, eliminates hop-to-hop mainlobe exit altogether, but would require adding a second derivative-window FFT outside Spectral Forge's current single-Hann slot interface1.)
## Item 4: Partial-Tracking Cost Function and Kalman + Hungarian Assignment
Verdict: Unsupported-but-plausible for strictly causal Kalman + connected-component Hungarian; contradicted if claiming Lagrange et al. (2003/2007) is strictly causal.
Primary full-text verification of Lagrange, Marchand, Raspaud & Rault (DAFx 2003) (open-access PDF) shows that it does not employ a weighted multi-term cost matrix17. Instead, it extends the McAulay–Quatieri nearest-frequency threshold (Eq. 3: ) by replacing f_p(k) with an auto-regressive linear prediction  trained on past frames17:
The paper compares Autocorrelation (Eq. 5), Covariance (Eq. 6), and Burg's recursive method (Eqs. 7–16, minimizing average forward/backward prediction error power via reflection coefficients r_k), using boundary reflection x(−i) = 2x(0) − x(i) for newly born tracks17. Rather than weighting frequency and amplitude inside a joint cost function, greedy matching is scheduled in order of decreasing overall amplitude (the cumulative sum of peak amplitudes along each partial) so dominant tracks claim peaks first17.
Crucially, this LP-tracking lineage is not strictly causal. In DAFx 2003, unmatched partials enter a "zombie" state for up to 4 consecutive frames; if reacquired within 4 frames, the tracker back-fills and interpolates the missing intermediate frames—introducing a 4-frame lookahead17. Lagrange, Marchand & Rault (IEEE TASLP 2007, Vol. 15, No. 5, pp. 1625–1634) is paywalled, so its exact equation numbers and weights could not be extracted from open-access full text; however, bibliographic records and abstracts of the authors' intervening AES 2004 / ICASSP 2005 / TASLP 2007 papers confirm that their polyphonic enhancement builds on future trajectory exploration (searching backward over future frames to select maximum-probability continuations), which likewise violates Spectral Forge's zero-extra-latency constraint1.
### Published Precedent for Real-Time Causal Hungarian Partial Tracking
No primary audio partial-tracking paper was found pairing a 2-state Kalman filter with connected-component Hungarian assignment (Kalman + Hungarian is standard in video/radar multi-object tracking such as SORT34, while Kalman filters appear separately in audio pitch and beat tracking37). However, Neri & Depalle (DAFx 2018) ("Fast Partial Tracking of Audio with Real-Time Capability through Linear Programming") directly validates strictly causal, frame-to-frame Hungarian assignment for real-time audio partial tracking20. Neri & Depalle link peaks between consecutive frames k − 1 and k via the Hungarian algorithm on a bipartite graph augmented with dummy variables for births and deaths, deriving assignment costs from midpoint continuity constraints on the short-term non-stationary sinusoidal model parameters20.
Design change: Retain the prior report's strictly causal connected-component Hungarian solver (partitioning the bipartite graph into isolated frequency clusters bounds worst-case CPU cost using preallocated scratch buffers). Adopt Neri & Depalle (DAFx 2018)'s explicit dummy birth/death cost formulation and midpoint-continuity matching costs20, drive prediction with the causal 2-state Kalman filter (using Hz/s velocity limits per Item 3), and forbid retrospective "zombie" back-filling—occluded partials should coast causally with decaying amplitude or fade out cleanly.
## Item 5: Psychoacoustic Pruning of Partials, Spreading Slopes, and Hysteresis
Verdict: Confirmed for SMR pruning and asymmetric Bark spreading slopes; unsupported-but-plausible for pruning hysteresis.
Primary literature establishes Bark-scale Signal-to-Mask Ratio (SMR) pruning for sinusoidal resynthesis and audio coding, though none of the surveyed systems publishes Schmitt-trigger hysteresis on SMR21:
System / Standard
SMR Partial Pruning
Downward Slope (Lower Freq)
Upward Slope (Higher Freq)
Hysteresis Published?
ATS — Pampin (2004) (PDF)21
Yes (guides tracking & post-pruning in dB SPL)
+27 dB/Bark
Shallower (asymmetrical)
No
Lagrange & Marchand (DAFx 2001)22
Yes (real-time pruning; Δ = −10 dB offset)
+27 dB/Bark
Asymmetrical (shallower)
No
MPEG-1 Model 1 (ISO/IEC 11172-3 / 13818-3)24
Masker decimation & global threshold
Steep lower skirt
Level-dependent:  for 1 ≤ dz < 8 Bark
No
MPEG-1 Model 2 / Triangular & Schroeder (WASPAA 1995 PDF)23
Subband SMR for coding
+25 dB/Bark (asymptotic)
−10 dB/Bark (asymptotic)
No
SMS (Serra 1997, PDF), Loris, SPEAR43
No SMR masking documented in retrieved sources
N/A
N/A
No
Because no retrieved primary source documents SMR hysteresis for sinusoidal tracks, the prior report's Bark-masking hysteresis is a self-derived engineering heuristic. It targets a genuine artefact—binary frame-by-frame toggling of tracks hovering near the masking threshold creates chirping "birdies"—but binary hysteresis alone still produces audible clicks whenever a track crosses the lower death threshold and vanishes instantaneously in a single hop.
Design change: Implement the confirmed asymmetric Bark slopes (+25 to +27 dB/Bark downward; −10 dB/Bark or level-dependent MPEG-1 Model 1 upward, with a −10 dB masker offset)21. Pair SMR hysteresis (e.g., activate above +2 dB SMR, deactivate below −4 dB SMR) with a 1–2 hop amplitude fade-out ramp—or replace hard switching with a continuous 6 dB soft-knee gain curve across −6 to 0 dB SMR.
## Item 6: Crossband STFT Filtering Energy (Avargel & Cohen)
Verdict: Confirmed mathematically; unsupported as a published percentage table in Avargel & Cohen.
Full-text inspection of Avargel & Cohen (IEEE TASLP, May 2007) (open-access PDF)—alongside Avargel & Cohen (IEEE TSP, Jan 2010) (PDF) and Avargel's 2008 PhD thesis (PDF)—confirms the exact STFT-domain LTI representation (Eq. 7) and crossband filter DTFT (Eq. 11, where K is FFT length and N is hop size in their notation)25:
with crossband filter length  (Eq. 10)26. Avargel & Cohen prove analytically that crossband energy decays as |p| grows due to shrinking spectral overlap between analysis window G and synthesis window Γ, but they do not publish numerical energy-capture percentages for P = 0, 1, 2, 3 under Hann/Hann 4× overlap26.
### Independent Verification and the Perceptual Residual Floor
For a white LTI impulse response (), Eq. (11) reduces to an exact analytical spectral-overlap integral: expected energy at crossband offset p is proportional to 4. Both this analytical integral and an exact time-domain STFT operator simulation averaged over all fractional delays d ∈ [0, H − 1] reproduce the prior report's figures to every quoted digit under periodic Hann/Hann 4× overlap: 48.11% (P = 0), 95.25% (P = 1), 99.91% (P = 2), and 99.9915% (P = 3)4.
Two practical findings stand out for Spectral Forge. First, periodic Hann/Hann actually captures more energy than root-Hann/root-Hann for P ≥ 2 (99.91% vs. 99.74%) because Hann's faster sidelobe roll-off concentrates crossband coupling more tightly4. Second, quoting 99.91% obscures the logarithmic audibility floor: 0.087% omitted energy equals −30.59 dB on a white LTI system, and −44.93 dB steady-state NMSE (−46.25 dB peak coloration/spurious tone) for a non-integer-bin sinusoid passed through a 12-tap velvet-noise diffuser4. While −45 dB is generally masked through a single feedforward early-reflection stage, placing a truncated P = 2 crossband operator inside an FDN feedback loop would compound aliasing on every recirculation.
Design change: Keep the P = 2 crossband early diffuser strictly feedforward (ahead of the integer-hop FDN) and consider P = 3 (−40.70 dB white-LTI residual / −51.05 dB tone NMSE) if CPU headroom allows for critical pure-tone material4.
## Item 7: Nonlinear FDN Shimmer (Dal Santo et al., DAFx 2026)
Verdict: Confirmed verbatim for Eqs. 2, 7, and 8; unsupported-and-doubtful for direct STFT-domain porting.
Full-text retrieval of Dal Santo, Pi, Prawda, Schlecht & Välimäki (DAFx 2026), "Shimmer Reverberation with Nonlinear Feedback Delay Networks" (Best Paper Award, DAFx 2026; open-access PDFs at DAFx archive, White Rose, and Aalto)5 confirms the prior report's equation citations verbatim5:
Eq. (2) — Approximate Block Energy-Preservation Condition:
Eq. (7) — DC-Blocking Filter (required for rectifying nonlinearities such as the Controllable Full-Wave Rectifier in Eq. 3 with antiderivative antialiasing in Eq. 4, pole 0.95 ≤ R ≤ 0.995)5:
Eq. (8) — Adaptive Energy Compensation Gain (envelope follower, e.g., τ = 50 ms)5:
The paper evaluates five strictly time-domain feedback nonlinearities: Controllable Full-Wave Rectifier (CFWR with ADAA), Signal-Dependent Fractional Delay (SDFD), Ring Modulation (scaled by ), Ring-Buffer Pitch Shifting (using power-complementary sin/cos crossfade windows , noted as producing the most musical effect and safest with octave shifts), and Granular Time Modification5. The paper does not discuss or propose any frequency-domain or STFT-domain realization5.
### Audible Artefact and Stability Traps When Porting to Spectral Forge's STFT Domain
Translating Eqs. (7) and (8) directly into Spectral Forge's per-hop STFT FDN introduces two severe failure modes. First, applying Eq. (7) recursively across hop index m on complex bin trajectories X(m, k) does not block audio DC—it high-passes the temporal amplitude envelope of every frequency bin, attenuating sustained tones and introducing metallic phasing. In the STFT domain, audio DC is explicitly bin k = 0 (plus any low-frequency leakage into bin k = 1). Second, the raw instantaneous ratio  in Eq. (8) diverges whenever y → 0 (during silence, zero-crossings, or octave-up shifts that push upper harmonics past Nyquist), injecting unbounded gain spikes into the FDN feedback matrix and risking runaway instability or NaNs.
Design change: Implement STFT-native shimmer inside the integer-hop FDN using phase-locked spectral octave/fifth bin remapping (or circular bin shifting for SSB shimmer), remove DC by zeroing bin k = 0 (and optionally attenuating k = 1), and replace Eq. (8) with a regularized, passivity-clamped Parseval frame-energy ratio:
smoothed across hops with τ ≈ 50 ms and strictly capped at g_max ≤ 1.0 (with ε set ~100 dB below full scale) so the nonlinear FDN loop remains strictly passive even when shifted energy exits above Nyquist.
## Item 8: Klapuri (ISMIR 2006) Salience Constants and STFT-Size Scaling
Verdict: Confirmed for Eqs. (1)–(4), (7), whitening exponent ν = 0.33, filterbank, and period grid; unverified for numerical α and β (absent from retrieved Section 3 excerpt).
From Anssi Klapuri (ISMIR 2006), "Multiple Fundamental Frequency Estimation by Summing Harmonic Amplitudes" (open-access PDF; Zenodo mirror), the verified equations and parameters are3:
Theoretical and Discrete Salience (Eqs. 1, 3, 4)—explicitly using magnitude spectra rather than power spectra (Footnote 1 notes clearly inferior F0 accuracy with power spectra)3:
Parametric Harmonic Weighting (Eq. 7)3:
Critical-Band Spectral Whitening (Eq. 2) uses 30 triangular critical-band filters (b = 1, …, 30) centered at  Hz (spanning edges c₀ = 26.0 Hz to c₃₁ = 6935.1 Hz, with band centers c₁ = 55.0 Hz through c₃₀ = 6204.3 Hz)3. Subband standard deviations  are compressed with ν = 0.33 via , linearly interpolated between c_b to yield γ(k), and applied as Y(k) = γ(k) X(k)3.
Period Grid and Frame Geometry: Klapuri uses a 93 ms Hanning-windowed frame zero-padded to 2× length (K), with candidate period spacing Δτ = 0.5 samples across 40–2100 Hz (optimization anchor points 30–2500 Hz)3.
Verification gap (explicitly flagged): While Eq. (7) is confirmed verbatim, the paper defers the trained numerical constants α and β to Section 3, which was omitted from the retrieved PDF excerpt3. Do not invent or approximate these constants—read the exact pair directly from Section 3 of https://archives.ismir.net/ismir2006/paper/000125.pdf and cross-check against Essentia's open-source implementation (https://github.com/MTG/essentia/blob/master/src/algorithms/tonal/multipitchklapuri.cpp) before hard-coding27.
### Architectural Failure Mode Across Spectral Forge's N ∈ {512 … 16384}
Because Spectral Forge slots receive a non-zero-padded frame at the user-selected N without extra latency1, applying Klapuri's fixed filterbank and Eq. (4) verbatim fails at small FFT sizes (evaluated at 48 kHz)4:
FFT Size N
Frame (ms)
Bin Width Δf (Hz)
Empty Klapuri Bands
Bands with ≤ 1 Bin
50 Hz Harmonic Spacing (bins)
100 Hz Harmonic Spacing (bins)
512
10.7
93.75
1 / 30
8 / 30
0.53 (unresolved)
1.07 (unresolved)
1024
21.3
46.88
0 / 30
2 / 30
1.07 (unresolved)
2.13 (marginal)
2048
42.7
23.44
0 / 30
0 / 30
2.13 (marginal)
4.27 (resolved)
4096
85.3
11.72
0 / 30
0 / 30
4.27 (resolved)
8.53 (resolved)
8192
170.7
5.86
0 / 30
0 / 30
8.53 (resolved)
17.07 (resolved)
16384
341.3
2.93
0 / 30
0 / 30
17.07 (resolved)
34.13 (resolved)
At N = 512, band b = 1 (c₀ = 26.0 Hz to c₂ = 87.2 Hz) contains zero non-DC FFT bins (k = 1 sits at 93.75 Hz), yielding σ₁ = 0 and γ₁ = σ₁⁻⁰·⁶⁷ = ∞—poisoning low-frequency whitening with NaN/Inf4. Simultaneously, harmonics of 50–100 Hz fundamentals sit closer than Hann's 2-bin mainlobe resolution, so Eq. (3) repeatedly sums the same smeared spectral lobe and hallucinates false sub-octave fundamentals.
Design change:
Floor σ_b with a positive noise constant ε and inherit γ_b from the lowest populated band whenever a triangular filter encloses zero bins.
Replace raw bin-windowed  with evaluation over Spectral Forge's existing IF-refined peak list1, recovering the frequency precision normally supplied by Klapuri's 2× zero-padding at zero extra FFT cost.
Enforce a resolution-aware lower F0 bound f₀_min(N) = max(40 Hz, 2.5 f_s / N)—corresponding to 234 Hz at N = 512, 117 Hz at N = 1024, 59 Hz at N = 2048, and 40 Hz at N ≥ 4096—so the harmonic contour mask never latches onto unresolved sub-bass lobes.
## Pre-Implementation Engineering Checklist
Before committing Rust code for these modules in Spectral Forge, execute the following six changes in priority order:
Remove the 0.45 bins/hop Kalman velocity clamp (Item 3): Express tracker velocity limits in physical pitch-rate units (Hz/s or octaves/s) scaled by N² / (4 f_s²), evaluate phase-IF at the midpoint bin (with parabolic log-magnitude fallback above 0.75 bins/hop disagreement), and verify lock on 6 Hz ±50-cent vibrato up to 4.4 kHz at N = 40964.
Clamp the Taylor-moment FM splat term and verify j signs (Item 1): Keep both W₀′ and −W₀″ in 90° quadrature (j) with , and smoothly saturate effective |c| ≤ 0.25–0.35 bins/hop so frame-edge envelope inflation stays bounded (+0.96 dB at 0.25 bins/hop vs. +2.98 dB at 0.50 bins/hop)4.
Bake the f_stop = 4.5 periodic-Hann COLA splat table (Item 2): Use the b₄ = 0 (2a₄ = a₃ + a₅) M = 7 (or M = 5) cosine table optimized for f_stop = 4.5 bins (−97.3 dB realized K = 9 OLA ripple), not an f_stop = 5.0 table (−68.1 dB ripple) and never unconstrained 4-term Blackman-Harris (−34.26 dB ripple)4.
Redesign STFT shimmer DC blocking and passivity clamping (Item 7): Zero bin k = 0 instead of running Eq. (7) across hops, and replace raw Eq. (8) with a regularized Parseval frame-energy ratio clamped to g_env ≤ 1.05.
Enforce strict causality, soft pruning, and feedforward diffusion (Items 4, 5, 6): Adopt Neri & Depalle (2018) dummy birth/death Hungarian costs with zero zombie back-filling20; pair Bark SMR hysteresis (+25–27 dB/Bark downward, −10 dB/Bark upward) with a 1–2 hop fade-out or 6 dB soft knee21; and keep the P = 2 crossband early diffuser strictly feedforward outside the FDN loop4.
Complete one manual constant lookup before coding Item 8: Retrieve the exact numerical α and β constants from Section 3 of Klapuri's open-access PDF (https://archives.ismir.net/ismir2006/paper/000125.pdf)3 (cross-checked against Essentia's multipitchklapuri.cpp27), and guard the 30-band whitening filterbank against empty low-frequency bands at N = 5124.
#### Works cited
_shared-context.md
2026-11-21-01-wola-report-verification-brief.md
Multiple Fundamental Frequency Estimation by Summing Harmonic, https://archives.ismir.net/ismir2006/paper/000125.pdf
unknown_url
SHIMMER REVERBERATION WITH NONLINEAR FEEDBACK, https://dafx.de/paper-archive/2026/papers/DAFx26_paper_05.pdf
Extraction Of Spectral Peak Parameters Using A Short-Time Fourier, https://www.researchgate.net/publication/2653258_Extraction_Of_Spectral_Peak_Parameters_Using_A_Short-Time_Fourier_Transform_Modeling_And_No_Sidelobe_Windows
http://legacy.spa.aalto.fi/dafx08/papers/dafx08_48.pdf
https://www.eurasip.org/Proceedings/Eusipco/Eusipco2013/papers/1569744487.pdf
Recent Research and Development at IRCAM, http://articles.ircam.fr/textes/Vinet99d/index.pdf
Spectral Analysis, Editing, and Resynthesis: Methods and Applications, https://www.klingbeil.com/data/Klingbeil_Dissertation_web.pdf
ON STRETCHING GAUSSIAN NOISES WITH THE PHASE, http://articles.ircam.fr/textes/Liao12a/index.pdf
(PDF) Phase-vocoder: about this phasiness business - ResearchGate, https://www.researchgate.net/publication/3714372_Phase-vocoder_about_this_phasiness_business
Estimating the Instantaneous Frequency of Sinusoidal Components, https://www.researchgate.net/publication/200806205_Estimating_the_Instantaneous_Frequency_of_Sinusoidal_Components_Using_Phase-Based_Methods
One-Step Discrete Fourier Transform-Based Sinusoid Frequency, https://www.mdpi.com/2624-599x/5/3/49
Research publications by Miller Puckette, https://msp.ucsd.edu/publications.html
Time-stretching using the instantaneous frequency Distribution and, https://www.semanticscholar.org/paper/Time-stretching-using-the-instantaneous-frequency-Lazzarini-Timoney/eeefb643c2535dd1e18a58ce543fbbecee1dac49
http://www.sylvain-marchand.info/Publications/dafx03.pdf
Publications - Sylvain Marchand, http://www.sylvain-marchand.info/publications.html
Jean-Bernard Rault's research works | France Télécom, Paris and, https://www.researchgate.net/scientific-contributions/Jean-Bernard-Rault-10760198
(PDF) Fast Partial Tracking of Audio with Real-Time Capability, https://www.researchgate.net/publication/343969012_Fast_Partial_Tracking_of_Audio_with_Real-Time_Capability_through_Linear_Programming
ATS: A System for Sound Analysis Transformation and Synthesis, https://dxarts.washington.edu/sites/dxarts/files/documents/wiki/ats_theory.pdf
(PDF) Real-Time Additive Synthesis of Sound by Taking Advantage, https://www.researchgate.net/publication/278762767_Real-Time_Additive_Synthesis_of_Sound_by_Taking_Advantage_of_Psychoacoustics
OBSERVATIONS ON AUDITORY EXCITATION AND MASKING, https://its.ntia.gov/publications/download/waspaa95.pdf
AUDIO ISO/IEC 13818-3 Second Edition - SRS, https://ossrs.io/lts/zh-cn/assets/files/ISO_IEC_13818-3-MP3-1997-8bbd47f7cd4e0325f23b9473f6932fa1.pdf
Modeling and Identification of Nonlinear Systems in the Short-Time, https://israelcohen.com/wp-content/uploads/2018/05/TSP_Jan2010.pdf
https://israelcohen.com/wp-content/uploads/2018/05/TASL_May2007.pdf
essentia/src/algorithms/tonal/multipitchklapuri.cpp at master - GitHub, https://github.com/MTG/essentia/blob/master/src/algorithms/tonal/multipitchklapuri.cpp
USING THE DISTRIBUTION DERIVATIVE METHOD TO MODEL, https://dafx26.mit.edu/assets/papers/DAFx26_paper_34.pdf
The Snail: A Real-time Software Application to Visualize Sounds, https://www.dafx.de/paper-archive/2017/papers/DAFx17_paper_97.pdf
Spectral Line Broadening with Transform Domain Additive Synthesis, https://www.researchgate.net/publication/2241036_Spectral_Line_Broadening_with_Transform_Domain_Additive_Synthesis
2. Additive Synthesis: Context and Development, https://www.njohnson.co.uk/pdf/drdes/Chap2.pdf
computer modelling of sound - transformation and synthesis, http://www.mp3-tech.org/programmer/docs/Masri_thesis.pdf
https://www.ee.columbia.edu/~dpwe/papers/LaroD99-pvoc.pdf
Estimating and Generating Human Motions from Interactions, https://publications.ri.cmu.edu/storage/publications/2025/09/jinkunc_phd_ri_2025.pdf
Inductive Graph Neural Networks for Passive Vision and Acoustic, https://theses.hal.science/tel-04991575v1/file/2024PRUMMEL222884.pdf
Identifying Small‐Displacement Stereotypical Behavior of Captive, https://pmc.ncbi.nlm.nih.gov/articles/PMC12511953/
Meinard Müller - Fundamentals of Music Processing, https://img.anfulai.cn/bbs/124421/Fundamentals%20of%20Music%20Proce_%20(Z-Library).pdf
Word Thesis Template 2018 - EURASIP, https://theses.eurasip.org/wp-content/uploads/al-radhi-mohammed-salah-high-quality-vocoding-design-with-signal-processing-for-speech-synthesis-and-voice-conversion.pdf
Rhythm and Transforms, http://sztrim.periszkopradio.hu/mami/tartalom/oktatasi_anyagok/2010-2011/pszichoakusztika/Rhythm%20and%20Transforms.pdf
Hybrid Audio Inpainting Approach with Structured Sparse ... - DAFX, https://www.dafx.de/paper-archive/2024/papers/DAFx24_paper_81.pdf
Psychoacoustic Model 1 Implementation | PDF | Decibel - Scribd, https://www.scribd.com/document/466883864/MPEG-psycho-acoustic-model
Perceptual Coding of Digital Audio - MP3-Tech.org, http://www.mp3-tech.org/programmer/docs/audiopaper1.pdf
Musical Sound Modeling With Sinusoids Plus Noise, http://www.mtg.upf.edu/system/files/publications/MSM-1997-Xserra_0.pdf
Sinusoids, noise and transients - MURAL - Maynooth University, https://mural.maynoothuniversity.ie/id/eprint/4523/1/thesis.pdf
System Identification in the Short-Time Fourier Transform Domain, https://israelcohen.com/wp-content/uploads/2018/05/YekutiaelAvargel_PhD_2008.pdf
Shimmer reverberation with nonlinear feedback delay networks, https://eprints.whiterose.ac.uk/id/eprint/245134/1/DAFx26_paper_05.pdf
Schlecht, Sebastian; Välimäki, Vesa Shimmer reverberation with, https://research.aalto.fi/files/237019945/Shimmer_reverberation_with_nonlinear_feedback_delay_networks.pdf
Aalto Acoustics Lab team wins Best Paper at DAFx 2026, https://www.aalto.fi/en/news/shimmering-success-aalto-acoustics-lab-team-wins-best-paper-at-dafx-2026
Multiple Fundamental Frequency Estimation by Summing Harmonic, https://zenodo.org/records/1416740