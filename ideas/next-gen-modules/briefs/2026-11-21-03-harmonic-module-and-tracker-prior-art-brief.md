# Harmonic contour filter + causal partial tracker: prior art, artefacts, evaluation

*Draft for Kim to send to an external deep-research agent. 2026-11-21. Prepend `_shared-context.md`.
Goal: find **existing** tools, papers and open-source code (verify they are real) that tell us how the two
pieces below sound in practice, where they fail, and how to measure them. The previous report covered the
math; this brief is about behaviour, artefacts and evaluation.*

## What we intend to build
- **Harmonic module** (the plugin has an empty "Harmonic" slot today). A per-bin, smoothly varying
  **harmonic mask** that boosts or cuts energy on the harmonic series of the pitches present, computed from
  polyphonic pitch salience (Klapuri 2006 harmonic summation) on the input or a sidechain. Modes: **Track**
  (follow the source), **Hold** (latch the current chord), **Keyboard** (pitches from MIDI). Optional later:
  snap partials to a scale/chord via phase-locked shifting.
- **Partial tracker** (shared infrastructure for the Harmonic module, additive resynthesis and sympathetic
  resonance): causal, ≤ 256 tracks, phase-difference IF + Kalman prediction + Hungarian assignment +
  masking-threshold pruning with hysteresis.

## Questions
1. **Shipped prior art — harmonic filtering.** Which commercial or open-source tools do pitch- or
   harmonic-aware spectral filtering (harmonic EQ, tonal/noise separation, "follow the chord" filtering, MIDI-
   keyed comb or resonator banks)? For each: what it does, latency, whether it is polyphonic, known artefacts
   users complain about. Candidates to verify, not assume: Zynaptiq UNFILTER/PITCHMAP, iZotope RX tonal
   tools, Kilohearts Resonator, Bitwig's own spectral/harmonic devices, MeldaProduction, Sonible, Melodyne.
2. **Continuous salience masks.** Is there literature on applying *unthresholded* pitch salience as a soft
   filter (rather than estimating discrete notes)? Known artefacts: musical noise, octave ghosts (sub-octave
   salience leaking bass), smearing on vibrato, chord-change lag. Which temporal/spectral smoothing schemes
   are published to control them?
3. **Lightweight polyphonic pitch salience, 2018–2026.** Anything better than Klapuri 2006 that still fits
   roughly 50–100 µs per hop at N = 4096 on one CPU core with no allocation? Include tiny neural salience
   models only if they can run deterministically on the audio thread; say what the cost is.
4. **Open-source causal partial trackers.** Code we can study (with licence): e.g. Loris, SMS-tools, ATS,
   SPEAR (closed?), libsms, Csound's `partials`/`pvsbuffer` family, SuperCollider spectral UGens, any Rust
   crates. Which are strictly causal, what assignment strategy they use, and their known failure modes
   (track swaps at crossings, birth/death chatter, vibrato breakage).
5. **Evaluation.** How do papers measure (a) partial-tracking quality (track-swap counts, reconstruction
   SNR, standard test signals), and (b) the perceptual quality of a harmonic mask/filter (objective metrics
   such as ViSQOL/PEAQ-style measures, listening-test designs)? We want a small, automatable test battery we
   can run in Rust unit tests plus a short listening checklist.
6. **Interaction with phase.** Our phase rule: never linear-blend audible phases; blends are done in complex
   space; accumulators are wrapped every hop. Any published guidance on mask-induced phase artefacts when a
   soft gain mask varies quickly across neighbouring bins at 4× overlap?

## Ask
Ranked list of the most useful prior art per question, with links and a one-line "what to take from it".
Explicitly separate verified facts from your inference. If commercial behaviour is only known from marketing
or forum posts, label it that way.
