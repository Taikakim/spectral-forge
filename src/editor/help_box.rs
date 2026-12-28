//! Help-box widget rendered right of the FX matrix.
//!
//! Three-tier help precedence:
//! 1. **Per-widget topic** — set transiently by `track_help()` while the user
//!    hovers/drags a parameter. Cleared at the top of every frame.
//! 2. **Per-curve / per-mode help** — derived from the focused slot's
//!    `module_spec().active_layout` for the focused curve.
//! 3. **Module fallback** — static module-level description with curve label.
//!
//! See spec docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §8
//! and docs/superpowers/specs/2026-05-04-past-module-ux-design.md §4.

use std::borrow::Cow;

use nih_plug_egui::egui::{self, FontId, Frame, RichText, Stroke, Ui};

use crate::dsp::modules::{module_spec, CurveLayout, ModuleType};
use crate::editor::theme as th;
use crate::params::SpectralForgeParams;

// ── HelpTopic — context-sensitive help focus ───────────────────────────────

/// A discrete help topic identifying which parameter or graph element the
/// user is currently interacting with. Set by `track_help()` per frame and
/// consumed by `draw()` to populate the help-box body.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HelpTopic {
    // Top bar
    PresetMenu,
    GraphCeil,
    PeakFalloff,
    ResetToDefault,
    HelpToggle,
    FftSize,
    UiScale,

    // Curve area
    CurveTab,
    CurveGraph,
    CurveNode,
    SlotName,

    // Sidechain strip
    ScGain,
    ScChannel,

    // Mode buttons
    ModuleMode,
    PastSortKey,
    ModulateRepel,
    ModulateScPositioned,

    // Master row
    InputGain,
    OutputGain,
    Mix,
    AutoMakeup,
    DeltaMonitor,
    MasterClip,
    MasterClipThreshold,

    // Dynamics panel knobs
    DynAttack,
    DynRelease,
    DynSensitivity,
    DynSuppressionWidth,

    // Per-curve transforms
    Offset,
    Tilt,
    Curvature,

    // Routing matrix
    MatrixCellSend,
    MatrixSlotSelect,
}

/// Map a topic to its help text.
pub fn topic_help_text(topic: HelpTopic) -> &'static str {
    match topic {
        HelpTopic::PresetMenu       => "Presets — load, save, rename, or browse the patch library. Files live in the user preset folder.",
        HelpTopic::GraphCeil        => "Spectrum display ceiling (dB). Sets the top of the visible curve area; only affects the display, not the audio.",
        HelpTopic::PeakFalloff      => "Peak-hold falloff (ms). 0 = no hold; higher values keep peaks visible longer in the spectrum overlay.",
        HelpTopic::ResetToDefault   => "Reset every parameter to its factory default and clear all module state. Cannot be undone.",
        HelpTopic::HelpToggle       => "Show or hide context-sensitive help in this panel.",
        HelpTopic::FftSize          => "FFT size — analysis window length. Larger windows give finer frequency resolution but slower transient response and more latency. Bitwig compensates the latency automatically.",
        HelpTopic::UiScale          => "UI zoom factor — scales the entire window.",

        HelpTopic::CurveTab         => "Click to switch which curve you're editing for this slot. The active curve is what the graph below shows and what the Offset/Tilt/Curv sliders modify.",
        HelpTopic::CurveGraph       => "Drag the dots to shape this curve. The X axis is frequency (log, 20 Hz–Nyquist); the Y axis is the curve's parameter (label shown on the left). Outer dots are shelves, inner dots are bell filters. Right-click a dot to flatten it.",
        HelpTopic::CurveNode        => "Drag this node to change the curve's value at this frequency. Drag past the top/bottom edge to reach the virtual −2..+2 range; a red triangle marks the off-rect direction.",
        HelpTopic::SlotName         => "Click to rename this slot. The name shows up in the routing matrix labels.",

        HelpTopic::ScGain           => "Sidechain input gain (dB) for this slot. −∞ disables the slot's sidechain entirely. Only relevant for SC-aware modules (Dynamics, etc.).",
        HelpTopic::ScChannel        => "Source for this slot's sidechain: Follow uses the host's SC bus; L+R sums; L/R/M/S taps an individual stream.",

        HelpTopic::ModuleMode       => "Module mode — switches between sub-algorithms within this module. Each mode rewires which curves are active and may add extra controls.",
        HelpTopic::PastSortKey      => "DecaySorter sort key — chooses which spectral feature determines bin reordering: by age, by magnitude, by spectral centroid, etc.",
        HelpTopic::ModulateRepel    => "Reverse the gravitational force in Modulate's Gravity mode (push instead of pull).",
        HelpTopic::ModulateScPositioned => "Use sidechain bins to position the gravity well in Modulate's Gravity mode.",

        HelpTopic::InputGain        => "Pre-FX input gain. Applied before any analysis or processing.",
        HelpTopic::OutputGain       => "Post-FX output gain. Applied after the wet/dry mix.",
        HelpTopic::Mix              => "Wet/dry blend. 0% = full dry (true bypass — bit-perfect). 100% = full wet.",
        HelpTopic::AutoMakeup       => "Auto makeup — automatically compensates for level loss from compression/expansion in dynamics-style modules.",
        HelpTopic::DeltaMonitor     => "Delta monitor — output only the difference between dry and wet (what the chain removed). Useful for hearing exactly what the FX is doing.",
        HelpTopic::MasterClip       => "Master soft-clip — final-stage saturation that limits output to a controlled ceiling. Off bypasses the clipper entirely.",
        HelpTopic::MasterClipThreshold => "Master clip threshold (dB). Signal above this magnitude gets soft-saturated; quieter content passes untouched.",

        HelpTopic::DynAttack        => "Dynamics global attack time (ms). Per-curve ATTACK multiplies this value, so this is the baseline at neutral curve gain.",
        HelpTopic::DynRelease       => "Dynamics global release time (ms). Per-curve RELEASE multiplies this value, so this is the baseline at neutral curve gain.",
        HelpTopic::DynSensitivity   => "Dynamics envelope follower sensitivity. Higher values track faster onsets but are more prone to chattering.",
        HelpTopic::DynSuppressionWidth => "Width of the per-bin suppression footprint. Wider = the bin's gain reduction also pulls down its neighbours, smoothing the spectral result.",

        HelpTopic::Offset           => "Offset — shifts the entire curve up or down. v=0 sits at the curve's natural value; v=±1 reaches the curve's display min/max via the calibrated axis_aware_lerp.",
        HelpTopic::Tilt             => "Tilt — frequency-dependent shift pivoted at 1 kHz. Negative tilts the curve down at high frequencies; positive tilts it up. Up to ±4 dB/oct (near-diagonal at v = ±1).",
        HelpTopic::Curvature        => "Curvature — bends the tilt into a smoothstep S-curve, concentrating the change around the 1 kHz pivot. 0 = straight tilt; 1 = full S.",

        HelpTopic::MatrixCellSend   => "Routing matrix cell — send amplitude from this row's slot to this column's slot. 0 = off, 1 = unity. Drag to set; right-click for the amp popup.",
        HelpTopic::MatrixSlotSelect => "Click to focus this slot in the curve editor above. Right-click to assign a different module type.",
    }
}

const HELP_PENDING_KEY:   &str = "spectral_forge::help_pending";
const HELP_PRESENTED_KEY: &str = "spectral_forge::help_presented";

fn pending_id()   -> egui::Id { egui::Id::new(HELP_PENDING_KEY) }
fn presented_id() -> egui::Id { egui::Id::new(HELP_PRESENTED_KEY) }

/// Per-frame help focus claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelpFocus {
    /// Lookup by enum (static head + body via topic_head / topic_help_text).
    Topic(HelpTopic),
    /// Free-form head and body. Owned `String` so the same code path serves
    /// both static literals and per-frame dynamic text (e.g. routing matrix
    /// `Slot 1 -> Slot 9` summaries). When `yellow_prefix` is `Some(word)`
    /// the renderer paints `word` in yellow before `body`.
    Custom { head: String, body: String, yellow_prefix: Option<String> },
}

/// Track that `response` is being hovered/dragged/focused. If so, claim the
/// pending help focus for `topic`. Pending is promoted to presented at the
/// next frame's `promote_focus` call so claims from popups (rendered after
/// the help-box draws) still appear.
pub fn track_help(ui: &egui::Ui, response: &egui::Response, topic: HelpTopic) {
    set_focus_if_active(ui, response, HelpFocus::Topic(topic));
}

/// Track free-form help text for `response`. Accepts anything `Into<String>`
/// so static literals and dynamic `format!(...)` summaries share the path.
pub fn track_help_strings(
    ui: &egui::Ui,
    response: &egui::Response,
    head: impl Into<String>,
    body: impl Into<String>,
) {
    if response.hovered() || response.dragged() || response.has_focus() {
        let focus = HelpFocus::Custom {
            head: head.into(), body: body.into(), yellow_prefix: None,
        };
        ui.ctx().data_mut(|d| d.insert_temp::<Option<HelpFocus>>(pending_id(), Some(focus)));
    }
}

/// Same as `track_help_strings` but renders `prefix` (a single short word)
/// in yellow before `body`. Used for feedback-routing cells in the matrix.
pub fn track_help_strings_yellow(
    ui: &egui::Ui,
    response: &egui::Response,
    head: impl Into<String>,
    body: impl Into<String>,
    prefix: impl Into<String>,
) {
    if response.hovered() || response.dragged() || response.has_focus() {
        let focus = HelpFocus::Custom {
            head: head.into(), body: body.into(),
            yellow_prefix: Some(prefix.into()),
        };
        ui.ctx().data_mut(|d| d.insert_temp::<Option<HelpFocus>>(pending_id(), Some(focus)));
    }
}

fn set_focus_if_active(ui: &egui::Ui, response: &egui::Response, focus: HelpFocus) {
    if response.hovered() || response.dragged() || response.has_focus() {
        ui.ctx().data_mut(|d| d.insert_temp::<Option<HelpFocus>>(pending_id(), Some(focus)));
    }
}

/// Resolve per-curve help for any module/mode/curve triple. Used by widgets
/// that want to preview a curve's help while the user is browsing curve
/// tabs or other module-aware controls.
pub fn curve_help_text(ty: ModuleType, mode_byte: u8, curve_idx: usize) -> &'static str {
    let s = multi_mode_curve_help(ty, mode_byte, curve_idx);
    if !s.is_empty() {
        return s;
    }
    single_mode_curve_help(ty, curve_idx)
}

/// Promote the previous frame's pending focus into the presented slot, then
/// clear pending so this frame's widgets start with an empty claim. Call
/// once at the very top of the editor frame.
///
/// The 1-frame delay lets popups (rendered after `help_box::draw` in the
/// frame order) still update the help-box — their writes from frame N
/// surface in frame N+1's render. Imperceptible at refresh-rate cadence.
pub fn promote_focus(ctx: &egui::Context) {
    let pending = ctx.data(|d| d.get_temp::<Option<HelpFocus>>(pending_id())).flatten();
    ctx.data_mut(|d| {
        d.insert_temp::<Option<HelpFocus>>(presented_id(), pending);
        d.insert_temp::<Option<HelpFocus>>(pending_id(), None);
    });
}

fn current_focus(ctx: &egui::Context) -> Option<HelpFocus> {
    ctx.data(|d| d.get_temp::<Option<HelpFocus>>(presented_id())).flatten()
}

// ── Render ────────────────────────────────────────────────────────────────

/// Render the help-box. The caller positions it in the layout (e.g. right of
/// the matrix). Width is fixed via `th::HELP_BOX_WIDTH`; height grows with
/// content. Renders a blank frame when `params.help_enabled` is false so the
/// layout doesn't collapse.
pub fn draw(ui: &mut Ui, params: &SpectralForgeParams, scale: f32) {
    let editing_slot  = (*params.editing_slot.lock() as usize).min(8);
    let editing_curve = (*params.editing_curve.lock() as usize).min(7);
    let editing_type  = params.slot_module_types.lock()[editing_slot];
    let spec          = module_spec(editing_type);

    let (mode_byte, layout) = active_layout_for_slot(editing_type, params, editing_slot);

    let help_on = params.help_enabled.value();
    let focus   = current_focus(ui.ctx());

    let (head, body, yellow_prefix): (Cow<'static, str>, Cow<'static, str>, Option<String>) = if !help_on {
        (Cow::Borrowed("Help (off)"),
         Cow::Borrowed("Toggle the HELP button in the top bar to bring help back."),
         None)
    } else {
        match focus {
            Some(HelpFocus::Topic(t)) =>
                (Cow::Borrowed(topic_head(t)), Cow::Borrowed(topic_help_text(t)), None),
            Some(HelpFocus::Custom { head, body, yellow_prefix }) =>
                (Cow::Owned(head), Cow::Owned(body), yellow_prefix),
            None => {
                let h = Cow::Borrowed(spec.display_name);
                let b = body_text(layout.as_ref(), mode_byte, editing_type, editing_curve, spec.curve_labels);
                (h, b, None)
            }
        }
    };

    let pad = th::scaled(th::HELP_BOX_PADDING, scale).round() as i8;
    let inner_w = th::scaled(th::HELP_BOX_WIDTH, scale);
    Frame::new()
        .fill(th::HELP_BOX_BG)
        .stroke(Stroke::new(th::scaled_stroke(th::STROKE_BORDER, scale), th::HELP_BOX_BORDER))
        .inner_margin(egui::Margin { left: pad, right: pad, top: pad, bottom: pad })
        .show(ui, |ui| {
            // The parent ui is `horizontal_top` (the matrix area sits beside
            // the help-box), so the Frame's inner ui inherits horizontal
            // layout — labels would render SIDE BY SIDE and the body wraps
            // per-character into the leftover. Wrap everything in a
            // `ui.vertical` so labels stack top-down and word-wrap to the
            // full help-box width.
            ui.vertical(|ui| {
                ui.set_width(inner_w);
                ui.add(
                    egui::Label::new(
                        RichText::new(head.as_ref())
                            .color(th::HELP_BOX_HEAD)
                            .font(FontId::proportional(th::scaled(th::FONT_SIZE_HELP_HEAD, scale))),
                    ).wrap(),
                );
                ui.add_space(4.0);
                // Yellow "Feedback" prefix on its own short row above the body.
                let body_font = FontId::proportional(th::scaled(th::FONT_SIZE_HELP_BODY, scale));
                if let Some(prefix) = yellow_prefix {
                    let yellow = egui::Color32::from_rgb(0xff, 0xc8, 0x40);
                    ui.add(
                        egui::Label::new(
                            RichText::new(prefix.as_str())
                                .color(yellow)
                                .strong()
                                .font(body_font.clone()),
                        ).wrap(),
                    );
                    ui.add_space(2.0);
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(body.as_ref())
                            .color(th::HELP_BOX_BODY)
                            .font(body_font),
                    ).wrap(),
                );
            });
        });
}

/// Short heading shown above the body when a topic is focused.
fn topic_head(topic: HelpTopic) -> &'static str {
    match topic {
        HelpTopic::PresetMenu       => "Presets",
        HelpTopic::GraphCeil        => "Spectrum Ceiling",
        HelpTopic::PeakFalloff      => "Peak Falloff",
        HelpTopic::ResetToDefault   => "Reset to Default",
        HelpTopic::HelpToggle       => "Help",
        HelpTopic::FftSize          => "FFT Size",
        HelpTopic::UiScale          => "UI Scale",

        HelpTopic::CurveTab         => "Curve Selector",
        HelpTopic::CurveGraph       => "Curve Editor",
        HelpTopic::CurveNode        => "Curve Node",
        HelpTopic::SlotName         => "Slot Name",

        HelpTopic::ScGain           => "Sidechain Gain",
        HelpTopic::ScChannel        => "Sidechain Source",

        HelpTopic::ModuleMode       => "Module Mode",
        HelpTopic::PastSortKey      => "DecaySorter Key",
        HelpTopic::ModulateRepel    => "Modulate · Repel",
        HelpTopic::ModulateScPositioned => "Modulate · SC-Pos",

        HelpTopic::InputGain        => "Input Gain",
        HelpTopic::OutputGain       => "Output Gain",
        HelpTopic::Mix              => "Mix",
        HelpTopic::AutoMakeup       => "Auto Makeup",
        HelpTopic::DeltaMonitor     => "Delta Monitor",
        HelpTopic::MasterClip       => "Master Clip",
        HelpTopic::MasterClipThreshold => "Master Clip Threshold",

        HelpTopic::DynAttack        => "Dynamics · Attack",
        HelpTopic::DynRelease       => "Dynamics · Release",
        HelpTopic::DynSensitivity   => "Dynamics · Sensitivity",
        HelpTopic::DynSuppressionWidth => "Dynamics · Width",

        HelpTopic::Offset           => "Curve Offset",
        HelpTopic::Tilt             => "Curve Tilt",
        HelpTopic::Curvature        => "Curve Curvature",

        HelpTopic::MatrixCellSend   => "Matrix Send",
        HelpTopic::MatrixSlotSelect => "Slot",
    }
}

fn active_layout_for_slot(
    ty: ModuleType,
    params: &SpectralForgeParams,
    slot: usize,
) -> (u8, Option<CurveLayout>) {
    let mode_byte: u8 = params.slot_mode_byte(ty, slot);
    (mode_byte, module_spec(ty).active_layout.map(|f| f(mode_byte)))
}

/// Resolve body text per the precedence:
///
/// 1. `layout.help_for(curve_idx)` if curve is in `layout.active` and returns non-empty.
/// 2. `multi_mode_curve_help(ty, mode_byte, curve_idx)` — centralized lookup
///    for multi-mode modules whose `help_for` returns empty.
/// 3. `layout.mode_overview` if Some — covers "curve not in active" cases.
/// 4. Static module-level description (with curve label appended when known).
///
/// Returns `Cow` so the common static-text paths avoid heap alloc.
fn body_text(
    layout_opt: Option<&CurveLayout>,
    mode_byte: u8,
    editing_type: ModuleType,
    editing_curve: usize,
    curve_labels: &'static [&'static str],
) -> Cow<'static, str> {
    if let Some(layout) = layout_opt {
        if layout.active.contains(&(editing_curve as u8)) {
            let s = (layout.help_for)(editing_curve as u8);
            if !s.is_empty() {
                return Cow::Borrowed(s);
            }
            let s2 = multi_mode_curve_help(editing_type, mode_byte, editing_curve);
            if !s2.is_empty() {
                return Cow::Borrowed(s2);
            }
        }
        if let Some(overview) = layout.mode_overview {
            return Cow::Borrowed(overview);
        }
    }
    static_description(editing_type, editing_curve, curve_labels)
}

/// Module-level fallback when no `active_layout` is provided OR when
/// `active_layout` returns no help for the focused curve. First tries a
/// per-curve description from `single_mode_curve_help`; falls back to a
/// short module description with the curve label appended.
fn static_description(
    ty: ModuleType,
    editing_curve: usize,
    curve_labels: &'static [&'static str],
) -> Cow<'static, str> {
    let curve_help = single_mode_curve_help(ty, editing_curve);
    if !curve_help.is_empty() {
        return Cow::Borrowed(curve_help);
    }

    let module_text: &'static str = match ty {
        ModuleType::Past => "Past — read-only access to a rolling buffer of recent spectral history. \
                             Pick a mode in the slot row to choose how the buffer is replayed. \
                             Sidechain: not used.",
        ModuleType::Empty    => "No module assigned to this slot. Empty slots pass-through with no processing — the wet signal stays bit-perfect through this stage.",
        ModuleType::Master   => "Master output — sums every slot routed into row 9 (Master) into the plugin output. The master soft-clipper (top bar CLIP toggle) sits at the very last stage.",
        ModuleType::Dynamics => "Dynamics — per-bin compressor/expander. Each FFT bin has its own threshold, ratio, attack, release, and knee, all driven by curves. Sidechain: yes — sidechain envelope steers detection per-bin.",
        ModuleType::Freeze   => "Freeze — captures a moment of the spectrum and holds it. Per-bin threshold + length determine which bins freeze and for how long; portamento glides into the freeze, resistance shapes the magnitude blend. Sidechain: yes — sidechain magnitude can drive the freeze trigger.",
        ModuleType::PhaseSmear => "Phase Smear — randomizes per-bin phase to dissolve transients and turn percussive material into smear. Sidechain: yes — sidechain steers the amount per-bin.",
        ModuleType::Contrast   => "Spectral Contrast — sharpens spectral peaks and deepens valleys via a per-bin upward expander/downward compressor. Sidechain: no.",
        ModuleType::Gain       => "Gain — per-bin spectral gain shaping. The Add/Subtract/Pull/Match selector below changes how the GAIN curve is applied. Sidechain: yes (Pull/Match modes).",
        ModuleType::MidSide    => "Mid/Side — per-bin mid/side balance, M/S expansion, phase decorrelation, transient steering, and stereo pan. Sidechain: no.",
        ModuleType::TransientSustainedSplit    => "T/S Split — splits the slot's input into transient and sustained streams that feed virtual rows in the routing matrix (slot N + 'T'/'S'). Sidechain: no.",
        ModuleType::Harmonic   => "Harmonic — retired placeholder, no longer in the module menu. Passes audio through unchanged; kept only so older projects load. Use Harmony for harmonic effects.",
        _ => module_spec(ty).display_name,
    };
    if let Some(label) = curve_labels.get(editing_curve) {
        if !label.is_empty() {
            return Cow::Owned(format!("{}\n\nCurve: {}", module_text, label));
        }
    }
    Cow::Borrowed(module_text)
}

/// Per-curve help for multi-mode modules whose `help_for` is the empty
/// stub. Mode discriminants follow each module's enum order. Returns "" if
/// no entry — caller falls back to `mode_overview`.
fn multi_mode_curve_help(ty: ModuleType, mode: u8, curve_idx: usize) -> &'static str {
    match (ty, mode, curve_idx) {
        // ── Modulate (SC: yes — RM/FM, DiodeRM, Ground Loop, Gravity read sidechain) ──
        // 0=PhasePhaser  curves: AMOUNT(0), RATE(2), THRESH(3), AMPGATE(4), MIX(5)
        (ModuleType::Modulate, 0, 0) => "Phase Phaser · Phase Depth — how far the LFO swings each bin's phase. 100 % = ±45°, 200 % = ±90°; 0 = no rotation.",
        (ModuleType::Modulate, 0, 2) => "Phase Phaser · LFO Rate — speed of the per-bin phase LFO, in Hz: 100 % = 0.5 Hz, 200 % = 1 Hz, 0 holds the phases still. Sets how quickly the phase comb sweeps.",
        (ModuleType::Modulate, 0, 3) => "Phase Phaser · Threshold — gate level, about -54 dBFS at 100 %. With Gate Depth up, bins quieter than this are rotated less; louder bins take the full rotation.",
        (ModuleType::Modulate, 0, 4) => "Phase Phaser · Gate Depth — scales the rotation of every bin (100 % = full) and makes bins under Threshold rotate in proportion to their level. 0 = gate off: every bin rotates fully.",
        (ModuleType::Modulate, 0, 5) => "Phase Phaser · Mix — blend of the rotated and the original bin. Partial mixes comb the spectrum, as a phaser does; 100 % is a pure phase rotation.",
        // 1=BinSwapper  curves: AMOUNT(0), REACH(1), THRESH(3), MIX(5)
        (ModuleType::Modulate, 1, 0) => "Bin Swapper · Swap Amount — fraction of bin energy displaced to its REACH-offset partner. 0 = no swap, 1 = full swap.",
        (ModuleType::Modulate, 1, 1) => "Bin Swapper · Swap Reach — how far up the partner bin is: about 117 Hz at 100 %, the same at every FFT size. Small = neighbour swap; large = drag energy across the spectrum.",
        (ModuleType::Modulate, 1, 3) => "Bin Swapper · Threshold — gate. A swap happens when the bin or its partner is above this level (100 % is about -74 dBFS).",
        (ModuleType::Modulate, 1, 5) => "Bin Swapper · Mix — wet/dry between swapped and original.",
        // 2=RmFmMatrix  curves: AMOUNT(0), REACH(1), THRESH(3), MIX(5)  — sidechain-driven
        (ModuleType::Modulate, 2, 0) => "RM/FM Matrix · RM/FM Blend — 0 = ring-mod (bins weighted by the sidechain), 100 % = FM (bins frequency-shifted by the sidechain). SC-required: feed a carrier into this slot's sidechain.",
        (ModuleType::Modulate, 2, 1) => "RM/FM Matrix · Mod Depth — scales both paths: RM weights a bin by depth × the sidechain's level relative to its peak (max 2×); FM shifts it up to 2 Hz × depth where the sidechain peaks.",
        (ModuleType::Modulate, 2, 3) => "RM/FM Matrix · Threshold — sidechain bins below 5 % × Threshold of the sidechain's peak leave the signal alone; only the carrier's loud parts modulate.",
        (ModuleType::Modulate, 2, 5) => "RM/FM Matrix · Mix — wet/dry between modulated and dry signal.",
        // 3=DiodeRm  curves: AMOUNT(0), REACH(1), THRESH(3), MIX(5)  — sidechain-driven
        (ModuleType::Modulate, 3, 0) => "Diode RM · Ring Depth — signal weight where the carrier is present: 100 % = unity at the carrier's loud bins, 200 % = +6 dB. Bins without carrier are carved away. SC-required.",
        (ModuleType::Modulate, 3, 1) => "Diode RM · Carrier Leak — carrier bleeding through bins quieter than the diode's closure level; 100 % = the signal's RMS level where the sidechain peaks. 0 = clean ring mod.",
        (ModuleType::Modulate, 3, 3) => "Diode RM · Threshold — diode closure: 100 % = 2× the signal's RMS bin level. Louder bins are ring-modulated; quieter ones let the carrier leak.",
        (ModuleType::Modulate, 3, 5) => "Diode RM · Mix — wet/dry between modulated and dry.",
        // 4=GroundLoop  curves: AMOUNT(0), REACH(1), RATE(2), THRESH(3), MIX(5)
        (ModuleType::Modulate, 4, 0) => "Ground Loop · Hum Level — the hum's fundamental relative to the programme's level: 100 % = about -10 dB, 200 % = -4 dB. It follows the programme; silence stays silent.",
        (ModuleType::Modulate, 4, 1) => "Ground Loop · Hum Harmonics — how many harmonics of the hum are added: 0 = the fundamental only, 100 % = 3, 200 % = 5, each at 1/h of the level.",
        (ModuleType::Modulate, 4, 2) => "Ground Loop · Mains Freq — below 100 % the hum is 50 Hz, from 100 % up it is 60 Hz.",
        (ModuleType::Modulate, 4, 3) => "Ground Loop · Threshold — sag gate. At 100 % the hum fades out below a programme level of -50 dBFS; lower values open the gate for quieter passages.",
        (ModuleType::Modulate, 4, 5) => "Ground Loop · Mix — how much of the hum is added, per hum bin. 0 = no hum.",
        // 5=GravityPhaser  curves: AMOUNT(0), REACH(1), THRESH(3), AMPGATE(4), MIX(5) — SC-positioned with the toggle below
        (ModuleType::Modulate, 5, 0) => "Gravity Phaser · Pull Strength — phase momentum the pull builds on each bin. 100 % shifts a bin's frequency by about 1 Hz (Repel: down), 200 % by 2 Hz; 0 = no pull.",
        (ModuleType::Modulate, 5, 1) => "Gravity Phaser · Well Width — scales the pull (100 % = 1×, 200 % = 2×). With SC-pos it is the width of each sidechain well: 12 bins per 100 %.",
        (ModuleType::Modulate, 5, 3) => "Gravity Phaser · Threshold — gate level, about -54 dBFS at 100 %. With Gate Depth up, bins quieter than this are pulled less.",
        (ModuleType::Modulate, 5, 4) => "Gravity Phaser · Gate Depth — scales the pull of every bin (100 % = full) and makes bins under Threshold get pulled in proportion to their level. 0 = gate off: all pulled fully. Repel reverses it.",
        (ModuleType::Modulate, 5, 5) => "Gravity Phaser · Mix — blend of the pulled and the original bin (complex blend).",
        // 6=PllTear  curves: AMOUNT(0), REACH(1), RATE(2), THRESH(3), MIX(5)
        (ModuleType::Modulate, 6, 0) => "PLL Tear · Tear Amount — size of the random phase kick a bin that lost lock gets: 100 % = up to ±90°, 200 % = ±180°. 0 = no tear.",
        (ModuleType::Modulate, 6, 1) => "PLL Tear · Coupling — how much of the spectrum runs a PLL: 0 = the lower half, 100 % = all of it (the lowest bins never run one).",
        (ModuleType::Modulate, 6, 2) => "PLL Tear · Loop Speed — PLL loop bandwidth. Slow loops lock tightly; fast loops are jittery and tear more readily.",
        (ModuleType::Modulate, 6, 3) => "PLL Tear · Threshold — phase error a bin may reach before it tears: 100 % = 90°, 200 % = 180°, 10 % = 9°. Lower = tears sooner.",
        (ModuleType::Modulate, 6, 5) => "PLL Tear · Mix — blend of the torn and the original bin (complex blend).",
        // 7=FmNetwork  curves: AMOUNT(0), REACH(1), AMPGATE-as-COEFFICIENT(4), MIX(5)
        (ModuleType::Modulate, 7, 0) => "FM Network · FM Index — level of the sidebands each partial pair emits: 100 % = a quarter of the carrier × the modulator's relative level, 200 % = half. Scaled by AM Depth.",
        (ModuleType::Modulate, 7, 1) => "FM Network · Threshold — partial detection level: 100 % = 20 dB below the loudest bin; lower finds more partials (the 16 loudest are used).",
        (ModuleType::Modulate, 7, 4) => "FM Network · AM Depth — how far a partial's level is swung by its modulator (the next louder partial), up to ± its relative level at 100 %. Scales the sidebands too; 0 = no modulation.",
        (ModuleType::Modulate, 7, 5) => "FM Network · Mix — wet/dry between modulated and original.",

        // ── Kinetics (SC: yes — Gravity Well and Inertial Mass read sidechain) ──
        // 0=Hooke  curves: STRENGTH(0), REACH(2), DAMPING(3), MIX(4)
        (ModuleType::Kinetics, 0, 0) => "Hooke · Stiffness — how far each bin is pulled toward the average of its neighbours. 100 % closes about half the gap (peaks soften, gaps fill); 0 leaves the spectrum alone.",
        (ModuleType::Kinetics, 0, 1) => "Hooke · Mass — per-bin mass of the spring system. Heavier bins respond more slowly and ring longer.",
        (ModuleType::Kinetics, 0, 2) => "Hooke · Harmonic Reach — sympathetic springs to a bin's harmonic multiples. 0 = neighbour-only; 100 % = 4 harmonics, which pull bins toward the partials above them.",
        (ModuleType::Kinetics, 0, 3) => "Hooke · Damping — friction on the spring system. Low = oscillates forever; high = quick settling.",
        (ModuleType::Kinetics, 0, 4) => "Hooke · Mix — wet/dry of the spring-coupled vs raw spectrum.",
        // 1=GravityWell  curves: STRENGTH(0), MASS(1), REACH(2), DAMPING(3), MIX(4)  SC option
        (ModuleType::Kinetics, 1, 0) => "Gravity Well · Pull Strength — how hard bins are pulled into the wells. 100 % can double a well's centre; total energy is held. Wells: peaks drawn above 100 %, else the loudest input peaks.",
        (ModuleType::Kinetics, 1, 1) => "Gravity Well · Mass — per-bin mass. Heavier bins resist being pulled; lighter ones snap into the well faster.",
        (ModuleType::Kinetics, 1, 2) => "Gravity Well · Well Width — well width in bins. Wide wells pull a chord into a single tone; narrow wells pick a single peak.",
        (ModuleType::Kinetics, 1, 3) => "Gravity Well · Damping — friction on infall. Low = bins overshoot and oscillate; high = bins settle into the well.",
        (ModuleType::Kinetics, 1, 4) => "Gravity Well · Mix — wet/dry between the gravitationally-bent spectrum and the original.",
        // 2=InertialMass  curves: MASS(1), MIX(4) — writes physics.mass; sidechain steers (with mass-source popup)
        (ModuleType::Kinetics, 2, 1) => "Inertial Mass · Mass — per-bin inertia. Heavier bins rise and fall slowly (100 % = 80 ms smoothing); the mass also goes to BinPhysics for later slots. Source in the popup (Static / Sidechain).",
        (ModuleType::Kinetics, 2, 4) => "Inertial Mass · Mix — wet/dry between the inertia-smoothed and the raw magnitudes; also scales the mass written to BinPhysics.",
        // 3=OrbitalPhase  curves: STRENGTH(0), MIX(4)
        (ModuleType::Kinetics, 3, 0) => "Orbital Phase · Rotation — angle the bins around spectral peaks are turned. 100 % = 1.2 rad beside the strongest peak, falling as 1/distance²; the two sides turn opposite ways.",
        (ModuleType::Kinetics, 3, 4) => "Orbital Phase · Mix — wet/dry of the orbital-rotated vs original phase.",
        // 4=Ferromagnetism  curves: STRENGTH(0), REACH(2), DAMPING(3), MIX(4)
        (ModuleType::Kinetics, 4, 0) => "Ferromagnetism · Align Strength — how far bins near a spectral peak are pulled toward that peak's phase. 100 % at 100 % Damping moves the closest bins about 28 % of the way.",
        (ModuleType::Kinetics, 4, 2) => "Ferromagnetism · Width — alignment-window radius around each peak. Wider = more bins phase-lock to the peak.",
        (ModuleType::Kinetics, 4, 3) => "Ferromagnetism · Damping — phase resistance. Low = neighbours snap; high = neighbours drift slowly.",
        (ModuleType::Kinetics, 4, 4) => "Ferromagnetism · Mix — wet/dry of aligned vs raw phase.",
        // 5=ThermalExpansion  curves: STRENGTH(0), DAMPING(3), MIX(4)
        (ModuleType::Kinetics, 5, 0) => "Thermal Expansion · Heating — how fast loud bins heat up. Heat detunes a bin: the loudest partial of a default slot settles about 1 Hz off pitch. 0 = no heating.",
        (ModuleType::Kinetics, 5, 3) => "Thermal Expansion · Cooling — cooling rate. Low = heat lingers and bins stay detuned; high = quick cool-down.",
        (ModuleType::Kinetics, 5, 4) => "Thermal Expansion · Mix — wet/dry of the heat-driven detune vs original.",
        // 6=TuningFork  curves: STRENGTH(0), REACH(2), MIX(4)
        (ModuleType::Kinetics, 6, 0) => "Tuning Fork · Resonance — depth of the sympathetic phase wobble around the loudest peaks (the forks). 100 % swings the nearest bins about 0.8 rad; 0 switches the forks off.",
        (ModuleType::Kinetics, 6, 2) => "Tuning Fork · Width — radius around the fork peak that picks up sympathetic resonance.",
        (ModuleType::Kinetics, 6, 4) => "Tuning Fork · Mix — wet/dry of the resonance-driven vs original.",
        // 7=Diamagnet  curves: STRENGTH(0), REACH(2), DAMPING(3), MIX(4)
        (ModuleType::Kinetics, 7, 0) => "Diamagnet · Carve Depth — share of each spectral peak pushed out to its neighbours. 100 % moves 60 % of a peak's magnitude; 0 leaves it alone. Total magnitude is conserved.",
        (ModuleType::Kinetics, 7, 2) => "Diamagnet · Reach — redistribution radius. Wider = energy spreads into more neighbour bins.",
        (ModuleType::Kinetics, 7, 4) => "Diamagnet · Mix — wet/dry of the diamagnetic vs original spectrum.",

        // ── Harmony (SC: only when Chordification's Pitch source is Sidechain notes) ──
        // 0=Chordification  active = [0=AMOUNT, 1=THRESHOLD, 3=SPREAD, 5=MIX]
        (ModuleType::Harmony, 0, 0) => "Chordification · Pull Strength — pull strength toward the chord (set by Pitch source in the mode popup). 0 = no snap, 1 = full pitch-class quantize.",
        (ModuleType::Harmony, 0, 1) => "Chordification · Threshold — minimum level for a bin (By bin) or a note (By note) to be moved. Higher = only louder material is snapped.",
        (ModuleType::Harmony, 0, 3) => "Chordification · Snap Depth — how far toward the chord tone a bin or note moves, multiplied with Pull Strength. 100% with Pull Strength 100% lands on the chord tone.",
        (ModuleType::Harmony, 0, 5) => "Chordification · Mix — wet/dry of chordified spectrum vs original.",
        // 1=Undertone  active = [0=AMOUNT, 1=THRESHOLD, 3=SPREAD, 4=COEFFICIENT, 5=MIX]
        (ModuleType::Harmony, 1, 0) => "Undertone · Sub Level — depth of generated sub-octave partials below detected peaks.",
        (ModuleType::Harmony, 1, 1) => "Undertone · Threshold — peak detection level for which bins seed sub-partials.",
        (ModuleType::Harmony, 1, 3) => "Undertone · Sub Decay — sub-partial decay rate. Slow decay gives a fatter, more sustained sub-octave.",
        (ModuleType::Harmony, 1, 4) => "Undertone · Hum Freq — selects hum frequency weighting (off / 50 / 60 / 120 Hz) blended with the sub-octave generation.",
        (ModuleType::Harmony, 1, 5) => "Undertone · Mix — wet/dry of sub-rich vs original.",
        // 2=Companding  active = [0=AMOUNT, 4=COEFFICIENT, 5=MIX]
        (ModuleType::Harmony, 2, 0) => "Companding · Depth — per-bin gate strength on harmonic-overtone bins relative to fundamentals (uses ctx.harmonic_groups).",
        (ModuleType::Harmony, 2, 4) => "Companding · Overtone Cut — how far overtones are pulled down (fundamentals get 40 % of it). 0 % = untouched, 100 % = overtones -8 dB, 200 % = -16 dB.",
        (ModuleType::Harmony, 2, 5) => "Companding · Mix — wet/dry.",
        // 3=FormantRotation  active = [0=AMOUNT, 4=COEFFICIENT, 5=MIX]
        (ModuleType::Harmony, 3, 0) => "Formant Rotation · Depth — overall depth of harmonic shift while preserving the spectral envelope (formants).",
        (ModuleType::Harmony, 3, 4) => "Formant Rotation · Shift Ratio — harmonic shift, formants stay put. 0 % = 0.5×, 75 % = no shift, 100 % = major third up (1.26×), 200 % = 2.0×.",
        (ModuleType::Harmony, 3, 5) => "Formant Rotation · Mix — wet/dry.",
        // 4=Lifter  active = [0=AMOUNT, 3=SPREAD, 4=COEFFICIENT, 5=MIX]
        (ModuleType::Harmony, 4, 0) => "Lifter · Depth — overall blend depth of cepstrum-shaped vs original.",
        (ModuleType::Harmony, 4, 3) => "Lifter · Envelope Gain — scales the cepstrum's envelope (formant) region. 0 % flattens the envelope, 75 % = unchanged, 100 % (default) exaggerates it by 40 %.",
        (ModuleType::Harmony, 4, 4) => "Lifter · Pitch Gain — scales the cepstrum's pitch (fine-structure) region. 0 % smooths the harmonics away, 75 % = unchanged, 100 % exaggerates them by 40 %, 200 % by 80 %.",
        (ModuleType::Harmony, 4, 5) => "Lifter · Mix — wet/dry.",
        // 5=Inharmonic  active = [0=AMOUNT, 1=THRESHOLD, 4=COEFFICIENT, 5=MIX]
        (ModuleType::Harmony, 5, 0) => "Inharmonic · Depth — strength of partial detuning toward the chosen frequency grid.",
        (ModuleType::Harmony, 5, 1) => "Inharmonic · Threshold — partial-detection floor.",
        (ModuleType::Harmony, 5, 4) => "Inharmonic · Inharmonicity — selects the inharmonicity model (Stiffness / Bessel / Prime) and its strength parameter.",
        (ModuleType::Harmony, 5, 5) => "Inharmonic · Mix — wet/dry.",
        // 6=HarmonicGenerator  active = [0=AMOUNT, 1=THRESHOLD, 3=SPREAD, 4=COEFFICIENT, 5=MIX]
        (ModuleType::Harmony, 6, 0) => "Harmonic Generator · Harmonic Level — per-partial amplitude scaling on synthesised harmonics.",
        (ModuleType::Harmony, 6, 1) => "Harmonic Generator · Threshold — fundamental-detection magnitude floor.",
        (ModuleType::Harmony, 6, 3) => "Harmonic Generator · Harmonic Decay — partial decay; controls how loud each subsequent harmonic is relative to the fundamental.",
        (ModuleType::Harmony, 6, 4) => "Harmonic Generator · Harmonic Count — number of harmonics to synthesise.",
        (ModuleType::Harmony, 6, 5) => "Harmonic Generator · Mix — wet/dry of synthesised harmonics added to the spectrum.",
        // 7=Shuffler  active = [0=AMOUNT, 1=THRESHOLD, 3=SPREAD, 5=MIX]
        (ModuleType::Harmony, 7, 0) => "Shuffler · Swap Chance — fraction of bins randomly swapped per hop.",
        (ModuleType::Harmony, 7, 1) => "Shuffler · Threshold — gate. Quiet bins pass through; only loud bins are swap candidates.",
        (ModuleType::Harmony, 7, 3) => "Shuffler · Swap Reach — maximum swap reach. Small = neighbour swaps (chorus-like); large = wholesale spectral scramble.",
        (ModuleType::Harmony, 7, 5) => "Shuffler · Mix — wet/dry of shuffled vs original.",

        // ── Life (SC: no) ──
        // 0=Viscosity  active = [0=AMOUNT, 4=MIX]
        (ModuleType::Life, 0, 0) => "Viscosity · Diffusion — diffusion coefficient. Higher = more spectral smoothing (energy bleeds across adjacent bins like fluid resistance).",
        (ModuleType::Life, 0, 4) => "Viscosity · Mix — wet/dry.",
        // 1=SurfaceTension  active = [0=AMOUNT, 1=THRESHOLD, 3=REACH, 4=MIX]
        (ModuleType::Life, 1, 0) => "Surface Tension · Pull Strength — how much of a weaker neighbour a peak takes per hop. 100 % = 30 % of the adjacent bin (less further out), 200 % = 50 %. Needs a peak above Threshold.",
        (ModuleType::Life, 1, 1) => "Surface Tension · Threshold — peak detection floor. Only bins above this can pull from neighbours.",
        (ModuleType::Life, 1, 3) => "Surface Tension · Reach — pull radius in bins. Larger = peaks consume more of the surrounding spectrum.",
        (ModuleType::Life, 1, 4) => "Surface Tension · Mix — wet/dry.",
        // 2=Crystallization  active = [0=AMOUNT, 1=THRESHOLD, 2=SPEED, 4=MIX]
        (ModuleType::Life, 2, 0) => "Crystallization · Growth Rate — phase-lock growth rate. Sustained tonal bins accumulate a crystallization envelope; AMOUNT scales how fast it builds.",
        (ModuleType::Life, 2, 1) => "Crystallization · Threshold — magnitude floor for which bins crystallize.",
        (ModuleType::Life, 2, 2) => "Crystallization · Melt Rate — LP decay rate of the crystallization envelope. Low = crystals persist; high = they melt quickly.",
        (ModuleType::Life, 2, 4) => "Crystallization · Mix — wet/dry of crystallized vs original phase.",
        // 3=Archimedes  active = [0=AMOUNT, 1=THRESHOLD, 4=MIX]
        (ModuleType::Life, 3, 0) => "Archimedes · Duck Depth — how much of the overflow is ducked. 100 % = a signal 8 dB over Capacity loses 2 dB, 200 % = 4 dB. Gain follows each frame.",
        (ModuleType::Life, 3, 1) => "Archimedes · Capacity — overall level (RMS) where ducking starts. 100 % = -32 dBFS RMS; 200 % = -26. Under it nothing is ducked.",
        (ModuleType::Life, 3, 4) => "Archimedes · Mix — wet/dry of ducked vs raw.",
        // 4=NonNewtonian  active = [0=AMOUNT, 1=THRESHOLD, 4=MIX]
        (ModuleType::Life, 4, 0) => "Non-Newtonian · Limit Depth — how hard fast-changing bins are turned down. 100 % = a bin changing 10 % of its size per hop faster than the Rate Limit loses about a third of its level. Slow bins pass.",
        (ModuleType::Life, 4, 1) => "Non-Newtonian · Rate Limit — share of its own size a bin may change per hop before it solidifies. 100 % = 10 % per hop. Independent of level and FFT size.",
        (ModuleType::Life, 4, 4) => "Non-Newtonian · Mix — wet/dry.",
        // 5=Stiction  active = [0=AMOUNT, 1=THRESHOLD, 2=SPEED, 4=MIX]
        (ModuleType::Life, 5, 0) => "Stiction · Friction — how much a stuck bin loses. 100 % = half its level (-6 dB), 200 % = silent. Bins that slip (change faster than the Slip Point) pass untouched.",
        (ModuleType::Life, 5, 1) => "Stiction · Slip Point — share of its own size a bin must change per hop to slip free. 100 % = 10 % per hop; steady tones stay stuck, noise and attacks slip.",
        (ModuleType::Life, 5, 2) => "Stiction · Decay — decay rate for held-static bins. Slow speeds let bins ring out; fast pulls them to silence.",
        (ModuleType::Life, 5, 4) => "Stiction · Mix — wet/dry.",
        // 6=Yield  active = [0=AMOUNT, 1=THRESHOLD, 2=SPEED, 4=MIX]
        (ModuleType::Life, 6, 0) => "Yield · Tear Depth — how much of a torn bin is replaced by a clamped, phase-scrambled copy. 100 % = 30 % of it, 200 % = 60 %. Bins under Tear Point are untouched.",
        (ModuleType::Life, 6, 1) => "Yield · Tear Point — level above which a bin tears. 100 % = 1 reference amplitude (a -40 dBFS sine); loud partials tear first. Torn bins heal at Heal Rate.",
        (ModuleType::Life, 6, 2) => "Yield · Heal Rate — heal rate. Torn bins gradually restore over this time.",
        (ModuleType::Life, 6, 4) => "Yield · Mix — wet/dry.",
        // 7=Capillary  active = [0=AMOUNT, 1=THRESHOLD, 2=SPEED, 3=REACH, 4=MIX]
        (ModuleType::Life, 7, 0) => "Capillary · Wick Strength — share of a sustained bin that wicks upward per hop. 100 % = 25 % moves up to the bin Harmonic Count sets, 200 % = 50 %.",
        (ModuleType::Life, 7, 1) => "Capillary · Threshold — wicking gate. Bins below this don't act as donors.",
        (ModuleType::Life, 7, 2) => "Capillary · Wick Rate — wicking rate. Sets how fast donors drain into receivers.",
        (ModuleType::Life, 7, 3) => "Capillary · Harmonic Count — number of harmonic destinations above each source bin.",
        (ModuleType::Life, 7, 4) => "Capillary · Mix — wet/dry.",
        // 8=Sandpaper  active = [0=AMOUNT, 1=THRESHOLD, 3=REACH, 4=MIX]
        (ModuleType::Life, 8, 0) => "Sandpaper · Grit — phase-friction intensity. Sparks of granular noise emit upward when bins rub against each other.",
        (ModuleType::Life, 8, 1) => "Sandpaper · Threshold — friction floor. Quiet bins don't generate sparks.",
        (ModuleType::Life, 8, 3) => "Sandpaper · Spark Reach — spark spread radius into upper bins.",
        (ModuleType::Life, 8, 4) => "Sandpaper · Mix — wet/dry.",
        // 9=Brownian  active = [0=AMOUNT, 4=MIX]
        (ModuleType::Life, 9, 0) => "Brownian · Temperature — how far each bin's level and phase wander. 100 % = about 2 dB and 0.25 rad of random walk over ~100 ms; upstream heat (Circuit, Kinetics) adds. Silence stays silent.",
        (ModuleType::Life, 9, 4) => "Brownian · Mix — wet/dry.",

        // ── Circuit (SC: no) ── modes in CircuitMode order: BbdBins(0), SpectralSchmitt(1),
        // CrossoverDistortion(2), Vactrol(3), TransformerSaturation(4), PowerSag(5),
        // ComponentDrift(6), PcbCrosstalk(7), SlewDistortion(8), BiasFuzz(9). Checked against the
        // kernels 2026-12-27 (the earlier table had modes 0 and 2 swapped).
        (ModuleType::Circuit, 0, 0) => "BBD Bins · Delay Depth — level of the 4-stage bucket-brigade (delayed, smoothed) magnitude in the output.",
        (ModuleType::Circuit, 0, 1) => "BBD Bins · Dither — chip noise on each stage, as a share of the signal in it (2 % per step at 100 %). Higher = grainier; silence stays silent.",
        (ModuleType::Circuit, 0, 3) => "BBD Bins · Stage Speed — how fast each stage follows the one before. Low = longer, smoother delay; high = tighter.",
        (ModuleType::Circuit, 0, 4) => "BBD Bins · Mix — wet/dry.",
        (ModuleType::Circuit, 1, 0) => "Spectral Schmitt · Latch Depth — how much bins are turned down while unlatched (below the trip points).",
        (ModuleType::Circuit, 1, 1) => "Spectral Schmitt · Threshold — upper trip point. A bin latches on above it and stays on until it falls below the lower point.",
        (ModuleType::Circuit, 1, 3) => "Spectral Schmitt · Hysteresis — gap between the upper and lower trip points. Wider = bins stay latched longer.",
        (ModuleType::Circuit, 1, 4) => "Spectral Schmitt · Mix — wet/dry.",
        (ModuleType::Circuit, 2, 0) => "Crossover Distortion · Deadzone — at 100 %, bins over 24 dB under the running frame level drop out and louder ones lose a little. The level is made up, so loud partials stand forward.",
        (ModuleType::Circuit, 2, 4) => "Crossover Distortion · Mix — wet/dry.",
        (ModuleType::Circuit, 3, 0) => "Vactrol · Drive — how hard each bin's own level charges its opto cell. At 100 %, bins above about -46 dBFS mostly pass; weaker ones dim by up to 14 dB, with the opto lag.",
        (ModuleType::Circuit, 3, 3) => "Vactrol · Release — slow-cap time scale. Longer = more opto-style lag on releases.",
        (ModuleType::Circuit, 3, 4) => "Vactrol · Mix — wet/dry.",
        (ModuleType::Circuit, 4, 0) => "Transformer Saturation · Drive — tanh drive into the Knee. Bins above the knee flatten; the level is made up, so loud partials level out and quiet detail comes forward.",
        (ModuleType::Circuit, 4, 1) => "Transformer Saturation · Knee — level where saturation sets in. 100 % = a -40 dBFS sine bin; louder bins flatten toward it.",
        (ModuleType::Circuit, 4, 2) => "Transformer Saturation · Flux Leak — how much each bin's flux leaks into its neighbours.",
        (ModuleType::Circuit, 4, 3) => "Transformer Saturation · Smoothing — time constant of the magnitude smoother feeding the saturator.",
        (ModuleType::Circuit, 4, 4) => "Transformer Saturation · Mix — wet/dry.",
        (ModuleType::Circuit, 5, 0) => "Power Sag · Sag Depth — how far a frame over the Threshold pulls all bins down: at 100 %, 2.2 dB of sag per 10 dB over. Hot bins sag more.",
        (ModuleType::Circuit, 5, 1) => "Power Sag · Threshold — whole-frame level above which sag builds; 100 % = a -34 dBFS sine's worth. Hot bins (BinPhysics temperature) take more of it.",
        (ModuleType::Circuit, 5, 3) => "Power Sag · Release — recovery time after the load lifts.",
        (ModuleType::Circuit, 5, 4) => "Power Sag · Mix — wet/dry.",
        (ModuleType::Circuit, 6, 0) => "Component Drift · Drift Depth — size of the slow random per-bin gain wander: about ±2 dB at 100 %.",
        (ModuleType::Circuit, 6, 1) => "Component Drift · Threshold — temperature gate; bins hotter than this drift further.",
        (ModuleType::Circuit, 6, 3) => "Component Drift · Drift Time — how slowly the drift moves (0.2 s to 3.4 s). Short = nervous wobble; long = slow detune.",
        (ModuleType::Circuit, 6, 4) => "Component Drift · Mix — wet/dry.",
        (ModuleType::Circuit, 7, 0) => "PCB Crosstalk · Depth — blend of the leaked (spread) magnitude over the raw one.",
        (ModuleType::Circuit, 7, 2) => "PCB Crosstalk · Leak — how much each bin leaks into its neighbours through the 3-tap stencil.",
        (ModuleType::Circuit, 7, 4) => "PCB Crosstalk · Mix — wet/dry.",
        (ModuleType::Circuit, 8, 0) => "Slew Distortion · Limit Depth — how hard the rate limiter holds back fast magnitude changes.",
        (ModuleType::Circuit, 8, 1) => "Slew Distortion · Rate Limit — largest magnitude change per hop that passes untouched.",
        (ModuleType::Circuit, 8, 3) => "Slew Distortion · Scramble — how much the held-back excess scrambles the bin's phase.",
        (ModuleType::Circuit, 8, 4) => "Slew Distortion · Mix — wet/dry.",
        (ModuleType::Circuit, 9, 0) => "Bias Fuzz · Drive — how hard bins are pushed into the Top Rail. The level is made up, so loud partials flatten and quiet detail comes up.",
        (ModuleType::Circuit, 9, 1) => "Bias Fuzz · Top Rail — level of the upper clipping rail. 100 % = a -40 dBFS sine bin; a sustained bin pulls its own rail down a little.",
        (ModuleType::Circuit, 9, 2) => "Bias Fuzz · Bias Bleed — how much bias leaks between neighbouring bins.",
        (ModuleType::Circuit, 9, 3) => "Bias Fuzz · Release — bias envelope time constant. Slow = sustained offset character; fast = jittery.",
        (ModuleType::Circuit, 9, 4) => "Bias Fuzz · Mix — wet/dry.",
        // ── Punch (SC: yes — both modes carve at sidechain peaks/troughs) ──
        // Punch curves: AMOUNT(0), WIDTH(1), FILL_MODE(2), AMP_FILL(3), HEAL(4), MIX(5)
        (ModuleType::Punch, 0, 0) => "Punch · Direct · Carve Depth — cut at sidechain spectral peaks. 100% = 30% off at each peak, fading out over the width; 200% mutes it. Carves room for the sidechain.",
        (ModuleType::Punch, 0, 1) => "Punch · Direct · Width — notch width per peak in bins. Wider = deeper carved valley.",
        (ModuleType::Punch, 0, 2) => "Punch · Direct · Fill Shape — selects the fill kernel for neighbours: 0 = Gaussian, 1 = triangle, 2 = boxcar, etc.",
        (ModuleType::Punch, 0, 3) => "Punch · Direct · Fill Boost — boost depth applied to neighbours of carved bins. Compensates the carved energy by pushing it sideways.",
        (ModuleType::Punch, 0, 4) => "Punch · Direct · Release — recovery time after the SC peak dissolves. Slow heal = ducking that lingers.",
        (ModuleType::Punch, 0, 5) => "Punch · Direct · Mix — wet/dry of carved-and-filled vs original.",
        (ModuleType::Punch, 1, 0) => "Punch · Inverse · Carve Depth — cut at sidechain spectral troughs (where SC is quietest). 100% = a full cut at each trough, fading out over the width.",
        (ModuleType::Punch, 1, 1) => "Punch · Inverse · Width — notch width.",
        (ModuleType::Punch, 1, 2) => "Punch · Inverse · Fill Shape — fill kernel choice.",
        (ModuleType::Punch, 1, 3) => "Punch · Inverse · Fill Boost — neighbour boost depth.",
        (ModuleType::Punch, 1, 4) => "Punch · Inverse · Release — recovery time.",
        (ModuleType::Punch, 1, 5) => "Punch · Inverse · Mix — wet/dry.",

        // ── Rhythm (SC: no — drives entirely from host transport / Sync 1/16) ──
        // Rhythm curves: AMOUNT(0), DIVISION(1), ATTACK_FADE(2), TARGET_PHASE(3), MIX(4)
        (ModuleType::Rhythm, 0, 0) => "Euclidean · Pulses — how many of the steps pulse (read at one bin) and, per bin, how deep the gating is.",
        (ModuleType::Rhythm, 0, 1) => "Euclidean · Steps — number of pulses (k) and steps (n). Maps the curve value to k/n via Bjorklund's algorithm for evenly-distributed pulses.",
        (ModuleType::Rhythm, 0, 2) => "Euclidean · Edge Fade — step-edge ramp time. Fast = clicky gating, slow = smooth tremolo-like pulses.",
        (ModuleType::Rhythm, 0, 4) => "Euclidean · Mix — wet/dry.",
        (ModuleType::Rhythm, 1, 0) => "Arpeggiator · Gate Depth — voice-gate depth. The 8-voice step sequencer gates spectral peaks per step.",
        (ModuleType::Rhythm, 1, 1) => "Arpeggiator · Steps — sequencer step count. Higher = faster arpeggio.",
        (ModuleType::Rhythm, 1, 2) => "Arpeggiator · Edge Fade — gate ramp-up time per step.",
        (ModuleType::Rhythm, 1, 4) => "Arpeggiator · Mix — wet/dry.",
        (ModuleType::Rhythm, 2, 0) => "Phase Reset · Reset Strength — strength of the per-bin phase snap toward TARGET_PHASE at each step boundary.",
        (ModuleType::Rhythm, 2, 1) => "Phase Reset · Steps — step count over the bar.",
        (ModuleType::Rhythm, 2, 2) => "Phase Reset · Edge Fade — edge window. Very small windows give tight, percussive snaps; wider windows smear the reset.",
        (ModuleType::Rhythm, 2, 3) => "Phase Reset · Target Phase — phase target in [-π, +π]. 0 = align all bins to zero phase (maximum impulse-like transient).",
        (ModuleType::Rhythm, 2, 4) => "Phase Reset · Mix — wet/dry.",

        // ── Geometry (SC: no) ──
        // Curves: AMOUNT(0), MODE_CAP(1), DAMP_REL(2), THRESH(3), MIX(4)
        (ModuleType::Geometry, 0, 0) => "Chladni · Settle Force — how much the plate's antinode bins give up. 100% = half their level, moved to the nodal lines. The pattern follows frequency, not FFT size.",
        (ModuleType::Geometry, 0, 1) => "Chladni · Plate Mode — maximum modal mode index. Higher = denser nodal pattern.",
        (ModuleType::Geometry, 0, 2) => "Chladni · Damping — modal damping. Low = sharp resonances; high = blurred pattern.",
        (ModuleType::Geometry, 0, 4) => "Chladni · Mix — wet/dry.",
        (ModuleType::Geometry, 1, 0) => "Helmholtz · Depth — how deeply each of the 8 octave-wide traps notches its band. 100% = 6 dB off at the trap centre; the trapped energy can re-emerge an octave up.",
        (ModuleType::Geometry, 1, 1) => "Helmholtz · Capacity — neck length / cavity volume — sets the resonant frequency.",
        (ModuleType::Geometry, 1, 2) => "Helmholtz · Release — Q-control on the resonator. Low damping = ringing tone; high = subtle bump.",
        (ModuleType::Geometry, 1, 3) => "Helmholtz · Threshold — overflow trigger. Energy above this threshold drives the cavity into resonance.",
        (ModuleType::Geometry, 1, 4) => "Helmholtz · Mix — wet/dry.",

        _ => "",
    }
}

/// Per-curve help for single-mode modules (those without `active_layout`).
/// Returns "" if no entry — caller falls back to the module summary.
fn single_mode_curve_help(ty: ModuleType, curve_idx: usize) -> &'static str {
    match (ty, curve_idx) {
        // Dynamics — 6 curves, all per-bin. SC: yes.
        (ModuleType::Dynamics, 0) => "Dynamics · Threshold — per-bin level above which compression engages. Drawn in dBFS via the calibrated curve display. Sidechain (when patched) feeds the detector instead of the through signal.",
        (ModuleType::Dynamics, 1) => "Dynamics · Ratio — per-bin compression ratio. 1:1 = no compression; 4:1 = strong; 20:1 = brick wall. Negative is an upward-expander direction.",
        (ModuleType::Dynamics, 2) => "Dynamics · Attack — per-bin attack-time multiplier on the global Atk knob (slot row). 1.0 = global value; values up/down scale per bin so high frequencies can react faster than low.",
        (ModuleType::Dynamics, 3) => "Dynamics · Release — per-bin release-time multiplier on the global Rel knob. Same scaling as ATTACK.",
        (ModuleType::Dynamics, 4) => "Dynamics · Knee — soft-knee width in dB. 0 = hard knee; higher widens the smooth transition above THRESHOLD so compression engages gradually.",
        (ModuleType::Dynamics, 5) => "Dynamics · Mix — per-bin wet/dry of compressed vs unprocessed for that bin. 100% = full compressed output.",

        // Freeze — 5 curves. SC: yes.
        (ModuleType::Freeze, 0) => "Freeze · Length — per-bin freeze duration. Longer = the captured moment holds for more hops before releasing back to live audio.",
        (ModuleType::Freeze, 1) => "Freeze · Threshold — a bin louder than this takes a new snapshot once Length has passed; quieter bins keep what they hold. A new slot loads about -60 dBFS.",
        (ModuleType::Freeze, 2) => "Freeze · Portamento — glide time from the live magnitude to the frozen magnitude when a bin enters freeze. Range 0..750 ms (neutral curve gain = 150 ms). 0 ms = instant snap.",
        (ModuleType::Freeze, 3) => "Freeze · Resistance — how strongly the frozen bin resists being overwritten by louder live audio. 0 = a louder transient retriggers the freeze; 1 = the freeze is locked.",
        (ModuleType::Freeze, 4) => "Freeze · Mix — per-bin wet/dry between the frozen and live signal.",

        // PhaseSmear — 3 curves. SC: yes.
        (ModuleType::PhaseSmear, 0) => "Phase Smear · Smear Depth — per-bin phase-randomization depth. 0 = unchanged; 1 = full phase scramble (transients turn into smear and pads become diffuse). Sidechain steers the smear strength when patched.",
        (ModuleType::PhaseSmear, 1) => "Phase Smear · Peak Hold — peak-envelope hold time per bin. Smearing follows a peak follower with this hold time so quiet bins are smeared longer than the transient that just rang them.",
        (ModuleType::PhaseSmear, 2) => "Phase Smear · Mix — per-bin wet/dry between smeared and original phase.",

        // Contrast — 6 curves (Dynamics-mirror, 2026-05-08). SC: no.
        (ModuleType::Contrast, 0) => "Contrast · Threshold — per-bin level above which contrast engages (dBFS). Same calibration as Dynamics threshold.",
        (ModuleType::Contrast, 1) => "Contrast · Ratio — per-bin 1..20, loads about 2:1. 1 = none; higher sharpens peaks against the Mode reference. Tilt also lowers the whole hop so it gets no louder.",
        (ModuleType::Contrast, 2) => "Contrast · Attack — per-bin attack-time multiplier on the global Atk knob (Contrast group below).",
        (ModuleType::Contrast, 3) => "Contrast · Release — per-bin release-time multiplier on the global Rel knob.",
        (ModuleType::Contrast, 4) => "Contrast · Knee — soft-knee width in dB (0..48). Smooths the threshold transition.",
        (ModuleType::Contrast, 5) => "Contrast · Mix — per-bin wet/dry of contrast-processed vs original.",

        // Gain — 2 curves; PEAK HOLD only meaningful in Pull/Match. SC: yes for Pull/Match.
        (ModuleType::Gain, 0) => "Gain · Gain — per-bin spectral gain. Add / Subtract / Pull / Match modes (selector below) change how this curve is applied: Add adds to input, Subtract carves, Pull pulls toward the curve over time, Match shapes input to the curve.",
        (ModuleType::Gain, 1) => "Gain · Peak Hold — peak-envelope hold time per bin. Active only in Pull and Match modes; sets how long the peak follower latches before falling back, controlling the speed of the pull/match action.",

        // MidSide — 5 curves. SC: no.
        (ModuleType::MidSide, 0) => "Mid/Side · Balance — per-bin mid/side gain balance. v=0 leaves mid/side untouched; v<0 favours mid (mono-up the bin); v>0 favours side (widen the bin).",
        (ModuleType::MidSide, 1) => "Mid/Side · Expansion — per-bin M/S width expansion. Positive widens the side relative to mid, negative narrows.",
        (ModuleType::MidSide, 2) => "Mid/Side · Decorrelation — per-bin phase decorrelation between L and R. Higher = wider stereo image at that frequency by injecting phase difference between channels.",
        (ModuleType::MidSide, 3) => "Mid/Side · Transient — per-bin transient bias toward mid. Useful for keeping kicks/snares mono while widening the surrounding pads.",
        (ModuleType::MidSide, 4) => "Mid/Side · Pan — per-bin pan offset. v=0 centres; v=±1 pans fully L/R for that bin only.",

        // TsSplit — 2 curves (2026-05-08). SC: no.
        (ModuleType::TransientSustainedSplit, 0) => "T/S Split · Sensitivity — per-bin transient/sustained discriminator sensitivity. Higher = bins are more readily classed as transient. The split feeds two virtual rows in the routing matrix (look for the slot's 'T' and 'S' rows beneath it).",
        (ModuleType::TransientSustainedSplit, 1) => "T/S Split · Smoothness — per-bin envelope-follower time constant. Neutral (1.0) reproduces the historical hardcoded value (~0.98 slow_coeff); higher = slower follower (only sustained changes count as transient); lower = faster follower (more bins read as transient).",

        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn always_help(idx: u8) -> &'static str {
        match idx {
            0 => "curve-0-help",
            2 => "curve-2-help",
            _ => "",
        }
    }

    fn empty_help(_: u8) -> &'static str { "" }

    #[test]
    fn body_text_help_for_wins_when_curve_active_and_non_empty() {
        let layout = CurveLayout {
            active:          &[0, 2, 4],
            label_overrides: &[],
            help_for:        always_help,
            mode_overview:   Some("mode-overview"),
        };
        let body = body_text(Some(&layout), 0u8, ModuleType::Past, 0, &["A", "B", "C", "D", "E"]);
        assert_eq!(body, "curve-0-help");
    }

    #[test]
    fn body_text_falls_through_to_mode_overview_when_curve_not_active() {
        let layout = CurveLayout {
            active:          &[0, 4],          // curve 2 NOT in active
            label_overrides: &[],
            help_for:        always_help,
            mode_overview:   Some("mode-overview"),
        };
        let body = body_text(Some(&layout), 0u8, ModuleType::Past, 2, &["A", "B", "C", "D", "E"]);
        assert_eq!(body, "mode-overview");
    }

    #[test]
    fn body_text_falls_through_to_mode_overview_when_help_empty() {
        let layout = CurveLayout {
            active:          &[0, 1, 2],
            label_overrides: &[],
            help_for:        empty_help,
            mode_overview:   Some("mode-overview"),
        };
        let body = body_text(Some(&layout), 0u8, ModuleType::Past, 1, &["A", "B", "C"]);
        assert_eq!(body, "mode-overview");
    }

    #[test]
    fn body_text_falls_through_to_static_when_no_layout() {
        let body = body_text(None, 0u8, ModuleType::Past, 0, &["Amount", "Time", "Threshold", "Spread", "Mix"]);
        // Past static description starts with "Past —"; curve label appended.
        assert!(body.starts_with("Past —"));
        assert!(body.contains("Curve: Amount"));
    }

    #[test]
    fn topic_help_text_covers_all_variants() {
        // A spot-check that key topics resolve to non-empty strings.
        for t in [
            HelpTopic::FftSize, HelpTopic::Mix, HelpTopic::Offset,
            HelpTopic::Tilt, HelpTopic::Curvature, HelpTopic::CurveGraph,
            HelpTopic::MatrixCellSend, HelpTopic::HelpToggle,
        ] {
            assert!(!topic_help_text(t).is_empty(), "{:?} has empty help text", t);
            assert!(!topic_head(t).is_empty(),     "{:?} has empty head", t);
        }
    }
}

#[cfg(test)]
mod curve_name_tests {
    use super::*;

    /// (module, number of modes). Mode bytes past the last mode fall back to a layout arm and
    /// are not checked here.
    const MULTI_MODE: &[(ModuleType, u8)] = &[
        (ModuleType::Harmony, 8), (ModuleType::Modulate, 8), (ModuleType::Kinetics, 8),
        (ModuleType::Life, 10), (ModuleType::Circuit, 10), (ModuleType::Rhythm, 3),
        (ModuleType::Geometry, 2), (ModuleType::Punch, 2), (ModuleType::Future, 2),
        (ModuleType::Past, 5),
    ];

    /// UI spec §8 "Mode-specific curve names": every visible curve is named for this mode
    /// (max 14 characters) and has help that uses the same name.
    #[test]
    fn every_active_curve_has_a_mode_name_and_matching_help() {
        for &(ty, modes) in MULTI_MODE {
            let layout_fn = module_spec(ty).active_layout.expect("multi-mode module has a layout");
            for mode in 0..modes {
                let layout = layout_fn(mode);
                for &c in layout.active {
                    let name = layout.label_for(c)
                        .unwrap_or_else(|| panic!("{ty:?} mode {mode} curve {c}: no mode name"));
                    assert!(!name.is_empty() && name.chars().count() <= 14,
                        "{ty:?} mode {mode} curve {c}: name {name:?} must be 1..=14 characters");
                    let own = (layout.help_for)(c);
                    let table = multi_mode_curve_help(ty, mode, c as usize);
                    assert!(!own.is_empty() || !table.is_empty(),
                        "{ty:?} mode {mode} curve {c} ({name}): no help text");
                    if own.is_empty() {
                        assert!(table.contains(&format!("· {name} —")),
                            "{ty:?} mode {mode} curve {c}: help {table:?} must name it {name:?}");
                    }
                }
            }
        }
    }
}
