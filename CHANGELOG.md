# Changelog

All notable changes to Spectral Forge.

The project follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) loosely
and uses calendar-driven version numbers (the `0.MAJOR.MINOR` series tracks the
prerelease cycle, not strict SemVer).

---

## [Unreleased] — 2026-12-22

### Audible defaults — 2026-12-29

Every mode now does something audible at the curves a freshly assigned slot loads with, on a rich
signal, and none silences or blows up the signal. Gain, Mid/Side and T/S Split stay neutral at
their defaults; Dynamics is unchanged. Each line below says what 100 % now does.

**Saved projects that use these modes will sound different.** Curves already stored in a saved
slot are kept as they were, so a saved slot takes the new meaning of each curve value.

- **Kinetics:** every mode audible.
  - Hooke: 100 % closes about half the gap to the neighbours' average. It no longer runs to its
    cap (+26 dB at defaults).
  - Gravity Well: 100 % can double a well's centre; total energy is held.
  - Inertial Mass: 100 % = 80 ms smoothing of each bin's level.
  - Orbital Phase: 100 % turns bins about 1.2 rad beside the strongest peak, falling as 1/distance².
  - Ferromagnetism: at 100 % Damping, 100 % Align Strength pulls the closest bins about 28 % of the
    way to the peak's phase.
  - Thermal Expansion: a slow, subtle detune of the loudest partials.
  - Tuning Fork: 100 % swings the nearest bins about 0.8 rad around the loudest peaks.
  - Diamagnet: 100 % moves 60 % of each peak's level to its neighbours; total level is conserved.
  - Orbital Phase, Ferromagnetism, Thermal Expansion and Tuning Fork now act. With PLPV on (the
    default) they did nothing before.
- **Circuit:** every mode audible. Spectral Schmitt, PCB Crosstalk and Slew Distortion are unchanged.
  - BBD Bins: Dither 100 % = 2 % of each stage's level per step. Silence stays silent (it used to hiss).
  - Crossover Distortion: Deadzone 100 % drops bins 24 dB under the running frame level; louder
    ones lose a little, and the level is made up.
  - Vactrol: Drive 100 % opens bins above about -46 dBFS; weaker bins dim by up to 14 dB. It was silent.
  - Transformer Saturation: Knee 100 % = a -40 dBFS sine bin; louder bins flatten toward it.
  - Power Sag: Sag Depth 100 % = 2.2 dB of sag per 10 dB over the Threshold (100 % = a -34 dBFS sine).
  - Component Drift: Drift Depth 100 % = about ±2 dB of slow per-bin gain wander.
  - Bias Fuzz: Top Rail 100 % = a -40 dBFS sine bin.
- **Life:** every mode audible. Viscosity, Crystallization and Sandpaper are unchanged.
  - Surface Tension: Pull Strength 100 % = 30 % of the adjacent bin per hop, less further out.
  - Archimedes: Capacity 100 % = -32 dBFS RMS; Duck Depth 100 % = a signal 8 dB over Capacity loses
    2 dB. Level is measured as RMS, so it no longer grows with FFT size.
  - Non-Newtonian: Limit Depth 100 % = a bin changing 10 % of its size per hop faster than the Rate
    Limit loses about a third of its level.
  - Stiction: Friction 100 % = a stuck bin loses half its level; 200 % silences it. It was silent at
    defaults.
  - Yield: Tear Point 100 % = a -40 dBFS sine bin; Tear Depth 100 % = 30 % of a torn bin is replaced.
  - Capillary: Wick Strength 100 % = 25 % of a sustained bin wicks up per hop.
  - Brownian: Temperature 100 % = about 2 dB and 0.25 rad of random walk over about 100 ms.
- **Modulate:** every mode audible.
  - Phase Phaser: Phase Depth 100 % = ±45°; LFO Rate 100 % = 0.5 Hz; Threshold about -54 dBFS.
  - Gravity Phaser: Pull Strength 100 % shifts a bin's frequency about 1 Hz (Repel: down).
  - PLL Tear: Tear Amount 100 % = up to ±90° random kick.
  - RM/FM Matrix: Blend 100 % = FM, the sidechain shifts the bins. Needs a sidechain.
  - Diode RM: Ring Depth 100 % = unity at the carrier's loud bins. Needs a sidechain.
  - FM Network: FM Index 100 % = a quarter of the carrier times the modulator's relative level.
  - Ground Loop: Hum Level 100 % = about -10 dB relative to the programme; a real hum that follows
    the programme.
  - Bin Swapper: Swap Reach is a distance in Hz (about 117 Hz at 100 %), the same at every FFT size.
    Before it was in bins, so it sounded different away from FFT 2048.
  - Phase Phaser, Gravity Phaser, PLL Tear and RM/FM now move the phase trajectory. With PLPV on they
    did nothing before.
- **Future:** Print-Through: Leak 100 % = 80 % of the dry level, added to the dry signal (it was about
  -36 dB); the sum never grows more than 3 dB. Pre-Echo is unchanged.
- **Geometry:**
  - Chladni: Settle Force 100 % = half the antinode level moved to the nodal lines. The pattern
    follows frequency, not FFT size.
  - Helmholtz: Depth 100 % = 6 dB off at the centre of each of 8 octave-wide traps.
- **Punch:**
  - Direct: Carve Depth 100 % = 30 % off at each sidechain peak; 200 % mutes them. Needs a sidechain.
  - Inverse: sound unchanged. Carve Depth 100 % = a full cut at each sidechain trough, fading over the
    width; its help text is corrected. Needs a sidechain.
- **Harmony:** Chordification, Undertone, Inharmonic, Harmonic Generator and Shuffler are unchanged.
  - Formant Rotation: Shift Ratio 0 % = 0.5x, 75 % = no shift, 100 % = a major third up (1.26x),
    200 % = 2.0x. The neutral point moved from 100 % to 75 %, so a saved flat Formant Rotation now
    shifts up a major third.
  - Lifter: Envelope Gain and Pitch Gain 75 % = unchanged; 100 % (the new default) exaggerates the
    region by 40 %. The neutral point moved from 100 % to 75 %, so a saved flat Lifter now
    exaggerates by 40 %.
  - Companding: Overtone Cut 100 % = overtones -8 dB, 200 % = -16 dB; fundamentals get 40 % of that.
- **Contrast:** every mode audible. A new Contrast slot loads Ratio at about 2:1; saved slots keep
  1:1, which does nothing.
  - Tilt: when the tilt would raise the hop's level, it lowers the whole hop so the level does not rise.
- **Past:** every mode audible.
  - Granular: Blend 100 % = only the past frame. Age 100 % = the oldest frame in the history, so the
    output stays dry until the history has filled (about 4 s at defaults).
  - Convolution: Depth 100 % = the geometric mean of now and past, at most +6 dB. With PLPV on (the
    default) Past changes magnitudes only; with PLPV off the added past phase is continuous.
  - Smear keeps each bin's own phase (an empty bin borrows the louder neighbour's).
  - DecaySorter and Reverse: strong defaults; the sound changes a lot. Stretch is audible at defaults too.
  - A new Past slot loads Threshold at about -60 dBFS.
- **Life:** Brownian has a small positive energy bias (about +0.3 to +0.5 dB per slot, which adds up
  in a chain).
- **Freeze:** state is per channel in stereo. The first capture waits until its window is at least
  about 3/4 full of signal. A new Freeze slot loads Threshold at about -60 dBFS.
- **Phase Smear:** static make-up gain, so it is up to +6 dB louder than before (overlap-add loss).
- **Routing matrix:** back sends (a cell whose send goes to an earlier slot) are now silent, as the
  matrix help always said. They used to feed back and could run away.
- The new default curve shapes (Contrast Ratio, Past Threshold, Freeze Threshold) apply only to
  freshly assigned slots.

### Fixed

- Sidechain: frames stay in step with the main STFT at any host buffer size and whenever the aux
  input starts. "Sidechain active" no longer flickers.
- Life Stiction and Non-Newtonian read the velocity of their own channel. In Independent and
  Mid/Side stereo they used to read the other channel's.

### Harmony — pitch source hub

- **Pitch source** per Harmony slot (Chordification only): Spectrum (default), Notes,
  Sidechain notes, MIDI. Notes and Sidechain notes use the aurora's chord logic; MIDI uses the held keys.
- **Snap** per Harmony slot (Chordification only): By bin (default, unchanged) or By note,
  which moves each tracked note as one harmonic series so its timbre holds.
- Pitch hub (`src/dsp/pitch_hub.rs`) computes only the sources some slot asks for; no cost when none does.
- Known limit: By note hears the plugin's dry input, so after an earlier pitch-changing slot it moves
  the partials where they were at the input.
- Pitch source and Snap persist per slot.
- Bitwig check pending: `docs/superpowers/2026-12-22-pitch-hub-bitwig-checklist.md`.

### Editor — 2026-12-27

- Curve tabs are named per mode in every module with modes (UI spec §8), e.g. Chordification shows
  Pull Strength / Threshold / Snap Depth / Mix. One word per meaning across modules; all base labels
  in Title Case. Hover help, the Offset row and the graph header use the same names.
- Circuit help text: modes 0 and 2 were swapped and several curve descriptions were wrong; rewritten
  from the kernels. Chordification's SPREAD help was wrong (it is a depth, not a radius).
- Offset slider: curves whose neutral is their maximum no longer have a dead upper half (it took
  ~300 px of drag from the default before anything moved). Sound unchanged.
- Mode popups (Harmony, Circuit, Life, Kinetics), the routing-cell amp popup and the module menu now
  close when their button (or the same slot / cell) is clicked again.
- Control strip under the graph (IN / OUT / MIX and the rows below) moved 5 px off the window edge.
- Harmonic removed from the module menu: it was an empty pass-through placeholder. Old projects with
  a Harmonic slot still load.

---

## [0.15.0] — 2026-05-09

The 0.10 → 0.15 cycle is effectively a full rewrite. The 0.1.0 codebase was a
single per-bin spectral compressor with a monolithic engine. 0.15 ships a 9-slot
modular pipeline, 19 module types, host automation across every parameter, a
JSON preset system, and a calibrated curve editor with per-parameter
transforms. Existing patches will not load — reset to default and rebuild.

### Architecture — modular spectral pipeline

- **9-slot pipeline.** Slots 0–7 are user-assignable module instances; slot 8
  is the dedicated Master with the soft clipper. Each slot holds a
  `Box<dyn SpectralModule>` with its own state, curves, and stereo handling.
- **`SpectralModule` trait** — single interface for per-bin processing. Modules
  receive a pre-allocated `&mut [Complex<f32>]` block plus a slice of
  per-bin curve gains, an optional sidechain magnitude slice, and a
  `ModuleContext` carrying sample rate, FFT size, attack/release globals,
  delta-monitor flag, MIDI state, transport position, and instantaneous
  frequency reads.
- **Real-time safety enforced.** `assert_process_allocs` is on for the audio
  thread; lock-free triple-buffer for curves; `try_lock` with fallback for
  matrix snapshots; `flush_denormals()` sets FTZ+DAZ each block.
- **Variable FFT.** User picks 512 / 1024 / 2048 / 4096 / 8192 / 16384 at
  runtime. Buffers are pre-allocated for the maximum; bin count is passed
  through to every module call. Latency is reported per-host.
- **Stereo modes.** Linked (single STFT through the chain), Independent
  (per-channel module state), MidSide (pre-STFT M/S encode, modules see M
  on channel 0 and S on channel 1, decoded after the chain). Per-slot
  `FxChannelTarget` (All / Mid / Side) gates which slots act on which
  component.
- **Four aux sidechain inputs.** Each slot can listen to any of the four
  sidechain STFTs independently. SC envelope is published to GUI for
  overlay rendering on Gain curves.

### Routing matrix with feedback

- **Modular send/receive grid.** A `RouteMatrix` of `[[f32; 9]; 13]` drives
  inter-slot routing every block. Off-diagonal cells are arbitrary send
  amplitudes between any two slots, including loops back to earlier slots
  (feedback paths).
- **Negative sends and feedback.** Cells accept negative amplitudes for
  polarity inversion, and backward routing is permitted with built-in
  matrix-cell smoothing (per-block) to avoid zipper noise on automation.
- **Virtual rows for split outputs.** T/S Split exposes its Transient and
  Sustained outputs as separate matrix sources (rows 9–12), so each can
  be routed to a different downstream slot.
- **Hot-swap.** Module type changes reset state, reset curves, republish to
  the audio thread, and ramp the matrix cell over 100 ms — no clicks.
- **Browse-time help.** Hovering matrix cells, source/destination labels,
  module-popup buttons, and per-mode pickers updates a single help-box
  widget right of the matrix with the parameter's role, units, and
  sidechain notes.
- **Dynamic flow text.** The matrix now shows live "X feeds Y at Z dB"
  text for each connection; disconnected cells render dim.

### Module roster

| Module | Purpose | Modes |
|---|---|---|
| **Dynamics** | Per-bin compressor / expander | (single) |
| **Freeze** | Spectral freeze with per-bin resistance | (single) |
| **Phase Smear** | Phase randomisation with peak-hold envelope | (single) |
| **Contrast** | Spectral contrast / transient sculptor | (single) |
| **Gain** | Per-bin gain shaping | Add · Subtract · Pull · Match |
| **MidSide** | M/S balance, expansion, phase decorrelation | (single) |
| **T/S Split** | Transient / Sustained split with virtual outputs | (single) |
| **Harmonic** | Harmonic emphasis | (single, MIDI scaffolding pending) |
| **PAST** | Bin-buffered spectral history | Granular · DecaySorter · Convolution · Reverse · Stretch |
| **Geometry** | Spatial-physics resonance | Chladni · Helmholtz |
| **Circuit** | Analogue-circuit emulations | BBD Bins · Spectral Schmitt · Crossover Distortion · Vactrol · Transformer Saturation · Power Sag · Component Drift · PCB Crosstalk · Slew Distortion · Bias Fuzz |
| **Life** | Fluid / surface / friction physics | Viscosity · Surface Tension · Crystallization · Archimedes · Non-Newtonian · Stiction · Yield · Capillary · Sandpaper · Brownian |
| **Modulate** | Cross-bin modulation | Phase Phaser · Bin Swapper · RM/FM Matrix · Diode RM · Ground Loop · Gravity Phaser · PLL Tear · FM Network |
| **Rhythm** | Tempo-synced gating / arpeggiation / phase reset | Euclidean · Arpeggiator · Phase Reset |
| **Punch** | Sidechain punch shaping | Direct · Inverse |
| **Harmony** | Pitch / harmonic restructuring (MIDI-aware) | Chordification · Undertone · Companding · Formant Rotation · Lifter · Inharmonic (Stiffness / Bessel / Prime) · Harmonic Generator · Shuffler |
| **Kinetics** | Mass / spring / orbital physics | Hooke · Gravity Well · Inertial Mass · Orbital Phase · Ferromagnetism · Thermal Expansion · Tuning Fork · Diamagnet |
| **Future** | Print-through / pre-echo simulations | Print-Through · Pre-Echo |
| **Master** | Output stage with toggleable soft clipper | (fixed in slot 8) |

Total: 19 module types, 79+ distinct modes.

### Curve editor

- **Per-bin curve drawing.** 7 curve channels per slot (threshold, ratio,
  attack, release, knee, makeup, mix on Dynamics; module-specific
  labels elsewhere). 6 nodes per curve: shelves at indices 0 and 5,
  Gaussian bells at 1–4. Hover-to-read tooltip with frequency + value
  in physical units.
- **Per-curve transforms.** Each curve has its own offset, tilt, and
  curvature parameter. Tilt is now spec-literal multiplicative dB/oct
  (`g · 10^(dB_per_oct · oct_from_pivot / 20)`); offsets on log-axis
  curves are uniform shifts in display-dB space; curvature blends a
  smoothstep S-curve into the tilt shape, pivoted at 1 kHz.
- **WYSIWYG calibration.** A per-(module, curve_idx) `CurveDisplayConfig`
  defines axis range, grid lines, units, and offset_fn. The runtime
  contract `gain_to_display(offset_fn(g, v)) == axis_aware_lerp(v)` is
  asserted across every module × curve in `tests/curve_calibration_matrix.rs`.
- **Headroom strip.** ~50 px of curve area sits above the 0 dB / y_max
  grid line for dragged nodes and loud bins; virtual-node range extended
  to ±2 with a directional triangle indicator at the rect edge when a
  node is off-rect.
- **Live spectrum gradient** (pre-FX and post-FX), peak-hold spectrum,
  per-curve sidechain-envelope overlay on Gain curves.

### Modulation Ring

- Per-curve-node Y-value modulation source with three independent toggles:
  **Sample & Hold** (random hold per beat), **Sync 1/16** (16th-note
  re-trigger), **Legato** (linear ramp between nodes). Combinable.
- Real-time-safe: per-key fixed-array `RingTransformState`, transforms
  applied per block to `slot_curve_cache` before module dispatch.

### MIDI input

- Plugin declares `MidiConfig::Basic`. Pipeline maintains held-note
  bookkeeping (`held_pitch_classes`, current notes) exposed via
  `ModuleContext.midi_notes`.
- **Harmony** uses MIDI to drive Chordification root and Harmonic
  Generator pitch.
- **Kinetics** Gravity Well well-positions can be sourced from MIDI
  (`WellSource::MIDI`) — well centres at f_root × harmonics for each
  held note. Degrades cleanly to no-op when no notes are held.
- **Rhythm** Arpeggiator can step through held notes.

### Host automation & presets

- **Every parameter is automatable.** All slot/curve/transform/matrix
  controls are nih-plug `FloatParam` / `BoolParam` / `EnumParam`. Drag
  on graph nodes and on tilt/offset DragValues records automation via
  `ParamSetter` so host lanes capture the gesture, not just the
  end-state.
- **JSON preset system.** Schema-versioned (`PRESET_SCHEMA_VERSION = 1`),
  pulldown UI in the top bar with Save / Load / Open Folder. Preset
  scan refreshes from the user's preset directory at load. Includes 5
  typed default builders: `default`, `transient_sculptor`,
  `spectral_width`, `phase_sculptor`, `freeze_pad`.
- **One-shot legacy migration** copies state from the 0.1-era
  `persistent_state` blob into the new individual params on first load.

### Scalable UI

- 1.0× / 1.25× / 1.5× / 1.75× / 2.0× scale settings, persisted across
  sessions. Theme constants drive every paint call through `scaled()`
  / `scaled_stroke()` helpers. Stroke widths snap to 2× at scale ≥ 1.75
  to avoid blurry sub-pixel rendering.
- **Context-sensitive help-box** to the right of the matrix updates as
  the user browses any control, popup option, mode picker, or graph.
  Toggleable on/off. Pending/presented promotion model so popups stay
  responsive without flicker.
- **Per-module inline panels** (PAST mode strip + DecaySorter sub-picker;
  Rhythm Arpeggiator grid; per-mode amp-popup filter graph) sit next to
  the slot row instead of in a separate popup, so editing them doesn't
  resize the plugin window.

### Stabilisation sweep (sub-projects A–G)

This release closed 18 numbered backlog items across seven sub-project
sweeps tracked in `docs/superpowers/2026-05-06-stabilization-backlog.md`:

- **A — routing, smearing, soft clipper move.** PLPV
  (`prev_unwrapped_phase`) was accumulating unbounded → bounded
  per-hop wrap, complex-blend in Freeze. Soft clipper moved from PAST
  into the Master slot with a host-registered `master_clip_enabled`
  toggle and `master_clip_threshold_db` knob.
- **B — module-switch hygiene + PAST mode UI.** Tilt / offset / curvature
  atomics reset on module switch with module-aware natural defaults;
  PAST mode picker inlined as a 5-button strip; DecaySorter sub-picker
  inline.
- **C — universal slider semantics.** Resolved the "100 % offset" pattern
  systemically (`default_nodes_for_module_curve` now returns
  module-correct defaults; only Dynamics retains the legacy RATIO
  high-shelf preset). Asymmetric `off_mix` for natural-at-max curves
  documented as the spec-allowed pattern.
- **D — axis defaults + headroom.** Master floor at -160 dBFS;
  `TILT_MAX = 4` dB/oct; visible curve area extended above 0 dB by ~50
  px; virtual-node range extended to ±2.
- **E — DSP semantics completion.** Freeze RESISTANCE log-scaled excess
  (now audibly meaningful, ~120 ms at curve 1.0); PAST SPREAD active
  in all 5 modes with mode-specific semantics; T/S Split SMOOTHNESS
  curve replaces the hardcoded `slow_coeff = 0.98`; Contrast extended
  from 1 to 6 curves like Dynamics.
- **F — PAST Age/Delay calibration.** `total_history_seconds` now flows
  end-to-end through `runtime_anchors` and the offset_fn; calibration
  matrix is no longer deferring any display index.
- **G — virtual matrix rows + PEAK HOLD + threshold parity.**
  Virtual-row sends persist + automate; PEAK HOLD curve mapping uses
  shared `peak_hold_curve_to_ms` helper; Threshold idx-9 DSP/UI parity
  pinned by a probe-feature regression test.
- **Tilt formula** rewritten to spec-literal multiplicative dB/oct in
  both audio and display paths; the prior `g · (1 + t)` form clipped
  to zero on one side at `TILT_MAX = 4`, producing the "doesn't fire
  at high tilt" symptom — gone now.

### Spec docs

These specs are the authoritative reference for ongoing work:

- `docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md` — axis
  ranges, grid lines, transforms, hover text, scaling.
- `docs/superpowers/specs/2026-05-06-phase-handling.md` — wrapped /
  unwrapped phase invariant, geodesic phase blend, unwrap kernel
  contract.
- `docs/superpowers/specs/2026-05-04-past-module-ux-design.md` — PAST
  mode dispatch and per-mode curve labels.

### Known issues carried forward to dev branch

- PhaseSmear AMOUNT/MIX and Gain Pull-Match offset_fns can't reach axis
  bounds at extreme curve gain (linear additive on small linear axes).
  Trade-off, not a bug — fixing it would saturate the slider's lower
  half at neutral curve.
- Harmonic module is structurally present but DSP and MIDI receptiveness
  are pending a dedicated brainstorming session.
- PAST default node y-values map curve_gain=1 to oldest frame (full
  history), which is the musically-inert end of the buffer per
  `2026-05-04-past-module-ux-design.md` §7.2. Calibration is consistent;
  the default-nodes choice is the next change.

### Build

```bash
cargo build --release
cargo run --package xtask -- bundle spectral_forge --release
cp target/bundled/spectral_forge.clap ~/.clap/
```

A `dev-build` Cargo feature gates an alternate CLAP id
(`com.spectral-forge.spectral-forge-dev`) and "(Dev)" name, so a dev
plugin can coexist with the production plugin without host conflict.

---

## [0.1.0] — 2026-04-15

Initial public tag. Single-module per-bin spectral compressor with the
`SpectralCompressorEngine` and `SpectralContrastEngine` engines, no
modular pipeline, no preset system, no host automation surface beyond
the engine knobs.
