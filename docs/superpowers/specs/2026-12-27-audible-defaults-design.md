> **Status (2026-12-29): IN PROGRESS (built 2026-12-29; Bitwig check pending)** (deviations in "As built" at the end; Bitwig check pending: `docs/superpowers/2026-12-27-audible-defaults-bitwig-checklist.md`). Approved by Kim 2026-12-27 in conversation
> ("1 ok, 2 yes, 3 yes"). Plan: `docs/superpowers/plans/2026-12-27-audible-defaults.md`.

# Audible defaults for every module mode — design

## Intent

Kim: "it's preferable every module does something at a rich signal peaking at around -10 dB."
A freshly assigned slot, with the curves it loads with, must audibly change a rich signal, and
must never silence it or blow it up. Today many modes do nothing at default, a few are silent or
much louder (survey 2026-12-27, `tests/module_default_effect.rs`).

## Survey (2026-12-27, signal peak -10 dBFS / RMS -25 dBFS, default curves, slot 0)

`change` = residual vs the empty-slot output; `level` = output vs empty-slot output.

- Dangerous: Circuit Vactrol (silent), Life Stiction (silent), Future Print-Through (level -36),
  Geometry Helmholtz (-15), Circuit Transformer Saturation (-14), Circuit Bias Fuzz (-8),
  Kinetics Hooke (+26), Modulate FM Network (+14), Modulate Diode RM with sidechain (+11),
  Punch Direct with sidechain (level -15).
- No audible effect (change < -40 dB): Contrast (Spatial, Temporal, Tilt); Kinetics (Gravity Well,
  Inertial Mass, Orbital Phase, Ferromagnetism, Thermal Expansion, Tuning Fork, Diamagnet);
  Life (Viscosity, Surface Tension, Non-Newtonian, Capillary, Brownian); Modulate (Phase Phaser,
  Gravity Phaser, PLL Tear; RM/FM Matrix even with a sidechain); Circuit (Power Sag, Component
  Drift); Past (Granular, Convolution); Geometry Chladni; Harmony (Formant Rotation, Lifter).
- Faint (-40..-20 dB): Modulate Ground Loop, Harmony Companding, Circuit Crossover Distortion.
- Also found: Harmony Lifter Envelope Gain at 2.0 = +27 dB.

## Decisions (Kim, 2026-12-27)

1. **Recalibrate inside the mode.** The neutral curve (gain 1.0, as loaded) maps to a moderate,
   audible setting of that mode. Curves belong to the slot, not the mode, so default curve shapes
   cannot do this per mode. Saved projects that use a recalibrated mode will sound different: OK.
2. **Exempt, stay neutral at default:** Gain, Mid/Side, T/S Split.
3. Execution: subagent-driven, Sonnet implementers, Opus reviewers, Haiku for docs.

## Acceptance

On the survey signal, through the real pipeline, with the default curves of a freshly assigned
slot:

- `change >= -20 dB` (clearly audible), and
- output `level` within **-6 .. +3 dB** of the empty-slot output.
- Extremes: with every curve of the slot flat at 0.0, and again flat at 2.0, the output stays
  finite and its level is **<= +9 dB**.

Exemptions from the audibility rule (the level and extreme rules still apply):

- Gain, Mid/Side, T/S Split (decision 2).
- Sidechain-only modes without a sidechain: Punch (Direct, Inverse), Modulate RM/FM Matrix and
  Diode RM. With a sidechain they must pass the full rule.
- Rhythm: needs the host transport playing, which the test rig cannot advance. Checked in Bitwig.

## Calls made by Claude (correct me)

- Dynamics (change -22.7 dB: a gentle 2:1 above -20 dBFS per bin) is exempt from audibility. It is
  the plugin's core compressor and its calibration is the reference other modules copy; changing
  its default is a separate decision.
- The display configs (UI spec §1) stay as they are unless a curve's displayed unit would become
  false. Harmony and most modules show abstract percent, so "100 %" now means "this mode's default
  setting". Per-mode help states what 100 % does.
- Gain › Add with a sidechain (+18 dB) is outside this work (Gain is exempt and adds the sidechain
  by design); listed for Kim.

## As built (2026-12-29)

Commits run from `d2c74c4` to `703b5eb` (`git log --oneline 29d0cb2..HEAD`). Per-task numbers are in
`.superpowers/sdd/2026-12-27-audible-defaults/` (local scratch, not in git).

Deviations and additions:

- **Per-mode recalibrations went further than the failing list in places.** Life Yield was retuned
  for margin (its level sat on the -6 limit at FFT 8192 and at +10 dB). Circuit's make-up gain
  falls fast and rises slowly in the dB domain, and holds through short gaps. A fast rise pumped the
  background on every kick. Harmony Formant Rotation and Lifter moved their
  neutral point: Shift Ratio (Formant Rotation curve 4), Envelope Gain (Lifter curve 3) and Pitch Gain
  (Lifter curve 4) are identity at 75 %, so the 100 % natural line on those curves no longer marks
  identity. Open item: Lifter's Envelope Gain range above 100 % (1.4 to 1.8) cannot be reached on the 0-100 %
  display axis. Punch Direct's depth is 0..0.3 over Carve Depth
  gain 0..1, and 0.3..1.0 over 1..2.
- **New default curve shapes** (Contrast Ratio about 2:1, Past Threshold and Freeze Threshold about
  -60 dBFS) apply only to freshly assigned slots. Saved slots keep their stored nodes.
- **Phase fixes.** With PLPV on, the phase rotations of Kinetics (Orbital,
  Ferromagnetism, Thermal, Tuning Fork) and Modulate (Phase Phaser, Gravity Phaser, PLL Tear, RM/FM)
  were discarded by the pipeline. They now act on the unwrapped trajectory, and their accumulators
  are wrapped each hop (`specs/2026-05-06-phase-handling.md` §7).
- **Task 9 triage (not in the original plan):** Freeze state per channel, first capture once its
  window is at least about 3/4 full of signal; Phase Smear static make-up gain (up to +6 dB); Bin Swapper Reach in Hz; back
  sends forward-only. The matrix help says back sends are silent; the engine had let them feed back
  and grow.
- **FxMatrix velocity per channel (Task 4 fix round):** `FxMatrix::prev_mags` is kept per channel, so
  Life Stiction and Non-Newtonian read their own channel's velocity. They differed in Independent and
  Mid/Side stereo before (CHANGELOG "Fixed").
- **Sidechain sync (Kim's report, not in the plan):** `src/dsp/sc_stft.rs` keeps sidechain frames in
  step with the main STFT at any buffer size and while the aux starts; "sidechain active" no longer
  flickers. Tests in `tests/sidechain_sync.rs`.
- **Harness additions:** the survey rig resets parameter smoothers as a host does; level is checked
  at FFT 512 and the flat-curve extremes run with a sidechain too.
- **Not checked by the harness:** Rhythm (needs the transport). Covered by the Bitwig checklist.
- **Left as is:** the 10 `--features probe` failures in `tests/calibration_roundtrip.rs` (stale
  expectations; they failed before this work). The PhaseSmear PLPV toggle has no audible effect while
  global PLPV is on (pre-existing; a pipeline decision is open). Gain › Add with a sidechain (listed
  above) is unchanged.
