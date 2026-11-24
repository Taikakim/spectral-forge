//! Task 7: overlay colour maths (OKLCH, track-id hue, pitch-class hue).
//! Spec: docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §10.3, §10.6.

use spectral_forge::editor::partial_colors::{
    oklch_to_color32, partial_color, pitch_class_hue, track_id_hue, HueMode,
};
use spectral_forge::editor::theme;

fn rgb(c: nih_plug_egui::egui::Color32) -> [u8; 3] {
    let a = c.to_srgba_unmultiplied();
    [a[0], a[1], a[2]]
}

fn luminance(c: nih_plug_egui::egui::Color32) -> f32 {
    let lin = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    let [r, g, b] = rgb(c);
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn hue_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

#[test]
fn oklch_red() {
    let [r, g, b] = rgb(oklch_to_color32(0.628, 0.2577, 29.23, 1.0));
    assert!((r as i32 - 255).abs() <= 2, "r={r}");
    assert!((g as i32).abs() <= 2, "g={g}");
    assert!((b as i32).abs() <= 2, "b={b}");
}

#[test]
fn oklch_white() {
    for h in [0.0, 123.0, 359.0] {
        let c = oklch_to_color32(1.0, 0.0, h, 1.0);
        assert_eq!(c.to_srgba_unmultiplied(), [255, 255, 255, 255], "hue {h}");
    }
}

#[test]
fn oklch_alpha_is_carried() {
    let c = oklch_to_color32(1.0, 0.0, 0.0, 0.5);
    let a = c.to_srgba_unmultiplied()[3];
    assert!((a as i32 - 128).abs() <= 1, "a={a}");
}

#[test]
fn oklch_nonfinite_does_not_panic() {
    for (l, c, h, a) in [
        (f32::NAN, 0.1, 10.0, 1.0),
        (0.5, f32::INFINITY, 10.0, 1.0),
        (0.5, 0.1, f32::NAN, 1.0),
        (f32::NEG_INFINITY, f32::NAN, f32::INFINITY, f32::NAN),
    ] {
        let _ = oklch_to_color32(l, c, h, a);
    }
}

#[test]
fn pitch_hue_a440() {
    assert!((pitch_class_hue(440.0) - 270.0).abs() < 0.1);
}

#[test]
fn pitch_hue_c() {
    let h = pitch_class_hue(261.626);
    assert!(hue_diff(h, 0.0) < 0.1, "h={h}");
}

#[test]
fn pitch_hue_quarter_tone_above_a() {
    let f = 440.0 * 2f32.powf(50.0 / 1200.0);
    assert!((pitch_class_hue(f) - 285.0).abs() < 0.1);
}

#[test]
fn pitch_hue_octave_invariant_and_in_range() {
    for f in [27.5f32, 55.0, 110.0, 220.0, 440.0, 880.0, 7040.0, 12345.6] {
        let h = pitch_class_hue(f);
        assert!((0.0..360.0).contains(&h), "f={f} h={h}");
    }
    assert!(hue_diff(pitch_class_hue(110.0), pitch_class_hue(3520.0)) < 0.1);
}

#[test]
fn pitch_hue_degenerate_input_is_zero() {
    for f in [0.0, -5.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(pitch_class_hue(f), 0.0, "f={f}");
    }
}

#[test]
fn id_hue_golden() {
    assert!((track_id_hue(0) - 0.0).abs() < 0.01);
    assert!((track_id_hue(1) - 222.49).abs() < 0.01);
    assert!((track_id_hue(2) - 84.98).abs() < 0.01);
}

#[test]
fn id_hue_in_range_for_large_ids() {
    for id in [255u32, 65_535, 1_000_000, u32::MAX] {
        let h = track_id_hue(id);
        assert!(h.is_finite() && (0.0..360.0).contains(&h), "id={id} h={h}");
    }
}

#[test]
fn louder_is_brighter_on_dark_panel() {
    let loud = partial_color(-10.0, -100.0, 0.0, 120.0, 1.0);
    let quiet = partial_color(-50.0, -100.0, 0.0, 120.0, 1.0);
    assert!(luminance(loud) > luminance(quiet));
}

#[test]
fn level_is_clamped_to_display_range() {
    let top = partial_color(0.0, -100.0, 0.0, 200.0, 1.0);
    let above = partial_color(30.0, -100.0, 0.0, 200.0, 1.0);
    let bottom = partial_color(-100.0, -100.0, 0.0, 200.0, 1.0);
    let below = partial_color(-150.0, -100.0, 0.0, 200.0, 1.0);
    assert_eq!(top, above);
    assert_eq!(bottom, below);
    // Degenerate range must not panic or produce NaN-driven garbage.
    let _ = partial_color(-10.0, 0.0, 0.0, 10.0, 1.0);
    let _ = partial_color(f32::NAN, -100.0, 0.0, 10.0, 1.0);
}

#[test]
fn alpha_is_theme_alpha_times_state_alpha() {
    let a = |s: f32| partial_color(-20.0, -100.0, 0.0, 10.0, s).to_srgba_unmultiplied()[3];
    let full = a(1.0) as f32;
    assert!((full - theme::PARTIAL_ALPHA * 255.0).abs() <= 1.0, "full={full}");
    assert!((a(0.5) as f32 - theme::PARTIAL_ALPHA * 127.5).abs() <= 1.0);
    assert_eq!(a(0.0), 0);
    assert_eq!(a(2.0), a(1.0));
    assert_eq!(a(-1.0), 0);
}

#[test]
fn theme_constants_match_spec_10_6() {
    assert_eq!(theme::PARTIAL_TRAIL_FRAC, 0.22);
    assert_eq!(theme::PARTIAL_TRAIL_SPAN_S, 2.5);
    assert_eq!(theme::PARTIAL_MARKER_RADIUS, 3.0);
    assert_eq!(theme::PARTIAL_LINE_WIDTH, 1.0);
    assert_eq!(theme::PARTIAL_ALPHA, 0.55);
    assert_eq!(theme::PARTIAL_DASH_ON_PX, 4.0);
    assert_eq!(theme::PARTIAL_DASH_OFF_PX, 3.0);
    assert_eq!(theme::PARTIAL_HIT_RADIUS, 6.0);
    assert_eq!(theme::PARTIAL_L_MIN, 0.45);
    assert_eq!(theme::PARTIAL_L_MAX, 0.72);
    assert_eq!(theme::PARTIAL_C_MIN, 0.04);
    assert_eq!(theme::PARTIAL_C_MAX, 0.14);
}

#[test]
fn hue_mode_dispatch() {
    assert_eq!(HueMode::TrackId.hue(1, 440.0), track_id_hue(1));
    assert_eq!(HueMode::PitchClass.hue(1, 440.0), pitch_class_hue(440.0));
}
