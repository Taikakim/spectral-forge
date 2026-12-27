use nih_plug_egui::egui::{self, Pos2, Ui};
use crate::dsp::modules::harmony::{HarmonyMode, HarmonyInharmonicSubmode};
use crate::dsp::pitch_hub::{ChordSnap, PitchSource};
use crate::dsp::modules::MAX_SLOTS;
use crate::editor::theme as th;
use crate::params::SpectralForgeParams;

#[derive(Clone, Default)]
pub struct HarmonyPopupState {
    pub open: bool,
    pub slot: usize,
    pub pos:  Pos2,
}

const MODES: &[(HarmonyMode, &str, &str)] = &[
    (HarmonyMode::Chordification, "Chordification",
     "Chordification — snaps out-of-chord bins toward the chord. Pitch source picks where the chord comes from (whole spectrum, tracked notes, sidechain notes or held MIDI keys); Snap moves bins one by one or notes whole. SPREAD controls the snap radius. Sidechain: only for the Sidechain notes source."),
    (HarmonyMode::Undertone, "Undertone",
     "Undertone — generates sub-octave partials below detected peaks, optionally blended with a 50/60/120 Hz hum-frequency weighting (COEFFICIENT). Use it for a synthesized sub-bass parallel to existing tonal content. Sidechain: not used."),
    (HarmonyMode::Companding, "Companding",
     "Companding — classifies bins as fundamentals vs harmonics via the harmonic-groups detector, then attenuates overtones by COEFFICIENT. Use it to thin a busy harmonic spectrum back to its fundamentals. Sidechain: not used."),
    (HarmonyMode::FormantRotation, "Formant Rotation",
     "Formant Rotation — extracts the spectral envelope via the cepstrum and shifts harmonics by the COEFFICIENT ratio (0.5×–2.0×) while preserving formants. Use it as a vowel-preserving pitch shifter on tonal material. Sidechain: not used."),
    (HarmonyMode::Lifter, "Lifter",
     "Lifter — cepstrum-domain shaping where SPREAD scales the low-quefrency (envelope) window and COEFFICIENT scales the high-quefrency (pitch) window. Heavy-CPU mode. Use it for surgical envelope/pitch separation. Sidechain: not used."),
    (HarmonyMode::Inharmonic, "Inharmonic",
     "Inharmonic — remaps partials toward stiffness, Bessel, or prime frequency grids (chosen via the inharmonic sub-mode picker). Use it for piano/membrane/atonal harmonic textures. Sidechain: not used."),
    (HarmonyMode::HarmonicGenerator, "Harmonic Generator",
     "Harmonic Generator — synthesises overtone series from detected peaks. SPREAD sets per-partial decay; COEFFICIENT sets harmonic count. Use it to brighten a dull source by adding controlled overtones. Sidechain: not used."),
    (HarmonyMode::Shuffler, "Shuffler",
     "Shuffler — random bin swaps within SPREAD-controlled reach. Threshold gates which bins are swap candidates. Use it as a textural scramble that ranges from chorus-like to wholesale spectral chaos. Sidechain: not used."),
];

const INHARMONIC_SUBMODES: &[(HarmonyInharmonicSubmode, &str, &str)] = &[
    (HarmonyInharmonicSubmode::Stiffness, "Stiffness", "Piano-string inharmonicity: f_n = n·f0·sqrt(1 + B·n²)"),
    (HarmonyInharmonicSubmode::Bessel,    "Bessel",    "Circular-membrane mode ratios (Bessel J0 zeros)"),
    (HarmonyInharmonicSubmode::Prime,     "Prime",     "Prime-number harmonic series"),
];

const PITCH_SOURCES: &[(PitchSource, &str, &str)] = &[
    (PitchSource::Spectrum, "Spectrum",
     "Spectrum — the chord is read from the whole spectrum of this input, major or minor only. This is the original Chordification behaviour."),
    (PitchSource::Notes, "Notes",
     "Notes — the chord comes from the tracked notes of this input. Steadier than Spectrum, with nine chord types; about 2 s after the notes stop the chord fades from memory, then is held 1 s."),
    (PitchSource::SidechainNotes, "Sidechain notes",
     "Sidechain notes — the chord comes from the tracked notes of the sidechain input, nine chord types. Needs an aux input; without one the audio passes through."),
    (PitchSource::Midi, "MIDI",
     "MIDI — the keys you hold are the chord, in any voicing. With no key held the audio passes through unchanged."),
];

const CHORD_SNAPS: &[(ChordSnap, &str, &str)] = &[
    (ChordSnap::ByBin, "By bin",
     "By bin — every out-of-chord bin moves to the nearest chord tone on its own. Works on any material, but a note's partials can drift apart."),
    (ChordSnap::ByNote, "By note",
     "By note — each tracked note moves whole, so its timbre holds. Needs tonal material. It hears the plugin's dry input: after an earlier slot in the plugin it moves where the dry partials were."),
];

pub fn pitch_source_label(src: PitchSource) -> &'static str {
    PITCH_SOURCES.iter().find(|e| e.0 == src).map_or("Unknown", |e| e.1)
}

pub fn pitch_source_hint(src: PitchSource) -> &'static str {
    PITCH_SOURCES.iter().find(|e| e.0 == src).map_or("", |e| e.2)
}

pub fn chord_snap_label(snap: ChordSnap) -> &'static str {
    CHORD_SNAPS.iter().find(|e| e.0 == snap).map_or("Unknown", |e| e.1)
}

pub fn chord_snap_hint(snap: ChordSnap) -> &'static str {
    CHORD_SNAPS.iter().find(|e| e.0 == snap).map_or("", |e| e.2)
}

pub fn mode_label(mode: HarmonyMode) -> &'static str {
    for &(m, label, _) in MODES {
        if m == mode { return label; }
    }
    "Unknown"
}

pub fn mode_hint(mode: HarmonyMode) -> &'static str {
    for &(m, _, hint) in MODES {
        if m == mode { return hint; }
    }
    ""
}

/// Render the popup if open. Call every frame from the main UI closure.
/// Returns true if the popup consumed a click.
///
/// UX note: stays open after a mode click so the user can also pick the
/// Inharmonic sub-mode in a single trip. Only the "Close" button dismisses.
pub fn show_popup(ui: &mut Ui, params: &SpectralForgeParams, scale: f32) -> bool {
    let key = egui::Id::new("harmony_popup_state");
    let state: HarmonyPopupState = ui.data(|d| d.get_temp(key).unwrap_or_default());
    if !state.open { return false; }

    let slot = state.slot;
    if slot >= MAX_SLOTS {
        ui.data_mut(|d| d.insert_temp(key, HarmonyPopupState::default()));
        return false;
    }

    let current_mode = params.slot_harmony_mode.lock()[slot];

    let mut new_state = state.clone();
    let mut consumed = false;

    egui::Area::new(egui::Id::new("harmony_popup_area"))
        .fixed_pos(state.pos)
        .constrain(true)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(220.0);
                ui.label(
                    egui::RichText::new("Harmony Mode")
                        .color(th::LABEL_DIM)
                        .size(th::scaled(th::FONT_SIZE_LABEL, scale))
                );
                ui.separator();

                for &(mode, label, hint) in MODES {
                    let selected = current_mode == mode;
                    let resp = ui.selectable_label(selected, label)
                        .on_hover_text(hint);
                    crate::editor::help_box::track_help_strings(ui, &resp, label, hint);
                    if resp.clicked() && !selected {
                        params.slot_harmony_mode.lock()[slot] = mode;
                        // Do NOT close: user may also want to set Inharmonic sub-mode.
                        consumed = true;
                    }
                }

                // Inharmonic sub-mode picker — only visible when Inharmonic is active.
                // Re-read mode so a mode click on this same frame takes effect immediately.
                let mode_now = params.slot_harmony_mode.lock()[slot];
                if mode_now == HarmonyMode::Inharmonic {
                    let current_sub = params.slot_harmony_inharmonic_submode.lock()[slot];
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Inharmonic Sub-mode")
                            .color(th::LABEL_DIM)
                            .size(th::scaled(th::FONT_SIZE_LABEL, scale))
                    );
                    for &(sub, label, hint) in INHARMONIC_SUBMODES {
                        let selected = current_sub == sub;
                        let resp = ui.selectable_label(selected, label)
                            .on_hover_text(hint);
                        if resp.clicked() && !selected {
                            params.slot_harmony_inharmonic_submode.lock()[slot] = sub;
                            consumed = true;
                        }
                    }
                }

                // Pitch source and Snap — Chordification only. Re-read the mode so a mode click
                // on this same frame takes effect immediately.
                if mode_now == HarmonyMode::Chordification {
                    let current_src = params.slot_pitch_source.lock()[slot];
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Pitch source")
                            .color(th::LABEL_DIM)
                            .size(th::scaled(th::FONT_SIZE_LABEL, scale))
                    );
                    for &(src, label, hint) in PITCH_SOURCES {
                        let selected = current_src == src;
                        let resp = ui.selectable_label(selected, label)
                            .on_hover_text(hint);
                        crate::editor::help_box::track_help_strings(ui, &resp, label, hint);
                        if resp.clicked() && !selected {
                            params.slot_pitch_source.lock()[slot] = src;
                            consumed = true;
                        }
                    }

                    let current_snap = params.slot_chord_snap.lock()[slot];
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Snap")
                            .color(th::LABEL_DIM)
                            .size(th::scaled(th::FONT_SIZE_LABEL, scale))
                    );
                    for &(snap, label, hint) in CHORD_SNAPS {
                        let selected = current_snap == snap;
                        let resp = ui.selectable_label(selected, label)
                            .on_hover_text(hint);
                        crate::editor::help_box::track_help_strings(ui, &resp, label, hint);
                        if resp.clicked() && !selected {
                            params.slot_chord_snap.lock()[slot] = snap;
                            consumed = true;
                        }
                    }
                }

                ui.separator();
                if ui.button("Close").clicked() {
                    new_state.open = false;
                    consumed = true;
                }
            });
        });

    ui.data_mut(|d| d.insert_temp(key, new_state));
    consumed
}

/// Open the popup for a slot at the given screen position.
pub fn open_at(ui: &mut Ui, slot: usize, pos: Pos2) {
    let key = egui::Id::new("harmony_popup_state");
    ui.data_mut(|d| d.insert_temp(key, HarmonyPopupState { open: true, slot, pos }));
}

/// Open the popup, or close it when it is already open for the same target. Lets the
/// button that opened the popup also close it (in addition to the Close button).
pub fn toggle_at(ui: &mut Ui, slot: usize, pos: Pos2) {
    let key = egui::Id::new("harmony_popup_state");
    let st: HarmonyPopupState = ui.data(|d| d.get_temp(key).unwrap_or_default());
    if st.open && st.slot == slot {
        ui.data_mut(|d| d.insert_temp(key, HarmonyPopupState::default()));
    } else {
        open_at(ui, slot, pos);
    }
}

/// True while the popup is open (for tests and callers).
pub fn is_open(ui: &Ui) -> bool {
    let key = egui::Id::new("harmony_popup_state");
    ui.data(|d| d.get_temp::<HarmonyPopupState>(key)).map_or(false, |s| s.open)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_label_roundtrip() {
        for &(mode, label, _) in MODES {
            assert_eq!(mode_label(mode), label,
                "mode_label({:?}) should be {:?}", mode, label);
        }
    }

    #[test]
    fn modes_count_is_eight() {
        assert_eq!(MODES.len(), 8, "expected exactly 8 HarmonyMode variants");
    }

    #[test]
    fn modes_have_no_duplicate_variants() {
        let mut seen = std::collections::HashSet::new();
        for &(mode, _, _) in MODES {
            // Use Debug repr as a surrogate for identity (mode is PartialEq+Eq).
            let key = format!("{:?}", mode);
            assert!(seen.insert(key.clone()), "duplicate mode variant: {}", key);
        }
    }

    #[test]
    fn popup_tables_cover_every_source_and_snap() {
        // The exhaustive matches force this test to be revisited when a variant is added.
        for src in [PitchSource::Spectrum, PitchSource::Notes, PitchSource::SidechainNotes, PitchSource::Midi] {
            match src {
                PitchSource::Spectrum | PitchSource::Notes
                | PitchSource::SidechainNotes | PitchSource::Midi => {}
            }
            assert_ne!(pitch_source_label(src), "Unknown", "{src:?} has a label");
            let hint = pitch_source_hint(src);
            assert!(!hint.is_empty() && hint.chars().count() <= 200,
                "{src:?} hint must be 1..=200 chars, got {}", hint.chars().count());
        }
        for snap in [ChordSnap::ByBin, ChordSnap::ByNote] {
            match snap { ChordSnap::ByBin | ChordSnap::ByNote => {} }
            assert_ne!(chord_snap_label(snap), "Unknown", "{snap:?} has a label");
            let hint = chord_snap_hint(snap);
            assert!(!hint.is_empty() && hint.chars().count() <= 200,
                "{snap:?} hint must be 1..=200 chars, got {}", hint.chars().count());
        }
        assert_eq!(PITCH_SOURCES.len(), 4);
        assert_eq!(CHORD_SNAPS.len(), 2);
    }

    #[test]
    fn by_note_hint_mentions_dry_input() {
        let hint = chord_snap_hint(ChordSnap::ByNote).to_lowercase();
        assert!(hint.contains("dry input"), "By note hears the dry input: {hint}");
        assert!(hint.contains("tonal"), "By note needs tonal material: {hint}");
    }

    #[test]
    fn submodes_count_is_three() {
        assert_eq!(INHARMONIC_SUBMODES.len(), 3,
            "expected exactly 3 HarmonyInharmonicSubmode variants");
    }
}

#[cfg(test)]
mod toggle_tests {
    use super::*;

    fn in_frame<R>(ctx: &egui::Context, mut f: impl FnMut(&mut Ui) -> R) -> R {
        let mut out = None;
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| { out = Some(f(ui)); });
        });
        out.unwrap()
    }

    /// The button that opens the popup closes it again for the same slot; for another slot
    /// it moves the popup instead of closing it.
    #[test]
    fn button_toggles_popup() {
        let ctx = egui::Context::default();
        let p = Pos2::new(10.0, 10.0);
        assert!(in_frame(&ctx, |ui| { toggle_at(ui, 1, p); is_open(ui) }));
        assert!(!in_frame(&ctx, |ui| { toggle_at(ui, 1, p); is_open(ui) }));
        assert!(in_frame(&ctx, |ui| { toggle_at(ui, 1, p); is_open(ui) }));
        assert!(in_frame(&ctx, |ui| { toggle_at(ui, 3, p); is_open(ui) }));
    }
}
