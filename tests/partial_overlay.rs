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
    assert_eq!(theme::PARTIAL_HIT_RADIUS, 10.0);
    assert_eq!(theme::PARTIAL_L_MIN, 0.45);
    assert_eq!(theme::PARTIAL_L_MAX, 0.72);
    assert_eq!(theme::PARTIAL_C_MIN, 0.04);
    assert_eq!(theme::PARTIAL_C_MAX, 0.14);
    assert_eq!(theme::PARTIAL_CALM_BETA_OCT, 8.0);
    assert_eq!(theme::PARTIAL_CALM_BETA_DB, 0.05);
    assert_eq!(theme::PARTIAL_CALM_DCUTOFF_HZ, 1.0);
    assert_eq!(theme::PARTIAL_CALM_W_MIN, 0.25);
    assert_eq!(theme::PARTIAL_CALM_W_FULL_DB, 20.0);
    assert_eq!(theme::PARTIAL_CALM_TAKEOVER_CENTS, 50.0);
    assert_eq!(theme::PARTIAL_NOTE_MARKER_RADIUS, 5.0);
    assert_eq!(theme::PARTIAL_MEMBER_DOT_RADIUS, 1.5);
}

#[test]
fn hue_mode_dispatch() {
    assert_eq!(HueMode::TrackId.hue(1, 440.0), track_id_hue(1));
    assert_eq!(HueMode::PitchClass.hue(1, 440.0), pitch_class_hue(440.0));
}

// ---- Task 8: trail history, x mapping, hover, hit test ----
// Spec: docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §10.1, §10.2, §10.4.

mod task8 {
    use nih_plug_egui::egui::{pos2, Pos2, Rect};
    use spectral_forge::dsp::partial_tracker::{CompactPartial, OverlayFrame, OverlayItem, PartialState};
    use spectral_forge::editor::partial_overlay::{
        effective_source, format_partial_hover, freq_to_x, hit_test_marker, TrailHistory,
    };
    use spectral_forge::dsp::partial_tracker::OverlaySource;
    use spectral_forge::editor::spectrum_display::bin_x;
    use spectral_forge::params::StereoLink;

    fn frame(hop: u64, sr: f32, fft: u32, ids: &[u32]) -> OverlayFrame {
        let mut f = OverlayFrame::EMPTY;
        f.hop = hop;
        f.sample_rate = sr;
        f.fft_size = fft;
        f.count = ids.len() as u16;
        for (i, &id) in ids.iter().enumerate() {
            f.tracks[i] = CompactPartial {
                id,
                freq_hz: 100.0 * (id + 1) as f32,
                amp_db: -20.0,
                state: PartialState::Active,
            };
        }
        f
    }

    fn rect() -> Rect {
        Rect::from_min_max(pos2(10.0, 20.0), pos2(810.0, 420.0))
    }

    #[test]
    fn trail_clears_on_fft_or_sr_change() {
        let mut t = TrailHistory::new();
        for h in 0..10 {
            t.push(&frame(h, 48_000.0, 2048, &[1, 2]));
        }
        assert_eq!(t.frames_within(2.5).count(), 10);
        t.push(&frame(10, 48_000.0, 4096, &[3]));
        let v: Vec<u64> = t.frames_within(2.5).map(|f| f.hop).collect();
        assert_eq!(v, vec![10]);
        assert_eq!(t.latest().unwrap().fft_size, 4096);
        // Sample-rate change clears too.
        t.push(&frame(11, 48_000.0, 4096, &[3]));
        t.push(&frame(12, 44_100.0, 4096, &[3]));
        let v: Vec<u64> = t.frames_within(2.5).map(|f| f.hop).collect();
        assert_eq!(v, vec![12]);
        // Explicit clear.
        t.clear();
        assert_eq!(t.frames_within(2.5).count(), 0);
        assert!(t.latest().is_none());
    }

    #[test]
    fn trail_span_prunes() {
        let (sr, fft) = (48_000.0f32, 2048u32);
        let hop_s = (fft / 4) as f32 / sr;
        let mut t = TrailHistory::new();
        for h in 0..1000u64 {
            t.push(&frame(h, sr, fft, &[1]));
        }
        let latest = 999u64;
        let within: Vec<u64> = t.frames_within(2.5).map(|f| f.hop).collect();
        assert!(!within.is_empty());
        for &h in &within {
            assert!((latest - h) as f32 * hop_s <= 2.5 + 1e-4, "hop {h} too old");
        }
        // Every hop inside the span is kept (2.5 s = 234.375 hops at 48 kHz / 2048).
        assert_eq!(within.len(), 235);
        assert_eq!(*within.last().unwrap(), latest);
        // Chronological order, oldest first.
        assert!(within.windows(2).all(|w| w[0] + 1 == w[1]));
        // A shorter span keeps fewer.
        assert_eq!(t.frames_within(1.0).count(), (1.0 / hop_s).floor() as usize + 1);
    }

    #[test]
    fn trail_steady_state_does_not_grow() {
        let mut t = TrailHistory::new();
        for h in 0..300u64 {
            t.push(&frame(h, 48_000.0, 2048, &[1]));
        }
        let cap = t.capacity();
        for h in 300..3000u64 {
            t.push(&frame(h, 48_000.0, 2048, &[1]));
        }
        assert_eq!(t.capacity(), cap);
    }

    #[test]
    fn trail_sorts_tracks_by_id() {
        let mut t = TrailHistory::new();
        t.push(&frame(0, 48_000.0, 2048, &[9, 3, 5]));
        let f = t.latest().unwrap();
        let ids: Vec<u32> = f.tracks[..f.count as usize].iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![3, 5, 9]);
    }

    #[test]
    fn freq_to_x_bounds() {
        let r = rect();
        let axis = 24_000.0f32;
        assert_eq!(freq_to_x(10.0, r, axis), None);
        assert_eq!(freq_to_x(25_000.0, r, axis), None);
        assert_eq!(freq_to_x(f32::NAN, r, axis), None);
        let x22 = freq_to_x(22_000.0, r, axis).expect("22 kHz is on the 48 kHz axis");
        let x20 = freq_to_x(20_000.0, r, axis).unwrap();
        assert!(x22 > x20 && x22 <= r.right());
        assert!((freq_to_x(20.0, r, axis).unwrap() - r.left()).abs() < 1e-3);
        // 1 kHz matches bin_x for the same frequency (bin 100 at 48 kHz / 4800).
        let x = freq_to_x(1000.0, r, axis).unwrap();
        let xb = bin_x(100, 48_000.0, 4800, r);
        assert!((x - xb).abs() < 0.5, "x={x} bin_x={xb}");
        // And for an ordinary FFT size, at every bin in range.
        for k in 1..1025usize {
            let f = k as f32 * 48_000.0 / 2048.0;
            if let Some(x) = freq_to_x(f, r, axis) {
                assert!((x - bin_x(k, 48_000.0, 2048, r)).abs() < 0.5, "bin {k}");
            }
        }
        // Below-20 kHz-Nyquist rates use the 20 001 Hz axis, like bin_x.
        let x = freq_to_x(1000.0, r, 20_001.0).unwrap();
        let xb = bin_x(100, 32_000.0, 3200, r);
        assert!((x - xb).abs() < 0.5);
    }

    #[test]
    fn hover_text_format() {
        let p = CompactPartial { id: 17, freq_hz: 440.0, amp_db: -12.0, state: PartialState::Active };
        assert_eq!(format_partial_hover(&p), "440.0 Hz · A4 +0 c · -12.0 dBFS · id 17 · active");
        // Sharps, octave numbering, signed cents, lowercase states.
        let cs = 440.0 * 2f32.powf(-8.0 / 12.0) * 2f32.powf(10.0 / 1200.0); // C#4 +10 c
        let p = CompactPartial { id: 3, freq_hz: cs, amp_db: -3.25, state: PartialState::Coasting };
        let s = format_partial_hover(&p);
        assert!(s.contains("C#4 +10 c"), "{s}");
        assert!(s.ends_with("id 3 · coasting"), "{s}");
        let lo = 261.626 * 2f32.powf(-30.0 / 1200.0); // C4 -30 c
        let p = CompactPartial { id: 1, freq_hz: lo, amp_db: -40.0, state: PartialState::Born };
        let s = format_partial_hover(&p);
        assert!(s.contains("C4 -30 c") && s.ends_with("born"), "{s}");
        let p = CompactPartial { id: 1, freq_hz: 55.0, amp_db: -40.0, state: PartialState::Dying };
        let s = format_partial_hover(&p);
        assert!(s.contains("A1 +0 c") && s.ends_with("dying"), "{s}");
        // No Unicode minus anywhere.
        assert!(!s.contains('\u{2212}'));
    }

    #[test]
    fn hit_test_picks_nearest() {
        let mk = |id: u32| CompactPartial { id, freq_hz: 100.0, amp_db: -10.0, state: PartialState::Active };
        let markers: Vec<(Pos2, CompactPartial)> = vec![
            (pos2(100.0, 100.0), mk(1)),
            (pos2(104.0, 100.0), mk(2)),
            (pos2(200.0, 200.0), mk(3)),
        ];
        assert_eq!(hit_test_marker(pos2(103.0, 100.0), &markers, 6.0).map(|p| p.id), Some(2));
        assert_eq!(hit_test_marker(pos2(101.0, 100.0), &markers, 6.0).map(|p| p.id), Some(1));
        assert_eq!(hit_test_marker(pos2(150.0, 150.0), &markers, 6.0).map(|p| p.id), None);
        assert_eq!(hit_test_marker(pos2(205.9, 200.0), &markers, 6.0).map(|p| p.id), Some(3));
        assert!(hit_test_marker(pos2(0.0, 0.0), &[], 6.0).is_none());
    }

    #[test]
    fn saved_source_falls_back_to_nearest_button() {
        // Stereo SC offers SC L / SC R; Mono offers only SC (= ScL).
        assert_eq!(effective_source(OverlaySource::ScR as u8, 0), OverlaySource::ScL);
        assert_eq!(effective_source(OverlaySource::ScR as u8, 1), OverlaySource::ScR);
        assert_eq!(effective_source(OverlaySource::ScL as u8, 0), OverlaySource::ScL);
        assert_eq!(effective_source(OverlaySource::Main1 as u8, 0), OverlaySource::Main1);
        assert_eq!(effective_source(200, 1), OverlaySource::Main0);
    }

    // ---- Fix round 1: decimation, hop gaps, source + sc_mode filter ----

    use spectral_forge::editor::partial_overlay::{trail_segments, TrailSegment};

    fn segs(t: &TrailHistory, r: Rect, min_dy: f32) -> Vec<TrailSegment> {
        let mut v = Vec::new();
        trail_segments(t, r, -160.0, min_dy, |s| v.push(s));
        v
    }

    fn strip(r: Rect) -> (f32, f32) {
        let h = r.height() * spectral_forge::editor::theme::PARTIAL_TRAIL_FRAC;
        (r.bottom() - h, h)
    }

    #[test]
    fn trail_decimates_to_one_px_rows() {
        // 512-point FFT at 48 kHz: ~938 hops in 2.5 s over an 88 px strip.
        let r = rect();
        let (_, h) = strip(r);
        let mut t = TrailHistory::new();
        for hop in 0..2000u64 {
            t.push(&frame(hop, 48_000.0, 512, &[1, 2, 3]));
        }
        let v = segs(&t, r, 1.0);
        for id in 1..=3u32 {
            let n = v.iter().filter(|s| s.partial.id == id).count();
            assert!(n >= 1 && n as f32 <= h.ceil() + 2.0, "id {id}: {n} segments for {h} px");
            // Every emitted segment except the flushed tail spans at least one pixel.
            let short = v.iter().filter(|s| s.partial.id == id && (s.p0.y - s.p1.y).abs() < 1.0).count();
            assert!(short <= 1, "id {id}: {short} sub-pixel segments");
        }
        // The chain is continuous: it covers the strip from bottom to top.
        let ys: Vec<f32> = v.iter().filter(|s| s.partial.id == 1).flat_map(|s| [s.p0.y, s.p1.y]).collect();
        let (lo, hi) = ys.iter().fold((f32::MAX, f32::MIN), |(a, b), &y| (a.min(y), b.max(y)));
        assert!((hi - lo) > h - 2.0, "covers {lo}..{hi} of {h} px");
        // Without decimation there is one segment per hop pair.
        let full = segs(&t, r, 0.0).iter().filter(|s| s.partial.id == 1).count();
        assert!(full > 900, "{full}");
    }

    /// No segment of `id` crosses the y of frame `hop` (the line is broken there).
    fn no_segment_crosses(v: &[TrailSegment], id: u32, y: f32) -> bool {
        v.iter()
            .filter(|s| s.partial.id == id)
            .all(|s| !(s.p0.y.min(s.p1.y) < y - 1e-3 && s.p0.y.max(s.p1.y) > y + 1e-3))
    }

    /// Number of connected runs of `id` (segments are emitted chronologically per id).
    fn chains(v: &[TrailSegment], id: u32) -> usize {
        let mut n = 0;
        let mut last: Option<Pos2> = None;
        for s in v.iter().filter(|s| s.partial.id == id) {
            if last != Some(s.p0) {
                n += 1;
            }
            last = Some(s.p1);
        }
        n
    }

    fn y_of_hop(r: Rect, latest: u64, hop: u64, sr: f32, fft: u32) -> f32 {
        let (top, h) = strip(r);
        top + ((latest - hop) as f32 * (fft / 4) as f32 / sr) / 2.5 * h
    }

    #[test]
    fn missing_id_in_skipped_frame_breaks_the_line() {
        let r = rect();
        let mut t = TrailHistory::new();
        for hop in 0..1000u64 {
            let ids: &[u32] = if hop == 700 { &[2] } else { &[1, 2] };
            t.push(&frame(hop, 48_000.0, 512, ids));
        }
        let v = segs(&t, r, 1.0);
        let y = y_of_hop(r, 999, 700, 48_000.0, 512);
        assert!(no_segment_crosses(&v, 1, y), "id 1 bridged its gap at hop 700");
        assert_eq!(chains(&v, 1), 2, "id 1 must be two runs");
        assert_eq!(chains(&v, 2), 1, "id 2 is one continuous run");
    }

    #[test]
    fn hop_gap_breaks_every_line() {
        let r = rect();
        let mut t = TrailHistory::new();
        for hop in (0..200u64).chain(203..400) {
            t.push(&frame(hop, 48_000.0, 2048, &[1]));
        }
        let v = segs(&t, r, 0.0);
        let (y_a, y_b) = (y_of_hop(r, 399, 199, 48_000.0, 2048), y_of_hop(r, 399, 203, 48_000.0, 2048));
        assert!(v.iter().all(|s| !(s.p0.y.max(s.p1.y) >= y_a - 1e-3 && s.p0.y.min(s.p1.y) <= y_b + 1e-3)),
            "a segment joins hop 199 to hop 203");
        assert_eq!(chains(&v, 1), 2);
    }

    #[test]
    fn update_keeps_only_frames_for_the_shown_source_and_sc_mode() {
        use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
        use spectral_forge::editor::partial_overlay::{OverlayGui, PartialsOverlaySettings};
        let mut sh = SharedState::new(2048, 48_000.0);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = PartialsOverlaySettings { enabled: true, source: OverlaySource::ScL as u8, sc_mode: 0, ..Default::default() };
        // Stale frame queued before the overlay opened: drained and dropped on open.
        sh.overlay_tx.push(OverlayItem::Partials(frame(0, 48_000.0, 2048, &[9]))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert!(gui.trail.is_empty());
        let hb = h.overlay_heartbeat.load(std::sync::atomic::Ordering::Relaxed);
        assert_eq!(h.overlay_source.load(std::sync::atomic::Ordering::Relaxed), OverlaySource::ScL as u8);

        let mk = |hop: u64, src: OverlaySource, sc: u8| {
            let mut f = frame(hop, 48_000.0, 2048, &[1]);
            f.source = src as u8;
            f.sc_mode = sc;
            f
        };
        for f in [
            mk(1, OverlaySource::ScL, 0),   // keep
            mk(2, OverlaySource::ScL, 1),   // stale Stereo frame: drop
            mk(3, OverlaySource::Main0, 0), // other source: drop
            mk(4, OverlaySource::ScR, 0),   // other source: drop
            mk(5, OverlaySource::ScL, 0),   // keep
        ] {
            sh.overlay_tx.push(OverlayItem::Partials(f)).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        let hops: Vec<u64> = gui.trail.frames_within(2.5).map(|f| f.hop).collect();
        assert_eq!(hops, vec![1, 5]);
        assert!(h.overlay_heartbeat.load(std::sync::atomic::Ordering::Relaxed) > hb);

        // Switching to Stereo SC clears the trail and drops everything queued.
        s.sc_mode = 1;
        sh.overlay_tx.push(OverlayItem::Partials(mk(6, OverlaySource::ScL, 1))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert!(gui.trail.is_empty());
        sh.overlay_tx.push(OverlayItem::Partials(mk(7, OverlaySource::ScL, 0))).ok().unwrap(); // late Mono frame
        sh.overlay_tx.push(OverlayItem::Partials(mk(8, OverlaySource::ScL, 1))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        let hops: Vec<u64> = gui.trail.frames_within(2.5).map(|f| f.hop).collect();
        assert_eq!(hops, vec![8]);

        // Main sources ignore the sidechain mode stamp.
        s.source = OverlaySource::Main1 as u8;
        gui.update(&h, &mut s, StereoLink::Linked);
        sh.overlay_tx.push(OverlayItem::Partials(mk(9, OverlaySource::Main1, 0))).ok().unwrap();
        sh.overlay_tx.push(OverlayItem::Partials(mk(10, OverlaySource::Main1, 1))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        let hops: Vec<u64> = gui.trail.frames_within(2.5).map(|f| f.hop).collect();
        assert_eq!(hops, vec![9, 10]);

        // Disabled: no heartbeat, nothing drained.
        s.enabled = false;
        let hb = h.overlay_heartbeat.load(std::sync::atomic::Ordering::Relaxed);
        sh.overlay_tx.push(OverlayItem::Partials(mk(11, OverlaySource::Main1, 0))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(h.overlay_heartbeat.load(std::sync::atomic::Ordering::Relaxed), hb);
        assert_eq!(h.overlay_rx.lock().slots(), 1);
    }

    // ---- Final fix wave: corrupt sc_mode, stereo-mode switch ----

    #[test]
    fn corrupt_saved_sc_mode_is_normalised_to_mono() {
        use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
        use spectral_forge::editor::partial_overlay::{OverlayGui, PartialsOverlaySettings};
        let mut sh = SharedState::new(2048, 48_000.0);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        // A hand-edited save: sc_mode 7. The audio side tracks Mono and stamps 0.
        let mut s = PartialsOverlaySettings { enabled: true, source: OverlaySource::ScL as u8, sc_mode: 7, ..Default::default() };
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(s.sc_mode, 0);
        assert_eq!(h.tracker_sc_mode.load(std::sync::atomic::Ordering::Relaxed), 0);
        let mut f = frame(1, 48_000.0, 2048, &[1]);
        f.source = OverlaySource::ScL as u8;
        f.sc_mode = 0;
        sh.overlay_tx.push(OverlayItem::Partials(f)).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(gui.trail.len(), 1, "Mono sidechain frame hidden by a corrupt sc_mode");
    }

    #[test]
    fn matcher_and_pruning_reach_the_audio_atomics_and_the_live_config() {
        use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
        use spectral_forge::dsp::partial_tracker::{MatcherKind, Pruning};
        use spectral_forge::editor::partial_overlay::{OverlayGui, PartialsOverlaySettings};
        use std::sync::atomic::Ordering::Relaxed;
        let sh = SharedState::new(2048, 48_000.0);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        // Persisted settings are pushed on the first update (editor open), corrupt values normalised.
        let mut s = PartialsOverlaySettings { matcher: 1, pruning: 9, ..Default::default() };
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!((s.matcher, s.pruning), (1, 0));
        assert_eq!((h.tracker_matcher.load(Relaxed), h.tracker_pruning.load(Relaxed)), (1, 0));
        let cfg = sh.tracker_config();
        assert_eq!((cfg.matcher, cfg.pruning), (MatcherKind::Hungarian, Pruning::Threshold));
        // A change in the Tune panel is written on the next update.
        s.matcher = 0;
        s.pruning = 1;
        gui.update(&h, &mut s, StereoLink::Linked);
        let cfg = sh.tracker_config();
        assert_eq!((cfg.matcher, cfg.pruning), (MatcherKind::Greedy, Pruning::Masking));
        // Re-opening the editor rewrites the atomics from the saved settings.
        h.tracker_matcher.store(0, Relaxed);
        h.tracker_pruning.store(0, Relaxed);
        gui.on_editor_open();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!((h.tracker_matcher.load(Relaxed), h.tracker_pruning.load(Relaxed)), (0, 1));
    }

    #[test]
    fn stereo_mode_switch_clears_the_trail() {
        use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
        use spectral_forge::editor::partial_overlay::{OverlayGui, PartialsOverlaySettings};
        let mut sh = SharedState::new(2048, 48_000.0);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = PartialsOverlaySettings { enabled: true, source: OverlaySource::Main0 as u8, ..Default::default() };
        gui.update(&h, &mut s, StereoLink::Linked);
        for hop in 1..4 {
            sh.overlay_tx.push(OverlayItem::Partials(frame(hop, 48_000.0, 2048, &[1]))).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(gui.trail.len(), 3);
        // Linked -> MidSide: "Ch 1" becomes "M"; the old trail and queued frames go.
        sh.overlay_tx.push(OverlayItem::Partials(frame(4, 48_000.0, 2048, &[1]))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::MidSide);
        assert!(gui.trail.is_empty());
        sh.overlay_tx.push(OverlayItem::Partials(frame(5, 48_000.0, 2048, &[1]))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::MidSide);
        assert_eq!(gui.trail.len(), 1);
    }
}

// Calm wired into the editor overlay (UI spec §10.1, approved 2026-12-09).
mod calm_wiring {
    use nih_plug_egui::egui::{pos2, Rect};
    use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
    use spectral_forge::dsp::partial_tracker::{CompactPartial, OverlayFrame, OverlayItem, OverlaySource, PartialState};
    use spectral_forge::editor::partial_overlay::{collect_markers, OverlayGui, PartialsOverlaySettings};
    use spectral_forge::params::StereoLink;

    const SR: f32 = 48_000.0;
    const FFT: u32 = 2048;

    fn frame(hop: u64, tracks: &[(u32, f32, f32)]) -> OverlayFrame {
        let mut f = OverlayFrame::EMPTY;
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = FFT;
        f.count = tracks.len() as u16;
        for (i, &(id, freq_hz, amp_db)) in tracks.iter().enumerate() {
            f.tracks[i] = CompactPartial { id, freq_hz, amp_db, state: PartialState::Active };
        }
        f
    }

    fn settings(calm_div: u16) -> PartialsOverlaySettings {
        PartialsOverlaySettings { enabled: true, source: OverlaySource::Main0 as u8, calm_div, ..Default::default() }
    }

    fn rect() -> Rect {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 400.0))
    }

    #[test]
    fn overlay_gui_feeds_and_clears_calm() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings(32);
        gui.update(&h, &mut s, StereoLink::Linked);
        for hop in 1..=30 {
            sh.overlay_tx.push(OverlayItem::Partials(frame(hop, &[(1, 440.0, -20.0)]))).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(gui.calm.visible().count(), 1);
        assert_eq!(gui.calm.hop(), Some(30));
        gui.update(&h, &mut s, StereoLink::MidSide);
        assert_eq!(gui.calm.visible().count(), 0, "a trail clear also clears Calm");
        assert_eq!(gui.calm.hop(), None);
    }

    #[test]
    fn hover_finds_held_marker() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings(32);
        gui.update(&h, &mut s, StereoLink::Linked);
        for hop in 1..=30 {
            sh.overlay_tx.push(OverlayItem::Partials(frame(hop, &[(1, 440.0, -20.0)]))).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        let mut out = Vec::new();
        collect_markers(rect(), &gui.calm, -100.0, 0.0, 1.0, &mut out);
        assert_eq!(out.len(), 1);
        let (pos, _) = out[0];
        assert_eq!(gui.hovered_marker(rect(), pos, -100.0, 0.0, 1.0).map(|p| p.id), Some(1));

        // The track ends; it is held for the calm time (62 ms at the 120 BPM fallback).
        sh.overlay_tx.push(OverlayItem::Partials(frame(31, &[]))).ok().unwrap();
        sh.overlay_tx.push(OverlayItem::Partials(frame(32, &[]))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(gui.calm.visible().count(), 1, "held");
        let hit = gui.hovered_marker(rect(), pos, -100.0, 0.0, 1.0);
        assert_eq!(hit.map(|p| p.id), Some(1), "hover reads the held marker");

        // Well past hold and fade it is gone and can no longer be hovered.
        for hop in 33..=60 {
            sh.overlay_tx.push(OverlayItem::Partials(frame(hop, &[]))).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(gui.calm.visible().count(), 0);
        assert!(gui.hovered_marker(rect(), pos, -100.0, 0.0, 1.0).is_none());
    }

    #[test]
    fn calm_setting_changes_timing() {
        let first_drawn = |calm_div: u16| {
            let mut sh = SharedState::new(2048, SR);
            sh.host_bpm.store(120.0);
            let h = OverlayGuiHandles::from_shared(&sh);
            let mut gui = OverlayGui::new();
            let mut s = settings(calm_div);
            gui.update(&h, &mut s, StereoLink::Linked);
            for hop in 1..=80 {
                sh.overlay_tx.push(OverlayItem::Partials(frame(hop, &[(1, 440.0, -20.0)]))).ok().unwrap();
                gui.update(&h, &mut s, StereoLink::Linked);
                if gui.calm.visible().count() > 0 {
                    return Some(hop);
                }
            }
            None
        };
        let fast = first_drawn(128).expect("1/128 draws");
        let slow = first_drawn(4).expect("1/4 draws");
        assert!(fast < slow, "1/128 at hop {fast}, 1/4 at hop {slow}");
    }
}

mod calm_setting {
    use spectral_forge::editor::partial_overlay::{calm_label, calm_seconds, PartialsOverlaySettings, CALM_DIVS};

    #[test]
    fn calm_seconds_tempo_synced() {
        assert!((calm_seconds(32, 120.0) - 0.0625).abs() < 1e-6);
        assert!((calm_seconds(4, 60.0) - 1.0).abs() < 1e-6);
        assert!((calm_seconds(128, 240.0) - 0.0078125).abs() < 1e-7);
    }

    #[test]
    fn calm_seconds_falls_back_to_120() {
        for bpm in [0.0, -5.0, f32::NAN, f32::INFINITY, 5.0, 5000.0] {
            assert!((calm_seconds(32, bpm) - 0.0625).abs() < 1e-6, "bpm {bpm}");
        }
    }

    #[test]
    fn calm_div_snaps_to_nearest() {
        assert_eq!(calm_seconds(30, 120.0), calm_seconds(32, 120.0));
        assert_eq!(calm_seconds(0, 120.0), calm_seconds(4, 120.0)); // 0 is treated as 1: nearest is 1/4
        assert_eq!(calm_seconds(9999, 120.0), calm_seconds(128, 120.0));
    }

    #[test]
    fn calm_label_forms() {
        assert_eq!(calm_label(32, 120.0), "1/32");
        assert_eq!(calm_label(32, 0.0), "62 ms");
    }

    #[test]
    fn calm_default_and_host_bpm_handle() {
        use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
        assert_eq!(PartialsOverlaySettings::default().calm_div, 32);
        assert!(CALM_DIVS.contains(&32));
        let sh = SharedState::new(2048, 44100.0);
        let h = OverlayGuiHandles::from_shared(&sh);
        sh.host_bpm.store(133.0);
        assert_eq!(h.host_bpm.load(), 133.0);
    }
}

mod calm_filter {
    use spectral_forge::dsp::partial_tracker::{CompactPartial, OverlayFrame, PartialState};
    use spectral_forge::editor::partial_overlay::{calm_seconds, frame_threshold_db, CalmMarkers, DrawnMarker};
    use spectral_forge::editor::theme as th;
    const SR: f32 = 48_000.0;
    const N: u32 = 2048;
    const THR: f32 = -60.0;

    fn hop_s() -> f32 {
        (N / 4) as f32 / SR
    }

    fn t() -> f32 {
        calm_seconds(32, 120.0)
    }

    fn frame_fmt(hop: u64, sr: f32, fft: u32, tracks: &[(u32, f32, f32)]) -> OverlayFrame {
        let mut f = OverlayFrame::EMPTY;
        f.hop = hop;
        f.sample_rate = sr;
        f.fft_size = fft;
        f.count = tracks.len() as u16;
        for (i, &(id, freq_hz, amp_db)) in tracks.iter().enumerate() {
            f.tracks[i] = CompactPartial { id, freq_hz, amp_db, state: PartialState::Active };
        }
        f
    }

    /// Feeds hops 1, 2, ... at the standard format.
    struct Rig {
        cm: CalmMarkers,
        hop: u64,
    }

    impl Rig {
        fn new() -> Self {
            Self { cm: CalmMarkers::new(), hop: 0 }
        }
        fn push(&mut self, tracks: &[(u32, f32, f32)]) {
            self.hop += 1;
            self.cm.push(&frame_fmt(self.hop, SR, N, tracks), t(), THR);
        }
        fn get(&self, id: u32) -> Option<DrawnMarker> {
            self.cm.visible().find(|m| m.partial.id == id)
        }
    }

    fn cents(a: f32, b: f32) -> f32 {
        1200.0 * (a / b).log2()
    }

    fn hops_for(seconds: f32) -> usize {
        (seconds / hop_s()).ceil() as usize
    }

    /// Deterministic uniform value in [-1, 1].
    struct Lcg(u32);
    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        }
    }

    #[test]
    fn step_settles_within_t() {
        let mut r = Rig::new();
        for _ in 0..30 {
            r.push(&[(1, 440.0, -20.0)]);
        }
        assert!(r.get(1).is_some(), "steady track is drawn");
        for _ in 0..(hops_for(t()) + 1) {
            r.push(&[(1, 880.0, -20.0)]);
        }
        let f = r.get(1).unwrap().partial.freq_hz;
        let err_oct = (880f32.log2() - f.log2()).abs();
        assert!(err_oct <= 0.05, "error {err_oct} octaves, freq {f}");
    }

    #[test]
    fn steady_jitter_is_calmed() {
        let mut r = Rig::new();
        let mut rng = Lcg(12345);
        let mut sq = 0.0f64;
        let mut n = 0;
        for i in 0..200 {
            let c = 5.0 * rng.next();
            r.push(&[(1, 440.0 * 2f32.powf(c / 1200.0), -20.0)]);
            if i >= 30 {
                let d = cents(r.get(1).unwrap().partial.freq_hz, 440.0) as f64;
                sq += d * d;
                n += 1;
            }
        }
        let rms = (sq / n as f64).sqrt();
        eprintln!("jitter rms {rms:.3} cents");
        assert!(rms <= 1.5, "rms {rms} cents");
    }

    #[test]
    fn fast_glide_adapts() {
        let mut r = Rig::new();
        for _ in 0..30 {
            r.push(&[(1, 440.0, -20.0)]);
        }
        let fc_min = 3.0 / (std::f32::consts::TAU * t());
        let a = 1.0 / (1.0 + 1.0 / (std::f32::consts::TAU * fc_min * hop_s()));
        let mut plain = 440f32.log2();
        // The glide now sees the median window (`PARTIAL_CALM_MEDIAN_HOPS` hops) of the ramp (Task 4), a ~3-hop delay. The plain
        // one-pole reference gets the same medianed input, and both lags are taken net of the
        // median's own lag, so the test still pins the glide's adaptivity (design §5.1).
        let mut hist = vec![440f32.log2(); th::PARTIAL_CALM_MEDIAN_HOPS];
        let mut lag_median = 0.0f32;
        let (mut lag_adapt, mut lag_plain) = (0.0f32, 0.0f32);
        let glide_hops = hops_for(0.1);
        for k in 1..=glide_hops {
            let ts = (k as f32 * hop_s()).min(0.1);
            let raw = 440f32.log2() + ts / 0.1;
            r.push(&[(1, raw.exp2(), -20.0)]);
            hist.remove(0);
            hist.push(raw);
            let mut sorted = hist.clone();
            sorted.sort_by(|x, y| x.partial_cmp(y).unwrap());
            let med = sorted[(sorted.len() - 1) / 2];
            plain += a * (med - plain);
            lag_median = lag_median.max(raw - med);
            lag_adapt = lag_adapt.max(raw - r.get(1).unwrap().partial.freq_hz.log2());
            lag_plain = lag_plain.max(raw - plain);
        }
        let (lag_adapt, lag_plain) = (lag_adapt - lag_median, lag_plain - lag_median);
        eprintln!("glide max lag net of median: adaptive {lag_adapt:.4} oct, plain {lag_plain:.4} oct");
        assert!(lag_adapt <= 0.5 * lag_plain, "adaptive {lag_adapt} vs plain {lag_plain}");
        for _ in 0..hops_for(2.0 * t()) {
            r.push(&[(1, 880.0, -20.0)]);
        }
        let c = cents(r.get(1).unwrap().partial.freq_hz, 880.0).abs();
        assert!(c <= 20.0, "{c} cents off 880 Hz");
    }

    #[test]
    fn loud_appears_before_faint() {
        let mut r = Rig::new();
        let (loud, faint) = (THR + 25.0, THR + 1.0);
        let first_loud = hops_for(t());
        let mut loud_at = None;
        let mut faint_at = None;
        for n in 1..=80 {
            r.push(&[(1, 300.0, loud), (2, 700.0, faint)]);
            if loud_at.is_none() && r.get(1).is_some() {
                loud_at = Some(n);
            }
            if faint_at.is_none() && r.get(2).is_some() {
                faint_at = Some(n);
            }
        }
        assert_eq!(loud_at, Some(first_loud), "loud drawn at the first hop with n*hop >= T");
        let faint_at = faint_at.expect("faint is drawn eventually");
        assert!(faint_at as f32 * hop_s() >= 3.5 * t(), "faint at hop {faint_at}");
    }

    #[test]
    fn held_marker_fades_then_goes() {
        let mut r = Rig::new();
        for _ in 0..30 {
            r.push(&[(1, 440.0, -20.0)]);
        }
        assert!(r.get(1).is_some());
        let mut saw_fade = false;
        for k in 1..=hops_for(2.0 * t()) + 3 {
            r.push(&[]);
            let held = k as f32 * hop_s();
            let m = r.get(1);
            if held < t() - 1e-4 {
                assert_eq!(m.expect("holding").alpha, 1.0, "k {k}");
            } else if held > t() + 1e-4 && held < 2.0 * t() - 1e-4 {
                let a = m.expect("fading").alpha;
                assert!(a > 0.0 && a < 1.0, "k {k} alpha {a}");
                assert!((a - (1.0 - (held - t()) / t())).abs() < 1e-3, "k {k} alpha {a}");
                saw_fade = true;
            } else if held > 2.0 * t() + 1e-4 {
                assert!(m.is_none(), "k {k} still visible");
            }
        }
        assert!(saw_fade);
        // A never-drawn id vanishes immediately.
        let mut r = Rig::new();
        r.push(&[(1, 440.0, -20.0)]);
        assert!(r.get(1).is_none());
        r.push(&[]);
        assert_eq!(r.cm.visible().count(), 0);
        for _ in 0..4 {
            r.push(&[(1, 440.0, -20.0)]);
        }
        r.push(&[]);
        assert_eq!(r.cm.visible().count(), 0, "undrawn entry gone at once");
    }

    #[test]
    fn takeover_inherits_without_blink() {
        for (freq2, taken) in [(445.0f32, true), (470.0, false)] {
            let mut r = Rig::new();
            for _ in 0..30 {
                r.push(&[(1, 440.0, -20.0)]);
            }
            let last = r.get(1).unwrap().partial.freq_hz;
            r.push(&[(2, freq2, -20.0)]);
            let m2 = r.get(2);
            if taken {
                let m = m2.expect("taken over, drawn the same hop");
                assert_eq!(m.alpha, 1.0);
                assert_eq!(m.partial.id, 2);
                assert!(cents(m.partial.freq_hz, last).abs() < 1.0, "{} vs {last}", m.partial.freq_hz);
                assert!(r.get(1).is_none(), "old id is gone");
                assert_eq!(r.cm.visible().count(), 1);
            } else {
                assert!(m2.is_none(), "fresh, undrawn entry");
                assert_eq!(r.get(1).expect("id 1 still holding").alpha, 1.0);
            }
        }
    }

    #[test]
    fn takeover_nearest_wins_and_inherits_evidence() {
        let mut r = Rig::new();
        for _ in 0..30 {
            r.push(&[(1, 440.0, -20.0), (2, 460.0, -20.0)]);
        }
        let last_460 = r.get(2).unwrap().partial.freq_hz;
        let last_440 = r.get(1).unwrap().partial.freq_hz;
        // 452 Hz is +46.6 c from 440 but -30.4 c from 460: the 460 entry is taken over.
        r.push(&[(3, 452.0, -20.0)]);
        let m = r.get(3).expect("taken over, drawn at once");
        assert_eq!(m.alpha, 1.0);
        assert!(cents(m.partial.freq_hz, last_460).abs() < 1.0, "{} vs {last_460}", m.partial.freq_hz);
        assert!(r.get(2).is_none(), "the 460 entry became id 3");
        let held = r.get(1).expect("the 440 entry stays held");
        assert_eq!(held.alpha, 1.0);
        assert!((held.partial.freq_hz - last_440).abs() < 1e-3);
        assert_eq!(r.cm.visible().count(), 2);

        // A vanished id that reappears one hop later more than 50 c from every held entry
        // is fresh: not drawn until it earns evidence again.
        let mut r = Rig::new();
        for _ in 0..30 {
            r.push(&[(1, 440.0, -20.0)]);
        }
        r.push(&[]);
        r.push(&[(1, 500.0, -20.0)]);
        assert!(r.cm.visible().all(|m| cents(m.partial.freq_hz, 500.0).abs() > 50.0), "fresh entry drawn");
        assert_eq!(r.cm.visible().count(), 1, "only the old held marker");
    }

    #[test]
    fn format_change_clears() {
        let mk = |sr: f32, fft: u32, gap: u64| {
            let mut cm = CalmMarkers::new();
            let mut hop = 0;
            for _ in 0..30 {
                hop += 1;
                cm.push(&frame_fmt(hop, SR, N, &[(1, 440.0, -20.0)]), t(), THR);
            }
            hop += 1;
            cm.push(&frame_fmt(hop, SR, N, &[]), t(), THR);
            assert_eq!(cm.visible().count(), 1, "held entry before the change");
            hop += gap;
            cm.push(&frame_fmt(hop, sr, fft, &[(7, 440.0, -20.0)]), t(), THR);
            cm
        };
        assert_eq!(mk(SR, 4096, 1).visible().count(), 0, "fft size change");
        assert_eq!(mk(44_100.0, N, 1).visible().count(), 0, "sample rate change");
        assert_eq!(mk(SR, N, 5).visible().count(), 0, "hop gap");
        assert_eq!(mk(44_100.0, N, 1).sample_rate(), Some(44_100.0));
    }

    #[test]
    fn silence_fades_everything() {
        let mut r = Rig::new();
        let ids: Vec<(u32, f32, f32)> =
            (0..20).map(|i| (i as u32 + 1, 200.0 * 1.15f32.powi(i), -20.0)).collect();
        for _ in 0..30 {
            r.push(&ids);
        }
        assert_eq!(r.cm.visible().count(), 20);
        let end = hops_for(2.0 * t() + hop_s()) + 1;
        let mut prev = [1.0f32; 21];
        let mut saw_partial_fade = false;
        for k in 1..=end {
            r.push(&[]);
            for m in r.cm.visible() {
                assert!(m.partial.freq_hz.is_finite() && m.partial.amp_db.is_finite(), "NaN at {k}");
                assert!(m.alpha.is_finite() && m.alpha > 0.0 && m.alpha <= 1.0, "alpha {} at {k}", m.alpha);
                let id = m.partial.id as usize;
                assert!(m.alpha <= prev[id], "id {id} alpha rose {} -> {} at {k}", prev[id], m.alpha);
                prev[id] = m.alpha;
                saw_partial_fade |= m.alpha < 1.0;
            }
        }
        assert!(saw_partial_fade, "no marker was seen mid-fade");
        assert_eq!(r.cm.visible().count(), 0);
        assert_eq!(r.cm.hop(), Some(r.hop));
    }

    // ---- Task 4: median of log2(freq) over the last PARTIAL_CALM_MEDIAN_HOPS hops (§5.1) ----

    #[test]
    fn median_rejects_one_hop_octave_jump() {
        let mut r = Rig::new();
        for _ in 0..20 {
            r.push(&[(1, 440.0, -20.0)]);
        }
        let limit = 440.0 * 2f32.powf(10.0 / 1200.0);
        let mut seq = vec![880.0f32];
        seq.extend(std::iter::repeat(440.0).take(12));
        for f in seq {
            r.push(&[(1, f, -20.0)]);
            let drawn = r.get(1).unwrap().partial.freq_hz;
            assert!(drawn <= limit, "drawn {drawn} Hz after a one-hop octave jump");
        }
    }

    #[test]
    fn median_passes_a_real_step_after_four_hops() {
        let mut r = Rig::new();
        for _ in 0..20 {
            r.push(&[(1, 440.0, -20.0)]);
        }
        let up = 466.16;
        for k in 1..=3 {
            r.push(&[(1, up, -20.0)]);
            let f = r.get(1).unwrap().partial.freq_hz;
            assert!((f - 440.0).abs() <= 0.01, "hop {k}: {f} Hz, the median is still old");
        }
        r.push(&[(1, up, -20.0)]);
        let mut prev = r.get(1).unwrap().partial.freq_hz;
        assert!(prev > 440.5, "hop 4: {prev} Hz, the median has switched so the glide moves");
        for k in 5..=7 {
            r.push(&[(1, up, -20.0)]);
            let f = r.get(1).unwrap().partial.freq_hz;
            assert!(f > prev, "hop {k}: {f} Hz keeps rising from {prev}");
            prev = f;
        }
    }

    #[test]
    fn median_does_not_change_a_steady_marker() {
        let mut r = Rig::new();
        for i in 0..60 {
            r.push(&[(1, 440.0, -20.0)]);
            if i >= 10 {
                let f = r.get(1).unwrap().partial.freq_hz;
                assert!((f - 440.0).abs() <= 0.01, "hop {i}: {f} Hz");
            }
        }
    }

    #[test]
    fn frame_threshold_is_relative_to_the_max_with_a_floor() {
        let f = frame_fmt(1, SR, N, &[(1, 100.0, -30.0), (2, 200.0, -50.0)]);
        assert_eq!(frame_threshold_db(&f, -40.0), -70.0);
        let f = frame_fmt(1, SR, N, &[(1, 100.0, -90.0)]);
        assert_eq!(frame_threshold_db(&f, -40.0), -96.0);
        assert_eq!(frame_threshold_db(&frame_fmt(1, SR, N, &[]), -40.0), -96.0);
    }
}

// ---- Task 14: note frames in the GUI, view switch, stale sidechain frames, note Calm ----

mod note_overlay {
    use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
    use spectral_forge::dsp::partial_tracker::{
        CompactNote, CompactPartial, OverlayFrame, OverlayItem, OverlayNoteFrame, OverlaySource, PartialState,
    };
    use spectral_forge::editor::partial_overlay::{
        calm_seconds, note_frame_threshold_db, CalmMarkers, OverlayGui, PartialsOverlaySettings,
    };
    use spectral_forge::params::StereoLink;

    const SR: f32 = 48_000.0;
    const FFT: u32 = 2048;

    fn note_frame(hop: u64, src: OverlaySource, sc: u8, notes: &[(u32, f32, f32)]) -> OverlayNoteFrame {
        let mut f = Box::new(OverlayNoteFrame::EMPTY);
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = FFT;
        f.source = src as u8;
        f.sc_mode = sc;
        f.count = notes.len() as u16;
        for (i, &(id, f0, lvl)) in notes.iter().enumerate() {
            f.notes[i] = CompactNote { id, f0_hz: f0, level_db: lvl, state: PartialState::Active, ..CompactNote::EMPTY };
        }
        *f
    }

    fn partial_frame(hop: u64, src: OverlaySource) -> OverlayFrame {
        let mut f = OverlayFrame::EMPTY;
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = FFT;
        f.source = src as u8;
        f.count = 1;
        f.tracks[0] = CompactPartial { id: 1, freq_hz: 440.0, amp_db: -20.0, state: PartialState::Active };
        f
    }

    fn settings(src: OverlaySource) -> PartialsOverlaySettings {
        PartialsOverlaySettings { enabled: true, source: src as u8, ..Default::default() }
    }

    #[test]
    fn view_switch_clears() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings(OverlaySource::Main0);
        gui.update(&h, &mut s, StereoLink::Linked);
        for hop in 1..=30 {
            sh.overlay_tx.push(OverlayItem::Partials(partial_frame(hop, OverlaySource::Main0))).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(gui.trail.len(), 30);
        assert_eq!(gui.calm.visible().count(), 1);
        assert!(gui.note_trail.is_empty() && gui.note_calm.hop().is_none());

        // First Notes item: the partial trail and Calm clear, the note ones start.
        let nf = |hop| OverlayItem::Notes(note_frame(hop, OverlaySource::Main0, 0, &[(7, 220.0, -20.0)]));
        sh.overlay_tx.push(nf(31)).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert!(gui.trail.is_empty());
        assert_eq!(gui.calm.visible().count(), 0);
        assert_eq!(gui.calm.hop(), None);
        assert_eq!(gui.note_trail.len(), 1);
        assert_eq!(gui.note_calm.hop(), Some(31));
        for hop in 32..=60 {
            sh.overlay_tx.push(nf(hop)).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(gui.note_trail.len(), 30);
        assert_eq!(gui.note_calm.visible_notes().count(), 1);

        // And back: the note trail and Calm clear, the partial ones start.
        sh.overlay_tx.push(OverlayItem::Partials(partial_frame(61, OverlaySource::Main0))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert!(gui.note_trail.is_empty());
        assert_eq!(gui.note_calm.visible_notes().count(), 0);
        assert_eq!(gui.note_calm.hop(), None);
        assert_eq!(gui.trail.len(), 1);
        assert_eq!(gui.calm.hop(), Some(61));
    }

    #[test]
    fn stale_sc_note_frames_dropped() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = PartialsOverlaySettings { sc_mode: 0, ..settings(OverlaySource::ScL) };
        gui.update(&h, &mut s, StereoLink::Linked);
        let mk = |hop: u64, src: OverlaySource, sc: u8| {
            OverlayItem::Notes(note_frame(hop, src, sc, &[(1, 220.0, -20.0)]))
        };
        for it in [
            mk(1, OverlaySource::ScL, 0),   // keep
            mk(2, OverlaySource::ScL, 1),   // stale Stereo frame: drop
            mk(3, OverlaySource::Main0, 0), // other source: drop
            mk(4, OverlaySource::ScR, 0),   // other source: drop
            mk(5, OverlaySource::ScL, 0),   // keep
        ] {
            sh.overlay_tx.push(it).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        let hops: Vec<u64> = gui.note_trail.frames_within(2.5).map(|f| f.hop).collect();
        assert_eq!(hops, vec![1, 5]);

        // Switching to Stereo SC clears and drops what is queued; a late Mono frame is dropped.
        s.sc_mode = 1;
        sh.overlay_tx.push(mk(6, OverlaySource::ScL, 1)).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert!(gui.note_trail.is_empty());
        assert_eq!(gui.note_calm.hop(), None);
        sh.overlay_tx.push(mk(7, OverlaySource::ScL, 0)).ok().unwrap();
        sh.overlay_tx.push(mk(8, OverlaySource::ScL, 1)).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        let hops: Vec<u64> = gui.note_trail.frames_within(2.5).map(|f| f.hop).collect();
        assert_eq!(hops, vec![8]);
        assert_eq!(gui.note_calm.hop(), Some(8));
    }

    #[test]
    fn note_trail_sorts_notes_by_id_and_follows_hop_gaps() {
        use spectral_forge::editor::partial_overlay::NoteTrail;
        let mut t = NoteTrail::new();
        t.push(&note_frame(0, OverlaySource::Main0, 0, &[(9, 300.0, -20.0), (3, 200.0, -20.0)]));
        let f = t.latest().unwrap();
        assert_eq!((f.notes[0].id, f.notes[1].id), (3, 9));
        // A hop that does not advance clears (frames from another counter).
        t.push(&note_frame(0, OverlaySource::Main0, 0, &[(1, 200.0, -20.0)]));
        assert_eq!(t.len(), 1);
    }

    fn calm_after(frames: &[Vec<(u32, f32, f32)>]) -> CalmMarkers {
        let mut cm = CalmMarkers::new();
        let calm_s = calm_seconds(32, 120.0);
        for (i, notes) in frames.iter().enumerate() {
            let f = note_frame(i as u64 + 1, OverlaySource::Main0, 0, notes);
            cm.push_notes(&f, calm_s, note_frame_threshold_db(&f, -60.0));
        }
        cm
    }

    #[test]
    fn note_calm_needs_evidence_then_holds_and_fades() {
        // Calm 62.5 ms = 6 hops of 10.7 ms: a note is drawn after about 6 hops, not before.
        let one = |hop_count: usize| vec![vec![(5u32, 220.0f32, -20.0f32)]; hop_count];
        assert_eq!(calm_after(&one(2)).visible_notes().count(), 0);
        let cm = calm_after(&one(30));
        let v: Vec<_> = cm.visible_notes().collect();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].note.id, 5);
        assert!((v[0].note.f0_hz / 220.0 - 1.0).abs() < 1e-3);
        assert_eq!(v[0].alpha, 1.0);
        assert_eq!(cm.visible().count(), 0, "partial accessor unaffected");

        // Vanishes: held at alpha 1, then fades out.
        let mut frames = one(30);
        frames.extend(vec![vec![]; 2]);
        let cm = calm_after(&frames);
        assert_eq!(cm.visible_notes().count(), 1);
        frames.extend(vec![vec![]; 200]); // notes fade over 2 s (about 188 hops)
        assert_eq!(calm_after(&frames).visible_notes().count(), 0);

        // Take-over: a new id within 50 cents of a held note replaces it (no second marker).
        let mut frames = one(30);
        frames.extend(vec![vec![(6u32, 221.0f32, -20.0f32)]; 1]);
        frames.insert(30, vec![]);
        let cm = calm_after(&frames);
        let v: Vec<_> = cm.visible_notes().collect();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].note.id, 6);
    }

    #[test]
    fn note_calm_skips_bad_values_and_clears_on_format_change() {
        let cm = calm_after(&vec![vec![(1u32, 0.0f32, -20.0f32), (2, f32::NAN, -20.0), (3, 220.0, f32::NAN)]; 30]);
        assert_eq!(cm.visible_notes().count(), 0);
        let mut cm = calm_after(&vec![vec![(1u32, 220.0f32, -20.0f32)]; 30]);
        assert_eq!(cm.visible_notes().count(), 1);
        let mut f = note_frame(31, OverlaySource::Main0, 0, &[(1, 220.0, -20.0)]);
        f.fft_size = 4096;
        cm.push_notes(&f, calm_seconds(32, 120.0), -80.0);
        assert_eq!(cm.visible_notes().count(), 0, "a format change clears");
    }

    // ---- Task 4: the median applies to notes too (design §5.1) ----

    #[test]
    fn median_applies_to_notes_too() {
        let calm_s = calm_seconds(32, 120.0);
        let mut cm = CalmMarkers::new();
        let mut hop = 0u64;
        let mut push = |cm: &mut CalmMarkers, f0: f32| {
            hop += 1;
            let f = note_frame(hop, OverlaySource::Main0, 0, &[(5, f0, -20.0)]);
            cm.push_notes(&f, calm_s, note_frame_threshold_db(&f, -60.0));
            cm.visible_notes().next().map(|d| d.note.f0_hz)
        };
        for _ in 0..20 {
            push(&mut cm, 220.0);
        }
        let limit = 220.0 * 2f32.powf(10.0 / 1200.0);
        let mut seq = vec![440.0f32];
        seq.extend(std::iter::repeat(220.0).take(12));
        for f0 in seq {
            let drawn = push(&mut cm, f0).expect("drawn");
            assert!(drawn <= limit, "drawn {drawn} Hz after a one-hop octave jump");
        }
    }

    #[test]
    fn takeover_keeps_the_median_ring() {
        let calm_s = calm_seconds(32, 120.0);
        let mut cm = CalmMarkers::new();
        let mut hop = 0u64;
        let mut push = |cm: &mut CalmMarkers, notes: &[(u32, f32, f32)]| {
            hop += 1;
            let f = note_frame(hop, OverlaySource::Main0, 0, notes);
            cm.push_notes(&f, calm_s, note_frame_threshold_db(&f, -60.0));
        };
        for _ in 0..30 {
            push(&mut cm, &[(1, 220.0, -20.0)]);
        }
        push(&mut cm, &[]);
        // Id 2 takes over the held note from +45 cents; the next sample is a semitone up.
        // The carried ring is mostly 220 Hz, so the glide must not follow either sample.
        let cents = |a: f32| 1200.0 * (a / 220.0).log2();
        push(&mut cm, &[(2, 220.0 * 2f32.powf(45.0 / 1200.0), -20.0)]);
        let v: Vec<_> = cm.visible_notes().collect();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].note.id, 2, "taken over");
        assert!(cents(v[0].note.f0_hz).abs() < 1.0, "{} Hz", v[0].note.f0_hz);
        push(&mut cm, &[(2, 220.0 * 2f32.powf(100.0 / 1200.0), -20.0)]);
        let d = cm.visible_notes().next().unwrap();
        assert!(cents(d.note.f0_hz).abs() < 1.0, "{} Hz jumped with the first new samples", d.note.f0_hz);
    }

    // ---- Task 5: notes fade over 2 s and relight (design §5.4) ----

    /// Seconds per hop of the test format.
    fn hop_s() -> f32 {
        (FFT / 4) as f32 / SR
    }

    /// A note drawn from 30 hops of 220 Hz, then `gone` empty hops.
    fn vanished_after(gone: usize) -> CalmMarkers {
        let mut frames = vec![vec![(5u32, 220.0f32, -20.0f32)]; 30];
        frames.extend(vec![vec![]; gone]);
        calm_after(&frames)
    }

    fn hops_for(seconds: f32) -> usize {
        (seconds / hop_s()).round() as usize
    }

    #[test]
    fn note_fades_linearly_over_two_seconds() {
        let a = vanished_after(hops_for(1.0)).visible_notes().next().expect("still fading at 1 s").alpha;
        assert!((a - 0.5).abs() < 0.05, "alpha {a} at 1 s");
        let a = vanished_after(hops_for(1.95)).visible_notes().next().expect("still there at 1.95 s").alpha;
        assert!(a < 0.05, "alpha {a} at 1.95 s");
        assert_eq!(vanished_after(hops_for(2.0) + 2).visible_notes().count(), 0, "gone after 2 s");
    }

    #[test]
    fn partial_markers_keep_hold_then_fade() {
        use spectral_forge::dsp::partial_tracker::{CompactPartial, OverlayFrame};
        use spectral_forge::editor::partial_overlay::frame_threshold_db;
        let calm_s = calm_seconds(32, 120.0);
        let alpha_after = |gone: usize| {
            let mut cm = CalmMarkers::new();
            for hop in 1..=(30 + gone as u64) {
                let mut f = OverlayFrame::EMPTY;
                f.hop = hop;
                f.sample_rate = SR;
                f.fft_size = FFT;
                if hop <= 30 {
                    f.count = 1;
                    f.tracks[0] = CompactPartial { id: 1, freq_hz: 440.0, amp_db: -20.0, state: PartialState::Active };
                }
                cm.push(&f, calm_s, frame_threshold_db(&f, -60.0));
            }
            let a = cm.visible().next().map(|d| d.alpha);
            a
        };
        // Held at alpha 1 for calm_s, then fading linearly to 0 over another calm_s.
        assert_eq!(alpha_after(1), Some(1.0));
        assert_eq!(alpha_after((0.9 * calm_s / hop_s()) as usize), Some(1.0));
        let mid = alpha_after((1.5 * calm_s / hop_s()).round() as usize).expect("fading");
        assert!((mid - 0.5).abs() < 0.2, "alpha {mid} halfway through the fade");
        assert_eq!(alpha_after((2.0 * calm_s / hop_s()) as usize + 3), None, "gone after 2 calm");
    }

    #[test]
    fn note_relights_without_a_pop() {
        let calm_s = calm_seconds(32, 120.0);
        let mut hop = 0u64;
        let mut cm = CalmMarkers::new();
        let mut push = |cm: &mut CalmMarkers, notes: &[(u32, f32, f32)]| {
            hop += 1;
            let f = note_frame(hop, OverlaySource::Main0, 0, notes);
            cm.push_notes(&f, calm_s, note_frame_threshold_db(&f, -60.0));
        };
        for _ in 0..30 {
            push(&mut cm, &[(5, 220.0, -20.0)]);
        }
        for _ in 0..hops_for(1.0) {
            push(&mut cm, &[]);
        }
        let held = cm.visible_notes().next().expect("held").alpha;
        assert!((held - 0.5).abs() < 0.05, "held alpha {held}");
        // A new id 20 cents up takes over: no jump to 1.
        let up = 220.0 * 2f32.powf(20.0 / 1200.0);
        push(&mut cm, &[(6, up, -20.0)]);
        let v: Vec<_> = cm.visible_notes().collect();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].note.id, 6, "taken over");
        assert!(v[0].live);
        assert!((v[0].alpha - held).abs() < 0.05, "alpha {} right after take-over, was {held}", v[0].alpha);
        assert!(v[0].alpha < 0.7);
        // Smooth, monotone, and fully lit after the relight time.
        let mut prev = v[0].alpha;
        for _ in 0..hops_for(0.15) + 1 {
            push(&mut cm, &[(6, up, -20.0)]);
            let a = cm.visible_notes().next().unwrap().alpha;
            assert!(a >= prev && a - prev < 0.15, "step {prev} -> {a}");
            prev = a;
        }
        assert!(prev >= 0.99, "alpha {prev} after 0.15 s");
    }

    #[test]
    fn note_that_vanishes_while_relighting_fades_from_its_live_alpha() {
        let calm_s = calm_seconds(32, 120.0);
        let mut hop = 0u64;
        let mut cm = CalmMarkers::new();
        let mut push = |cm: &mut CalmMarkers, notes: &[(u32, f32, f32)]| {
            hop += 1;
            let f = note_frame(hop, OverlaySource::Main0, 0, notes);
            cm.push_notes(&f, calm_s, note_frame_threshold_db(&f, -60.0));
        };
        for _ in 0..30 {
            push(&mut cm, &[(5, 220.0, -20.0)]);
        }
        for _ in 0..hops_for(1.0) {
            push(&mut cm, &[]);
        }
        let up = 220.0 * 2f32.powf(20.0 / 1200.0);
        // Take over (relight from about 0.5), live for two hops, then gone again.
        push(&mut cm, &[(6, up, -20.0)]);
        push(&mut cm, &[(6, up, -20.0)]);
        push(&mut cm, &[(6, up, -20.0)]);
        let live = cm.visible_notes().next().unwrap();
        assert!(live.live && live.alpha < 0.75, "still relighting: {}", live.alpha);
        push(&mut cm, &[]);
        let held = cm.visible_notes().next().expect("held");
        assert!(!held.live);
        assert!(held.alpha <= live.alpha + 1e-3, "held alpha {} popped above the live alpha {}", held.alpha, live.alpha);
        // The fade still takes the full 2 s from there, linear in its start alpha.
        for _ in 0..hops_for(1.0) {
            push(&mut cm, &[]);
        }
        let mid = cm.visible_notes().next().expect("still fading").alpha;
        assert!((mid / live.alpha - 0.5).abs() < 0.08, "{mid} vs half of {}", live.alpha);
    }

    #[test]
    fn fresh_note_has_alpha_one() {
        let cm = calm_after(&vec![vec![(5u32, 220.0f32, -20.0f32)]; 30]);
        let v: Vec<_> = cm.visible_notes().collect();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].alpha, 1.0);
        assert!(v[0].live);
    }

    #[test]
    fn note_threshold_from_loudest_member() {
        let mut f = note_frame(1, OverlaySource::Main0, 0, &[(1, 220.0, -10.0)]);
        assert_eq!(note_frame_threshold_db(&f, -40.0), -96.0, "no members: the floor");
        f.notes[0].members[0] = (220.0, -30.0);
        f.notes[0].members[1] = (440.0, -45.0);
        assert_eq!(note_frame_threshold_db(&f, -40.0), -70.0);
        assert_eq!(note_frame_threshold_db(&note_frame(1, OverlaySource::Main0, 0, &[]), -40.0), -96.0);
    }
}

// ---- Task 15: Notes view (UI spec §10.8) ----

mod notes_view {
    use nih_plug_egui::egui::{self, pos2, Rect, Shape};
    use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
    use spectral_forge::dsp::partial_tracker::{
        CompactNote, CompactPartial, OverlayFrame, OverlayItem, OverlayNoteFrame, OverlaySource, PartialState,
        NOTE_MEMBER_ABSENT,
    };
    use spectral_forge::editor::partial_overlay::{
        calm_seconds, collect_note_primitives, format_note_hover, frame_threshold_db, note_frame_threshold_db,
        paint_partial_overlay, CalmMarkers, NoteTrail, NotesLayers, OverlayGui, PartialsOverlaySettings, TrailHistory,
    };
    use spectral_forge::params::StereoLink;
    use std::sync::atomic::Ordering::Relaxed;

    const SR: f32 = 48_000.0;
    const FFT: u32 = 2048;

    fn rect() -> Rect {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 400.0))
    }

    fn note(id: u32, f0: f32, level: f32, members: &[(f32, f32)]) -> CompactNote {
        let mut n = CompactNote {
            id,
            f0_hz: f0,
            level_db: level,
            state: PartialState::Active,
            harmonic_count: members.len() as u8,
            ..CompactNote::EMPTY
        };
        for (i, &m) in members.iter().enumerate() {
            n.members[i] = m;
        }
        n
    }

    fn note_frame(hop: u64, notes: &[CompactNote]) -> OverlayNoteFrame {
        let mut f = Box::new(OverlayNoteFrame::EMPTY);
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = FFT;
        f.count = notes.len() as u16;
        for (i, n) in notes.iter().enumerate() {
            f.notes[i] = *n;
        }
        *f
    }

    /// Notes fed for `hops` hops, then `gap` empty hops. Returns the trail and Calm.
    fn fed(notes: &[CompactNote], hops: u64, gap: u64) -> (NoteTrail, CalmMarkers) {
        let mut t = NoteTrail::new();
        let mut cm = CalmMarkers::new();
        let calm_s = calm_seconds(32, 120.0);
        for hop in 1..=hops + gap {
            let f = note_frame(hop, if hop <= hops { notes } else { &[] });
            t.push(&f);
            cm.push_notes(&f, calm_s, note_frame_threshold_db(&f, -60.0));
        }
        (t, cm)
    }

    #[test]
    fn note_hover_format() {
        let mut n = note(3, 220.0, -12.0, &[]);
        n.harmonic_count = 8;
        assert_eq!(format_note_hover(&n), "A3 +0 c · 220.0 Hz · -12.0 dBFS · 8 harmonics · id 3 · active");
        // 261.0 Hz: midi = 69 + 12 log2(261/440) = 59.9586, so C4 and (59.9586 - 60) * 100 = -4.14 -> -4.
        let midi = 69.0 + 12.0 * (261.0f64 / 440.0).log2();
        assert_eq!(((midi - midi.round()) * 100.0).round() as i32, -4);
        let mut n = note(12, 261.0, -30.25, &[]);
        n.harmonic_count = 3;
        n.state = PartialState::Coasting;
        assert_eq!(format_note_hover(&n), "C4 -4 c · 261.0 Hz · -30.2 dBFS · 3 harmonics · id 12 · coasting");
        for (st, want) in [
            (PartialState::Born, "born"),
            (PartialState::Active, "active"),
            (PartialState::Coasting, "coasting"),
            (PartialState::Dying, "dying"),
        ] {
            n.state = st;
            assert!(format_note_hover(&n).ends_with(&format!("· {want}")));
        }
    }

    #[test]
    fn notes_view_hides_non_members() {
        // One note at 220 Hz with members at 220 and 440 Hz (the rest absent).
        let n = note(7, 220.0, -20.0, &[(220.0, -22.0), (440.0, -30.0), NOTE_MEMBER_ABSENT, (660.0, -200.0)]);
        let (trail, calm) = fed(&[n], 30, 0);
        let p = collect_note_primitives(rect(), &trail, &calm, -100.0, 0.0, 1.0);
        assert_eq!(p.outlines.len(), 1);
        assert_eq!(p.outlines[0].note.id, 7);
        assert!(p.outlines[0].live);
        let xs = |hz: f32| spectral_forge::editor::partial_overlay::freq_to_x(hz, rect(), SR / 2.0).unwrap();
        assert_eq!(p.dots.len(), 2, "absent members are skipped");
        let mut dx: Vec<f32> = p.dots.iter().map(|d| d.pos.x).collect();
        dx.sort_by(f32::total_cmp);
        assert!((dx[0] - xs(220.0)).abs() < 0.5 && (dx[1] - xs(440.0)).abs() < 0.5, "{dx:?}");
        assert!(p.dots.iter().all(|d| d.id == 7));
        // The trail is the note's f0 line only.
        assert!(!p.trail.is_empty());
        for s in &p.trail {
            assert!((s.p0.x - xs(220.0)).abs() < 0.5 && (s.p1.x - xs(220.0)).abs() < 0.5);
            assert_eq!(s.partial.id, 7);
        }
    }

    /// Paints through a headless egui context and returns the circles and line segments drawn.
    fn painted(settings: &PartialsOverlaySettings, partial: Option<(&TrailHistory, &CalmMarkers)>, notes: (&NoteTrail, &CalmMarkers)) -> (Vec<(egui::Pos2, f32, bool)>, usize) {
        let ctx = egui::Context::default();
        let empty = (TrailHistory::new(), CalmMarkers::new());
        let (pt, pc) = partial.unwrap_or((&empty.0, &empty.1));
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_partial_overlay(&painter, rect(), pt, pc, notes.0, notes.1, &mut NotesLayers::new(), None, settings, -100.0, 0.0);
        });
        let mut circles = Vec::new();
        let mut lines = 0;
        for cs in &out.shapes {
            match &cs.shape {
                Shape::Circle(c) => circles.push((c.center, c.radius, c.fill != egui::Color32::TRANSPARENT)),
                Shape::LineSegment { .. } => lines += 1,
                _ => {}
            }
        }
        (circles, lines)
    }

    #[test]
    fn paint_dispatches_on_view_and_never_draws_a_stale_partial_buffer() {
        // A stale partial buffer (a drawn 1 kHz partial and its trail) and a note buffer.
        let mut pt = TrailHistory::new();
        let mut pc = CalmMarkers::new();
        for hop in 1..=30u64 {
            let mut f = OverlayFrame::EMPTY;
            f.hop = hop;
            f.sample_rate = SR;
            f.fft_size = FFT;
            f.count = 1;
            f.tracks[0] = CompactPartial { id: 1, freq_hz: 1000.0, amp_db: -20.0, state: PartialState::Active };
            pt.push(&f);
            pc.push(&f, calm_seconds(32, 120.0), frame_threshold_db(&f, -60.0));
        }
        let n = note(7, 220.0, -20.0, &[(220.0, -22.0), (440.0, -30.0)]);
        let (nt, nc) = fed(&[n], 30, 0);
        let xs = |hz: f32| spectral_forge::editor::partial_overlay::freq_to_x(hz, rect(), SR / 2.0).unwrap();

        let notes_view = PartialsOverlaySettings { enabled: true, view: 1, ..Default::default() };
        let (circles, lines) = painted(&notes_view, Some((&pt, &pc)), (&nt, &nc));
        assert!(lines > 0, "note trail drawn");
        // One outline (radius 5, unfilled) and two member dots (radius 1.5, filled); nothing at 1 kHz.
        assert_eq!(circles.len(), 3, "{circles:?}");
        assert_eq!(circles.iter().filter(|c| c.1 == 5.0 && !c.2).count(), 1);
        assert_eq!(circles.iter().filter(|c| c.1 == 1.5 && c.2).count(), 2);
        assert!(circles.iter().all(|c| (c.0.x - xs(1000.0)).abs() > 1.0));

        // The Partials view draws the partial marker (radius 3) and no note.
        let partials_view = PartialsOverlaySettings { enabled: true, view: 0, ..Default::default() };
        let (circles, _) = painted(&partials_view, Some((&pt, &pc)), (&nt, &nc));
        assert_eq!(circles.len(), 1);
        assert_eq!(circles[0].1, 3.0);
        assert!((circles[0].0.x - xs(1000.0)).abs() < 0.5);
    }

    #[test]
    fn held_notes_draw_no_member_dots() {
        let n = note(7, 220.0, -20.0, &[(220.0, -22.0), (440.0, -30.0)]);
        // Live, then the note vanishes for 2 hops: held, just starting its 2 s linear fade.
        let (trail, calm) = fed(&[n], 30, 2);
        let p = collect_note_primitives(rect(), &trail, &calm, -100.0, 0.0, 1.0);
        assert_eq!(p.outlines.len(), 1, "held outline still drawn");
        assert!(!p.outlines[0].live);
        assert!(p.outlines[0].alpha > 0.97 && p.outlines[0].alpha < 1.0, "{}", p.outlines[0].alpha);
        assert!(p.dots.is_empty(), "stale members of a held note are not drawn");
        // Fading further: lower alpha, still outline only.
        let (trail, calm) = fed(&[n], 30, 60);
        let p = collect_note_primitives(rect(), &trail, &calm, -100.0, 0.0, 1.0);
        assert_eq!(p.outlines.len(), 1);
        assert!(p.outlines[0].alpha < 1.0 && p.outlines[0].alpha > 0.0, "{}", p.outlines[0].alpha);
        assert!(p.dots.is_empty());
        // While live, the same note has its dots.
        let (trail, calm) = fed(&[n], 30, 0);
        assert_eq!(collect_note_primitives(rect(), &trail, &calm, -100.0, 0.0, 1.0).dots.len(), 2);
    }

    #[test]
    fn note_markers_follow_axis_and_level_omit_rules() {
        // f0 below the display floor and an off-axis note are omitted like partial markers.
        let quiet = note(1, 220.0, -150.0, &[]);
        let low = note(2, 10.0, -20.0, &[]);
        let (trail, calm) = fed(&[quiet, low], 30, 0);
        assert!(collect_note_primitives(rect(), &trail, &calm, -100.0, 0.0, 1.0).outlines.is_empty());
    }

    fn open_gui(view: u8) -> (SharedState, OverlayGuiHandles, OverlayGui, PartialsOverlaySettings) {
        let sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = PartialsOverlaySettings { enabled: true, view, ..Default::default() };
        gui.update(&h, &mut s, StereoLink::Linked);
        (sh, h, gui, s)
    }

    #[test]
    fn view_reaches_the_audio_atomic_on_change_and_on_editor_open() {
        let (_sh, h, mut gui, mut s) = open_gui(1);
        assert_eq!(h.overlay_view.load(Relaxed), 1, "written on the first update (editor open)");
        s.view = 0;
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(h.overlay_view.load(Relaxed), 0);
        s.view = 1;
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(h.overlay_view.load(Relaxed), 1);
        // Re-opening the editor rewrites it from the saved settings.
        h.overlay_view.store(0, Relaxed);
        gui.on_editor_open();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(h.overlay_view.load(Relaxed), 1);
        // A corrupt saved value is Partials.
        s.view = 9;
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(s.view, 0);
        assert_eq!(h.overlay_view.load(Relaxed), 0);
    }

    #[test]
    fn note_tol_reaches_the_atomic_and_the_note_config() {
        use spectral_forge::dsp::partial_tracker::PartialTrackerBank;
        let sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        assert_eq!(h.notes_tol_cents.load(), 30.0, "default");
        let mut gui = OverlayGui::new();
        let mut s = PartialsOverlaySettings { note_tol_cents: 45.0, ..Default::default() };
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(h.notes_tol_cents.load(), 45.0);
        let mut bank = PartialTrackerBank::new();
        assert_eq!(bank.note_config().tol_cents, 30.0);
        bank.set_note_tol_cents(sh.note_tol_cents());
        assert_eq!(bank.note_config().tol_cents, 45.0);
        // Other tunables stay at their defaults.
        assert_eq!(bank.note_config().max_subharmonic, spectral_forge::dsp::note_tracker::NoteConfig::default().max_subharmonic);
        // Changed in the Tune panel: written on the next update; re-open rewrites it.
        s.note_tol_cents = 12.0;
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(h.notes_tol_cents.load(), 12.0);
        h.notes_tol_cents.store(30.0);
        gui.on_editor_open();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(h.notes_tol_cents.load(), 12.0);
    }

    #[test]
    fn note_tol_is_clamped_to_10_60() {
        use spectral_forge::dsp::partial_tracker::PartialTrackerBank;
        let sh = SharedState::new(2048, SR);
        let mut bank = PartialTrackerBank::new();
        for (raw, want) in [(5.0, 10.0), (99.0, 60.0), (10.0, 10.0), (60.0, 60.0), (f32::NAN, 30.0), (f32::INFINITY, 60.0)] {
            sh.notes_tol_cents.store(raw);
            bank.set_note_tol_cents(sh.note_tol_cents());
            assert_eq!(bank.note_config().tol_cents, want, "raw {raw}");
        }
        // The GUI clamps what it writes, too.
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = PartialsOverlaySettings { note_tol_cents: 99.0, ..Default::default() };
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!((s.note_tol_cents, h.notes_tol_cents.load()), (60.0, 60.0));
        s.note_tol_cents = 5.0;
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!((s.note_tol_cents, h.notes_tol_cents.load()), (10.0, 10.0));
    }

    #[test]
    fn notes_view_hover_hits_note_markers_and_respects_exclusions() {
        let (mut sh, h, mut gui, mut s) = open_gui(1);
        let n = note(3, 220.0, -12.0, &[(220.0, -14.0), (440.0, -20.0)]);
        for hop in 1..=30 {
            let mut f = note_frame(hop, &[n]);
            f.source = OverlaySource::Main0 as u8;
            sh.overlay_tx.push(OverlayItem::Notes(f)).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        let p = collect_note_primitives(rect(), &gui.note_trail, &gui.note_calm, -100.0, 0.0, 1.0);
        let pos = p.outlines[0].pos;
        let text = gui.hovered_text(rect(), pos, -100.0, 0.0, 1.0, 1);
        let t = text.unwrap();
        assert!(t.starts_with("A3 +0 c · 220.0 Hz · -12.0 dBFS · ") && t.ends_with(" · id 3 · active"), "{t}");
        // Within the hit radius (10 px) but off the member dot: still the note.
        assert!(gui.hovered_text(rect(), pos + egui::vec2(8.0, 0.0), -100.0, 0.0, 1.0, 1).is_some());
        assert!(gui.hovered_text(rect(), pos + egui::vec2(30.0, 30.0), -100.0, 0.0, 1.0, 1).is_none());
        // Notes hover is for the Notes view only; the Partials view reads partial markers (none here).
        assert!(gui.hovered_text(rect(), pos, -100.0, 0.0, 1.0, 0).is_none());
    }
}

// Note aurora Task 6: layer feeding, lifetime and wall-clock ageing.
mod note_layers {
    use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
    use spectral_forge::dsp::note_tracker::memory::TAU_BARS_S;
    use spectral_forge::dsp::partial_tracker::{
        CompactNote, OverlayItem, OverlayNoteFrame, OverlaySource, PartialState,
    };
    use spectral_forge::editor::partial_overlay::{
        calm_seconds, feed_note_memory, note_frame_threshold_db, should_wall_age, CalmMarkers, OverlayGui,
        PartialsOverlaySettings, WALL_AGE_AFTER_S,
    };
    use spectral_forge::params::StereoLink;

    const SR: f32 = 48_000.0;

    fn note_frame(hop: u64, fft: u32, notes: &[(u32, f32, f32)]) -> OverlayNoteFrame {
        let mut f = Box::new(OverlayNoteFrame::EMPTY);
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = fft;
        f.source = OverlaySource::Main0 as u8;
        f.count = notes.len() as u16;
        for (i, &(id, f0, lvl)) in notes.iter().enumerate() {
            f.notes[i] = CompactNote {
                id,
                f0_hz: f0,
                level_db: lvl,
                state: PartialState::Active,
                confidence: 0.9,
                ..CompactNote::EMPTY
            };
        }
        *f
    }

    fn settings() -> PartialsOverlaySettings {
        PartialsOverlaySettings { enabled: true, view: 1, source: OverlaySource::Main0 as u8, ..Default::default() }
    }

    /// Pushes `f` into a Calm and the memory the way `OverlayGui::update` does.
    fn feed(calm: &mut CalmMarkers, mem: &mut spectral_forge::dsp::note_tracker::NoteMemory, f: &OverlayNoteFrame) {
        let thr = note_frame_threshold_db(f, -60.0);
        calm.push_notes(f, calm_seconds(32, 120.0), thr);
        feed_note_memory(calm, f.hop, f.sample_rate, f.fft_size, thr, mem);
    }

    #[test]
    fn feed_adds_only_live_notes() {
        let mut calm = CalmMarkers::new();
        let mut mem = spectral_forge::dsp::note_tracker::NoteMemory::new();
        // A (220 Hz, midi 57) and E (330 Hz, midi 64) both sound for 40 hops.
        for hop in 1..=40 {
            feed(&mut calm, &mut mem, &note_frame(hop, 2048, &[(1, 220.0, -20.0), (2, 330.0, -20.0)]));
        }
        assert!(mem.bin(57).unwrap().acc > 0.0 && mem.bin(64).unwrap().acc > 0.0);
        // Note 1 vanishes (held, fading, not live); note 2 stays.
        let (a0, e0) = (mem.bin(57).unwrap().acc, mem.bin(64).unwrap().acc);
        feed(&mut calm, &mut mem, &note_frame(41, 2048, &[(2, 330.0, -20.0)]));
        assert_eq!(calm.visible_notes().count(), 2, "the vanished note is still drawn (held)");
        let (a1, e1) = (mem.bin(57).unwrap().acc, mem.bin(64).unwrap().acc);
        let decay = (-(512.0 / SR) / TAU_BARS_S).exp();
        assert!((a1 - a0 * decay).abs() < 1e-6, "held note only decays: {a0} -> {a1}");
        assert!(e1 > e0 * decay, "the live note still gains: {e0} -> {e1}");
    }

    #[test]
    fn feed_uses_smoothed_pitch() {
        let mut calm = CalmMarkers::new();
        let mut mem = spectral_forge::dsp::note_tracker::NoteMemory::new();
        for hop in 1..=40 {
            feed(&mut calm, &mut mem, &note_frame(hop, 2048, &[(1, 220.0, -20.0)]));
        }
        // One hop at an octave and a fifth up: the Calm median keeps the memory at 220 Hz.
        feed(&mut calm, &mut mem, &note_frame(41, 2048, &[(1, 660.0, -20.0)]));
        for hop in 42..=44 {
            feed(&mut calm, &mut mem, &note_frame(hop, 2048, &[(1, 220.0, -20.0)]));
        }
        for midi in 16..=135 {
            if midi == 57 {
                assert!(mem.strength(midi) > 0.0);
            } else {
                assert_eq!(mem.strength(midi), 0.0, "midi {midi}");
            }
        }
    }

    #[test]
    fn view_switch_keeps_layers_but_reset_clears() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        gui.update(&h, &mut s, StereoLink::Linked);
        for hop in 1..=40 {
            sh.overlay_tx.push(OverlayItem::Notes(note_frame(hop, 2048, &[(7, 220.0, -20.0)]))).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        let before = gui.layers.memory.strength(57);
        assert!(before > 0.0);
        // Notes -> Partials: the views clear, the layers stay.
        let mut pf = spectral_forge::dsp::partial_tracker::OverlayFrame::EMPTY;
        pf.hop = 41;
        pf.sample_rate = SR;
        pf.fft_size = 2048;
        sh.overlay_tx.push(OverlayItem::Partials(pf)).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert!(gui.note_calm.hop().is_none());
        assert!(gui.layers.memory.strength(57) > 0.0, "a view switch keeps the memory");
        // ... and back to Notes.
        sh.overlay_tx.push(OverlayItem::Notes(note_frame(42, 2048, &[(7, 220.0, -20.0)]))).ok().unwrap();
        gui.update(&h, &mut s, StereoLink::Linked);
        assert!(gui.layers.memory.strength(57) > 0.0);
        // A source change is a reset: layers clear.
        s.source = OverlaySource::Main1 as u8;
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(gui.layers.memory.strength(57), 0.0);
        assert!(gui.layers.key.is_none() && gui.layers.chord.is_empty());
    }

    #[test]
    fn fft_change_clears_memory() {
        let mut calm = CalmMarkers::new();
        let mut mem = spectral_forge::dsp::note_tracker::NoteMemory::new();
        for hop in 1..=40 {
            feed(&mut calm, &mut mem, &note_frame(hop, 2048, &[(1, 220.0, -20.0)]));
        }
        assert!(mem.strength(57) > 0.0);
        feed(&mut calm, &mut mem, &note_frame(41, 4096, &[(1, 440.0, -20.0)]));
        assert_eq!(mem.strength(57), 0.0, "the 2048 memory is gone after the FFT size change");
    }

    #[test]
    fn not_fed_ages_by_wall_clock() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        gui.update(&h, &mut s, StereoLink::Linked);
        for hop in 1..=40 {
            sh.overlay_tx.push(OverlayItem::Notes(note_frame(hop, 2048, &[(7, 220.0, -20.0)]))).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        let s0 = gui.layers.memory.strength(57);
        assert!(s0 > 0.0);
        gui.age_layers(0.5);
        let acc0 = -(1.0 - s0).ln();
        let acc1 = -(1.0 - gui.layers.memory.strength(57)).ln();
        let want = (-0.5f32 / TAU_BARS_S).exp();
        assert!((acc1 / acc0 / want - 1.0).abs() < 0.05, "ratio {} want {want}", acc1 / acc0);
    }

    #[test]
    fn update_without_frames_leaves_fresh_memory_alone() {
        let sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        for _ in 0..3 {
            gui.update(&h, &mut s, StereoLink::Linked);
        }
        s.enabled = false;
        for _ in 0..3 {
            gui.update(&h, &mut s, StereoLink::Linked);
        }
        assert!((16..=135).all(|m| gui.layers.memory.strength(m) == 0.0));
        assert!(gui.layers.key.is_none() && gui.layers.chord.is_empty());
    }

    fn acc57(gui: &OverlayGui) -> f32 {
        gui.layers.memory.bin(57).unwrap().acc
    }

    fn feed_gui(gui: &mut OverlayGui, sh: &mut SharedState, h: &OverlayGuiHandles, s: &mut PartialsOverlaySettings, hops: std::ops::RangeInclusive<u64>, fft: u32) {
        for hop in hops {
            sh.overlay_tx.push(OverlayItem::Notes(note_frame(hop, fft, &[(7, 220.0, -20.0)]))).ok().unwrap();
        }
        gui.update(h, s, StereoLink::Linked);
    }

    #[test]
    fn wall_age_rule() {
        assert!(WALL_AGE_AFTER_S > 0.2 && WALL_AGE_AFTER_S <= 0.3);
        assert!(!should_wall_age(0.0));
        assert!(!should_wall_age(WALL_AGE_AFTER_S - 0.01));
        assert!(should_wall_age(WALL_AGE_AFTER_S));
        assert!(should_wall_age(5.0));
        assert!(should_wall_age(f32::INFINITY));
    }

    #[test]
    fn partials_view_gap_ages_once() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        gui.update(&h, &mut s, StereoLink::Linked);
        feed_gui(&mut gui, &mut sh, &h, &mut s, 1..=40, 2048);
        let a0 = acc57(&gui);
        assert!(a0 > 0.0);
        // Partials view for 260 hops (about 2.8 s of hops), during which the GUI ages by
        // wall clock (3 s, supplied directly).
        let mut pf = spectral_forge::dsp::partial_tracker::OverlayFrame::EMPTY;
        pf.sample_rate = SR;
        pf.fft_size = 2048;
        for hop in 41..=300 {
            pf.hop = hop;
            sh.overlay_tx.push(OverlayItem::Partials(pf)).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        gui.age_layers(3.0);
        // Back to Notes: the hop gap must not age the memory a second time.
        feed_gui(&mut gui, &mut sh, &h, &mut s, 301..=301, 2048);
        let ratio = acc57(&gui) / a0;
        let once = (-3.0f32 / TAU_BARS_S).exp();
        assert!((ratio / once - 1.0).abs() < 0.05, "decayed by {ratio}, once = {once}");
    }

    #[test]
    fn steady_notes_view_decays_by_hops_only() {
        for fft in [2048u32, 16384] {
            let mut sh = SharedState::new(fft as usize, SR);
            let h = OverlayGuiHandles::from_shared(&sh);
            let mut gui = OverlayGui::new();
            let mut s = settings();
            gui.update(&h, &mut s, StereoLink::Linked);
            let dt = (fft / 4) as f32 / SR;
            let warm = (4.0 / dt) as u64;
            feed_gui(&mut gui, &mut sh, &h, &mut s, 1..=warm.min(400), fft);
            let a0 = acc57(&gui);
            assert!(a0 > 0.0);
            // 10 s of empty note frames (the note is held, adds nothing), drained in small
            // batches with empty GUI frames in between.
            let last = warm.min(400);
            let n = (10.0 / dt).round() as u64;
            let mut hop = last;
            let mut left = n;
            while left > 0 {
                let batch = left.min(3);
                for _ in 0..batch {
                    hop += 1;
                    sh.overlay_tx.push(OverlayItem::Notes(note_frame(hop, fft, &[]))).ok().unwrap();
                }
                gui.update(&h, &mut s, StereoLink::Linked);
                gui.update(&h, &mut s, StereoLink::Linked);
                gui.update(&h, &mut s, StereoLink::Linked);
                left -= batch;
            }
            let secs = n as f32 * dt;
            let ratio = acc57(&gui) / a0;
            let want = (-secs / TAU_BARS_S).exp();
            assert!((ratio / want - 1.0).abs() < 0.05, "fft {fft}: decayed by {ratio}, want {want}");
        }
    }

    #[test]
    fn reenabling_keeps_layers_and_source_change_clears() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        gui.update(&h, &mut s, StereoLink::Linked);
        feed_gui(&mut gui, &mut sh, &h, &mut s, 1..=40, 2048);
        let a0 = acc57(&gui);
        assert!(a0 > 0.0);
        s.enabled = false;
        gui.update(&h, &mut s, StereoLink::Linked);
        gui.age_layers(2.0);
        s.enabled = true;
        gui.update(&h, &mut s, StereoLink::Linked);
        let a1 = acc57(&gui);
        let want = a0 * (-2.0f32 / TAU_BARS_S).exp();
        assert!(a1 > 0.0, "re-enabling keeps the memory");
        assert!((a1 / want - 1.0).abs() < 0.05, "{a1} vs {want}");
        assert!(gui.note_calm.hop().is_none(), "the trail and Calm still reset on re-enable");
        // A source change clears it.
        s.source = OverlaySource::Main1 as u8;
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!(gui.layers.memory.strength(57), 0.0);
    }

    // ---- Final fix wave: end to end, reopen ageing, stopped-host refresh ----

    const A3: f32 = 220.0;
    const C4: f32 = 261.6256;
    const E4: f32 = 329.6276;

    fn triad_frame(hop: u64) -> OverlayNoteFrame {
        note_frame(hop, 2048, &[(1, A3, -20.0), (2, C4, -20.0), (3, E4, -20.0)])
    }

    /// Feeds `hops` triad frames starting after `from` in batches the ring holds.
    fn feed_triad(gui: &mut OverlayGui, sh: &mut SharedState, h: &OverlayGuiHandles, s: &mut PartialsOverlaySettings, from: u64, hops: u64) {
        let mut hop = from;
        while hop < from + hops {
            for _ in 0..20.min(from + hops - hop) {
                hop += 1;
                sh.overlay_tx.push(OverlayItem::Notes(triad_frame(hop))).ok().unwrap();
            }
            gui.update(h, s, StereoLink::Linked);
        }
    }

    #[test]
    fn held_a_minor_triad_reaches_key_and_chord_through_update() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        gui.update(&h, &mut s, StereoLink::Linked);
        // Three note frames: below the 4-frame estimate cadence, nothing is shown yet.
        feed_triad(&mut gui, &mut sh, &h, &mut s, 0, 3);
        assert!(gui.layers.key.is_none() && gui.layers.chord.is_empty());
        // Hold it for 4 s (about 375 hops): the chord and the key are Am / A minor.
        feed_triad(&mut gui, &mut sh, &h, &mut s, 3, 372);
        let chord = gui.layers.chord.best().expect("a chord is shown after the dwell");
        assert_eq!((chord.root_pc, chord.quality), (9, spectral_forge::dsp::note_tracker::harmony::Quality::Min), "{chord:?}");
        let key = gui.layers.key.expect("a key is shown");
        assert_eq!((key.tonic_pc, key.name().as_str(), key.decided), (9, "A minor", false), "{key:?}");
    }

    #[test]
    fn chord_follows_a_change_while_the_key_keeps_the_history() {
        use spectral_forge::dsp::note_tracker::harmony::Quality;
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        gui.update(&h, &mut s, StereoLink::Linked);
        feed_triad(&mut gui, &mut sh, &h, &mut s, 0, 375);
        // C major (C E G) for 2 s: the label has moved to C well before the bars forgot Am.
        let mut hop = 375u64;
        for _ in 0..(2.0 / (512.0 / SR)) as u64 / 20 {
            for _ in 0..20 {
                hop += 1;
                sh.overlay_tx
                    .push(OverlayItem::Notes(note_frame(hop, 2048, &[(2, C4, -20.0), (3, E4, -20.0), (4, 391.9954, -20.0)])))
                    .ok()
                    .unwrap();
            }
            gui.update(&h, &mut s, StereoLink::Linked);
        }
        let c = gui.layers.chord.best().expect("a chord");
        assert_eq!((c.root_pc, c.quality), (0, Quality::Maj), "{c:?}");
        assert!(gui.layers.memory.strength(57) > 0.2, "the bars still remember A3");
    }

    #[test]
    fn age_layers_refreshes_key_and_chord_so_a_stopped_host_clears_them() {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        gui.update(&h, &mut s, StereoLink::Linked);
        feed_triad(&mut gui, &mut sh, &h, &mut s, 0, 375);
        assert!(gui.layers.key.is_some() && !gui.layers.chord.is_empty());
        // No more note frames: only the wall-clock ageing runs.
        // 270 s = 4.5 key windows (the old 90 s of a 20 s window): the histogram is down to ~1 %.
        for _ in 0..3 {
            gui.age_layers(90.0);
        }
        assert!(gui.layers.key.is_none(), "{:?}", gui.layers.key);
        assert!(gui.layers.chord.is_empty());
    }

    #[test]
    fn wall_age_cap_is_long_only_for_the_first_update_after_open() {
        use spectral_forge::editor::partial_overlay::{wall_age_cap, WALL_AGE_CAP_S};
        assert_eq!(wall_age_cap(false, 60.0), WALL_AGE_CAP_S);
        assert_eq!(WALL_AGE_CAP_S, 1.0);
        assert_eq!(wall_age_cap(true, 60.0), spectral_forge::dsp::note_tracker::memory::TAU_KEY_S);
        assert_eq!(wall_age_cap(true, 300.0), 300.0);
    }

    #[test]
    fn a_key_window_removes_the_bars_but_leaves_key_evidence() {
        use spectral_forge::editor::theme as th;
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        gui.update(&h, &mut s, StereoLink::Linked);
        feed_gui(&mut gui, &mut sh, &h, &mut s, 1..=40, 2048);
        let hist0 = gui.layers.memory.pitch_class_histogram()[9];
        assert!(gui.layers.memory.strength(57) > th::PARTIAL_BAR_S_MIN);
        // One key window (60 s): the bar (3 s tau) is gone, the key histogram is down to 1/e.
        gui.age_layers(spectral_forge::dsp::note_tracker::memory::TAU_KEY_S);
        assert!(gui.layers.memory.strength(57) < th::PARTIAL_BAR_S_MIN, "the bar is gone");
        let hist1 = gui.layers.memory.pitch_class_histogram()[9];
        assert!(hist1 > 0.0 && (hist1 / hist0 - (-1.0f32).exp()).abs() < 0.01, "{hist1} vs {hist0}");
    }

    #[test]
    fn first_update_after_the_editor_opens_ages_by_the_real_gap() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings();
        gui.update_at(t0, &h, &mut s, StereoLink::Linked);
        for hop in 1..=40 {
            sh.overlay_tx.push(OverlayItem::Notes(note_frame(hop, 2048, &[(7, A3, -20.0)]))).ok().unwrap();
        }
        gui.update_at(t0, &h, &mut s, StereoLink::Linked);
        let a0 = acc57(&gui);
        assert!(a0 > 0.0);
        // The editor is closed for 90 s, then reopened: one update ages by TAU_KEY_S (60 s, the
        // cap), not by the whole 90 s and not by 1 s.
        gui.on_editor_open();
        gui.update_at(t0 + Duration::from_secs(90), &h, &mut s, StereoLink::Linked);
        let a1 = acc57(&gui);
        let want = a0 * (-spectral_forge::dsp::note_tracker::memory::TAU_KEY_S / TAU_BARS_S).exp();
        assert!((a1 / want - 1.0).abs() < 0.05, "{a1} vs {want} (a0 {a0})");
        // The next stall is a normal frame: one second at most.
        gui.update_at(t0 + Duration::from_secs(150), &h, &mut s, StereoLink::Linked);
        let a2 = acc57(&gui);
        let want2 = a1 * (-1.0f32 / TAU_BARS_S).exp();
        assert!((a2 / want2 - 1.0).abs() < 0.05, "{a2} vs {want2}");
        // And a fed frame afterwards does not age the span a second time.
        sh.overlay_tx.push(OverlayItem::Notes(note_frame(5000, 2048, &[]))).ok().unwrap();
        gui.update_at(t0 + Duration::from_secs(151), &h, &mut s, StereoLink::Linked);
        let a3 = acc57(&gui);
        let want3 = a2 * (-(512.0 / SR) / TAU_BARS_S).exp();
        assert!((a3 / want3 - 1.0).abs() < 0.05, "{a3} vs {want3}");
    }
}

// ---- Note aurora Task 7: bars from the pitch memory (§5.3) ----

mod aurora_bars {
    use nih_plug_egui::egui::{self, pos2, Rect, Shape};
    use spectral_forge::dsp::note_tracker::memory::{freq_of_midi, MEMORY_MIDI_MAX, MEMORY_MIDI_MIN};
    use spectral_forge::dsp::note_tracker::NoteMemory;
    use spectral_forge::dsp::partial_tracker::{
        CompactNote, OverlayNoteFrame, OverlaySource, PartialState,
    };
    use spectral_forge::editor::partial_colors::HueMode;
    use spectral_forge::editor::partial_overlay::{
        calm_seconds, collect_aurora_bars, collect_note_primitives, freq_to_x, note_frame_threshold_db,
        paint_aurora_bars, paint_partial_overlay, AuroraBar, CalmMarkers, NoteTrail, NotesLayers,
        PartialsOverlaySettings, TrailHistory,
    };

    const SR: f32 = 48_000.0;
    const FFT: u32 = 2048;
    const DB_MIN: f32 = -100.0;
    const DB_MAX: f32 = 0.0;

    fn rect() -> Rect {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 400.0))
    }

    fn note(id: u32, f0: f32, level: f32) -> CompactNote {
        CompactNote {
            id,
            f0_hz: f0,
            level_db: level,
            state: PartialState::Active,
            ..CompactNote::EMPTY
        }
    }

    fn note_frame(hop: u64, notes: &[CompactNote]) -> OverlayNoteFrame {
        let mut f = Box::new(OverlayNoteFrame::EMPTY);
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = FFT;
        f.source = OverlaySource::Main0 as u8;
        f.count = notes.len() as u16;
        for (i, n) in notes.iter().enumerate() {
            f.notes[i] = *n;
        }
        *f
    }

    /// Notes fed for `hops` hops, then `gap` empty hops.
    fn fed(notes: &[CompactNote], hops: u64, gap: u64) -> (NoteTrail, CalmMarkers) {
        let mut t = NoteTrail::new();
        let mut cm = CalmMarkers::new();
        let calm_s = calm_seconds(32, 120.0);
        for hop in 1..=hops + gap {
            let f = note_frame(hop, if hop <= hops { notes } else { &[] });
            t.push(&f);
            cm.push_notes(&f, calm_s, note_frame_threshold_db(&f, -60.0));
        }
        (t, cm)
    }

    fn mem_with(freq: f32, level: f32, conf: f32, adds: usize) -> NoteMemory {
        let mut m = NoteMemory::new();
        for _ in 0..adds {
            m.add(freq, level, conf, 1.0, 0.05);
        }
        m
    }

    fn bars(mem: &NoteMemory, calm: &CalmMarkers) -> Vec<AuroraBar> {
        let mut out = Vec::new();
        collect_aurora_bars(rect(), mem, calm, DB_MIN, DB_MAX, 1.0, 0.8, &mut out);
        out
    }

    #[test]
    fn bar_for_known_note() {
        let mem = mem_with(220.0, -20.0, 1.0, 200);
        let (trail, calm) = fed(&[note(1, 220.0, -20.0)], 30, 0);
        let b = bars(&mem, &calm);
        assert_eq!(b.len(), 1, "{b:?}");
        assert_eq!(b[0].midi, 57);
        let x = freq_to_x(220.0, rect(), SR / 2.0).unwrap();
        assert!((b[0].x - x).abs() < 0.01, "{} vs {x}", b[0].x);
        let prim = collect_note_primitives(rect(), &trail, &calm, DB_MIN, DB_MAX, 1.0);
        assert!((b[0].y_centre - prim.outlines[0].pos.y).abs() < 0.5);
        assert!(b[0].half_len > 0.0 && b[0].half_len <= rect().height() / 2.0);
        assert!(b[0].live_cents.is_some());
    }

    #[test]
    fn longer_for_louder_and_more_certain() {
        let calm = fed(&[note(1, 220.0, -20.0)], 30, 0).1;
        let strong = bars(&mem_with(220.0, -20.0, 1.0, 200), &calm)[0];
        let weak_strength = bars(&mem_with(220.0, -20.0, 1.0, 12), &calm)[0];
        let unsure = bars(&mem_with(220.0, -20.0, 0.2, 200), &calm)[0];
        assert!(strong.half_len > weak_strength.half_len, "{} {}", strong.half_len, weak_strength.half_len);
        assert!(strong.half_len > unsure.half_len, "{} {}", strong.half_len, unsure.half_len);
        assert!(strong.brightness > weak_strength.brightness);
        assert!(strong.strength > weak_strength.strength);
    }

    #[test]
    fn no_bar_below_s_min() {
        let calm = fed(&[note(1, 220.0, -20.0)], 30, 0).1;
        // 1 add of 0.05 weight-seconds: strength about 0.049 < 0.05.
        assert!(bars(&mem_with(220.0, -20.0, 1.0, 1), &calm).is_empty());
        // Silence: nothing in the memory, nothing in the calm; and an empty memory with a calm.
        assert!(bars(&NoteMemory::new(), &CalmMarkers::new()).is_empty());
        assert!(bars(&NoteMemory::new(), &calm).is_empty());
    }

    #[test]
    fn bar_for_non_live_bin_uses_last_level() {
        let mem = mem_with(220.0, -20.0, 1.0, 200);
        let (_, live) = fed(&[note(1, 220.0, -20.0)], 30, 0);
        let (_, gone) = fed(&[note(1, 220.0, -20.0)], 30, 40);
        let a = bars(&mem, &live)[0];
        let b = bars(&mem, &gone);
        assert_eq!(b.len(), 1);
        assert!((b[0].x - a.x).abs() < 0.01);
        assert!(b[0].live_cents.is_none(), "a held note is not live");
        // The bin's last level (-20 dB) places the bar: the same y as the live bar at -20 dB.
        assert!((b[0].y_centre - a.y_centre).abs() < 1.0, "{} vs {}", b[0].y_centre, a.y_centre);
        assert_eq!(b[0].level_db, -20.0);
        // No calm at all (e.g. after a view switch): the memory alone still draws its bar.
        let mut m = NoteMemory::new();
        m.begin_hop(1, SR, FFT);
        for _ in 0..200 {
            m.add(220.0, -30.0, 1.0, 1.0, 0.05);
        }
        let c = bars(&m, &CalmMarkers::new());
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].level_db, -30.0);
    }

    #[test]
    fn off_axis_bins_have_no_bar() {
        // The lowest and highest remembered semitones are on the axis (20 Hz .. 20 001 Hz).
        let mut mem = NoteMemory::new();
        for midi in MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX {
            for _ in 0..200 {
                mem.add(freq_of_midi(midi), -30.0, 1.0, 1.0, 0.05);
            }
        }
        for sr in [8_000.0f32, 48_000.0, 96_000.0] {
            let mut m2 = NoteMemory::new();
            m2.begin_hop(1, sr, FFT);
            for midi in MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX {
                for _ in 0..200 {
                    m2.add(freq_of_midi(midi), -30.0, 1.0, 1.0, 0.05);
                }
            }
            let b = bars(&m2, &CalmMarkers::new());
            assert!(!b.is_empty() && b.len() <= 120);
            for bar in &b {
                assert!(bar.x >= rect().left() && bar.x <= rect().right());
                assert!(freq_to_x(freq_of_midi(bar.midi), rect(), (sr / 2.0).max(20_001.0)).is_some());
            }
        }
        assert_eq!(bars(&mem, &CalmMarkers::new()).len(), 0, "no sample rate known: nothing is placed");
        // Non-finite and off-range input never makes a bar or a panic.
        let mut bad = NoteMemory::new();
        for f in [f32::NAN, 0.0, -5.0, 1.0, 1.0e9] {
            bad.add(f, -20.0, 1.0, 1.0, 0.05);
        }
        assert!(bars(&bad, &fed(&[note(1, 220.0, -20.0)], 30, 0).1).is_empty());
    }

    #[test]
    fn bars_stay_inside_rect() {
        let calm = fed(&[note(1, 880.0, 0.0), note(2, 110.0, 6.0)], 30, 0).1;
        let mut mem = mem_with(880.0, 0.0, 1.0, 400);
        for _ in 0..400 {
            mem.add(110.0, 6.0, 1.0, 1.0, 0.05);
        }
        let b = bars(&mem, &calm);
        assert_eq!(b.len(), 2);
        for bar in &b {
            assert!(bar.half_len > 0.0);
            assert!(bar.y_centre - bar.half_len >= rect().top() - 1e-3, "{bar:?}");
            assert!(bar.y_centre + bar.half_len <= rect().bottom() + 1e-3, "{bar:?}");
        }
        // A quiet note near the floor sits low but still inside.
        let mut quiet = NoteMemory::new();
        quiet.begin_hop(1, SR, FFT);
        for _ in 0..200 {
            quiet.add(220.0, -99.0, 1.0, 1.0, 0.05);
        }
        let low = bars(&quiet, &CalmMarkers::new());
        assert_eq!(low.len(), 1);
        assert!(low[0].y_centre + low[0].half_len <= rect().bottom() + 1e-3);
    }

    #[test]
    fn bar_colour_is_pitch_class_whatever_hue_mode() {
        // The bars take no hue-mode input at all: the hue is the semitone's pitch-class hue.
        let calm = fed(&[note(1, 220.0, -20.0), note(2, 261.63, -20.0)], 30, 0).1;
        let mut mem = mem_with(220.0, -20.0, 1.0, 200);
        for _ in 0..200 {
            mem.add(261.63, -20.0, 1.0, 1.0, 0.05);
        }
        let b = bars(&mem, &calm);
        assert_eq!(b.len(), 2);
        for bar in &b {
            let want = HueMode::PitchClass.hue(0, freq_of_midi(bar.midi));
            assert!((bar.hue_deg - want).abs() < 1e-3, "{} vs {want}", bar.hue_deg);
        }
        assert!((b[0].hue_deg - b[1].hue_deg).abs() > 1.0, "different pitch classes differ");
    }

    fn mesh_count(bars: &[AuroraBar]) -> (usize, usize) {
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_aurora_bars(&painter, bars, rect(), DB_MIN, DB_MAX, None);
        });
        let mut meshes = 0;
        let mut verts = 0;
        for cs in &out.shapes {
            if let Shape::Mesh(m) = &cs.shape {
                meshes += 1;
                verts += m.vertices.len();
                assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
            }
        }
        (meshes, verts)
    }

    #[test]
    fn paint_aurora_bars_builds_meshes_without_panic() {
        let calm = fed(&[note(1, 220.0, -20.0)], 30, 0).1;
        let one = bars(&mem_with(220.0, -20.0, 1.0, 200), &calm);
        assert_eq!(mesh_count(&[]), (0, 0));
        let (m1, v1) = mesh_count(&one);
        assert_eq!(m1, 1);
        assert!(v1 > 50);
        let many: Vec<AuroraBar> = (0..120).map(|i| AuroraBar { midi: 16 + i, ..one[0] }).collect();
        assert_eq!(mesh_count(&many).0, 120);
        // Degenerate bars (zero length, NaN) do not panic.
        let mut weird = one[0];
        weird.half_len = 0.0;
        let mut nan = one[0];
        nan.y_centre = f32::NAN;
        let _ = mesh_count(&[weird, nan]);
    }

    #[test]
    fn bars_are_painted_first_and_only_when_enabled() {
        let calm = fed(&[note(1, 220.0, -20.0)], 30, 0);
        let mut layers = NotesLayers::new();
        layers.memory = mem_with(220.0, -20.0, 1.0, 200);
        let mut run = |show_bars: bool| {
            let s = PartialsOverlaySettings { enabled: true, view: 1, show_bars, ..Default::default() };
            let ctx = egui::Context::default();
            let empty = (TrailHistory::new(), CalmMarkers::new());
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_partial_overlay(
                    &painter, rect(), &empty.0, &empty.1, &calm.0, &calm.1, &mut layers, None, &s, DB_MIN, DB_MAX,
                );
            });
            out.shapes.into_iter().map(|c| c.shape).collect::<Vec<_>>()
        };
        let on = run(true);
        let off = run(false);
        assert!(matches!(on[0], Shape::Mesh(_)), "bars come first");
        assert_eq!(on.iter().filter(|s| matches!(s, Shape::Mesh(_))).count(), 1);
        assert_eq!(off.iter().filter(|s| matches!(s, Shape::Mesh(_))).count(), 0);
        assert!(on.len() > off.len() && on[1..].len() == off.len());
    }

    #[test]
    fn bar_buffer_is_reused_across_frames() {
        let calm = fed(&[note(1, 220.0, -20.0), note(2, 330.0, -25.0), note(3, 440.0, -30.0)], 30, 0);
        let mut layers = NotesLayers::new();
        for f in [220.0, 330.0, 440.0] {
            for _ in 0..200 {
                layers.memory.add(f, -20.0, 1.0, 1.0, 0.05);
            }
        }
        let s = PartialsOverlaySettings { enabled: true, view: 1, ..Default::default() };
        let empty = (TrailHistory::new(), CalmMarkers::new());
        let frame = |layers: &mut NotesLayers| {
            let ctx = egui::Context::default();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_partial_overlay(
                    &painter, rect(), &empty.0, &empty.1, &calm.0, &calm.1, layers, None, &s, DB_MIN, DB_MAX,
                );
            });
            let b = &layers.bar_scratch;
            (b.capacity(), b.as_ptr(), b.iter().map(|x| (x.midi, x.x, x.y_centre, x.half_len)).collect::<Vec<_>>())
        };
        let first = frame(&mut layers);
        let second = frame(&mut layers);
        assert_eq!(first.2.len(), 3);
        assert_eq!((first.0, first.1), (second.0, second.1), "no reallocation between frames");
        assert!(first.0 >= 120);
        assert_eq!(first.2, second.2, "same bars when nothing changed");
    }
}

// ---- Note aurora Task 8: bar hover (§5.3) ----

mod bar_hover {
    use nih_plug_egui::egui::{self, pos2, Rect};
    use spectral_forge::dsp::note_tracker::memory::MEMORY_BINS;
    use spectral_forge::dsp::note_tracker::NoteMemory;
    use spectral_forge::dsp::partial_tracker::{CompactNote, OverlayNoteFrame, OverlaySource, PartialState};
    use spectral_forge::editor::partial_overlay::{
        calm_seconds, collect_note_markers, format_bar_hover, hit_test_bar,
        note_frame_threshold_db, paint_partial_overlay, AuroraBar, OverlayGui, PartialsOverlaySettings,
    };
    use spectral_forge::params::StereoLink;

    const SR: f32 = 48_000.0;
    const DB_MIN: f32 = -100.0;
    const DB_MAX: f32 = 0.0;

    fn rect() -> Rect {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 400.0))
    }

    fn bar(midi: i32, x: f32, y: f32, half_len: f32) -> AuroraBar {
        AuroraBar {
            midi,
            x,
            y_centre: y,
            half_len,
            half_w: 8.0,
            strength: 0.62,
            brightness: 1.0,
            live_cents: None,
            hue_deg: 0.0,
            level_db: -20.0,
        }
    }

    #[test]
    fn hit_test_bar_skips_the_bars_the_painter_skips() {
        let r = rect();
        let bad = [
            bar(57, 100.0, 200.0, 0.0),
            bar(57, 100.0, 200.0, -3.0),
            bar(57, 100.0, 200.0, f32::NAN),
            bar(57, f32::NAN, 200.0, 50.0),
            bar(57, 100.0, f32::NAN, 50.0),
            bar(57, f32::INFINITY, 200.0, 50.0),
            AuroraBar { half_w: 0.0, ..bar(57, 100.0, 200.0, 50.0) },
            AuroraBar { half_w: f32::NAN, ..bar(57, 100.0, 200.0, 50.0) },
            AuroraBar { half_w: f32::INFINITY, ..bar(57, 100.0, 200.0, 50.0) },
        ];
        for b in bad {
            assert_eq!(hit_test_bar(pos2(100.0, 200.0), &[b], r), None, "{b:?}");
        }
        // A drawn bar next to a skipped one at the same x still answers.
        let both = [bar(57, 100.0, 200.0, 0.0), bar(58, 102.0, 200.0, 20.0)];
        assert_eq!(hit_test_bar(pos2(100.0, 200.0), &both, r), Some(1));
    }

    #[test]
    fn format_bar_hover_with_and_without_cents() {
        assert_eq!(format_bar_hover(57, Some(4.0), 0.62), "A3 · +4 c · strength 0.62");
        assert_eq!(format_bar_hover(57, None, 0.62), "A3 · strength 0.62");
        assert_eq!(format_bar_hover(60, Some(-12.4), 1.0), "C4 · -12 c · strength 1.00");
        assert_eq!(format_bar_hover(61, Some(-0.2), 0.05), "C#4 · +0 c · strength 0.05");
        assert_eq!(format_bar_hover(23, None, 0.5), "B0 · strength 0.50");
    }

    #[test]
    fn bar_hit_anywhere_along_the_column() {
        let b = [bar(57, 100.0, 200.0, 80.0)];
        let r = rect();
        // Top quarter of the column.
        assert_eq!(hit_test_bar(pos2(100.0, 200.0 - 60.0), &b, r), Some(0));
        assert_eq!(hit_test_bar(pos2(103.0, 200.0 + 70.0), &b, r), Some(0));
        // Sideways exactly the bar's drawn half-width (8 px here).
        assert_eq!(hit_test_bar(pos2(100.0 + 8.0, 200.0), &b, r), Some(0));
        assert_eq!(hit_test_bar(pos2(100.0 + 8.1, 200.0), &b, r), None);
        // 30 px beside: miss. Beyond the length: miss.
        assert_eq!(hit_test_bar(pos2(130.0, 200.0), &b, r), None);
        assert_eq!(hit_test_bar(pos2(100.0, 200.0 - 81.0), &b, r), None);
        // Outside the rect: miss.
        assert_eq!(hit_test_bar(pos2(100.0, 200.0), &b, Rect::from_min_max(pos2(300.0, 0.0), pos2(800.0, 400.0))), None);
        // Several: the nearest by |dx|.
        let two = [bar(57, 100.0, 200.0, 80.0), bar(58, 108.0, 200.0, 80.0)];
        assert_eq!(hit_test_bar(pos2(105.0, 200.0), &two, r), Some(1));
        assert_eq!(hit_test_bar(pos2(101.0, 200.0), &two, r), Some(0));
    }

    fn note(id: u32, f0: f32, level: f32) -> CompactNote {
        CompactNote { id, f0_hz: f0, level_db: level, state: PartialState::Active, ..CompactNote::EMPTY }
    }

    fn note_frame(hop: u64, notes: &[CompactNote]) -> OverlayNoteFrame {
        let mut f = Box::new(OverlayNoteFrame::EMPTY);
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = 2048;
        f.source = OverlaySource::Main0 as u8;
        f.count = notes.len() as u16;
        for (i, n) in notes.iter().enumerate() {
            f.notes[i] = *n;
        }
        *f
    }

    /// A GUI with one live note (A3, 220 Hz, -50 dB) in its note Calm and a strong memory of it.
    fn gui_with_note(r: Rect) -> OverlayGui {
        let mut gui = OverlayGui::new();
        for hop in 1..=30 {
            let f = note_frame(hop, &[note(1, 220.0, -50.0)]);
            gui.note_calm.push_notes(&f, calm_seconds(32, 120.0), note_frame_threshold_db(&f, -60.0));
        }
        let mut mem = NoteMemory::new();
        for _ in 0..200 {
            mem.add(220.0, -50.0, 1.0, 1.0, 0.05);
        }
        gui.layers.memory = mem;
        let _ = r;
        gui
    }

    fn paint(gui: &mut OverlayGui, r: Rect, view: u8, show_bars: bool) {
        let s = PartialsOverlaySettings { enabled: true, view, show_bars, ..Default::default() };
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_partial_overlay(
                &painter, r, &gui.trail, &gui.calm, &gui.note_trail, &gui.note_calm, &mut gui.layers, None, &s, DB_MIN, DB_MAX,
            );
        });
    }

    fn drawn_bar(gui: &OverlayGui) -> AuroraBar {
        assert_eq!(gui.layers.bar_scratch.len(), 1);
        gui.layers.bar_scratch[0]
    }

    #[test]
    fn bar_hover_names_the_note() {
        let r = rect();
        let mut gui = gui_with_note(r);
        paint(&mut gui, r, 1, true);
        let b = drawn_bar(&gui);
        assert!(b.half_len > 60.0, "a long bar: {}", b.half_len);
        // Well above the outline (outside its 10 px radius) but inside the column: the bar.
        let on_bar = pos2(b.x, b.y_centre - b.half_len * 0.75);
        let t = gui.hovered_text(r, on_bar, DB_MIN, DB_MAX, 1.0, 1).expect("bar hover");
        assert!(t.starts_with("A3 · +0 c · strength "), "{t}");
        assert!(t.ends_with(&format!("{:.2}", b.strength)), "{t}");
        // Beside the column: nothing.
        assert!(gui.hovered_text(r, pos2(b.x + 30.0, on_bar.y), DB_MIN, DB_MAX, 1.0, 1).is_none());
    }

    #[test]
    fn outline_wins_over_bar() {
        let r = rect();
        let mut gui = gui_with_note(r);
        paint(&mut gui, r, 1, true);
        // On the note's outline, which sits on the bar: the note text wins.
        let mut markers = Vec::new();
        collect_note_markers(r, &gui.note_calm, DB_MIN, DB_MAX, 1.0, &mut markers);
        let t = gui.hovered_text(r, markers[0].0, DB_MIN, DB_MAX, 1.0, 1).expect("note hover");
        assert!(t.contains(" Hz · ") && t.contains(" harmonics · id 1 · "), "{t}");
        assert!(!t.contains("strength"), "{t}");
    }

    #[test]
    fn bar_hover_off_when_bars_off() {
        let r = rect();
        let mut gui = gui_with_note(r);
        paint(&mut gui, r, 1, true);
        let b = drawn_bar(&gui);
        let on_bar = pos2(b.x, b.y_centre - b.half_len * 0.75);
        assert!(gui.hovered_text(r, on_bar, DB_MIN, DB_MAX, 1.0, 1).is_some());
        // The next frame draws no bars: the old buffer must not answer.
        paint(&mut gui, r, 1, false);
        assert!(gui.hovered_text(r, on_bar, DB_MIN, DB_MAX, 1.0, 1).is_none(), "bars off");
        // Back on, then the Partials view: neither answers from a stale buffer.
        paint(&mut gui, r, 1, true);
        assert!(gui.hovered_text(r, on_bar, DB_MIN, DB_MAX, 1.0, 1).is_some());
        paint(&mut gui, r, 0, true);
        assert!(gui.hovered_text(r, on_bar, DB_MIN, DB_MAX, 1.0, 0).is_none(), "Partials view");
        assert!(gui.hovered_text(r, on_bar, DB_MIN, DB_MAX, 1.0, 1).is_none(), "no stale bars after a Partials frame");
    }

    #[test]
    fn bar_hover_ignored_over_controls() {
        // A tall rect so the bar's column reaches the controls row near the top.
        let r = Rect::from_min_max(pos2(0.0, -400.0), pos2(800.0, 400.0));
        let mut gui = gui_with_note(r);
        paint(&mut gui, r, 1, true);
        let b = drawn_bar(&gui);
        // Controls row with its right edge 60 px right of the bar's x.
        let curve_rect = Rect::from_min_max(pos2(b.x + 60.0 - 800.0, 0.0), pos2(b.x + 60.0, 400.0));
        let mut s = PartialsOverlaySettings { enabled: true, view: 1, ..Default::default() };
        let ctx = egui::Context::default();
        for _ in 0..2 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                gui.controls_ui(ctx, curve_rect, &mut s, StereoLink::Linked, 1.0);
            });
        }
        let row = ctx.memory(|m| m.area_rect(egui::Id::new("partials_overlay_row"))).expect("row area");
        let cursor = pos2(b.x, row.center().y);
        assert!(row.contains(cursor), "the cursor is on the row: {row:?}");
        assert!(cursor.y > b.y_centre - b.half_len && cursor.y < b.y_centre + b.half_len, "and on the bar");
        assert!(gui.hovered_text(r, cursor, DB_MIN, DB_MAX, 1.0, 1).is_none(), "controls win");
        // The same spot on a GUI without controls is a bar hit, so the test is not vacuous.
        let mut plain = gui_with_note(r);
        paint(&mut plain, r, 1, true);
        assert!(plain.hovered_text(r, cursor, DB_MIN, DB_MAX, 1.0, 1).is_some());
    }

    #[test]
    fn bar_hover_does_not_regrow_the_buffer() {
        let r = rect();
        let mut gui = gui_with_note(r);
        paint(&mut gui, r, 1, true);
        let b = drawn_bar(&gui);
        let (cap, ptr) = (gui.layers.bar_scratch.capacity(), gui.layers.bar_scratch.as_ptr());
        let on_bar = pos2(b.x, b.y_centre - b.half_len * 0.75);
        for _ in 0..3 {
            let _ = gui.hovered_text(r, on_bar, DB_MIN, DB_MAX, 1.0, 1);
        }
        assert_eq!((cap, ptr), (gui.layers.bar_scratch.capacity(), gui.layers.bar_scratch.as_ptr()));
        assert!(cap >= MEMORY_BINS);
    }
}

// ---- Note aurora Task 9: note-name line and lighter trail (§5.5) ----

mod note_line {
    use nih_plug_egui::egui::{self, pos2, Rect, Shape};
    use spectral_forge::dsp::note_tracker::memory::{
        freq_of_midi, MEMORY_MIDI_MAX, MEMORY_MIDI_MIN,
    };
    use spectral_forge::dsp::note_tracker::NoteMemory;
    use spectral_forge::dsp::partial_tracker::{CompactNote, OverlayNoteFrame, OverlaySource, PartialState};
    use spectral_forge::editor::partial_overlay::{
        calm_seconds, collect_aurora_bars, collect_note_line, freq_to_x, note_frame_threshold_db, note_line_layout,
        paint_partial_overlay, resolve_block_overlaps, trail_age_factor, AuroraBar, CalmMarkers, NoteBlock, NoteTrail,
        NotesLayers, PartialsOverlaySettings, TrailHistory,
    };
    use spectral_forge::editor::theme as th;

    const SR: f32 = 48_000.0;
    const DB_MIN: f32 = -100.0;
    const DB_MAX: f32 = 0.0;

    fn rect() -> Rect {
        Rect::from_min_max(pos2(10.0, 20.0), pos2(810.0, 420.0))
    }

    fn mem_with(freqs: &[f32]) -> NoteMemory {
        let mut m = NoteMemory::new();
        // Sets the memory's sample rate (a changed format clears it, so before the adds).
        m.begin_hop(1, SR, 2048);
        for &f in freqs {
            for _ in 0..200 {
                m.add(f, -20.0, 1.0, 1.0, 0.05);
            }
        }
        m
    }

    fn collect(mem: &NoteMemory) -> (Vec<NoteBlock>, Vec<(f32, bool)>) {
        let layout = note_line_layout(rect(), 1.0, true, false);
        let (mut b, mut t) = (Vec::new(), Vec::new());
        collect_note_line(&layout, mem, rect(), SR, &mut b, &mut t);
        (b, t)
    }

    #[test]
    fn layout_stacks_chord_row_then_line_then_trail() {
        let r = rect();
        let l = note_line_layout(r, 1.0, true, true);
        assert_eq!(l.chord_row.height(), th::PARTIAL_CHORD_ROW_PX);
        assert_eq!(l.line.height(), th::PARTIAL_NOTE_LINE_PX);
        assert_eq!(l.chord_row.bottom(), r.bottom());
        assert_eq!(l.line.bottom(), l.chord_row.top());
        assert_eq!(l.trail_rect.bottom(), l.line.top());
        assert_eq!(l.trail_rect.top(), r.top());
        assert_eq!((l.line.left(), l.line.right()), (r.left(), r.right()));
        assert_eq!((l.chord_row.left(), l.chord_row.right()), (r.left(), r.right()));
        let off = note_line_layout(r, 1.0, false, false);
        assert_eq!(off.trail_rect, r);
        assert_eq!(off.line.height(), 0.0);
        assert_eq!(off.chord_row.height(), 0.0);
    }

    #[test]
    fn layout_scales() {
        let l1 = note_line_layout(rect(), 1.0, true, true);
        let l2 = note_line_layout(rect(), 2.0, true, true);
        assert_eq!(l2.line.height(), 2.0 * l1.line.height());
        assert_eq!(l2.chord_row.height(), 2.0 * l1.chord_row.height());
        assert_eq!(rect().bottom() - l2.trail_rect.bottom(), 2.0 * (rect().bottom() - l1.trail_rect.bottom()));
    }

    #[test]
    fn note_line_off_means_trail_rect_is_rect() {
        let r = rect();
        assert_eq!(note_line_layout(r, 1.5, false, false).trail_rect, r);
        // The chord row alone (note line off) still raises the trail by the chord row.
        let l = note_line_layout(r, 1.0, false, true);
        assert_eq!(l.line.height(), 0.0);
        assert_eq!(l.trail_rect.bottom(), r.bottom() - th::PARTIAL_CHORD_ROW_PX);
    }

    #[test]
    fn ticks_are_fixed_regardless_of_notes() {
        let empty = collect(&NoteMemory::new()).1;
        let full = collect(&mem_with(&[110.0, 220.0, 330.0, 440.0, 1000.0])).1;
        assert_eq!(empty, full);
        assert!(!empty.is_empty());
    }

    #[test]
    fn one_tick_per_semitone_on_axis() {
        let (_, ticks) = collect(&NoteMemory::new());
        let axis_max = SR / 2.0;
        let on_axis: Vec<i32> = (MEMORY_MIDI_MIN..=MEMORY_MIDI_MAX)
            .filter(|&m| freq_to_x(freq_of_midi(m), rect(), axis_max).is_some())
            .collect();
        assert_eq!(ticks.len(), on_axis.len());
        for (t, m) in ticks.iter().zip(&on_axis) {
            let x = freq_to_x(freq_of_midi(*m), rect(), axis_max).unwrap();
            assert!((t.0 - x).abs() < 1e-3, "{} vs {x}", t.0);
            assert_eq!(t.1, m % 12 == 0, "midi {m}");
        }
        assert!(ticks.iter().any(|t| t.1));
    }

    #[test]
    fn blocks_only_for_drawn_bars() {
        let mem = mem_with(&[220.0, 330.0]);
        let (blocks, _) = collect(&mem);
        let midis: Vec<i32> = blocks.iter().map(|b| b.midi).collect();
        assert_eq!(midis, vec![57, 64], "{blocks:?}");
        assert_eq!(blocks[0].name, "A");
        assert_eq!(blocks[1].name, "E");
        assert!(collect(&NoteMemory::new()).0.is_empty());
        for b in &blocks {
            assert!((b.rect.width() - 2.0 * th::PARTIAL_NOTE_BLOCK_HALF_PX).abs() < 1e-3);
            assert!(b.strength > th::PARTIAL_BAR_S_MIN);
        }
    }

    #[test]
    fn block_x_matches_bar_x() {
        let mem = mem_with(&[220.0, 330.0, 523.25]);
        let (blocks, _) = collect(&mem);
        let mut bars: Vec<AuroraBar> = Vec::new();
        // No Calm sample rate: the bars use the memory's.
        collect_aurora_bars(rect(), &mem, &CalmMarkers::new(), DB_MIN, DB_MAX, 1.0, 0.8, &mut bars);
        assert_eq!(bars.len(), blocks.len(), "{bars:?}");
        for (bar, block) in bars.iter().zip(&blocks) {
            assert_eq!(bar.midi, block.midi);
            assert!((block.rect.center().x - bar.x).abs() < 1e-3, "{} vs {}", block.rect.center().x, bar.x);
            assert!((block.hue_deg - bar.hue_deg).abs() < 1e-3);
        }
    }

    #[test]
    fn blocks_live_inside_the_line_and_scale() {
        let layout = note_line_layout(rect(), 2.0, true, true);
        let (mut b, mut t) = (Vec::new(), Vec::new());
        collect_note_line(&layout, &mem_with(&[220.0]), rect(), SR, &mut b, &mut t);
        assert_eq!(b.len(), 1);
        assert!((b[0].rect.width() - 4.0 * th::PARTIAL_NOTE_BLOCK_HALF_PX).abs() < 1e-3);
        assert!(b[0].rect.top() >= layout.line.top() && b[0].rect.bottom() <= layout.line.bottom());
    }

    #[test]
    fn no_line_collects_nothing() {
        let layout = note_line_layout(rect(), 1.0, false, true);
        let (mut b, mut t) = (Vec::new(), Vec::new());
        collect_note_line(&layout, &mem_with(&[220.0]), rect(), SR, &mut b, &mut t);
        assert!(b.is_empty() && t.is_empty());
    }

    #[test]
    fn overlapping_blocks_keep_the_stronger_and_never_overlap() {
        let mem = mem_with(&[220.0, 233.08, 246.94, 261.63, 440.0]);
        let (mut blocks, _) = collect(&mem);
        let n = blocks.len();
        assert_eq!(n, 5);
        // Make the middle one of the cluster the strongest.
        blocks[1].strength = 5.0;
        resolve_block_overlaps(&mut blocks);
        assert!(blocks.len() < n);
        assert!(blocks.iter().any(|b| b.midi == 58), "the strongest survives: {blocks:?}");
        for w in blocks.windows(2) {
            assert!(w[0].rect.right() <= w[1].rect.left(), "{:?} {:?}", w[0].rect, w[1].rect);
        }
        // Far-apart blocks are untouched.
        assert!(blocks.iter().any(|b| b.midi == 69));
    }

    #[test]
    fn trail_age_factor_fades_with_age() {
        let (top, h) = (100.0, 50.0);
        assert!((trail_age_factor(top, top, h) - 1.0).abs() < 1e-6);
        assert!((trail_age_factor(top + h, top, h) - th::PARTIAL_TRAIL_AGE_MIN_ALPHA).abs() < 1e-6);
        let mid = trail_age_factor(top + h / 2.0, top, h);
        assert!((mid - (1.0 + th::PARTIAL_TRAIL_AGE_MIN_ALPHA) / 2.0).abs() < 1e-6);
        // Out of strip: clamped.
        assert!((trail_age_factor(top - 10.0, top, h) - 1.0).abs() < 1e-6);
        assert!((trail_age_factor(top + 2.0 * h, top, h) - th::PARTIAL_TRAIL_AGE_MIN_ALPHA).abs() < 1e-6);
    }

    fn note_frame(hop: u64, notes: &[CompactNote]) -> OverlayNoteFrame {
        let mut f = Box::new(OverlayNoteFrame::EMPTY);
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = 2048;
        f.source = OverlaySource::Main0 as u8;
        f.count = notes.len() as u16;
        for (i, n) in notes.iter().enumerate() {
            f.notes[i] = *n;
        }
        *f
    }

    fn fed(hops: u64) -> (NoteTrail, CalmMarkers) {
        let n = CompactNote { id: 1, f0_hz: 220.0, level_db: -20.0, state: PartialState::Active, ..CompactNote::EMPTY };
        let mut t = NoteTrail::new();
        let mut cm = CalmMarkers::new();
        let calm_s = calm_seconds(32, 120.0);
        for hop in 1..=hops {
            let f = note_frame(hop, &[n]);
            t.push(&f);
            cm.push_notes(&f, calm_s, note_frame_threshold_db(&f, -60.0));
        }
        (t, cm)
    }

    /// Paints one Notes frame (bars off) and returns the shapes.
    fn paint(settings: PartialsOverlaySettings, layers: &mut NotesLayers) -> Vec<Shape> {
        let (nt, nc) = fed(200);
        let empty = (TrailHistory::new(), CalmMarkers::new());
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_partial_overlay(&painter, rect(), &empty.0, &empty.1, &nt, &nc, layers, None, &settings, DB_MIN, DB_MAX);
        });
        out.shapes.into_iter().map(|c| c.shape).collect()
    }

    fn lines(shapes: &[Shape]) -> Vec<([egui::Pos2; 2], egui::Color32)> {
        shapes
            .iter()
            .filter_map(|s| match s {
                Shape::LineSegment { points, stroke } => Some((*points, stroke.color)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn notes_trail_fades_with_age_and_sits_above_the_line() {
        let mut layers = NotesLayers::new();
        let s = PartialsOverlaySettings { enabled: true, view: 1, show_bars: false, show_note_line: false, ..Default::default() };
        let plain = lines(&paint(s, &mut layers));
        assert!(plain.len() > 10, "{}", plain.len());
        // Strip is the bottom TRAIL_FRAC of the (unraised) rect; alpha falls with y.
        let strip_h = rect().height() * th::PARTIAL_TRAIL_FRAC;
        let top = rect().bottom() - strip_h;
        let first = plain.iter().min_by(|a, b| a.0[0].y.partial_cmp(&b.0[0].y).unwrap()).unwrap();
        let last = plain.iter().max_by(|a, b| a.0[0].y.partial_cmp(&b.0[0].y).unwrap()).unwrap();
        assert!(first.0[0].y < top + 3.0);
        assert!(last.1.a() < first.1.a(), "{:?} vs {:?}", last.1, first.1);
        let ratio = last.1.a() as f32 / first.1.a() as f32;
        assert!(ratio < 0.5, "oldest segment must be clearly lighter: {ratio}");
        // With the note line on, the strip is raised: every trail point is above the line.
        let s2 = PartialsOverlaySettings { show_note_line: true, ..s };
        let layout = note_line_layout(rect(), 1.0, true, false);
        let shapes = paint(s2, &mut layers);
        let max_trail_y = lines(&shapes)
            .iter()
            .filter(|(_, c)| *c != th::GRID_TEXT) // not a tick
            .map(|(p, _)| p[0].y.max(p[1].y))
            .fold(f32::MIN, f32::max);
        assert!(max_trail_y <= layout.trail_rect.bottom() + 1e-3, "{max_trail_y} vs {}", layout.trail_rect.bottom());
    }

    #[test]
    fn partials_trail_is_unaffected_by_note_line_settings() {
        // The Partials view does not know the note line: same shapes whatever the flags.
        let run = |show_note_line, show_harmony| {
            let s = PartialsOverlaySettings { enabled: true, view: 0, show_note_line, show_harmony, ..Default::default() };
            let mut layers = NotesLayers::new();
            let empty = (TrailHistory::new(), CalmMarkers::new());
            let notes = (NoteTrail::new(), CalmMarkers::new());
            let ctx = egui::Context::default();
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_partial_overlay(&painter, rect(), &empty.0, &empty.1, &notes.0, &notes.1, &mut layers, None, &s, DB_MIN, DB_MAX);
            });
            out.shapes.len()
        };
        assert_eq!(run(true, true), run(false, false));
    }

    #[test]
    fn note_line_paints_ticks_and_one_block_per_sounding_note_last() {
        let mut layers = NotesLayers::new();
        layers.memory = mem_with(&[220.0]);
        let base = PartialsOverlaySettings { enabled: true, view: 1, show_bars: false, show_note_line: false, ..Default::default() };
        let off = paint(base, &mut layers);
        let on = paint(PartialsOverlaySettings { show_note_line: true, ..base }, &mut layers);
        // The note line is painted after everything else: the off frame is a prefix of the on frame.
        assert!(on.len() > off.len());
        let layout = note_line_layout(rect(), 1.0, true, false);
        let ticks = on[off.len()..]
            .iter()
            .filter(|s| matches!(s, Shape::LineSegment { points, .. } if points[0].y >= layout.line.top() - 0.01 && points[0].y < layout.line.bottom()))
            .count();
        let (_, t) = collect(&layers.memory);
        assert_eq!(ticks, t.len());
        // A filled block for the A.
        assert!(on[off.len()..].iter().any(|s| matches!(s, Shape::Rect(r) if (r.rect.center().x - freq_to_x(220.0, rect(), SR / 2.0).unwrap()).abs() < 0.5)));
        // Text: one per C label plus one block name.
        let texts = on[off.len()..].iter().filter(|s| matches!(s, Shape::Text(_))).count();
        let c_labels = t.iter().filter(|x| x.1).count();
        assert_eq!(texts, c_labels + 1);
        let names: Vec<String> = on[off.len()..]
            .iter()
            .filter_map(|s| match s {
                Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        assert!(names.iter().any(|n| n == "C4") && names.iter().any(|n| n == "C10"), "{names:?}");
        assert_eq!(names.last().map(String::as_str), Some("A"), "the block name is painted last");
    }

    #[test]
    fn note_line_buffers_are_reused_across_frames() {
        let mut layers = NotesLayers::new();
        layers.memory = mem_with(&[220.0, 330.0]);
        let s = PartialsOverlaySettings { enabled: true, view: 1, ..Default::default() };
        let _ = paint(s, &mut layers);
        let a = (layers.block_scratch.capacity(), layers.block_scratch.as_ptr(), layers.tick_scratch.capacity(), layers.tick_scratch.as_ptr());
        let _ = paint(s, &mut layers);
        let b = (layers.block_scratch.capacity(), layers.block_scratch.as_ptr(), layers.tick_scratch.capacity(), layers.tick_scratch.as_ptr());
        assert_eq!(a, b);
        assert!(a.0 >= 120 && a.2 >= 120);
    }
}

// ---- Note aurora Task 10: chord label and hover effects (§5.6) ----

mod chord_label {
    use nih_plug_egui::egui::{self, pos2, Rect, Shape};
    use spectral_forge::dsp::note_tracker::harmony::{ChordReading, ChordReadings, Quality};
    use spectral_forge::dsp::note_tracker::memory::freq_of_midi;
    use spectral_forge::dsp::note_tracker::NoteMemory;
    use spectral_forge::dsp::partial_tracker::{CompactNote, OverlayNoteFrame, OverlaySource, PartialState};
    use spectral_forge::editor::partial_overlay::{
        calm_seconds, chord_hover_tones, collect_chord_label, collect_missing_blocks, collect_note_line,
        collect_note_markers, format_chord_hover, freq_to_x, hit_test_chord_label, note_frame_threshold_db,
        note_line_layout, paint_partial_overlay, ChordLabel, CalmMarkers, NoteBlock, NoteTrail, NotesLayers, OverlayGui,
        PartialsOverlaySettings, TrailHistory,
    };
    use spectral_forge::editor::theme as th;
    use spectral_forge::params::StereoLink;

    const SR: f32 = 48_000.0;
    const DB_MIN: f32 = -100.0;
    const DB_MAX: f32 = 0.0;
    const A2: f32 = 110.0;
    const A3: f32 = 220.0;
    const C4: f32 = 261.6256;
    const E4: f32 = 329.6276;
    const D5: f32 = 587.3295;
    const E2: f32 = 82.4069;
    const B2: f32 = 123.4708;

    fn rect() -> Rect {
        Rect::from_min_max(pos2(10.0, 20.0), pos2(1610.0, 420.0))
    }

    fn reading(root_pc: u8, quality: Quality) -> ChordReading {
        ChordReading { root_pc, quality, bass_pc: None, score: 1.0 }
    }

    fn shown(readings: &[ChordReading]) -> ChordReadings {
        let mut r = ChordReadings::default();
        for (i, c) in readings.iter().enumerate().take(3) {
            r.list[i] = Some(*c);
        }
        r
    }

    fn mem_with(freqs: &[f32]) -> NoteMemory {
        let mut m = NoteMemory::new();
        m.begin_hop(1, SR, 2048);
        for &f in freqs {
            for _ in 0..200 {
                m.add(f, -20.0, 1.0, 1.0, 0.05);
            }
        }
        m
    }

    fn layers_with(freqs: &[f32], chord: &[ChordReading]) -> NotesLayers {
        let mut l = NotesLayers::new();
        l.memory = mem_with(freqs);
        l.chord = shown(chord);
        l
    }

    fn layout() -> spectral_forge::editor::partial_overlay::NoteLineLayout {
        note_line_layout(rect(), 1.0, true, true)
    }

    fn label(layers: &NotesLayers) -> Option<ChordLabel> {
        collect_chord_label(&layout(), layers, rect(), SR, 1.0)
    }

    fn x_of(midi: i32) -> f32 {
        freq_to_x(freq_of_midi(midi), rect(), SR / 2.0).unwrap()
    }

    fn settings() -> PartialsOverlaySettings {
        PartialsOverlaySettings {
            enabled: true,
            view: 1,
            show_bars: true,
            show_note_line: true,
            show_harmony: true,
            ..Default::default()
        }
    }

    fn paint_at(layers: &mut NotesLayers, cursor: Option<egui::Pos2>, s: PartialsOverlaySettings) -> Vec<Shape> {
        let empty = (TrailHistory::new(), CalmMarkers::new());
        let notes = (NoteTrail::new(), CalmMarkers::new());
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_partial_overlay(&painter, rect(), &empty.0, &empty.1, &notes.0, &notes.1, layers, cursor, &s, DB_MIN, DB_MAX);
        });
        out.shapes.into_iter().map(|c| c.shape).collect()
    }

    #[test]
    fn label_sits_under_lowest_root() {
        let am7 = reading(9, Quality::Min7);
        let both = layers_with(&[A2, A3, C4, E4], &[am7]);
        let l = label(&both).expect("label");
        assert_eq!(l.root_midi, 45);
        assert_eq!(l.pos.x, freq_to_x(110.0, rect(), SR / 2.0).unwrap());
        assert_eq!(l.text, "m7");
        assert!(layout().chord_row.contains(l.pos), "{:?}", l.pos);
        assert!(l.hit.contains(l.pos));
        assert_eq!(l.reading, am7);
        let upper = layers_with(&[A3, C4, E4], &[am7]);
        let l = label(&upper).expect("label");
        assert_eq!(l.root_midi, 57);
        assert_eq!(l.pos.x, x_of(57));
    }

    #[test]
    fn major_triad_label_text_is_empty_but_has_a_hit_rect() {
        let layers = layers_with(&[C4, E4, 391.9954], &[reading(0, Quality::Maj)]);
        let l = label(&layers).expect("label");
        assert_eq!(l.text, "");
        assert_eq!(l.root_midi, 60);
        let (mut b, mut t) = (Vec::new(), Vec::new());
        collect_note_line(&layout(), &layers.memory, rect(), SR, &mut b, &mut t);
        let root_block = b.iter().find(|b| b.midi == 60).expect("root block");
        assert!(l.hit.contains_rect(root_block.rect), "{:?} vs {:?}", l.hit, root_block.rect);
        assert!(l.hit.width() > 0.0 && l.hit.height() > 0.0);
        // The hit reaches down into the chord row, so the label itself is hoverable.
        assert!(l.hit.intersects(layout().chord_row));
        assert!(hit_test_chord_label(l.pos, &l));
        assert!(!hit_test_chord_label(pos2(l.pos.x + 100.0, l.pos.y), &l));
    }

    #[test]
    fn label_none_when_off_or_no_chord_or_root_not_sounding() {
        let am = reading(9, Quality::Min);
        let ok = layers_with(&[A3, C4, E4], &[am]);
        assert!(label(&ok).is_some());
        // Harmony off: the layout has no chord row.
        let off = note_line_layout(rect(), 1.0, true, false);
        assert!(collect_chord_label(&off, &ok, rect(), SR, 1.0).is_none());
        // No shown chord.
        let none = layers_with(&[A3, C4, E4], &[]);
        assert!(label(&none).is_none());
        // The root does not sound (only C and E).
        let no_root = layers_with(&[C4, E4], &[am]);
        assert!(label(&no_root).is_none());
        // An empty memory.
        let empty = layers_with(&[], &[am]);
        assert!(label(&empty).is_none());
    }

    /// (peak vertex alpha, centre x) per bar mesh.
    fn bar_alphas(shapes: &[Shape]) -> Vec<(f32, f32)> {
        shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Mesh(m) => {
                    let a = m.vertices.iter().map(|v| v.color.a()).max()? as f32;
                    let x = m.vertices.iter().map(|v| v.pos.x).sum::<f32>() / m.vertices.len() as f32;
                    Some((a, x))
                }
                _ => None,
            })
            .collect()
    }

    fn block_fill_alpha(shapes: &[Shape], x: f32) -> Option<u8> {
        shapes.iter().find_map(|s| match s {
            Shape::Rect(r) if (r.rect.center().x - x).abs() < 0.5 && r.fill.a() > 0 => Some(r.fill.a()),
            _ => None,
        })
    }

    #[test]
    fn dim_set_marks_non_chord_tones() {
        let am7 = reading(9, Quality::Min7);
        let mut layers = layers_with(&[A3, C4, E4, D5], &[am7]);
        let l = label(&layers).unwrap();
        let tones = chord_hover_tones(&l);
        for pc in [9, 0, 4, 7] {
            assert!(tones[pc], "chord tone {pc}");
        }
        assert!(!tones[2], "D is not an Am7 tone");
        let calm = paint_at(&mut layers, None, settings());
        let hov = paint_at(&mut layers, Some(l.pos), settings());
        let (a0, a1) = (bar_alphas(&calm), bar_alphas(&hov));
        assert_eq!(a0.len(), 4);
        assert_eq!(a1.len(), 4);
        for ((pa, x), (ha, hx)) in a0.iter().zip(&a1) {
            assert!((x - hx).abs() < 1e-3);
            let is_d = (x - x_of(74)).abs() < 1.0;
            let ratio = ha / pa;
            if is_d {
                assert!((ratio - th::PARTIAL_BAR_DIM).abs() < 0.03, "D bar ratio {ratio}");
            } else {
                assert!((ratio - 1.0).abs() < 0.01, "chord tone bar ratio {ratio} at x {x}");
            }
        }
        // The note-line blocks: only D's is dimmed.
        for (midi, dimmed) in [(57, false), (60, false), (64, false), (74, true)] {
            let before = block_fill_alpha(&calm, x_of(midi)).expect("block off");
            let after = block_fill_alpha(&hov, x_of(midi)).expect("block on");
            let ratio = after as f32 / before as f32;
            let want = if dimmed { th::PARTIAL_BAR_DIM } else { 1.0 };
            assert!((ratio - want).abs() < 0.03, "midi {midi}: {ratio}");
        }
    }

    #[test]
    fn dim_also_reaches_outlines_and_member_dots() {
        // Notes A3 (a chord tone) and D5 (not): dots and outlines of D5 are dimmed.
        let am7 = reading(9, Quality::Min7);
        let mut notes = Vec::new();
        for (id, f) in [(1u32, A3), (2, D5)] {
            let mut n = CompactNote { id, f0_hz: f, level_db: -40.0, state: PartialState::Active, ..CompactNote::EMPTY };
            n.members[0] = (f, -40.0);
            notes.push(n);
        }
        let mut nt = NoteTrail::new();
        let mut nc = CalmMarkers::new();
        for hop in 1..=40u64 {
            let mut f = Box::new(OverlayNoteFrame::EMPTY);
            f.hop = hop;
            f.sample_rate = SR;
            f.fft_size = 2048;
            f.source = OverlaySource::Main0 as u8;
            f.count = notes.len() as u16;
            for (i, n) in notes.iter().enumerate() {
                f.notes[i] = *n;
            }
            nt.push(&f);
            nc.push_notes(&f, calm_seconds(32, 120.0), note_frame_threshold_db(&f, -60.0));
        }
        let mut layers = layers_with(&[A3, D5], &[am7]);
        let l = label(&layers).unwrap();
        let empty = (TrailHistory::new(), CalmMarkers::new());
        let run = |layers: &mut NotesLayers, cursor| {
            let s = PartialsOverlaySettings { show_bars: false, ..settings() };
            let ctx = egui::Context::default();
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_partial_overlay(&painter, rect(), &empty.0, &empty.1, &nt, &nc, layers, cursor, &s, DB_MIN, DB_MAX);
            });
            out.shapes.into_iter().map(|c| c.shape).collect::<Vec<_>>()
        };
        let calm = run(&mut layers, None);
        let hov = run(&mut layers, Some(l.pos));
        let circles = |shapes: &[Shape]| -> Vec<(f32, u8)> {
            shapes
                .iter()
                .filter_map(|s| match s {
                    Shape::Circle(c) => Some((c.center.x, if c.fill.a() > 0 { c.fill.a() } else { c.stroke.color.a() })),
                    _ => None,
                })
                .collect()
        };
        let (c0, c1) = (circles(&calm), circles(&hov));
        assert_eq!(c0.len(), c1.len());
        assert!(c0.len() >= 4, "two outlines and two dots: {}", c0.len());
        for ((x, a0), (_, a1)) in c0.iter().zip(&c1) {
            let is_d = (x - x_of(74)).abs() < 3.0;
            let ratio = *a1 as f32 / *a0 as f32;
            let want = if is_d { th::PARTIAL_BAR_DIM } else { 1.0 };
            assert!((ratio - want).abs() < 0.06, "x {x}: {ratio}");
        }
    }

    #[test]
    fn missing_tone_block_for_em_without_g() {
        let em = reading(4, Quality::Min);
        let mut layers = layers_with(&[E2, B2], &[em]);
        let mut out: Vec<NoteBlock> = Vec::new();
        let sounding = [40, 47];
        collect_missing_blocks(&layout(), rect(), SR, &em, &sounding, &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].midi, 43, "G2");
        assert_eq!(out[0].name, "G");
        assert!((out[0].rect.center().x - x_of(43)).abs() < 1e-3);
        assert!(layout().line.contains_rect(out[0].rect));
        // Painted: new line segments only in the note line, none in the curve area.
        let l = label(&layers).unwrap();
        let s = PartialsOverlaySettings { show_bars: false, ..settings() };
        let calm = paint_at(&mut layers, None, s);
        let hov = paint_at(&mut layers, Some(l.pos), s);
        // The key readout (unsure here: an em dash) is a fresh text shape each frame whatever the
        // hover is, so it is not part of the comparison.
        let fresh: Vec<&Shape> = hov
            .iter()
            .filter(|s| !calm.contains(s))
            .filter(|s| !matches!(s, Shape::Text(t) if t.galley.text() == "\u{2014}"))
            .collect();
        let segs: Vec<&Shape> = fresh.iter().copied().filter(|s| matches!(s, Shape::LineSegment { .. })).collect();
        assert!(!segs.is_empty(), "dashed outline segments");
        let lay = layout();
        for s in &fresh {
            assert!(s.visual_bounding_rect().top() >= lay.line.top() - 1.0, "nothing new above the note line: {:?}", s.visual_bounding_rect());
        }
        for s in &segs {
            let r = s.visual_bounding_rect();
            assert!(lay.line.expand(1.0).contains_rect(r), "{r:?}");
            assert!(r.center().x > out[0].rect.left() - 1.0 && r.center().x < out[0].rect.right() + 1.0);
        }
        // The G's name is painted inside the block.
        assert!(hov.iter().any(|s| matches!(s, Shape::Text(t) if t.galley.text() == "G" && out[0].rect.contains(t.pos + t.galley.size() * 0.5))));
        // Nothing missing when every tone sounds: Em with E G B.
        let mut full = layers_with(&[E2, 97.9989, B2], &[em]);
        let l2 = label(&full).unwrap();
        let calm2 = paint_at(&mut full, None, s);
        let hov2 = paint_at(&mut full, Some(l2.pos), s);
        assert!(!hov2.iter().filter(|s| !calm2.contains(s)).any(|s| matches!(s, Shape::LineSegment { .. })));
    }

    #[test]
    fn no_hover_no_dim_no_dashed() {
        let mut layers = layers_with(&[E2, B2, D5], &[reading(4, Quality::Min)]);
        let a = paint_at(&mut layers, None, settings());
        let far = paint_at(&mut layers, Some(pos2(100.0, 60.0)), settings());
        assert_eq!(a, far, "a cursor away from the label changes nothing");
        let l = label(&layers).unwrap();
        let on = paint_at(&mut layers, Some(l.pos), settings());
        assert_ne!(a, on);
        // Without the Harmony layer no label, no hover effect, even with the cursor there.
        let off = PartialsOverlaySettings { show_harmony: false, ..settings() };
        let off_a = paint_at(&mut layers, None, off);
        let off_b = paint_at(&mut layers, Some(l.pos), off);
        assert_eq!(off_a, off_b);
    }

    #[test]
    fn format_chord_hover_lists_alternatives() {
        let am7 = ChordReading { bass_pc: Some(0), ..reading(9, Quality::Min7) };
        let c = reading(0, Quality::Maj);
        let am = reading(9, Quality::Min);
        let t = format_chord_hover(&shown(&[am7, c, am]));
        assert!(t.starts_with("Am7"), "{t}");
        assert_eq!(t, "Am7/C · also reads as C, Am");
        assert!(t.contains("also reads as"));
        let one = format_chord_hover(&shown(&[am7, c]));
        assert_eq!(one, "Am7/C · also reads as C");
        let alone = format_chord_hover(&shown(&[am7]));
        assert_eq!(alone, "Am7/C");
        assert!(!alone.contains("also reads as"));
    }

    fn note_frame(hop: u64, n: CompactNote) -> OverlayNoteFrame {
        let mut f = Box::new(OverlayNoteFrame::EMPTY);
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = 2048;
        f.source = OverlaySource::Main0 as u8;
        f.count = 1;
        f.notes[0] = n;
        *f
    }

    /// A GUI with a strong memory of A3 at `level` dB, shown chord Am, and (with `live`) a live
    /// A3 note in its note Calm at that level.
    fn gui_with(level: f32, live: bool) -> OverlayGui {
        let mut gui = OverlayGui::new();
        if live {
            for hop in 1..=30 {
                let n = CompactNote { id: 1, f0_hz: A3, level_db: level, state: PartialState::Active, ..CompactNote::EMPTY };
                let f = note_frame(hop, n);
                gui.note_calm.push_notes(&f, calm_seconds(32, 120.0), note_frame_threshold_db(&f, -110.0));
            }
        }
        let mut mem = NoteMemory::new();
        mem.begin_hop(1, SR, 2048);
        for _ in 0..200 {
            mem.add(A3, level, 1.0, 1.0, 0.05);
        }
        gui.layers.memory = mem;
        gui.layers.chord = shown(&[reading(9, Quality::Min)]);
        gui
    }

    fn gui_paint(gui: &mut OverlayGui, cursor: Option<egui::Pos2>) -> Vec<Shape> {
        let s = settings();
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            gui.paint(&painter, rect(), cursor, &s, DB_MIN, DB_MAX);
        });
        out.shapes.into_iter().map(|c| c.shape).collect()
    }

    fn text_at(gui: &mut OverlayGui, cursor: egui::Pos2) -> Option<String> {
        gui.hovered_text(rect(), cursor, DB_MIN, DB_MAX, 1.0, 1)
    }

    #[test]
    fn hover_priority_outline_then_label_then_bar() {
        // Label alone (no bar column over it, no outline).
        let mut gui = gui_with(-30.0, false);
        let _ = gui_paint(&mut gui, None);
        let l = gui.layers.chord_label.expect("the paint keeps the label for the hover");
        let t = text_at(&mut gui, l.pos).expect("label hover");
        assert_eq!(t, "Am");
        assert!(text_at(&mut gui, pos2(l.pos.x + 80.0, l.pos.y)).is_none());

        // A quiet note: its bar column reaches down over the label's root block. Label beats bar.
        let mut gui = gui_with(-80.0, false);
        let _ = gui_paint(&mut gui, None);
        let l = gui.layers.chord_label.unwrap();
        let b = gui.layers.bar_scratch[0];
        let in_block = pos2(l.pos.x, layout().line.bottom() - 3.0);
        assert!(l.hit.contains(in_block));
        assert!((in_block.y - b.y_centre).abs() <= b.half_len && (in_block.x - b.x).abs() <= 5.0, "bar covers the block: {b:?}");
        assert_eq!(text_at(&mut gui, in_block).as_deref(), Some("Am"), "label over bar");
        // Above the line the same bar column answers with the bar text.
        let above = pos2(b.x, layout().line.top() - 6.0);
        assert!(!l.hit.contains(above));
        assert!(text_at(&mut gui, above).expect("bar").starts_with("A3 · "));

        // A live note whose outline sits inside the label's hit rect: the outline wins.
        let mut found = None;
        let mut level = -100.0f32;
        while level < -60.0 {
            let mut g = gui_with(level, true);
            let _ = gui_paint(&mut g, None);
            let mut markers = Vec::new();
            collect_note_markers(rect(), &g.note_calm, DB_MIN, DB_MAX, 1.0, &mut markers);
            if let (Some(m), Some(l)) = (markers.first(), g.layers.chord_label) {
                if l.hit.contains(m.0) {
                    found = Some((g, m.0));
                    break;
                }
            }
            level += 0.5;
        }
        let (mut g, pos) = found.expect("a level that puts the outline in the label hit");
        let t = text_at(&mut g, pos).expect("hover");
        assert!(t.contains(" harmonics · id 1 · "), "outline text wins: {t}");
    }

    #[test]
    fn label_ignored_over_controls() {
        let mut probe = gui_with(-30.0, false);
        let _ = gui_paint(&mut probe, None);
        let l = probe.layers.chord_label.unwrap();
        let cursor = l.pos;
        // The controls row, placed so that it covers the label.
        let mut gui = gui_with(-30.0, false);
        let mut s = settings();
        let ctx = egui::Context::default();
        let mut top = 0.0;
        let mut row = Rect::NOTHING;
        for pass in 0..2 {
            let curve_rect = Rect::from_min_max(pos2(cursor.x + 60.0 - 800.0, top), pos2(cursor.x + 60.0, top + 400.0));
            for _ in 0..2 {
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    gui.controls_ui(ctx, curve_rect, &mut s, StereoLink::Linked, 1.0);
                });
            }
            row = ctx.memory(|m| m.area_rect(egui::Id::new("partials_overlay_row"))).expect("row area");
            if pass == 0 {
                top += cursor.y - row.center().y;
            }
        }
        assert!(row.contains(cursor), "the cursor is on the row: {row:?} vs {cursor:?}");
        let calm = gui_paint(&mut gui, None);
        let over = gui_paint(&mut gui, Some(cursor));
        assert_eq!(calm, over, "no hover effect over the controls");
        assert!(text_at(&mut gui, cursor).is_none(), "controls win");
        // The same spot on a GUI without controls is a label hit, so the test is not vacuous.
        let mut plain = gui_with(-30.0, false);
        let a = gui_paint(&mut plain, None);
        let b = gui_paint(&mut plain, Some(cursor));
        assert_ne!(a, b);
        assert_eq!(text_at(&mut plain, cursor).as_deref(), Some("Am"));
    }

    #[test]
    fn partials_view_keeps_no_label() {
        let mut gui = gui_with(-30.0, false);
        let _ = gui_paint(&mut gui, None);
        assert!(gui.layers.chord_label.is_some());
        let s = PartialsOverlaySettings { view: 0, ..settings() };
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            gui.paint(&painter, rect(), None, &s, DB_MIN, DB_MAX);
        });
        assert!(gui.layers.chord_label.is_none());
        assert!(gui.hovered_text(rect(), pos2(100.0, 100.0), DB_MIN, DB_MAX, 1.0, 0).is_none());
    }

    // ---- Final fix wave: missing tones, clipping, hysteresis, hover gating ----

    use spectral_forge::dsp::note_tracker::memory::MEMORY_BINS;
    use spectral_forge::editor::partial_overlay::{collect_chord_missing, resolve_block_overlaps, resolve_block_overlaps_with};

    const D7: f32 = 2349.318;

    fn missing_for(mem: &NoteMemory, chord: &ChordReading) -> Vec<NoteBlock> {
        let (mut scratch, mut out) = (Vec::new(), Vec::new());
        collect_chord_missing(&layout(), rect(), SR, mem, chord, &mut scratch, &mut out);
        out
    }

    #[test]
    fn a_far_out_of_chord_note_does_not_move_a_dashed_block() {
        let am = reading(9, Quality::Min);
        let near = mem_with(&[A3, C4]);
        let with_far = mem_with(&[A3, C4, D7]);
        let a = missing_for(&near, &am);
        let b = missing_for(&with_far, &am);
        assert_eq!(a.len(), 1, "only E is missing");
        assert_eq!(a[0].name, "E");
        assert_eq!(a[0].midi, 64, "E4, the octave nearest A3 and C4");
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].midi, a[0].midi, "D7 (not an Am tone) must not move the block");
    }

    #[test]
    fn a_faint_chord_tone_is_never_both_a_block_and_a_dashed_block() {
        let am = reading(9, Quality::Min);
        // A3 and E4 sound strongly; C4 was played a moment ago (slow memory above the bar
        // threshold, fast chord memory below the chord threshold).
        let mut m = NoteMemory::new();
        m.begin_hop(1, SR, 2048);
        for _ in 0..400 {
            m.add(A3, -20.0, 1.0, 1.0, 0.05);
            m.add(E4, -20.0, 1.0, 1.0, 0.05);
        }
        m.add(C4, -20.0, 1.0, 0.4, 1.0);
        m.advance(2.0);
        assert!(m.strength(60) > th::PARTIAL_BAR_S_MIN, "C4 has a name block");
        assert!(m.chord_strength(60) < spectral_forge::dsp::note_tracker::harmony::CHORD_MIN_STRENGTH);
        assert!(m.chord_strength(57) >= spectral_forge::dsp::note_tracker::harmony::CHORD_MIN_STRENGTH);
        let (mut blocks, mut ticks) = (Vec::new(), Vec::new());
        collect_note_line(&layout(), &m, rect(), SR, &mut blocks, &mut ticks);
        assert!(blocks.iter().any(|b| b.midi == 60));
        assert!(missing_for(&m, &am).iter().all(|b| b.midi.rem_euclid(12) != 0), "no dashed C");
        // Without any trace of C the dashed C is there.
        let gone = mem_with(&[A3, E4]);
        assert!(missing_for(&gone, &am).iter().any(|b| b.name == "C"));
    }

    fn paint_clipped(layers: &mut NotesLayers, cursor: Option<egui::Pos2>) -> Vec<egui::epaint::ClippedShape> {
        let empty = (TrailHistory::new(), CalmMarkers::new());
        let notes = (NoteTrail::new(), CalmMarkers::new());
        let ctx = egui::Context::default();
        let s = settings();
        ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_partial_overlay(&painter, rect(), &empty.0, &empty.1, &notes.0, &notes.1, layers, cursor, &s, DB_MIN, DB_MAX);
        })
        .shapes
    }

    #[test]
    fn the_note_line_is_clipped_to_its_rect_at_the_axis_ends() {
        // E0 (20.6 Hz) sits at the left axis end, its name block overhangs the curve area.
        let mut layers = layers_with(&[freq_of_midi(16), freq_of_midi(135).min(SR / 2.0 - 100.0)], &[]);
        let line = layout().line;
        let shapes = paint_clipped(&mut layers, None);
        let mut overhanging = 0;
        let mut in_band = 0;
        for c in &shapes {
            let (r, is_line_shape) = match &c.shape {
                Shape::Rect(r) => (r.rect, r.rect.top() >= line.top() && r.rect.bottom() <= line.bottom()),
                Shape::Text(t) => (t.visual_bounding_rect(), t.pos.y >= line.top() - 1.0 && t.pos.y <= line.bottom()),
                Shape::LineSegment { points, .. } => {
                    (Rect::from_two_pos(points[0], points[1]), points[0].y >= line.top() && points[1].y <= line.bottom())
                }
                _ => continue,
            };
            if !is_line_shape {
                continue;
            }
            in_band += 1;
            assert!(line.contains_rect(c.clip_rect), "clip {:?} is not inside the line {:?}", c.clip_rect, line);
            if r.left() < line.left() - 0.5 || r.right() > line.right() + 0.5 {
                overhanging += 1;
            }
        }
        assert!(in_band > 10);
        assert!(overhanging >= 1, "the test needs a block that would overhang without the clip");
    }

    fn nb(midi: i32, x: f32, strength: f32) -> NoteBlock {
        NoteBlock {
            midi,
            rect: Rect::from_min_max(pos2(x - 6.0, 0.0), pos2(x + 6.0, 10.0)),
            hue_deg: 0.0,
            strength,
            name: "n",
            now: 0.0,
        }
    }

    fn shown_midis(blocks: &[NoteBlock]) -> Vec<i32> {
        blocks.iter().map(|b| b.midi).collect()
    }

    #[test]
    fn near_equal_neighbours_keep_the_shown_name() {
        assert_eq!(th::PARTIAL_NOTE_NAME_HYSTERESIS, 0.25);
        let mut shown = [false; MEMORY_BINS];
        let frame = |a: f32, b: f32, shown: &mut [bool; MEMORY_BINS]| {
            let mut v = vec![nb(60, 100.0, a), nb(61, 105.0, b)];
            resolve_block_overlaps_with(&mut v, shown);
            shown_midis(&v)
        };
        assert_eq!(frame(0.50, 0.45, &mut shown), vec![60]);
        // The rival is 5 % and 15 % stronger: the shown name stays.
        assert_eq!(frame(0.50, 0.525, &mut shown), vec![60]);
        assert_eq!(frame(0.50, 0.575, &mut shown), vec![60]);
        // A clearly stronger rival (30 % over) wins ...
        assert_eq!(frame(0.50, 0.65, &mut shown), vec![61]);
        // ... and is then held against a 5 % lead of the old one.
        assert_eq!(frame(0.68, 0.65, &mut shown), vec![61]);
        assert_eq!(frame(0.90, 0.65, &mut shown), vec![60]);
        // The stateless version still just takes the stronger one.
        let mut v = vec![nb(60, 100.0, 0.50), nb(61, 105.0, 0.525)];
        resolve_block_overlaps(&mut v);
        assert_eq!(shown_midis(&v), vec![61]);
        // A cleared layer state forgets who was shown.
        let mut layers = NotesLayers::new();
        layers.name_shown[44] = true;
        layers.clear();
        assert!(layers.name_shown.iter().all(|&f| !f));
    }

    #[test]
    fn hover_effects_stand_down_when_a_note_outline_wins_the_tooltip() {
        // Control: on the label, with no outline, the dashed blocks of the missing C and E show.
        let mut gui = gui_with(-30.0, false);
        let calm = gui_paint(&mut gui, None);
        let l = gui.layers.chord_label.unwrap();
        let hov = gui_paint(&mut gui, Some(l.pos));
        assert_ne!(calm, hov, "the label hover draws its effects");
        // A live note whose outline sits inside the label hit rect: tooltip text is the outline's,
        // and no hover effect is drawn either.
        let mut found = None;
        let mut level = -100.0f32;
        while level < -60.0 {
            let mut g = gui_with(level, true);
            let _ = gui_paint(&mut g, None);
            let mut markers = Vec::new();
            collect_note_markers(rect(), &g.note_calm, DB_MIN, DB_MAX, 1.0, &mut markers);
            if let (Some(m), Some(l)) = (markers.first(), g.layers.chord_label) {
                if l.hit.contains(m.0) {
                    found = Some((g, m.0));
                    break;
                }
            }
            level += 0.5;
        }
        let (mut g, pos) = found.expect("a level that puts the outline in the label hit");
        assert!(text_at(&mut g, pos).unwrap().contains("harmonics"));
        let calm = gui_paint(&mut g, None);
        let over = gui_paint(&mut g, Some(pos));
        assert_eq!(calm, over, "no dim or dashed blocks while the outline wins");
    }

    #[test]
    fn chord_glyph_width_is_a_theme_constant() {
        assert_eq!(th::PARTIAL_CHORD_GLYPH_W_FRAC, 0.6);
        let layers = layers_with(&[A3, C4, E4], &[reading(9, Quality::Min7)]);
        let l = label(&layers).unwrap();
        let want = 2.0 * th::PARTIAL_CHORD_GLYPH_W_FRAC * th::FONT_SIZE_TINY;
        let text_w = l.hit.width();
        assert!((text_w - want.max(2.0 * th::PARTIAL_NOTE_BLOCK_HALF_PX)).abs() < 0.01, "{text_w} vs {want}");
    }
}

mod key_readout {
    use nih_plug_egui::egui::{self, pos2, Rect, Shape};
    use spectral_forge::dsp::note_tracker::{KeyReading, Mode};
    use spectral_forge::editor::partial_overlay::{
        collect_key_text, format_key_text, hit_test_key_text, note_line_layout, paint_partial_overlay, CalmMarkers,
        NoteTrail, NotesLayers, OverlayGui, PartialsOverlaySettings, TrailHistory,
    };
    use spectral_forge::editor::theme as th;

    fn rect() -> Rect {
        Rect::from_min_max(pos2(10.0, 20.0), pos2(810.0, 420.0))
    }

    fn layers_with_key(key: Option<KeyReading>) -> NotesLayers {
        let mut l = NotesLayers::new();
        l.key = key;
        l
    }

    fn a_minor() -> KeyReading {
        KeyReading { tonic_pc: 9, mode: Mode::Aeolian, decided: false, candidates: 0b10_1010, confidence: 0.5 }
    }

    fn settings(view: u8, show_harmony: bool) -> PartialsOverlaySettings {
        PartialsOverlaySettings { enabled: true, view, show_harmony, ..PartialsOverlaySettings::default() }
    }

    #[test]
    fn format_key_text_some_and_none() {
        assert_eq!(format_key_text(Some(&a_minor())), "A minor");
        let c_sharp = KeyReading { tonic_pc: 1, mode: Mode::Ionian, decided: true, candidates: 1, confidence: 0.3 };
        assert_eq!(format_key_text(Some(&c_sharp)), "C# major");
        let phrygian = KeyReading { tonic_pc: 0, mode: Mode::Phrygian, decided: true, candidates: 0b100, confidence: 0.3 };
        assert_eq!(format_key_text(Some(&phrygian)), "C Phrygian");
        assert_eq!(format_key_text(None), "\u{2014}");
    }

    #[test]
    fn key_text_only_with_show_harmony_in_notes_view() {
        let layers = layers_with_key(Some(a_minor()));
        let on = settings(1, true);
        let layout = note_line_layout(rect(), 1.0, on.show_note_line, on.show_harmony);
        let (pos, text) = collect_key_text(&layout, &layers, &on).expect("key text with Harmony on in the Notes view");
        assert_eq!(text, "A minor");
        // Bottom left of the curve area, directly above the note line.
        assert!(pos.x >= rect().left() && pos.x < rect().left() + 40.0, "x {}", pos.x);
        assert!(pos.y <= layout.line.top() && pos.y > layout.line.top() - 6.0, "y {} line top {}", pos.y, layout.line.top());
        // Unsure shows the dash, still drawn.
        let none = layers_with_key(None);
        assert_eq!(collect_key_text(&layout, &none, &on).unwrap().1, "\u{2014}");
        // Harmony off: nothing, whatever the layout.
        let off = settings(1, false);
        assert!(collect_key_text(&layout, &layers, &off).is_none());
        let off_layout = note_line_layout(rect(), 1.0, off.show_note_line, off.show_harmony);
        assert!(collect_key_text(&off_layout, &layers, &off).is_none());
        // Partials view: nothing.
        let partials = settings(0, true);
        assert!(collect_key_text(&layout, &layers, &partials).is_none());
        // With the note line hidden the text sits above the chord row.
        let no_line = PartialsOverlaySettings { show_note_line: false, ..on };
        let l2 = note_line_layout(rect(), 1.0, false, true);
        let (p2, _) = collect_key_text(&l2, &layers, &no_line).unwrap();
        assert!(p2.y <= l2.chord_row.top());
    }

    #[test]
    fn layout_reserves_chord_row_only_with_harmony() {
        let r = rect();
        for show_harmony in [true, false] {
            let s = settings(1, show_harmony);
            let l = note_line_layout(r, 1.0, s.show_note_line, s.show_harmony);
            if show_harmony {
                assert_eq!(l.chord_row.height(), th::PARTIAL_CHORD_ROW_PX);
                assert_eq!(l.trail_rect.bottom(), r.bottom() - th::PARTIAL_CHORD_ROW_PX - th::PARTIAL_NOTE_LINE_PX);
            } else {
                assert_eq!(l.chord_row.height(), 0.0);
                assert_eq!(l.trail_rect.bottom(), r.bottom() - th::PARTIAL_NOTE_LINE_PX);
            }
        }
        // The key text constant sits in theme.rs.
        assert_eq!(th::PARTIAL_KEY_TEXT_PX, 12.0);
    }

    #[test]
    fn paint_draws_the_key_text_only_with_harmony_on() {
        let has_key_text = |s: PartialsOverlaySettings| {
            let mut layers = layers_with_key(Some(a_minor()));
            let (trail, calm) = (TrailHistory::new(), CalmMarkers::new());
            let (nt, nc) = (NoteTrail::new(), CalmMarkers::new());
            let ctx = egui::Context::default();
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_partial_overlay(&painter, rect(), &trail, &calm, &nt, &nc, &mut layers, None, &s, -100.0, 0.0);
            });
            out.shapes.iter().any(|c| matches!(&c.shape, Shape::Text(t) if t.galley.text() == "A minor"))
        };
        assert!(has_key_text(settings(1, true)));
        assert!(!has_key_text(settings(1, false)));
        assert!(!has_key_text(settings(0, true)));
    }

    /// The whole piece (C Phrygian) fed into the pitch memory: bass notes, weights as the shares.
    fn gui_with_the_piece() -> OverlayGui {
        let mut gui = OverlayGui::new();
        gui.layers.memory.begin_hop(1, 48000.0, 2048);
        // C2, D#2, A#2, F2, C#2, G2, G#2 (bass range).
        for (f0, weight) in [
            (65.406, 61.0f32), (77.782, 45.0), (116.54, 43.0), (87.307, 4.5), (69.296, 2.9), (98.0, 1.1), (103.83, 1.1),
        ] {
            gui.layers.memory.add(f0, -20.0, 1.0, weight, 1.0);
        }
        gui.age_layers(0.0);
        gui
    }

    #[test]
    fn the_piece_fed_through_the_layers_reads_c_phrygian() {
        let gui = gui_with_the_piece();
        let k = gui.layers.key.expect("a key");
        assert_eq!((k.name().as_str(), k.decided), ("C Phrygian", true));
        let s = settings(1, true);
        let layout = note_line_layout(rect(), 1.0, s.show_note_line, s.show_harmony);
        assert_eq!(collect_key_text(&layout, &gui.layers, &s).unwrap().1, "C Phrygian");
    }

    #[test]
    fn hovering_the_key_text_gives_the_explanation() {
        let mut gui = gui_with_the_piece();
        let s = settings(1, true);
        let paint = |gui: &mut OverlayGui| {
            let ctx = egui::Context::default();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                gui.paint(&painter, rect(), None, &s, -100.0, 0.0);
            });
        };
        paint(&mut gui);
        let hit = gui.layers.key_hit.expect("the paint keeps the readout rectangle");
        assert!(hit.width() > 0.0 && hit.height() > 0.0);
        let taus = gui.layers.memory.taus();
        let want = gui.layers.key.unwrap().explain(taus.key, taus.centre);
        let text = gui.hovered_text(rect(), hit.center(), -100.0, 0.0, 1.0, 1).expect("key hover");
        assert_eq!(text, want);
        assert!(text.starts_with("C Phrygian") && text.contains("G# major"), "{text}");
        assert!(hit_test_key_text(hit.center(), &hit) && !hit_test_key_text(hit.right_bottom() + egui::vec2(40.0, 0.0), &hit));
        // Off the readout: no key text.
        assert!(gui.hovered_key(hit.right_bottom() + egui::vec2(200.0, 0.0)).is_none());
        // The dash (no key) explains nothing.
        gui.layers.key = None;
        paint(&mut gui);
        assert!(gui.hovered_key(hit.center()).is_none());
        // Harmony off or the Partials view: the readout is gone, no stale hover.
        let mut gui = gui_with_the_piece();
        paint(&mut gui);
        let hit = gui.layers.key_hit.unwrap();
        let off = settings(1, false);
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            gui.paint(&painter, rect(), None, &off, -100.0, 0.0);
        });
        assert!(gui.layers.key_hit.is_none() && gui.hovered_key(hit.center()).is_none());
    }

    #[test]
    fn a_partials_view_frame_clears_the_key_hit() {
        let mut gui = gui_with_the_piece();
        let paint = |gui: &mut OverlayGui, s: &PartialsOverlaySettings| {
            let ctx = egui::Context::default();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                gui.paint(&painter, rect(), None, s, -100.0, 0.0);
            });
        };
        paint(&mut gui, &settings(1, true));
        let hit = gui.layers.key_hit.expect("drawn in the Notes view");
        assert!(gui.hovered_key(hit.center()).is_some());
        // The Partials view draws no key readout: the old rectangle must not answer a hover.
        paint(&mut gui, &settings(0, true));
        assert!(gui.layers.key_hit.is_none());
        assert!(gui.hovered_key(hit.center()).is_none());
        assert!(gui.hovered_text(rect(), hit.center(), -100.0, 0.0, 1.0, 1).is_none_or(|t| !t.starts_with("C Phrygian")));
    }

    #[test]
    fn clearing_the_layers_clears_the_key_and_its_hold() {
        let mut gui = gui_with_the_piece();
        assert!(gui.layers.key.is_some());
        gui.layers.clear();
        assert!(gui.layers.key.is_none() && gui.layers.key_hit.is_none());
    }

    #[test]
    fn the_unsure_key_dash_uses_the_dim_label_colour() {
        let dash_colour = |key: Option<KeyReading>| {
            let mut layers = layers_with_key(key);
            let (trail, calm) = (TrailHistory::new(), CalmMarkers::new());
            let (nt, nc) = (NoteTrail::new(), CalmMarkers::new());
            let ctx = egui::Context::default();
            let s = settings(1, true);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_partial_overlay(&painter, rect(), &trail, &calm, &nt, &nc, &mut layers, None, &s, -100.0, 0.0);
            });
            out.shapes.iter().find_map(|c| match &c.shape {
                Shape::Text(t) if t.galley.text() == "\u{2014}" => Some(t.galley.job.sections[0].format.color),
                _ => None,
            })
        };
        assert_eq!(dash_colour(None), Some(th::LABEL_DIM));
        assert_eq!(dash_colour(Some(a_minor())), None, "a known key draws its name, not the dash");
    }
}

// ---- Note aurora Task 12: bar width, tunable memories, "now" outline ----

mod aurora_tuning {
    use nih_plug_egui::egui::{self, pos2, Rect, Shape};
    use spectral_forge::bridge::{OverlayGuiHandles, SharedState};
    use spectral_forge::dsp::note_tracker::harmony::{ChordReading, ChordReadings, Quality};
    use spectral_forge::dsp::note_tracker::memory::{freq_of_midi, TAU_BARS_S, TAU_CHORD_S, TAU_KEY_S};
    use spectral_forge::dsp::note_tracker::NoteMemory;
    use spectral_forge::dsp::partial_tracker::{
        CompactNote, OverlayItem, OverlayNoteFrame, OverlaySource, PartialState,
    };
    use spectral_forge::editor::partial_overlay::{
        collect_aurora_bars, collect_note_line, freq_to_x, note_line_layout, paint_aurora_bars, paint_partial_overlay, AuroraBar, CalmMarkers,
        NoteTrail, NotesLayers, OverlayGui, PartialsOverlaySettings, TrailHistory,
    };
    use spectral_forge::editor::theme as th;
    use spectral_forge::params::StereoLink;

    const SR: f32 = 48_000.0;
    const DB_MIN: f32 = -100.0;
    const DB_MAX: f32 = 0.0;
    const A3: f32 = 220.0;
    const C4: f32 = 261.6256;
    const E4: f32 = 329.6276;
    const G4: f32 = 391.9954;

    fn rect() -> Rect {
        Rect::from_min_max(pos2(10.0, 20.0), pos2(1610.0, 420.0))
    }

    fn x_of(midi: i32) -> f32 {
        freq_to_x(freq_of_midi(midi), rect(), SR / 2.0).unwrap()
    }

    // ---- bar fill: width relative to the semitone spacing ----

    fn one_bar(half_w: f32) -> AuroraBar {
        AuroraBar {
            midi: 57,
            x: 400.0,
            y_centre: 200.0,
            half_len: 100.0,
            half_w,
            strength: 1.0,
            brightness: 1.0,
            live_cents: None,
            hue_deg: 0.0,
            level_db: -20.0,
        }
    }

    fn mesh_vertices(bars: &[AuroraBar], r: Rect) -> Vec<Vec<egui::epaint::Vertex>> {
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_aurora_bars(&painter, bars, r, DB_MIN, DB_MAX, None);
        });
        out.shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Mesh(m) => Some(m.vertices.clone()),
                _ => None,
            })
            .collect()
    }

    fn x_extent<'a>(v: impl Iterator<Item = &'a egui::epaint::Vertex>) -> (f32, f32) {
        v.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v.pos.x), hi.max(v.pos.x)))
    }

    #[test]
    fn bar_is_drawn_to_its_half_width_with_a_core_fraction() {
        assert_eq!(th::PARTIAL_BAR_CORE_FRAC, 0.3);
        // The rows nearest the centre are at t = +-1/11: the bar is narrowed by sqrt(1 - t^2).
        let narrow = (1.0f32 - 1.0 / 121.0).sqrt();
        for half_w in [2.0f32, 6.5] {
            let meshes = mesh_vertices(&[one_bar(half_w)], rect());
            let verts: Vec<_> =
                meshes[0].iter().filter(|v| (v.pos.y - 200.0).abs() < 100.0 / 11.0 + 0.01).copied().collect();
            let (lo, hi) = x_extent(verts.iter());
            assert!((hi - lo - 2.0 * half_w * narrow).abs() < 0.01, "total width {} at {half_w}", hi - lo);
            let amax = verts.iter().map(|v| v.color.a()).max().unwrap();
            let (clo, chi) = x_extent(verts.iter().filter(|v| v.color.a() == amax));
            assert!((chi - clo - 2.0 * 0.3 * half_w * narrow).abs() < 0.01, "core width {}", chi - clo);
            // The gradient ends at zero alpha.
            assert!(verts.iter().filter(|v| v.pos.x == lo || v.pos.x == hi).all(|v| v.color.a() == 0));
        }
    }

    /// Bars of every semitone of `midis`, all strong, collected on `r` with `bar_fill`.
    fn neighbour_bars(r: Rect, midis: std::ops::Range<i32>, bar_fill: f32) -> Vec<AuroraBar> {
        let mut m = NoteMemory::new();
        m.begin_hop(1, SR, 2048);
        for midi in midis {
            m.add(freq_of_midi(midi), -20.0, 1.0, 1.0, 5.0);
        }
        let mut out = Vec::new();
        collect_aurora_bars(r, &m, &CalmMarkers::new(), DB_MIN, DB_MAX, 1.0, bar_fill, &mut out);
        out
    }

    /// x distance of one semitone on `r`'s axis.
    fn semitone_px(r: Rect) -> f32 {
        freq_to_x(freq_of_midi(70), r, SR / 2.0).unwrap() - freq_to_x(freq_of_midi(69), r, SR / 2.0).unwrap()
    }

    #[test]
    fn adjacent_bars_never_overlap() {
        for width in [400.0f32, 800.0, 1600.0] {
            let r = Rect::from_min_max(pos2(10.0, 20.0), pos2(10.0 + width, 420.0));
            let spacing = semitone_px(r);
            for bar_fill in [0.3f32, 0.55, 0.8, 1.0] {
                let bars = neighbour_bars(r, 16..100, bar_fill);
                assert_eq!(bars.len(), 84);
                // What is drawn, not only what the field says.
                let extents: Vec<_> = mesh_vertices(&bars, r).iter().map(|v| x_extent(v.iter())).collect();
                assert_eq!(extents.len(), bars.len());
                for w in extents.windows(2) {
                    let gap = w[1].0 - w[0].1;
                    assert!(gap > -0.01, "overlap {gap} px at width {width}, fill {bar_fill}");
                }
                for (w, b) in bars.windows(2).zip(&bars) {
                    let gap = (w[1].x - w[1].half_w) - (w[0].x + w[0].half_w);
                    assert!((gap - (1.0 - bar_fill) * spacing).abs() < 0.01, "gap {gap} at fill {bar_fill}");
                    assert!((b.half_w - 0.5 * bar_fill * spacing).abs() < 0.01);
                }
            }
        }
        // The default leaves a fifth of the spacing free; out of range / NaN fills are clamped.
        let r = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 400.0));
        let spacing = semitone_px(r);
        let half = |fill: f32| neighbour_bars(r, 57..58, fill)[0].half_w;
        let default = PartialsOverlaySettings::default().bar_fill;
        assert_eq!(default, 0.8);
        assert!((spacing - 2.0 * half(default) - 0.2 * spacing).abs() < 0.01);
        assert_eq!(half(50.0), half(1.0));
        assert_eq!(half(0.0), half(0.3));
        assert_eq!(half(f32::NAN), half(0.8));
    }

    #[test]
    fn narrow_rect_bars_keep_a_positive_finite_width() {
        for width in [1.0f32, 20.0, 100.0] {
            let r = Rect::from_min_max(pos2(0.0, 0.0), pos2(width, 400.0));
            let bars = neighbour_bars(r, 16..100, 0.3);
            assert_eq!(bars.len(), 84);
            assert!(bars.iter().all(|b| b.half_w.is_finite() && b.half_w > 0.0), "width {width}");
            assert!(mesh_vertices(&bars, r).iter().flatten().all(|v| v.pos.x.is_finite()));
        }
        // No width at all: no bar rather than a degenerate one.
        let r = Rect::from_min_max(pos2(0.0, 0.0), pos2(0.0, 400.0));
        assert!(neighbour_bars(r, 16..100, 0.8).is_empty());
    }

    fn calm_note(id: u32) -> CompactNote {
        CompactNote { id, f0_hz: A3, level_db: -50.0, state: PartialState::Active, ..CompactNote::EMPTY }
    }

    #[test]
    fn bar_hover_hit_width_is_the_drawn_half_width() {
        let r = Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 400.0));
        let spacing = semitone_px(r);
        for bar_fill in [0.3f32, 0.8, 1.0] {
            let mut gui = OverlayGui::new();
            for hop in 1..=30 {
                let mut f = Box::new(OverlayNoteFrame::EMPTY);
                f.hop = hop;
                f.sample_rate = SR;
                f.fft_size = 2048;
                f.source = OverlaySource::Main0 as u8;
                f.count = 1;
                f.notes[0] = calm_note(1);
                let thr = spectral_forge::editor::partial_overlay::note_frame_threshold_db(&f, -60.0);
                gui.note_calm.push_notes(&f, spectral_forge::editor::partial_overlay::calm_seconds(32, 120.0), thr);
            }
            for _ in 0..200 {
                gui.layers.memory.add(A3, -50.0, 1.0, 1.0, 0.05);
            }
            let s = PartialsOverlaySettings { enabled: true, view: 1, bar_fill, ..Default::default() };
            let ctx = egui::Context::default();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                gui.paint(&painter, r, None, &s, DB_MIN, DB_MAX);
            });
            let b = gui.layers.bar_scratch[0];
            let want = 0.5 * bar_fill * spacing;
            let mut hover = |dx: f32| {
                let on = pos2(b.x + dx, b.y_centre - b.half_len * 0.75);
                gui.hovered_text(r, on, DB_MIN, DB_MAX, 1.0, 1).is_some()
            };
            assert!(hover(want - 0.02) && hover(-(want - 0.02)), "fill {bar_fill}");
            assert!(!hover(want + 0.02) && !hover(-(want + 0.02)), "fill {bar_fill}");
        }
    }

    // ---- settings -> memory ----

    fn note_frame(hop: u64, notes: &[(u32, f32, f32)]) -> OverlayNoteFrame {
        let mut f = Box::new(OverlayNoteFrame::EMPTY);
        f.hop = hop;
        f.sample_rate = SR;
        f.fft_size = 2048;
        f.source = OverlaySource::Main0 as u8;
        f.count = notes.len() as u16;
        for (i, &(id, f0, lvl)) in notes.iter().enumerate() {
            f.notes[i] = CompactNote {
                id,
                f0_hz: f0,
                level_db: lvl,
                state: PartialState::Active,
                confidence: 0.9,
                ..CompactNote::EMPTY
            };
        }
        *f
    }

    fn settings_with(bar_decay_s: f32) -> PartialsOverlaySettings {
        PartialsOverlaySettings {
            enabled: true,
            view: 1,
            source: OverlaySource::Main0 as u8,
            bar_decay_s,
            ..Default::default()
        }
    }

    /// Plays A3 for 40 hops, then 300 silent hops (3.2 s), under `bar_decay_s`. Returns the
    /// accumulator of A3 before and after the silence.
    fn run_with_decay(bar_decay_s: f32) -> (f32, f32, f32) {
        let mut sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = settings_with(bar_decay_s);
        gui.update(&h, &mut s, StereoLink::Linked);
        for hop in 1..=40 {
            sh.overlay_tx.push(OverlayItem::Notes(note_frame(hop, &[(7, A3, -20.0)]))).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        let before = gui.layers.memory.bin(57).unwrap().acc;
        for hop in 41..=340 {
            sh.overlay_tx.push(OverlayItem::Notes(note_frame(hop, &[]))).ok().unwrap();
        }
        gui.update(&h, &mut s, StereoLink::Linked);
        let after = gui.layers.memory.bin(57).unwrap().acc;
        (before, after, gui.layers.memory.strength(57))
    }

    #[test]
    fn bar_decay_slider_value_reaches_the_memory_through_update() {
        let dt = (2048.0 / 4.0) / SR;
        let silent = 300.0 * dt;
        let (b1, a1, s1) = run_with_decay(1.0);
        let (b12, a12, s12) = run_with_decay(12.0);
        // The memory decayed over the silence by exp(-t / tau) for the slider's tau.
        assert!((a1 / b1 - (-silent / 1.0).exp()).abs() < 1e-3, "{} vs {}", a1 / b1, (-silent).exp());
        assert!((a12 / b12 - (-silent / 12.0).exp()).abs() < 1e-3, "{}", a12 / b12);
        assert!(s1 < s12, "a faster decay leaves less: {s1} vs {s12}");
        // The default is the 3 s tau.
        assert_eq!(PartialsOverlaySettings::default().bar_decay_s, TAU_BARS_S);
        let (bd, ad, _) = run_with_decay(TAU_BARS_S);
        assert!((ad / bd - (-silent / 3.0).exp()).abs() < 1e-3);
    }

    #[test]
    fn update_pushes_all_five_settings_clamped() {
        let sh = SharedState::new(2048, SR);
        let h = OverlayGuiHandles::from_shared(&sh);
        let mut gui = OverlayGui::new();
        let mut s = PartialsOverlaySettings {
            bar_fill: 9.0,
            bar_decay_s: f32::NAN,
            key_window_s: 1.0,
            now_window_s: 0.2,
            centre_window_s: 1.0,
            ..Default::default()
        };
        gui.update(&h, &mut s, StereoLink::Linked);
        assert_eq!((s.bar_fill, s.bar_decay_s, s.key_window_s, s.now_window_s, s.centre_window_s), (1.0, TAU_BARS_S, 10.0, 0.4, 3.0));
        let t = gui.layers.memory.taus();
        assert_eq!((t.bars, t.key, t.chord, t.centre), (TAU_BARS_S, 10.0, 0.4, 3.0));
        s.now_window_s = TAU_CHORD_S;
        s.key_window_s = TAU_KEY_S;
        gui.update(&h, &mut s, StereoLink::Linked);
        let t = gui.layers.memory.taus();
        assert_eq!((t.key, t.chord), (TAU_KEY_S, TAU_CHORD_S));
        // The layer state clears (source change etc.) without resetting the configured taus.
        s.now_window_s = 1.5;
        gui.update(&h, &mut s, StereoLink::Linked);
        let before = gui.layers.memory.taus();
        assert_eq!(before.chord, 1.5);
        gui.layers.clear();
        assert_eq!(gui.layers.memory.taus(), before);
    }

    // ---- "now" outline ----

    fn mem_with(adds: &[(f32, f32)], silence_s: f32) -> NoteMemory {
        // Each (f0, seconds) is fed, then `silence_s` passes; the rest is fed after the silence
        // when its `seconds` is negative (a note playing now).
        let mut m = NoteMemory::new();
        m.begin_hop(1, SR, 2048);
        for &(f, secs) in adds.iter().filter(|a| a.1 > 0.0) {
            for _ in 0..200 {
                m.add(f, -20.0, 1.0, 1.0, secs / 200.0);
            }
        }
        m.advance(silence_s);
        for &(f, secs) in adds.iter().filter(|a| a.1 < 0.0) {
            for _ in 0..200 {
                m.add(f, -20.0, 1.0, 1.0, -secs / 200.0);
            }
        }
        m
    }

    fn settings() -> PartialsOverlaySettings {
        PartialsOverlaySettings { enabled: true, view: 1, show_bars: true, show_note_line: true, ..Default::default() }
    }

    /// (centre x, stroke width, alpha, clip rect) of every "now" outline of a painted frame.
    fn outlines(layers: &mut NotesLayers, cursor: Option<egui::Pos2>, s: PartialsOverlaySettings) -> Vec<(f32, f32, u8, Rect)> {
        let empty = (TrailHistory::new(), CalmMarkers::new());
        let notes = (NoteTrail::new(), CalmMarkers::new());
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_partial_overlay(&painter, rect(), &empty.0, &empty.1, &notes.0, &notes.1, layers, cursor, &s, DB_MIN, DB_MAX);
        });
        let mut v: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Rect(r) if r.stroke.width > 0.0 => {
                    assert_eq!(r.stroke_kind, egui::StrokeKind::Inside);
                    Some((r.rect.center().x, r.stroke.width, r.stroke.color.a(), c.clip_rect))
                }
                _ => None,
            })
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    }

    fn blocks_of(layers: &NotesLayers) -> Vec<(i32, f32)> {
        let layout = note_line_layout(rect(), 1.0, true, false);
        let (mut b, mut t) = (Vec::new(), Vec::new());
        collect_note_line(&layout, &layers.memory, rect(), SR, &mut b, &mut t);
        b.iter().map(|b| (b.midi, b.now)).collect()
    }

    #[test]
    fn now_outline_only_for_notes_playing_now() {
        assert_eq!(
            (th::PARTIAL_NOW_OUTLINE_PX, th::PARTIAL_NOW_OUTLINE_L, th::PARTIAL_NOW_OUTLINE_C, th::PARTIAL_NOW_MIN),
            (2.0, 0.85, 0.10, 0.15)
        );
        // A3 was fed 5 s ago (a block from the 3 s bar memory, no longer in the 0.5 s one); C4 now.
        let mut layers = NotesLayers::new();
        layers.memory = mem_with(&[(A3, 10.0), (C4, -10.0)], 5.0);
        let blocks = blocks_of(&layers);
        assert!(layers.memory.strength(57) > th::PARTIAL_BAR_S_MIN && layers.memory.chord_strength(57) < th::PARTIAL_NOW_MIN);
        assert_eq!(blocks.iter().map(|b| b.0).collect::<Vec<_>>(), vec![57, 60], "both have a name block");
        assert_eq!(blocks[0].1, 0.0, "A3 is not playing now");
        assert!(blocks[1].1 >= th::PARTIAL_NOW_MIN);
        let o = outlines(&mut layers, None, settings());
        assert_eq!(o.len(), 1, "{o:?}");
        assert!((o[0].0 - x_of(60)).abs() < 0.01);
        assert_eq!(o[0].1, th::PARTIAL_NOW_OUTLINE_PX);
        // Without the note line there is no outline either.
        let o = outlines(&mut layers, None, PartialsOverlaySettings { show_note_line: false, ..settings() });
        assert!(o.is_empty());
    }

    #[test]
    fn now_outline_alpha_follows_now() {
        // chord strength 1 - exp(-acc): acc 0.51 -> 0.40, acc 0.17 -> 0.16 (just above the 0.15 minimum),
        // acc 0.1 -> 0.095 (below it), a long note -> 1.0.
        let mut layers = NotesLayers::new();
        let mut m = NoteMemory::new();
        m.begin_hop(1, SR, 2048);
        for (f, acc) in [(A3, 0.5108), (C4, 0.17), (E4, 0.1), (G4, 20.0)] {
            m.add(f, -20.0, 1.0, 1.0, acc);
        }
        layers.memory = m;
        let o = outlines(&mut layers, None, settings());
        let a = |midi: i32| o.iter().find(|r| (r.0 - x_of(midi)).abs() < 0.01).map(|r| r.2);
        assert_eq!(a(64), None, "0.095 is below PARTIAL_NOW_MIN");
        // Alpha is `now` clamped to 0.35..=1: 0.40 -> 102, 0.16 -> clamped to 0.35 -> 89, 1.0 -> 255.
        assert!((a(57).unwrap() as i32 - 102).abs() <= 2, "{:?}", a(57));
        assert!((a(60).unwrap() as i32 - 89).abs() <= 2, "{:?}", a(60));
        assert_eq!(a(67), Some(255));
        assert_eq!(o.len(), 3);
    }

    #[test]
    fn now_outline_is_dimmed_by_the_chord_hover_mask() {
        // C major C4 E4 G4 plus an A3 that the chord does not explain, all playing now.
        let mut layers = NotesLayers::new();
        layers.memory = mem_with(&[(A3, -10.0), (C4, -10.0), (E4, -10.0), (G4, -10.0)], 0.0);
        layers.chord = {
            let mut r = ChordReadings::default();
            r.list[0] = Some(ChordReading { root_pc: 0, quality: Quality::Maj, bass_pc: None, score: 1.0 });
            r
        };
        let s = PartialsOverlaySettings { show_harmony: true, ..settings() };
        let calm = outlines(&mut layers, None, s);
        assert_eq!(calm.len(), 4);
        assert!(calm.iter().all(|r| r.2 == 255));
        let l = layers.chord_label.expect("a chord label");
        let hov = outlines(&mut layers, Some(l.pos), s);
        let a = |midi: i32| hov.iter().find(|r| (r.0 - x_of(midi)).abs() < 0.01).unwrap().2;
        assert_eq!((a(60), a(64), a(67)), (255, 255, 255), "chord tones keep their outline");
        assert!((a(57) as i32 - 64).abs() <= 1, "A3 is dimmed to PARTIAL_BAR_DIM: {}", a(57));
    }

    #[test]
    fn outline_inside_line_clip() {
        // E0 sits at the left axis end and its block overhangs the curve area; the top-end note too.
        let mut layers = NotesLayers::new();
        layers.memory = mem_with(&[(freq_of_midi(16), -10.0), (A3, -10.0), (freq_of_midi(114), -10.0)], 0.0);
        let line = note_line_layout(rect(), 1.0, true, false).line;
        let o = outlines(&mut layers, None, settings());
        assert_eq!(o.len(), 3);
        for r in &o {
            assert!(line.contains_rect(r.3), "outline clip {:?} not inside the line {:?}", r.3, line);
        }
        assert!(o.iter().any(|r| r.0 - 11.0 < line.left()), "one block overhangs the line without the clip");
    }
}

// ---- Note aurora Task 13: hover help of the Tune panel ----

mod tune_help {
    use nih_plug_egui::egui::{self, pos2, Pos2, Rect, Shape};
    use spectral_forge::editor::partial_overlay::{help, OverlayGui, PartialsOverlaySettings};
    use spectral_forge::params::StereoLink;

    const LABELS: [&str; 14] = [
        "Threshold", "Gate", "Coast", "SC mode", "Matcher", "Pruning", "Note tol", "Calm", "Layers", "Bar fill",
        "Bar decay", "Key window", "Centre window", "Now window",
    ];

    #[test]
    fn every_tune_control_has_short_help() {
        let ids: Vec<&str> = help::ALL.iter().map(|h| h.0).collect();
        for label in LABELS.iter().chain(&["Bars", "Names", "Harmony"]) {
            assert!(ids.contains(label), "no help entry for {label}");
        }
        assert_eq!(ids.len(), LABELS.len() + 3);
        for (id, text) in help::ALL {
            assert!(!text.trim().is_empty(), "{id}");
            assert!(text.chars().count() <= 200, "{id}: {} chars", text.chars().count());
        }
    }

    struct Panel {
        ctx: egui::Context,
        gui: OverlayGui,
        s: PartialsOverlaySettings,
        /// Clock of the fed input, seconds (egui measures pointer velocity and click age by it).
        time: f64,
    }

    impl Panel {
        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
            let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(1400.0, 900.0));
            self.time += 1.0 / 60.0;
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
            let (gui, s) = (&mut self.gui, &mut self.s);
            let out = self.ctx.run(input, |ctx| {
                gui.controls_ui(ctx, screen.shrink(50.0), s, StereoLink::Linked, 1.0);
            });
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    Shape::Text(t) => Some((t.galley.job.text.clone(), t.galley.rect.translate(t.pos.to_vec2()))),
                    _ => None,
                })
                .collect()
        }

        /// A panel with the Tune disclosure open, and its texts.
        fn open() -> (Self, Vec<(String, Rect)>) {
            let ctx = egui::Context::default();
            ctx.style_mut(|st| {
                st.interaction.tooltip_delay = 0.0;
                st.interaction.show_tooltips_only_when_still = false;
            });
            let s = PartialsOverlaySettings { enabled: true, view: 1, ..Default::default() };
            let mut p = Self { ctx, gui: OverlayGui::new(), s, time: 0.0 };
            p.frame(vec![]);
            let texts = p.frame(vec![]);
            let at = texts.iter().find(|t| t.0 == "Tune").expect("Tune button").1.center();
            p.click(at);
            p.frame(vec![egui::Event::PointerMoved(pos2(5.0, 890.0))]);
            let texts = p.frame(vec![]);
            (p, texts)
        }

        fn click(&mut self, at: Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }

        /// The texts on screen while the pointer rests at `at`.
        fn hover(&mut self, at: Pos2) -> Vec<String> {
            self.frame(vec![egui::Event::PointerGone]);
            // egui shows no tooltip while the last click is more recent than the last pointer
            // movement: let the click age, then move between two positions (egui counts
            // movement only from a velocity).
            self.time += 1.0;
            self.frame(vec![]);
            self.frame(vec![egui::Event::PointerMoved(at + egui::vec2(1.0, 0.0))]);
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![]);
            self.frame(vec![]).into_iter().map(|t| t.0).collect()
        }
    }

    fn help_of(id: &str) -> &'static str {
        help::ALL.iter().find(|h| h.0 == id).unwrap().1
    }

    #[test]
    fn hovering_each_label_and_control_shows_its_help() {
        let (mut p, texts) = Panel::open();
        let find = |t: &str| texts.iter().rev().find(|x| x.0 == t).unwrap_or_else(|| panic!("no text {t}")).1.center();
        // (control id, point to hover): every label, every button, every slider's rail and value.
        let mut points: Vec<(&str, Pos2)> = LABELS.iter().map(|l| (*l, find(l))).collect();
        for (id, button) in [
            ("SC mode", "Mono"),
            ("SC mode", "Stereo"),
            ("Matcher", "Simple"),
            ("Matcher", "Full"),
            ("Pruning", "Level"),
            ("Pruning", "Mask"),
            ("Bars", "Bars"),
            ("Names", "Names"),
            ("Harmony", "Harmony"),
        ] {
            points.push((id, find(button)));
        }
        for d in ["1/128", "1/64", "1/32", "1/16", "1/8", "1/4"] {
            points.push(("Calm", find(d)));
        }
        // The second grid column starts at the first button of the SC mode row.
        let column_x = find("Mono").x;
        for (id, value) in [
            ("Threshold", "-60 dB"),
            ("Gate", "3.0 %"),
            ("Coast", "2 hops"),
            ("Note tol", "30 c"),
            ("Bar fill", "80%"),
            ("Bar decay", "3.0 s"),
            ("Key window", "60.0 s"),
            ("Centre window", "12.0 s"),
            ("Now window", "0.5 s"),
        ] {
            points.push((id, pos2(column_x + 20.0, find(id).y)));
            points.push((id, find(value)));
        }
        for (id, at) in points {
            let shown = p.hover(at);
            assert!(shown.iter().any(|t| t == help_of(id)), "{id} at {at:?}: {shown:?}");
            assert!(p.gui.over_tune_panel(at), "{id} at {at:?} is inside the Tune panel");
        }
        // Away from the panel no help shows.
        let away = pos2(100.0, 800.0);
        assert!(!p.gui.over_tune_panel(away));
        let shown = p.hover(away);
        assert!(help::ALL.iter().all(|h| !shown.iter().any(|t| t == h.1)));
    }

    #[test]
    fn over_tune_panel_is_false_once_the_panel_is_closed_or_the_overlay_off() {
        let (mut p, texts) = Panel::open();
        let find = |t: &str| texts.iter().rev().find(|x| x.0 == t).unwrap().1.center();
        let (tune, inside) = (find("Tune"), find("Threshold"));
        assert!(p.gui.over_tune_panel(inside));
        // Closed with its button: the old rect must not linger.
        p.click(tune);
        p.frame(vec![]);
        assert!(!p.gui.over_tune_panel(inside), "closed panel");
        // Open again, then the overlay is switched off while the disclosure stays open.
        p.time += 1.0;
        p.click(tune);
        p.frame(vec![]);
        assert!(p.gui.over_tune_panel(inside), "reopened");
        p.s.enabled = false;
        p.frame(vec![]);
        assert!(!p.gui.over_tune_panel(inside), "overlay off");
    }
}
