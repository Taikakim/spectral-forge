> **Status (2026-12-27): APPROVED — not started.** Approved by Kim 2026-12-27 in conversation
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
