# Verify and fill the gaps in the WOLA resynthesis / reverb / harmonic-filter report

*Draft for Kim to send to an external deep-research agent. 2026-11-21. Prepend `_shared-context.md`.
Goal: **verify, don't invent.** Retrieve primary full texts the previous report could not, and confirm or
refute its self-derived claims. We are about to implement from it; wrong numbers here become shipped bugs.*

## The question
For each claim below: is it **confirmed, contradicted, or unsupported** by primary literature (full text, not
abstracts)? Quote the governing equation(s) with paper + equation number. If a claim is the report's own
derivation and nothing published covers it, say so plainly and, where feasible, sanity-check the math.

## Items to verify
1. **Non-stationary sinusoid spectra under a Hann window.** Retrieve full texts of Depalle & Hélie (1997),
   Marchand & Depalle (2008, generalized polynomial sinusoidal model), Hamilton, Depalle & Marchand (WASPAA
   2009), Hamilton & Depalle (ICASSP 2012), Marchand (EUSIPCO 2013). We need the closed-form spectrum of a
   windowed sinusoid with linear AM + linear FM, for synthesis (splatting), not only estimation. Compare with
   the report's first-order Taylor-moment kernel (W₀, W₀′, −W₀″ tables) — same thing, a special case, or wrong?
2. **FFT⁻¹ synthesis with a fixed, non-removable synthesis window.** Rodet & Depalle (1992) and Freed, Rodet
   & Depalle (1993, "Synthesis of hundreds of sinusoidal partials…") divide out the window after the IFFT. We
   cannot (Master applies periodic Hann to every slot's output). Is there published work designing the splat
   kernel *jointly* with a fixed synthesis window so the product is COLA? The report claims 7-term cosine
   kernels whose product with Hann (or root-Hann) cancels the 4th harmonic exactly, giving −98 to −107 dB at
   K = 9. Check the reasoning; give the sidelobe/COLA trade-off if published.
3. **Instantaneous-frequency alias limit.** The report says phase-difference IF "aliases if drift exceeds 0.5
   bins/hop" and clamps Kalman velocity at 0.45 bins/hop. Our understanding: with hop H = N/4, the
   phase-deviation estimate is unambiguous for a frequency offset of ±N/(2H) = ±2 bins from the bin centre.
   Is the report conflating *frequency offset* with *frequency change per hop* (chirp)? Give the correct limits
   for both, with references (Laroche & Dolson 1999; Puckette & Brown; Lagrange & Marchand 2007 JAES).
4. **Partial-tracking cost function.** Lagrange, Marchand & Rault (IEEE TASLP 2007; DAFx 2003): exact cost
   terms and weights, the linear-prediction trajectory model, and whether any **strictly causal** variant
   (no future frames) is published. Also: is Kalman + Hungarian partial tracking published (who, results)?
5. **Psychoacoustic pruning of partials.** Prior art for pruning sinusoidal tracks by signal-to-mask ratio —
   e.g. ATS (Pampin), SMS (Serra), Loris, SPEAR, MPEG-1 psychoacoustic model 1/2. Does any of them use
   hysteresis to avoid "birdies" from tracks hovering at the threshold? Give the spreading-function slopes they use.
6. **Crossband STFT filtering energy.** Avargel & Cohen (TASLP 2007; TSP 2010): is there a published figure
   for the fraction of an LTI system's energy captured by crossband radius P = 0/1/2/3 under Hann/Hann 4×
   overlap? The report computes 48% / 95% / 99.9% / 99.99%. Confirm or give the correct expression.
7. **Dal Santo, Pi, Prawda, Schlecht, Välimäki — "Shimmer Reverberation with Nonlinear Feedback Delay
   Networks", DAFx 2026.** Retrieve the full paper. Quote the passivity / energy-preservation condition, the
   DC-blocker requirement and the adaptive energy compensation (report's "Eq. 2, 7, 8"). Does the paper itself
   discuss any frequency-domain or STFT-domain realisation?
8. **Klapuri (ISMIR 2006) salience constants.** The report says the harmonic weighting constants (α, β) were
   not in the extract. Retrieve them, plus the critical-band whitening (ν) exponent and the period grid.

## Ask
A table: item → verdict (confirmed / contradicted / unsupported-but-plausible / unsupported-and-doubtful) →
primary reference with equation numbers → what we should change in the design. Flag anything where the
report's number would cause an audible artefact if used as-is. Prefer open-access PDFs; give URLs.
