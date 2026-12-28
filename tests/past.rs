use num_complex::Complex;
use spectral_forge::dsp::phase::PhaseRotator;
use spectral_forge::dsp::modules::ModuleContext;

#[test]
fn phase_rotator_zero_delta_is_identity() {
    let r = PhaseRotator::new();
    let c = Complex::new(1.0_f32, 0.0);
    let out = r.rotate(c, 0.0, 0.0);
    assert!((out.re - 1.0).abs() < 1e-5);
    assert!((out.im - 0.0).abs() < 1e-5);
}

#[test]
fn phase_rotator_pi_rotation_negates() {
    let r = PhaseRotator::new();
    // Rotation amount = freq_offset * time_delta * 2π. Pick freq_offset=0.5, time_delta=1.0
    // → rotation = π → multiplies by exp(iπ) = -1.
    let c = Complex::new(2.0_f32, 0.0);
    let out = r.rotate(c, 0.5, 1.0);
    assert!((out.re - -2.0).abs() < 1e-3, "expected ~-2.0, got {}", out.re);
    assert!(out.im.abs() < 1e-3, "imaginary should be ~0, got {}", out.im);
}

#[test]
fn phase_rotator_lut_quantum_under_threshold() {
    // 1024-entry LUT covers 2π with floor-truncation, so the worst-case
    // angular offset before a LUT step advances is one full step:
    // 2π/1024 ≈ 0.006135 rad. Max sin/cos error is therefore ≈ 0.006135.
    // Probe at i + 0.5 — the midpoint between LUT entries — to actually
    // exercise truncation quantization. Tolerance 0.007 covers the bound
    // with a small margin.
    let r = PhaseRotator::new();
    let c = Complex::new(1.0_f32, 0.0);
    for i in 0..1024 {
        let theta = (i as f32 + 0.5) / 1024.0;
        let out = r.rotate(c, theta, 1.0);
        let expected = Complex::from_polar(1.0, theta * std::f32::consts::TAU);
        assert!((out.re - expected.re).abs() < 0.007, "entry {} re error", i);
        assert!((out.im - expected.im).abs() < 0.007, "entry {} im error", i);
    }
}

#[test]
fn module_context_has_if_offset_field() {
    // Field exists and is Option<&[f32]>. We don't assert its content here —
    // that's Pipeline's responsibility, exercised in tests/past_pipeline.rs.
    let ctx = ModuleContext::new(
        48000.0, 2048, 1025, 10.0, 100.0, 1.0, 0.5, false, false,
    );
    assert!(ctx.if_offset.is_none());
}

#[test]
fn past_module_constructs_and_reports_curves() {
    use spectral_forge::dsp::modules::{create_module, ModuleType};
    let m = create_module(ModuleType::Past, 48000.0, 2048);
    assert_eq!(m.module_type(), ModuleType::Past);
    assert_eq!(m.num_curves(), 5);
    assert_eq!(m.tail_length(), 0);
}

#[test]
fn granular_replaces_bin_with_history_at_offset_when_amount_high() {
    use spectral_forge::dsp::history_buffer::HistoryBuffer;
    use spectral_forge::dsp::modules::past::{PastModule, PastMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    // History has bin 100 = magnitude 5.0 at age 8 frames.
    let mut h = HistoryBuffer::new(1, 64, 256);
    for i in 0..16 {
        let mut frame = vec![Complex::new(0.0, 0.0); 256];
        if i == 7 { frame[100] = Complex::new(5.0, 0.0); }
        h.write_hop(0, &frame);
        h.advance_after_all_channels_written();
    }

    let mut m = PastModule::new(48000.0, 2048);
    m.set_mode(PastMode::Granular);
    // Disable post-mode soft-clip (Task 11) so the assertion below sees raw
    // kernel output rather than the soft-clipped magnitude.
    m.set_scalars(spectral_forge::dsp::modules::past::PastScalars {

        ..spectral_forge::dsp::modules::past::PastScalars::safe_default()
    });

    let mut bins = vec![Complex::new(1.0, 0.0); 256];
    let amount    = vec![1.0_f32; 256];
    let time      = vec![8.0 / 64.0; 256];     // map → age 8 frames
    let threshold = vec![0.0_f32; 256];
    let spread    = vec![0.0_f32; 256];
    let mix       = vec![1.0_f32; 256];
    let curves: Vec<&[f32]> = vec![&amount, &time, &threshold, &spread, &mix];
    let mut supp = vec![0.0_f32; 256];
    let mut ctx = ModuleContext::new(48000.0, 2048, 256, 10.0, 100.0, 1.0, 0.5, false, false);
    ctx.history = Some(&h);

    // Note: process() now takes physics: Option<&mut BinPhysics> between supp and ctx.
    m.process(0, StereoLink::Linked, FxChannelTarget::All,
              &mut bins, None, &curves, &mut supp, None, &ctx);

    assert!((bins[100].re - 5.0).abs() < 0.5,
        "expected bin[100] re ≈ 5.0, got {}", bins[100].re);
}

#[test]
fn decay_sorter_long_ringing_bin_lands_at_low_output_bin() {
    use spectral_forge::dsp::history_buffer::HistoryBuffer;
    use spectral_forge::dsp::modules::past::{PastModule, PastMode, SortKey};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    // Build history where bin 200 = stable 1.0 for 40 frames (long decay)
    // and bin 100 = single spike at frame 0 (fast decay).
    let mut h = HistoryBuffer::new(1, 64, 256);
    for i in 0..40 {
        let mut frame = vec![Complex::new(0.0, 0.0); 256];
        if i == 0 { frame[100] = Complex::new(1.0, 0.0); }
        frame[200] = Complex::new(1.0, 0.0);
        h.write_hop(0, &frame);
        h.advance_after_all_channels_written();
    }

    let mut m = PastModule::new(48000.0, 2048);
    m.set_mode(PastMode::DecaySorter);
    m.set_sort_key(SortKey::Decay);

    let mut bins = vec![Complex::new(0.0, 0.0); 256];
    bins[100] = Complex::new(0.7, 0.0);
    bins[200] = Complex::new(0.9, 0.0);

    let amount    = vec![1.0_f32; 256];
    let time      = vec![0.0_f32; 256];
    let threshold = vec![0.05_f32; 256];
    let spread    = vec![0.0_f32; 256];
    let mix       = vec![1.0_f32; 256];
    let curves: Vec<&[f32]> = vec![&amount, &time, &threshold, &spread, &mix];
    let mut supp = vec![0.0_f32; 256];
    let mut ctx = ModuleContext::new(48000.0, 2048, 256, 10.0, 100.0, 1.0, 0.5, false, false);
    ctx.history = Some(&h);

    // Note: process() takes physics: Option<&mut BinPhysics> between supp and ctx.
    m.process(0, StereoLink::Linked, FxChannelTarget::All,
              &mut bins, None, &curves, &mut supp, None, &ctx);

    assert!(bins[10].norm() > 0.5,
        "lowest output slot should hold long-ringing partial, got {}", bins[10].norm());
    assert!(bins[200].norm() < 0.2,
        "bin 200 should have been moved out, got {}", bins[200].norm());
}

#[test]
fn convolution_takes_geometric_mean_of_now_and_delayed_capped() {
    use spectral_forge::dsp::history_buffer::HistoryBuffer;
    use spectral_forge::dsp::modules::past::{PastModule, PastMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut h = HistoryBuffer::new(1, 32, 256);
    for i in 0..16 {
        let mut frame = vec![Complex::new(0.0, 0.0); 256];
        if i == 11 { frame[50] = Complex::new(2.0, 0.0); }
        h.write_hop(0, &frame);
        h.advance_after_all_channels_written();
    }
    let mut m = PastModule::new(48000.0, 2048);
    m.set_mode(PastMode::Convolution);
    // Disable post-mode soft-clip (Task 11) so the assertion below sees raw
    // multiplicative kernel output rather than the soft-clipped magnitude.
    m.set_scalars(spectral_forge::dsp::modules::past::PastScalars {

        ..spectral_forge::dsp::modules::past::PastScalars::safe_default()
    });

    let mut bins = vec![Complex::new(0.0, 0.0); 256];
    bins[50] = Complex::new(3.0, 0.0);

    let amount    = vec![1.0_f32; 256];
    let time      = vec![4.0 / 32.0; 256];
    let threshold = vec![0.0_f32; 256];
    let spread    = vec![0.0_f32; 256];
    let mix       = vec![1.0_f32; 256];
    let curves: Vec<&[f32]> = vec![&amount, &time, &threshold, &spread, &mix];
    let mut supp = vec![0.0_f32; 256];
    let mut ctx = ModuleContext::new(48000.0, 2048, 256, 10.0, 100.0, 1.0, 0.5, false, false);
    ctx.history = Some(&h);

    // Note: process() takes physics: Option<&mut BinPhysics> between supp and ctx.
    m.process(0, StereoLink::Linked, FxChannelTarget::All,
              &mut bins, None, &curves, &mut supp, None, &ctx);

    // Geometric mean of current 3.0 and historic 2.0 at Depth=1, Mix=1.
    assert!((bins[50].re - 6.0_f32.sqrt()).abs() < 1e-3,
        "expected ~2.449, got {}", bins[50].re);

    // A historic bin far louder than the current one counts for 4x at most: +6 dB.
    bins[50] = Complex::new(0.01, 0.0);
    m.process(0, StereoLink::Linked, FxChannelTarget::All,
              &mut bins, None, &curves, &mut supp, None, &ctx);
    assert!((bins[50].norm() - 0.02).abs() < 1e-5,
        "expected the +6 dB cap, got {}", bins[50].norm());
}

#[test]
fn reverse_reads_backward_through_history() {
    use spectral_forge::dsp::history_buffer::HistoryBuffer;
    use spectral_forge::dsp::modules::past::{PastModule, PastMode, PastScalars};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut h = HistoryBuffer::new(1, 32, 256);
    for i in 0..16 {
        let mut frame = vec![Complex::new(0.0, 0.0); 256];
        frame[30] = Complex::new(i as f32 + 1.0, 0.0);
        h.write_hop(0, &frame);
        h.advance_after_all_channels_written();
    }

    let mut m = PastModule::new(48000.0, 2048);
    m.set_mode(PastMode::Reverse);
    // Scalar window drives the reverse read length now (Task 9). Half of
    // capacity_frames (32) = 16, matching the TIME=0.5 average from the
    // pre-Task-9 curve-averaging behaviour.
    m.set_scalars(PastScalars { window_frames: 16, ..PastScalars::safe_default() });

    let amount    = vec![1.0_f32; 256];
    let time      = vec![0.5_f32; 256];
    let threshold = vec![0.0_f32; 256];
    let spread    = vec![0.0_f32; 256];
    let mix       = vec![1.0_f32; 256];
    let curves: Vec<&[f32]> = vec![&amount, &time, &threshold, &spread, &mix];

    let mut readings: Vec<f32> = Vec::new();
    for _ in 0..3 {
        let mut bins = vec![Complex::new(0.0, 0.0); 256];
        // Non-zero input at bin 30 so the new dBFS-aligned gate (mag_sq ≥ 1e-8 at
        // curve floor) lets the kernel run. With mix=1.0 the kernel still overwrites
        // bins[30] with the history value, so the assertions below remain valid.
        bins[30] = Complex::new(0.5, 0.0);
        let mut supp = vec![0.0_f32; 256];
        let mut ctx = ModuleContext::new(48000.0, 2048, 256, 10.0, 100.0, 1.0, 0.5, false, false);
        ctx.history = Some(&h);
        // Note: process() takes physics: Option<&mut BinPhysics> between supp and ctx.
        m.process(0, StereoLink::Linked, FxChannelTarget::All,
                  &mut bins, None, &curves, &mut supp, None, &ctx);
        readings.push(bins[30].re);
    }
    // Most-recent frame magnitude is 16.0 (i=15, value i+1=16). Backward order:
    // hop 0 reads age 0 (16), hop 1 reads age 1 (15), hop 2 reads age 2 (14).
    assert!((readings[0] - 16.0).abs() < 0.5, "hop 0 = {}", readings[0]);
    assert!((readings[1] - 15.0).abs() < 0.5, "hop 1 = {}", readings[1]);
    assert!((readings[2] - 14.0).abs() < 0.5, "hop 2 = {}", readings[2]);
}

#[test]
fn stretch_at_unity_rate_returns_recent_history() {
    use spectral_forge::dsp::history_buffer::HistoryBuffer;
    use spectral_forge::dsp::modules::past::{PastModule, PastMode, PastScalars};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut h = HistoryBuffer::new(1, 32, 256);
    for _ in 0..32 {
        let mut frame = vec![Complex::new(0.0, 0.0); 256];
        frame[80] = Complex::new(2.0, 0.0);
        h.write_hop(0, &frame);
        h.advance_after_all_channels_written();
    }

    let mut m = PastModule::new(48000.0, 2048);
    m.set_mode(PastMode::Stretch);
    // Scalar rate drives stretch now (Task 10). rate=1.0 is unity, matching the
    // pre-Task-10 TIME=0.5 curve-averaging behaviour.
    m.set_scalars(PastScalars { rate: 1.0, ..PastScalars::safe_default() });

    let mut bins = vec![Complex::new(0.0, 0.0); 256];
    let amount    = vec![1.0_f32; 256];
    let time      = vec![0.5_f32; 256];
    let threshold = vec![0.0_f32; 256];
    let spread    = vec![0.0_f32; 256];
    let mix       = vec![1.0_f32; 256];
    let curves: Vec<&[f32]> = vec![&amount, &time, &threshold, &spread, &mix];
    let mut supp = vec![0.0_f32; 256];
    let mut ctx = ModuleContext::new(48000.0, 2048, 256, 10.0, 100.0, 1.0, 0.5, false, false);
    ctx.history = Some(&h);

    m.process(0, StereoLink::Linked, FxChannelTarget::All,
              &mut bins, None, &curves, &mut supp, None, &ctx);
    assert!((bins[80].norm() - 2.0).abs() < 0.5,
        "expected ~2.0 at unity rate, got {}", bins[80].norm());
}

#[test]
fn stretch_at_half_rate_advances_read_phase_slowly() {
    use spectral_forge::dsp::history_buffer::HistoryBuffer;
    use spectral_forge::dsp::modules::past::{PastModule, PastMode, PastScalars};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};

    let mut h = HistoryBuffer::new(1, 32, 256);
    for i in 0..32 {
        let mut frame = vec![Complex::new(0.0, 0.0); 256];
        frame[80] = Complex::new(i as f32, 0.0);
        h.write_hop(0, &frame);
        h.advance_after_all_channels_written();
    }
    let mut m = PastModule::new(48000.0, 2048);
    m.set_mode(PastMode::Stretch);
    // Scalar rate drives stretch now (Task 10). rate=0.5 is half-speed, matching
    // the pre-Task-10 TIME=0.25 curve-averaging behaviour (4^(2*0.25-1) = 0.5).
    m.set_scalars(PastScalars { rate: 0.5, ..PastScalars::safe_default() });

    let amount    = vec![1.0_f32; 256];
    let time      = vec![0.25_f32; 256];
    let threshold = vec![0.0_f32; 256];
    let spread    = vec![0.0_f32; 256];
    let mix       = vec![1.0_f32; 256];
    let curves: Vec<&[f32]> = vec![&amount, &time, &threshold, &spread, &mix];

    let mut readings: Vec<f32> = Vec::new();
    for _ in 0..4 {
        let mut bins = vec![Complex::new(0.0, 0.0); 256];
        let mut supp = vec![0.0_f32; 256];
        let mut ctx = ModuleContext::new(48000.0, 2048, 256, 10.0, 100.0, 1.0, 0.5, false, false);
        ctx.history = Some(&h);
        m.process(0, StereoLink::Linked, FxChannelTarget::All,
                  &mut bins, None, &curves, &mut supp, None, &ctx);
        readings.push(bins[80].norm());
    }
    // Sanity: kernel must actually run. With bins seeded to 0 and MIX=1, a no-op
    // implementation would leave readings all zero, vacuously satisfying delta<4.
    assert!(readings[0] > 0.5,
        "kernel did not produce output at hop 0; readings[0] = {}", readings[0]);
    // Slower rate ⇒ adjacent readings should be closer together than at unity rate.
    let delta = (readings[3] - readings[0]).abs();
    assert!(delta < 4.0, "read_phase should advance slowly at half rate, delta {}", delta);
}

#[test]
fn set_past_mode_changes_dispatch() {
    use spectral_forge::dsp::modules::past::{PastModule, PastMode, SortKey};
    use spectral_forge::dsp::modules::SpectralModule;
    let mut m = PastModule::new(48000.0, 2048);
    // Exercise set_past_mode via the trait method — should not panic.
    m.set_past_mode(PastMode::Reverse);
    m.set_past_mode(PastMode::Stretch);
    m.set_past_mode(PastMode::Granular);
    m.set_past_mode(PastMode::DecaySorter);
    m.set_past_mode(PastMode::Convolution);
    // Exercise set_past_sort_key via the trait method — should not panic.
    m.set_past_sort_key(SortKey::Stability);
    m.set_past_sort_key(SortKey::Area);
    m.set_past_sort_key(SortKey::Decay);
}

#[test]
fn past_threshold_at_neutral_gain_gates_by_dbfs_not_raw_magnitude() {
    // At curve gain=1.0 (neutral), the gate threshold is -20 dBFS in calibrated
    // dBFS terms. With fft_size=2048, the raw FFT bin scale is fft_size/4 = 512x
    // larger than calibrated, so the gate's raw-bin threshold = 0.1 * 512 = 51.2.
    //
    // A bin with raw mag 0.583 maps to ≈ -64 dBFS calibrated → below the gate
    // → kernel skipped → bin passes through unchanged (im stays at 0.3).
    //
    // A bin with raw mag 600 maps to ≈ +1.4 dBFS calibrated → above the gate
    // → kernel runs → bin overwritten with history value (im → 0).
    use spectral_forge::dsp::history_buffer::HistoryBuffer;
    use spectral_forge::dsp::modules::past::{PastModule, PastMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};
    use num_complex::Complex;

    let n = 256;
    let mut h = HistoryBuffer::new(1, 64, n);
    for _ in 0..16 {
        let mut frame = vec![Complex::new(0.0, 0.0); n];
        frame[50] = Complex::new(0.5, 0.0); // pure real — distinguishable from input
        frame[100] = Complex::new(500.0, 0.0); // history value for the loud bin
        h.write_hop(0, &frame);
        h.advance_after_all_channels_written();
    }

    let mut m = PastModule::new(48_000.0, 2048);
    m.set_mode(PastMode::Granular);

    let mut bins = vec![Complex::new(0.0, 0.0); n];
    bins[50]  = Complex::new(0.5, 0.3);   // raw mag ≈ 0.583 → ≈ -64 dBFS calibrated → below gate
    bins[100] = Complex::new(600.0, 0.3); // raw mag ≈ 600 → ≈ +1.4 dBFS calibrated → above gate

    let amount    = vec![1.0_f32; n];
    let time      = vec![0.0_f32; n]; // sample latest history frame
    let threshold = vec![1.0_f32; n]; // curve neutral → -20 dBFS gate (calibrated)
    let spread    = vec![0.0_f32; n];
    let mix       = vec![1.0_f32; n];
    let curves: Vec<&[f32]> = vec![&amount, &time, &threshold, &spread, &mix];

    let mut supp = vec![0.0_f32; n];
    let mut ctx  = ModuleContext::new(48_000.0, 2048, n, 10.0, 100.0, 1.0, 0.5, false, false);
    ctx.history  = Some(&h);

    m.process(0, StereoLink::Linked, FxChannelTarget::All,
              &mut bins, None, &curves, &mut supp, None, &ctx);

    // bin 50: below the calibrated -20 dBFS gate → kernel skipped → input preserved.
    assert!((bins[50].re - 0.5).abs() < 1e-4 && (bins[50].im - 0.3).abs() < 1e-4,
        "bin below the -20 dBFS gate should pass through unchanged, got {:?}", bins[50]);

    // bin 100: above the gate → kernel ran → overwritten with history[100] = (500, 0).
    assert!(bins[100].im.abs() < 1e-3,
        "bin above the -20 dBFS gate should be granular-replaced (im ≈ 0), got {:?}", bins[100]);
}

/// Phase spec §3: a delayed frame whose phase crosses ±π from hop to hop must not make the output
/// jump. At a fractional Depth, scaling the wrapped angle (or blending its unit vector toward 1)
/// jumps by up to π at the wrap.
#[test]
fn convolution_phase_is_continuous_across_the_wrap_at_half_depth() {
    use spectral_forge::dsp::history_buffer::HistoryBuffer;
    use spectral_forge::dsp::modules::past::{PastModule, PastMode};
    use spectral_forge::dsp::modules::{ModuleContext, SpectralModule};
    use spectral_forge::params::{FxChannelTarget, StereoLink};
    use std::f32::consts::{PI, TAU};

    let mut h = HistoryBuffer::new(1, 32, 256);
    let mut m = PastModule::new(48000.0, 2048);
    m.set_mode(PastMode::Convolution);
    let amount    = vec![0.5_f32; 256];
    let time      = vec![0.0_f32; 256];
    let threshold = vec![0.0_f32; 256];
    let spread    = vec![0.0_f32; 256];
    let mix       = vec![1.0_f32; 256];
    let curves: Vec<&[f32]> = vec![&amount, &time, &threshold, &spread, &mix];
    let mut supp = vec![0.0_f32; 256];

    const STEP: f32 = 0.1;
    let mut previous: Option<f32> = None;
    for hop in 0..20 {
        let mut frame = vec![Complex::new(0.0, 0.0); 256];
        frame[50] = Complex::from_polar(2.0, PI - 1.0 + STEP * hop as f32); // crosses +π
        h.write_hop(0, &frame);
        h.advance_after_all_channels_written();
        let mut bins = vec![Complex::new(0.0, 0.0); 256];
        bins[50] = Complex::new(3.0, 0.0);
        let mut ctx = ModuleContext::new(48000.0, 2048, 256, 10.0, 100.0, 1.0, 0.5, false, false);
        ctx.history = Some(&h);
        m.process(0, StereoLink::Linked, FxChannelTarget::All,
                  &mut bins, None, &curves, &mut supp, None, &ctx);
        let phase = bins[50].arg();
        if let Some(p) = previous {
            let d = (phase - p + PI).rem_euclid(TAU) - PI;
            assert!(d.abs() <= STEP + 1e-3, "hop {hop}: phase step {d} for an H step of {STEP}");
        }
        previous = Some(phase);
    }
}
