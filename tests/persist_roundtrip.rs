//! Verifies that the hand-written serialize_fields / deserialize_fields impl
//! in params.rs round-trips persist state faithfully.
//!
//! The `Params` trait methods are `pub` (they're part of the trait), but their
//! returned/accepted type is a `BTreeMap<String, String>` of serde-JSON blobs.
//! We call them directly via the trait to exercise the real code path.

use nih_plug::prelude::Params;
use spectral_forge::params::SpectralForgeParams;

#[test]
fn persist_roundtrip_active_curve() {
    let p1 = SpectralForgeParams::default();
    // Mutate one persist field.
    *p1.active_curve.lock() = 3;

    let serialized = p1.serialize_fields();
    assert!(serialized.contains_key("active_curve"), "active_curve not serialized");

    // Deserialize into a fresh params.
    let p2 = SpectralForgeParams::default();
    p2.deserialize_fields(&serialized);

    assert_eq!(*p2.active_curve.lock(), 3);
}

#[test]
fn persist_roundtrip_editing_slot() {
    let p1 = SpectralForgeParams::default();
    *p1.editing_slot.lock() = 5;

    let serialized = p1.serialize_fields();
    let p2 = SpectralForgeParams::default();
    p2.deserialize_fields(&serialized);

    assert_eq!(*p2.editing_slot.lock(), 5);
}

#[test]
fn persist_roundtrip_all_keys_present() {
    let p = SpectralForgeParams::default();
    let serialized = p.serialize_fields();

    // Every persist key that was in the original #[persist = "..."] list must appear.
    let expected_keys = [
        "editor_state", "curve_nodes", "active_curve", "active_tab",
        "phase_curve_nodes", "freeze_curve_nodes", "freeze_active_curve",
        "editing_slot", "fx_module_types", "slot_module_types", "slot_names",
        "slot_targets", "slot_gain_mode", "slot_future_mode", "slot_punch_mode",
        "slot_rhythm_mode", "slot_geometry_mode", "slot_modulate_mode",
        "slot_modulate_repel", "slot_modulate_sc_positioned",
        "slot_contrast_mode",
        "slot_circuit_mode", "slot_life_mode",
        "slot_past_mode", "slot_past_sort_key",
        "slot_kinetics_mode", "slot_kinetics_well_source", "slot_kinetics_mass_source",
        "slot_harmony_mode", "slot_harmony_inharmonic_submode",
        "slot_pitch_source", "slot_chord_snap",
        "slot_arp_grid", "slot_arp_trigger_source", "slot_curve_nodes",
        "editing_curve", "route_matrix", "fx_module_names",
        "fx_module_targets", "fx_route_matrix", "graph_db_max",
        "peak_falloff_ms", "ui_scale", "migrated_v1", "partials_overlay",
    ];
    for key in &expected_keys {
        assert!(serialized.contains_key(*key), "missing persist key: {}", key);
    }
    assert_eq!(serialized.len(), expected_keys.len(),
        "unexpected extra keys: {:?}", serialized.keys().collect::<Vec<_>>());
}

#[test]
fn partials_overlay_default_is_off() {
    use spectral_forge::editor::partial_overlay::PartialsOverlaySettings;
    let d = PartialsOverlaySettings::default();
    assert!(!d.enabled);
    assert_eq!(d.rel_threshold_db, -60.0);
    assert_eq!(d.gate_rel, 0.03);
    assert_eq!(d.coast_hops, 2);
    assert_eq!(d.hue_mode, 0);
    assert_eq!(d.source, 0);
    assert_eq!(d.sc_mode, 0);
    assert_eq!(d.calm_div, 32);
    assert_eq!((d.matcher, d.pruning), (0, 0));
    let p = SpectralForgeParams::default();
    assert!(!p.partials_overlay.lock().enabled);
}

#[test]
fn partials_overlay_survives_save_load() {
    use spectral_forge::editor::partial_overlay::PartialsOverlaySettings;
    let p1 = SpectralForgeParams::default();
    let s = PartialsOverlaySettings {
        enabled: true,
        hue_mode: 1,
        source: 3,
        rel_threshold_db: -45.0,
        gate_rel: 0.05,
        coast_hops: 5,
        sc_mode: 1,
        calm_div: 16,
        matcher: 1,
        pruning: 1,
        view: 1,
        note_tol_cents: 42.0,
        show_bars: false,
        show_note_line: false,
        show_harmony: true,
        bar_fill: 0.6,
        bar_decay_s: 4.0,
        key_window_s: 120.0,
        now_window_s: 0.8,
        centre_window_s: 20.0,
    };
    *p1.partials_overlay.lock() = s;
    let serialized = p1.serialize_fields();
    assert!(serialized.contains_key("partials_overlay"));
    let p2 = SpectralForgeParams::default();
    p2.deserialize_fields(&serialized);
    assert_eq!(*p2.partials_overlay.lock(), s);
}

#[test]
fn partials_overlay_missing_key_or_fields_load_defaults() {
    use spectral_forge::editor::partial_overlay::PartialsOverlaySettings;
    // Old saved state without the key: the overlay stays at its default (off).
    let p1 = SpectralForgeParams::default();
    let mut serialized = p1.serialize_fields();
    serialized.remove("partials_overlay");
    let p3 = SpectralForgeParams::default();
    p3.deserialize_fields(&serialized);
    assert_eq!(*p3.partials_overlay.lock(), PartialsOverlaySettings::default());
    // A blob with only some fields fills the rest from the defaults.
    serialized.insert("partials_overlay".into(), r#"{"enabled":true}"#.into());
    p3.deserialize_fields(&serialized);
    let got = *p3.partials_overlay.lock();
    assert!(got.enabled);
    assert_eq!(got.rel_threshold_db, -60.0);
    assert_eq!(got.coast_hops, 2);
    assert_eq!(got.calm_div, 32, "an old save without calm_div loads as 1/32");
    assert_eq!((got.matcher, got.pruning), (0, 0), "an old save without matcher/pruning loads as Simple/Level");
    // A save with only the new fields round-trips them.
    serialized.insert("partials_overlay".into(), r#"{"matcher":1,"pruning":1}"#.into());
    p3.deserialize_fields(&serialized);
    let got = *p3.partials_overlay.lock();
    assert_eq!((got.matcher, got.pruning), (1, 1));
}

#[test]
fn view_persists() {
    use spectral_forge::editor::partial_overlay::PartialsOverlaySettings;
    // Defaults: Partials view, 30 c note tolerance.
    let d = PartialsOverlaySettings::default();
    assert_eq!((d.view, d.note_tol_cents), (0, 30.0));
    // Roundtrip of the Notes view and a tolerance.
    let p1 = SpectralForgeParams::default();
    let s = PartialsOverlaySettings { enabled: true, view: 1, note_tol_cents: 22.0, ..Default::default() };
    *p1.partials_overlay.lock() = s;
    let serialized = p1.serialize_fields();
    let p2 = SpectralForgeParams::default();
    p2.deserialize_fields(&serialized);
    let got = *p2.partials_overlay.lock();
    assert_eq!((got.view, got.note_tol_cents), (1, 22.0));
    // An old save without the new fields loads Partials and 30 c.
    let mut old = serialized.clone();
    old.insert("partials_overlay".into(), r#"{"enabled":true,"matcher":1}"#.into());
    let p3 = SpectralForgeParams::default();
    p3.deserialize_fields(&old);
    let got = *p3.partials_overlay.lock();
    assert!(got.enabled);
    assert_eq!((got.view, got.note_tol_cents, got.matcher), (0, 30.0, 1));
    // A corrupt view loads as Partials.
    old.insert("partials_overlay".into(), r#"{"view":7}"#.into());
    p3.deserialize_fields(&old);
    assert_eq!(p3.partials_overlay.lock().view, 0);
}

#[test]
fn settings_old_save_loads_with_layer_defaults() {
    use spectral_forge::editor::partial_overlay::PartialsOverlaySettings;
    let d = PartialsOverlaySettings::default();
    assert_eq!((d.show_bars, d.show_note_line, d.show_harmony), (true, true, false));
    // A save from before the layer flags existed: the flags take their defaults, the rest loads.
    let p = SpectralForgeParams::default();
    let mut ser = p.serialize_fields();
    ser.insert(
        "partials_overlay".into(),
        r#"{"enabled":true,"hue_mode":1,"source":0,"rel_threshold_db":-50.0,"gate_rel":0.03,"coast_hops":2,"sc_mode":0,"calm_div":16,"matcher":1,"pruning":0,"view":1,"note_tol_cents":25.0}"#.into(),
    );
    let p2 = SpectralForgeParams::default();
    p2.deserialize_fields(&ser);
    let got = *p2.partials_overlay.lock();
    assert!(got.enabled);
    assert_eq!((got.show_bars, got.show_note_line, got.show_harmony), (true, true, false));
    assert_eq!((got.view, got.calm_div, got.matcher, got.note_tol_cents), (1, 16, 1, 25.0));
    // Only some flags saved: the others keep their defaults.
    ser.insert("partials_overlay".into(), r#"{"show_bars":false}"#.into());
    p2.deserialize_fields(&ser);
    let got = *p2.partials_overlay.lock();
    assert_eq!((got.show_bars, got.show_note_line, got.show_harmony), (false, true, false));
    // A flag of the wrong type fails the whole blob (serde has no per-field fallback here):
    // the overlay settings keep their previous value rather than panicking.
    let before = *p2.partials_overlay.lock();
    ser.insert("partials_overlay".into(), r#"{"enabled":true,"show_bars":"x"}"#.into());
    p2.deserialize_fields(&ser);
    assert_eq!(*p2.partials_overlay.lock(), before);
}

#[test]
fn settings_roundtrip_keeps_layer_flags() {
    use spectral_forge::editor::partial_overlay::PartialsOverlaySettings;
    for (b, n, h) in [(false, false, true), (true, false, true), (false, true, false)] {
        let p1 = SpectralForgeParams::default();
        *p1.partials_overlay.lock() = PartialsOverlaySettings {
            enabled: true,
            show_bars: b,
            show_note_line: n,
            show_harmony: h,
            ..Default::default()
        };
        let ser = p1.serialize_fields();
        let p2 = SpectralForgeParams::default();
        p2.deserialize_fields(&ser);
        let got = *p2.partials_overlay.lock();
        assert_eq!((got.show_bars, got.show_note_line, got.show_harmony), (b, n, h));
    }
}

#[test]
fn settings_new_fields_default_and_roundtrip() {
    use spectral_forge::editor::partial_overlay::PartialsOverlaySettings;
    let d = PartialsOverlaySettings::default();
    assert_eq!((d.bar_fill, d.bar_decay_s, d.key_window_s, d.now_window_s, d.centre_window_s), (0.8, 3.0, 60.0, 0.5, 12.0));
    // (The params struct is large: two instances only, to keep the test thread's stack small.)
    let p = SpectralForgeParams::default();
    let q = SpectralForgeParams::default();
    let mut ser = p.serialize_fields();
    let mut load = |json: &str| {
        ser.insert("partials_overlay".into(), json.into());
        q.deserialize_fields(&ser);
        let got = *q.partials_overlay.lock();
        got
    };
    // A save from before the fields existed loads the defaults and keeps the rest.
    let got = load(r#"{"enabled":true,"view":1,"show_harmony":true}"#);
    assert!(got.enabled && got.show_harmony && got.view == 1);
    assert_eq!((got.bar_fill, got.bar_decay_s, got.key_window_s, got.now_window_s, got.centre_window_s), (0.8, 3.0, 60.0, 0.5, 12.0));
    // Values round-trip through serde_json.
    let want = PartialsOverlaySettings {
        bar_fill: 0.55,
        bar_decay_s: 7.5,
        key_window_s: 240.0,
        now_window_s: 1.25,
        centre_window_s: 25.0,
        ..Default::default()
    };
    let got = load(&serde_json::to_string(&want).unwrap());
    assert_eq!(got, want);
    // Out-of-range values clamp; nothing panics.
    let got = load(r#"{"bar_fill":99.0,"bar_decay_s":0.0,"key_window_s":-5.0,"now_window_s":1e30}"#);
    assert_eq!((got.bar_fill, got.bar_decay_s, got.key_window_s, got.now_window_s), (1.0, 1.0, 10.0, 2.0));
    let got = load(r#"{"bar_fill":0.01,"bar_decay_s":100.0,"key_window_s":1e9,"now_window_s":0.0}"#);
    assert_eq!((got.bar_fill, got.bar_decay_s, got.key_window_s, got.now_window_s), (0.3, 12.0, 600.0, 0.4));
    // The centre window clamps to 3..=60 s; a save from before it existed loads 12 s.
    assert_eq!(load(r#"{"centre_window_s":1.0}"#).centre_window_s, 3.0);
    assert_eq!(load(r#"{"centre_window_s":1e9}"#).centre_window_s, 60.0);
    assert_eq!(load(r#"{"centre_window_s":1e39}"#).centre_window_s, 12.0);
    assert_eq!(load(r#"{"centre_window_s":30.0}"#).centre_window_s, 30.0);
    // Values below the raised minima of a save from the previous build.
    let got = load(r#"{"key_window_s":5.0,"now_window_s":0.2}"#);
    assert_eq!((got.key_window_s, got.now_window_s), (10.0, 0.4));
    // A value too large for f32 reads as infinity: the default.
    let got = load(r#"{"bar_fill":1e39}"#);
    assert_eq!(got.bar_fill, 0.8);
    // A save that still holds the removed `bar_width` loads: the unknown key is ignored.
    let got = load(r#"{"enabled":true,"view":1,"bar_width":2.5,"bar_decay_s":4.0}"#);
    assert_eq!((got.enabled, got.view, got.bar_fill, got.bar_decay_s), (true, 1, 0.8, 4.0));
    // A value of the wrong type fails the whole blob: the previous value stays, no panic.
    let before = *q.partials_overlay.lock();
    let got = load(r#"{"bar_fill":"NaN"}"#);
    assert_eq!(got, before);
}

#[test]
fn pitch_source_and_chord_snap_roundtrip() {
    use spectral_forge::dsp::pitch_hub::{ChordSnap, PitchSource};
    let p1 = SpectralForgeParams::default();
    assert_eq!(*p1.slot_pitch_source.lock(), [PitchSource::Spectrum; 9]);
    assert_eq!(*p1.slot_chord_snap.lock(), [ChordSnap::ByBin; 9]);
    p1.slot_pitch_source.lock()[3] = PitchSource::Midi;
    p1.slot_chord_snap.lock()[3] = ChordSnap::ByNote;
    let serialized = p1.serialize_fields();
    let p2 = SpectralForgeParams::default();
    p2.deserialize_fields(&serialized);
    assert_eq!(p2.slot_pitch_source.lock()[3], PitchSource::Midi);
    assert_eq!(p2.slot_chord_snap.lock()[3], ChordSnap::ByNote);
    assert_eq!(p2.slot_pitch_source.lock()[0], PitchSource::Spectrum);
    assert_eq!(p2.slot_chord_snap.lock()[0], ChordSnap::ByBin);
}

#[test]
fn old_project_without_pitch_keys_loads_defaults() {
    use spectral_forge::dsp::pitch_hub::{ChordSnap, PitchSource};
    let p1 = SpectralForgeParams::default();
    let mut serialized = p1.serialize_fields();
    serialized.remove("slot_pitch_source");
    serialized.remove("slot_chord_snap");
    // Keys absent: a fresh instance keeps the defaults.
    let p3 = SpectralForgeParams::default();
    p3.deserialize_fields(&serialized);
    assert_eq!(*p3.slot_pitch_source.lock(), [PitchSource::Spectrum; 9]);
    assert_eq!(*p3.slot_chord_snap.lock(), [ChordSnap::ByBin; 9]);
}
