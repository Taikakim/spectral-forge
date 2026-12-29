> **Status (2026-12-29): IN PROGRESS (built 2026-12-29; Bitwig check pending)** on `feature/next-gen-modules-plans` (Tasks 1–10, plus the sidechain sync fix). Bitwig check pending: `docs/superpowers/2026-12-27-audible-defaults-bitwig-checklist.md`. Deviations: spec "As built".

# Audible Defaults Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every module mode audibly changes a rich signal with the curves a fresh slot loads with,
and none silences or blows up the signal.

**Architecture:** A shared test harness drives each (module, mode) through the real
`Pipeline::process` on a fixed rich signal and checks change, level, extremes and silence. One task
per module recalibrates the failing modes inside their kernels so curve gain 1.0 means a moderate
setting, and updates that mode's help text.

**Tech Stack:** Rust, nih-plug, existing `tests/common/pipeline_rig.rs`.

**Spec:** `docs/superpowers/specs/2026-12-27-audible-defaults-design.md`

## Global Constraints

- Acceptance per mode (default curves, survey signal): `change >= -20 dB`; output `level` in
  `-6 .. +3 dB` of the empty-slot output.
- Extremes: every curve of the slot flat at 0.0, and flat at 2.0 → output finite, level `<= +9 dB`.
- Silence: silent input → output peak `<= -80 dBFS` after the first 40 blocks.
- Audibility exemptions (level, extreme and silence rules still apply): Gain, Mid/Side, T/S Split,
  Dynamics, Rhythm (transport), and sidechain-only modes without a sidechain (Punch Direct/Inverse,
  Modulate RM/FM Matrix, Diode RM). With a sidechain those must pass the full rule.
- Recalibrate inside the mode's kernel (mapping constants from curve value to the mode's
  parameter). No new curves, params or persisted fields. Do not touch other modules.
- If a curve means the same in every mode of a module and its display has physical units, changing
  that module's default curve shape in `editor::curve::default_nodes_for_module_curve` is allowed
  instead (Contrast is the expected case).
- Display configs (`editor/curve_config.rs`, UI spec §1) stay unchanged unless a curve's displayed
  unit would become false. If so, stop and report DONE_WITH_CONCERNS; do not improvise.
- Curve names are fixed by UI spec §8 (`label_overrides`); do not rename.
- Each changed mode's per-curve help (the `multi_mode_curve_help` table in `editor/help_box.rs`, or
  the module's own `help_for`) states what 100 % does now, keeps the "Mode · Name — …" form, ≤ 200
  characters per entry.
- Real-time rules: no allocation, locks or I/O on the audio thread.
- Phase code follows `docs/superpowers/specs/2026-05-06-phase-handling.md` (wrap every hop, no
  linear blends of audible phase).
- Stage files explicitly; never `git add -A` / `commit -a`; never commit `Cargo.toml`,
  `.claude/scheduled_tasks.lock`, `examples/note_stats.rs`. Trailer: `Co-Authored-By: <your
  model> <noreply@anthropic.com>`.

## Review Focus

1. Other FFT sizes: a calibration in bins can collapse at FFT 512 or explode at 8192 → each module
   test also runs the level rule at FFT 8192 (Task 1 harness, `check_module`).
2. Silent or near-silent input: generator-style modes (hum, noise, Brownian, drift) must not invent
   sound from nothing → silence rule in the harness.
3. Curves pushed to the edges: bells drawn far above the graph reach 2.0+ → extremes rule.
4. Sidechain connected but quiet or unrelated: SC modes must stay within level → SC run in the
   harness for every module with `supports_sidechain`.
5. Long holds of physics/state modes (Kinetics, Life, Circuit sag/drift): energy creeping up over
   seconds → harness measures the last 2/3 of 240 blocks; reviewers check accumulators are bounded.

---

### Task 1: Module survey harness and per-module tests

**Files:**
- Create: `tests/common/module_survey.rs`
- Modify: `tests/common/mod.rs` (add `pub mod module_survey;`)
- Modify: `tests/module_default_effect.rs` (exists, uncommitted: keep the survey, move helpers out)

**Interfaces:**
- Produces (in `tests/common/module_survey.rs`):
  - `pub const CHANGE_MIN_DB: f32 = -20.0; LEVEL_MIN_DB: f32 = -6.0; LEVEL_MAX_DB: f32 = 3.0;
    EXTREME_MAX_DB: f32 = 9.0; SILENCE_MAX_DBFS: f32 = -80.0;`
  - `pub fn rich(from: usize, n: usize, seed: u32) -> [Vec<f32>; 2]` (as in the current file)
  - `pub fn measure(ty: ModuleType, set_mode: &dyn Fn(&SpectralForgeParams), sc: bool, fft: usize) -> (f32, f32)` — (change dB, level dB)
  - `pub fn measure_flat(ty, set_mode, gain: f32, fft: usize) -> (bool, f32)` — every curve flat at `gain`; (all finite, level dB)
  - `pub fn silence_peak_dbfs(ty, set_mode) -> f32`
  - `pub fn modes_of(ty: ModuleType) -> Vec<(String, Box<dyn Fn(&SpectralForgeParams)>)>` (from `all_cases`)
  - `pub fn check_module(ty: ModuleType)` — runs every rule for every mode of `ty`, collects all
    failures and panics once with a table of them (mode, rule, value).
- Later tasks: remove `#[ignore]` from their module's test in `tests/module_default_effect.rs`.

- [ ] **Step 1:** Move the helpers into `module_survey.rs`, add the FFT argument (the rig builds the
  pipeline at that size and publishes default curves at that size), `measure_flat`,
  `silence_peak_dbfs`, `check_module`. Exemptions live in one `fn exempt_from_audibility(ty, mode,
  sc) -> bool` matching the Global Constraints list. `check_module` runs: default change+level at
  FFT 2048 (and with SC when `supports_sidechain`), level-only at FFT 8192, extremes at 0.0 and 2.0
  (FFT 2048), silence.
- [ ] **Step 2:** In `tests/module_default_effect.rs` keep `survey_default_effect` (ignored) and add
  one test per module: `defaults_dynamics`, `defaults_freeze`, `defaults_phase_smear`,
  `defaults_contrast`, `defaults_gain`, `defaults_mid_side`, `defaults_ts_split`, `defaults_future`,
  `defaults_punch`, `defaults_rhythm`, `defaults_geometry`, `defaults_modulate`, `defaults_circuit`,
  `defaults_life`, `defaults_past`, `defaults_kinetics`, `defaults_harmony`, each
  `check_module(ModuleType::X)` on a 256 MB-stack thread.
- [ ] **Step 3:** Run `cargo test --release --test module_default_effect -- --include-ignored
  --nocapture 2>&1 | tail -80`. Mark every module test that fails `#[ignore = "pending: <task>"]`
  using this plan's task titles; leave passing ones live. Expected failing: Contrast, Future, Punch,
  Geometry, Modulate, Circuit, Life, Past, Kinetics, Harmony. If any other module fails (likely an
  extreme or silence rule), keep it ignored as `"pending: triage"` and list it in your report with
  the failing values.
- [ ] **Step 4:** Report the runtime of the live tests in debug (`cargo test --test
  module_default_effect`). If over 120 s, reduce blocks for the extreme/silence runs (not the
  default run) and say so.
- [ ] **Step 5:** `cargo test` passes. Commit `tests/common/module_survey.rs tests/common/mod.rs
  tests/module_default_effect.rs`.

### Task 2: Kinetics

**Files:** Modify `src/dsp/modules/kinetics.rs` (and `physics_helpers.rs` only if the cause is
there), `src/editor/help_box.rs` (Kinetics entries); Test: `defaults_kinetics`.

Survey (change / level): Hooke +25.7 / +25.8 (loud); Gravity Well, Inertial Mass, Orbital Phase,
Ferromagnetism, Thermal Expansion, Tuning Fork, Diamagnet: no change. Inertial Mass only writes
`BinPhysics.mass` for later slots; make its own output audibly reflect the mass (e.g. per-bin
inertia smoothing of magnitude scaled by mass) at default.

- [ ] **Step 1:** Remove `#[ignore]` from `defaults_kinetics`; run it; confirm the failure table.
- [ ] **Step 2:** Find each failing mode's cause (print the per-mode parameter values the kernel
  derives at curve 1.0) and recalibrate. Hooke first: find why it gains 26 dB and bound it.
- [ ] **Step 3:** Update the Kinetics help entries for every changed mode.
- [ ] **Step 4:** `cargo test --release --test module_default_effect defaults_kinetics` and
  `cargo test` pass. Commit.

### Task 3: Circuit

**Files:** `src/dsp/modules/circuit.rs`, `src/editor/help_box.rs` (Circuit entries); Test:
`defaults_circuit`.

Survey: Vactrol 0.0 / silent; Transformer Saturation -0.9 / -13.7; Bias Fuzz +0.1 / -7.9; Power
Sag and Component Drift no change; Crossover Distortion -21.1 / -0.3 (faint).

- [ ] **Step 1:** Un-ignore `defaults_circuit`; run; confirm.
- [ ] **Step 2:** Fix the silent and level-dropping modes first (Vactrol, Transformer, Bias Fuzz:
  saturators should keep level roughly matched, e.g. make-up after the clipper), then Power Sag,
  Component Drift, Crossover.
- [ ] **Step 3:** Update Circuit help entries for changed modes.
- [ ] **Step 4:** Tests pass (`defaults_circuit`, `cargo test`). Commit.

### Task 4: Life

**Files:** `src/dsp/modules/life.rs`, `src/editor/help_box.rs` (Life entries); Test:
`defaults_life`.

Survey: Stiction 0.0 / silent; Viscosity, Surface Tension, Non-Newtonian, Capillary, Brownian: no
change. Brownian must not create sound from silence (silence rule).

- [ ] **Step 1:** Un-ignore `defaults_life`; run; confirm.
- [ ] **Step 2:** Fix Stiction's silence first, then the five inert modes.
- [ ] **Step 3:** Update Life help entries for changed modes.
- [ ] **Step 4:** Tests pass. Commit.

### Task 5: Modulate

**Files:** `src/dsp/modules/modulate.rs`, `src/editor/help_box.rs` (Modulate entries); Test:
`defaults_modulate`.

Survey: FM Network +12.3 / +13.7 (loud); Diode RM with sidechain +9.4 / +11.2 (loud); Phase Phaser,
Gravity Phaser, PLL Tear: no change (the Phase Phaser LFO argument advances 0.01 rad per hop and
its rotation is gated by `mag / thresh` — check both); Ground Loop -32.7 (faint); RM/FM Matrix: no
change even with a sidechain (find why; it must work with one).

- [ ] **Step 1:** Un-ignore `defaults_modulate`; run; confirm.
- [ ] **Step 2:** Bound FM Network and Diode RM first; then the inert and faint modes; then RM/FM
  with a sidechain. Phase-rotating modes follow the phase-handling spec.
- [ ] **Step 3:** Update Modulate help entries for changed modes.
- [ ] **Step 4:** Tests pass. Commit.

### Task 6: Future, Geometry and Punch

**Files:** `src/dsp/modules/future.rs` (its `help_for` texts too), `src/dsp/modules/geometry.rs`,
`src/dsp/modules/punch.rs`, `src/editor/help_box.rs` (Geometry, Punch entries); Tests:
`defaults_future`, `defaults_geometry`, `defaults_punch`.

Survey: Future Print-Through -0.1 / -35.9 (output nearly silent: its Mix replaces the bin with the
ring read, and the ring holds a 5 % leak); Geometry Helmholtz -0.1 / -14.9; Geometry Chladni -40.1
(no change); Punch Direct with sidechain -1.2 / -14.6 (carves too deep at default), Inverse with
sidechain passes.

- [ ] **Step 1:** Un-ignore the three tests; run; confirm.
- [ ] **Step 2:** Fix Print-Through and Helmholtz levels, Chladni audibility, Punch Direct depth.
- [ ] **Step 3:** Update help (Future `help_for`, Geometry and Punch table entries) for changed modes.
- [ ] **Step 4:** Tests pass. Commit.

### Task 7: Harmony

**Files:** `src/dsp/modules/harmony.rs`, `src/editor/help_box.rs` (Harmony entries),
`tests/harmony_modes_effect.rs` (update its doc comment and the moved-curve cases if the mapping
changes); Test: `defaults_harmony`.

Survey: Formant Rotation no change (identity at ratio 1.0); Lifter no change (gains 1.0 = identity)
and Envelope Gain 2.0 → +27 dB; Companding -20.2 (faint; max cut 2.5 dB). Chordification By bin
with the Spectrum source must stay bit-identical to before (`spectrum_by_bin_is_bit_identical_to_before`).

- [ ] **Step 1:** Un-ignore `defaults_harmony`; run; confirm.
- [ ] **Step 2:** Formant Rotation: curve 1.0 maps to an audible shift; full 0.5×–2.0× range still
  reachable. Lifter: 1.0 maps to an audible envelope/pitch emphasis, and both gains are bounded so
  the extremes rule holds. Companding: deeper cut range so 1.0 is clearly audible.
- [ ] **Step 3:** Update Harmony help entries (Shift Ratio, Envelope Gain, Pitch Gain, Overtone Cut).
- [ ] **Step 4:** Tests pass (incl. `tests/harmony_module.rs`). Commit.

### Task 8: Contrast and Past

**Files:** `src/dsp/modules/contrast.rs` or `src/editor/curve.rs`
(`default_nodes_for_module_curve`, see Global Constraints), `src/dsp/modules/past.rs` (its
`help_for` texts too), `src/editor/help_box.rs` if Contrast help changes; Tests:
`defaults_contrast`, `defaults_past`.

Survey: Contrast Spatial, Temporal, Tilt: no change (ratio curve 1.0 = 1:1, a physical unit on the
display); Past Granular and Convolution: no change.

- [ ] **Step 1:** Un-ignore both tests; run; confirm.
- [ ] **Step 2:** Contrast: prefer a default Ratio curve shape like Dynamics' (about 2:1), since the
  display shows ratio in physical units. Past: recalibrate Granular and Convolution.
- [ ] **Step 3:** Update help for changed modes.
- [ ] **Step 4:** Tests pass. Commit.

### Task 9: Triage leftovers

Only if Task 1 reported modules as `"pending: triage"` or a later task parked a failure. **Files:**
as the failing module requires. Fix, un-ignore, tests pass, commit. Otherwise skip.

### Task 10: Documentation (Haiku)

**Files:** `docs/MANUAL.md`, `CHANGELOG.md`, `docs/superpowers/STATUS.md`, the spec's status and an
"As built" section, this plan's banner, `docs/superpowers/2026-12-27-audible-defaults-bitwig-checklist.md`
(create).

- [ ] **Step 1:** CHANGELOG `[Unreleased]`: one line per changed mode with what 100 % now does, and
  the note that saved projects using those modes sound different.
- [ ] **Step 2:** MANUAL: a short "Defaults" note (every mode does something as it loads; Gain,
  Mid/Side, T/S Split stay neutral; sidechain modes need a sidechain; Rhythm needs the transport
  running).
- [ ] **Step 3:** Bitwig checklist: for each changed mode, load on a rich loop and listen; Rhythm's
  three modes with the transport running; the two Harmony modes Kim tried (Formant Rotation, Lifter).
- [ ] **Step 4:** STATUS rows for the spec and plan; banners updated. Commit docs only.
