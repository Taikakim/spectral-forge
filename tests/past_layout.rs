//! Per-mode CurveLayout regression for Past. See
//! docs/superpowers/specs/2026-05-04-past-module-ux-design.md §1 + §4.

use spectral_forge::dsp::modules::past::{active_layout, PastMode};

#[test]
fn past_active_layout_granular_visible_curves() {
    let layout = active_layout(PastMode::Granular as u8);
    assert_eq!(layout.active, &[0u8, 1, 2, 3, 4], "Granular shows all 5 curves");
    // Every visible curve carries its mode name (UI spec §8, 2026-12-27)
    let mut got = layout.label_overrides.iter().copied().collect::<Vec<_>>();
    got.sort();
    let mut want: Vec<(u8, &'static str)> = vec![(0, "Blend"), (1, "Age"), (2, "Threshold"), (3, "Smear"), (4, "Mix")];
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn past_active_layout_decay_sorter_visible_curves() {
    // E-2: SPREAD (curve 3) now active in every mode with mode-specific
    // label override.
    let layout = active_layout(PastMode::DecaySorter as u8);
    assert_eq!(layout.active, &[0u8, 2, 3, 4]);
    let want: Vec<(u8, &'static str)> = vec![(0, "Level"), (2, "Threshold"), (3, "Smooth"), (4, "Mix")];
    let got = layout.label_overrides.iter().copied().collect::<Vec<_>>();
    assert_eq!(got, want);
}

#[test]
fn past_active_layout_convolution_visible_curves() {
    let layout = active_layout(PastMode::Convolution as u8);
    assert_eq!(layout.active, &[0u8, 1, 2, 3, 4]);
    let mut got = layout.label_overrides.iter().copied().collect::<Vec<_>>();
    got.sort();
    let mut want: Vec<(u8, &'static str)> = vec![(0, "Depth"), (1, "Delay"), (2, "Threshold"), (3, "Kernel"), (4, "Mix")];
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn past_active_layout_reverse_visible_curves() {
    let layout = active_layout(PastMode::Reverse as u8);
    assert_eq!(layout.active, &[0u8, 2, 3, 4]);
    let want: Vec<(u8, &'static str)> = vec![(0, "Keep"), (2, "Threshold"), (3, "Smear"), (4, "Mix")];
    let got = layout.label_overrides.iter().copied().collect::<Vec<_>>();
    assert_eq!(got, want);
}

#[test]
fn past_active_layout_stretch_visible_curves() {
    let layout = active_layout(PastMode::Stretch as u8);
    assert_eq!(layout.active, &[0u8, 3, 4]);
    let want: Vec<(u8, &'static str)> = vec![(0, "Keep"), (3, "Smear"), (4, "Mix")];
    let got = layout.label_overrides.iter().copied().collect::<Vec<_>>();
    assert_eq!(got, want);
}

#[test]
fn past_active_layout_help_for_non_empty_for_every_active_curve() {
    for mode in [
        PastMode::Granular, PastMode::DecaySorter, PastMode::Convolution,
        PastMode::Reverse, PastMode::Stretch,
    ] {
        let layout = active_layout(mode as u8);
        for &curve_idx in layout.active {
            let help = (layout.help_for)(curve_idx);
            assert!(
                !help.is_empty(),
                "help_for({curve_idx}) is empty for mode {mode:?}",
            );
        }
    }
}
