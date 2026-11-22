<!-- Imported research report. Text extracted automatically from the original file; tables are flattened one cell per line and equation images are missing. -->

**Source file:** `Spectral Forge Patent Landscape.docx` (external deep-research agent, kept outside the repo)  
**Brief:** `briefs/2026-11-21-02-patent-landscape-brief.md`  
**Imported:** 2026-11-22  
**Status:** CURRENT WITH CORRECTIONS — several statuses/dates are wrong or were later checked against claim text; see the digest. Engineering screen, not legal advice.  
**Digest:** `12-digest-2026-11.md`

---

# Technical Freedom-to-Operate Risk Map for Spectral Forge Mechanisms
As of 2026-11-21, none of the seven proposed Spectral Forge mechanisms is definitively blocked by a fully verified, all-elements-matched granted claim in the retrieved patent records, but Mechanisms 4, 5, 6, and 7 face substantial live-patent exposure or critical claim-verification gates that must be resolved before shipping code. Mechanisms 1 (STFT-domain additive resynthesis), 2 (causal partial tracking), and 3 (standalone Klapuri harmonic contour filtering) sit in the Clear / Low Risk tier because pre-2006 public-domain DSP anchors the core formulations and live adjacent patents exhibit clear architectural mismatches1, provided Sidechain and Keyboard-reverb couplings in Mechanism 3 respect strict boundaries6. Mechanism 4 (phase-locked pitch shifting) and Mechanism 5 (STFT-domain reverberation) fall under Proceed with Specific Design-Around—principally adhering to expired region-of-influence peak shifting (US6549884B1, expired 2019-09-21) for Mechanism 48 and uniform integer-hop delay lengths across bins without cross-bin phase synchronization for Mechanism 5 (US2017/0323632A1; US11079418B2/EP3271736B1)9. Mechanisms 6 (shimmer and nonlinear FDN feedback) and 7 (sympathetic resonance) carry the highest unmitigated exposure (High Risk / Avoid until gated clearances are completed), driven by compounding subband-FDN and transposition risk (US2017/0323632A1; EP4528728B1)11, the ~18-month unpublished-application blind spot surrounding DAFx-26 nonlinear FDN shimmer (published September 2026)2, and Yamaha's sympathetic-resonance filing (US2021/0074250A1) alongside Eventide's modal reverb application (US2021/0097964A1)7.
Scope and Evidence Caveat: This analysis is a technical freedom-to-operate (FTO) risk map, not legal advice2. While bibliographic data, abstracts, and selected specification excerpts were retrieved across US, EP, and WIPO records, full independent claim text and official USPTO/EPO expiry or maintenance-fee records were obtained for only a small subset of filings (notably Celemony US8022286B2, Creative US6549884B1, and pre-2006 prior art US4955057A and US2002/0067836A1)3. Where full Claim 1 language, assignee lines, or official expiration dates were absent from the retrieved patent records, those gaps are flagged explicitly as mandatory verification gates rather than inferred or computed2.
## Architectural Baseline and Temporal Cutoff Rules
Spectral Forge operates as a modular Rust CLAP plugin (nih-plug) executing entirely in the frequency domain across user-selectable FFT sizes N ∈ {512, 1024, 2048, 4096, 8192, 16384} with 4× overlap (H = N/4), periodic Hann analysis and synthesis windows (Hann² WOLA sum 1.5, normalization 2/(3N)), and zero allocation on the audio thread1. Modules process &mut [Complex<f32>] (N/2 + 1 bins) once per hop per channel (Linked, Independent, or Mid-Side), while a fixed Master stage executes the IFFT and synthesis window1. Consequently, Spectral Forge modules genuinely avoid independent-claim elements that mandate (i) sample-rate time-domain delay lines or digital waveguides, (ii) multi-frame lookahead (reported latency is fixed at N samples with no secondary OLA stage), or (iii) encoded codec bitstream parsing1. However, modules do retain multi-hop spectral state—specifically ring buffers of up to 16 s of past spectra, a 1-hop feedback delay across the inter-slot routing matrix, and integer-hop FDN frame delays—so Spectral Forge does plausibly read on generic claim elements reciting a "delay line," "delay element," or transform/subband-domain feedback delay loop1.
Relative to the 2026-11-21 evaluation date, patents with an earliest effective non-provisional filing date prior to November 2006 are presumptively expired and classified as Prior Art & Safe Harbor, except where an official USPTO or Google Patents record confirms a Patent Term Adjustment (PTA) extending past November 20262—as observed on Oticon/Bernafon's hearing-aid patent US7796770B2 (filed 2005-12-21, adjusted expiration 2029-06-15, though off-target as multi-channel compression switching)18. Confirmed expired or lapsed patents—such as Creative's US6549884B1 (expired 2019-09-21), Liquid Audio's US6266644B1 (expired for unpaid maintenance fees), and US5854438A (expired lifetime)—are treated strictly as public-domain safe harbors8. Oeksound's Hilbert/convolution resonance-suppression family (US10587238B2, US2019/0131951A1, US2024/0194218A1, and US2026/0057866A1) is already avoided by Spectral Forge's architecture and is included below only where adaptive spectral tonality (US2026/0057866A1 for Bloom) requires explicit boundary confirmation against Mechanism 31.
## Mechanism 1: STFT-Domain Additive Resynthesis
Mechanism 1 splats tracked sinusoids into the shared STFT spectrum using precomputed lobe kernels (FFT⁻¹ synthesis in the Rodet–Depalle lineage), including AM/FM slope terms and minimax kernels jointly optimized with the fixed periodic Hann synthesis window1. Retrieved post-2006 filings in the sinusoidal resynthesis and audio-restoration space narrow their disclosures to Hilbert analytic bandpass decomposition feeding sinusoidal oscillators (CA2790650A1 / EP11705876.8A), lost-frame packet concealment (US10475455B2), codec bitstream high-frequency regeneration (US9818417B2), polyphonic note-object editing (US8022286B2), and dual transient/tonal structural separation (US10430154B2)3.
Patent / Status / Expiry
Independent Claim Limiting Elements
Exposure & Architectural Mismatch
Design-Around
Prior Art & Safe Harbor
CA2790650A1 / EP11705876.8A / EP11705571.5A (PCT/EP2011/052834 ceased)
Inventor: Sascha Disch (surfaced under Fraunhofer/Dolby search; assignee truncated in retrieved record)
Title: Apparatus and method for modifying an audio signal using harmonic locking
Priority: 2010-09-03 (EP10175282A, withdrawn); PCT/EP filed 2011-02-25
Status: Laid-open / EP & global filings (exact EP/US grant status unverified)
Expiry: Not in retrieved record4
Full independent claims not retrieved; specification architecture:
1. Filtering broadband input via a signal-adaptive bandpass filter.
2. Deriving an analytic signal via Hilbert transform.
3. Heterodyning by an estimated carrier frequency to extract AM envelope and IF (phase-derivative) tracks.
4. OLA + temporal integration feeding a sinusoidal oscillator modulated in amplitude by the AM signal and summed across components4.
Mismatch (Low Exposure): Spectral Forge performs direct FFT⁻¹ lobe kernel splatting inside the shared STFT buffer rendered by the Master periodic Hann WOLA stage, avoiding bandpass filterbanks, Hilbert transforms, heterodyning, and sinusoidal oscillators1.
Gate: Inspect exact independent claims of EP11705876.8A / US counterparts to confirm Hilbert/oscillator synthesis remains required.
Keep additive synthesis strictly as frequency-domain FFT⁻¹ lobe kernel summation (including AM/FM spectral-derivative lobe shapes) inside the Master STFT buffer; never synthesize partials via time-domain oscillators or Hilbert analytic channels1.
Pre-2006 Rodet–Depalle FFT⁻¹ spectral lobe additive synthesis lineage2; Creative US6549884B1 (filed 1999-09-21, expired 2019-09-21)8; Goodwin sinusoidal STFT modeling literature cited as prior art24.
US10475455B2 (family EP14731961.0A / PCT/EP2014/063058)
Assignee: Fraunhofer-Gesellschaft
Title: Not printed in retrieved record (abstract: obtaining spectrum coefficients for a replacement frame)
Filing: PCT/EP 2014-06-20; US conts. 2015-12-21, 2017-12-15, 2019-09-26
Status: Granted (US; EP/PT/PL/ES/BR family)
Expiry: Not in retrieved record23
Full independent claims not retrieved; abstract/spec elements:
1. Detecting a tonal component based on a peak in spectra of frames preceding a replacement frame.
2. Predicting or interpolating missing DFT/MDCT coefficients for the lost replacement frame via linear phase advance or magnitude estimation23.
Mismatch (Clear): Spectral Forge processes continuous real-time audio buffers without packet-loss detection or missing replacement-frame reconstruction1.
Drive synthesis strictly from current-hop tracked partials; do not implement lost-frame concealment or missing-frame coefficient replacement1.
Standard pre-2006 phase-vocoder linear phase advance (US6549884B1, expired 2019-09-21)8; Rodet–Depalle FFT⁻¹ lobe synthesis2.
US9818417B2
Assignee/Dates/Expiry: Not printed in retrieved record (surfaced under Dolby/Fraunhofer search)
Title: High frequency regeneration of an audio signal with synthetic sinusoid addition
Status: US Grant (B2)22
Full independent claims not retrieved; abstract/spec elements:
1. Executed inside an audio decoder receiving an encoded audio signal.
2. Extracting reconstruction parameters from the encoded signal.
3. Extrapolating lowband to highband (HFR/SBR) with synthetic sinusoid addition above a crossover frequency22.
Mismatch (Clear): Spectral Forge is an uncompressed real-time effect plugin, not a bitstream codec decoder extracting side information for bandwidth extension1.
Do not implement encoded bitstream decoding or highband SBR reconstruction parameter extraction1.
Pre-2006 sinusoidal modeling (US6549884B1 expired)8; Rodet–Depalle FFT⁻¹ synthesis2.
US8022286B2 (EP2099024A1; DE102008013172A lapsed)
Assignee: Celemony Software GmbH (Inventor: Peter Neubäcker)
Title: Sound-object oriented analysis and note-object oriented processing of polyphonic sound recordings
Priority: 2008-03-07; US filed 2009-03-05
Status: Active (US Grant 2011-09-20; EP status unverified)
Expiry: 2029-06-15 (Adjusted, US)3
Claim 1 retrieved (tail truncated after last listed clause):
1. Overlapping windowed readout, Fourier transform, and bin energy E to yield F(t,f,E).
2. Identifying aperiodic impulsive event objects and quasi-periodic pitched note objects.
3. Associating event and note objects in time.
4. Calculating spectral proportion factors, assigning portions of F(f,t,E), and inverse-transforming note-object portions into time signals.
5. Graphically representing note/event objects as a time/frequency display on a monitor and processing note objects3.
Mismatch (Clear): Spectral Forge executes causal hop-by-hop partial resynthesis with no transient event-object segmentation, event-to-note association, per-note inverse transforms, or monitor note-object time/frequency GUI1.
Never segment transients into associated note/event objects or pair per-note resynthesis with an editable polyphonic time/frequency object display3.
Pre-2006 Rodet–Depalle FFT⁻¹ additive synthesis2; Creative US6549884B1 (expired 2019-09-21)8.
US10430154B2
Assignee/Title/Dates/Expiry: Not printed in retrieved record (spec FIG. 5B references Eventide Structural EQ plug-in)
Status: US Grant (B2)21
Claims not retrieved; Eventide marketing and spec describe Structural Effects / EQ splitting audio into transient and tonal streams21.
Low / Unverified Overlap: Spectral Forge tracks sinusoidal partials for FFT⁻¹ resynthesis rather than splitting signals into dual transient/tonal effects chains1. Gate: Inspect US10430154B2 claims before offering any additive-plus-residual split processing UI.
Avoid packaging additive-plus-residual output as dual transient/tonal structural effects chains21.
Pre-2006 sinusoidal-plus-residual modeling and Rodet–Depalle FFT⁻¹ synthesis2.
The safe-harbor delta for Mechanism 1 is well isolated: post-2006 patents in the Fraunhofer, Celemony, and Eventide lineages add Hilbert AM/FM oscillator resynthesis, lost-frame concealment, codec bitstream HFR, or event/note object segmentation3. Retaining pure FFT⁻¹ minimax lobe splatting optimized for Spectral Forge's periodic Hann WOLA window stays firmly inside the pre-2006 Rodet–Depalle public-domain envelope1.
## Mechanism 2: Causal Partial Tracking
Mechanism 2 combines spectral peak picking, phase-difference instantaneous frequency (IF) estimation, 2-state Kalman prediction, connected-component Hungarian assignment, and Bark masking-threshold pruning with hysteresis1. Searches across hearing-aid portfolios (Oticon, Sonova/Phonak, Starkey), codec holders (Fraunhofer, Dolby), and mixing/restoration vendors (iZotope, oeksound, Celemony, Zynaptiq) surfaced no granted claim covering causal sinusoidal partial tracking with intra-channel Bark masking pruning3. One pending Zynaptiq application, US19/341,434 (System and method for audio transient detection and processing in the frequency domain, filed 2025-09-26, published 2026-03-26, unretrieved claims), merits monitoring if partial tracking is paired with explicit frequency-domain transient separation30.
Patent / Status / Expiry
Independent Claim Limiting Elements
Exposure & Architectural Mismatch
Design-Around
Prior Art & Safe Harbor
WO2010/091077A1
Assignee: Starkey Laboratories, Inc.
Title: Hearing-aid noise reduction (exact title not printed)
Pub Year: 2010 WIPO pub (exact dates, US/EP national status, & expiry not in record)28
Full independent claims not retrieved; abstract excerpt:
1. Applying Kalman filtering to a noisy frame.
2. Estimating noise power spectral density (PSD).
3. Generating a Kalman-based gain from the Kalman-filtered noisy frame and the noise PSD28.
Mismatch (Clear): Uses Kalman filtering to compute spectral noise-PSD attenuation gains, not 2-state kinematic trajectory prediction of discrete sinusoidal partials for Hungarian assignment2. Gate: Verify US/EP status and claims if any Kalman gain smoothing is added to spectral masks.
Restrict Kalman state strictly to partial trajectory state prediction (frequency/amplitude/slope) feeding bipartite track association, never noise-PSD attenuation gain computation2.
Pre-2006 phase-vocoder peak detection (US6549884B1, expired 2019-09-21)8; standard linear Kalman filtering and Hungarian bipartite matching.
US11469731B2 (family US10,763,812, US10,396,744, PCT/US2018/034336)
Assignee: Native Instruments USA Inc. (formerly iZotope, Inc.)
Title: Systems and methods for identifying and remediating sound masking
Priority: 2017-06-07; PCT 2018-05-24
Status: Active (US Grant 2022-10-11)
Expiry: 2038-05-24 (Anticipated)6
Full independent claims not retrieved; Detailed Description excerpts:
1. Modeling sound masking between a masked stem and masking stem(s) as loudness loss (a function of masked stem energy and relative energy against masking stem(s)).
2. Identifying loudness loss meeting a threshold.
3. Displaying or remediating via GUI6.
Mismatch (Clear for intra-stream Bark pruning): Mechanism 2 evaluates intra-channel Bark masking thresholds within a single spectrum to prune inaudible partials2, not inter-stem loudness-loss modeling across competing stems with threshold remediation6.
Keep Bark masking pruning strictly intra-channel (a signal masking its own weaker partials) using standard textbook Bark critical-band masking thresholds; never compute cross-stem loudness loss against a sidechain stem2.
Pre-2006 Bark/ERB critical-band masking models (cited as classical background in WO2006/047600A1 and academic theses)31; US6549884B1 peak identification (expired 2019-09-21)8.
EP2945159NWB1 (EP2945159B1)
Assignee/Dates/Status/Expiry: Not printed in retrieved record29
Full independent claims not retrieved; spec excerpt:
1. Adapting tonality.
2. Inserting sinusoidal signal portions for supplementation of tonal components on a Bark or ERB scale29.
Low / Unverified Overlap: Directed to tonality adaptation and sinusoidal insertion rather than causal partial tracking + Hungarian assignment2. Gate: Pull full EP2945159B1 specification/claims to confirm absence of broad Bark-scale sinusoidal tracking claims.
Separate Bark masking pruning cleanly from any sinusoidal supplementation or tonality-adaptation stage2.
Pre-2006 Bark/ERB masking literature31; US6549884B1 (expired 2019-09-21)8.
US8022286B2 (Celemony, Active, Exp. 2029-06-15) & US10475455B2 (Fraunhofer, Granted)3
See Mechanism 1 for US8022286B2 (event/note objects + monitor T/F GUI) and US10475455B2 (lost replacement-frame prediction)3.
Mismatch (Clear): Causal hop-by-hop tracking performs no event/note object segmentation, no monitor T/F note display, and no replacement-frame concealment1.
Maintain strictly causal per-hop tracking without object-level event association or lost-frame replacement1.
US6549884B1 (expired 2019-09-21)8; US10587238B2 / US2024/0194218A1 (oeksound, already avoided)1.
Other hearing-aid patents retrieved for Oticon (US7796770B2, US10269368B2, US2021/0274296A1, EP3139636A1), Phonak/Sonova (US8000487B2, US2003/0072464A1 pre-2006, EP1830602 filed 2006-03-01), and Starkey (US2010/0284557A1) target multi-channel hearing-aid compression, noise PSD or own-voice activity detection, or high-frequency spectral translation rather than Kalman–Hungarian partial tracking18.
## Mechanism 3: Harmonic Contour Filtering
Mechanism 3 computes polyphonic pitch salience (Klapuri harmonic summation) from the input or a sidechain and applies it as a continuous per-bin harmonic mask in Track, Hold, or Keyboard (MIDI-driven) modes1. Because adaptive spectral filtering borders Soundtheory Gullfoss, oeksound Bloom, iZotope Neutron Unmask, and Eventide Temperance, strict architectural hygiene is necessary—specifically in Sidechain mode and any Keyboard-to-reverb coupling5. Note that oeksound's US2026/0057866A1 (Bloom, adaptive tonality control) is analyzed below to explicitly confirm that Klapuri harmonic contour filtering avoids its broadband spectral-outline detrending mechanism2.
Patent / Status / Expiry
Independent Claim Limiting Elements
Exposure & Architectural Mismatch
Design-Around
Prior Art & Safe Harbor
US11158341B2 (US2021/0174833, AU2018387454B2)
Assignee: Soundtheory Limited (Inventor: Andreas Oliver Tell)
Title: Frequency response method and apparatus
Priority: 2017-12-22; US filed 2018-12-12
Status: US Grant (2021-10-26; maintenance status not in record)
Expiry: Not in retrieved record5
Full independent claims not retrieved; abstract elements:
1. Specifying target magnitude response  via weights  and magnitude basis functions .
2. Computing constrained response  where each  satisfies a constraint preserved by concatenation and  satisfies a matching criterion.
3. Filtering the temporal input signal with 5.
Mismatch (Clear): Spectral Forge calculates harmonic salience via Klapuri harmonic summation and converts it directly into a per-bin gain contour rather than solving constrained log-basis matching optimizations ()1.
Keep harmonic mask generation as direct salience-to-gain mapping; never project target spectral contours onto constrained log-basis functions  preserving concatenation constraints2.
Klapuri multipitch harmonic summation literature; Spectral Forge's existing IF-refined chromagram + harmonic-group detector1.
US11469731B2 (Native Instruments / iZotope)
Priority: 2017-06-07; PCT 2018-05-24
Status: Active (US Grant 2022-10-11)
Expiry: 2038-05-24 (Anticipated)6
Detailed Description excerpts (claims not retrieved): Modeling inter-stem sound masking as loudness loss (function of masked-stem energy and relative energy vs. masking stem), identifying threshold crossings, and GUI remediation6.
Conditional Exposure (Sidechain mode): Track, Hold, and Keyboard modes are completely clear. However, computing relative main-vs-sidechain "loudness loss" to unmask competing stems in Sidechain mode could intersect US11469731B2 (and US10,763,812/US10,396,744)6.
In Sidechain mode, compute harmonic pitch salience solely from the sidechain spectrum alone (independent of main-channel bin energy) and apply or invert that harmonic mask directly—never calculate inter-stem loudness loss2.
Pre-2006 sidechain cross-filtering and spectral vocoding; Celemony US8022286B2 (exp. 2029-06-15) also avoided (no note/event segmentation or T/F display)3.
US2021/0097964A1
Applicant: Eventide Inc.
Title: Modal Reverb Effects For An Acoustic Space
Filing: 2019-09-27; Pub: 2021-04-01
Status/Expiry: Published US application (post-2021 prosecution/grant status & expiry not in record)7
Full independent claims not retrieved; abstract elements:
1. Receiving audio signal, a modal reverb effect, and an indication of a plurality of frequencies.
2. Separating modes of vibration of a space simulated by the reverb effect into a set of frequencies included in the input vs. a set not included in the input.
3. Separately adjusting the two sets of modes7.
Conditional Exposure (Reverb-coupled Keyboard/Track): Standalone Mechanism 3 filters input audio directly without a modal reverb1. Exposure arises only if Mechanism 3's Keyboard/Track pitch set separates and adjusts simulated reverb modes in Mechanism 5 (as Eventide markets in Temperance26).
Keep Mechanism 3 as a standalone spectral contour filter decoupled from reverb mode generation; never split simulated reverb space modes into input-included vs. non-included frequency sets7.
Pre-2006 comb-filter banks and selective band delays (Eventide SP2016, 198226).
US2026/0057866A1
Applicant: OEKSOUND OY
Title: Signal Processing Method (Bloom)
Filing: 2024-08-23; Pub: 2026-02-26
Status: Published pending application
Expiry: N/A (pending)20
Abstract elements: Adaptive tonality control computing a shape-dependent filter magnitude response and level-dependent filter magnitude response, combining them, and convolving with input; shape filter uses magnitude spectrum, first smoothing filter, predetermined weighting curve, and detrending20.
Mismatch (Clear): Klapuri harmonic salience builds harmonic-comb masks anchored to fundamental candidates (f₀), whereas Bloom smooths, perceptually weights, and detrends the broadband spectral envelope2.
Never derive harmonic contour gains by smoothing the broadband magnitude spectrum, applying a target weighting curve, and detrending the resulting spectral outline20.
Harmonic comb filtering and Klapuri multipitch estimation.
WO2014/160678A3
Title/Assignee/Dates/Claims/Expiry: Not retrieved; record displays reference "Methods and apparatus for harmonic source enhancement"42
Unverified: Only title text retrieved in search results42.
Unverified Gate: Subject matter overlaps harmonic source enhancement; assignee, filing dates, claims, and US/EP family status must be verified before release42.
Retrieve full WO2014/160678A3 family dossier in Espacenet/USPTO; keep Klapuri polyphonic salience + continuous contour mask architecture.
Pre-2006 Klapuri multipitch summation literature and Spectral Forge's existing chromagram/harmonic detector1.
Vendor-lead checks for Mechanism 3 found that Waves' US2023/0130844A1 (spatial source-separation masks)43 and iZotope's US11206485B2 (automatic algorithm labeling and control)44 do not read on user-driven Klapuri contour filtering. However, patent families specifically covering Zynaptiq ADAPTIVERB (harmonic filtering)45 and Sonible (where former senior research engineer Christian Schörkhuber holds US patents47) did not surface under company-name queries and remain open blind spots.
## Mechanism 4: Phase-Locked Pitch Shifting and Harmonic Quantisation
Mechanism 4 executes Laroche–Dolson identity phase locking, Voronoi / region-of-influence (ROI) peak shifting, and scale/chord snapping in the frequency domain1. Two foundational pre-2006 barriers have cleared: Creative Technology Ltd.'s phase-vocoder ROI pitch-shifting patent (US6549884B1) expired on 2019-09-218, and a Sonible vendor blog notes that the core Auto-Tune patent expired in 201848. Nonetheless, four post-2006 patent families sit directly around adjacent-bin phase synchronization, sinusoidal harmonic transposition, harmonic locking, and vocal pitch adjustment (US11079418B2/EP3271736B1, EP4528728B1/US10083699B2, CA2790650A1/EP11705876.8A, and US7974838), placing Mechanism 4 in Proceed with Specific Design-Around4.
Patent / Status / Expiry
Independent Claim Limiting Elements
Exposure & Architectural Mismatch
Design-Around
Prior Art & Safe Harbor
US11079418B2 / EP3271736B1 (WO2016/146265A1, PL3271736T3, JP6655269B2, HK1250177B, US2021/0279298A1)
Assignee: Zynaptiq GmbH (Inventors: Stephan Bernsee, Denis Gökdag)
Title: Methods for extending frequency transforms to resolve features in the spatio-temporal domain
Priority: 2015-03-17; PCT/US/EP filed 2016-03-17
Status: Active per Zynaptiq's Wide spec page (EP Grant 2019-09-04 validated in 17 states incl. DE, FI, FR, GB; US Grant 2021-08-03)
Expiry: Official expiry not in retrieved record9
Full independent claims not retrieved; abstract elements:
1. Transforming time-domain frames into frequency domain and forming time-frequency matrices.
2. Applying crossfrequency phase coupling between adjacent frequency bins to introduce synchronization between adjacent frequencies.
3. Generating smoothed time-frequency matrices with sample-accurate frequency magnitudes.
4. Editing frequency information specific to a single sample of the transform frame9.
Moderate Exposure / Gate: Classic Laroche–Dolson identity phase locking locks ROI bin phases relative to a shifting peak's temporal phase advance rather than computing smoothed time-frequency matrices with sample-accurate magnitudes via adjacent-bin coupling8. Gate: Inspect Claim 1 of US11079418B2 and EP3271736B1 before shipping any cross-bin phase-coupling logic.
Adhere strictly to classic 1999 Laroche–Dolson ROI shifting (US6549884B1, expired): shift rigid peak+ROI bin blocks using peak-centered temporal phase advance; never compute adjacent-bin phase-coupled smoothing matrices or sample-accurate sub-frame magnitude edits8.
Expired Safe Harbor: US6549884B1 (Creative Technology Ltd., filed 1999-09-21, Expired - Lifetime 2019-09-21): Claims 1, 22, and 30 cover peak detection, ROI bin grouping, and shifting distinct peak regions by different bin counts8; WO1998/022935A2 (1996 priority, naming Jean Laroche)53; US6266644B1 (Liquid Audio, Inc., filed 1998-09-26, expired for unpaid maintenance fees)19.
EP4528728B1 / US10083699B2 (family incl. AU2018237070B2, CA3209829C)
Assignee: Dolby International AB
Title: Harmonic transposition / Improved subband block based harmonic transposition
Status: US & EP Grants (B1/B2)
Dates & Expiry: Not printed in retrieved record (US record cites US2011/0182433A1 dated 2008-10-01)12
Full independent claims not retrieved; retrieved excerpts:
EP4528728B1 specifies "harmonic transposition is to be performed on the ... sinusoidal components"12; US10083699B2 / AU2018237070B2 cover subband block-based harmonic transposition49.
Moderate-to-High Verification Risk: Snapping tracked sinusoids to harmonic intervals or musical scale targets inside STFT subbands could intersect Dolby's sinusoidal harmonic transposition claims unless those claims are limited to QMF subband-block stretching, virtual bass, or codec HFR12.
Pull full claims of EP4528728B1 and US10083699B2. Implement pitch shifting and scale quantization purely via STFT peak-ROI bin-index shifting (US6549884B1 Claim 30 differential bin shifting across regions + phase-vocoder phase advance) rather than subband-block phase multiplication8.
US6549884B1 (expired 2019-09-21, Claim 30 multi-peak differential bin shifting)8; Auto-Tune core patent (reported expired in 2018 in a Sonible vendor blog48).
CA2790650A1 / EP11705876.8A (Sascha Disch)
Priority: 2010-09-03; PCT/EP 2011-02-25
Status/Expiry: Laid-open/EP filing; expiry not in record4
Spec elements: Modulation vocoder using harmonic locking referencing Laroche–Dolson local Center of Gravity (COG) ROI bands, decomposing Hilbert analytic bandpass signals into AM/FM tracks synthesized by sinusoidal oscillators4.
Mismatch (Low-to-Moderate): Spectral Forge uses direct STFT ROI shifting (US6549884B1) without Hilbert analytic bandpass filters or oscillator banks1. Gate: Verify EP11705876.8A claims around "harmonic locking."
Do not implement Hilbert-transform AM/FM carrier heterodyning or oscillator synthesis; use direct STFT bin shifting (US6549884B1)4.
US6549884B1 (expired 2019-09-21)8 and Laroche–Dolson publications cited in prior art4.
US7974838 (iZotope Inc.) & US8022286B2 (Celemony, Exp. 2029-06-15)3
US7974838 (law-firm blog cites filing 2008-03-03, System And Method For Pitch Adjusting Vocals—claims, current status, and official expiry unretrieved)50; US8022286B2 (note/event segmentation + T/F GUI)3.
US8022286B2 cleanly mismatched (no note/event segmentation or T/F monitor GUI)3. US7974838 requires official USPTO status/expiry and Claim 1 inspection if marketing vocal pitch-correction modes50.
Avoid note-object T/F GUI editing (US8022286B2); review US7974838 claims and live status before releasing dedicated vocal-quantization presets3.
US6549884B1 (expired 2019-09-21)8; Auto-Tune core patent (reported expired in 2018 in a Sonible vendor blog48).
The safe-harbor delta for Mechanism 4 is well defined: US6549884B1 placed spectral peak detection, ROI bin grouping, differential bin shifting across distinct peaks (Claim 30), and classic phase-vocoder phase adjustment into the public domain on 2019-09-218. Post-2006 patents narrow on cross-bin phase-coupled smoothing matrices (US11079418B2), sinusoidal/subband-block harmonic transposition (EP4528728B1), Hilbert AM/FM modulation vocoding (CA2790650A1), or note-object T/F displays (US8022286B2)3.
## Mechanism 5: STFT-Domain Reverberation
Mechanism 5 implements an 8-line STFT-domain FDN whose delays are integer hops, a P = 2 crossband (neighbor-bin) early diffusion/scattering kernel, per-bin decay (frequency-dependent T60), and spectral freeze-reverb1. Crucially, US2017/0323632A1 explicitly discloses a frequency-transform / subband-domain feedback-delay-loop reverberator with per-subband attenuation for arbitrary T60, meaning Spectral Forge's integer-hop STFT FDN cannot rely on a "sample-rate time-domain delay line" architectural mismatch2. Mechanism 5 is therefore Proceed with Specific Design-Around, strictly gated on inspecting full claims and legal status for US2017/0323632A1, Zynaptiq US11079418B2, and Jot-FDN patent US8204240B29.
Patent / Status / Expiry
Independent Claim Limiting Elements
Exposure & Architectural Mismatch
Design-Around
Prior Art & Safe Harbor
US2017/0323632A1
Title, Assignee, Filing Date, Grant Status, & Expiry: Not printed in retrieved record (2017 US application publication)11
Full independent claims not retrieved; abstract & spec elements:
1. Frequency-transform / subband-domain (e.g., QMF) reverberator.
2. Feedback delay loop processor delaying at least two different frequency subband signals by different loop delays (decreasing on average with frequency).
3. Attenuator in each feedback loop controlling arbitrary T6011.
High Direct Exposure: Spectral Forge's integer-hop FDN operates in a frequency-transform domain with per-bin T60 feedback attenuation1. If US2017/0323632A1 granted (in US or EP) with Claim 1 requiring different loop delays across different frequency subbands, using identical hop delays across all bins avoids that element; if Claim 1 omits different-delay wording, exposure is direct.
Mandatory Gate: Verify US/EP prosecution status and Claim 1 of US2017/0323632A1. Design-around: Keep the same 8 integer-hop delay lengths across every STFT bin (varying only per-bin feedback attenuation g_k for frequency-dependent T60, never shortening loop delays at high frequencies)11.
Pre-2006 FDN & band-delay art: Stautner & Puckette (1982), Jot & Chaigne (1991), Rocchesso, Smith (1985)59; Eventide SP2016 Selective Band Delays (1982)26; US2002/0067836A1 (2002 pub, pre-2006 common-delay early/late unitary FDN)17; US4955057A (pre-1995 numbering, dates unprinted, allpass dispersion feedback)16.
US11079418B2 / EP3271736B1 (Zynaptiq; priority 2015-03-17; US/EP grants; official expiry not in record)9
Abstract discloses crossfrequency phase coupling between adjacent frequency bins to introduce synchronization between adjacent frequencies and generate smoothed T/F matrices with sample-accurate magnitudes9.
Moderate Exposure (P = 2 Crossband Diffuser): Neighbor-bin crossband diffusion mixes complex values across adjacent bins (k−1, k, k+1)1. Although linear unitary scattering differs from sample-accurate magnitude smoothing via phase coupling, broad Claim 1 phrasing on adjacent-bin coupling must be excluded9.
Keep the P = 2 early crossband diffuser as a strictly linear unitary complex mixing matrix (no nonlinear phase synchronization between adjacent bins) and inspect US11079418B2 Claim 1 before shipping2.
Aalto open-source FDN research (diff-fdn-colorless, DAFx-23 CC BY; delay-network-reverbs GitHub)60; classical unitary FDN matrices59.
US8204240B2
Assignee, Title, Filing Date, Status, & Expiry: Not printed in retrieved record (US Grant B2)58
Claims not retrieved; spec excerpt:
Jot-style FDN with at least 8 delay lines, circular permutation feedback matrix J_N, low-pass filters ("amenable to analog processing"), and delay lengths modulated by a ~1 Hz LFO58.
Unverified Gate: An 8-line FDN with circular permutation and low-pass damping overlaps standard FDN architectures1. Filing date and maintenance status must be checked to determine whether it is pre-2006/expired or live.
Verify filing date and status of US8204240B2. Keep integer-hop delays static (no LFO delay-length modulation), or use alternative unitary feedback matrices (as surveyed in US8908875B2) rather than the circular permutation matrix J_N58.
Stautner & Puckette (1982); Jot & Chaigne (1991); US2002/0067836A1 (2002 pub)17.
US2021/0097964A1 (Eventide, pub 2021-04-01), US8908875B2 (cites 2010-era Faller & Menzer), US11049482B1, WO2023/135359A1, US2024/0292178A1, EP4210353A1, US2025/0292762A17
US2021/0097964A1: modal reverb separating simulated space modes into input-included vs. non-included frequency sets7. US8908875B2 & US2024/0292178A1 / WO2023/135359A1: FDN auralization, signal decorrelation, or delay tuning (dates/claims unretrieved)59.
Mismatch (Low): Standard STFT FDN with smooth monotonic per-bin absorption (frequency-dependent T60) and spectral freeze avoids Eventide's discrete pitch-set mode splitting7, while single-channel spectral processing avoids multi-channel receiver-node DWN rendering (US8908875B2)59.
Keep per-bin T60 decay curves smooth across frequency (no discrete pitch-class mode splitting); implement spectral freeze purely as setting feedback gain g_k = 1.0 with zero input injection.
Jot & Chaigne (1991) absorbent FDN filters59; Dal Santo et al. (DAFx-23 CC BY)60.
Queries targeting Strymon, Valhalla DSP, Universal Audio, and LiquidSonics returned no specific granted patents in the spectral-freeze or STFT-reverb space, leaving spectral freeze-reverb unencumbered by any retrieved patent while remaining subject to the unsearched-portfolio and 18-month blind spots audited below.
## Mechanism 6: Shimmer and Nonlinear FDN Feedback
Mechanism 6 places octave/fifth pitch shifting and nonlinear elements (rectifiers, ring modulation) inside an STFT FDN feedback loop, modeled after Dal Santo et al. (DAFx 2026)1. Although commercial shimmer dates back to Eventide's 1980s H3000 hardware and Valhalla DSP's 2010 Valhalla Shimmer26, and Dal Santo et al. published companion Python code (shimmer-fdn-reverb) alongside their September 2026 DAFx-26 paper13, Mechanism 6 sits in High Risk / Avoid until gated clearances are completed because it compounds Mechanism 5's subband-FDN exposure (US2017/0323632A1), Mechanism 4's transposition exposure (EP4528728B1 / US10083699B2 and US11079418B2), and the ~18-month unpublished-application blind spot around the September 2026 DAFx-26 nonlinear FDN architectures2.
Patent / Status / Expiry
Independent Claim Limiting Elements
Exposure & Architectural Mismatch
Design-Around
Prior Art & Safe Harbor
Inherited STFT FDN Exposure:
US2017/0323632A1 (subband feedback-delay-loop reverberator) & US8204240B2 (Jot FDN + LFO modulation)11
See Mechanism 5: frequency-transform/subband feedback delay loop with per-band T60 attenuation11; 8-line FDN structure58.
Direct Structural Inheritance: Embedding pitch shifting or nonlinear elements inside an STFT FDN feedback loop satisfies all underlying subband FDN claim elements before even reaching the shimmer/nonlinear operation1.
Decouple shimmer from the STFT FDN: route an expired Laroche–Dolson shifter (US6549884B1) around a plain reverb via Spectral Forge's inter-slot 1-hop feedback routing matrix rather than embedding pitch shifting inside a subband FDN1.
Eventide H3000 / SP2016 / H910 / H949 / DDL 1745A (1970s–1980s recirculation + pitch shift in reverb)26; Valhalla Shimmer (2010 commercial prior art)68.
Inherited Transposition Exposure:
EP4528728B1 / US10083699B2 (Dolby Harmonic Transposition) & US11079418B2 / EP3271736B1 (Zynaptiq)9
EP4528728B1: harmonic transposition performed on sinusoidal components12.
US11079418B2: crossfrequency phase coupling between adjacent bins9.
Compounded Risk: Shifting spectral bins by an octave or fifth on every FDN recirculation pass via bin multiplication or cross-bin phase coupling directly risks intersecting Dolby's harmonic transposition and Zynaptiq's adjacent-bin coupling claims9.
Restrict any feedback pitch shifter strictly to US6549884B1 (expired 2019-09-21) peak+ROI spectral shifting8, and deploy only after clearing EP4528728B1 and US2017/0323632A1.
US6549884B1 (expired 2019-09-21)8; Eventide H3000 4-voice pitch-shifted reverb presets (1980s)26.
Unpublished Window Watch (Non-Patent Literature): Dal Santo et al. (DAFx-26, Sept 2026)13
Non-patent literature: Proposes five nonlinear and time-varying FDN shimmer approaches (retrieved excerpt details random uniform ring-buffer grain extraction  ensuring near-energy preservation) with companion Python code (shimmer-fdn-reverb)13.
18-Month Unpublished Window: Published in September 2026—two months prior to the 2026-11-21 cutoff13. Although Aalto's open-source releases suggest academic sharing61, any patent application filed prior to publication (since May 2025) remains unpublished and invisible across public databases2.
Do not replicate the specific DAFx-26 nonlinear-within-FDN topologies commercially until pending-publication windows clear; apply rectification or ring modulation outside the FDN loop via post-reverb routing-matrix feedback1.
Pre-2006 Eventide recirculation and pitch/modulation feedback effects26.
## Mechanism 7: Sympathetic Resonance
Mechanism 7 reinforces tracked partials situated at musical intervals (octave, fifth, fourth) from other active partials using a bounded coupling matrix in the spectral domain1. Although the foundational note-list sympathetic resonance patent (US5854438A / EP97400837A) has expired15, Yamaha's 2019-filed sympathetic-resonance application (US2021/0074250A1) explicitly cites US5854438A, Eventide's 2019-filed modal-reverb application (US2021/0097964A1) claims selectively adjusting simulated spatial modes by frequency, and physical-modeling vendors (Modartt Pianoteq, Kawai, Roland) market sympathetic resonance without cleared patent boundaries in our retrieved dataset7. Because no pre-2006 public-domain safe harbor was verified for an audio-input spectral partial-coupling matrix, Mechanism 7 is High Risk / Avoid pending claim and portfolio clearance.
Patent / Status / Expiry
Independent Claim Limiting Elements
Exposure & Architectural Mismatch
Design-Around
Prior Art & Safe Harbor
US2021/0074250A1
Applicant: Yamaha Corporation
Title: Resonance Sound Signal Generation Method, Resonance Sound Signal Generation Device, Non-Transitory Computer Readable Medium Storing Resonance Sound Signal Generation Program and Electronic Musical Apparatus
Filing: 2019-09-05; Pub: 2021-03-11
Status/Expiry: Published US app (grant status, EP/JP counterparts, & expiry not in record)15
Claims and abstract not retrieved in search results; forward citation on US5854438A confirms direct lineage to electronic sympathetic-resonance simulation15.
Unmitigated High-Risk Gate: Directly covers software resonance signal generation (Non-Transitory Computer Readable Medium Storing Resonance Sound Signal Generation Program) citing US5854438A15. Until Claim 1 is inspected to confirm whether it requires MIDI key/damper-pedal states or time-domain physical modeling, audio-driven spectral sympathetic coupling cannot be cleared.
Hold implementation until US2021/0074250A1 prosecution status, foreign family members, and Claim 1 limitations are pulled. If US2021/0074250A1 requires keyboard/damper-state string lists, restrict Spectral Forge strictly to audio-spectrum partial-coupling with zero keyboard/damper string-state tables2.
Expired Prior Art: US5854438A / EP97400837A (priority FR9604724A 1996-04-16, Expired - Lifetime in US & EP): maintained "free" vs. "excited" note lists and triggered sympathetic notes at identical harmonics15.
US2021/0097964A1
Applicant: Eventide Inc.
Title: Modal Reverb Effects For An Acoustic Space
Filing: 2019-09-27; Pub: 2021-04-01
Status/Expiry: Published US app (grant status & expiry not in record)7
Abstract elements: Receiving audio signal, modal reverb effect, and frequency indication; separating simulated spatial modes into frequencies included in input vs. not included in input; separately adjusting both sets7.
Moderate-to-High Exposure: Reinforcing octave/fifth/fourth bins inside a resonant decay while leaving non-harmonic bins unboosted risks overlapping Eventide's separated-mode reverb adjustment (marketed in Temperance across the 12-note chromatic scale7).
Operate strictly on tracked live audio partials (direct spectral gain reinforcement on existing partials) rather than simulating and splitting acoustic-space modal vibrations2.
Classical acoustic sympathetic string resonance physics and expired US5854438A15.
Unmapped Vendor Portfolios:
Modartt SAS (Pianoteq manual notes "patent pending"69), Kawai70, Roland, CCRMA
No specific live patent numbers retrieved in search results69.
Critical Blind Spot: Modartt, Kawai, and Roland ship real-time sympathetic resonance modeling69, yet their granted/pending patent claims remain unmapped under our executed queries.
Run dedicated assignee/inventor searches (Modartt, Roland, Kawai, CCRMA) in Espacenet and USPTO before placing Mechanism 7 on any commercial release schedule.
US5854438A / EP97400837A (expired lifetime)15.
## Overall Risk Ranking
All seven candidate mechanisms are grouped into the three mandated risk tiers and ranked sequentially from safest (1) to riskiest (7) as of 2026-11-21.
Rank
Mechanism
Risk Tier
Primary Exposure & Gating Rationale
1 (Safest)
Mech 2: Causal partial tracking
Clear / Low Risk
Peak-IF + Kalman + Hungarian + intra-channel Bark pruning avoids Celemony US8022286B2 (no note/event segmentation or monitor T/F GUI), iZotope US11469731B2 (no inter-stem loudness loss), Starkey WO2010/091077A1 (noise-PSD gain), and Fraunhofer US10475455B2 (replacement frames)3. Gate: check EP2945159B1 and pending Zynaptiq US19/341,434 if transient separation is added29.
2
Mech 1: STFT-domain additive resynthesis
Clear / Low Risk
Anchored in pre-2006 Rodet–Depalle FFT⁻¹ lobe splatting2; avoids CA2790650A1 (Hilbert analytic bandpass + time-domain sinusoidal oscillators) and US9818417B2 (codec decoding)4. Gate: pull Claim 1 of EP11705876.8A and Eventide US10430154B24.
3
Mech 3: Harmonic contour filtering
Clear / Low Risk
Direct Klapuri salience contour masking avoids Soundtheory US11158341B2 (constrained log-basis optimization), oeksound US2026/0057866A1 (detrended spectral outline), and US8022286B23. Guardrails: keep Sidechain independent of main-channel energy (US11469731B2), decouple from reverb mode sets (US2021/0097964A1), and verify WO2014/160678A36.
4
Mech 4: Phase-locked pitch shifting / harmonic quantisation
Proceed with Specific Design-Around
Protected by expired US6549884B1 (expired 2019-09-21) and a 2018 Auto-Tune core-patent expiration cited in a Sonible vendor blog8, but bordered by live Zynaptiq US11079418B2/EP3271736B1 (cross-bin phase coupling), Dolby EP4528728B1/US10083699B2 (sinusoidal harmonic transposition), and EP11705876.8A4. Restrict strictly to 1999 ROI bin shifting and pull Dolby/Zynaptiq Claim 1 before enabling harmonic scale snapping.
5
Mech 5: STFT-domain reverberation
Proceed with Specific Design-Around
Integer-hop FDN delays do read on transform/subband feedback delay loops in US2017/0323632A12. Viable only if US2017/0323632A1 requires frequency-varying loop delays (allowing Spectral Forge's uniform hop delays across all bins to design around), US11079418B2 excludes linear unitary P = 2 crossband mixing, and US8204240B2 (LFO-modulated FDN) is expired or avoided9.
6
Mech 6: Shimmer & nonlinear FDN feedback
High Risk / Avoid
Compounds Mechanism 5's US2017/0323632A1 exposure with Mechanism 4's EP4528728B1/US11079418B2 transposition risk plus the ~18-month unpublished-application blind spot around Dal Santo et al.'s Sept 2026 DAFx-26 nonlinear FDN shimmer2. Safer alternative: route an expired US6549884B1 pitch-shift slot through Spectral Forge's 1-hop routing matrix outside any subband FDN1.
7 (Riskiest)
Mech 7: Sympathetic resonance
High Risk / Avoid
Direct live hit in Yamaha US2021/0074250A1 (filed 2019-09-05, citing expired US5854438A), compounded by Eventide US2021/0097964A1 (filed 2019-09-27) and unmapped Modartt/Kawai/Roland portfolios, with no verified pre-2006 safe harbor for spectral partial-coupling matrices7.
## Search Scope Audit
Cutoff Date and Statutory Baseline: 2026-11-21 (presumptive 20-year non-provisional cutoff: November 2006)2.
Databases Queried and Unqueried Official Registers: Searches queried Google Patents (patents.google.com)8, Justia Patents (patents.justia.com)5, IPqwery (ipqwery.com)30, EPO Publication Server (data.epo.org)29, PatSnap Eureka73, academic and open-source repositories (Aalto University Research Portal, DAFx-26 archive, AES e-Library, GitHub, Uni Hannover)14, and vendor product pages (zynaptiq.com, oeksound.com, eventideaudio.com, soundtheory.com, sonible.com)10. Direct queries to USPTO Patent Center, EPO Espacenet / European Patent Register, and WIPO PATENTSCOPE were not executed; live maintenance-fee status, official PTA/terminal-disclaimer calculations, and European national validations must be verified directly in those official registers for all flagged patents.
CPC Classification Codes: No CPC-filtered queries were executed; all searches used assignee, inventor, patent-number, and technical keyword strings. Retrieved records surfaced the following relevant CPC classifications for follow-up clearance sweeps: G10H 1/00, G10H 1/0008, G10H 1/02, G10H 1/06, G10H 2210/066 (electronic musical instruments, pitch/harmonic/polyphonic analysis)3; G10L 19/02, G10L 19/04, G10L 19/26 (vocoder analysis-synthesis, harmonic transposition, spectral shaping)8; G10L 21/00, G10L 21/02, G10L 21/0232, G10L 21/0264, G10L 21/0316 (frequency-domain audio enhancement and masking remediation)6; G10L 25/18 (sub-band spectral parameters)30; and H04R 25/50, H04R 25/505 (DSP hearing-aid processing)18.
Query Batch
Exact Query Strings Executed
Zynaptiq & Bernsee/Gökdag
site:patents.google.com ("Zynaptiq" OR "Stephan Bernsee" OR "Denis Gokdag" OR "Denis Gökdag")
"Stephan Bernsee" OR "Zynaptiq" patent
"Zynaptiq" ("ADAPTIVERB" OR "PITCHMAP" OR "UNFILTER" OR "UNVEIL") patent
"Stephan Bernsee" OR "Denis Gokdag" OR "19341434" OR "Zynaptiq" "patent"
Celemony & Phase Vocoder
site:patents.google.com ("Celemony" OR "Neubacker" OR "Neubäcker") (polyphonic OR spectral OR pitch OR partial OR quantization)
site:patents.google.com ("Jean Laroche" OR "Mark Dolson") ("phase vocoder" OR "pitch" OR "time-scale" OR "sinusoidal")
US6549884B1 OR US6266644B1 OR US8022286B2 OR EP2099024
("US6549884B1" OR "US6266644B1") ("Filing date" OR "Expiration" OR "Expired" OR "E-mu")
Codecs & Hearing Aids
site:patents.google.com ("Fraunhofer" OR "Dolby") ("harmonic transposition" OR "phase locking" OR "sinusoidal" OR "partial tracking" OR "IFFT" synthesis)
("Fraunhofer" OR "Dolby") ("inverse FFT" OR "IFFT" OR "lobe" OR "Kalman" OR "partial tracking" OR "Bark") ("sinusoidal" OR "additive synthesis") patent
site:patents.google.com ("Oticon" OR "Sonova" OR "Phonak" OR "Starkey") ("sinusoidal" OR "partial tracking" OR "Kalman" OR "Bark" OR "spectral") audio
("Oticon" OR "Sonova" OR "Phonak" OR "Starkey" OR "IRCAM") ("partial tracking" OR "sinusoidal" OR "Kalman" OR "Hungarian" OR "Bark") patent
CA2790650A1 OR US8022286B2 OR US11158341B2
EQ, Masking & Pitch Vendors
site:patents.google.com ("Waves Audio" OR "Sonible" OR "iZotope" OR "Soundtheory" OR "Accusonus") ("harmonic" OR "salience" OR "spectral" OR "mask" OR "resonance")
("Soundtheory" OR "Andreas Tell" OR "Sonible" OR "iZotope" OR "Waves Audio") patent (audio OR spectral OR harmonic OR pitch)
("Soundtheory" "Tell" OR "Sonible" OR "Accusonus" OR "Waves Audio") patent
site:patents.google.com ("Sonible" OR "Accusonus" OR "Waves Audio") (spectral OR harmonic OR EQ OR masking)
("Sonible" "patent" audio) OR ("Waves Audio" ("Clarity" OR "Curves") patent) OR ("Antares" "Auto-Tune" OR "Steinberg" "VariAudio" OR "Synchro Arts") patent
10587238 OR 20190131951 OR 20240194218 OR 20260057866 oeksound
US10587238B2 OR US11469731B2 OR "Sonible" patent
Reverb, FDN & Sympathetic
("Eventide" OR "Strymon" OR "Valhalla" OR "Universal Audio" OR "LiquidSonics" OR "Aalto" OR "Schlecht" OR "Dal Santo") (reverb OR FDN OR shimmer OR "crossband" OR "spectral freeze") patent
site:patents.google.com ("feedback delay network" OR "spectral freeze" OR "shimmer reverb") ("reverb" OR "reverberation" OR "Aalto" OR "Universal Audio" OR "Strymon" OR "Eventide")
US20170323632A1 OR US20210097964A1 OR "Dal Santo" "FDN"
("Modartt" OR "Pianoteq" OR "Yamaha" OR "Roland" OR "Kawai" OR "CCRMA") "sympathetic resonance" (patent OR US OR EP)
US20210074250A1 OR "Modartt" patent OR ("partial tracking" "Kalman" patent)
Explicit Search Blind Spots:
18-Month Unpublished-Application Blind Spot: Patent applications filed within roughly 18 months prior to 2026-11-21 (since approximately May 2025) remain unpublished and invisible across public patent registries2. This creates acute blind-spot exposure for Mechanism 6 (DAFx-26 nonlinear FDN shimmer published September 202613), Zynaptiq's 2026 releases (Loud, Wide, Morph 3 style transfer76), Eventide's Temperance26, and oeksound's soothe341.
Unretrieved Independent Claims & Official Expiry Dates: Retrieved database records omitted full Claim 1 wording or official USPTO/EPO expiry and maintenance records for US2017/0323632A1, US2021/0074250A1, US2021/0097964A1, US11079418B2/EP3271736B1, EP4528728B1, US10083699B2, CA2790650A1/EP11705876.8A, US11469731B2, US11158341B2, US8204240B2, US10430154B2, US7974838, EP2945159NWB1, WO2010/091077A1, WO2014/160678A3, and US19/341,434. Obtaining their official full-text claims and register statuses is mandatory prior to clearing Mechanisms 4 through 7.
Unmapped Inventor Aliases & Vendor Portfolios: Executed queries did not retrieve patent filings under Stephan Sprenger (Stephan Bernsee's birth name78) or Prosoniq80, nor product-specific patents for Zynaptiq ADAPTIVERB, PITCHMAP, UNFILTER, or UNVEIL; Christian Schörkhuber / Sonible / Audiotonix47; Modartt (whose Pianoteq manual cites "patent pending"69), Kawai, Roland, Strymon, Valhalla DSP, Universal Audio, LiquidSonics, Steinberg (VariAudio), Synchro Arts, Antares (post-2018 filings), Waves (Clarity Vx, Curves Equator), and IRCAM/CCRMA/Klapuri portfolios.
#### Works cited
_shared-context.md
2026-11-21-02-patent-landscape-brief.md
US8022286B2 - Sound-object oriented analysis and note-object, https://patents.google.com/patent/US8022286B2/en
Apparatus and method for modifying an audio signal using harmonic, https://patents.google.com/patent/CA2790650A1/en
Patents Assigned to SOUNDTHEORY LIMITED, https://patents.justia.com/assignee/soundtheory-limited
Systems and methods for identifying and remediating sound masking, https://patents.google.com/patent/US11469731B2/en
Woodrow Q. Herman Inventions, Patents and Patent Applications, https://patents.justia.com/inventor/woodrow-q-herman
US6549884B1 - Phase-vocoder pitch-shifting - Google Patents, https://patents.google.com/patent/US6549884B1/en
Patents Assigned to ZYNAPTIQ GMBH - Justia, https://patents.justia.com/assignee/zynaptiq-gmbh
WIDE Specifications - zynaptiq, https://www.zynaptiq.com/wide/wide-specifications/
Reverberator and method for reverberating an audio signal, https://patents.google.com/patent/US20170323632A1/en
EP4528728B1 - Backward-compatible integration of harmonic, https://patents.google.com/patent/EP4528728B1/pl
Gloria DAL SANTO | Aalto University, Espoo | Research profile, https://www.researchgate.net/profile/Gloria-Dal-Santo-2
SHIMMER REVERBERATION WITH NONLINEAR FEEDBACK, https://dafx.de/paper-archive/2026/papers/DAFx26_paper_05.pdf
Process for the simulation of sympathetic resonances on an, https://patents.google.com/patent/US5854438A/en
US4955057A - Reverb generator - Google Patents, https://patents.google.com/patent/US4955057A/en
US20020067836A1 - Method and device for artificial reverberation, https://patents.google.com/patent/US20020067836A1/en
US20060159285A1 - Hearing aid with frequency channels, https://patents.google.com/patent/US20060159285A1/en
Method and apparatus for encoding audio signal, and ... - Google, https://www.google.mk/patents/US20080235033
Patents Assigned to Oeksound Oy, https://patents.justia.com/assignee/oeksound-oy
Tonal/transient structural separation for audio effects - Google Patents, https://patents.google.com/patent/US10430154B2/en
US9818417B2 - High frequency regeneration of an audio signal, https://patents.google.com/patent/US9818417B2/en
US10475455B2 - Google Patents, https://patents.google.com/patent/US10475455B2/en
CN102984637B - 使好耳效应最大化的方法、听音装置- Google Patents, https://www.google.com/patents/CN102984637B?cl=zh
EP2099024A1 - Verfahren zur klangobjektorientierten Analyse und, https://patents.google.com/patent/EP2099024A1/de
Timeline - Eventide Audio, https://www.eventideaudio.com/timeline/
An Introduction to Structural Effects™ - Eventide Audio, https://www.eventideaudio.com/blog/an-introduction-to-structural-effects/
Method and system for a multi-microphone noise reduction, https://patents.google.com/patent/WO2010091077A1/en
AUDIO ENCODER AND BANDWIDTH EXTENSION DECODER, https://data.epo.org/publication-server/rest/v1.2/patents/EP2945159NWB1/document.pdf
Zynaptiq GmbH - IPqwery, https://www.ipqwery.com/ipowner/en/owner/ip/1498591-zynaptiq-gmbh.html
WO2006047600A1 - Google Patents, https://patents.google.com/patent/WO2006047600A1/de
Multi-resolution Short-time Fourier Transform Im, http://lib.tkk.fi/Dipl/2009/urn100011.pdf
US10269368B2 - Audio processing device and a method for, https://patents.google.com/patent/US10269368B2/ko
Frequency translation by high-frequency spectral envelope warping, https://patents.google.com/patent/US8000487B2/en
Spectral enhancement using digital frequency warping, https://patents.google.com/patent/US20030072464A1/en
Hearing aid system for estimating acoustic transfer functions, https://patents.google.com/patent/US20210274296A1/en
Feedback detector and a hearing device comprising a feedback, https://patents.google.com/patent/US10687152B2/en
PATENTS OFFICE JOURNAL, https://ipoi.gov.ie/media/rfjpuxf0/2392.pdf
Andreas Oliver TELL Inventions, Patents and Patent Applications, https://patents.justia.com/inventor/andreas-oliver-tell
US20110103590A1 - Audio system phase equalization, https://patents.google.com/patent/US20110103590A1/zh
oeksound, https://oeksound.com/
1apparatuses and methods for audio classifying and processing, https://patents.google.com/patent/WO2014160678A3/de
Audio Source Separation Processing Workflow Systems and Methods, https://patents.google.com/patent/US20230130844A1/en
Audio processing using distributed machine learning model, https://patents.google.com/patent/US11206485B2/en
Zynaptiq Audio and Effects PlugIns - Thomann, https://www.thomannmusic.com/zynaptiq_audio_and_effects_plugins.html
current promotions - zynaptiq, https://www.zynaptiq.com/current-promotions/
Christian Schörkhuber | alphaXiv, https://www.alphaxiv.org/@christian-schorkhuber
15 Devices you Might Need in Your Vocal Chain and Why - Sonible, https://www.sonible.com/blog/15-devices-for-vocal-chains/
US10083699B2 - Method and apparatus for processing audio data, https://patents.google.com/patent/US10083699B2/en
Rockin' Patent - IZotope Inc's "Pitch Adjusting Vocals" - Russell IP, https://www.russellip.com/rockin-patent-izotope-incs-system-and-method-for-pitch-adjusting-vocals/
Methods for extending frequency transforms to resolve features in, https://patents.google.com/patent/PL3271736T3/en
Methods and systems for neural stimulation via visual stimulation, https://patents.google.com/patent/CA3044440A1/de18
WO1998022935A2 - Formant extraction using peak-picking and, https://patents.google.com/patent/WO1998022935A2/pt
Backward-compatible integration of harmonic transposer for high, https://patents.google.com/patent/AU2018237070B2/pl
Processing of audio signals during high frequency reconstruction, https://patents.google.com/patent/CA3209829C/en%C2%A0
MY205240A - Cross product enhanced harmonic transposition, https://patents.google.com/patent/MY205240A/un
TW201246195A - Device and method for ... - Google Patents, https://patents.google.com/patent/TW201246195A/zh
US8204240B2 - Apparatus and method for artificial reverberation, https://patents.google.com/patent/US8204240B2/de
US8908875B2 - Electronic device with digital reverberator and method, https://patents.google.com/patent/US8908875B2/en
Differentiable Feedback Delay Network For Colorless Reverberation, https://research.aalto.fi/en/publications/differentiable-feedback-delay-network-for-colorless-reverberation/
Gloria Dal Santo gdalsanto - GitHub, https://github.com/gdalsanto
Differentiable Feedback Delay Network For Colorless Reverberation, https://aaltodoc.aalto.fi/items/56ee6285-9901-48e3-80a1-99b733df072a
Method and system for artificial reverberation using modal, https://patents.google.com/patent/US11049482B1/en
WO2023135359A1 - Adjustment of reverberator based on input, https://patents.google.com/patent/WO2023135359A1/zh
EP4210353A1 - An audio apparatus and method of operation, https://patents.google.com/patent/EP4210353A1/d.u.-anatomie-chirugicale-des-lambeaux-1.html
US20250292762A1 - Apparatus, Methods and Computer Programs, https://patents.google.com/patent/US20250292762A1/de
Renderers, decoders, encoders, methods and bitstreams using, https://patents.google.com/patent/US20240292178A1/en
Auto-Tune, autocorrelation, and seismic analysis - Valhalla DSP, https://valhalladsp.com/2009/05/21/auto-tune-autocorrelation-and-seismic-analysis/
MODARTT Presents PIANOTEQ 3.6 - Strumenti Musicali, https://www.strumentimusicali.net/manuali/MODART_PIANOTEQ_ENG.pdf
Why can I hear faint resonances and other sounds from notes on my, https://kawaius.com/faq/why-can-i-hear-faint-resonances-and-other-sounds-from-notes-on-my-digital-piano
Young & Thompson - PlainSite, https://www.plainsite.org/profiles/young-and-thompson/
Piano With True, Detailed Sympathetic Resonance? | VI-CONTROL, https://vi-control.net/community/threads/piano-with-true-detailed-sympathetic-resonance.168882/
Companding system and method to reduce quantization noise using, https://eureka.patsnap.com/patent/US20250069616A1
Modulation vocoder for analysis, processing and synthesis of audio, https://repo.uni-hannover.de/server/api/core/bitstreams/d1aa1e14-47f6-42b1-86d5-a197b54ed19d/content
Learning Filters in Feedback Delay Networks From Noisy Room, https://aes.org/publications/elibrary-page/23444.pdf
Zynaptiq introduce Loud & Wide - Sound On Sound, https://www.soundonsound.com/news/zynaptiq-introduce-loud-wide
MORPH 3 & MORPH 3 PRO Out Now! - zynaptiq, https://www.zynaptiq.com/morph-3-morph-3-pro-out-now/
Stephan Bernsee, https://a.osmarks.net/content/wikipedia_en_all_maxi_2020-08/A/Stephan_Bernsee
Stephan Bernsee - Wikipedia, https://en.wikipedia.org/wiki/Stephan_Bernsee
Stephan M. Bernsee's research works - ResearchGate, https://www.researchgate.net/scientific-contributions/Stephan-M-Bernsee-2053147271
Erik Gavriluk Date: 15 May 2024 Subject - Commerce Commission, https://www.comcom.govt.nz/__data/assets/pdf_file/0028/353773/Erik-Gavriluk-Cross-submission-in-response-to-inMusic-submission-23-May-2024.pdf