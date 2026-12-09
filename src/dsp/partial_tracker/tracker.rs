//! Causal partial tracker with a greedy matcher, coasting and dB hysteresis.
//!
//! One `process_hop` call per STFT frame. Everything is preallocated in `new`;
//! `reset` and `process_hop` never allocate (audio-thread safe).
//!
//! Per hop, in order:
//! 1. amplitudes (`|X|·4/N`), peak detection at the death threshold (under
//!    `Pruning::Masking`: at the absolute floor, then each peak's signal-to-mask ratio against
//!    the other peaks, see `masking.rs`);
//! 2. Kalman prediction of every live track;
//! 3. matching (`cfg.matcher`). Greedy (`matcher::GreedyMatcher`): peaks in descending
//!    amplitude each claim the nearest unclaimed track within its gate `|f_peak − f̂| ≤
//!    max(gate_rel·f̂, gate_sigma·σ)`, σ = Kalman predicted-frequency std (`gate_sigma = 0`:
//!    fixed relative gate). Hungarian (`hungarian::HungarianMatcher`): optimal assignment per
//!    connected component of the same gate graph, greedy above the component cap;
//! 4. matched tracks update with the midpoint-time IF shifted to frame time
//!    (parabolic peak frequency when the in-window sweep exceeds 1 bin);
//! 5. unmatched tracks coast on the prediction, then die;
//! 6. unmatched peaks above the birth threshold (Masking: and with SMR > +2 dB) are born,
//!    loudest first;
//! 7. birth/death fades (one continuous fade level per track); dead tracks are removed;
//! 8. sort by frequency and assign Voronoi bin spans;
//! 9. keep a copy of this frame's bins (phase is taken on demand at the IF bin only).

use num_complex::Complex;

use super::freq_est::{estimate_freq_bins, parabolic_peak};
use super::hungarian::HungarianMatcher;
use super::kalman::Kalman2;
use super::masking::{bark, mask_power, MASK_OFFSET_DB};
use super::matcher::{GreedyMatcher, NO_PEAK};
use super::types::{
    CoastCause, EndReason, MatcherKind, Partial, PartialState, Pruning, TrackerConfig, MAX_SIGMA_GATE_REL,
    MAX_TRACKS,
};
use crate::dsp::modules::PeakInfo;
use crate::dsp::pipeline::{MAX_NUM_BINS, OVERLAP};
use crate::dsp::plpv::detect_peaks;

/// Peak-buffer capacity. `detect_peaks` needs a strict maximum over ±2 bins,
/// so at most one peak per 3 bins can exist; half the bins is a safe bound.
const MAX_PEAKS: usize = MAX_NUM_BINS / 2;
/// Amplitude multiplier per coasting hop.
const COAST_DECAY: f32 = 0.5;
/// Largest in-window sweep (bins swept across one analysis window) at which the
/// phase-difference IF is trusted (Ruling L). Above it the partial is smeared across
/// several bins, each bin's IF reads close to that bin's own frequency, and the IF just
/// echoes the bin the prediction picked; the parabolic peak frequency (current-frame
/// time) is used instead. Below it the midpoint IF (Ruling D) is more accurate, which
/// matters most for stationary partials at small N.
const MAX_IF_SWEEP_BINS: f32 = 1.0;
/// Hops of |slope| max-hold: one analysis window at 4× overlap, so vibrato turning
/// points (small hop slope, large in-window sweep) stay flagged.
const SLOPE_HOLD_HOPS: usize = OVERLAP;
/// Masking hysteresis (dB): a peak needs SMR above `SMR_BIRTH_DB` to be born and a track dies
/// when its peak's SMR falls below `SMR_DEATH_DB`.
const SMR_BIRTH_DB: f32 = 2.0;
const SMR_DEATH_DB: f32 = -4.0;

#[derive(Clone, Copy, Debug)]
struct Track {
    id: u32,
    kf: Kalman2,
    /// Current-frame frequency (Hz) after this hop.
    freq: f32,
    /// Frequency at the previous frame (for the midpoint prediction).
    prev_freq: f32,
    /// Predicted current-frame frequency (valid during a hop).
    pred: f32,
    /// Raw amplitude, before the fade gain.
    amp: f32,
    age: u32,
    state: PartialState,
    /// Hops spent in the current state (1 on entry); counts the coast length.
    state_hops: u32,
    /// Fade level in `0..=fade_hops + 1`; output gain = `fade_lvl / (fade_hops + 1)`.
    /// Steps up while matched (Born → Active at full level), holds while Coasting and
    /// steps down while Dying, so the gain never jumps when a fade is interrupted.
    fade_lvl: u32,
    /// Index of the peak claimed this hop, or `u32::MAX`.
    peak: u32,
    /// |slope| (Hz/s) of the last `SLOPE_HOLD_HOPS` predictions (ring buffer).
    slope_hist: [f32; SLOPE_HOLD_HOPS],
}

/// Measured properties of one detected peak.
#[derive(Clone, Copy, Debug, Default)]
struct PeakMeas {
    k: usize,
    /// Parabolic frequency in Hz.
    freq: f32,
    /// Parabolic amplitude (amp scale).
    amp: f32,
    claimed: bool,
    /// Masking only: SMR is at most `SMR_BIRTH_DB`, so the peak cannot be born.
    no_birth: bool,
    /// Masking only: SMR is below `SMR_DEATH_DB`, so a track on this peak dies.
    masked_out: bool,
}

pub struct PartialTracker {
    sample_rate: f32,
    fft_size: usize,
    hop: usize,
    /// No valid previous frame yet (first hop after reset).
    have_prev: bool,
    next_id: u32,
    mags: Vec<f32>,
    /// Previous hop's complex bins (phase is computed from them only where needed).
    prev_bins: Vec<Complex<f32>>,
    peaks: Vec<PeakInfo>,
    meas: Vec<PeakMeas>,
    /// Peak indices in descending amplitude order.
    order: Vec<u32>,
    /// Peak frequencies in `order` (loudest-first) order, for the matcher.
    order_freq: Vec<f32>,
    tracks: Vec<Track>,
    /// Matcher inputs/outputs, one entry per track.
    track_pred: Vec<f32>,
    track_elig: Vec<bool>,
    /// Per-track uncertainty gate in Hz (0 = none), valid during a hop.
    track_gate: Vec<f32>,
    track_assign: Vec<u32>,
    /// Hungarian cost inputs (filled only when `cfg.matcher` is `Hungarian`): last raw track
    /// amplitude and peak amplitude in `order`, both in dB.
    track_amp_db: Vec<f32>,
    order_amp_db: Vec<f32>,
    /// Positions in `order` of the peaks in ascending frequency (`meas` order): the
    /// Hungarian matcher's sort hint.
    peak_by_freq: Vec<u32>,
    /// Masking scratch, one entry per peak in `meas` (ascending frequency) order: Bark value,
    /// masker power at zero distance, mask power at the peak.
    mask_bark: Vec<f32>,
    mask_src: Vec<f32>,
    mask_pow: Vec<f32>,
    matcher: GreedyMatcher,
    hungarian: HungarianMatcher,
    out: Vec<Partial>,
    /// Tracks that entered `Dying` in the last `process_hop`, with the cause.
    ended: Vec<(u32, EndReason)>,
    /// Tracks whose first unmatched hop was the last `process_hop`, with the cause.
    coast_starts: Vec<(u32, CoastCause)>,
    /// This hop's base threshold `T` (dB).
    base_db: f32,
    /// Threshold reference (dB): the frame maximum, rising instantly and falling at most
    /// `ref_release_db_s`. `-inf` means unset (first hop after reset).
    ref_db: f32,
}

impl Default for PartialTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialTracker {
    /// Allocates all buffers; call off the audio thread. Call `reset` before use.
    pub fn new() -> Self {
        let zero_peak = PeakInfo { k: 0, mag: 0.0, low_k: 0, high_k: 0 };
        let mut t = Self {
            sample_rate: 48_000.0,
            fft_size: 2048,
            hop: 2048 / OVERLAP,
            have_prev: false,
            next_id: 0,
            mags: vec![0.0; MAX_NUM_BINS],
            prev_bins: vec![Complex::new(0.0, 0.0); MAX_NUM_BINS],
            peaks: vec![zero_peak; MAX_PEAKS],
            meas: vec![PeakMeas::default(); MAX_PEAKS],
            order: vec![0; MAX_PEAKS],
            order_freq: vec![0.0; MAX_PEAKS],
            tracks: Vec::with_capacity(MAX_TRACKS),
            track_pred: vec![0.0; MAX_TRACKS],
            track_elig: vec![false; MAX_TRACKS],
            track_gate: vec![0.0; MAX_TRACKS],
            track_assign: vec![NO_PEAK; MAX_TRACKS],
            track_amp_db: vec![0.0; MAX_TRACKS],
            order_amp_db: vec![0.0; MAX_PEAKS],
            peak_by_freq: vec![0; MAX_PEAKS],
            mask_bark: vec![0.0; MAX_PEAKS],
            mask_src: vec![0.0; MAX_PEAKS],
            mask_pow: vec![0.0; MAX_PEAKS],
            matcher: GreedyMatcher::new(),
            hungarian: HungarianMatcher::new(),
            out: Vec::with_capacity(MAX_TRACKS),
            ended: Vec::with_capacity(MAX_TRACKS),
            coast_starts: Vec::with_capacity(MAX_TRACKS),
            base_db: f32::NEG_INFINITY,
            ref_db: f32::NEG_INFINITY,
        };
        t.reset(48_000.0, 2048);
        t
    }

    /// Kills all tracks and restarts IDs at 0. Never allocates.
    pub fn reset(&mut self, sample_rate: f32, fft_size: usize) {
        debug_assert!(fft_size / 2 + 1 <= MAX_NUM_BINS);
        self.sample_rate = sample_rate;
        self.fft_size = fft_size;
        self.hop = fft_size / OVERLAP;
        self.have_prev = false;
        self.next_id = 0;
        self.prev_bins.fill(Complex::new(0.0, 0.0));
        self.tracks.clear();
        self.out.clear();
        self.ended.clear();
        self.coast_starts.clear();
        self.base_db = f32::NEG_INFINITY;
        self.ref_db = f32::NEG_INFINITY;
    }

    /// The partials produced by the last `process_hop`, sorted by frequency.
    pub fn partials(&self) -> &[Partial] {
        &self.out
    }

    /// Tracks that entered `Dying` in the last `process_hop`, with the cause. Cleared at the
    /// start of every hop; preallocated, so reading it never allocates.
    pub fn ended(&self) -> &[(u32, EndReason)] {
        &self.ended
    }

    /// Tracks that lost their peak in the last `process_hop` (first unmatched hop, i.e. the
    /// hop they entered `Coasting`), with the cause. Cleared every hop; preallocated.
    pub fn coast_starts(&self) -> &[(u32, CoastCause)] {
        &self.coast_starts
    }

    /// This hop's base threshold `T` in dB (peak detection runs at `T − death_margin`). Under
    /// `Pruning::Masking` it is the absolute floor `floor_dbfs + death_margin_db`.
    pub fn base_threshold_db(&self) -> f32 {
        self.base_db
    }

    /// Process one STFT frame (`fft_size/2 + 1` bins, periodic Hann window).
    /// Returns the live partials sorted by frequency. Never allocates.
    pub fn process_hop(&mut self, bins: &[Complex<f32>], cfg: &TrackerConfig) -> &[Partial] {
        self.ended.clear();
        self.coast_starts.clear();
        let n = self.fft_size;
        let nb = n / 2 + 1;
        debug_assert!(bins.len() >= nb);
        let sr = self.sample_rate;
        let bin_hz = sr / n as f32;
        let nyquist = 0.5 * sr;
        let dt = self.hop as f32 / sr;

        // ── 1. Amplitudes and peaks ────────────────────────────────────────
        let scale = 4.0 / n as f32;
        let mut max_amp = 0.0f32;
        for k in 0..nb {
            let m = bins[k].norm() * scale;
            self.mags[k] = m;
            max_amp = max_amp.max(m);
        }
        let max_db = if max_amp > 0.0 { 20.0 * max_amp.log10() } else { f32::NEG_INFINITY };
        // Threshold reference: instant rise, release-limited fall (`-inf` = unset, which any
        // frame maximum, silent ones included, overwrites). An infinite release gives `max_db`.
        let released = self.ref_db - cfg.ref_release_db_s.max(0.0) * dt;
        self.ref_db = if max_db >= self.ref_db { max_db } else { max_db.max(released) };
        // Base threshold T; the floor applies to the death threshold T − margin.
        // Masking replaces the relative rule by the absolute floor; SMR then judges the peaks.
        let masking = cfg.pruning == Pruning::Masking;
        let floor_base_db = cfg.floor_dbfs + cfg.death_margin_db;
        let base_db = if masking { floor_base_db } else { (self.ref_db + cfg.rel_threshold_db).max(floor_base_db) };
        self.base_db = base_db;
        let death_db = base_db - cfg.death_margin_db;
        let death_lin = db_to_lin(death_db);
        let birth_lin = db_to_lin(base_db + cfg.birth_margin_db);

        let n_peaks = detect_peaks(&self.mags[..nb], nb, death_db, MAX_PEAKS, &mut self.peaks);
        for i in 0..n_peaks {
            let k = self.peaks[i].k as usize;
            let (frac, amp) = parabolic_peak(&self.mags[..nb], k);
            self.meas[i] = PeakMeas { k, freq: frac * bin_hz, amp, claimed: false, no_birth: false, masked_out: false };
            self.order[i] = i as u32;
        }
        if masking {
            self.judge_masking(n_peaks);
        }
        let meas = &self.meas[..n_peaks];
        self.order[..n_peaks]
            .sort_unstable_by(|&a, &b| meas[b as usize].amp.total_cmp(&meas[a as usize].amp));

        // ── 2. Predict ─────────────────────────────────────────────────────
        for t in self.tracks.iter_mut() {
            t.prev_freq = t.freq;
            t.pred = t.kf.predict(dt);
            t.peak = NO_PEAK;
            t.slope_hist[t.age as usize % SLOPE_HOLD_HOPS] = t.kf.slope().abs();
        }

        // ── 3. Matching (greedy or Hungarian), loudest peak first ──────────
        for oi in 0..n_peaks {
            self.order_freq[oi] = self.meas[self.order[oi] as usize].freq;
        }
        let nt = self.tracks.len();
        for (ti, t) in self.tracks.iter().enumerate() {
            self.track_pred[ti] = t.pred;
            self.track_elig[ti] = t.state != PartialState::Dying;
            // Uncertainty term of the gate: gate_sigma · σ(predicted frequency), capped.
            self.track_gate[ti] = if cfg.gate_sigma > 0.0 {
                (cfg.gate_sigma * t.kf.freq_std()).min(MAX_SIGMA_GATE_REL * t.pred)
            } else {
                0.0
            };
        }
        match cfg.matcher {
            MatcherKind::Greedy => self.matcher.assign_gated(
                &self.order_freq[..n_peaks],
                &self.track_pred[..nt],
                &self.track_elig[..nt],
                cfg.gate_rel,
                &self.track_gate[..nt],
                &mut self.track_assign[..nt],
            ),
            MatcherKind::Hungarian => {
                for oi in 0..n_peaks {
                    let k = self.order[oi] as usize;
                    self.order_amp_db[oi] = amp_db(self.meas[k].amp);
                    self.peak_by_freq[k] = oi as u32;
                }
                for (ti, t) in self.tracks.iter().enumerate() {
                    self.track_amp_db[ti] = amp_db(t.amp);
                }
                self.hungarian.assign_gated(
                    &self.order_freq[..n_peaks],
                    &self.order_amp_db[..n_peaks],
                    &self.peak_by_freq[..n_peaks],
                    &self.track_pred[..nt],
                    &self.track_amp_db[..nt],
                    &self.track_elig[..nt],
                    cfg.gate_rel,
                    &self.track_gate[..nt],
                    &mut self.track_assign[..nt],
                );
            }
        }
        for (ti, t) in self.tracks.iter_mut().enumerate() {
            let oi = self.track_assign[ti];
            if oi != NO_PEAK {
                let pi = self.order[oi as usize];
                t.peak = pi;
                self.meas[pi as usize].claimed = true;
            }
        }

        // ── 4/5. Update matched, coast unmatched ───────────────────────────
        let full = cfg.fade_hops + 1;
        for (ti, t) in self.tracks.iter_mut().enumerate() {
            t.age = t.age.saturating_add(1);
            t.fade_lvl = t.fade_lvl.min(full); // fade_hops may change at runtime
            if t.state == PartialState::Dying {
                t.freq = t.pred.clamp(0.0, nyquist);
                t.state_hops += 1;
                t.fade_lvl = t.fade_lvl.saturating_sub(1);
                continue;
            }
            if t.peak != NO_PEAK {
                let pm = self.meas[t.peak as usize];
                // Ruling L: bins swept across one window by the max-held slope,
                // |slope|·(N/sr) Hz over the window / (sr/N) Hz per bin.
                let max_slope = t.slope_hist.iter().copied().fold(0.0f32, f32::max);
                let sweep_bins = max_slope * (n as f32 / sr) * (n as f32 / sr);
                let f_meas = if self.have_prev && sweep_bins <= MAX_IF_SWEEP_BINS {
                    // Ruling D: IF is midpoint-time; predict the midpoint, then
                    // shift the estimate to the current frame centre.
                    let f_mid_pred = 0.5 * (t.prev_freq + t.pred);
                    let f_mid = estimate_freq_bins(
                        Some(f_mid_pred), pm.k, &self.mags[..nb], &self.prev_bins[..nb],
                        &bins[..nb], n, self.hop, sr,
                    );
                    f_mid + t.kf.slope() * 0.5 * dt
                } else {
                    pm.freq
                };
                t.kf.update(f_meas.clamp(0.5 * bin_hz, nyquist), dt);
                t.freq = t.kf.freq().clamp(0.0, nyquist);
                if pm.amp < death_lin || pm.masked_out {
                    // Never louder than the previous hop while fading out.
                    t.amp = pm.amp.min(t.amp);
                    enter(t, PartialState::Dying);
                    t.fade_lvl = t.fade_lvl.saturating_sub(1);
                    self.ended.push((t.id, EndReason::Level));
                } else {
                    t.amp = pm.amp;
                    t.fade_lvl = (t.fade_lvl + 1).min(full);
                    // An interrupted fade-in resumes where it stopped.
                    let s = if t.fade_lvl < full { PartialState::Born } else { PartialState::Active };
                    if s != t.state {
                        enter(t, s);
                    }
                }
            } else {
                t.freq = t.pred.clamp(0.0, nyquist);
                t.amp *= COAST_DECAY;
                if t.state == PartialState::Coasting {
                    t.state_hops += 1;
                } else {
                    let gate = (cfg.gate_rel * t.pred).max(self.track_gate[ti]);
                    let cause = if gate_miss(&self.meas[..n_peaks], t.pred, gate, death_lin) {
                        CoastCause::GateMiss
                    } else {
                        CoastCause::NoPeak
                    };
                    self.coast_starts.push((t.id, cause));
                    enter(t, PartialState::Coasting);
                }
                // A prediction that left (0, Nyquist) cannot be matched again.
                let lost = !(t.pred > 0.0 && t.pred < nyquist);
                if t.state_hops > cfg.coast_hops || lost {
                    enter(t, PartialState::Dying);
                    t.fade_lvl = t.fade_lvl.saturating_sub(1);
                    let why = if lost { EndReason::Lost } else { EndReason::CoastExpired };
                    self.ended.push((t.id, why));
                }
            }
        }

        // ── 7a. Remove finished deaths ─────────────────────────────────────
        self.tracks.retain(|t| !(t.state == PartialState::Dying && t.fade_lvl == 0));

        // ── 6. Births, loudest first ───────────────────────────────────────
        for oi in 0..n_peaks {
            if self.tracks.len() >= MAX_TRACKS {
                break;
            }
            let pm = self.meas[self.order[oi] as usize];
            if pm.claimed || pm.amp < birth_lin || pm.no_birth {
                continue;
            }
            let f = if self.have_prev {
                estimate_freq_bins(
                    None, pm.k, &self.mags[..nb], &self.prev_bins[..nb], &bins[..nb],
                    n, self.hop, sr,
                )
            } else {
                pm.freq
            }
            .clamp(0.5 * bin_hz, nyquist);
            let state = if full == 1 { PartialState::Active } else { PartialState::Born };
            self.tracks.push(Track {
                id: self.next_id,
                kf: Kalman2::new(f),
                freq: f,
                prev_freq: f,
                pred: f,
                amp: pm.amp,
                age: 0,
                state,
                state_hops: 1,
                fade_lvl: 1,
                peak: NO_PEAK,
                slope_hist: [0.0; SLOPE_HOLD_HOPS],
            });
            self.next_id = self.next_id.wrapping_add(1);
        }

        // ── 7b/8. Output: fade gain, sort, Voronoi spans ───────────────────
        self.tracks.sort_unstable_by(|a, b| a.freq.total_cmp(&b.freq));
        self.out.clear();
        for t in self.tracks.iter() {
            let gain = t.fade_lvl as f32 / full as f32;
            self.out.push(Partial {
                id: t.id,
                freq_hz: t.freq,
                amp: t.amp * gain,
                slope_hz_s: t.kf.slope(),
                age: t.age,
                state: t.state,
                noisiness: 0.0,
                low_k: 0,
                high_k: 0,
            });
        }
        // Cell boundaries at the midpoints between neighbour centres (bins).
        // A partial whose cell holds no whole bin gets an empty span (low_k > high_k).
        let last = (nb - 1) as u32;
        let len = self.out.len();
        for i in 0..len {
            let c = self.out[i].freq_hz / bin_hz;
            self.out[i].low_k = if i == 0 {
                0
            } else {
                let mid = 0.5 * (self.out[i - 1].freq_hz / bin_hz + c);
                ((mid.floor() as u32) + 1).min(last)
            };
            self.out[i].high_k = if i + 1 == len {
                last
            } else {
                let mid = 0.5 * (c + self.out[i + 1].freq_hz / bin_hz);
                (mid.floor() as u32).min(last)
            };
        }

        // ── 9. Keep this frame for next hop's phase difference ────────────
        self.prev_bins[..nb].copy_from_slice(&bins[..nb]);
        self.have_prev = true;

        &self.out
    }
}

impl PartialTracker {
    /// Masking: sets `no_birth` / `masked_out` on `meas[..n_peaks]` from each peak's
    /// signal-to-mask ratio against all the other peaks. `meas` is in ascending frequency, hence
    /// ascending Bark. Compared in the power domain (no `log10` per peak): the masker powers
    /// are `amp²·10^(-offset/10)` and the mask `M` is their decayed sum, so SMR = 10·log10(amp² / M).
    fn judge_masking(&mut self, n_peaks: usize) {
        let off = 10.0f32.powf(-MASK_OFFSET_DB / 10.0);
        for i in 0..n_peaks {
            let m = &self.meas[i];
            self.mask_bark[i] = bark(m.freq);
            self.mask_src[i] = m.amp * m.amp * off;
        }
        mask_power(&self.mask_bark[..n_peaks], &self.mask_src[..n_peaks], &mut self.mask_pow[..n_peaks]);
        // amp² <= M·10^(birth/10) cannot be born; amp² < M·10^(death/10) dies. M = 0 (no other
        // peak, or none within the decay) passes both: amp² > 0 for every detected peak.
        let birth = 10.0f32.powf(SMR_BIRTH_DB / 10.0);
        let death = 10.0f32.powf(SMR_DEATH_DB / 10.0);
        for i in 0..n_peaks {
            let a2 = self.meas[i].amp * self.meas[i].amp;
            let mask = self.mask_pow[i];
            self.meas[i].no_birth = a2 <= mask * birth;
            self.meas[i].masked_out = a2 < mask * death;
        }
    }
}

/// True when some detected peak (claimed or not) at or above `death_lin` lies outside the
/// gate (`|f − pred| > gate`) but within three times it. Peaks are in ascending frequency
/// (one per ≥ 3 bins), so a binary search bounds the scan: O(log P + peaks in the window).
fn gate_miss(peaks: &[PeakMeas], pred: f32, gate: f32, death_lin: f32) -> bool {
    if !(pred.is_finite() && gate >= 0.0) {
        return false;
    }
    let lo = pred - 3.0 * gate;
    let start = peaks.partition_point(|m| m.freq < lo);
    for m in &peaks[start..] {
        let d = (m.freq - pred).abs();
        if m.freq > pred + 3.0 * gate {
            break;
        }
        if d > gate && d <= 3.0 * gate && m.amp >= death_lin {
            return true;
        }
    }
    false
}

fn enter(t: &mut Track, s: PartialState) {
    t.state = s;
    t.state_hops = 1;
}

/// Linear amplitude to dB, guarded against zero.
fn amp_db(a: f32) -> f32 {
    20.0 * a.max(1e-12).log10()
}

fn db_to_lin(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}
