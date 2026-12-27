// THE ONLY file that defines visual constants. Reskin by editing this file.

use nih_plug_egui::egui::Color32;

// ─── LCH colour conversion ────────────────────────────────────────────────────

/// Convert CIE LCH (D65) to egui Color32, clamping out-of-gamut values.
/// L: 0–100, C: 0–150, H: 0–360 degrees.
fn lch_to_srgb(l: f32, c: f32, h_deg: f32) -> Color32 {
    let h = h_deg.to_radians();
    let a = c * h.cos();
    let b_lab = c * h.sin();
    let fy = (l + 16.0) / 116.0;
    let fx = a / 500.0 + fy;
    let fz = fy - b_lab / 200.0;
    let x = 0.95047 * lab_f_inv(fx);
    let y = 1.00000 * lab_f_inv(fy);
    let z = 1.08883 * lab_f_inv(fz);
    let r_lin =  3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g_lin = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b_lin =  0.0557 * x - 0.2040 * y + 1.0570 * z;
    Color32::from_rgb(linear_to_u8(r_lin), linear_to_u8(g_lin), linear_to_u8(b_lin))
}

#[inline] fn lab_f_inv(t: f32) -> f32 {
    const D: f32 = 6.0 / 29.0;
    if t > D { t * t * t } else { 3.0 * D * D * (t - 4.0 / 29.0) }
}

#[inline] fn linear_to_u8(v: f32) -> u8 {
    let e = if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (e.clamp(0.0, 1.0) * 255.0).round() as u8
}

// ─── Per-curve colours ────────────────────────────────────────────────────────
// 7 curves, H equidistant: 0°, 51.4°, 102.9°, 154.3°, 205.7°, 257.1°, 308.6°

fn build_curve_colors() -> ([Color32; 7], [Color32; 7], [Color32; 7]) {
    let mut lit  = [Color32::WHITE; 7]; // L=75 C=50 — active
    let mut dim  = [Color32::WHITE; 7]; // L=30 C=50 — inactive
    let mut text = [Color32::WHITE; 7]; // L=15 C=30 — button text when active
    for i in 0..7 {
        let h = (i as f32) * (360.0 / 7.0);
        lit[i]  = lch_to_srgb(75.0, 50.0, h);
        dim[i]  = lch_to_srgb(30.0, 50.0, h);
        text[i] = lch_to_srgb(15.0, 30.0, h);
    }
    (lit, dim, text)
}

static CURVE_COLORS: std::sync::OnceLock<([Color32; 7], [Color32; 7], [Color32; 7])> =
    std::sync::OnceLock::new();

fn colors() -> &'static ([Color32; 7], [Color32; 7], [Color32; 7]) {
    CURVE_COLORS.get_or_init(build_curve_colors)
}

/// Lit (L=75) per-curve colour for curve index i.
pub fn curve_color_lit(i: usize) -> Color32  { colors().0[i.min(6)] }
/// Dim (L=30) per-curve colour for curve index i.
pub fn curve_color_dim(i: usize) -> Color32  { colors().1[i.min(6)] }
/// Dark text colour (L=15) to use on a lit curve-coloured button background.
pub fn curve_color_text_on(i: usize) -> Color32 { colors().2[i.min(6)] }

// ─── Fixed semantic colours ───────────────────────────────────────────────────

/// Pre-FX spectrum peak line (#7ad6d8 — turquoise).
pub const SPECTRUM_LINE: Color32 = Color32::from_rgb(0x7a, 0xd6, 0xd8);
/// Post-FX output line (#f8b6a4 — coral/salmon).
pub const POSTFX_LINE:   Color32 = Color32::from_rgb(0xf8, 0xb6, 0xa4);
/// Sidechain suppression gradient top (#b8ce95 — sage green).
pub const SC_LINE_A:     Color32 = Color32::from_rgb(0xb8, 0xce, 0x95);
/// Sidechain suppression gradient bottom (#eeb5e1 — lavender pink).
pub const SC_LINE_B:     Color32 = Color32::from_rgb(0xee, 0xb5, 0xe1);

pub const BG:            Color32 = Color32::from_rgb(0x12, 0x12, 0x14);
pub const BG_RAISED:     Color32 = Color32::from_rgb(0x20, 0x20, 0x20);
pub const BG_FEEDBACK:   Color32 = Color32::from_rgb(0x14, 0x14, 0x1e);
pub const GRID_LINE:     Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
pub const GRID_TEXT:     Color32 = Color32::from_rgb(0x45, 0x45, 0x45);
pub const TRUE_TIME_LINE:Color32 = Color32::from_rgb(0x80, 0x80, 0x80);
pub const BORDER:        Color32 = Color32::from_rgb(0x00, 0x88, 0x80);
pub const LABEL_DIM:     Color32 = Color32::from_rgb(0x44, 0x88, 0x80);
/// Lit module slot color (Dynamics, selected).
pub const MODULE_COLOR_LIT: Color32 = Color32::from_rgb(0x50, 0xc0, 0xc4);
/// Dim module slot color (Dynamics, unselected).
pub const MODULE_COLOR_DIM: Color32 = Color32::from_rgb(0x20, 0x40, 0x41);
/// Geometry module dot color (teal/green, matches ModuleSpec color_lit).
pub const GEOMETRY_DOT_COLOR: Color32 = Color32::from_rgb(0x50, 0xb4, 0xa0);
/// Modulate module dot color (purple-magenta, matches ModuleSpec color_lit).
pub const MODULATE_DOT_COLOR: Color32 = Color32::from_rgb(180, 100, 200);
/// Circuit module — copper/orange for "analog component" feel.
pub const CIRCUIT_DOT_COLOR: Color32 = Color32::from_rgb(200, 140, 80);
/// Life module — warm green for "biology / fluid life" feel.
pub const LIFE_DOT_COLOR: Color32 = Color32::from_rgb(110, 185, 100);
/// Past module — muted violet for "temporal memory / echo" feel.
pub const PAST_DOT_COLOR: Color32 = Color32::from_rgb(0xa0, 0x80, 0xb0);
/// Kinetics module — warm orange for "force / momentum" feel.
pub const KINETICS_DOT_COLOR: Color32 = Color32::from_rgb(0xc8, 0x80, 0x40);

// ─── Freeze curve colours (4 equidistant, 30°, 120°, 210°, 300°) ─────────────

fn build_freeze_colors() -> ([Color32; 4], [Color32; 4]) {
    let mut lit = [Color32::WHITE; 4];
    let mut dim = [Color32::WHITE; 4];
    for i in 0..4 {
        let h = 30.0 + (i as f32) * 90.0;
        lit[i] = lch_to_srgb(75.0, 50.0, h);
        dim[i] = lch_to_srgb(30.0, 50.0, h);
    }
    (lit, dim)
}

static FREEZE_COLORS: std::sync::OnceLock<([Color32; 4], [Color32; 4])> =
    std::sync::OnceLock::new();
fn freeze_colors() -> &'static ([Color32; 4], [Color32; 4]) {
    FREEZE_COLORS.get_or_init(build_freeze_colors)
}

/// Lit (L=75) colour for freeze curve i.
pub fn freeze_color_lit(i: usize) -> Color32 { freeze_colors().0[i.min(3)] }
/// Dim (L=30) colour for freeze curve i.
pub fn freeze_color_dim(i: usize) -> Color32 { freeze_colors().1[i.min(3)] }

// ─── Phase curve colour (H=270°, purple) ──────────────────────────────────────

static PHASE_COLOR: std::sync::OnceLock<(Color32, Color32)> = std::sync::OnceLock::new();
fn phase_color_inner() -> &'static (Color32, Color32) {
    PHASE_COLOR.get_or_init(|| (lch_to_srgb(75.0, 50.0, 270.0), lch_to_srgb(30.0, 50.0, 270.0)))
}
pub fn phase_color_lit() -> Color32 { phase_color_inner().0 }
pub fn phase_color_dim() -> Color32 { phase_color_inner().1 }

// ─── SC level meter ───────────────────────────────────────────────────────────

pub const SC_METER_HEIGHT_PX: f32 = 4.0;
pub const SC_METER_WIDTH_PX:  f32 = 80.0;
pub const SC_METER_COLOR_LIT: Color32 = Color32::from_rgb(0xe0, 0xc0, 0x30);
pub const SC_METER_COLOR_DIM: Color32 = Color32::from_rgb(0x55, 0x48, 0x10);

// ─── Stroke widths & geometry ─────────────────────────────────────────────────

pub const STROKE_HAIRLINE: f32 = 0.5;
pub const STROKE_THIN:     f32 = 1.0;
pub const STROKE_BORDER:   f32 = 1.0;
pub const STROKE_CURVE:    f32 = 1.0;
pub const STROKE_MEDIUM:   f32 = 1.5;
pub const NODE_RADIUS:     f32 = 5.0;

/// Visual headroom strip above the 0 dB / y_max grid line in the curve area.
/// All db→y mappings shrink the active rect from the top by this many pixels
/// (scaled), so loud bins above unity and dragged-up nodes have somewhere to
/// live without clipping into the top edge. Virtual node range and red
/// off-rect triangles still use the FULL rect so dragging up a node still
/// goes into and beyond the headroom strip with the existing indicator.
/// See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §3.
pub const HEADROOM_PX: f32 = 50.0;

// ─── Font size base values (at 1× scale) ─────────────────────────────────────

/// Grid axis labels (Hz / value markers).
pub const FONT_SIZE_GRID:         f32 = 9.0;
/// Cursor hover tooltip.
pub const FONT_SIZE_HOVER:        f32 = 10.0;
/// Compact button text (FFT/Scale choice buttons, slot-header labels).
pub const FONT_SIZE_BUTTON:       f32 = 10.0;
/// Widget labels (Tilt, Offset, Curv, etc.).
pub const FONT_SIZE_LABEL:        f32 = 9.0;
/// Primary button text (curve selector labels, slot header).
pub const FONT_SIZE_VALUE:        f32 = 11.0;
/// Secondary text (popup tertiary notes, disabled captions).
pub const FONT_SIZE_TINY:         f32 = 8.0;
/// FX matrix column header (top axis) labels.
pub const FONT_SIZE_MATRIX_AXIS:  f32 = 7.5;
/// FX matrix row-label text (left axis, slightly larger than column header).
pub const FONT_SIZE_MATRIX_ROW:   f32 = 8.5;
/// FX matrix cell text.
pub const FONT_SIZE_MATRIX_CELL:  f32 = 8.0;
/// FX matrix T/S virtual-row icon and self-send markers.
pub const FONT_SIZE_MATRIX_VROW:  f32 = 7.0;

// ─── Off-rect node indicator ──────────────────────────────────────────────────

/// Off-rect node indicator (drawn when |node.y| > 1).
pub const NODE_OFFRECT_COLOR:      Color32 = Color32::from_rgb(220, 60, 60); // red
pub const NODE_OFFRECT_SIZE_PX:    f32     = 6.0;
pub const NODE_OFFRECT_OFFSET_PX:  f32     = 3.0; // distance outside the rect edge

// ─── Modulation Ring overlay ──────────────────────────────────────────────────

pub const MOD_RING_RADIUS:     f32     = 16.0;
pub const MOD_RING_DOT_RADIUS: f32     = 4.0;
pub const MOD_RING_LIT:      Color32 = Color32::from_rgb(0xff, 0xc8, 0x40);
pub const MOD_RING_DIM:      Color32 = Color32::from_rgb(0x60, 0x40, 0x18);
pub const MOD_RING_DISABLED: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);

// ─── Scaling helpers ──────────────────────────────────────────────────────────

/// Scale a layout measurement by the UI scale factor.
/// See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §4.
#[inline]
pub fn scaled(base: f32, scale: f32) -> f32 { base * scale }

/// Scale a stroke width; snaps to 2× at scale ≥ 1.75 to avoid blurry sub-pixel rendering.
/// See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §4.
#[inline]
pub fn scaled_stroke(base: f32, scale: f32) -> f32 {
    if scale >= 1.75 { base * 2.0 } else { base * scale }
}

/// Amp-mode indicator dot colours, indexed by `AmpMode as usize`.
/// Linear is transparent (no dot drawn).
pub const AMP_DOT_COLORS: [Color32; 5] = [
    Color32::TRANSPARENT,                         // Linear
    Color32::from_rgb(0xff, 0xa6, 0x3d),          // Vactrol  — warm orange
    Color32::from_rgb(0x6d, 0xc7, 0xff),          // Schmitt  — cool blue
    Color32::from_rgb(0xa3, 0xff, 0x9d),          // Slew     — pale green
    Color32::from_rgb(0xb3, 0x8d, 0xff),          // Stiction — violet
];

pub const AMP_DOT_RADIUS: f32 = 2.5;

// ─── Help-box panel (right of FX matrix) ─────────────────────────────────────

pub const HELP_BOX_WIDTH:        f32     = 240.0;
/// Left margin of the control strip under the curve graph (IN / OUT / MIX row and the rows below).
pub const CONTROL_STRIP_LEFT_PAD: f32 = 5.0;
pub const HELP_BOX_PADDING:      f32     = 8.0;
pub const FONT_SIZE_HELP_HEAD:   f32     = 12.0;
pub const FONT_SIZE_HELP_BODY:   f32     = 10.0;
pub const HELP_BOX_BG:           Color32 = Color32::from_rgb(20, 20, 24);
pub const HELP_BOX_BORDER:       Color32 = Color32::from_rgb(60, 60, 68);
pub const HELP_BOX_BODY:         Color32 = Color32::from_rgb(190, 190, 196);
pub const HELP_BOX_HEAD:         Color32 = Color32::from_rgb(230, 230, 236);

// ─── Partial overlay (UI spec §10.6) ─────────────────────────────────────────
// Sizes are 1x values; scale at the call site with `scaled()` / `scaled_stroke()`.

/// Trail strip height as a fraction of `curve_rect`. UI spec §10.2 / §10.6.
pub const PARTIAL_TRAIL_FRAC:    f32 = 0.22;
/// Trail time span in seconds. UI spec §10.2 / §10.6.
pub const PARTIAL_TRAIL_SPAN_S:  f32 = 2.5;
/// Outline marker radius, px. UI spec §10.1 / §10.6.
pub const PARTIAL_MARKER_RADIUS: f32 = 3.0;
/// Marker outline and trail line stroke width, px. UI spec §10.6.
pub const PARTIAL_LINE_WIDTH:    f32 = 1.0;
/// Overall opacity of overlay strokes (0..1). UI spec §10.3 / §10.6.
pub const PARTIAL_ALPHA:         f32 = 0.55;
/// Coasting dash length, px. UI spec §10.2 / §10.6.
pub const PARTIAL_DASH_ON_PX:    f32 = 4.0;
/// Coasting gap length, px. UI spec §10.2 / §10.6.
pub const PARTIAL_DASH_OFF_PX:   f32 = 3.0;
/// Notes view: note outline marker radius, px. UI spec §10.8 / §10.6.
pub const PARTIAL_NOTE_MARKER_RADIUS: f32 = 5.0;
/// Notes view: filled member-partial dot radius, px. UI spec §10.8 / §10.6.
pub const PARTIAL_MEMBER_DOT_RADIUS: f32 = 1.5;
/// Marker hover radius, px. UI spec §10.4 / §10.6.
pub const PARTIAL_HIT_RADIUS:    f32 = 10.0;
/// Calm filter: cutoff of the derivative low-pass in the 1-euro filter, Hz. UI spec §10.1 / §10.6.
pub const PARTIAL_CALM_DCUTOFF_HZ: f32 = 1.0;
/// Calm filter: 1-euro speed coefficient for log2-frequency (cutoff Hz gained per octave/s).
/// Tuned 8.0: a sweep over 2..12 left jitter RMS flat (1.22-1.24 cents); 8 more than halves
/// the glide lag of a plain one-pole at fc_min with margin (0.070 vs 0.203 oct; 2 fails).
pub const PARTIAL_CALM_BETA_OCT: f32 = 8.0;
/// Calm filter: 1-euro speed coefficient for amplitude (cutoff Hz gained per dB/s).
/// Kept at 0.05: a 20 dB jump gives about 6 Hz extra cutoff, comparable to fc_min (~7.6 Hz
/// at 1/32, 120 BPM). No test constrains it.
pub const PARTIAL_CALM_BETA_DB: f32 = 0.05;
/// Calm evidence weight of a partial at or below the tracker threshold (1.0 at `+PARTIAL_CALM_W_FULL_DB`).
pub const PARTIAL_CALM_W_MIN: f32 = crate::dsp::note_tracker::memory::EVIDENCE_W_MIN;
/// Calm evidence: dB above the tracker threshold at which a partial earns full weight.
pub const PARTIAL_CALM_W_FULL_DB: f32 = crate::dsp::note_tracker::memory::EVIDENCE_W_FULL_DB;
/// Calm filter: hops of `log2(freq)` medianed before the 1-euro glide, so a one-hop octave
/// error never reaches the glide. About 80 ms at 44.1 kHz / FFT 2048 (7 hops of 11.6 ms).
pub const PARTIAL_CALM_MEDIAN_HOPS: usize = 7;
/// Calm take-over: a new id within this many cents of a held marker inherits it.
pub const PARTIAL_CALM_TAKEOVER_CENTS: f32 = 50.0;
/// Notes view: a vanished note fades linearly to nothing over this many seconds (design §5.4).
pub const PARTIAL_NOTE_FADE_S: f32 = 2.0;
/// Notes view: a faded note taken over by a new id relights to full alpha over this many seconds.
pub const PARTIAL_NOTE_RELIGHT_S: f32 = 0.15;
/// Aurora bars (Notes view pitch memory): a semitone's memory strength at or below this draws no bar.
pub const PARTIAL_BAR_S_MIN: f32 = 0.05;
/// Aurora bar half-length at strength 0, as a fraction of the rect height.
pub const PARTIAL_BAR_L0: f32 = 0.05;
/// Aurora bar half-length gained at strength 1, as a fraction of the rect height.
pub const PARTIAL_BAR_L1: f32 = 0.34;
/// Share of an aurora bar's half-width that is its flat, full-opacity core; the rest is the soft
/// gradient down to zero alpha. The half-width itself follows the semitone spacing on screen and
/// the "Bar fill" setting (`bar_half_width`), so it has no pixel constant.
pub const PARTIAL_BAR_CORE_FRAC: f32 = 0.3;
/// Notes view "now" outline: stroke width (1x px) around the name block of a note playing now.
pub const PARTIAL_NOW_OUTLINE_PX: f32 = 2.0;
/// "Now" outline: OKLCH lightness at full strength (brighter than the block, `PARTIAL_NOTE_BLOCK_L`).
pub const PARTIAL_NOW_OUTLINE_L: f32 = 0.85;
/// "Now" outline: OKLCH chroma (the hue is the block's pitch-class hue).
pub const PARTIAL_NOW_OUTLINE_C: f32 = 0.10;
/// Minimum strength in the fast "now" memory for a note to count as playing now (outline).
pub const PARTIAL_NOW_MIN: f32 = 0.15;
/// Aurora bar brightness at strength 0 (1.0 at strength 1).
pub const PARTIAL_BAR_BRIGHT_MIN: f32 = 0.25;
/// Alpha multiplier of everything of a pitch class the hovered chord does not explain: aurora
/// bars, note-line blocks, note outlines and member dots.
pub const PARTIAL_BAR_DIM: f32 = 0.25;
/// Notes view note-name line: height (1x px) of the fixed line at the bottom of the curve area
/// (semitone ticks, `C{oct}` labels, the names of the sounding notes).
pub const PARTIAL_NOTE_LINE_PX: f32 = 28.0;
/// Note-name line: font size (1x px) of the note names and the `C{oct}` labels.
pub const PARTIAL_NOTE_FONT_PX: f32 = 16.0;
/// Notes view chord row: height (1x px) of the row directly under the note-name line (present
/// only with the Harmony layer); the chord label is drawn into it.
pub const PARTIAL_CHORD_ROW_PX: f32 = 14.0;
/// Note-name line: half-width (1x px) of a sounding note's name block.
pub const PARTIAL_NOTE_BLOCK_HALF_PX: f32 = 11.0;
/// Note-name line: length (1x px) of a semitone tick.
pub const PARTIAL_NOTE_TICK_PX: f32 = 3.0;
/// Note-name line: length (1x px) of a C tick (also the height the name blocks and C labels start below).
pub const PARTIAL_NOTE_TICK_C_PX: f32 = 6.0;
/// Note-name line: OKLCH lightness of a name block at full strength (dimmer with less strength).
pub const PARTIAL_NOTE_BLOCK_L: f32 = 0.55;
/// Note-name line: OKLCH chroma of a name block at full strength.
pub const PARTIAL_NOTE_BLOCK_C: f32 = 0.12;
/// Note-name line: colour of the name text inside a block.
pub const PARTIAL_NOTE_BLOCK_TEXT: Color32 = Color32::from_rgb(0xEE, 0xEE, 0xEE);
/// Chord label: OKLCH lightness of the abbreviated quality text under the root block.
pub const PARTIAL_CHORD_TEXT_L: f32 = 0.78;
/// Chord label: OKLCH chroma of the abbreviated quality text.
pub const PARTIAL_CHORD_TEXT_C: f32 = 0.12;
/// Chord label: faint backing drawn behind the label while it is hovered.
pub const PARTIAL_CHORD_BACKING: Color32 = Color32::from_rgba_premultiplied(30, 30, 30, 30);
/// Chord label hover: stroke alpha (0..1) of the dashed outline of a missing chord tone.
pub const PARTIAL_MISSING_ALPHA: f32 = 0.85;
/// Note-name line: a rival neighbouring semitone's name block replaces the one shown last frame
/// only when it is stronger by this relative margin (0.25: 25 % stronger), so near-equal
/// neighbours do not flip the shown name.
pub const PARTIAL_NOTE_NAME_HYSTERESIS: f32 = 0.25;
/// Chord label: width of one glyph as a fraction of the font size, for the label's estimated
/// hit rectangle (the collector has no painter to measure the text with).
pub const PARTIAL_CHORD_GLYPH_W_FRAC: f32 = 0.6;
/// Key readout (Harmony layer): font size (1x px) of the key text at the bottom left of the
/// curve area, directly above the note-name line.
pub const PARTIAL_KEY_TEXT_PX: f32 = 12.0;
/// Key readout: gap (1x px) between the text's left edge and the curve area, and between its
/// bottom edge and the note-name line, and the padding of its backing.
pub const PARTIAL_KEY_PAD_PX: f32 = 4.0;
/// Key readout: faint backing drawn behind the text so it stays legible over bars and curves.
pub const PARTIAL_KEY_BACKING: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 120);
/// Notes view trail: alpha multiplier of the oldest end of the strip (1.0 at the newest end).
pub const PARTIAL_TRAIL_AGE_MIN_ALPHA: f32 = 0.25;
/// OKLCH lightness at the quietest level. UI spec §10.3 / §10.6.
pub const PARTIAL_L_MIN:         f32 = 0.45;
/// OKLCH lightness at the loudest level. UI spec §10.3 / §10.6.
pub const PARTIAL_L_MAX:         f32 = 0.72;
/// OKLCH chroma at the quietest level. UI spec §10.3 / §10.6.
pub const PARTIAL_C_MIN:         f32 = 0.04;
/// OKLCH chroma at the loudest level. UI spec §10.3 / §10.6.
pub const PARTIAL_C_MAX:         f32 = 0.14;
/// Inset of the overlay controls row from `curve_rect`'s top-right corner, px. UI spec §10.5.
pub const PARTIAL_CTRL_MARGIN_PX: f32 = 4.0;
/// Gap between the controls row and the open Tune panel, px. UI spec §10.5.
pub const PARTIAL_CTRL_GAP_PX:    f32 = 2.0;
/// Slider track width in the Tune panel, px. UI spec §10.5.
pub const PARTIAL_TUNE_SLIDER_W:  f32 = 110.0;
