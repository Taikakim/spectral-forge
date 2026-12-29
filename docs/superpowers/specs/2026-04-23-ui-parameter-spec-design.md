> **Status (2026-05-04): IMPLEMENTED with addenda §7 and §8 PENDING IMPLEMENTATION.** This is the authoritative source of truth for curve display, transforms, axis rendering, hover text, and UI scaling. Existing addenda §2.3 (calibration contract), §3.4 (curve/node rendering at limits), and §4.4 (control row consistency) are LIVE in the codebase. New addenda §7 (internal parameter ranges) and §8 (per-mode CurveLayout + help-box) are normative for the next implementation pass — they are part of the per-module UX overhaul that begins with Past (see [`2026-05-04-past-module-ux-design.md`](2026-05-04-past-module-ux-design.md)). See [../STATUS.md](../STATUS.md).

# Spectral Forge — UI Parameter Specification

> **This document is the authoritative source of truth for all UI parameter display behaviour.**
> Any agent or developer touching curve display, transforms, axis rendering, hover text, or UI
> scaling MUST follow this spec exactly. If a situation arises where following the spec is
> unclear or would cause a problem, STOP and ask rather than guessing.

---

## Purpose

This spec exists to prevent display parameter drift across versions. Previously, values for
offset ranges, tilt scaling, grid lines, and UI scale factors were scattered across functions
and changed unpredictably. Everything is now defined here first; code implements it by reference.

---

## 1. CurveDisplayConfig — the single source of truth

A new file `src/editor/curve_config.rs` owns the `CurveDisplayConfig` struct and the
`curve_display_config()` function. **No display range, grid value, or unit label may be
defined anywhere else.**

```rust
/// See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md for all values.
pub struct CurveDisplayConfig {
    pub y_label:      &'static str,   // axis unit label: "dBFS", "ratio", "ms", "dB", "%"
    pub y_min:        f32,            // physical bottom of display range
    pub y_max:        f32,            // physical top of display range
    pub y_log:        bool,           // true = log Y spacing (ratio, attack, release)
    pub grid_lines:   [f32; 4],       // 4 physical values for horizontal guide lines
    pub gain_to_phys: fn(f32) -> f32, // converts raw curve gain multiplier → physical unit
}

/// Returns display config for a given module type and curve index.
/// See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §1.
pub fn curve_display_config(module_type: ModuleType, curve_idx: usize) -> CurveDisplayConfig
```

### Canonical values — Dynamics module

| Curve | y_label | y_min | y_max | y_log | grid_lines |
|-------|---------|-------|-------|-------|------------|
| 0 Threshold | "dBFS"  | -60.0 | 0.0   | false | [-12, -24, -36, -48] |
| 1 Ratio     | "ratio" | 1.0   | 20.0  | true  | [1.5, 2.5, 5.0, 10.0] |
| 2 Attack    | "ms"    | 1.0   | 1024.0| true  | [4.0, 16.0, 64.0, 256.0] |
| 3 Release   | "ms"    | 1.0   | 1024.0| true  | [4.0, 16.0, 64.0, 256.0] |
| 4 Knee      | "dB"    | 0.0   | 48.0  | false | [6.0, 12.0, 24.0, 36.0] |
| 5 Makeup    | "dB"    | -36.0 | 36.0  | false | [-24.0, -12.0, 12.0, 24.0] |
| 6 Mix       | "%"     | 0.0   | 100.0 | false | [25.0, 50.0, 75.0, 100.0] |

Other module types (Freeze, PhaseSmear, Contrast, Gain, MidSide, TsSplit, Harmonic) each have
their own match arms in `curve_display_config()`. Any new module MUST add its arm there before
any display code is written.

### §1.4 Threshold dBFS curves

Curves whose physical unit is dBFS and whose neutral is `−20 dBFS` (display
indices 0 and 9) use a logarithmic gain→dBFS mapping:

    threshold_db = clamp(-20 + 20·log10(gain) · (60/18), y_min, y_max)

This guarantees that a full ±18 dB EQ-node excursion sweeps the entire display
range, so node moves alone reach `y_min` (the lower clamp). DSP modules that
gate by the displayed threshold MUST share this mapping —
`freeze::curve_to_threshold_db` is the canonical implementation; both Freeze
and PAST consume it (PAST via `curve_gain_to_threshold_lin`).

---

## 2. Per-curve transforms: offset, tilt, curvature

All three transforms are per-curve (9 slots × 7 curves each). They are stored together in a
`CurveTransform` struct, replacing the old `(f32, f32)` tilt+offset tuple in `slot_curve_meta`.

```rust
/// Per-curve display transform. See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §2.
pub struct CurveTransform {
    pub offset:    f32,  // [-1.0, 1.0] → maps linearly to [y_min, y_max] of the curve's config
    pub tilt:      f32,  // [-1.0, 1.0] → ±45° effective slope across log-frequency
    pub curvature: f32,  // [0.0,  1.0] → 0 = straight tilt, 1 = full S-curve (see below)
}
```

### Offset

Shifts the curve's neutral origin across the full physical display range. At `offset = 0.0`
the origin is at the curve's natural neutral (e.g. -20 dBFS for threshold, 1.0 for ratio).
At `offset = -1.0` the origin sits at `y_min`; at `+1.0` it sits at `y_max`.

**Lerp shape between anchor points is axis-aware**, governed by `cfg.y_log`:

- **`y_log == false`** (linear axis, e.g. dBFS, %, dB): linear interpolation in physical units.
  - `v ≥ 0`: `phys = y_natural + v · (y_max − y_natural)`
  - `v < 0`: `phys = y_natural + v · (y_natural − y_min)`
- **`y_log == true`** (log axis, e.g. ms, ratio): geometric (logarithmic) interpolation in
  physical units. The slider's midpoint reads as the **geometric midpoint** of the range,
  which lands at the visual middle of the log axis (the natural drag feel for a log display).
  - `v ≥ 0`: `phys = y_natural · (y_max / y_natural)^v`
  - `v < 0`: `phys = y_natural · (y_natural / y_min)^v`

Both the offset slider's `custom_formatter` and the response-curve render path MUST use this
same axis-aware lerp. WYSIWYG is mandatory: the value displayed in the slider equals the
physical value at which the curve's flat (un-noded) regions render.

The `offset_fn` paired with each curve produces a `gain_off` that, when fed through
`gain_to_display`, returns this same `phys` value. For curves where `gain_to_display` is
linear in gain (the default for `%`, `ms × multiplier`, etc.), the existing additive or
multiplicative `offset_fn` already satisfies this. For curves where `gain_to_display` is
logarithmic in gain (the dBFS thresholds at display indices 0 and 9), `offset_fn` is a
multiplicative function whose log produces the required `phys`. See §3.1 of
`2026-05-05-graph-display-correctness.md` for the calibration recipes.

### Tilt

Applies a slope across log-frequency space. The normalized `tilt ∈ [-1, +1]`
parameter is multiplied by `TILT_MAX` (4.0 dB/oct as of 2026-05-08) by both
the audio-thread DSP path (`pipeline.rs::process` → `apply_curve_transform`)
AND the GUI display path (`editor_ui.rs` → `slot_meta` → `paint_response_curve`).
Both paths MUST scale the same way — earlier display showed only `tilt_norm * shape`
without the TILT_MAX multiplier, so the visible curve was 1/N of the audible
slope (commit `bd00a2a`). At `curvature = 0` the tilt is linear in normalized
log-frequency.

**Tilt formula (2026-05-08, spec-literal):** tilt is applied as
`g * 10^(tilt_dB_per_oct * octaves_from_pivot / 20)`, i.e. multiplicative
in dB-space. `tilt_dB_per_oct = tilt_norm * TILT_MAX`, `octaves_from_pivot
= log2(freq / 1000)` warped by the curvature blend. This guarantees:
- Symmetric behaviour: positive and negative tilt are exact inverses.
- No saturation: gain never collapses to zero from tilt alone.
- Honest "dB/oct" semantics: a tilt of ±TILT_MAX dB/oct shifts the
  curve by exactly that many dB per octave away from 1 kHz.

The earlier `g * (1 + t)` form had a hard cliff when `(1 + t) < 0` on
one side at large `|tilt|`, producing visibly broken behaviour at
`TILT_MAX = 4` (commit replacing this notes "doesn't fire threshold
check at high tilt"). The dB-space form removes the cliff while keeping
the visible slope similar at moderate tilt.

### Curvature

Bends the tilt into an S-shape that is perpendicular to the tilt direction, pivoting at ~1 kHz.

- At `curvature = 0`: tilt is a straight diagonal (current behaviour).
- At `curvature = 1`: tilt is applied through a smoothstep function (3x² − 2x³) in normalized
  log-frequency space, creating maximum sigmoid bend at the pivot and tapering flat at both ends.
- Intermediate values blend linearly between straight and full smoothstep.

Implementation sketch (in `apply_curve_transform`):
```rust
let x_norm = log10(freq_hz / 20.0) / log10(nyquist / 20.0);  // 0..1 in log-freq
let linear  = x_norm - 0.5;
let sigmoid = smoothstep(x_norm) - 0.5;  // smoothstep = 3x²-2x³
let shape   = lerp(linear, sigmoid, curvature);
let octaves   = shape * (log10(nyquist / 20.0) / log10(2.0));
let tilt_gain = 10f32.powf(tilt_norm * TILT_MAX * octaves / 20.0);
```

### Storage migration

`slot_curve_meta` type changes from `[[(f32, f32); 7]; 9]` to `[[CurveTransform; 7]; 9]`.
Migration: read old `(tilt, offset)` tuple → `CurveTransform { tilt, offset, curvature: 0.0 }`.

### §2.3 Calibration contract

Every module's internal DSP must accept the full range implied by its curve's
declared `offset_fn` extremes. When the normalized `offset` is +1, the
DSP-observed parameter must reach the config's `y_max`; when `offset` is -1,
it must reach `y_min`. If a module clamps for DSP safety, the clamp values
MUST match `y_min` and `y_max`. Any tighter clamp is a bug.

**Neutral consistency:** `cfg.y_natural` MUST equal `gain_to_display(display_idx, 1.0, …)`
for the curve. If a module wants the slider's neutral to land on a different physical
value, the right answer is to change `gain_to_display` for that display index (or use a
different display index), not to lie via `y_natural`. A divergence here breaks WYSIWYG at
`v = 0`.

**Clamp consistency:** `gain_to_display` per-index clamps (e.g. `clamp(1.5, 48)` on the
knee axis) MUST match the `cfg.y_min` / `cfg.y_max` declared by every config that uses that
display index. If two curves with different ranges share a display index, either widen the
clamp (preferred) or split into two display indices.

This contract is verified end-to-end by `tests/calibration_roundtrip.rs`.
New modules MUST add themselves to that test's case table when they are
introduced.

---

## 3. Axes, grid lines, and hover text

### X-axis

- Always log-scaled frequency.
- Range: **20 Hz to Nyquist** (`sample_rate / 2`), derived from host sample rate each frame.
- Rightmost label shows the Nyquist frequency (e.g. "48 kHz" at 96 kHz sample rate).
- All painting functions that map X position receive `nyquist: f32` as a parameter. No function
  may hardcode 20 000 Hz as the X-axis maximum.
- X position formula: `x = rect.left + rect.width * log10(f / 20.0) / log10(nyquist / 20.0)`

### Y-axis

- The active curve's `y_label` is always rendered on the Y-axis.
- The vertical mapping `physical → pixel` is driven by `CurveDisplayConfig`:
  - `cfg.y_log == true` → logarithmic spacing.
  - `cfg.y_log == false` → linear spacing.
  - The `[y_min, y_max]` range comes from `runtime_anchors(cfg, display_idx, …)`,
    which substitutes `db_min`/`db_max` for display index 0 and
    `total_history_seconds` for display index 13. All other indices pass
    `cfg.y_min`/`cfg.y_max` through unchanged.
- Grid lines use the four entries in `cfg.grid_lines`. Each is mapped by the
  same `physical_to_y(v, cfg, anchors, rect)` call as the response curve, so
  grid and curve cannot drift.
- `paint_grid`, `paint_response_curve`, and `paint_hover_text` MUST go through
  `physical_to_y` / `screen_y_to_physical`. No painter is allowed to encode the
  axis choice inline.

### §3.5 Headroom strip above y_max (2026-05-08)

A fixed visual strip of `theme::HEADROOM_PX` pixels (50 at 1× scale,
scaled via `th::scaled`) sits ABOVE the y_max grid line in the curve
area, reserving space so loud bins above unity and dragged-up nodes
don't hit the top edge of the graph.

Implementation: `editor::curve::db_inner_rect(rect, scale)` shrinks
`rect` from the top by `HEADROOM_PX * scale` and returns the inner
rect that every db→y mapping site uses. Vertical Hz lines and Hz
labels still span the FULL `rect`; only horizontal grid lines, the
y-axis label, response curves, the SC envelope overlay, hover-text
y-conversion, the curve_widget node dots, and the spectrum gradient
use the inner rect.

The clamps in `linear_to_y`, `log_to_y`, `db_y`, and every
`gain_to_display` arm have been relaxed at the TOP (kept at the
bottom): values above y_max produce y above `inner_rect.top()`,
flowing into the headroom strip up to the outer rect's top where
egui's painter clips. Floor values still pin to `rect.bottom()`.

The virtual node range `−2..+2` and the red off-rect indicator
triangles continue to use the FULL outer rect, so virtual nodes
draw into and beyond the headroom strip with the same indicator
they had before.

### Hover text

A single shared routine in `curve.rs` handles hover display for all curves:

```rust
/// See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §3.
fn paint_hover_text(painter, pos, freq_hz: f32, phys_value: f32, config: &CurveDisplayConfig)
```

Format: `"440 Hz  /  -18.3 dBFS"` (frequency left, physical value + unit label right).

**Rule:** No curve may implement its own hover text path. Every hover display goes through this
function. The physical value is computed by `config.gain_to_phys(gain)` at the cursor's bin.

### §3.4 Curve and node rendering at limits

- Curve values outside `[y_min, y_max]` are rendered as a flat line along the
  exceeded border (top or bottom edge of the graph), not omitted.
- Curve nodes whose computed y-position is outside the graph are drawn
  truncated to the border with the dot still fully visible.
- When a node is being dragged, its virtual (un-clipped) physical value is
  shown in the hover tooltip.
- Each curve config declares its allowed `[y_min, y_max]`; the UI renderer
  is the sole place that enforces the visual clip.

---

## 4. UI scaling rules

The UI scale factor is read once per frame as `ctx.pixels_per_point()` and passed down to
painting functions. It is never re-read inside individual drawing calls.

### Helpers (in `theme.rs`)

```rust
/// Scale a layout measurement (padding, radius, etc.) by the UI scale factor.
/// See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §4.
pub fn scaled(base: f32, scale: f32) -> f32 { base * scale }

/// Scale a stroke width. Snaps to 2× for scale ≥ 1.75 to avoid blurry sub-pixel lines.
/// See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §4.
pub fn scaled_stroke(base: f32, scale: f32) -> f32 {
    if scale >= 1.75 { base * 2.0 } else { base * scale }
}
```

### Rules

1. **All base sizes** are defined in `theme.rs` as `f32` constants at 1× scale.
   Example: `pub const STROKE_THIN: f32 = 1.0;`
   No pixel literal may appear in drawing code outside `theme.rs`.

2. **All stroke widths** use `scaled_stroke(STROKE_THIN, scale)`. Never a raw literal.

3. **All layout measurements** (padding, node radius, drag hit areas) use `scaled(BASE, scale)`.

4. **Font sizes** are defined as base pt in `theme.rs` and constructed as:
   `FontId::proportional(scaled(FONT_SIZE_LABEL, scale))`
   Font sizes are never set from a literal in drawing code.

5. **At 1×** the visual output is identical to the pre-spec state.
   **At 2×** every 1px line is 2px, every hit area proportionally larger, fonts are sharp.
   **At 1.25×–1.5×** sub-pixel AA handles fractional widths.
   **At 1.75×+** stroke widths snap to the 2× integer value.

### §4.4 Control row consistency

The Offset / Tilt / Curve DragValue row is rendered at a fixed vertical
position per slot, identical across all module types. Modules may not define
their own layout for these controls. The row is drawn by a single shared code
path in `editor_ui.rs` regardless of the slot's module type or curve count.

---

## 5. Reference in code

Every function that participates in curve display must carry an opening comment:

```rust
// UI parameter contract: see docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md
```

`CLAUDE.md` contains a section pointing agents to this file before touching any display code.

---

## 6. Extension checklist

When adding a new module type or curve:

- [ ] Add a `curve_display_config()` match arm in `curve_config.rs` with all 5 fields defined.
- [ ] Verify `gain_to_phys` covers the full `[y_min, y_max]` range without clamping surprises.
- [ ] Confirm grid lines are 4 values, sensibly spaced for the unit (linear or log).
- [ ] Run `cargo test` — the display config table is covered by a test asserting all
      `ModuleType` variants return a valid config.
- [ ] If the new curve has a unique unit, add its `y_label` string as a `const` in `curve_config.rs`.

---

## 7. Internal parameter ranges — -1..1 vs 0..1

Some per-curve parameters use **signed** internal ranges that look like 0..1 but aren't. Code consuming these MUST accept the full signed range; clamping at 0 silently throws away half the parameter.

| Parameter | Internal range | Notes |
|---|---|---|
| Curve node `y` (`s{s}c{c}n{n}_y`)         | -1.0 .. +1.0 | Maps via `compute_curve_response` to ~0.126× .. 7.94× linear gain (±18 dB). |
| Curve node `x`, `q`                       | 0.0 .. 1.0   | x = log-frequency normalised, q = bandwidth normalised. |
| Per-curve **tilt** (`s{s}c{c}_tilt`)      | -1.0 .. +1.0 | Multiplied by `TILT_MAX` for gain-space slope. |
| Per-curve **offset** (`s{s}c{c}_offset`)  | -1.0 .. +1.0 | Passed to `CurveDisplayConfig::offset_fn`. |
| Per-curve curvature (`s{s}c{c}_curv`)     | 0.0 .. 1.0   | S-curve blend: 0 = straight tilt, 1 = full smoothstep. |

### Common pitfalls

1. **Asymmetric `offset_fn`.** If the function only does something on one side of 0 (e.g. `off_mix` returns `g` unchanged for positive offset), the slider stops responding past 0 and the user perceives it as broken. Either use a symmetric `offset_fn` (`g + o`, `g * factor.powf(o)`, or a piecewise like `if o >= 0 { g + a*o } else { g + b*o }`) **or** explicitly state in the curve's spec why the asymmetry is intentional (e.g. y_natural is at y_max and there's no headroom to extend up).

2. **Silent clamping at 0.** Code that does `param.value().clamp(0.0, 1.0)` on a -1..1 parameter throws away the negative half without warning. Use `.clamp(-1.0, 1.0)` or the parameter's declared bounds.

3. **Default-as-mid assumption.** For -1..1 params the neutral value is **0.0**, not 0.5. Code computing "distance from default" must use 0.0 as the anchor.

4. **Display formatter that ignores the offset value.** A `custom_formatter` that computes a constant phys reading (because it calls an `off_identity` `offset_fn` against gain=1.0) shows a frozen number on screen. The slider still mutates the param internally, but the user can't see the change. The fallback when `y_label` is empty is to show the raw normalised value (`{:+.2}`) so the drag is visible during a UI rebuild.

### `default_config()` is intentionally inert

`curve_config::default_config()` returns `offset_fn: off_identity`. Modules that fall through to it (no explicit per-module arm in `curve_display_config()`) get an offset slider that updates visually (raw `{:+.2}` value) but has no audible effect — by design, until the module ships its own calibrated config. Earlier we tried `off_mix` here as a "do *something*" fallback; that's an asymmetric offset_fn (pitfall 1) and produced exactly the "stops past 0" complaint. Don't use it.

---

## 8. Per-mode CurveLayout — active curves, label overrides, help text

Modules with internal sub-modes (Past, Geometry, Circuit, Life, Kinetics, Harmony, Modulate, Rhythm) typically use only a *subset* of their declared `num_curves` per mode, sometimes with mode-specific labels (e.g. Past's curve 1 is "Age" in Granular but "Delay" in Convolution). The legacy approach of always rendering all `num_curves` tabs leaves dead controls visible and lets users draw curves the active mode silently ignores.

### `CurveLayout` struct

```rust
/// Per-mode descriptor for visible curves, label overrides, and help-box copy.
/// See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §8.
pub struct CurveLayout {
    /// Indices (into the module's full curve set) of curves visible for this mode.
    /// Order is render order; e.g. `&[0, 2, 4]` hides curves 1 and 3 entirely.
    pub active: &'static [u8],

    /// Per-curve label overrides for this mode. Each tuple is (curve_idx, override_label).
    /// Curves not listed fall back to `ModuleSpec::curve_labels[curve_idx]`.
    pub label_overrides: &'static [(u8, &'static str)],

    /// Help-box copy keyed by curve_idx (full curve index, not position in `active`).
    /// Returning an empty string means "use the module's general help text."
    pub help_for: fn(curve_idx: u8) -> &'static str,

    /// Help-box module overview shown when a slot is selected but no curve is in focus.
    /// `None` ⇒ use the module's static description.
    pub mode_overview: Option<&'static str>,
}
```

### `ModuleSpec` field

```rust
pub active_layout: Option<fn(mode: u8) -> CurveLayout>,
```

When `None` (modules without modes — Dynamics, Freeze, etc.), the UI renders all `curve_labels` as today. When `Some`, the UI looks up the layout for the slot's current mode and renders only the active curves with their (overridden) labels and help-box copy. Mode is encoded as `u8` because every module's mode enum already derives `as u8`.

### Help-box infrastructure (revised 2026-05-08)

A help panel renders to the right of the FX matrix, occupying space currently empty. It shows, in order of precedence:

1. **Per-widget topic** — set transiently by `track_help()` /
   `track_help_strings()` while the user hovers/drags any registered
   widget (top bar buttons, sliders, mode buttons, matrix cells, popup
   options, curve-tab tabs, etc.). Cleared at the top of every frame
   via `promote_focus()`.
2. **Per-curve / per-mode summary** when a curve is selected — pulled
   from the active layout's `help_for(curve_idx)`, or the centralized
   `multi_mode_curve_help(ty, mode_byte, curve_idx)` /
   `single_mode_curve_help(ty, curve_idx)` tables in
   `editor::help_box`.
3. **Mode overview** when a curve isn't in `active` — pulled from
   `mode_overview` if `Some`.
4. **Module fallback** — short module-level description with curve
   label appended.

**Pending → presented promotion model.** Widgets write claims to a
"pending" key during the frame; at the top of the NEXT frame
`promote_focus()` copies pending → presented and clears pending. The
help-box draws from "presented". This 1-frame indirection is what
lets popups (rendered AFTER the help-box draw call) still surface
their help text. Imperceptible at refresh-rate cadence.

**Width / wrap.** Help-box width is fixed via `th::HELP_BOX_WIDTH`.
Both heading and body use `egui::Label::new(RichText::new(...)).wrap()`
— two attempts to switch the body to LayoutJob both regressed wrap
(per-character first, then single-line overflow). The yellow inline
"Feedback" prefix used by routing-matrix feedback cells renders on
its own short row above the body when present.

**Toggle.** A `help_enabled: BoolParam` (default true, host-persisted)
controls whether the help-box renders content. When off, a "Help (off)"
placeholder keeps the layout from collapsing.

Help text is `&'static str` for static topics; dynamic per-frame
summaries (matrix-cell flow text) use owned `String` via the
`HelpFocus::Custom` variant. Help-panel layout (font, padding, max
width, scroll behaviour) is defined in `theme.rs` alongside the
existing display constants.

### Tab-strip behaviour with `CurveLayout`

When a slot's mode changes (via the popup), the visible curve tabs re-shape to match the new layout's `active` list. The `editing_curve` cursor clamps to the first active curve if the previously-edited curve is no longer active. The Offset / Tilt / Curve DragValue row (per §4.4) renders only if the currently-focused curve is in `active`.

### Extension checklist (adds to §6)

When adding a new mode-bearing module:

- [ ] Define `*_layout(mode: u8) -> CurveLayout` for every mode the module ships, returning the active curve set, label overrides, and per-curve help text.
- [ ] Wire it as `active_layout: Some(my_module::active_layout)` on the `ModuleSpec` literal.
- [ ] Write `mode_overview` text for every mode (or set `None` and use the module's static description).
- [ ] Verify the active set matches what the DSP actually consumes — a curve listed as active but ignored by DSP, or read by DSP but not in `active`, is the *same kind* of bug the legacy "always show 5 tabs" approach produced. The whole point of `active` is that it tells the truth.
- [ ] Add a `tests/<module>_layout.rs` regression assertion: every visible curve in every layout has non-empty `help_for(idx)`.

### Mode-specific curve names (Kim, 2026-12-27) — implemented 2026-12-27

**Rule.** Every curve tab is named for what that curve does *in the current mode*, not with the
module's generic slot name (Harmony › Chordification: AMOUNT → "Pull Strength"). Names follow the
`active_layout` mode switch exactly as the tab set does.

**Consistency across modules.**
- The same meaning gets the same word in every module (glossary below); a different meaning gets a
  different word, even on the same curve index.
- Names are Title Case, at most 14 characters. Module base `curve_labels` are Title Case too.
- Every active curve of every mode has an override, so no generic name shows through.
- The name is used everywhere a curve is named: tab, graph header, Offset row, hover help. Code:
  `editor::curve::visible_curve_label` (override, else `curve_labels`, plus Gain's Pull/Match "Mix").
- Help text uses the same name: table entries read "Mode · Name — …".
- Open: the axis unit and range (§1) are still per curve index, not per mode. Where a mode gives a
  curve a different physical meaning, the display range can disagree with the name (see the range
  note below).

**Glossary.**

| Word | Meaning |
|---|---|
| Mix | wet/dry blend |
| Threshold | level gate: quieter bins or peaks are left alone |
| Depth | how strongly the effect is applied (generic, when nothing more specific fits) |
| Strength | force of a pull, push or spring |
| Drive | input level into a saturator or clipper |
| Reach | how far energy moves, swaps or leaks. Bin Swapper's Reach is a distance in Hz, the same at every FFT size |
| Width | width of a notch, well or window |
| Decay | fall-off between successive generated partials |
| Release | recovery time |
| Rate / Speed | speed of a periodic or time-driven process |
| Damping | friction / settling |
| Level | level of added (generated) content |
| Count | number of generated items |

**Done.** Overrides for all 10 mode-bearing modules (Harmony, Modulate, Kinetics, Life, Circuit,
Rhythm, Geometry, Punch, Future, Past), each checked against the curves the kernel reads. Test
`editor::help_box::curve_name_tests` asserts a name of 14 characters or fewer and matching help
for every active curve of every mode.

**Found while doing it.**
- The Circuit help table had modes 0 and 2 swapped, and wrong meanings for BBD, Schmitt and Slew
  curves. Rewritten from the kernels.
- Chordification SPREAD is not a radius: it multiplies AMOUNT (`snap = amt · s`, both 0..1), so it
  is named "Snap Depth".
- Harmony at default curves (measured through the pipeline, `tests/harmony_modes_effect.rs`):
  Formant Rotation makes no change at all, Lifter effectively none, and Companding is very faint
  (its maximum cut is 2.5 dB). Lifter's Envelope Gain at 2.0 makes the output 27 dB louder.
  Decisions on defaults and safe ranges are with Kim.

**Offset slider range.** For natural-at-max curves (§C-1 of the 2026-05-07 sweep: offset default
+1), the positive offset half is a no-op in both display and audio. The slider covers only −1..0
for them (`curve_config::offset_slider_range`); stored values above 0 read as 0, which sounds the same.

**Range note (open, Kim 2026-12-27).** Bells can be drawn far above the visible area (node range
−2..+2). Some mode curves really use gains above the displayed maximum: Undertone, Harmonic
Generator and Inharmonic Depth up to 4×; Lifter gains up to 4×; Harmony SPREAD-slot curves up to 2×
in Shuffler, Undertone and Harmonic Generator. Other modules have such curves too (e.g. Modulate
Phase Depth 0..2×, Swap Reach 0..4×), while every Mix and Chordification's curves clamp at the
displayed 100 %. Not yet surveyed curve by curve. Options under discussion: per-mode display ranges
matched to what the kernel reads, or a 2×/4× zoom.

## 9. Lessons learned (2026-05-08)

Patterns that surfaced repeatedly during the D + E sweep and the help-system overhauls. Useful future-proofing:

### 9.1 Slider–graph WYSIWYG depends on three matched stores

The slider text shows `axis_aware_lerp(cfg, anchors, v)`. The graph response uses `gain_to_display(display_idx, offset_fn(g, v, anchors))`. They MUST agree at v ∈ {-1, 0, +1} (the calibration test in `tests/curve_calibration_matrix.rs` enforces this), AND they must agree at intermediate v. The `cfg.y_natural` value must equal `gain_to_display(display_idx, 1.0)` — if they don't, the slider and graph will read different values for "neutral curve, no offset". Several recent bugs (Gain Pull/Match, Phase Smear PEAK HOLD) were exactly this mismatch.

### 9.2 `default_nodes_for_curve(idx)` is Dynamics-specific

`curve_idx == 1` returns RATIO-style defaults (high shelf at 20 Hz, y=0.334) which produces a ~2× boost in the baseline curve gain across the audible band. For any module whose curve at index 1 isn't actually a ratio (Mid-Side EXPANSION, Future TIME, Punch WIDTH, Rhythm DIVISION, Geometry MODE_CAP, Kinetics MASS, Harmony THRESHOLD, etc.) this boost manifests as the "graph parks at 200 % / slider shows 100 %" desync. `default_nodes_for_module_curve` now routes only Dynamics through the legacy fallback; everyone else gets `default_nodes()` (flat y=0). Since 2026-12-28 (audible defaults) two more curves load non-flat: Contrast Ratio (Dynamics' shelf, about 2:1) and Past Threshold (high shelf, about -60 dBFS). Saved projects keep their stored nodes.

### 9.3 egui temp-data keys must use stable Ids across writers/readers

`ui.id().with("foo")` produces an ID derived from the current UI scope. If `open_at` is called from a deeply-nested closure and `show_popup` is called from the outer central panel, their `ui.id()` values differ → different keys → state set by open is invisible to show. Use `egui::Id::new("foo_state")` instead — global to the egui context, identical from any scope. This bit Circuit/Life/Kinetics/Harmony popups; they all silently failed to open until the keys were unified.

### 9.4 Help-box must be drawn LATE for popup widgets to claim focus

Any widget rendered AFTER `help_box::draw` cannot influence the help-box in the same frame because the box has already painted. Two viable architectures:
- Draw the help-box at the very end of the frame. Layout-disruptive in our current horizontal_top design.
- Use a pending → presented promotion: widgets write to "pending" anytime in the frame; at the START of the NEXT frame, copy pending → presented and clear pending; help-box reads from "presented". 1-frame lag, imperceptible. **This is what we shipped.**

### 9.5 `Label::wrap()` works for `RichText`, fails for `LayoutJob` in this nih-plug-egui

For text body content inside a constrained `set_width` Frame, the only reliable wrap pattern is:
```rust
ui.add(Label::new(RichText::new(text).color(c).font(f)).wrap());
```
Wrapping multi-style text via `LayoutJob` regressed twice (per-character first, then single-line overflow extending past the plugin border). The accepted compromise: yellow inline prefix moves to its own short row above the body, both rendered as separate Labels with `RichText + .wrap()`.

### 9.6 Display-vs-DSP scaling: tilt's TILT_MAX, threshold's norm_factor

When a normalized `[−1, +1]` parameter feeds both display and DSP, the SAME multiplier must be applied on both sides. Three-way bugs surfaced during this sweep:
- Tilt: DSP multiplied by `TILT_MAX = 4.0` but display didn't, so the visible curve was 1/4 of the audible slope. Fixed by scaling at the slot_meta read site.
- Freeze threshold: DSP compared raw FFT bin magnitude against threshold_lin without `fft_size/4` scaling, so the threshold was effectively 54 dB lower than the display showed. Fixed earlier.
- PAST kernels: same issue, fixed earlier (norm_factor multiplier).

The pattern: any time a magnitude-domain comparison happens in the DSP, both sides must be in the same scale (raw bin vs amplitude-equivalent vs dB). The `norm_factor = fft_size / 4` convention is now applied in Freeze, PAST (all 5 modes), and PhaseSmear PEAK HOLD.

### 9.7 Upper clamps in display functions defeat headroom

If `gain_to_display(idx, gain).clamp(min, max)` exists at the display function level, ANY headroom strip in the painter is wasted — the curve hits a hard ceiling at `max` before the y-mapping gets to render. The D-2 headroom only works because the clamps were demoted to `.max(min)` (floor only, no ceiling). Floors stay because below-floor values would trigger NaN/log10(negative).

### 9.8 Test the DEFAULT, not just calibrated extremes

The `tests/curve_calibration_matrix.rs` test verifies offset_fn endpoints (v=±1) match axis_aware_lerp. It does NOT verify the curve gain default (1.0) maps via gain_to_display to the cfg's y_natural. That's the gap the Gain Pull/Match bug fell into — endpoints matched, neutral didn't. A future test should pin `gain_to_display(display_idx, 1.0) ≈ cfg.y_natural` for every (module, curve) pair.

---

## 10. Partial overlay (stage 1 of the partial tracker)

> **Status: APPROVED 2026-11-24 (Kim); marker smoothing and minimum age (§10.1) approved
> 2026-12-03 after the Bitwig review. Calm (§10.1) approved 2026-12-09, replacing the 2026-12-03
> glide and minimum age. The note aurora (§10.9: median before Calm, fading notes, aurora bars, note-name
> line, chord label, key readout) is approved and built 2026-12-09.** Values marked *(proposal)* are approved starting points,
> tunable by eye after Kim tries the overlay; everything else is the intended behaviour. Design background:
> [`2026-11-22-partial-tracker-design.md`](2026-11-22-partial-tracker-design.md) §7.

The overlay draws the partial tracker's live tracks on top of the curve display: an outline marker
per live partial, plus a scrolling trail strip over the bottom of `curve_rect`. It is a dev
visualisation, switched off by default. It never changes how curves, nodes, grid, or the spectrum
line are drawn, and when it is off nothing on screen differs from today.

### 10.1 Markers

- One outline circle per live partial (any state), unfilled, radius `theme::PARTIAL_MARKER_RADIUS`
  via `scaled()`, stroke `theme::PARTIAL_LINE_WIDTH` via `scaled_stroke()`.
- **x:** the §3 log mapping with the partial's fractional `freq_hz` (not snapped to a bin), i.e.
  the same formula as `bin_x` / `freq_to_x_max`, using `max(nyquist, 20 001)` as the axis maximum.
- **y:** the display's dB scale through the same mapping as `db_y`, on the headroom-aware inner rect
  (§3.5), from the partial's `amp_db` (dBFS). Like `db_y`, no clamp at the top: a marker above
  `db_max` flows into the headroom strip.
- **Not drawn** when `freq_hz` is below 20 Hz or above the axis maximum (`max(nyquist, 20 001)`),
  or when `amp_db` is below the display's dB floor (`db_min`). Markers are omitted there, not
  pinned to the border. This deliberately differs from §3.4 (curves and nodes are pinned). At high
  sample rates markers follow the axis past 20 kHz up to Nyquist, as the §3 X-axis does.
- **Calm display, not raw hops.** Raw positions jump every hop and short-lived tracks blink,
  which is unreadable. Markers therefore show a per-track display filter of the tracker output
  (GUI-side only; the tracker, `ctx.partials` and the trail are unchanged). One Tune-panel knob,
  **Calm** (§10.5), in tempo-synced note values, sets its time `T` in seconds: `T = 4 * (60 / bpm) /
  calm_div`, with the host tempo (120 BPM when there is none or it is not sane). Design:
  [`2026-12-09-tracker-stage2-calm-notes-design.md`](2026-12-09-tracker-stage2-calm-notes-design.md) §4.2.
  - **Adaptive glide:** per track id, `log2(freq_hz)` and `amp_db` follow the raw values through a
    1-euro filter stepped once per hop (`hop_s = (fft_size / 4) / sample_rate`). The cutoff is
    `fc = fc_min + beta * |d/dt|` of the value's filtered derivative (derivative low-pass cutoff
    `theme::PARTIAL_CALM_DCUTOFF_HZ`), with `fc_min = 3 / (2 pi T)`, so a steady value settles
    to about 95 % in `T` while a fast glide is followed. `beta` is `theme::PARTIAL_CALM_BETA_OCT`
    for `log2(freq_hz)` (per octave/s) and `theme::PARTIAL_CALM_BETA_DB` for `amp_db` (per dB/s).
    A track's first hop starts at its raw values. The frequency input of the filter is the median
    of the last `theme::PARTIAL_CALM_MEDIAN_HOPS` hops of `log2(freq_hz)` (§10.9); levels are not
    medianed.
  - **Appear by evidence:** a track accumulates `e += hop_s * w` per hop, where `w` is 1 at
    `theme::PARTIAL_CALM_W_FULL_DB` or more above the tracker's threshold for that frame, falling
    linearly to `theme::PARTIAL_CALM_W_MIN` at the threshold. Its marker is drawn once `e >= T`
    and stays drawn (sticky). A loud, stable partial shows after about `T`; a faint one needs up
    to `T / PARTIAL_CALM_W_MIN`.
  - **Hold and fade:** when a drawn track's id ends, its marker stays at its last smoothed position
    and level at full alpha for `T`, then fades linearly to 0 over another `T`. A track that was
    never drawn disappears at once. Held markers are drawn like live ones, with the colour alpha
    multiplied by the fade.
  - **Take-over:** a new id that appears while a marker is held, within
    `theme::PARTIAL_CALM_TAKEOVER_CENTS` of it (nearest wins), inherits that marker: it is drawn
    at once at alpha 1 with the held position and evidence, so a re-joined track does not blink.
    Display-only; the tracker's ids stay as they are.
  - **Continuity:** a marker's state is dropped on a hop gap, a FFT-size or sample-rate change,
    or any trail clear (§10.2); nothing stale is drawn at the old scale.
  - The omit rules above apply to the drawn (smoothed) position.
- **Markers show their own source, not the spectrum line.** The spectrum line stays the
  peak-held maximum over channels. A marker is one source at one hop, so it usually sits at or
  below that line, and with a sidechain source it is unrelated to it. This is not a bug.

### 10.2 Trail strip

- Occupies the bottom `theme::PARTIAL_TRAIL_FRAC` *(proposal 0.22)* of `curve_rect`'s height, full
  width, on the same x axis as the markers. Nothing moves or resizes when the overlay is toggled.
- **Time runs downward:** the newest hop is at the top edge of the strip, and a hop
  `theme::PARTIAL_TRAIL_SPAN_S` *(proposal 2.5 s)* old is at the bottom edge. Age of a frame =
  `(latest_hop - frame_hop) * (fft_size / 4) / sample_rate`.
- One thin unfilled polyline per track (`PARTIAL_LINE_WIDTH` *(proposal 1.0 px)*, via
  `scaled_stroke`), joining only consecutive frames in which the track id is present.
- **State encoding:** Active is solid. Coasting is dashed (`PARTIAL_DASH_ON_PX` / `PARTIAL_DASH_OFF_PX`
  *(proposal 4 / 3 px)*). Born segments fade in and Dying segments fade out: alpha ramps linearly
  across the track's consecutive Born (resp. Dying) frames between 0 and full.
- The strip draws no background, border, or axis. The curves behind it stay visible.
- **Notes view (§10.8, §10.9):** the strip keeps `PARTIAL_TRAIL_FRAC` of the *trail rect*, the curve
  area with the note-name line and, when the Harmony layer is on, the chord row cut off its bottom
  (`PARTIAL_NOTE_LINE_PX` and `PARTIAL_CHORD_ROW_PX`, scaled, each only while its layer is on), so
  it sits directly above them. The note trail's alpha also falls with age, linearly from 1 at the
  newest (top) edge to `theme::PARTIAL_TRAIL_AGE_MIN_ALPHA` at the oldest (bottom) edge. The
  Partials view is unchanged: full-height bottom strip, no age fade.
- **Trail clears** (history dropped, nothing stale drawn) when the overlay is opened, when the
  source changes (including the Mono/Stereo sidechain switch), and when the FFT size or sample
  rate changes. After a clear the strip refills from the next hop.

### 10.3 Colour

- **Lightness and chroma from `amp_db`:** OKLCH, ported into the editor. The level
  `t = clamp((amp_db - db_min) / (db_max - db_min), 0, 1)` maps to lightness
  `PARTIAL_L_MIN..PARTIAL_L_MAX` *(proposal 0.45..0.72)* and chroma `PARTIAL_C_MIN..PARTIAL_C_MAX`
  *(proposal 0.04..0.14)*. Loud is brighter and more saturated, quiet fades into the dark panel.
  The ramp is tuned by eye during Task 7.
- **Darkened and semi-transparent** so curves stay readable on top: every overlay stroke is
  multiplied by `theme::PARTIAL_ALPHA` *(proposal 0.55)*. Born/Dying ramps (10.2) scale that value.
- **Hue, two modes, toggled in the controls row (10.5):**
  - *ID:* `hue = ((id * 0.618034) mod 1) * 360` degrees. Neighbouring ids differ strongly, so an ID swap is a
    visible colour jump.
  - *Pitch:* `hue = 360 * ((1200 * log2(f / C)) mod 1200) / 1200` degrees, `C = 440 * 2^(-9/12)` Hz
    (A4 = 440 Hz). Continuous, so a detuned partial sits between the twelve semitone hues.
- A marker and its trail line use the same colour.
- **Notes-view aurora layers (§10.9) always use the pitch-class hue**, whatever the Hue buttons
  say: a bar and a note-line block belong to a semitone, not to a note id, so an id colour would
  change at every retrigger. The note outlines, member dots and trail keep the chosen hue mode.

### 10.4 Hover

- Marker hover applies only when the cursor is inside `curve_rect`, within `PARTIAL_HIT_RADIUS`
  *(proposal 10 px, scaled; was 6 px before 2026-12-03)* of a drawn marker (Calm-filtered, held and fading ones included), and **not** over a curve-node hit target (the node's
  interact rect) and not while a node is being dragged. Node editing is identical with the overlay
  on or off; the overlay never claims clicks or drags.
- If several markers are in range, the nearest wins.
- Text, one line: `"{freq:.1} Hz · {note}{oct} {cents:+} c · {amp:.1} dBFS · id {id} · {state}"`,
  e.g. `440.0 Hz · A4 +0 c · -12.0 dBFS · id 17 · active`. Frequency and level are the
  marker's drawn (smoothed) values; id and state are the newest hop's (a held marker's last). `note` is the nearest equal-tempered
  semitone (sharps, `C#`), `oct` uses the scientific numbering where A4 = 440 Hz, `cents` is the
  signed offset from that semitone (-50..+50, rounded), `state` is lowercase
  (`born`, `active`, `coasting`, `dying`). Minus signs are ASCII `-`.
- **One tooltip at a time.** While a marker is hovered its text replaces the usual
  `"440 Hz  /  -18.3 dBFS"` tooltip; otherwise the §3 tooltip shows as today. Inside the open Tune
  panel neither shows (no marker text and no §3 readout): there the controls' own hover help (§10.5)
  is the only tooltip. The exception is a node drag whose cursor crosses the panel: the drag keeps
  its §3 readout.
- **Routing:** through `paint_hover_text`. Per §3 there is no second hover path, so that function is extended
  with a pre-formatted-text variant that reuses its box, font (`FONT_SIZE_HOVER`), colours, and
  edge-flip logic, and skips the frequency/physical-value formatting.

### 10.5 Controls

A compact row at the top-right inside `curve_rect`, right-aligned, drawn on top of the graph. The slot
header ("Editing: ...") keeps the top-left. Buttons use the existing top-bar button style.

- **Toggle** "Partials", always visible. Off by default.
- **When on**, to its left:
  - **View** `[Partials | Notes]`, left of Hue: which layer is drawn (§10.8). Partials is the
    default. The audio side only produces the note layer while Notes is selected (or a slot needs
    it).
  - **Hue** `[ID | Pitch]`.
  - **Source:** channel buttons follow the stereo mode. In Linked and Independent mode:
    `[Ch 1 | Ch 2]`. In Mid/Side mode: `[M | S]`. Then the sidechain button(s): in Mono sidechain
    mode `[SC]`, in Stereo sidechain mode `[SC L | SC R]`. (Mono SC tracks the mid of L and R
    once; Stereo SC tracks L and R separately.)
  - **Tune** disclosure (closed by default), opening a small panel under the row:

    | Control | Range | Default | Shown as |
    |---|---|---|---|
    | Threshold | -100 .. -20 dB below the tracker's threshold reference (release-limited: rises instantly to the loudest peak, falls at most 60 dB/s, `ref_release_db_s`). Under Pruning = Mask it has no effect on tracking (detection runs at the absolute floor; the SMR rules decide), but the overlay still derives Calm's evidence threshold from it, so it still changes how fast quiet markers appear and how strongly quiet notes enter the pitch memory | -60 | `{:.0} dB` |
    | Gate | 0.5 % .. 10 % relative frequency jump | 3 % | `{:.1} %` |
    | Coast | 0 .. 8 hops | 2 | `{} hops` |
    | SC mode | `[Mono | Stereo]` | Mono | buttons |
    | Matcher | `[Simple | Full]` | Simple | buttons (Simple = greedy, Full = Hungarian assignment) |
    | Pruning | `[Level | Mask]` | Level | buttons (Level = relative threshold, Mask = Bark signal-to-mask) |
    | Note tol | 10 .. 60 cents | 30 | `{:.0} c` (slider; applies to the note layer whenever it runs, so also to `ctx.notes` for any slot that needs notes, §10.8) |
    | Calm | `1/128 1/64 1/32 1/16 1/8 1/4` | 1/32 | `calm_label` (`1/32`; ms at 120 BPM when the host gives no tempo) |
    | Layers | `Bars`, `Names`, `Harmony` (three independent on/off buttons) | Bars on, Names on, Harmony off | lit = on; the layers act in the Notes view only (§10.9) |
    | Bar fill | 30 .. 100 % of the semitone spacing | 80 % | `{:.0}%` (total bar width, soft edges included; §10.9) |
    | Bar decay | 1 .. 12 s | 3 s | `{:.1} s` (time constant of the bar memory) |
    | Key window | 10 .. 600 s, logarithmic slider | 60 s | `{:.1} s` (time constant of the key histogram: how far back the key readout's note set reaches) |
    | Centre window | 3 .. 60 s, logarithmic slider | 12 s | `{:.1} s` (time constant of the bass-weighted centre histogram: how fast the key readout's centre follows the bass) |
    | Now window | 0.4 .. 2 s | 0.5 s | `{:.1} s` (time constant of the fast "now" memory: chord label, "now" outline) |

    **Hover help.** Every control of the panel (its label and its slider or buttons; each Layers
    button has its own text, and the Calm time readout shares Calm's) shows a short explanation on
    hover: what it does, what moving it does, the default, at most 200 characters. The strings are
    in one place, `partial_overlay::help` (`help::ALL`), and are egui's own tooltips.

    These are dev controls, not automatable plugin params. They apply to every tracker (SC mode to
    the sidechain only) and take effect live. Matcher and Pruning are an A/B switch between the
    stage-1 and stage-2 tracker algorithms; a saved value other than 0 / 1 loads as 0. Note tol is
    the tolerance of the note layer's harmonic matching (`NoteConfig.tol_cents`); the audio side
    clamps it to 10..60 and applies it to the note config every block, whether or not the Notes
    view is open.
- **Interaction:** the row and the open Tune panel are the only interactive parts of the overlay.
  Inside their rects they take pointer priority over curve nodes.
- **Persistence:** toggle, view, hue, source, and the Tune values are saved with the editor state
  (`partials_overlay`), not as host parameters. A saved view other than 0 (Partials) / 1 (Notes)
  loads as Partials; an old save without `view` or `note_tol_cents` loads Partials and 30 c; an old
  save without `show_bars` / `show_note_line` / `show_harmony` loads true / true / false, and one
  without `bar_fill` / `bar_decay_s` / `key_window_s` / `now_window_s` / `centre_window_s` loads 0.8 / 3 / 60 / 0.5 / 12 (the
  `bar_width` of an earlier build is an unknown key and is ignored); a
  saved value outside a slider's range loads clamped to it, and `update` clamps the live value again.
  A non-finite value cannot be saved (serde_json writes `null`, which, like any wrong type, is
  rejected with the whole blob, below). A value of
  the wrong type in any field makes serde reject the whole overlay blob (there is no per-field
  fallback, as for every other field): a fresh load then uses the defaults for all overlay settings,
  and an existing instance keeps its previous value. The Tune panel's open/closed state is not saved.
  If a saved source is not offered in the current mode (for example `SC R` after switching to
  Mono), it falls back to the nearest button (`SC`).

### 10.6 Theme constants

All in `editor/theme.rs` (§4 rule 1); no literal in drawing code. Sizes are 1x values.

| Constant | Proposal | Meaning |
|---|---|---|
| `PARTIAL_TRAIL_FRAC` | 0.22 | trail strip height, fraction of `curve_rect` |
| `PARTIAL_TRAIL_SPAN_S` | 2.5 | trail time span, seconds |
| `PARTIAL_MARKER_RADIUS` | 3.0 px | outline marker radius |
| `PARTIAL_LINE_WIDTH` | 1.0 px | marker outline and trail line stroke |
| `PARTIAL_ALPHA` | 0.55 | overall opacity of overlay strokes |
| `PARTIAL_DASH_ON_PX` / `PARTIAL_DASH_OFF_PX` | 4.0 / 3.0 px | Coasting dash pattern |
| `PARTIAL_HIT_RADIUS` | 10.0 px | marker hover radius |
| `PARTIAL_NOTE_MARKER_RADIUS` | 5.0 px | Notes view: note outline radius |
| `PARTIAL_MEMBER_DOT_RADIUS` | 1.5 px | Notes view: filled member-partial dot radius |
| `PARTIAL_CALM_BETA_OCT` | 8.0 | Calm 1-euro speed coefficient, `log2(freq_hz)` |
| `PARTIAL_CALM_BETA_DB` | 0.05 | Calm 1-euro speed coefficient, `amp_db` |
| `PARTIAL_CALM_DCUTOFF_HZ` | 1.0 Hz | Calm 1-euro derivative low-pass cutoff |
| `PARTIAL_CALM_W_MIN` | 0.25 | Calm evidence weight at the tracker threshold |
| `PARTIAL_CALM_W_FULL_DB` | 20 dB | dB above threshold for full evidence weight |
| `PARTIAL_CALM_TAKEOVER_CENTS` | 50 c | Calm take-over range |
| `PARTIAL_L_MIN` / `PARTIAL_L_MAX` | 0.45 / 0.72 | OKLCH lightness ramp |
| `PARTIAL_C_MIN` / `PARTIAL_C_MAX` | 0.04 / 0.14 | OKLCH chroma ramp |
| `PARTIAL_CALM_MEDIAN_HOPS` | 7 | hops of `log2(freq_hz)` medianed before the Calm glide (§10.9) |
| `PARTIAL_NOTE_FADE_S` | 2.0 s | Notes view: a vanished note fades linearly over this (§10.8) |
| `PARTIAL_NOTE_RELIGHT_S` | 0.15 s | Notes view: a faded note taken over relights over this |
| `PARTIAL_BAR_S_MIN` | 0.05 | memory strength at or below which a semitone has no bar and no name block |
| `PARTIAL_BAR_L0` / `PARTIAL_BAR_L1` | 0.05 / 0.34 | bar half-length at strength 0 / gained at strength 1, fraction of `curve_rect` height |
| `PARTIAL_BAR_CORE_FRAC` | 0.3 | share of a bar's half-width that is its flat full-opacity core; the rest is the gradient to zero (the half-width has no pixel constant, §10.9) |
| `PARTIAL_NOW_OUTLINE_PX` | 2.0 px | stroke width of the "now" outline round a name block (scaled with `scaled_stroke`) |
| `PARTIAL_NOW_OUTLINE_L` / `PARTIAL_NOW_OUTLINE_C` | 0.85 / 0.10 | OKLCH lightness / chroma of the "now" outline at full strength; the hue is the block's pitch-class hue |
| `PARTIAL_NOW_MIN` | 0.15 | minimum strength in the fast "now" memory for a note to count as playing now |
| `PARTIAL_BAR_BRIGHT_MIN` | 0.25 | bar brightness at strength 0 (1.0 at strength 1) |
| `PARTIAL_BAR_DIM` | 0.25 | alpha multiplier of what a hovered chord does not explain |
| `PARTIAL_NOTE_LINE_PX` | 28.0 px | height of the note-name line |
| `PARTIAL_NOTE_FONT_PX` | 16.0 px | font size of the note names and the `C{oct}` labels |
| `PARTIAL_CHORD_ROW_PX` | 14.0 px | height of the chord row (Harmony layer only) |
| `PARTIAL_NOTE_BLOCK_HALF_PX` | 11.0 px | half-width of a name block |
| `PARTIAL_NOTE_TICK_PX` / `PARTIAL_NOTE_TICK_C_PX` | 3.0 / 6.0 px | semitone tick / C tick length |
| `PARTIAL_NOTE_BLOCK_L` / `PARTIAL_NOTE_BLOCK_C` | 0.55 / 0.12 | OKLCH lightness / chroma of a name block at full strength |
| `PARTIAL_NOTE_BLOCK_TEXT` | `#EEEEEE` | name text inside a block |
| `PARTIAL_CHORD_TEXT_L` / `PARTIAL_CHORD_TEXT_C` | 0.78 / 0.12 | OKLCH lightness / chroma of the chord label, the missing-tone blocks and the key text |
| `PARTIAL_CHORD_BACKING` | rgba(30, 30, 30, 30) premultiplied | faint backing of the hovered chord label |
| `PARTIAL_MISSING_ALPHA` | 0.85 | stroke alpha of a missing chord tone's dashed block |
| `PARTIAL_NOTE_NAME_HYSTERESIS` | 0.25 | a rival neighbouring semitone's name block replaces the one shown last frame only when stronger by this relative margin |
| `PARTIAL_CHORD_GLYPH_W_FRAC` | 0.6 | glyph width as a fraction of the font size, for the chord label's estimated hit rectangle |
| `PARTIAL_KEY_TEXT_PX` | 12.0 px | key readout font size |
| `PARTIAL_KEY_PAD_PX` | 4.0 px | key readout inset from the left edge and from the note-name line; its backing grows by half of it |
| `PARTIAL_KEY_BACKING` | rgba(20, 20, 20, 120) premultiplied | faint backing of the key readout |
| `PARTIAL_TRAIL_AGE_MIN_ALPHA` | 0.25 | Notes-view trail alpha at the oldest end of the strip |

The pure-logic constants of the pitch memory and the harmony readings are `pub const`s of
`dsp/note_tracker/memory.rs` (`TAU_BARS_S` 3 s, `TAU_KEY_S` 60 s, `TAU_CHORD_S` 0.5 s, `TAU_CENTRE_S` 12 s, `ACC_REF` 1;
the four taus are only the defaults of the Tune sliders, §10.9)
and `harmony.rs` (listed in §10.9), not theme constants.

### 10.7 Code reference

Every function that paints or hit-tests the overlay carries the opening comment required by §5.
Overlay mapping helpers must match `bin_x` for the same frequency (checked within 0.5 px by test).

- `src/editor/partial_overlay.rs`: `paint_partial_overlay` (dispatch), `paint_notes_view` (the
  Notes-view paint order, §10.9), `collect_aurora_bars` / `bar_half_width` / `paint_aurora_bars` /
  `hit_test_bar`, `OverlayGui::controls_ui` with `help` and `over_tune_panel` (the Tune panel),
  `note_line_layout` / `collect_note_line` / `resolve_block_overlaps(_with)` / `paint_note_line`,
  `collect_chord_label` / `hit_test_chord_label` / `collect_missing_blocks` /
  `collect_chord_missing` / `paint_chord_label`,
  `format_key_text` / `collect_key_text` / `hit_test_key_text` / `OverlayGui::hovered_key`, `NotesLayers` (the layers' state), `feed_note_memory`.
- `src/dsp/note_tracker/memory.rs` and `harmony.rs`: the pure logic behind the layers (no egui).
- Tests: `tests/partial_overlay.rs` (primitive collectors, hover, layout, settings), `tests/note_memory.rs`
  (memory, key, chords).

### 10.8 Notes view

The Notes view is a second layer of the same overlay: a display of the note tracker's analysis
(harmonic series of tracked partials, one note per series). It draws no note boxes, offers no
editing, and never separates or resynthesises a note. Design:
[`2026-12-09-tracker-stage2-calm-notes-design.md`](2026-12-09-tracker-stage2-calm-notes-design.md) §4.4.

- **Switch:** `View [Partials | Notes]` in the controls row (§10.5), saved as `view`. The overlay
  dispatches on it explicitly: in Notes view only note primitives are painted and hovered, so a
  stale partial buffer is never drawn (and the reverse). The buffers are cleared lazily: when the
  first frame of the new kind arrives from the audio side, the partial and the note trail and
  Calm are all cleared and the new kind starts empty. Between the switch and that first frame
  nothing is cleared, but the dispatch still draws only the selected view's buffers, so the other
  view's data is not shown (the selected view may be empty for a moment).
- **Note outline:** one unfilled circle per drawn note at (`f0_hz`, `level_db`), radius
  `theme::PARTIAL_NOTE_MARKER_RADIUS` via `scaled()`, stroke `theme::PARTIAL_LINE_WIDTH` via
  `scaled_stroke()`. Position: the §10.1 mapping (x from f0 on the log axis, y from `level_db`
  through `db_y` on the headroom-aware inner rect; omitted, not pinned, when f0 is off-axis or
  `level_db` is below `db_min`).
- **Member dots:** per live note, one filled dot of radius `theme::PARTIAL_MEMBER_DOT_RADIUS` per
  member partial, at the member's own (frequency, level), in the note's colour. Absent members
  (frequency <= 0 or level <= -199 dBFS) and members off the axes or below `db_min` are skipped.
  A **held** note (Calm's hold and fade, no longer in the newest frame) keeps stale member data,
  so it draws only its fading outline and no dots.
- **Non-member partials are not drawn.** Neither are partial markers or the partial trail.
- **Layers first:** the aurora bars (§10.9) are the first thing the Notes view paints, so they sit
  under the trail, the member dots and the outlines; the note-name line, the chord label and the key
  readout come after the outlines.
- **Trail:** the §10.2 strip over the note trail, one polyline per note id at f0 (same style:
  Active solid, Coasting dashed, Born / Dying alpha ramps, decimated to one physical pixel).
- **Calm:** notes go through the same Calm filter as partial markers (§10.1), keyed by note id,
  smoothing f0 and level: appear by evidence, glide (with the median of §10.9), fade, take-over.
  **Fading, not hold-then-fade:** a vanished note's outline fades linearly from alpha 1 to 0 over
  `PARTIAL_NOTE_FADE_S` (2 s), with no hold. A new note id within the take-over range (50 c) of a
  fading note inherits it and relights over `PARTIAL_NOTE_RELIGHT_S` (0.15 s) from the alpha the note
  had, so it does not pop. (The Partials view keeps its hold-then-fade.) The outline's alpha is
  the Born / Dying ramp of the newest hop times the Calm alpha, as for partial markers. Calm's
  threshold for a note frame is taken from the loudest member level (the frame carries members
  only).
- **Colour:** §10.3, with the note as the subject. Lightness and chroma from the note's
  `level_db`; hue *ID* from the note id, *Pitch* from the pitch class of f0. Outline, dots and
  trail line of a note share the colour.
- **Hover:** the §10.4 rules apply unchanged (cursor inside `curve_rect`, not over the controls
  row or the open Tune panel, not over a node hit target, not while a node is dragged; nearest
  wins; replaces the §3 tooltip; through `paint_hover_text_str`). §10.9 adds three lower-priority
  hover targets, the chord label, the key readout and the aurora bars. The target is the note outline
  (held and fading ones included) within the hit radius of its centre. The hit radius is the
  larger of `PARTIAL_HIT_RADIUS` and `PARTIAL_NOTE_MARKER_RADIUS`, scaled by `scaled()`. Member dots are not targets, so a note wins over
  its own dots. Text, one line:
  `"{note}{oct} {cents:+} c · {f0:.1} Hz · {level:.1} dBFS · {n} harmonics · id {id} · {state}"`,
  e.g. `A3 +0 c · 220.0 Hz · -12.0 dBFS · 8 harmonics · id 3 · active`. Note name, octave and cents
  are those of §10.4 for f0; `f0` and `level` are the drawn (smoothed) values; `n` is the note's
  harmonic count; id and state are the newest hop's. State is lowercase (`born`, `active`,
  `coasting`, `dying`).
- **Note tol:** the Tune row of §10.5 (10..60 c, default 30, `{:.0} c`).
- **Cost:** while the overlay is closed or in Partials view the note layer does not run on the
  audio side (unless a slot needs notes), and no note frames are sent.

### 10.9 Note aurora

> **Status: APPROVED 2026-12-09 (Kim; look confirmed on mockups), built 2026-12-09.** Design:
> [`2026-12-09-note-aurora-design.md`](2026-12-09-note-aurora-design.md). Paint order ("drawn under
> everything") is a first guess that Kim judges by feel in Bitwig.

The Notes view (§10.8) gains a calm, glanceable memory of recent notes: soft vertical **bars** at the
detected pitches, a fixed **note-name line**, and an optional **chord label** and **key readout**. All of
it is GUI-side display (no change on the audio thread, the overlay ring, `ctx` or the tracker), and all
of it is Notes view only: the Partials view draws none of it and a switch to Partials keeps the memory
(see Lifetime). Nothing here is an editing surface: no note boxes, no separation or resynthesis.

**Median before Calm.** The Calm filter (§10.1) takes the median of the last
`PARTIAL_CALM_MEDIAN_HOPS` (7, about 80 ms at 44.1 kHz and FFT 2048) hops of `log2(freq_hz)` as the
input of its 1-euro glide, so a one-hop wrong value does not move a marker. While the ring fills the
median is taken over the filled part (a single sample passes unchanged; an even count takes the
lower-middle value). It applies to both views (the core is shared), and a take-over carries the ring
with the entry. Levels are not medianed. A real step in pitch is followed once 4 of the 7 samples are
new: after the 4th new sample, about 3-4 hops, roughly 35-46 ms at FFT 2048 (44.1 / 48 kHz).

**Tuning sliders** (Tune panel, §10.5, saved with the overlay settings, added after the first Bitwig
test): `Bar fill` (a width setting, see the bars below), `Bar decay`, `Key window`, `Centre window` and `Now window`,
see the memory below. `Bar fill` replaced a `Bar width` pixel multiplier after the second Bitwig look
(adjacent semitones' bars overlapped).

**Switches.** The Tune panel's **Layers** row (§10.5) holds `Bars`, `Names` and `Harmony`, saved as
`show_bars` (default on), `show_note_line` (default on) and `show_harmony` (default off). Harmony
switches the chord label, its hover effects and the key readout together.

**Pitch memory** (`NoteMemory`, `dsp/note_tracker/memory.rs`). One bin per semitone, MIDI 16..=135
(E0 to about 20 kHz), fixed arrays. Each hop, every *live* (not held, not fading) note of the Notes
view's Calm credits the bin nearest its Calm-smoothed f0 with `dt * w`, `dt` the hop duration and `w`
the Calm evidence weight of the note's level above the tracker threshold (`PARTIAL_CALM_W_MIN` ..
1); the bin also remembers the level and confidence of its latest contribution. Every hop the
accumulators decay by `exp(-dt / tau)`; the bar tau is the **Bar decay** slider, default
`TAU_BARS_S` = 3 s (1..12 s). Strength is `s = 1 - exp(-acc /
ACC_REF)` (`ACC_REF` = 1), so repeated notes saturate. A pitch-class histogram, fed the same way,
decays with the **Key window** slider, default `TAU_KEY_S` = 60 s (10..600 s): it is the key readout's note set. A second histogram, the centre histogram, is fed the same way but each contribution counts `centre_weight(midi)` times (1.0 from middle C up, rising linearly to 2.0 at C2 and below, so low notes count up to twice) and decays with the **Centre window** slider, default `TAU_CENTRE_S` = 12 s (3..60 s, logarithmic): it is the key readout's centre. A third accumulator
per semitone, fed the same way with the same weight, decays with the **Now window** slider,
default `TAU_CHORD_S` = 0.5 s (0.4..2 s; `1 - exp(-acc / ACC_REF)` read by `sounding_now`): it is
the input of the chord reading (below) and of the "now" outline. 0.4 s is the smallest tenth at
which notes of evidence weight 0.5 still reach the chord threshold (at 0.3 s no chord of such notes
is ever read; `tests/note_memory.rs`). The bar memory keeps an old
chord's notes for several seconds after a change (a saturated bar needs about 4 taus to fall
under `PARTIAL_BAR_S_MIN`: about 12 s at 3 s), so the chord label reads this fast one; the key and the bars keep the slow
ones. The four values are the settings `bar_decay_s`, `key_window_s`, `centre_window_s`, `now_window_s`, clamped to
their ranges and pushed into the memory (`NoteMemory::set_taus`, which clamps to 0.05..3600 s and
ignores non-finite values) on every overlay update. Changing one never clears or jumps the
memory, it only changes the decay of later hops. `NoteMemory::clear` keeps the configured taus.

**Lifetime of the memory.** It lives in the editor's user state, which nih-plug-egui keeps for the
plugin instance, so closing and reopening the window keeps it, aged by the time the window was closed
(the first update after a reopen ages it by the real elapsed time, capped at the memory's
`age_cap_s`, the key window and never below `TAU_KEY_S` = 60 s: the bars are gone after a long close
and the key history has faded; a new plugin instance starts empty).
It ages
by the **hop clock** while note frames flow: a hop gap (transport stop, seek, loop, a stalled GUI)
ages it by the elapsed time of the gap (gap size capped at `age_cap_s`, as above) instead of clearing it, so
the notes played lately stay across a looped section. Only after `WALL_AGE_AFTER_S` (0.25 s)
without a fed note frame (overlay off, Partials view, audio stopped) does it age by **wall-clock
time** (at most `WALL_AGE_CAP_S` = 1 s per GUI frame, except the first frame after the editor opened,
see above); each such step also refreshes the key and feeds the chord stabiliser, so a stopped host
does not leave the key text or a chord label up. The first note frame afterwards ignores its hop
gap, so no span is aged twice. Turning the overlay off and on, and switching Partials/Notes, keep the memory. It is
cleared by a change of source, sidechain mode or stereo mode (the same key that clears the trail),
and by a sample-rate or FFT-size change.

**Aurora bars.** One bar per semitone whose strength exceeds `PARTIAL_BAR_S_MIN`, painted first in
the Notes view (under the trail, dots and outlines, over the spectrum; the whole overlay is under
the curves and nodes), one `egui::Mesh` each, clipped to `curve_rect`.
- **x:** the semitone's centre on the §10.1 frequency axis (the dot shows the true pitch, the trail
  the drift). A semitone off the axis has no bar.
- **y centre:** the live note's smoothed (f0, level) mapped as in §10.1 (so a level below `db_min`
  omits the bar); for a semitone without a live note, the bin's last level.
- **Half-length:** `rect.height() * (PARTIAL_BAR_L0 + PARTIAL_BAR_L1 * s) * (0.5 + 0.5 * conf)`,
  capped so the bar stays inside the rect. Ends are soft: the alpha follows a smoothstep to 0 at the
  tips and the width narrows toward them.
- **Width:** relative to the semitone spacing on screen, so bars of adjacent semitones never
  overlap. Total half-width (core and gradient) = **Bar fill** `bar_fill` (0.3..1, default 0.8)
  times half the x distance between adjacent semitones at the bar's pitch (§10.1 axis, at
  `midi - 0.5` and `midi + 0.5`; `bar_half_width`). At 100 % neighbouring gradients just touch; at
  the default a gap of 20 % of the spacing stays. Across it: a flat core of
  `PARTIAL_BAR_CORE_FRAC` (0.3) of the half-width, then a Gaussian-like falloff to exactly 0 at the
  half-width. The width follows the curve area's width and is in no other way scaled with the
  window; a rect of no width has no bars.
- **Colour and brightness:** the §10.3 colour of the bar's level with the semitone's pitch-class hue
  (whatever the Hue buttons say); alpha is the overlay alpha times the brightness
  `PARTIAL_BAR_BRIGHT_MIN + (1 - PARTIAL_BAR_BRIGHT_MIN) * s`.
- **Life:** a note that stops no longer adds, so the bar shortens and dims by itself over a few
  bar taus (3 s by default); a pitch that returns adds again and relights.
- **Hover:** a bar is a target over its whole length and over its drawn half-width (no extra
  margin, so the target never reaches over a neighbouring semitone's bar), cursor inside
  `curve_rect`; the nearest by horizontal distance wins. Text: `"{note}{oct} · {cents:+} c · strength {s:.2}"`, e.g. `A3 · +4 c · strength
  0.62` (cents of the live note's smoothed f0 from the semitone, whole cents, ASCII minus), or
  `"{note}{oct} · strength {s:.2}"` when no live note sounds.

**Note-name line.** A strip of height `PARTIAL_NOTE_LINE_PX` (scaled) along the bottom of the curve
area (above the chord row when that is on), shown while `show_note_line` is on. Fixed positions:
one tick per semitone on the axis (`PARTIAL_NOTE_TICK_PX`, `PARTIAL_NOTE_TICK_C_PX` on C), a
`C{oct}` label under every C tick, and for every semitone with a bar a coloured name block (pitch
class name without octave, `PARTIAL_NOTE_BLOCK_HALF_PX` half-width, pitch-class hue, lightness and
chroma `PARTIAL_NOTE_BLOCK_L` / `_C` times `0.4 + 0.6 * s`) at the semitone's x, hiding a C label
under it. **"Now" outline:** a block whose semitone has strength at or above `PARTIAL_NOW_MIN`
(0.15) in the fast "now" memory (the same accumulator as the chord label, the `chord_strength`) is
playing now and gets a `PARTIAL_NOW_OUTLINE_PX` (2 px) rounded outline, stroked inside the block
rectangle (so inside the line's clip), in the block's pitch-class hue at lightness
`PARTIAL_NOW_OUTLINE_L` and chroma `PARTIAL_NOW_OUTLINE_C`, alpha = that strength clamped to
0.35..1, dimmed by the chord-hover mask like the block itself. Blocks of notes only remembered
by the bar memory have no outline: the bars and blocks are the long list of recently active notes,
the outline marks the ones sounding now. Where two blocks overlap, the stronger stays (the earlier on a tie), with hysteresis: a
block shown last frame is replaced only by a rival stronger by the relative margin
`PARTIAL_NOTE_NAME_HYSTERESIS`, so near-equal neighbours do not flip. Everything on the line is
clipped to the line's rectangle (no overhang at the axis ends). Nothing is drawn until
a sample rate is known. Only brightness and colour change; the positions never move. The line stays
above the trail strip (§10.2).

**Chord label** (Harmony layer; the chord row of `PARTIAL_CHORD_ROW_PX` directly under the note-name
line, reserved only while `show_harmony` is on). Every 4th fed note frame the readings are recomputed
from the fast chord memory (`TAU_CHORD_S` = 0.5 s, the default of the Now window slider, 0.4..2 s, so
a changed chord is read within about a second at the default and the old notes are gone): the pitch classes with chord strength at or above `CHORD_MIN_STRENGTH`
(0.15) are scored against 12 roots times the 9 templates maj, min, dim, aug, sus2, sus4, maj7, m7, 7. Score
= strength-weighted share of chord tones present, minus `0.6` times the missing share, minus the share
of sounding strength the chord does not explain, plus `0.1` if the root is the lowest sounding
class; readings under `CHORD_SCORE_FLOOR` (0.5) are dropped, the best three kept. Qualities other
than maj and min need three sounding chord tones. If the two best readings score within `TIE_MARGIN`
(0.03) the result is empty (unsure shows nothing); so does fewer than two or more than eight sounding
classes. The shown chord changes only after the same best chord (root, quality, slash bass) has
led for `CHORD_DWELL_S` (0.3 s).
- **Label:** the best reading's **abbreviated quality** (`m`, `m7`, `maj7`, `7`, `dim`, `aug`,
  `sus2`, `sus4`; empty for a major triad) in the chord row, centred under the root's name block, at
  the **lowest** sounding semitone of the root's pitch class (strength above `PARTIAL_BAR_S_MIN`);
  tiny font, `PARTIAL_CHORD_TEXT_L` / `_C` in the root's pitch-class hue. The label moves only
  when the chord changes. It **never spells the slash bass** (the note line already shows the
  lowest lit note); the tooltip does. A major triad's label is empty but still hoverable (its
  target is at least a block wide). Power chords (a root and its fifth, a tie of major and minor)
  and most dyads show no label: a bare two-note interval reads as major or minor only when its root is
  the lowest note.
- **Hover** (cursor on the label or on the root's name block): the label gets a faint backing
  (`PARTIAL_CHORD_BACKING`), and
  1. everything of a pitch class the reading does not explain (aurora bars, name blocks, note
     outlines, member dots) is drawn at `PARTIAL_BAR_DIM` of its alpha, chord tones stay at full
     strength;
  2. each chord tone that is not sounding is drawn as a **dashed outline block** (dash
     `PARTIAL_DASH_ON_PX` / `_OFF_PX`, alpha `PARTIAL_MISSING_ALPHA`, name inside, no fill) in the
     note-name line, at the octave nearest the sounding chord tones (chord memory at or above
     `CHORD_MIN_STRENGTH`, pitch class in the chord: inside their span if there is room, else the
     nearest octave above or below; an out-of-chord note does not move it). A chord tone that still
     has a name block on the line is never also drawn dashed. Nothing dashed is drawn in the curve
     area.
  3. Both effects stand down while a note outline is under the cursor (the outline wins the
     tooltip, so it wins the effects).
  Nothing extra is drawn when nothing is hovered. No connecting lines.
- **Tooltip:** the best reading's full name (`Am7`, or `Am7/C` with a slash bass that is a chord
  tone), then `" · also reads as C, Am/C"` with the other readings' names (up to two), omitted when
  there are none. Example: C E G A with C in the bass reads `Am7/C · also reads as C, Am/C` (there
  is no `C6` template; alternatives come from the nine templates).

**Key readout** (Harmony layer). Text at the bottom left of the curve area directly above the
note-name line (above the chord row if the line is off), font `PARTIAL_KEY_TEXT_PX`, inset
`PARTIAL_KEY_PAD_PX` from the left edge and the line, on a faint backing `PARTIAL_KEY_BACKING`. Text
`"{Centre} {Mode}"` (sharps: `C Phrygian`, `A# Dorian`, `A minor`, `C# major`; Ionian shows as
major and Aeolian as minor) in the centre's pitch-class hue, or an em dash `"—"` (`LABEL_DIM`) while
unsure. It is read in three steps (`harmony.rs`, pure, GUI side):

1. **Note set**: the pitch classes whose share of the slow key histogram (**Key window**) is at
   least `SET_MIN_SHARE` (1.5 %), so a rare deciding note counts and 1 % noise does not.
2. **Centre**: from the bass-weighted centre histogram (**Centre window**). The pitch class with
   the largest weight when it leads the runner-up by at least `CENTRE_LEAD` (1.25x); otherwise the
   tonic of the best Krumhansl-Kessler key of that histogram. `KeyTracker` keeps the held centre
   until a challenger outweighs it by `CENTRE_SWITCH` (1.2x), so it does not flicker.
3. **Mode**: the candidates are the modes (Ionian, Dorian, Phrygian, Lydian, Mixolydian, Aeolian;
   Locrian is never offered) whose scale around the centre contains every pitch class of the set.
   One candidate decides the mode. Notes below `SET_MIN_SHARE` never decide anything. With
   several candidates, or none (a stray note, or a set that fits only Locrian, which is not named
   because a tonic with a diminished fifth is not a stable centre), the reading is undecided and
   shows `major` or `minor` by the third (the set holds the minor and not the major third or the
   reverse, else the better Krumhansl-Kessler class of the centre histogram).

It is unsure (the dash) when the key histogram sums to less than `KEY_MIN_EVIDENCE` (1.0), is flat
or non-finite, or the centre is unsure (no leader and a Krumhansl-Kessler margin under
`KEY_MIN_CONFIDENCE`, 0.05, with no centre held). It is recomputed with the chords (every 4th fed
note frame). Undecided and decided readings look the same. The readout never states a key it is
not sure of. A rare deciding note counts once it passes `SET_MIN_SHARE`; on a busy mix spurious
tracker series can add stray pitch classes that keep the mode undecided. The constants are `pub`
and tunable.

**Key hover.** Over the painted key text (its backing rectangle, `hit_test_key_text`) the hover
text is `KeyReading::explain`, one short paragraph (at most 220 characters): a decided reading
says which mode the notes of the last key window fit, which major key has the same notes and
that the centre is taken from the low notes of the last centre window; an undecided one names the
modes that all fit and, derived from the candidate scales, which notes would narrow them and to
what (`a C# (Phrygian), a D (Dorian or Aeolian)`; with four or more candidates it only says how
many fit; a Locrian-only set says Locrian is not named and major or minor is shown by the third;
a set no mode fits says so).

**Hover priority** in the Notes view, and the tooltip: note outline, then chord label, then key readout, then aurora
bar, all under the §10.4 exclusions (cursor inside `curve_rect`, not over the controls row or the
open Tune panel, not over a node hit target, not while a node is dragged). The hovered text replaces
the §3 curve tooltip, so a **bar hover replaces the curve tooltip across the whole bar column**
(the bar's whole length): the marker text wins unless a node is hovered or dragged. A bar tooltip
shows only when no outline, no chord label and no key readout is hit.

**Paint order** inside the overlay slot (after the spectrum, before the curves and nodes), Notes view:
aurora bars, trail strip (age-faded), member dots, note outlines, note-name line (with the dashed
missing-tone blocks while hovering), chord label, key readout. The bar paint is one call, from
`paint_notes_view`, so it is easy to move.
