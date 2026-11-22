# Patent landscape for the next Spectral Forge mechanisms

*Prepend `_shared-context.md`. Date of brief: 2026-11-21.
Goal: a **technical freedom-to-operate risk map, not legal advice** — identify live patents and pending applications (US and EP at minimum) whose independent claims plausibly read on the mechanisms below, so we can design around them before writing code. Note: oeksound's Hilbert/convolution resonance-suppression family (US 10,587,238; US 2019/0131951; US 2024/0194218; US 2026/0057866) is already known and avoided; include those only if a specific claim reads directly on one of the items below.*

## Temporal & Legal Framing Rules
- **20-year expiration cutoff:** As of November 2026, patents with an earliest effective non-provisional filing date before **November 2006** are *presumptively* expired. **Exceptions to check before moving anything to Prior Art:** US Patent Term Adjustment (PTA) or Extension can push expiry past 20 years — read the actual expiry date from the USPTO/Google Patents record, don't compute it; a terminal disclaimer can shorten it; continuations-in-part carry a later date for their new matter (standard continuations share the parent's expiry). Patents lapsed for unpaid maintenance fees are dead but note them (they are still prior art). Do **not** list genuinely expired patents as infringement risks — place them in the **Prior Art** column.
- **Safe-harbor delta:** Where a live post-2006 patent builds on pre-2006 academic or commercial prior art, explicitly isolate the **narrowing delta** required by the live independent claim so we can see whether sticking to the pre-2006 formulation avoids infringement.
- **Architecture check (state it accurately — do not over-claim):** Spectral Forge modules operate on STFT spectra (`&mut [Complex<f32>]`) once per hop; there are **no time-domain delay lines or waveguides** inside modules, and **no lookahead frames** (reported latency = one FFT frame). However, modules **do keep multi-hop state**: ring buffers of past spectra (up to 16 s), and the proposed reverb uses FDN delays of whole hops (i.e. delay lines in the frame domain). The inter-slot routing matrix adds 1-hop feedback. Flag where an independent claim *requires* time-domain delay lines, sample-rate waveguides or multi-frame lookahead — but **do not treat "frame-domain delay" as automatically outside a claim that recites a generic "delay line" or "delay element"**; say how the claim language reads on a delay counted in STFT hops.

## Mechanisms to clear (each is a candidate module or shared kernel)
1. **STFT-domain additive resynthesis** — splatting tracked sinusoids into the spectrum as precomputed lobe kernels (`FFT⁻¹` synthesis, Rodet–Depalle lineage), including AM/FM slope terms and kernels jointly optimized with the fixed periodic Hann synthesis window.
2. **Causal partial tracking** — peak picking + instantaneous frequency + 2-state Kalman prediction + optimal (Hungarian) assignment, with psychoacoustic (Bark masking-threshold) pruning and hysteresis.
3. **Harmonic contour filtering** — computing polyphonic pitch salience (Klapuri harmonic summation) from the input or a sidechain and applying it as a continuous per-bin harmonic mask; modes that follow the input ("Track"), latch it ("Hold"), or take pitches from MIDI ("Keyboard").
4. **Phase-locked pitch shifting / harmonic quantisation in the frequency domain** — Laroche–Dolson identity phase locking, Voronoi / region-of-influence peak shifting, snapping partials to a musical scale/chord.
5. **STFT-domain reverberation** — feedback delay networks (FDNs) whose delays are integer STFT hops, crossband (neighbour-bin) diffusion/scattering kernels, per-bin decay (frequency-dependent T60), and spectral freeze-reverb.
6. **Shimmer & nonlinear FDN feedback** — pitch-shifting (octave/fifth) inside an STFT reverb feedback loop; nonlinear elements inside FDN feedback (rectifiers, ring modulation).
7. **Sympathetic resonance** — reinforcing tracked partials that sit at musical intervals (octave, fifth, fourth) from other active partials using a bounded coupling matrix in the spectral domain.

## Required Analysis per Mechanism
1. **Live patents/applications** whose **independent claims** plausibly read on the mechanism: publication/patent number, assignee, title, earliest priority date, expected expiration date (from the official record), legal status (granted / pending / lapsed), and jurisdictions (US, EP).
2. **Limiting elements:** Plain-language breakdown of every required element in the broadest independent claim.
3. **Exposure & architectural mismatch:** Does our mechanism hit *all* elements of the independent claim? Highlight any element our STFT-only, zero-lookahead architecture genuinely avoids (see the architecture check above for what it does *not* avoid).
4. **Design-around:** Concrete algorithmic change to drop at least one required claim element without losing musical utility.
5. **Safe-harbor prior art:** Pre-claim academic papers, open-source code, or shipped products (especially pre-2006) that establish what is safely in the public domain.

## Specific Leads to Check (verify existence and legal status—do not assume)
- **Priority — already-shipped code:** **Zynaptiq US 11,079,418** (reported as claiming cross-frequency phase coupling between adjacent bins). Spectral Forge *already ships* Laroche–Dolson identity phase locking (peaks + Voronoi skirts, adjacent-bin phases set relative to the peak). A prior report asserted this "stays cleanly outside" the claim without a claim-element analysis — do that analysis explicitly. Also **Eventide US 10,430,154 B2** (tonal/transient split gated by sub-band-normalised peak magnitude + frame temporal centroid) and **Soundtheory US 10,142,760 B1 / US 11,373,665 B2** (adaptive frequency-response EQ) against mechanism 3 (a signal-adaptive harmonic mask is arguably an adaptive EQ).
- **Zynaptiq:** Specifically **ADAPTIVERB** (harmonic filtering + reverb + freeze), **PITCHMAP**, **UNFILTER**, and **UNVEIL** (and any patents by Stephan Bernsee / Denis Gökdag).
- **Celemony:** Melodyne DNA / polyphonic spectral note editing and pitch quantization (post-2006 filings).
- **Pitch-shifting / phase-vocoder lineage:** any patents naming Jean Laroche and/or Mark Dolson (E-mu / Creative era) — likely expired, but confirm dates and list as prior art.
- **Hearing-aid & audio-codec portfolios (for Mechanisms 1, 2, 4):** Oticon, Sonova/Phonak, Starkey, Dolby Laboratories, and Fraunhofer IIS (low-latency STFT sinusoidal tracking + masking, SBR, harmonic transposition, phase locking).
- **EQ / Unmasking / Pitch vendors (for Mechanisms 3 & 4):** Waves (Clarity Vx, Curves Equator), Sonible (smart:EQ, entropy:EQ), iZotope (RX, Neutron, Nectar), Soundtheory (Gullfoss), Antares, Synchro Arts, Steinberg (VariAudio), Accusonus.
- **Reverb & Modeling vendors (for Mechanisms 5, 6, 7):** Eventide (shimmer / Blackhole / H3000 lineage), Strymon (BigSky / NightSky), Valhalla DSP, Universal Audio, LiquidSonics, Yamaha, Roland, Kawai, Modartt (Pianoteq sympathetic resonance).
- **Academic spin-offs:** Aalto University (Välimäki, Schlecht — FDN scattering/crossband reverb), CCRMA / Stanford, IRCAM / CNRS.

## Deliverable Format
1. **One structured table per mechanism** (`Patent / Status / Expiry` | `Independent Claim Limiting Elements` | `Exposure & Architectural Mismatch` | `Design-Around` | `Prior Art & Safe Harbor`).
2. **Overall Risk Ranking:** Group all 7 mechanisms into **Clear / Low Risk**, **Proceed with Specific Design-Around**, or **High Risk / Avoid**, ranked from safest to riskiest.
3. **Search Scope Audit:** Explicitly list the databases queried (e.g., Google Patents, Espacenet, USPTO), CPC classification codes searched, exact query strings used, cutoff date, and any blind spots not covered. Note that applications filed in the last ~18 months are unpublished and therefore invisible — state that blind spot explicitly.
