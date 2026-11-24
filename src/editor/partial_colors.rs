//! Colour maths for the partial overlay (pure functions, no egui painting).
//!
//! Spec: docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §10.3
//! (colour) and §10.6 (theme constants). OKLab matrices are the standard ones
//! from Bjoern Ottosson, <https://bottosson.github.io/posts/oklab/>.

use nih_plug_egui::egui::Color32;

use super::theme;

/// Hue source for overlay colours (UI spec §10.3, "Hue, two modes").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HueMode {
    /// Golden-ratio hue from the track id; neighbouring ids differ strongly.
    #[default]
    TrackId,
    /// Continuous pitch-class hue from the fractional frequency.
    PitchClass,
}

impl HueMode {
    /// Hue in degrees [0, 360) for a partial with this id and frequency.
    pub fn hue(self, id: u32, freq_hz: f32) -> f32 {
        match self {
            HueMode::TrackId => track_id_hue(id),
            HueMode::PitchClass => pitch_class_hue(freq_hz),
        }
    }
}

#[inline]
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
fn gamma_encode(lin: f32) -> f32 {
    let lin = lin.clamp(0.0, 1.0);
    if lin <= 0.003_130_8 { 12.92 * lin } else { 1.055 * lin.powf(1.0 / 2.4) - 0.055 }
}

/// OKLCH to an unmultiplied-alpha `Color32`.
///
/// `l` is OKLab lightness (0..1), `c` chroma, `h_deg` hue in degrees, `alpha`
/// 0..1. Out-of-gamut colours are clipped by clamping linear sRGB to [0, 1]
/// before gamma encoding. Non-finite inputs are replaced by finite defaults
/// (L -> 0, C -> 0, hue -> 0, alpha -> 0); this never panics.
pub fn oklch_to_color32(l: f32, c: f32, h_deg: f32, alpha: f32) -> Color32 {
    let l = finite_or(l, 0.0).clamp(0.0, 1.0);
    let c = finite_or(c, 0.0).max(0.0);
    let h = finite_or(h_deg, 0.0).to_radians();
    let alpha = finite_or(alpha, 0.0).clamp(0.0, 1.0);

    let a = c * h.cos();
    let b = c * h.sin();

    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (lc, mc, sc) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);

    let r = 4.076_741_7 * lc - 3.307_711_6 * mc + 0.230_969_93 * sc;
    let g = -1.268_438 * lc + 2.609_757_4 * mc - 0.341_319_4 * sc;
    let bl = -0.004_196_086 * lc - 0.703_418_6 * mc + 1.707_614_7 * sc;

    let to_u8 = |lin: f32| (gamma_encode(lin) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(
        to_u8(r),
        to_u8(g),
        to_u8(bl),
        (alpha * 255.0).round() as u8,
    )
}

/// Track-id hue in degrees [0, 360): `((id * 0.618034) mod 1) * 360`.
pub fn track_id_hue(id: u32) -> f32 {
    // f64 keeps the fractional part exact enough for any u32 id.
    let frac = (id as f64 * 0.618_034).fract();
    let h = (frac * 360.0) as f32;
    if h >= 360.0 { 0.0 } else { h }
}

/// Pitch-class hue in degrees [0, 360):
/// `360 * ((1200 * log2(f / C)) mod 1200) / 1200`, `C = 440 * 2^(-9/12)` Hz
/// (A4 = 440 Hz). Returns 0.0 for non-positive or non-finite `freq_hz`.
pub fn pitch_class_hue(freq_hz: f32) -> f32 {
    if !(freq_hz.is_finite() && freq_hz > 0.0) {
        return 0.0;
    }
    let c_hz = 440.0_f64 * 2.0_f64.powf(-9.0 / 12.0);
    let cents = 1200.0 * (freq_hz as f64 / c_hz).log2();
    let h = (cents.rem_euclid(1200.0) * 360.0 / 1200.0) as f32;
    if h >= 360.0 { 0.0 } else { h }
}

/// Overlay colour for a partial at `amp_db` (dBFS) on a display spanning
/// `db_min..db_max`. Level `t = clamp((amp_db - db_min) / (db_max - db_min), 0, 1)`
/// drives OKLCH lightness and chroma (loud is brighter and more saturated).
/// Final alpha is `theme::PARTIAL_ALPHA * clamp(state_alpha, 0, 1)`.
/// UI spec §10.3.
pub fn partial_color(
    amp_db: f32,
    db_min: f32,
    db_max: f32,
    hue_deg: f32,
    state_alpha: f32,
) -> Color32 {
    let span = db_max - db_min;
    let t = if span.is_finite() && span > f32::EPSILON {
        finite_or((amp_db - db_min) / span, 0.0).clamp(0.0, 1.0)
    } else if amp_db >= db_max {
        1.0
    } else {
        0.0
    };
    let l = theme::PARTIAL_L_MIN + (theme::PARTIAL_L_MAX - theme::PARTIAL_L_MIN) * t;
    let c = theme::PARTIAL_C_MIN + (theme::PARTIAL_C_MAX - theme::PARTIAL_C_MIN) * t;
    let alpha = theme::PARTIAL_ALPHA * finite_or(state_alpha, 0.0).clamp(0.0, 1.0);
    oklch_to_color32(l, c, hue_deg, alpha)
}
