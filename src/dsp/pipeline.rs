use num_complex::Complex;
use realfft::RealFftPlanner;
use nih_plug::util::StftHelper;
use crate::bridge::SharedState;
use crate::dsp::modulation_ring::{RingTransformState, RING_KEY_COUNT};
use crate::dsp::sc_stft::ScStft;
use crate::dsp::modules::PeakInfo;
use crate::params::{FxChannelTarget, ScChannel, StereoLink};

/// Which of the five derived SC magnitude streams a slot should key off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ScSource { L = 0, R = 1, LR = 2, M = 3, S = 4 }

/// Map (user choice, stereo mode, slot target, processing channel) → SC source.
/// See spec §5 for the canonical rule: Follow = "route the SC channel matching whatever this slot processes."
pub fn resolve_sc_source(
    choice: ScChannel,
    link: StereoLink,
    target: FxChannelTarget,
    channel: usize,
) -> ScSource {
    match choice {
        ScChannel::Follow => match link {
            StereoLink::Linked => ScSource::LR,
            StereoLink::Independent => if channel == 0 { ScSource::L } else { ScSource::R },
            StereoLink::MidSide => match target {
                FxChannelTarget::Mid  => ScSource::M,
                FxChannelTarget::Side => ScSource::S,
                FxChannelTarget::All  => ScSource::LR,
            },
        },
        ScChannel::LR => ScSource::LR,
        ScChannel::L  => ScSource::L,
        ScChannel::R  => ScSource::R,
        ScChannel::M  => ScSource::M,
        ScChannel::S  => ScSource::S,
    }
}

pub const FFT_SIZE: usize = 2048;
pub const NUM_BINS: usize = FFT_SIZE / 2 + 1;
pub const OVERLAP: usize = 4; // 75% overlap → hop = 512
pub const MAX_FFT_SIZE: usize = 16384;
pub const MAX_NUM_BINS: usize = MAX_FFT_SIZE / 2 + 1;

/// Maximum capacity for the per-channel peak buffer used by Phase 4.2 PLPV
/// peak detection. The runtime `plpv_max_peaks` parameter is clamped to this
/// when written into `peak_buf`.
pub const MAX_PEAKS: usize = 256;

/// Maximum block size assumed for the delta monitor dry-delay ring buffer.
/// nih-plug typically processes in blocks of ≤ 8192 samples.
const MAX_BLOCK_SIZE: usize = 8192;

/// Maximum ring-buffer size per channel: accommodates the largest possible FFT latency + block.
const MAX_DRY_DELAY_SIZE: usize = MAX_FFT_SIZE + MAX_BLOCK_SIZE;

pub struct Pipeline {
    stft: StftHelper,
    fft_plan:  std::sync::Arc<dyn realfft::RealToComplex<f32>>,
    ifft_plan: std::sync::Arc<dyn realfft::ComplexToReal<f32>>,
    window:         Vec<f32>,
    spectrum_buf:    Vec<f32>,
    suppression_buf: Vec<f32>,
    channel_supp_buf: Vec<f32>,
    complex_buf:     Vec<Complex<f32>>,
    fx_matrix: crate::dsp::fx_matrix::FxMatrix,
    /// Ring buffer for delta monitor dry-signal delay: 2 channels × MAX_DRY_DELAY_SIZE entries.
    /// Channel c occupies [c * MAX_DRY_DELAY_SIZE .. (c+1) * MAX_DRY_DELAY_SIZE].
    /// Delayed by fft_size samples to align dry with STFT-latency-compensated wet.
    dry_delay: Vec<f32>,
    /// Current write head into dry_delay (wraps at fft_size + MAX_BLOCK_SIZE).
    dry_delay_write: usize,
    fft_size: usize,
    /// Pre-allocated per-slot curve cache. [slot][curve][bin]
    slot_curve_cache: Vec<Vec<Vec<f32>>>,
    /// Per-bin SC envelope magnitudes, one slice per derived source (L, R, LR, M, S).
    /// Shape: [5 sources][MAX_NUM_BINS]. Index matches ScSource ordinal (L=0, R=1, LR=2, M=3, S=4).
    sc_envelopes:   Vec<Vec<f32>>,
    /// Per-bin one-pole envelope state, per source. Shape matches sc_envelopes.
    sc_env_states:  Vec<Vec<f32>>,
    /// FFT output buffers for the 2-channel SC STFT. Shape: [2 channels][num_bins].
    sc_complex_bufs: Vec<Vec<Complex<f32>>>,
    /// Single 2-channel SC STFT.
    sc_stft: ScStft,
    /// Per-channel, per-slot SC magnitude slice; slot_sc_input[channel][slot][bin]. Pre-allocated.
    slot_sc_input: Vec<Vec<Vec<f32>>>,
    /// PLPV: previous wrapped phase per channel. [channel][bin]
    prev_phase: Vec<Vec<f32>>,
    /// PLPV: previous unwrapped phase per channel. [channel][bin]
    prev_unwrapped_phase: Vec<Vec<f32>>,
    /// PLPV: current unwrapped phase per channel. Exposed to modules via ctx.unwrapped_phase.
    unwrapped_phase: Vec<Vec<f32>>,
    /// PLPV: per-channel re-wrap workspace used before iFFT. [channel][bin]
    rewrap_buf: Vec<Vec<f32>>,
    /// PLPV: mono scratch for the current hop's wrapped phase (filled per closure invocation).
    scratch_curr_phase: Vec<f32>,
    /// PLPV: mono scratch for per-bin magnitudes used by low-energy phase damping.
    scratch_mags: Vec<f32>,
    /// PLPV: per-channel pre-allocated peak buffer (Phase 4.2). Capacity MAX_PEAKS;
    /// `detect_peaks` writes only the first `n_peaks` entries each hop.
    peak_buf: Vec<Vec<PeakInfo>>,
    /// PLPV: per-channel, per-bin expected-phase accumulator. Wrapped to
    /// `(-π, π]` after every hop to keep f32 precision indefinitely. The
    /// previous design recomputed this from a hop counter `2π·k·hop/N · n`
    /// each frame, which lost f32 fractional precision after as little as
    /// ~50 sec at fft=2048/sr=96k for the highest bins. A periodic reset to
    /// zero used to compensate, but that introduced a phase discontinuity
    /// on every reset → audible spectral spreading. Wrapping every hop
    /// avoids both problems: phase is musically defined modulo 2π, so the
    /// wrap is a no-op for downstream consumers (re-wrap before iFFT, or
    /// modules that compare in modulo space).
    expected_phase_acc: Vec<Vec<f32>>,
    /// Per-channel rolling complex-spectrum history. Sized at construction from the
    /// History Depth param (in seconds). Reallocated by `reset()` if the requested
    /// capacity changes (allocation OK there — reset is not on the audio thread).
    history: crate::dsp::history_buffer::HistoryBuffer,
    history_depth_seconds: f32,
    /// Scratch pad for one hop's per-channel complex spectrum, copied out of
    /// the StftHelper closure and drained into `history` after the closure.
    pending_hop_frames: Vec<Vec<Complex<f32>>>,
    /// Per-bin |IF − f_centre| / f_centre cache, filled at the start of every
    /// process() call from the prior block's analysis FFT. Sized at
    /// MAX_NUM_BINS; only `[0..num_bins]` is meaningful for the active FFT.
    /// v1 always fills with zeros (IF == centre); replaced once Phase 4's
    /// per-channel IF lookup is plumbed in.
    if_offset_buf: Vec<f32>,
    /// Per-channel scratch output for `compute_instantaneous_freq`. Sized at MAX_NUM_BINS.
    /// Only populated when `any_needs_if` is true for the current block.
    if_buffer: Vec<Vec<f32>>,
    /// Previous-frame wrapped phase used by `compute_instantaneous_freq`. Independent of
    /// PLPV's `prev_phase`. Sized at MAX_NUM_BINS. Zeroed by both `clear_state()` and `reset()`.
    if_prev_phase: Vec<Vec<f32>>,
    /// Per-channel cepstrum scratch + output. Allocated at construction;
    /// resized on `reset()` if the FFT size changed. Only `compute_from_bins`-d
    /// inside the hop closure when at least one active slot declares
    /// `needs_cepstrum`. Phase 6.4 lazy infra.
    cepstrum_buf: Vec<crate::dsp::cepstrum::CepstrumBuf>,
    /// Per-channel chromagram (12 pitch-class energy accumulators). Allocated at
    /// construction; resized on `reset()`. Only computed when at least one active
    /// slot declares `needs_chromagram`. Phase 6.2 lazy infra.
    chromagram_buf: Vec<[f32; crate::dsp::chromagram::NUM_PITCH_CLASSES]>,
    /// Per-channel harmonic-group detector output. Allocated at construction;
    /// resized on `reset()`. Only `detect()`-d when at least one active slot
    /// declares `needs_harmonic_groups`. Phase 6.2 lazy infra.
    harmonic_groups: Vec<crate::dsp::harmonic_groups::HarmonicGroupBuf>,
    /// Lazy causal partial trackers (per channel; sidechain trackers are added to the same
    /// bank later). Only run when `partials_gate` is true for the block; a rising edge of
    /// that gate resets them. Allocated at construction; `reset` never allocates, so it is
    /// also safe from `clear_state`.
    partial_bank: crate::dsp::partial_tracker::PartialTrackerBank,
    /// Tracker tunables, refreshed once per block from the GUI-written dev atomics.
    tracker_cfg: crate::dsp::partial_tracker::TrackerConfig,
    /// Overlay heartbeat bookkeeping: last value seen and samples elapsed since it last
    /// changed. Starts "long ago" so the overlay is inactive until the GUI beats.
    overlay_last_seen: u64,
    overlay_idle_samples: u64,
    /// Per-channel hop numbers stamped into overlay frames. Advances on every main hop
    /// (pushed or not) and skips one extra hop after any tracker reset, so the GUI sees a
    /// gap wherever track ids may have restarted.
    overlay_hop: crate::dsp::partial_tracker::OverlayHopClock,
    /// Preallocated scratch frames (partials about 4 KiB, notes about 4.4 KiB) for the items
    /// pushed to the GUI ring.
    overlay_pub: crate::dsp::partial_tracker::OverlayPublisher,
    /// MIDI state mirrored from `lib.rs::process()`. Updated before each block,
    /// read inside the hop closure to populate ModuleContext.
    held_notes:         [bool; crate::dsp::midi::NUM_MIDI_NOTES],
    held_pitch_classes: [bool; crate::dsp::midi::NUM_PITCH_CLASSES],
    /// Pitch hub: chord targets for Chordification from Spectrum / Notes / Sidechain notes / MIDI.
    /// Fed per hop inside the STFT closure, read by modules through `ModuleContext::pitch`.
    pitch_hub: crate::dsp::pitch_hub::PitchHub,
    /// Last successfully read per-slot snapshots the hub requests are computed from; a block where
    /// the GUI holds a lock keeps the previous value (the same values are pushed to `fx_matrix`).
    harmony_modes_snap: [crate::dsp::modules::harmony::HarmonyMode; 9],
    pitch_sources_snap: [crate::dsp::pitch_hub::PitchSource; 9],
    chord_snaps_snap:   [crate::dsp::pitch_hub::ChordSnap; 9],
    /// Per-(slot, curve, node) audio-thread ring transform state.
    /// Fixed array of 378 entries (9 × 7 × 6); indexed via `RingStateBank::key_index`.
    /// No heap allocation. Reset to sentinel defaults by both `new()` and `reset()`.
    ring_transforms: [RingTransformState; RING_KEY_COUNT],
    sample_rate: f32,
    num_channels: usize,
}

impl Pipeline {
    /// The FFT size this pipeline was built with (fixed until the next `Pipeline::new`).
    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    pub fn new(
        sample_rate: f32,
        num_channels: usize,
        fft_size: usize,
        slot_types: &[crate::dsp::modules::ModuleType; 9],
        history_depth_seconds: f32,
    ) -> Self {
        let num_bins = fft_size / 2 + 1;
        let mut planner = RealFftPlanner::<f32>::new();
        let fft_plan  = planner.plan_fft_forward(fft_size);
        let ifft_plan = planner.plan_fft_inverse(fft_size);

        let window: Vec<f32> = crate::dsp::utils::hann_periodic(fft_size);

        let complex_buf = fft_plan.make_output_vec();

        let fx_matrix = crate::dsp::fx_matrix::FxMatrix::new(sample_rate, fft_size, slot_types);

        // 9 slots × 7 curves × MAX_NUM_BINS, all-ones (neutral); only [0..num_bins] are used
        let slot_curve_cache: Vec<Vec<Vec<f32>>> = (0..9)
            .map(|_| (0..7).map(|_| vec![1.0f32; MAX_NUM_BINS]).collect())
            .collect();

        // 5 SC sources (L, R, LR, M, S) pre-allocated at MAX_NUM_BINS; only [0..num_bins] are used.
        let sc_envelopes:  Vec<Vec<f32>> = (0..5).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect();
        let sc_env_states: Vec<Vec<f32>> = (0..5).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect();
        // Single 2-channel SC STFT; two complex buffers for L and R.
        let sc_complex_bufs: Vec<Vec<Complex<f32>>> = (0..2)
            .map(|_| vec![Complex::new(0.0f32, 0.0f32); num_bins])
            .collect();
        let sc_stft = ScStft::new(fft_size);
        // Per-channel, per-slot SC magnitude slices (gained copies of the source envelope).
        let slot_sc_input: Vec<Vec<Vec<f32>>> = (0..2)
            .map(|_| (0..9).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect())
            .collect();

        // PLPV per-channel phase buffers (2 channels × MAX_NUM_BINS each).
        let prev_phase:           Vec<Vec<f32>> = (0..2).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect();
        let prev_unwrapped_phase: Vec<Vec<f32>> = (0..2).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect();
        let unwrapped_phase:      Vec<Vec<f32>> = (0..2).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect();
        let expected_phase_acc:   Vec<Vec<f32>> = (0..2).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect();
        let rewrap_buf:           Vec<Vec<f32>> = (0..2).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect();
        let scratch_curr_phase:   Vec<f32>      = vec![0.0f32; MAX_NUM_BINS];
        let scratch_mags:         Vec<f32>      = vec![0.0f32; MAX_NUM_BINS];
        let peak_buf: Vec<Vec<PeakInfo>> = (0..2)
            .map(|_| vec![PeakInfo { k: 0, mag: 0.0, low_k: 0, high_k: 0 }; MAX_PEAKS])
            .collect();

        let history_capacity = {
            let hop = (fft_size / OVERLAP).max(1) as f32;
            ((history_depth_seconds * sample_rate) / hop).ceil() as usize
        }.max(1);
        let history = crate::dsp::history_buffer::HistoryBuffer::new(
            num_channels.max(1),
            history_capacity,
            num_bins,
        );
        let pending_hop_frames: Vec<Vec<Complex<f32>>> = (0..2)
            .map(|_| vec![Complex::new(0.0, 0.0); MAX_NUM_BINS])
            .collect();
        let if_offset_buf: Vec<f32> = vec![0.0; MAX_NUM_BINS];

        // IF (instantaneous frequency) per-channel scratch buffers. Independent of PLPV.
        let if_buffer:     Vec<Vec<f32>> = (0..2).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect();
        let if_prev_phase: Vec<Vec<f32>> = (0..2).map(|_| vec![0.0f32; MAX_NUM_BINS]).collect();

        let cepstrum_buf: Vec<crate::dsp::cepstrum::CepstrumBuf> =
            (0..num_channels)
                .map(|_| crate::dsp::cepstrum::CepstrumBuf::new(fft_size))
                .collect();

        let chromagram_buf: Vec<[f32; crate::dsp::chromagram::NUM_PITCH_CLASSES]> =
            (0..num_channels)
                .map(|_| [0.0_f32; crate::dsp::chromagram::NUM_PITCH_CLASSES])
                .collect();
        let harmonic_groups: Vec<crate::dsp::harmonic_groups::HarmonicGroupBuf> =
            (0..num_channels)
                .map(|_| crate::dsp::harmonic_groups::HarmonicGroupBuf::new())
                .collect();

        let mut partial_bank = crate::dsp::partial_tracker::PartialTrackerBank::new();
        partial_bank.reset(sample_rate, fft_size);

        Self {
            stft: StftHelper::new(num_channels, fft_size, 0),
            fft_plan,
            ifft_plan,
            window,
            spectrum_buf:     vec![0.0; MAX_NUM_BINS],
            suppression_buf:  vec![0.0; MAX_NUM_BINS],
            channel_supp_buf: vec![0.0; MAX_NUM_BINS],
            complex_buf,
            fx_matrix,
            dry_delay: vec![0.0f32; 2 * MAX_DRY_DELAY_SIZE],
            dry_delay_write: 0,
            slot_curve_cache,
            sc_envelopes,
            sc_env_states,
            sc_complex_bufs,
            sc_stft,
            slot_sc_input,
            prev_phase,
            prev_unwrapped_phase,
            unwrapped_phase,
            rewrap_buf,
            scratch_curr_phase,
            scratch_mags,
            peak_buf,
            expected_phase_acc,
            history,
            history_depth_seconds,
            pending_hop_frames,
            if_offset_buf,
            if_buffer,
            if_prev_phase,
            cepstrum_buf,
            chromagram_buf,
            harmonic_groups,
            partial_bank,
            tracker_cfg: crate::dsp::partial_tracker::TrackerConfig::default(),
            overlay_last_seen: 0,
            overlay_idle_samples: u64::MAX,
            overlay_hop: crate::dsp::partial_tracker::OverlayHopClock::default(),
            overlay_pub: crate::dsp::partial_tracker::OverlayPublisher::new(),
            held_notes:         [false; crate::dsp::midi::NUM_MIDI_NOTES],
            held_pitch_classes: [false; crate::dsp::midi::NUM_PITCH_CLASSES],
            pitch_hub: {
                let mut h = crate::dsp::pitch_hub::PitchHub::new();
                h.reset(sample_rate, fft_size);
                h
            },
            harmony_modes_snap: [crate::dsp::modules::harmony::HarmonyMode::default(); 9],
            pitch_sources_snap: [crate::dsp::pitch_hub::PitchSource::default(); 9],
            chord_snaps_snap:   [crate::dsp::pitch_hub::ChordSnap::default(); 9],
            ring_transforms: [RingTransformState::default(); RING_KEY_COUNT],
            sample_rate,
            fft_size,
            num_channels,
        }
    }

    /// Zero out DSP runtime state without touching FFT infrastructure.
    ///
    /// This is the **audio-thread path** for the GUI Reset button. It must not
    /// call `Pipeline::reset()` or any module `reset()` impl because those
    /// heap-allocate (RealFftPlanner, vec!, StftHelper::new, etc.).
    ///
    /// What this does:
    /// - Zeros every stateful f32/complex pre-allocated buffer in Pipeline and FxMatrix.
    /// - Resets the dry-delay write head to 0.
    /// - Zeros `pending_hop_frames` and `if_offset_buf`, and calls `HistoryBuffer::reset()`
    ///   (rewinds the ring write head + frame count + summary cache; allocation-free —
    ///   same Vec slots, just `fill(Complex::ZERO)`).
    /// - Does NOT reset StftHelper overlap-add ring buffers — those are private to
    ///   nih-plug and cannot be zeroed here. The result is a brief one-hop click, which
    ///   is acceptable for a user-initiated hard reset.
    /// - Does NOT call module.reset() — module envelope/state will be stale for one
    ///   FFT window then naturally overwritten by process(). This matches the behaviour
    ///   of any other parameter change.
    ///
    /// RT-safe: no allocation, no locking, no I/O.
    pub fn clear_state(&mut self) {
        self.dry_delay.fill(0.0);
        self.dry_delay_write = 0;
        for sc in &mut self.sc_envelopes  { sc.fill(0.0); }
        for sc in &mut self.sc_env_states { sc.fill(0.0); }
        for ch in &mut self.slot_sc_input {
            for slot_buf in ch.iter_mut() { slot_buf.fill(0.0); }
        }
        for ch_bufs in &mut self.sc_complex_bufs {
            ch_bufs.fill(Complex::new(0.0, 0.0));
        }
        for v in &mut self.prev_phase           { v.fill(0.0); }
        for v in &mut self.prev_unwrapped_phase { v.fill(0.0); }
        for v in &mut self.unwrapped_phase      { v.fill(0.0); }
        for v in &mut self.rewrap_buf           { v.fill(0.0); }
        self.scratch_curr_phase.fill(0.0);
        self.scratch_mags.fill(0.0);
        for ch in &mut self.peak_buf {
            ch.fill(PeakInfo { k: 0, mag: 0.0, low_k: 0, high_k: 0 });
        }
        for v in &mut self.expected_phase_acc { v.fill(0.0); }
        for v in &mut self.pending_hop_frames { for c in v { *c = Complex::new(0.0, 0.0); } }
        for v in &mut self.if_offset_buf { *v = 0.0; }
        for v in &mut self.if_buffer     { v.fill(0.0); }
        for v in &mut self.if_prev_phase { v.fill(0.0); }
        // PartialTrackerBank::reset never allocates (preallocated at construction).
        self.partial_bank.reset(self.sample_rate, self.fft_size);
        self.pitch_hub.reset(self.sample_rate, self.fft_size);
        crate::dsp::midi::clear_midi_state(&mut self.held_notes, &mut self.held_pitch_classes);
        self.history.reset();
        self.fx_matrix.clear_state();
    }

    pub fn reset(&mut self, sample_rate: f32, num_channels: usize, history_depth_seconds: f32) {
        let fft_size = self.fft_size;
        let num_bins = fft_size / 2 + 1;
        self.sample_rate = sample_rate;
        self.num_channels = num_channels;

        let mut planner = RealFftPlanner::<f32>::new();
        self.fft_plan  = planner.plan_fft_forward(fft_size);
        self.ifft_plan = planner.plan_fft_inverse(fft_size);

        self.window = crate::dsp::utils::hann_periodic(fft_size);
        self.complex_buf = self.fft_plan.make_output_vec();
        for buf in &mut self.sc_complex_bufs {
            buf.resize(num_bins, Complex::new(0.0, 0.0));
            buf.fill(Complex::new(0.0, 0.0));
        }

        self.stft = StftHelper::new(num_channels, fft_size, 0);
        self.sc_stft = ScStft::new(fft_size);
        self.dry_delay.fill(0.0);
        self.dry_delay_write = 0;
        for sc in &mut self.sc_envelopes  { sc.fill(0.0); }
        for sc in &mut self.sc_env_states { sc.fill(0.0); }
        for ch in &mut self.slot_sc_input {
            for slot_buf in ch {
                slot_buf.fill(0.0);
            }
        }
        for v in &mut self.prev_phase           { v.fill(0.0); }
        for v in &mut self.prev_unwrapped_phase { v.fill(0.0); }
        for v in &mut self.unwrapped_phase      { v.fill(0.0); }
        for v in &mut self.rewrap_buf           { v.fill(0.0); }
        self.scratch_curr_phase.fill(0.0);
        self.scratch_mags.fill(0.0);
        for ch in &mut self.peak_buf {
            ch.fill(PeakInfo { k: 0, mag: 0.0, low_k: 0, high_k: 0 });
        }
        for v in &mut self.expected_phase_acc { v.fill(0.0); }
        for v in &mut self.pending_hop_frames { for c in v { *c = Complex::new(0.0, 0.0); } }
        for v in &mut self.if_offset_buf { *v = 0.0; }
        for v in &mut self.if_buffer     { v.fill(0.0); }
        for v in &mut self.if_prev_phase { v.fill(0.0); }
        // FFT size or channel count may have changed — match num_channels and resize each.
        self.cepstrum_buf.resize_with(
            num_channels,
            || crate::dsp::cepstrum::CepstrumBuf::new(self.fft_size),
        );
        for cb in self.cepstrum_buf.iter_mut() {
            cb.resize(self.fft_size);
        }
        self.chromagram_buf.resize(num_channels, [0.0; crate::dsp::chromagram::NUM_PITCH_CLASSES]);
        for c in self.chromagram_buf.iter_mut() {
            *c = [0.0; crate::dsp::chromagram::NUM_PITCH_CLASSES];
        }
        self.harmonic_groups.resize_with(num_channels,
            || crate::dsp::harmonic_groups::HarmonicGroupBuf::new());
        self.partial_bank.reset(sample_rate, fft_size);
        self.pitch_hub.reset(sample_rate, fft_size);
        crate::dsp::midi::clear_midi_state(&mut self.held_notes, &mut self.held_pitch_classes);
        // History Buffer: rebuild if the depth changed; otherwise reset in place.
        let new_capacity = {
            let hop = (fft_size / OVERLAP).max(1) as f32;
            ((history_depth_seconds * sample_rate) / hop).ceil() as usize
        }.max(1);
        let needs_realloc = self.history_depth_seconds != history_depth_seconds
            || self.history.capacity_frames() != new_capacity
            || self.history.num_channels() != num_channels.max(1);
        if needs_realloc {
            self.history = crate::dsp::history_buffer::HistoryBuffer::new(
                num_channels.max(1),
                new_capacity,
                num_bins,
            );
            self.history_depth_seconds = history_depth_seconds;
        } else {
            self.history.reset();
        }
        // Reset all ring-transform state back to sentinel defaults (no latch, no prev output).
        self.ring_transforms = [RingTransformState::default(); RING_KEY_COUNT];
        // Reset clears all amp-node state — preset load + FFT-size change both warm up from zero.
        self.fx_matrix.reset(sample_rate, fft_size);
    }

    pub fn process(
        &mut self,
        buffer: &mut nih_plug::buffer::Buffer,
        aux: &mut nih_plug::prelude::AuxiliaryBuffers,
        shared: &mut SharedState,
        params: &crate::params::SpectralForgeParams,
        transport: &nih_plug::context::process::Transport,
    ) {
        use crate::dsp::modules::{apply_curve_transform, ModuleContext, TILT_MAX};
        use crate::editor::curve_config::curve_display_config;

        // Drain the GUI-side reset request flag. The swap is lock-free.
        // clear_state() zeros pre-allocated buffers only — no FFT planner, no
        // StftHelper construction, no module reset() calls that heap-allocate.
        if shared.reset_requested.swap(false, std::sync::atomic::Ordering::AcqRel) {
            self.clear_state();
        }

        let fft_size = self.fft_size;
        let num_bins = fft_size / 2 + 1;
        // History summary stats are valid only within one block. Modules
        // reading them get a cache-miss-then-cache-hit pattern; cleared here.
        self.history.clear_summary_cache();
        let block_size = buffer.samples() as u32;
        let attack_ms_base    = params.attack_ms.smoothed.next_step(block_size);
        let release_ms_base   = params.release_ms.smoothed.next_step(block_size);
        let input_gain_db     = params.input_gain.smoothed.next_step(block_size);
        let output_gain_db    = params.output_gain.smoothed.next_step(block_size);
        let global_mix        = params.mix.smoothed.next_step(block_size).clamp(0.0, 1.0);

        // Snapshot graph dBFS range — needed for runtime_anchors (display_idx 0 = Dynamics
        // threshold substitutes db_min/db_max). db_min is fixed at -160 dBFS.
        let db_min = -160.0_f32;
        let db_max = params.graph_db_max.try_lock().map(|g| *g).unwrap_or(0.0);

        // Snapshot slot module types and gain modes early — needed for offset_fn lookup below.
        // Uses try_lock with fallback so we never block on the audio thread.
        let slot_types_snap: [crate::dsp::modules::ModuleType; 9] = params.slot_module_types.try_lock()
            .map(|g| *g)
            .unwrap_or([crate::dsp::modules::ModuleType::Empty; 9]);
        let slot_gain_mode_snap: [crate::dsp::modules::GainMode; 9] = params.slot_gain_mode.try_lock()
            .map(|g| *g)
            .unwrap_or([crate::dsp::modules::GainMode::Add; 9]);

        // ── Read all 9×7 slot curves from triple-buffer + apply tilt/offset/curvature ──
        // See docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md §2.
        for s in 0..9 {
            for c in 0..7 {
                self.slot_curve_cache[s][c]
                    .copy_from_slice(&shared.curve_rx[s][c].read()[..MAX_NUM_BINS]);
                let tilt_norm = params.tilt_param(s, c)
                    .map(|p| p.smoothed.next_step(block_size))
                    .unwrap_or(0.0);
                let offset = params.offset_param(s, c)
                    .map(|p| p.smoothed.next_step(block_size))
                    .unwrap_or(0.0);
                let curvature = params.curvature_param(s, c)
                    .map(|p| p.smoothed.next_step(block_size))
                    .unwrap_or(0.0);
                // Look up per-curve calibrated offset function and runtime anchors (no allocation).
                let display_idx = crate::editor::curve::display_curve_idx(
                    slot_types_snap[s], c, slot_gain_mode_snap[s],
                );
                let cfg = curve_display_config(
                    slot_types_snap[s], c, slot_gain_mode_snap[s],
                );
                let anchors = crate::editor::curve::runtime_anchors(
                    &cfg, display_idx,
                    /* total_history_seconds */ 0.0,
                    db_min, db_max,
                    attack_ms_base, release_ms_base,
                );
                let offset_fn = cfg.offset_fn;
                apply_curve_transform(
                    &mut self.slot_curve_cache[s][c],
                    tilt_norm * TILT_MAX,
                    offset,
                    curvature,
                    offset_fn,
                    anchors,
                    self.sample_rate,
                    self.fft_size,
                );
            }
        }

        // ── Apply modulation ring transforms to slot_curve_cache ──
        // Snap the GUI-side ring state bank (a 378-byte memcpy — RT-safe).
        // If the lock is contended this block, we skip gracefully (no transform applied).
        let ring_snapshot = shared.ring_states
            .try_lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        // Only pay the per-key cost if any ring is active.
        // Snap node Y values once per block (single 4536-byte memcpy — RT-safe).
        // A per-key try_lock could succeed for some keys and fail for others within
        // one block, scaling slot_curve_cache asymmetrically. One snapshot keeps
        // every key consistent. If the lock contends, skip the ring entirely this
        // block — the cache stays at its un-scaled values, audio continues normally.
        if ring_snapshot.entry_count() > 0 {
            if let Some(nodes_guard) = params.slot_curve_nodes.try_lock() {
                let nodes = *nodes_guard;
                drop(nodes_guard);

                let current_beat = transport.pos_beats().unwrap_or(0.0) as f32;
                let block_samples_usize = buffer.samples().max(1).min(256);
                let mut ring_out = [0.0_f32; 256];

                for (key, ring_state) in ring_snapshot.iter() {
                    let s = key.slot  as usize;
                    let c = key.curve as usize;
                    let n = key.node  as usize;
                    if s >= 9 || c >= 7 || n >= 6 { continue; }

                    let live_y = nodes[s][c][n].y;

                    // If live_y is near zero the ring has no meaningful scale effect — skip.
                    if live_y.abs() < 0.05 { continue; }

                    let tf_state = &mut self.ring_transforms[
                        crate::dsp::modulation_ring::RingStateBank::key_index(key)
                    ];
                    crate::dsp::modulation_ring::apply_ring(
                        tf_state,
                        crate::dsp::modulation_ring::RingApplyArgs {
                            ring:          ring_state,
                            input_value:   live_y,
                            current_beat,
                            block_samples: block_samples_usize,
                        },
                        &mut ring_out[..block_samples_usize],
                    );

                    // Use the final sample as the "target" scaled Y for this block.
                    let latched_y = ring_out[block_samples_usize - 1];
                    let scale = (latched_y / live_y).clamp(0.1, 10.0);
                    if (scale - 1.0).abs() < 1e-6 { continue; }

                    for v in self.slot_curve_cache[s][c].iter_mut() {
                        *v *= scale;
                    }
                }
            }
        }

        // Dev overlay: the GUI bumps a heartbeat every frame it paints; the overlay counts
        // as open while that value keeps changing (250 ms timeout, measured in samples).
        // Live tracker tunables come from the GUI-written atomics, clamped, once per block.
        let heartbeat = shared.overlay_heartbeat.load(std::sync::atomic::Ordering::Relaxed);
        let overlay_active = crate::dsp::partial_tracker::overlay_alive(
            self.overlay_last_seen,
            heartbeat,
            self.overlay_idle_samples,
            self.sample_rate,
        );
        if heartbeat != self.overlay_last_seen {
            self.overlay_last_seen = heartbeat;
            self.overlay_idle_samples = 0;
        } else {
            self.overlay_idle_samples = self.overlay_idle_samples.saturating_add(block_size as u64);
        }
        let overlay_src = crate::dsp::partial_tracker::OverlaySource::from_u8(
            shared.overlay_source.load(std::sync::atomic::Ordering::Relaxed),
        );
        self.tracker_cfg = shared.tracker_config();
        self.partial_bank.set_note_tol_cents(shared.notes_tol_cents.load());

        // Partial tracker gate: slot specs or an open overlay demand partials. Computed
        // before the sidechain pass because the sidechain trackers run inside it.
        // `begin_block` resets the trackers on a rising edge so stale tracks never survive
        // a gap, and clears the sidechain partial ring. Sidechain tracking (spec §6.1) runs
        // only with an aux input AND either the open overlay showing a sidechain source or
        // a slot whose spec needs partials.
        //
        // Pitch hub requests: which sources the Harmony slots in Chordification need this block,
        // from the per-slot snapshots (try_lock, the previous value on a miss; no blocking lock).
        // They open the main note layer (Notes, By note) and the sidechain note layer (Sidechain
        // notes, only with an aux input), and nothing else.
        if let Some(m) = params.slot_harmony_mode.try_lock() { self.harmony_modes_snap = *m; }
        if let Some(m) = params.slot_pitch_source.try_lock() { self.pitch_sources_snap = *m; }
        if let Some(m) = params.slot_chord_snap.try_lock() { self.chord_snaps_snap = *m; }
        let hub_req = crate::dsp::pitch_hub::hub_requests(
            &slot_types_snap,
            &self.harmony_modes_snap,
            &self.pitch_sources_snap,
            &self.chord_snaps_snap,
        );
        let any_needs_partials = crate::dsp::partial_tracker::partials_gate(&slot_types_snap, overlay_active, hub_req);
        let sc_has_aux = aux.inputs.get(0).map(|a| a.samples() > 0).unwrap_or(false);
        let sc_track = crate::dsp::partial_tracker::sc_partials_gate(
            &slot_types_snap,
            overlay_active,
            overlay_src.is_sidechain(),
            sc_has_aux,
            hub_req,
        );
        self.partial_bank.begin_block(any_needs_partials, sc_track);
        // Note layer gate: a slot needs notes, or the open overlay shows the Notes view
        // (`overlay_view` 1). Implies the partial gates above (`partials_gate` /
        // `sc_partials_gate` include `needs_notes`; an open overlay opens the main gate). The
        // sidechain note layer runs together with the sidechain partial tracker. A rising edge
        // resets the note trackers, like the partial trackers.
        let overlay_notes_view = overlay_active
            && shared.overlay_view.load(std::sync::atomic::Ordering::Relaxed) == 1;
        // The hub's main-notes request opens the main layer only; the sidechain layer follows the
        // slot / overlay demand or the hub's own sidechain request.
        let any_needs_notes = crate::dsp::partial_tracker::notes_gate(&slot_types_snap, overlay_notes_view, hub_req);
        let notes_by_slot_or_overlay = crate::dsp::partial_tracker::notes_gate(
            &slot_types_snap,
            overlay_notes_view,
            crate::dsp::pitch_hub::HubRequests::default(),
        );
        debug_assert!(!any_needs_notes || any_needs_partials);
        self.partial_bank.begin_block_notes(
            any_needs_notes,
            (notes_by_slot_or_overlay || hub_req.sc_notes) && sc_track,
        );
        // Hub: clears the sources not requested this block, takes this block's held MIDI keys.
        self.pitch_hub.begin_block(hub_req);
        self.pitch_hub.set_linked(params.stereo_link.value() == StereoLink::Linked);
        self.pitch_hub.update_midi(&self.held_notes);

        // ── Process single stereo sidechain input ──
        // `sc_stft` advances by every block, aux or not, so it completes its hops on the same
        // samples as the main STFT. `sc_envelopes` holds the last sidechain state until the next
        // sidechain hop, so blocks shorter than a hop still see it.
        let sc_active;
        {
            let hop = fft_size / OVERLAP;
            let fft_plan = self.fft_plan.clone();
            let window = &self.window;
            let sample_rate = self.sample_rate;
            let sc_attack_ms  = params.sc_attack_ms.smoothed.next_step(block_size);
            let sc_release_ms = params.sc_release_ms.smoothed.next_step(block_size);

            let has_aux = aux.inputs.get(0).map(|a| a.samples() > 0).unwrap_or(false);
            if !has_aux {
                self.sc_stft.advance(block_size as usize);
                for src in &mut self.sc_envelopes  { for v in src.iter_mut() { *v = 0.0; } }
                for src in &mut self.sc_env_states { for v in src.iter_mut() { *v = 0.0; } }
            } else {
                // `sc_envelopes` peak-captures over the hops of one block. It is cleared by the
                // block's first hop, not by the block: a block without a hop keeps the last one.
                let mut first_hop = true;

                let sc_complex_bufs = &mut self.sc_complex_bufs;
                let sc_env_states = &mut self.sc_env_states;
                let sc_envelopes  = &mut self.sc_envelopes;
                let sc_bank       = &mut self.partial_bank;
                let sc_tracker_cfg = self.tracker_cfg;

                let sc_input = aux.inputs[0].as_slice_immutable();
                // A mono aux feeds both analysis channels.
                let sc_input: [&[f32]; 2] = [&sc_input[0][..], &sc_input[sc_input.len() - 1][..]];
                let sc_len = (block_size as usize).min(sc_input[0].len());

                let mut on_sc_block = |channel: usize, block: &mut [f32]| {
                    for (s, &w) in block.iter_mut().zip(window.iter()) {
                        *s *= w;
                    }
                    crate::dsp::guard::sanitize(block);
                    fft_plan.process(block, &mut sc_complex_bufs[channel]).unwrap();

                    // Sidechain partial tracking. Stereo tracks each channel as it arrives;
                    // Mono needs both, so it waits for the L/R-complete branch.
                    if sc_track {
                        match sc_tracker_cfg.sc_mode {
                            crate::dsp::partial_tracker::ScTrackMode::Stereo => {
                                sc_bank.process_sc(channel, &sc_complex_bufs[channel], &sc_tracker_cfg);
                            }
                            crate::dsp::partial_tracker::ScTrackMode::Mono => {
                                if channel == 1 {
                                    sc_bank.process_sc_mono(
                                        &sc_complex_bufs[0],
                                        &sc_complex_bufs[1],
                                        &sc_tracker_cfg,
                                    );
                                }
                            }
                        }
                    }

                    // Only run envelope update on the second channel, once we have both L and R in sc_complex_bufs.
                    if channel == 1 {
                        if first_hop {
                            for src in sc_envelopes.iter_mut() { src.fill(0.0); }
                            first_hop = false;
                        }
                        let hops_per_sec = sample_rate / hop as f32;
                        let atk_t = sc_attack_ms.max(0.1) * 0.001 * hops_per_sec;
                        let rel_t = sc_release_ms.max(1.0) * 0.001 * hops_per_sec;
                        let atk_coeff = (-1.0_f32 / atk_t).exp();
                        let rel_coeff = (-1.0_f32 / rel_t).exp();

                        let num = sc_complex_bufs[0].len();
                        const SQRT2_INV: f32 = std::f32::consts::FRAC_1_SQRT_2;
                        for k in 0..num {
                            let l_mag = sc_complex_bufs[0][k].norm();
                            let r_mag = sc_complex_bufs[1][k].norm();
                            // L+R sum magnitude (conservative: average, not complex sum magnitude).
                            let lr_mag = 0.5 * (l_mag + r_mag);
                            // M/S from complex sums/diffs then magnitude.
                            let m_cpx = (sc_complex_bufs[0][k] + sc_complex_bufs[1][k]) * SQRT2_INV;
                            let s_cpx = (sc_complex_bufs[0][k] - sc_complex_bufs[1][k]) * SQRT2_INV;
                            let m_mag = m_cpx.norm();
                            let s_mag = s_cpx.norm();

                            let mags = [l_mag, r_mag, lr_mag, m_mag, s_mag];
                            for (src_idx, &mag) in mags.iter().enumerate() {
                                let state_ref = &mut sc_env_states[src_idx][k];
                                let coeff = if mag > *state_ref { atk_coeff } else { rel_coeff };
                                *state_ref = coeff * *state_ref + (1.0 - coeff) * mag;
                                if *state_ref > sc_envelopes[src_idx][k] {
                                    sc_envelopes[src_idx][k] = *state_ref;
                                }
                            }
                        }
                    }
                };
                self.sc_stft.process(Some(sc_input), sc_len, hop, &mut on_sc_block);
                // An aux shorter than the block: the rest is silence, analysed like the aux so the
                // framer and the tracker frames stay in step with the main STFT.
                self.sc_stft.process(None, block_size as usize - sc_len, hop, &mut on_sc_block);
            }
            sc_active = self.sc_envelopes[ScSource::LR as usize].iter().any(|&v| v > 1e-9);
        }

        shared.sidechain_active.store(sc_active, std::sync::atomic::Ordering::Relaxed);

        // ── Read feature flags and stereo link ──
        let delta_monitor = params.delta_monitor.value();
        let enable_heavy_modules = params.enable_heavy_modules.value();
        let plpv_enable = params.plpv_enable.value();
        let plpv_dynamics_enable = params.plpv_dynamics_enable.value();
        let plpv_phase_smear_enable = params.plpv_phase_smear_enable.value();
        let plpv_freeze_enable = params.plpv_freeze_enable.value();
        let plpv_midside_enable = params.plpv_midside_enable.value();
        let master_clip_enabled = params.master_clip_enabled.value();
        let master_clip_threshold_db = params.master_clip_threshold_db.value();
        let plpv_phase_noise_floor_db = params.plpv_phase_noise_floor_db.smoothed.next_step(block_size);
        // Phase 4.2: control-rate peak-detection params. Read once per block.
        let max_peaks_capped: usize = (params.plpv_max_peaks.value() as usize).min(MAX_PEAKS);
        let peak_threshold_db: f32 = params.plpv_peak_threshold_db.smoothed.next_step(block_size);
        let stereo_link = params.stereo_link.value();
        let is_mid_side = stereo_link == StereoLink::MidSide;
        let linked_stereo = stereo_link == StereoLink::Linked;

        let input_linear  = 10.0f32.powf(input_gain_db  / 20.0);
        let output_linear = 10.0f32.powf(output_gain_db / 20.0);

        // ThresholdMode::Relative legacy flag maps to sensitivity=1.0 if set;
        // otherwise use the continuous sensitivity parameter.
        let sensitivity = if params.threshold_mode.value() == crate::params::ThresholdMode::Relative {
            1.0f32
        } else {
            params.sensitivity.smoothed.next_step(block_size)
        };

        // Derive if_offset from the previous block's last analysis FFT. One-block
        // latency is acceptable for Past consumers and avoids a per-hop borrow
        // conflict with the StftHelper closure. v1 stub: all zeros (IF == centre).
        // Phase 4's per-channel IF lookup will replace `let inst = centre;` below.
        let inv_fft = 1.0_f32 / fft_size as f32;
        for k in 1..num_bins {
            let centre = k as f32 * self.sample_rate * inv_fft;
            let inst = centre; // TODO Phase 4 wiring: pull from per-channel IF cache.
            self.if_offset_buf[k] = (inst - centre) / centre.max(1e-6);
        }
        self.if_offset_buf[0] = 0.0;

        // Immutable borrow of history for ctx — captures the prior block's state.
        // The mutable write path (pending_hop_frames → history) happens after the
        // closure via the separate pending_hop_frames field.
        let history_ref: &crate::dsp::history_buffer::HistoryBuffer = &self.history;
        // MIDI state borrows — captured before the closure to avoid overlapping
        // &self / &mut self borrows inside the STFT closure (Phase 6.3 Task 5).
        let held_notes_ref: &[bool; crate::dsp::midi::NUM_MIDI_NOTES] = &self.held_notes;
        let held_pcs_ref:   &[bool; crate::dsp::midi::NUM_PITCH_CLASSES] = &self.held_pitch_classes;

        // Build ModuleContext
        let mut ctx = ModuleContext::new(
            self.sample_rate,
            fft_size,
            num_bins,
            attack_ms_base,
            release_ms_base,
            sensitivity,
            params.suppression_width.smoothed.next_step(block_size),
            params.auto_makeup.value(),
            delta_monitor,
        );
        // Phase 1 stub: BPM/beat read from host transport when present.
        // Modules consuming these don't ship until Phase 2 (Rhythm), so a 0.0
        // default is currently equivalent to "no BPM info available".
        ctx.bpm = transport.tempo.unwrap_or(0.0) as f32;
        shared.host_bpm.store(ctx.bpm);
        ctx.beat_position = transport.pos_beats().unwrap_or(0.0);
        // Attach history as the *prior* block's snapshot — readers always look back.
        ctx.history = Some(history_ref);
        // Modules that read instantaneous-frequency offset (e.g. Past Stretch)
        // see the prior-block snapshot. None == not yet wired (we always wire
        // it now that the cache exists).
        ctx.if_offset = Some(&self.if_offset_buf[..num_bins]);
        ctx.midi_notes         = Some(held_notes_ref);
        ctx.held_pitch_classes = Some(held_pcs_ref);

        // Snapshot of slot targets (needed for SC channel resolution in MidSide mode).
        let slot_targets_snap: [FxChannelTarget; 9] = params.slot_targets.try_lock()
            .map(|g| *g)
            .unwrap_or([FxChannelTarget::All; 9]);

        // ── Build per-slot SC input slices (allocation-free) ──
        let slot_sc_gain_db_arr: [f32; 9] = params.slot_sc_gain_db.try_lock()
            .map(|g| *g)
            .unwrap_or([0.0f32; 9]);
        let slot_sc_channel_arr: [ScChannel; 9] = params.slot_sc_channel.try_lock()
            .map(|g| *g)
            .unwrap_or([ScChannel::Follow; 9]);

        // Precompute ScSource per (channel, slot).
        let mut slot_sc_source_ch: [[ScSource; 9]; 2] = [[ScSource::LR; 9]; 2];
        for ch in 0..2usize {
            for s in 0..9usize {
                let ty = slot_types_snap[s];
                let supports = crate::dsp::modules::module_spec(ty).supports_sidechain;
                if !supports { continue; }
                slot_sc_source_ch[ch][s] = resolve_sc_source(
                    slot_sc_channel_arr[s],
                    stereo_link,
                    slot_targets_snap[s],
                    ch,
                );
            }
        }

        // Fill slot_sc_input[ch][s] with gained SC magnitudes, or zero if the slot is inactive.
        for ch in 0..2usize {
            for s in 0..9usize {
                let ty = slot_types_snap[s];
                let supports = crate::dsp::modules::module_spec(ty).supports_sidechain;
                let gain_db = slot_sc_gain_db_arr[s];
                let gain_lin = if gain_db <= -90.0 { 0.0 } else { 10.0f32.powf(gain_db / 20.0) };
                let active_for_slot = supports && gain_lin > 0.0 && sc_active;
                if !active_for_slot {
                    for v in self.slot_sc_input[ch][s].iter_mut().take(num_bins) { *v = 0.0; }
                    continue;
                }
                let src_idx = slot_sc_source_ch[ch][s] as usize;
                // Split borrow: read from sc_envelopes, write to slot_sc_input. They're different fields.
                let src = &self.sc_envelopes[src_idx];
                let dst = &mut self.slot_sc_input[ch][s];
                for k in 0..num_bins { dst[k] = src[k] * gain_lin; }
            }
        }

        let dry_delay_size = fft_size + MAX_BLOCK_SIZE;
        // We need the delayed dry signal for either the delta monitor or the global wet/dry
        // mix. A small epsilon avoids running the dry path for a mix knob that's effectively
        // at unity.
        let need_dry = delta_monitor || global_mix < 0.999_5;
        // Capture dry samples into the ring buffer at the current write head.
        if need_dry {
            let mut dry_idx = 0usize;
            for sample_block in buffer.iter_samples() {
                debug_assert!(dry_idx < MAX_BLOCK_SIZE, "block size exceeded MAX_BLOCK_SIZE={MAX_BLOCK_SIZE}");
                let pos = (self.dry_delay_write + dry_idx) % dry_delay_size;
                for (ch_idx, sample) in sample_block.into_iter().enumerate() {
                    self.dry_delay[ch_idx * MAX_DRY_DELAY_SIZE + pos] = *sample;
                }
                dry_idx += 1;
            }
        }

        // M/S encode: L/R → Mid/Side (before STFT)
        if is_mid_side {
            const SQRT2_INV: f32 = std::f32::consts::FRAC_1_SQRT_2;
            for mut sample_block in buffer.iter_samples() {
                let mut ch = sample_block.iter_mut();
                if let (Some(l), Some(r)) = (ch.next(), ch.next()) {
                    let m = (*l + *r) * SQRT2_INV;
                    let s = (*l - *r) * SQRT2_INV;
                    *l = m;
                    *r = s;
                }
            }
        }

        // Sync module types from params (non-blocking; skipped if GUI holds lock).
        // Handles add/remove of modules at runtime after initialize().
        if let Some(types) = params.slot_module_types.try_lock() {
            self.fx_matrix.sync_slot_types(&*types, self.sample_rate, self.fft_size);
        }

        // Propagate gain modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_gain_mode.try_lock() {
            self.fx_matrix.set_gain_modes(&*modes);
        }

        // Propagate future modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_future_mode.try_lock() {
            self.fx_matrix.set_future_modes(&*modes);
        }

        // Propagate punch modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_punch_mode.try_lock() {
            self.fx_matrix.set_punch_modes(&*modes);
        }

        // Propagate geometry modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_geometry_mode.try_lock() {
            self.fx_matrix.set_geometry_modes(&*modes);
        }

        // Propagate modulate modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_modulate_mode.try_lock() {
            self.fx_matrix.set_modulate_modes(&*modes);
        }
        if let Some(repels) = params.slot_modulate_repel.try_lock() {
            self.fx_matrix.set_modulate_repels(&*repels);
        }
        if let Some(sc_pos) = params.slot_modulate_sc_positioned.try_lock() {
            self.fx_matrix.set_modulate_sc_positioneds(&*sc_pos);
        }

        // Propagate circuit modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_circuit_mode.try_lock() {
            self.fx_matrix.set_circuit_modes(&*modes);
        }

        // Propagate life modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_life_mode.try_lock() {
            self.fx_matrix.set_life_modes(&*modes);
        }

        // Propagate past modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_past_mode.try_lock() {
            self.fx_matrix.set_past_modes(&*modes);
        }
        if let Some(keys) = params.slot_past_sort_key.try_lock() {
            self.fx_matrix.set_past_sort_keys(&*keys);
        }

        // Snap per-slot Past scalar params and convert units (Hz → bin, s → frames,
        // % → 0..1). See docs/superpowers/specs/2026-05-04-past-module-ux-design.md §2 + §3.
        // Called per-block because params can be host-automated.
        {
            use crate::dsp::modules::past::{PastScalars, MAX_SORT_BINS_PUB};
            let num_bins = self.fft_size / 2 + 1;
            let hop_size_samples = (self.fft_size / OVERLAP).max(1) as f32;
            let hop_seconds = hop_size_samples / self.sample_rate.max(1.0);
            let capacity_frames = self.history.capacity_frames() as u32;

            let mut past_scalars: [PastScalars; 9] =
                std::array::from_fn(|_| PastScalars::safe_default());
            for s in 0..9 {
                let floor_hz = params
                    .past_floor_param(s)
                    .map(|p| p.smoothed.next())
                    .unwrap_or(230.0);
                let floor_bin =
                    ((floor_hz / self.sample_rate.max(1.0)) * self.fft_size as f32).round() as usize;
                let max_floor = num_bins.saturating_sub(MAX_SORT_BINS_PUB).max(1);
                let floor_bin_clamped = floor_bin.clamp(1, max_floor);

                let window_s = params
                    .past_reverse_window_param(s)
                    .map(|p| p.smoothed.next())
                    .unwrap_or(1.0);
                let window_frames =
                    ((window_s / hop_seconds.max(1e-9)).round() as u32).max(1);
                let window_frames_clamped = window_frames.min(capacity_frames.max(1)).max(1);

                let rate = params
                    .past_stretch_rate_param(s)
                    .map(|p| p.smoothed.next())
                    .unwrap_or(1.0);
                // Dither param is stored as 0..100 with "%" unit; rescale to 0..1 for DSP.
                let dither_pct = params
                    .past_stretch_dither_param(s)
                    .map(|p| p.smoothed.next())
                    .unwrap_or(0.0);
                let dither = dither_pct / 100.0;
                // soft_clip moved to master output stage 2026-05-06; no
                // longer a per-PAST scalar.

                past_scalars[s] = PastScalars {
                    floor_bin:     floor_bin_clamped,
                    window_frames: window_frames_clamped,
                    rate,
                    dither,
                };
            }
            self.fx_matrix.set_past_scalars(&past_scalars);
        }

        // Propagate Life scalars each block.
        {
            let mut life_scalars: [crate::dsp::modules::life::LifeScalars; 9] =
                std::array::from_fn(|_| crate::dsp::modules::life::LifeScalars::safe_default());
            for s in 0..9 {
                life_scalars[s] = crate::dsp::modules::life::LifeScalars {
                    viscosity_scale:        params.life_viscosity_scale_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                    surface_tension_scale:  params.life_surface_tension_scale_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                    non_newtonian_scale:    params.life_non_newtonian_scale_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                    stiction_scale:         params.life_stiction_scale_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                    yield_scale:            params.life_yield_scale_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                    capillary_scale:        params.life_capillary_scale_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                    sandpaper_scale:        params.life_sandpaper_scale_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                    brownian_scale:         params.life_brownian_scale_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                };
            }
            self.fx_matrix.set_life_scalars(&life_scalars);
        }

        // Propagate Kinetics scalars each block.
        {
            let mut kinetics_scalars: [crate::dsp::modules::kinetics::KineticsScalars; 9] =
                std::array::from_fn(|_| crate::dsp::modules::kinetics::KineticsScalars::safe_default());
            for s in 0..9 {
                kinetics_scalars[s] = crate::dsp::modules::kinetics::KineticsScalars {
                    sc_envelope_tau_hops:          params.kinetics_sc_envelope_tau_hops_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                    sc_mass_rate_scale:            params.kinetics_sc_mass_rate_scale_param(s).map(|p| p.smoothed.next()).unwrap_or(5.0),
                    tuning_fork_min_sep:           params.kinetics_tuning_fork_min_sep_param(s).map(|p| p.smoothed.next()).unwrap_or(4.0),
                    orbital_sat_half_window:       params.kinetics_orbital_sat_half_window_param(s).map(|p| p.smoothed.next()).unwrap_or(16.0),
                    orbital_peak_threshold_factor: params.kinetics_orbital_peak_threshold_factor_param(s).map(|p| p.smoothed.next()).unwrap_or(2.0),
                    static_well_baseline:          params.kinetics_static_well_baseline_param(s).map(|p| p.smoothed.next()).unwrap_or(1.05),
                    sc_well_threshold_frac:        params.kinetics_sc_well_threshold_frac_param(s).map(|p| p.smoothed.next()).unwrap_or(0.4),
                };
            }
            self.fx_matrix.set_kinetics_scalars(&kinetics_scalars);
        }

        // Propagate Circuit scalars each block.
        {
            let mut circuit_scalars: [crate::dsp::modules::circuit::CircuitScalars; 9] =
                std::array::from_fn(|_| crate::dsp::modules::circuit::CircuitScalars::safe_default());
            for s in 0..9 {
                circuit_scalars[s] = crate::dsp::modules::circuit::CircuitScalars {
                    vactrol_fast_ms: params.circuit_vactrol_fast_ms_param(s).map(|p| p.smoothed.next()).unwrap_or(8.0),
                    vactrol_slow_ms: params.circuit_vactrol_slow_ms_param(s).map(|p| p.smoothed.next()).unwrap_or(250.0),
                };
            }
            self.fx_matrix.set_circuit_scalars(&circuit_scalars);
        }

        // Propagate Modulate scalars each block.
        {
            let mut modulate_scalars: [crate::dsp::modules::modulate::ModulateScalars; 9] =
                std::array::from_fn(|_| crate::dsp::modules::modulate::ModulateScalars::safe_default());
            for s in 0..9 {
                modulate_scalars[s] = crate::dsp::modules::modulate::ModulateScalars {
                    damping:        params.modulate_damping_param(s).map(|p| p.smoothed.next()).unwrap_or(0.707),
                    tear_angle_rad: params.modulate_tear_angle_rad_param(s).map(|p| p.smoothed.next()).unwrap_or(std::f32::consts::FRAC_PI_2),
                };
            }
            self.fx_matrix.set_modulate_scalars(&modulate_scalars);
        }

        // Propagate Contrast scalars each block.
        {
            let mut contrast_scalars: [crate::dsp::modules::contrast::ContrastScalars; 9] =
                std::array::from_fn(|_| crate::dsp::modules::contrast::ContrastScalars::safe_default());
            for s in 0..9 {
                contrast_scalars[s] = crate::dsp::modules::contrast::ContrastScalars {
                    mean_window_st:        params.contrast_mean_window_st_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                    tilt_slope_db_per_oct: params.contrast_tilt_slope_db_per_oct_param(s).map(|p| p.smoothed.next()).unwrap_or(0.0),
                    gr_smoothing_st:       params.contrast_gr_smoothing_st_param(s).map(|p| p.smoothed.next()).unwrap_or(1.0),
                };
            }
            self.fx_matrix.set_contrast_scalars(&contrast_scalars);
        }

        // Propagate Contrast modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_contrast_mode.try_lock() {
            self.fx_matrix.set_contrast_modes(&*modes);
        }

        // Propagate kinetics modes + sources each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(modes) = params.slot_kinetics_mode.try_lock() {
            self.fx_matrix.set_kinetics_modes(&*modes);
        }
        if let Some(well_srcs) = params.slot_kinetics_well_source.try_lock() {
            self.fx_matrix.set_kinetics_well_sources(&*well_srcs);
        }
        if let Some(mass_srcs) = params.slot_kinetics_mass_source.try_lock() {
            self.fx_matrix.set_kinetics_mass_sources(&*mass_srcs);
        }

        // Propagate harmony modes + sub-modes each block (try_lock is non-blocking; skipped if GUI holds lock).
        self.fx_matrix.set_harmony_modes(&self.harmony_modes_snap);
        if let Some(subs) = params.slot_harmony_inharmonic_submode.try_lock() {
            self.fx_matrix.set_harmony_inharmonic_submodes(&*subs);
        }
        self.fx_matrix.set_pitch_sources(&self.pitch_sources_snap);
        self.fx_matrix.set_chord_snaps(&self.chord_snaps_snap);

        // Propagate rhythm modes + grids each block (try_lock is non-blocking; skipped if GUI holds lock).
        // The two locks are independent — if either is held by GUI, skip dispatch this block;
        // the next block will pick up the GUI-side write.
        if let (Some(modes), Some(grids)) = (
            params.slot_rhythm_mode.try_lock(),
            params.slot_arp_grid.try_lock(),
        ) {
            self.fx_matrix.set_rhythm_modes_and_grids(&*modes, &*grids);
        }

        // Propagate arp trigger source each block (try_lock is non-blocking; skipped if GUI holds lock).
        if let Some(sources) = params.slot_arp_trigger_source.try_lock() {
            self.fx_matrix.set_arp_trigger_sources(&*sources);
        }

        // Phase 4.3a — propagate the Dynamics-PLPV enable flag each block. Lock-free
        // BoolParam read above; this just walks the 9 slots and pokes the trait method
        // (no-op for everything except DynamicsModule).
        self.fx_matrix.set_plpv_dynamics_enable(plpv_dynamics_enable);

        // Phase 4.3b — propagate the PhaseSmear-PLPV enable flag each block. Same
        // pattern as 4.3a; trait default is a no-op for non-PhaseSmear modules.
        self.fx_matrix.set_plpv_phase_smear_enable(plpv_phase_smear_enable);

        // Phase 4.3c — propagate the Freeze-PLPV enable flag each block. Same
        // pattern as 4.3a/b; trait default is a no-op for non-Freeze modules.
        self.fx_matrix.set_plpv_freeze_enable(plpv_freeze_enable);

        // Phase 4.3d — propagate the MidSide-PLPV enable flag each block. Same
        // pattern; trait default is a no-op for non-MidSide modules.
        self.fx_matrix.set_plpv_midside_enable(plpv_midside_enable);

        // Propagate master clipper enable flag each block. Only MasterModule (slot 8)
        // overrides the trait default; all others are no-ops.
        self.fx_matrix.set_master_clip_enabled(master_clip_enabled);
        self.fx_matrix.set_master_clip_threshold_db(master_clip_threshold_db);

        // Build route matrix from automatable params each block.
        // virtual_rows + amp_mode + amp_params are not exposed as automation
        // targets, so we read them from the Mutex — but never block waiting for it.
        let (virt, amp_mode, amp_params) = params.route_matrix.try_lock()
            .map(|g| (g.virtual_rows, g.amp_mode, g.amp_params))
            .unwrap_or_else(|| (
                Default::default(),
                crate::dsp::modules::default_amp_modes(),
                crate::dsp::modules::default_amp_params(),
            ));
        let mut route_matrix_snap = crate::dsp::modules::RouteMatrix {
            send: [[0.0f32; crate::dsp::modules::MAX_SLOTS]; crate::dsp::modules::MAX_MATRIX_ROWS],
            virtual_rows: virt,
            amp_mode,
            amp_params,
        };
        // r = destination slot (0..NUM_MATRIX_ROWS=9), col = source matrix-row
        // (0..NUM_MATRIX_SOURCES=13). Param naming convention: mr{dst}c{src}.
        // The audio-side `send[src][dst]` reads outer=src=col, inner=dst=r,
        // matching the struct dims `[[f32; MAX_SLOTS]; MAX_MATRIX_ROWS]`
        // (outer 0..MAX_MATRIX_ROWS=13, inner 0..MAX_SLOTS=9). Virtual rows
        // are sources at col=9..12.
        for r in 0..crate::param_ids::NUM_MATRIX_ROWS {
            for col in 0..crate::param_ids::NUM_MATRIX_SOURCES {
                if r == col { continue; } // skip diagonal to prevent self-feedback
                if let Some(p) = params.matrix_cell(r, col) {
                    route_matrix_snap.send[col][r] = p.smoothed.next_step(block_size);
                }
            }
        }

        // Sync amp state to the route matrix once per audio block, before any hop.
        // permit_alloc: sync_amp_modes may allocate if mode changed (user action).
        self.fx_matrix.sync_amp_modes(&route_matrix_snap, num_bins);

        // Phase 6.1: scan active slot types for IF demand. Uses the slot_types_snap
        // already captured at the top of process() — no extra lock, no allocation.
        let mut any_needs_if = slot_types_snap.iter()
            .any(|&ty| crate::dsp::modules::module_spec(ty).needs_instantaneous_freq);

        // Phase 6.4: same lazy-gate pattern as 6.1 IF — only run the extra
        // inverse-FFT when at least one active slot's spec opts in.
        let any_needs_cepstrum = slot_types_snap.iter()
            .any(|&ty| crate::dsp::modules::module_spec(ty).needs_cepstrum);

        // Phase 6.2: chromagram + harmonic-group gates. Harmonic-group detection
        // requires IF (it uses the IF buffer), so force IF compute on if any slot
        // needs groups. Cost when no slot opts in: two bool checks per block.
        let any_needs_chromagram = slot_types_snap.iter()
            .any(|&ty| crate::dsp::modules::module_spec(ty).needs_chromagram);
        let any_needs_groups = slot_types_snap.iter()
            .any(|&ty| crate::dsp::modules::module_spec(ty).needs_harmonic_groups);
        if any_needs_groups { any_needs_if = true; }

        // Reborrow fields as locals so the closure can capture them without
        // conflicting with the &mut self.stft borrow inside process_overlap_add.
        let fft_plan  = self.fft_plan.clone();
        let ifft_plan = self.ifft_plan.clone();
        let window         = &self.window;
        let fx_matrix         = &mut self.fx_matrix;
        let complex_buf       = &mut self.complex_buf;
        let spectrum_buf      = &mut self.spectrum_buf;
        let suppression_buf   = &mut self.suppression_buf;
        let channel_supp_buf  = &mut self.channel_supp_buf;
        let slot_curve_cache_ref = &self.slot_curve_cache;
        let slot_sc_input_ref = &self.slot_sc_input;
        // PLPV per-channel buffers + mono scratch (rebound here so the closure can borrow them
        // without taking a second &mut self alongside &mut self.stft).
        let prev_phase_ref           = &mut self.prev_phase;
        let prev_unwrapped_phase_ref = &mut self.prev_unwrapped_phase;
        let unwrapped_phase_ref      = &mut self.unwrapped_phase;
        let rewrap_buf_ref           = &mut self.rewrap_buf;
        let scratch_curr_phase_ref   = &mut self.scratch_curr_phase;
        let scratch_mags_ref         = &mut self.scratch_mags;
        let peak_buf_ref             = &mut self.peak_buf;
        let expected_phase_acc_ref   = &mut self.expected_phase_acc;
        let if_buffer_ref            = &mut self.if_buffer;
        let if_prev_phase_ref        = &mut self.if_prev_phase;
        let cepstrum_buf_ref         = &mut self.cepstrum_buf;
        let chromagram_buf_ref       = &mut self.chromagram_buf;
        let harmonic_groups_ref      = &mut self.harmonic_groups;
        let partial_bank_ref         = &mut self.partial_bank;
        let pitch_hub_ref            = &mut self.pitch_hub;
        let tracker_cfg_ref          = &self.tracker_cfg;
        let overlay_tx_ref           = &mut shared.overlay_tx;
        let overlay_pub_ref          = &mut self.overlay_pub;
        let overlay_hop_ref          = &mut self.overlay_hop;
        let sample_rate              = self.sample_rate;
        let pending_hop_frames       = &mut self.pending_hop_frames;
        let mut pending_hops: usize  = 0;
        // Per-channel hop index within this block; main hop i reads sidechain frame i.
        let mut sc_hop_idx: [usize; 2] = [0; 2];
        let stft_num_channels        = self.stft.num_channels();
        // NOTE: do NOT pre-zero spectrum_buf / suppression_buf at block start.
        // At small host buffer sizes, blocks frequently contain zero hops
        // (e.g. 128-sample buffer with hop=512 hops only every ~4 blocks).
        // Zeroing here + unconditionally publishing below would push all-zero
        // frames to the GUI on hop-less blocks, manifesting as a strobe
        // when peak-hold falloff is short. Instead we accumulate across
        // blocks until at least one hop has run, then publish + zero (see
        // the gated publish below).
        // IFFT gives fft_size gain; Hann^2 OLA at 75% overlap gives 1.5 gain.
        // Combined normalization: 1 / (fft_size * 1.5) = 2 / (3 * fft_size)
        let norm = 2.0_f32 / (3.0 * fft_size as f32);
        let hop_size = fft_size / OVERLAP;

        self.stft.process_overlap_add(buffer, OVERLAP, |channel, block| {
            // Analysis window + input gain
            for (s, &w) in block.iter_mut().zip(window.iter()) {
                *s *= w * input_linear;
            }

            // Guard: clamp NaN/Inf from broken drivers before FFT.
            crate::dsp::guard::sanitize(block);

            fft_plan.process(block, complex_buf).unwrap();

            for (i, c) in complex_buf.iter().enumerate() {
                let mag = c.norm();
                if mag > spectrum_buf[i] { spectrum_buf[i] = mag; }
            }

            // Copy this hop's complex spectrum into the pending pad. Drained into
            // `history` after the closure completes — the closure cannot mutate
            // `self.history` while StftHelper holds the &mut on the buffer.
            pending_hop_frames[channel.min(1)][..num_bins].copy_from_slice(&complex_buf[..num_bins]);
            if channel + 1 == stft_num_channels {
                pending_hops += 1;
            }

            // Build this hop's per-slot sc_args from the pre-gained slot_sc_input.
            // Clamp channel index to 0..=1 for potential mono cases (slot_sc_input only has 2 channels).
            let sc_ch = channel.min(1);
            let sc_args: [Option<&[f32]>; 9] = std::array::from_fn(|s| {
                let ty = slot_types_snap[s];
                let supports = crate::dsp::modules::module_spec(ty).supports_sidechain;
                let gain_db = slot_sc_gain_db_arr[s];
                if !supports || gain_db <= -90.0 || !sc_active {
                    None
                } else {
                    Some(&slot_sc_input_ref[sc_ch][s][..num_bins])
                }
            });

            // PLPV: compute per-bin unwrapped phase trajectory before module dispatch.
            // Defensively clamp ch index to the 2 channels we pre-allocated for.
            let ch = channel.min(1);
            let mut hop_ctx = ctx;
            if plpv_enable {
                for k in 0..num_bins {
                    scratch_curr_phase_ref[k] = complex_buf[k].arg();
                }
                crate::dsp::plpv::unwrap_phase(
                    &scratch_curr_phase_ref[..num_bins],
                    &prev_phase_ref[ch][..num_bins],
                    &mut prev_unwrapped_phase_ref[ch][..num_bins],
                    &mut unwrapped_phase_ref[ch][..num_bins],
                    fft_size,
                    hop_size,
                    num_bins,
                );
                // Roll prev_phase forward for the next hop.
                prev_phase_ref[ch][..num_bins]
                    .copy_from_slice(&scratch_curr_phase_ref[..num_bins]);

                // Wrap prev_unwrapped to (-π, π] so subsequent hops start
                // from a bounded value. Phase is musically defined modulo
                // 2π — the absolute accumulated value is irrelevant to the
                // iFFT (which re-wraps anyway) and to downstream consumers
                // that compare in modulo space. Without this, the high-bin
                // accumulator grows by 2π·k·hop/N each hop and crosses the
                // f32 precision floor in ~50 sec at fft=2048/sr=96k.
                for k in 0..num_bins {
                    prev_unwrapped_phase_ref[ch][k] =
                        crate::dsp::plpv::principal_arg(prev_unwrapped_phase_ref[ch][k]);
                    unwrapped_phase_ref[ch][k] =
                        crate::dsp::plpv::principal_arg(unwrapped_phase_ref[ch][k]);
                }

                // Phase 4.1.5: damp low-energy bins toward expected cumulative advance.
                // The expected-phase accumulator is incremented by `2π·k·hop/N`
                // each hop and wrapped to (-π, π] in the same modulo space as
                // unwrapped_phase, so the linear blend in damp_low_energy_bins
                // stays numerically stable indefinitely.
                let two_pi_hop_over_n = 2.0 * std::f32::consts::PI
                    * (hop_size as f32) / (fft_size as f32);
                for k in 0..num_bins {
                    expected_phase_acc_ref[ch][k] = crate::dsp::plpv::principal_arg(
                        expected_phase_acc_ref[ch][k] + two_pi_hop_over_n * (k as f32)
                    );
                }
                for k in 0..num_bins {
                    scratch_mags_ref[k] = complex_buf[k].norm();
                }
                crate::dsp::plpv::damp_low_energy_bins(
                    &mut unwrapped_phase_ref[ch][..num_bins],
                    &scratch_mags_ref[..num_bins],
                    &expected_phase_acc_ref[ch][..num_bins],
                    plpv_phase_noise_floor_db,
                    num_bins,
                );

                // Phase 4.2: detect spectral peaks + assign Voronoi skirts.
                // Operates on the raw FFT magnitudes already in scratch_mags_ref
                // (filled above for damping; identical input).
                let n_peaks = crate::dsp::plpv::detect_peaks(
                    &scratch_mags_ref[..num_bins],
                    num_bins,
                    peak_threshold_db,
                    max_peaks_capped,
                    &mut peak_buf_ref[ch][..],
                );
                crate::dsp::plpv::assign_voronoi_skirts(
                    &mut peak_buf_ref[ch][..n_peaks],
                    num_bins,
                );
                hop_ctx.peaks = Some(&peak_buf_ref[ch][..n_peaks]);

                // Expose unwrapped phase to modules. Phase 4.3b: hand out a slice of
                // `Cell<f32>` (alloc-free, unsafe-free) so PLPV-aware modules can both
                // read AND write through the same field while ModuleContext stays Copy.
                // The Pipeline's re-wrap stage below reads `unwrapped_phase_ref` directly
                // as `&[f32]`, which sees the same memory the Cell-slice writes through.
                hop_ctx.unwrapped_phase = Some(
                    std::cell::Cell::from_mut(&mut unwrapped_phase_ref[ch][..num_bins])
                        .as_slice_of_cells(),
                );
            }

            // Phase 6.1: per-hop instantaneous-frequency populate.
            // Skip when no active module needs it — saves ~1 wrap + 4 FLOPs/bin/hop.
            if any_needs_if {
                // Extract current wrapped phase. Always overwrite — safe whether PLPV
                // already filled this scratch or not (PLPV writes the same values).
                for k in 0..num_bins {
                    scratch_curr_phase_ref[k] = complex_buf[k].arg();
                }
                crate::dsp::instantaneous_freq::compute_instantaneous_freq(
                    &if_prev_phase_ref[ch][..num_bins],
                    &scratch_curr_phase_ref[..num_bins],
                    &mut if_buffer_ref[ch][..num_bins],
                    sample_rate,
                    hop_size,
                    fft_size,
                );
                // Roll IF prev phase forward for the next hop on this channel.
                if_prev_phase_ref[ch][..num_bins]
                    .copy_from_slice(&scratch_curr_phase_ref[..num_bins]);
                hop_ctx.instantaneous_freq = Some(&if_buffer_ref[ch][..num_bins]);
            }

            // Phase 6.4: per-hop cepstrum populate. Reads the FFT half-spectrum
            // already in complex_buf, runs an inverse-real-FFT into per-channel
            // cepstrum_buf, exposes the result via ctx.cepstrum_buf. Skipped
            // entirely when no active module needs it.
            if any_needs_cepstrum {
                cepstrum_buf_ref[ch].compute_from_bins(&complex_buf[..num_bins]);
                hop_ctx.cepstrum_buf = Some(cepstrum_buf_ref[ch].quefrency());
            }

            // Phase 6.2: per-hop chromagram + harmonic-group populate. Chromagram
            // optionally uses IF for sub-bin pitch refinement. Harmonic-group
            // detection requires the IF buffer (always available here because
            // any_needs_groups force-enables any_needs_if above). Both are skipped
            // entirely when no active module needs them.
            if any_needs_chromagram {
                let if_opt = if any_needs_if { Some(&if_buffer_ref[ch][..num_bins]) } else { None };
                crate::dsp::chromagram::compute_chromagram(
                    &complex_buf[..num_bins],
                    if_opt,
                    sample_rate,
                    fft_size,
                    &mut chromagram_buf_ref[ch],
                );
                hop_ctx.chromagram = Some(&chromagram_buf_ref[ch]);
                if hub_req.spectrum {
                    // Per channel in every stereo mode: today's chord pick, bit for bit.
                    pitch_hub_ref.update_spectrum(ch, &chromagram_buf_ref[ch]);
                }
            }
            if any_needs_groups {
                harmonic_groups_ref[ch].detect(
                    &complex_buf[..num_bins],
                    &if_buffer_ref[ch][..num_bins],
                    sample_rate,
                    fft_size,
                );
                hop_ctx.harmonic_groups = Some(harmonic_groups_ref[ch].groups());
            }

            // Overlay hop number for this main hop. Advances on every hop, pushed or not,
            // and skips one more after a tracker reset (bank epoch change): ids restart at 0
            // on a reset, and the GUI only joins frames with consecutive hop numbers.
            let overlay_hop_now = overlay_hop_ref.next(ch, partial_bank_ref.epoch());

            // Partial tracker: runs on the dry input spectrum (before any slot touches
            // complex_buf) and exposes this channel's partials to every module.
            if any_needs_partials {
                partial_bank_ref.process_main(ch, &complex_buf[..num_bins], tracker_cfg_ref);
                // Notes run on the partials just tracked (before they are borrowed for the ctx).
                if any_needs_notes {
                    partial_bank_ref.process_main_notes(ch);
                }
                hop_ctx.partials = Some(partial_bank_ref.main_partials(ch));
                // Sidechain partials for the same hop (empty unless sidechain tracking runs).
                hop_ctx.sc_partials = Some(partial_bank_ref.sc_frame(sc_hop_idx[ch], ch));
                // Notes of the same hop (`Some` even when empty).
                if any_needs_notes {
                    hop_ctx.notes = Some(partial_bank_ref.main_notes(ch));
                    hop_ctx.sc_notes = Some(partial_bank_ref.sc_notes_frame(sc_hop_idx[ch], ch));
                }
                // Pitch hub, Notes source. Linked: channel 0's chord reads its own notes plus
                // channel 1's from the previous hop (ch 1's tracker has not run yet this hop),
                // and channel 1 takes channel 0's target. Otherwise each channel its own.
                if hub_req.notes {
                    if linked_stereo {
                        if ch == 0 {
                            pitch_hub_ref.update_notes(
                                crate::dsp::pitch_hub::PitchSource::Notes,
                                0,
                                partial_bank_ref.main_notes(0),
                                partial_bank_ref.main_notes(1),
                            );
                            pitch_hub_ref.mirror_channel0(crate::dsp::pitch_hub::PitchSource::Notes);
                        }
                    } else {
                        pitch_hub_ref.update_notes(
                            crate::dsp::pitch_hub::PitchSource::Notes,
                            ch,
                            partial_bank_ref.main_notes(ch),
                            &[],
                        );
                    }
                }
                // Overlay: one item per main hop for the selected source only: note frames in
                // the Notes view (`overlay_notes_view`, read once per block like the gate),
                // partial frames otherwise. A full ring drops the item; the audio thread never
                // waits for the GUI.
                if overlay_active && ch == overlay_src.channel() {
                    let (src, src_notes): (&[crate::dsp::partial_tracker::Partial], &[crate::dsp::note_tracker::Note]) =
                        if overlay_src.is_sidechain() {
                            (
                                partial_bank_ref.sc_frame(sc_hop_idx[ch], ch),
                                partial_bank_ref.sc_notes_frame(sc_hop_idx[ch], ch),
                            )
                        } else {
                            (partial_bank_ref.main_partials(ch), partial_bank_ref.main_notes(ch))
                        };
                    let meta = crate::dsp::partial_tracker::OverlayHopMeta {
                        hop: overlay_hop_now,
                        sample_rate,
                        fft_size: fft_size as u32,
                        source: overlay_src as u8,
                        sc_mode: match tracker_cfg_ref.sc_mode {
                            crate::dsp::partial_tracker::ScTrackMode::Mono => 0,
                            crate::dsp::partial_tracker::ScTrackMode::Stereo => 1,
                        },
                    };
                    let _ = overlay_pub_ref.publish(overlay_tx_ref, overlay_notes_view, &meta, src, src_notes);
                }
            }

            // Pitch hub, Sidechain notes source (independent of the main gate: only the sidechain
            // note layer has to run). The sidechain frames are indexed by this channel's hop.
            // Linked adds channel 1's frame of the same hop; in Mono both channels hold the
            // mid's frame, so nothing is added there (no double credit).
            if hub_req.sc_notes {
                let idx = sc_hop_idx[ch];
                if linked_stereo {
                    if ch == 0 {
                        let extra: &[crate::dsp::note_tracker::Note] =
                            if tracker_cfg_ref.sc_mode == crate::dsp::partial_tracker::ScTrackMode::Stereo {
                                partial_bank_ref.sc_notes_frame(idx, 1)
                            } else {
                                &[]
                            };
                        pitch_hub_ref.update_notes(
                            crate::dsp::pitch_hub::PitchSource::SidechainNotes,
                            0,
                            partial_bank_ref.sc_notes_frame(idx, 0),
                            extra,
                        );
                        pitch_hub_ref.mirror_channel0(crate::dsp::pitch_hub::PitchSource::SidechainNotes);
                    }
                } else {
                    pitch_hub_ref.update_notes(
                        crate::dsp::pitch_hub::PitchSource::SidechainNotes,
                        ch,
                        partial_bank_ref.sc_notes_frame(idx, ch),
                        &[],
                    );
                }
            }
            sc_hop_idx[ch] += 1;

            hop_ctx.pitch = Some(&*pitch_hub_ref);

            // Run all modules through the fx_matrix slot chain.
            fx_matrix.process_hop(
                channel,
                stereo_link,
                complex_buf,
                &sc_args,
                &slot_targets_snap,
                slot_curve_cache_ref,
                &route_matrix_snap,
                &hop_ctx,
                channel_supp_buf,
                num_bins,
                enable_heavy_modules,
            );
            for k in 0..channel_supp_buf.len() {
                if channel_supp_buf[k] > suppression_buf[k] { suppression_buf[k] = channel_supp_buf[k]; }
            }

            // PLPV: re-wrap unwrapped phase back into (-π, π] and recombine with the (possibly
            // modified) magnitude. When no module touched ctx.unwrapped_phase this is a no-op
            // up to f32 round-off (typically ≤ 1 ULP).
            if plpv_enable {
                crate::dsp::plpv::rewrap_phase(
                    &unwrapped_phase_ref[ch][..num_bins],
                    &mut rewrap_buf_ref[ch][..num_bins],
                    num_bins,
                );
                for k in 0..num_bins {
                    let m = complex_buf[k].norm();
                    let p = rewrap_buf_ref[ch][k];
                    complex_buf[k] = Complex::from_polar(m, p);
                }
            }

            // realfft requires Im(X[0]) == Im(X[Nyquist]) == 0 (Hermitian invariant
            // for real IFFT output). Modules and PLPV's Complex::from_polar may have
            // introduced a non-zero imag at these special bins; project back into the
            // real-output subspace before IFFT to avoid an unwinding-panic abort.
            complex_buf[0].im = 0.0;
            complex_buf[num_bins - 1].im = 0.0;

            ifft_plan.process(complex_buf, block).unwrap();

            // Synthesis window + IFFT normalization + output gain
            for (s, &w) in block.iter_mut().zip(window.iter()) {
                *s *= w * norm * output_linear;
            }
        });

        // Both STFTs have the same N and advance by the same samples every block, so they complete
        // the same hops and main hop i reads sidechain frame i.
        // Skipped when the ring is full: blocks over its capacity drop the extra frames.
        debug_assert!(
            !sc_track
                || self.partial_bank.sc_len() >= self.partial_bank.sc_capacity()
                || self.partial_bank.sc_len() == sc_hop_idx[0],
            "sidechain partial frames ({}) out of step with main hops ({})",
            self.partial_bank.sc_len(),
            sc_hop_idx[0],
        );

        // Drain pending hop frames into history after the StftHelper closure.
        // Multi-hop blocks (block_size > hop_size) overwrite the pad each iteration,
        // so at most ONE frame lands in history per block — `pending_hops > 0`
        // guards against block_size < hop_size (no hop completed inside the closure).
        // The pad and history both top out at the StftHelper's channel count;
        // bound the loop on `history.num_channels()` so the drain can never write
        // past whatever HistoryBuffer was sized for at construction.
        if pending_hops > 0 {
            let channels = stft_num_channels
                .min(self.history.num_channels())
                .min(self.pending_hop_frames.len());
            for ch in 0..channels {
                self.history.write_hop(ch, &self.pending_hop_frames[ch][..num_bins]);
            }
            self.history.advance_after_all_channels_written();
        }

        // M/S decode: Mid/Side → L/R (after STFT)
        if is_mid_side {
            const SQRT2_INV: f32 = std::f32::consts::FRAC_1_SQRT_2;
            for mut sample_block in buffer.iter_samples() {
                let mut ch = sample_block.iter_mut();
                if let (Some(m), Some(s)) = (ch.next(), ch.next()) {
                    let l = (*m + *s) * SQRT2_INV;
                    let r = (*m - *s) * SQRT2_INV;
                    *m = l;
                    *s = r;
                }
            }
        }

        // Post-processing dry/wet combine. Delta monitor wins over the global mix: when the
        // user turns on Δ they want to hear the removed signal, full stop. Otherwise crossfade
        // the wet output with the fft_size-delayed dry signal so mix=0 is a perfect bypass.
        if need_dry {
            let block_samples = buffer.samples();
            let mut dry_idx = 0usize;
            if delta_monitor {
                for sample_block in buffer.iter_samples() {
                    let read_pos =
                        (self.dry_delay_write + dry_idx + dry_delay_size - fft_size) % dry_delay_size;
                    for (ch_idx, sample) in sample_block.into_iter().enumerate() {
                        let dry_val = self.dry_delay[ch_idx * MAX_DRY_DELAY_SIZE + read_pos];
                        *sample = dry_val - *sample;
                    }
                    dry_idx += 1;
                }
            } else {
                let wet = global_mix;
                let dry = 1.0 - global_mix;
                for sample_block in buffer.iter_samples() {
                    let read_pos =
                        (self.dry_delay_write + dry_idx + dry_delay_size - fft_size) % dry_delay_size;
                    for (ch_idx, sample) in sample_block.into_iter().enumerate() {
                        let dry_val = self.dry_delay[ch_idx * MAX_DRY_DELAY_SIZE + read_pos];
                        *sample = wet * *sample + dry * dry_val;
                    }
                    dry_idx += 1;
                }
            }
            // Advance write head now that both write (above) and read are done.
            self.dry_delay_write = (self.dry_delay_write + block_samples) % dry_delay_size;
        }

        // Push latest spectra to GUI triple-buffers (allocation-free: mutate in-place then publish).
        // Bridge buffers are MAX_NUM_BINS; bins beyond num_bins are left as zero (silent).
        // Gated on `pending_hops > 0`: when a host block contains no hops we
        // skip the publish (the GUI's triple_buffer keeps returning the last
        // published frame — exactly what the user wants when "a new frame
        // is not calculated"). After publishing, zero the per-block peak-
        // hold accumulators so the next publish reflects fresh data.
        if pending_hops > 0 {
            shared.spectrum_tx.input_buffer_mut().copy_from_slice(&spectrum_buf[..MAX_NUM_BINS]);
            shared.spectrum_tx.publish();
            shared.suppression_tx.input_buffer_mut().copy_from_slice(&suppression_buf[..MAX_NUM_BINS]);
            shared.suppression_tx.publish();
            for v in spectrum_buf.iter_mut()    { *v = 0.0; }
            for v in suppression_buf.iter_mut() { *v = 0.0; }
        }

        // Publish SC envelope for the currently-edited slot, if it is an SC-aware Gain slot.
        let editing_slot = params.editing_slot.try_lock().map(|g| *g as usize).unwrap_or(0);
        let editing_is_gain = editing_slot < 9 &&
            matches!(slot_types_snap[editing_slot], crate::dsp::modules::ModuleType::Gain);
        if editing_is_gain {
            let src = &self.slot_sc_input[0][editing_slot];
            shared.sc_envelope_tx.input_buffer_mut().copy_from_slice(&src[..MAX_NUM_BINS]);
        } else {
            shared.sc_envelope_tx.input_buffer_mut().fill(0.0);
        }
        shared.sc_envelope_tx.publish();
    }

    /// Apply a NoteOn from the host. Called from `SpectralForge::process()` per event.
    #[inline]
    pub fn note_on(&mut self, note: u8) {
        crate::dsp::midi::apply_note_on(note, &mut self.held_notes, &mut self.held_pitch_classes);
    }

    /// Apply a NoteOff from the host. Called from `SpectralForge::process()` per event.
    #[inline]
    pub fn note_off(&mut self, note: u8) {
        crate::dsp::midi::apply_note_off(note, &mut self.held_notes, &mut self.held_pitch_classes);
    }

    /// The pitch hub (read-only), for tests.
    pub fn pitch_hub(&self) -> &crate::dsp::pitch_hub::PitchHub {
        &self.pitch_hub
    }

    /// The tracker bank (read-only), for tests.
    pub fn partial_bank(&self) -> &crate::dsp::partial_tracker::PartialTrackerBank {
        &self.partial_bank
    }

    /// Read-only access to the current held-notes snapshot — used by tests.
    pub fn held_notes(&self) -> &[bool; crate::dsp::midi::NUM_MIDI_NOTES] {
        &self.held_notes
    }

    /// Test-only snapshot of HistoryBuffer state. Used by `tests/calibration.rs`
    /// to assert the buffer fills, summary stats stay finite, and depth changes
    /// take effect.
    #[cfg(any(test, feature = "probe"))]
    pub fn history_probe(&self, channel: usize) -> HistoryProbe {
        let frames_used = self.history.frames_used();
        let capacity    = self.history.capacity_frames();
        let decay = self.history.summary_decay_estimate(channel);
        let rms   = self.history.summary_rms_envelope(channel);
        let stab  = self.history.summary_if_stability(channel);
        HistoryProbe {
            frames_used,
            capacity,
            summary_decay_max:        decay.iter().cloned().fold(0.0f32, f32::max),
            summary_rms_max:          rms.iter().cloned().fold(0.0f32, f32::max),
            summary_if_stability_max: stab.iter().cloned().fold(0.0f32, f32::max),
        }
    }
}

#[cfg(any(test, feature = "probe"))]
#[derive(Clone, Copy, Debug)]
pub struct HistoryProbe {
    pub frames_used: usize,
    pub capacity:    usize,
    pub summary_decay_max:        f32,
    pub summary_rms_max:          f32,
    pub summary_if_stability_max: f32,
}

/// Test-only: run identity processing on a mono signal, return output Vec.
/// Uses raw FFT/OLA without StftHelper to avoid nih-plug Buffer complexity in tests.
/// Hidden from docs; compiled in all configurations so integration tests can reach it.
#[doc(hidden)]
pub fn process_block_for_test(input: &[f32], _sample_rate: f32) -> Vec<f32> {
    let mut planner = RealFftPlanner::<f32>::new();
    let fft  = planner.plan_fft_forward(FFT_SIZE);
    let ifft = planner.plan_fft_inverse(FFT_SIZE);
    let hop  = FFT_SIZE / OVERLAP;
    let norm = 2.0_f32 / (3.0 * FFT_SIZE as f32);

    let window: Vec<f32> = crate::dsp::utils::hann_periodic(FFT_SIZE);

    // Pre-pad by FFT_SIZE zeros to model pipeline latency
    let mut padded = vec![0.0f32; FFT_SIZE + input.len()];
    padded[FFT_SIZE..].copy_from_slice(input);

    let mut accum = vec![0.0f32; FFT_SIZE + input.len()];
    let num_hops = input.len() / hop;

    for h in 0..num_hops {
        let start = h * hop;
        let mut frame: Vec<f32> = (0..FFT_SIZE)
            .map(|i| padded[start + i] * window[i])
            .collect();

        let mut spectrum = fft.make_output_vec();
        fft.process(&mut frame, &mut spectrum).unwrap();

        // Identity: no modification to spectrum

        let mut out_frame = ifft.make_output_vec();
        ifft.process(&mut spectrum, &mut out_frame).unwrap();

        for i in 0..FFT_SIZE {
            accum[start + i] += out_frame[i] * window[i] * norm;
        }
    }

    // Return the full input.len() worth of samples starting at accum[0].
    // The first FFT_SIZE samples are the latency region (transition from zero-padding).
    // The test skips these via the `latency` offset, checking accum[FFT_SIZE..] vs input[..].
    accum[0..input.len()].to_vec()
}
