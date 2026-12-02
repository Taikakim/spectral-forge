# Partial Tracker — Stage 1 Implementation Plan

> **Status:** Stage 1 IMPLEMENTED (2026-11-24) — awaiting Kim's review of the overlay on real material; stages 2–3 not started (outlines only, no detailed plan yet). Task 9 benchmark: after the 2026-12-01 matcher/phase speed-up the budget was restated as ≤ 0.5 % of a core per channel (Kim, 2026-12-02) and passes, see spec §8.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A causal partial tracker (simple greedy matcher) running lazily on the dry pipeline input and the sidechain, exposed as `ctx.partials` / `ctx.sc_partials`, with a live overlay (markers + trail, ID/Pitch hue) and live dev tuning.

**Architecture:** A self-contained `dsp::partial_tracker` module (types, Kalman, frequency estimate, tracker, bank) that `Pipeline` drives per hop behind a lazy gate. Tracks reach the GUI through a lock-free SPSC ring; tuning reaches the audio thread through atomics read once per block. The overlay is a non-interactive painter over the bottom of `curve_rect`.

**Tech Stack:** Rust, nih-plug, egui (nih_plug_egui), realfft, triple_buffer, new dep `rtrb = "0.3"`.

**Spec:** `docs/superpowers/specs/2026-11-22-partial-tracker-design.md` (read it and `ideas/next-gen-modules/research/12-digest-2026-11.md` first).

## Global Constraints
- No allocation, locking or I/O on the audio thread (`assert_process_allocs`). All tracker buffers sized at construction for `MAX_NUM_BINS` / 256 tracks.
- Zero lookahead, zero added latency. No zombie back-fill.
- No velocity clamp in bins/hop. Gate is relative: |Δf|/f̂ ≤ `gate_rel` (default 0.03).
- Capacity: ≤ 256 tracks per tracker (`MAX_TRACKS = 256`).
- `ctx.peaks` / `detect_peaks` behaviour must not change. The tracker uses its own peak buffer.
- Defaults: threshold 60 dB below the frame's loudest peak, absolute floor −100 dBFS, birth = threshold + 2 dB, death = threshold − 4 dB, fade 2 hops, coast 2 hops.
- Amplitude scale: `amp = |X| · 4 / N` (periodic Hann, Σw = N/2), so a full-scale sine reads 1.0 (0 dBFS) after parabolic peak correction.
- Pitch reference A4 = 440 Hz. Pitch-class hue: `360° · ((1200·log2(f / C)) mod 1200) / 1200`, C = 440·2^(−9/12) Hz.
- Track-ID hue: `((id · 0.618034) mod 1) · 360°`.
- All colours and sizes in `src/editor/theme.rs`. The overlay follows the UI spec addendum (Task 6). **No overlay code before Kim approves it.**
- Tunables are dev controls, not automatable plugin params.
- Commit only after Kim has OK'd running the plan. Each commit ends with the session's Co-Authored-By / Claude-Session lines.

## Review Focus
1. **Editor closed while the overlay was on.** The tracker must stop within ~250 ms, and the full ring must never block. → heartbeat test in Task 5.
2. **FFT size or sample rate changes while the overlay is open.** Trackers reset, and the GUI trail clears instead of drawing old tracks on a new axis. → Task 3 bank-reset test + Task 8 trail-clear test.
3. **Sidechain disconnected or silent.** `sc_partials` is empty, with no stale coasting tracks. → Task 4 test.
4. **96 kHz and 192 kHz.** Gates in Hz/relative behave the same as at 48 kHz. → Task 2 runs the stationary and chirp tests at 96 kHz too.
5. **Peaks near DC, near Nyquist, or below 20 Hz.** No panic or NaN, and markers off the display range are not drawn. → Task 2 edge test + Task 8 mapping test.

---

### Task 1: Types, Kalman and frequency estimate

**Files:**
- Create: `src/dsp/partial_tracker/mod.rs`, `src/dsp/partial_tracker/types.rs`, `src/dsp/partial_tracker/kalman.rs`, `src/dsp/partial_tracker/freq_est.rs`
- Modify: `src/dsp/mod.rs` (add `pub mod partial_tracker;`), `tests/common/mod.rs` (add STFT frame helper)
- Test: `tests/partial_tracker.rs`

**Interfaces:**
- Produces (`types.rs`, re-exported from `mod.rs`):
  ```rust
  pub const MAX_TRACKS: usize = 256;
  #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum PartialState { Born, Active, Coasting, Dying }
  #[derive(Clone, Copy, Debug)] pub struct Partial { pub id: u32, pub freq_hz: f32, pub amp: f32, pub slope_hz_s: f32,
      pub age: u32, pub state: PartialState, pub noisiness: f32, pub low_k: u32, pub high_k: u32 }
  #[derive(Clone, Copy, Debug)] pub struct TrackerConfig { pub rel_threshold_db: f32 /* -60 */, pub floor_dbfs: f32 /* -100 */,
      pub birth_margin_db: f32 /* 2 */, pub death_margin_db: f32 /* 4 */, pub gate_rel: f32 /* 0.03 */,
      pub coast_hops: u32 /* 2 */, pub fade_hops: u32 /* 2 */ }
  impl Default for TrackerConfig
  ```
- Produces (`kalman.rs`): `pub struct Kalman2 { f: f32, fdot: f32, p: [[f32;2];2] }` with `new(f_hz) -> Self`, `predict(&mut self, dt_s: f32) -> f32` (returns predicted Hz), `update(&mut self, meas_hz: f32, dt_s: f32)`, `freq() -> f32`, `slope() -> f32`. Process noise ∝ f² (constant chosen by the builder, documented).
- Produces (`freq_est.rs`):
  - `pub fn parabolic_peak(mags: &[f32], k: usize) -> (f32 /*frac bin*/, f32 /*corrected linear mag*/)` (log-magnitude parabola).
  - `pub fn bin_if_hz(prev_phase: f32, curr_phase: f32, k: usize, fft_size: usize, hop: usize, sr: f32) -> f32`.
  - `pub fn estimate_freq(predicted_hz: Option<f32>, peak_k: usize, mags: &[f32], prev_phase: &[f32], curr_phase: &[f32], fft_size: usize, hop: usize, sr: f32) -> f32`. Uses IF at the bin nearest `predicted_hz` (else at `peak_k`). Falls back to the parabolic estimate when the IF and the parabolic position differ by > 0.75 bins.
- Produces (`tests/common/mod.rs`): `pub fn stft_frames(signal: &[f32], fft_size: usize) -> Vec<Vec<Complex<f32>>>` (periodic Hann, hop N/4, realfft).

- [ ] **Step 1: Write failing tests** in `tests/partial_tracker.rs`:
  - `parabolic_recovers_off_bin_sine`: amplitude-0.5 sine centred at bin 100.3, N=2048, 48 kHz. Fractional bin within 0.05 bins, `amp` (scale `|X|·4/N`) = 0.5 ± 0.5 dB.
  - `estimate_freq_stationary_cents` for N ∈ {512, 2048, 8192} at 48 k and 96 k, f = 440 Hz and 3 kHz: error < 2 cents from hop 2 on.
  - `estimate_freq_uses_prediction_on_fast_chirp`: 2 oct/s chirp at N=4096. With the true previous frequency as the prediction, error < 10 cents. With `None`, larger or equal.
  - `kalman_tracks_linear_glide`: feeding the exact frequencies of a 100 Hz/s glide makes `predict` within 0.5 Hz after 5 updates, and `slope()` within 10 %.
- [ ] **Step 2:** `cargo test --test partial_tracker` → FAIL (unresolved module).
- [ ] **Step 3:** Implement the signatures above.
- [ ] **Step 4:** `cargo test --test partial_tracker` → PASS.
- [ ] **Step 5:** Commit `feat(partials): tracker types, Kalman and sub-bin frequency estimate`.

### Task 2: Tracker core with greedy matcher

**Files:**
- Create: `src/dsp/partial_tracker/tracker.rs`
- Test: `tests/partial_tracker.rs`, `tests/partial_tracker_alloc.rs` (own `#[global_allocator]` that counts allocations)

**Interfaces:**
- Consumes: Task 1 types, `Kalman2`, `estimate_freq`, `parabolic_peak`, `crate::dsp::plpv::detect_peaks` (into the tracker's own buffer).
- Produces:
  ```rust
  pub struct PartialTracker { /* prev_phase: Vec<f32> (MAX_NUM_BINS), peaks, tracks, scratch — all preallocated */ }
  impl PartialTracker {
      pub fn new() -> Self;                                   // allocates; call off the audio thread
      pub fn reset(&mut self, sample_rate: f32, fft_size: usize); // no alloc; kills all tracks; ids restart at 0
      pub fn process_hop(&mut self, bins: &[Complex<f32>], cfg: &TrackerConfig) -> &[Partial]; // sorted by freq
      pub fn partials(&self) -> &[Partial];
  }
  ```
- Behaviour, in order per hop:
  1. Magnitudes, then `detect_peaks` with `threshold_db = max(peak_max_db + rel_threshold_db − death_margin_db, floor_dbfs)` in the amp scale.
  2. Predict every live track.
  3. Peaks in descending amplitude: each claims the nearest unclaimed track whose |f_peak − f̂|/f̂ ≤ `gate_rel`.
  4. Matched tracks: `update` with `estimate_freq(Some(f̂), …)`. A matched track below the death threshold becomes Dying.
  5. Unmatched tracks become Coasting on the prediction with amp × 0.5 per hop for `coast_hops`, then Dying.
  6. Unmatched peaks above the birth threshold are Born while there is capacity, loudest first.
  7. Born → Active after `fade_hops`. Dying fades out over `fade_hops`, then is removed. Output `amp` includes the fade ramp.
  8. Sort by frequency and set `low_k`/`high_k` to the Voronoi midpoints between neighbours (bins).
  9. Roll prev_phase.

  IDs are monotonic `u32` per tracker.

- [ ] **Step 1: Write failing tests** (signal helpers live in the test file; "swap" = a ground-truth component's nearest track changes ID after a 3-hop settle):
  - `crossing_chirp_no_swaps`: 220 Hz stack (h1–8, equal amp) plus a sine gliding 300→2000 Hz over 3 s, at N ∈ {512, 2048, 8192}, 48 k and 96 k. 0 swaps on the stack components.
  - `vibrato_continuity`: f0 220 Hz, 10 harmonics with 1/h amplitude, 6 Hz ±50 c, 3 s, at N ∈ {2048, 4096}. Each of h6–h10 keeps one ID for ≥ 95 % of hops. N=8192 is run, and its result printed, but not asserted.
  - `noise_chatter_bounded`: white noise at −20 dBFS plus a 1 kHz sine at 0 dBFS, 2 s, N=2048. Tracks never exceed 256. Short tracks (life < 5 hops) per second ≤ 200 (starting bound; print the measured value, then tighten to measured × 1.5 and record it in the test).
  - `silence_yields_no_tracks`: zeros → 0 partials. A sine then silence → all tracks gone within `coast_hops + fade_hops + 1` hops.
  - `edge_bins_are_safe`: sines at bin 2, at bin num_bins−3 and at 15 Hz. No panic, all fields finite.
  - `fade_ramps`: a new sine is Born with amp rising over `fade_hops`, then Active.
  - `capacity_holds`: 400 equal-amplitude sines → exactly 256 tracks, no panic.
  - `tests/partial_tracker_alloc.rs::process_hop_does_not_allocate`: after `new` + `reset`, 200 hops of the noise signal → allocation count 0.
- [ ] **Step 2:** `cargo test --test partial_tracker --test partial_tracker_alloc` → FAIL.
- [ ] **Step 3:** Implement `tracker.rs`.
- [ ] **Step 4:** Same command → PASS. Record the measured chatter rate in the test.
- [ ] **Step 5:** Commit `feat(partials): causal tracker with greedy matcher, coasting and hysteresis`.

### Task 3: Main-pipeline integration (`needs_partials`, `ctx.partials`, bank)

**Files:**
- Create: `src/dsp/partial_tracker/bank.rs`
- Modify: `src/dsp/modules/mod.rs` (add `needs_partials: bool` to `ModuleSpec` and set it `false` in every static spec; add `pub partials: Option<&'block [Partial]>` and `pub sc_partials: Option<&'block [Partial]>` to `ModuleContext`, both `None` in `ModuleContext::new`), `src/dsp/pipeline.rs` (own a `PartialTrackerBank`; compute the gate next to `any_needs_groups` ~line 1083; run per channel after the IF block ~line 1275 and set `hop_ctx.partials`; call `bank.reset` from `Pipeline::reset` and on FFT-size change)
- Test: `tests/partial_tracker.rs`, `tests/module_spec_consistency.rs` (existing, must still pass)

**Interfaces:**
- Produces:
  ```rust
  pub fn partials_gate(slot_types: &[ModuleType; 9], overlay_active: bool) -> bool;
  pub struct PartialTrackerBank { /* main: [PartialTracker; 2], sc: [PartialTracker; 2], was_active_main: bool, was_active_sc: bool */ }
  impl PartialTrackerBank {
      pub fn new() -> Self;
      pub fn reset(&mut self, sample_rate: f32, fft_size: usize);
      /// Call once per block before any hop. A rising edge (false→true) resets the affected trackers.
      pub fn begin_block(&mut self, main_active: bool, sc_active: bool);
      pub fn process_main(&mut self, ch: usize, bins: &[Complex<f32>], cfg: &TrackerConfig) -> &[Partial];
      pub fn main_partials(&self, ch: usize) -> &[Partial];
  }
  ```
  The overlay flag comes from Task 5. Until then the pipeline passes `false`.

- [ ] **Step 1: Write failing tests:**
  - `gate_off_when_no_slot_needs_and_overlay_hidden` / `gate_on_with_overlay` (pure `partials_gate`).
  - `bank_rising_edge_resets`: run a sine through, deactivate for 10 blocks, reactivate → the first hop has no Coasting tracks and the IDs restart.
  - `bank_reset_on_fft_change`: `reset(48000, 4096)` after tracking at 2048 → empty, and the next hops track correctly at 4096.
  - Extend the existing ctx-probe pattern (`tests/instantaneous_freq_pipeline.rs` style): with `ctx.partials = Some(&[p])`, a probe module reads `p.id`. With `None`, it reads the sentinel.
- [ ] **Step 2:** `cargo test --test partial_tracker --test module_spec_consistency` → FAIL.
- [ ] **Step 3:** Implement the bank and gate, and wire them into `Pipeline` (keep the rebinding-locals pattern for the closure).
- [ ] **Step 4:** `cargo test` (whole suite) → PASS except the 11 known `calibration_roundtrip` probe failures (unchanged count).
- [ ] **Step 5:** Commit `feat(partials): lazy pipeline stage and ctx.partials`.

### Task 4: Sidechain trackers and `ctx.sc_partials`

**Files:**
- Create: `src/dsp/partial_tracker/sc_ring.rs`
- Modify: `src/dsp/partial_tracker/bank.rs`, `src/dsp/pipeline.rs` (sidechain closure ~line 583: after the FFT for each channel, if `sc_active` is gated on, call `bank.process_sc(channel, &sc_complex_bufs[channel], cfg)` and push the frame. In the main hop loop, set `hop_ctx.sc_partials = Some(bank.sc_frame(hop_index_in_block, ch))`.)
- Test: `tests/partial_tracker.rs`

**Interfaces:**
- Produces:
  ```rust
  pub struct ScPartialRing { /* frames: Vec<[Partial; MAX_TRACKS]> + counts, capacity = max hops per block (preallocate for max block 8192 / min hop 128 = 64, per channel) */ }
  impl ScPartialRing { pub fn clear(&mut self); pub fn push(&mut self, ch: usize, p: &[Partial]); pub fn frame(&self, i: usize, ch: usize) -> &[Partial]; pub fn len(&self) -> usize; }
  // bank additions
  pub fn process_sc(&mut self, ch: usize, bins: &[Complex<f32>], cfg: &TrackerConfig); // tracks + pushes into ring
  pub fn sc_frame(&self, hop_in_block: usize, ch: usize) -> &[Partial]; // clamps i to len-1; empty if len == 0
  ```
- `pub enum ScTrackMode { Mono, Stereo }` (default `Mono`), field `sc_mode` added to `TrackerConfig`. **Mono:** after both sidechain channels are FFT'd (the `channel == 1` branch), track the complex mid `(L+R)·FRAC_1_SQRT_2` into a scratch buffer with tracker 0 and push it as both ch 0 and ch 1 frames (`sc_frame(i, 0)` and `sc_frame(i, 1)` return the same slice). **Stereo:** `sc_partials` for pipeline channel `ch` = sidechain channel `ch` (0 = L, 1 = R) in every stereo mode. Switching mode resets the sidechain trackers. The ring is cleared at block start. Main hop *i* reads frame *i*. A `debug_assert!` in the pipeline checks that the main hop count equals `ring.len()` when sidechain tracking ran (both STFTs use latency 0 and the same N).

- [ ] **Step 1: Write failing tests:**
  - `sc_ring_frames_in_order`: push 4 distinct frames and read them back by index. Clamping past the end returns the last frame. Empty returns `&[]`.
  - `sc_tracking_matches_main_on_same_signal`: the same sine stack fed to `process_main(0)` and `process_sc(0)` → identical ids/freqs per hop.
  - `sc_mono_feeds_both_channels`: L = 440 Hz sine, R = 660 Hz sine, Mono → frames for ch 0 and ch 1 are identical and contain both partials; Stereo → ch 0 has only ~440, ch 1 only ~660.
  - `sc_mode_switch_resets`: switching Mono→Stereo mid-signal → first frame after has no Coasting tracks, IDs restart.
  - `sc_silent_or_absent_is_empty`: the sidechain goes silent → `sc_frame` empty within `coast_hops + fade_hops + 1` hops. With no aux, `sc_frame` is empty.
- [ ] **Step 2:** `cargo test --test partial_tracker` → FAIL.
- [ ] **Step 3:** Implement and wire.
- [ ] **Step 4:** `cargo test` → PASS (same known failures only).
- [ ] **Step 5:** Commit `feat(partials): sidechain trackers and ctx.sc_partials`.

### Task 5: GUI transport, overlay heartbeat and live dev config

**Files:**
- Modify: `Cargo.toml` (`rtrb = "0.3"`), `src/bridge.rs`, `src/dsp/pipeline.rs`, `src/dsp/partial_tracker/mod.rs`
- Create: `src/dsp/partial_tracker/overlay_msg.rs`
- Test: `tests/partial_tracker.rs`

**Interfaces:**
- Produces (`overlay_msg.rs`):
  ```rust
  #[derive(Clone, Copy)] pub struct CompactPartial { pub id: u32, pub freq_hz: f32, pub amp_db: f32, pub state: PartialState }
  #[derive(Clone, Copy)] pub struct OverlayFrame { pub hop: u64, pub sample_rate: f32, pub fft_size: u32, pub count: u16, pub tracks: [CompactPartial; MAX_TRACKS] }
  pub fn fill_overlay_frame(out: &mut OverlayFrame, hop: u64, sr: f32, fft_size: u32, p: &[Partial]);
  #[repr(u8)] pub enum OverlaySource { Main0 = 0, Main1 = 1, ScL = 2, ScR = 3 }
  ```
- Produces (`SharedState` fields):
  - `overlay_tx: rtrb::Producer<OverlayFrame>` (audio) / `overlay_rx: Arc<Mutex<rtrb::Consumer<OverlayFrame>>>` (GUI). Capacity 512 frames.
  - `overlay_heartbeat: Arc<AtomicU64>`. The GUI increments it every frame it paints the overlay.
  - `overlay_source: Arc<AtomicU8>`; `tracker_sc_mode: Arc<AtomicU8>` (0 = Mono, 1 = Stereo; read into `TrackerConfig.sc_mode`).
  - `tracker_rel_threshold_db`, `tracker_gate_rel`: `Arc<AtomicF32>`. `tracker_coast_hops`: `Arc<AtomicU32>`.
- Audio side, per block:
  - Build `TrackerConfig` from the atomics, clamped: threshold −100…−20, gate 0.005…0.1, coast 0…8.
  - `overlay_active` = the heartbeat changed within the last 250 ms of blocks (the pipeline keeps the last value and a sample counter).
  - Push one frame per hop for the selected source only, with `push` failing silently when full (never block).
  - The pipeline holds one preallocated `OverlayFrame` scratch.

- [ ] **Step 1: Write failing tests:**
  - `fill_overlay_frame_converts_db`: amp 1.0 → 0 dB, amp 0.5 → −6.02 dB ± 0.01, count = len.
  - `overlay_heartbeat_times_out`: a pure helper `fn overlay_alive(last_seen: u64, now: u64, samples_since_change: u64, sr: f32) -> bool` is false after 0.25 s of samples with no change.
  - `ring_full_does_not_block`: push 600 frames into a 512-capacity ring → returns, 512 readable.
  - `config_from_atomics_clamps`: out-of-range atomics yield clamped `TrackerConfig`.
- [ ] **Step 2:** `cargo test --test partial_tracker` → FAIL.
- [ ] **Step 3:** Implement and wire. The allocation test from Task 2 keeps passing; the overlay frame push copies into the ring without allocating.
- [ ] **Step 4:** `cargo test` → PASS (known failures only). `cargo build --release` succeeds.
- [ ] **Step 5:** Commit `feat(partials): overlay transport, heartbeat and live tracker config`.

### Task 6: UI spec addendum — STOP for Kim's approval

**Files:**
- Modify: `docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md` (new section "Partial overlay")

Content to write:
- **Markers:** outline circles, radius from `theme.rs`. x uses the same log mapping as `bin_x` with fractional frequency. y uses the display's dB scale. Not drawn below 20 Hz, above the axis maximum (Nyquist, ≥ 20 001 Hz), or below the display's dB floor.
- **Trail strip:** over the bottom of `curve_rect`, height `theme::PARTIAL_TRAIL_FRAC` (proposal 0.22 of the rect), span 2.5 s, newest at the top. Thin unfilled polylines (1.0 px), dashed for Coasting, alpha ramp for Born/Dying.
- **Colour:** OKLCH; lightness/chroma from amp_db, darkened and semi-transparent (proposal alpha 0.55). The hue modes are as in Global Constraints.
- **Markers show their own source,** not the peak-held spectrum line; they can sit below it.
- **Hover:** marker hover only when no node/curve hit target is under the cursor. Text `"{freq:.1} Hz · {note}{oct} {cents:+} c · {amp:.1} dBFS · id {id} · {state}"`. Goes through `paint_hover_text`, extended with a pre-formatted text variant.
- **Controls:** a compact row at the top-right inside `curve_rect`:
  - overlay toggle;
  - when on: hue [ID | Pitch], source [Ch 1 | Ch 2 | SC (Mono) or SC L | SC R (Stereo)], and a "Tune" disclosure with threshold, gate and coast sliders plus SC mode [Mono | Stereo].

  In M/S mode the channel labels read M/S.
- [ ] **Step 1:** Write the section.
- [ ] **Step 2:** Show Kim and **wait for approval**. Apply changes. Do not start Task 7 before approval.
- [ ] **Step 3:** Commit `docs(ui-spec): partial overlay addendum`.

### Task 7: Overlay colour maths

**Files:**
- Create: `src/editor/partial_colors.rs`
- Modify: `src/editor/mod.rs`, `src/editor/theme.rs` (OKLCH ramp constants, alpha, marker radius, trail fraction, line width)
- Test: `tests/partial_overlay.rs`

**Interfaces:**
- Produces:
  - `pub fn oklch_to_color32(l: f32, c: f32, h_deg: f32, alpha: f32) -> Color32` (OKLab→linear sRGB→gamma, gamut-clipped). Port from Latent Forge's ramp idea (`SAO/latent-forge/src/lib/chroma/consonanceColor.ts`); the maths is the standard OKLab matrix.
  - `pub fn track_id_hue(id: u32) -> f32`
  - `pub fn pitch_class_hue(freq_hz: f32) -> f32`
  - `pub fn partial_color(amp_db: f32, hue_deg: f32, state_alpha: f32) -> Color32`
  - `pub enum HueMode { TrackId, PitchClass }`
- [ ] **Step 1: Write failing tests:**
  - `oklch_red`: (0.628, 0.2577, 29.23) → within ±2 of (255, 0, 0).
  - `oklch_white`: (1, 0, any) → (255, 255, 255).
  - `pitch_hue_a440`: 440 Hz → 270° ± 0.1. `pitch_hue_c`: 261.626 Hz → 0° (mod 360) ± 0.1. A quarter-tone above A → 285°.
  - `id_hue_golden`: ids 0, 1, 2 → 0°, 222.49°, 84.98° (± 0.01).
  - `louder_is_brighter_on_dark_panel`: the `partial_color` lightness for −10 dB > −50 dB.
- [ ] **Step 2:** `cargo test --test partial_overlay` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat(editor): OKLCH partial colours, ID and pitch-class hue`.

### Task 8: Overlay rendering, trail history, controls, hover, persistence

**Files:**
- Create: `src/editor/partial_overlay.rs`
- Modify: `src/editor_ui.rs` (drain `overlay_rx` each frame, bump the heartbeat while enabled, paint after the spectrum and before nodes, draw the controls row, marker hover per the addendum), `src/editor/curve.rs` (`paint_hover_text` text variant), `src/params.rs` (persisted `partials_overlay: Arc<Mutex<PartialsOverlaySettings>>`, key `"partials_overlay"`, in both `persist_out!` and `persist_in!`)
- Test: `tests/partial_overlay.rs`, `tests/persist_roundtrip.rs`

**Interfaces:**
- Consumes: Task 5 `OverlayFrame`/`OverlaySource`/`SharedState` fields; Task 7 colours.
- Produces:
  ```rust
  #[derive(Clone, Copy, Serialize, Deserialize, Default)]
  pub struct PartialsOverlaySettings { pub enabled: bool, pub hue_mode: u8, pub source: u8, pub rel_threshold_db: f32, pub gate_rel: f32, pub coast_hops: u32, pub sc_mode: u8 }
  pub struct TrailHistory { /* GUI-side ring of OverlayFrame, preallocated for span at the smallest hop */ }
  impl TrailHistory { pub fn push(&mut self, f: &OverlayFrame); pub fn clear(&mut self); pub fn frames_within(&self, span_s: f32) -> impl Iterator<Item=&OverlayFrame>; }
  pub fn freq_to_x(freq_hz: f32, rect: Rect, axis_max_hz: f32) -> Option<f32>; // None below 20 Hz or above axis_max_hz = max(nyquist, 20 001)
  pub fn format_partial_hover(p: &CompactPartial) -> String;
  pub fn hit_test_marker(cursor: Pos2, markers: &[(Pos2, CompactPartial)], radius: f32) -> Option<CompactPartial>;
  pub fn paint_partial_overlay(painter: &Painter, rect: Rect, trail: &TrailHistory, latest: Option<&OverlayFrame>, settings: &PartialsOverlaySettings, db_min: f32, db_max: f32);
  ```
  `PartialsOverlaySettings` defaults: `enabled=false`, threshold −60, gate 0.03, coast 2. The GUI writes the tune values to the Task 5 atomics on change and on editor open.
- [ ] **Step 1: Write failing tests:**
  - `trail_clears_on_fft_or_sr_change`: push frames at 2048, then one at 4096 → only the new frame remains.
  - `trail_span_prunes`: frames older than 2.5 s are excluded.
  - `freq_to_x_bounds` (axis_max 24 kHz): 10 Hz → None, 25 kHz → None, 22 kHz → Some (past 20 kHz at 48 kHz), 1 kHz → `x` matching `bin_x` for the same frequency within 0.5 px.
  - `hover_text_format`: `{id 17, 440.0, -12.0, Active}` → `"440.0 Hz · A4 +0 c · -12.0 dBFS · id 17 · active"` (ASCII minus, per UI spec §10.4).
  - `hit_test_picks_nearest`.
  - In `persist_roundtrip.rs`: `PartialsOverlaySettings` survives save/load, and its default is off.
- [ ] **Step 2:** `cargo test --test partial_overlay --test persist_roundtrip` → FAIL.
- [ ] **Step 3:** Implement and wire.
- [ ] **Step 4:** `cargo test` → PASS (known failures only).
- [ ] **Step 5: Manual check in Bitwig.** Build per `reference_dev_install` (`--features dev-build`, install to `~/.clap/spectral/dev/`). Check, and report what was seen:
  - overlay off → no CPU change;
  - toggling the overlay doesn't move nodes;
  - node drag works over the trail;
  - both hue modes;
  - sidechain source;
  - closing the editor stops tracking.
- [ ] **Step 6:** Commit `feat(editor): live partial overlay with ID/pitch hue and dev tuning`.

### Task 9: Benchmark, STATUS, and the stage-1 stop

**Files:**
- Create: `tests/partial_tracker_bench.rs` (`#[ignore]`)
- Modify: `docs/superpowers/STATUS.md` (spec + plan entries), the spec banner ("Stage 1 IMPLEMENTED")

- [ ] **Step 1:** Bench `p99_hop_time`: the noise+tone signal, plus a 256-sine signal, at N ∈ {512, 2048, 8192}, 10 k hops each. Print p50/p99 µs per channel-hop.
- [ ] **Step 2:** `cargo test --release --test partial_tracker_bench -- --ignored --nocapture`. p99 at 256 tracks ≤ 40 µs on Kim's machine. If over: report the numbers and stop, don't optimise speculatively. Record the measured values in the spec §8.
- [ ] **Step 3:** Update STATUS.md and the spec banner.
- [ ] **Step 4:** Commit `docs(partials): stage 1 benchmark and status`.
- [ ] **Step 5: STOP.** Kim judges the overlay on real material. Stage 2 gets its own detailed plan from what is seen.

---

## Stage 2 outline (detailed plan after stage 1 review)

**Carry-overs from the stage-1 reviews (2026-12-02), to fold into the stage-2 plan:**
- Seed the saved Tune values (`partials_overlay`) into the SharedState tracker atomics in `initialize()` — today they only reach the audio thread once the editor opens. Must land before any `needs_partials` module ships.
- Split a `needs_sc_partials` ModuleSpec flag from `needs_partials` once a consumer of `ctx.sc_partials` exists (the sidechain gate uses `needs_partials` as a proxy).
- Add a `Pipeline::process`-level test harness: gate, `sc_hop_idx` alignment, overlay hop stamps.
- Births ignore the in-window-sweep guard (Ruling L); `max_db` is the loudest bin, not the loudest peak (~1 dB threshold bias).
- The shared reset epoch also gaps the main-source trail on sidechain edges (harmless, at most a restarted run).
- UI spec §10.2: a stereo-mode change now clears the trail (treated as a source change); write it into the spec when §10 is next revised.
- `matcher_hungarian.rs`: Neri & Depalle (DAFx 2018) causal assignment.
  - Dummy birth/death costs and midpoint continuity cost.
  - Per connected component of the gate graph.
  - Components above a cap fall back to the greedy matcher (Task 2 code, behind a `Matcher` enum).
- `masking.rs`: Bark SMR pruning before graph construction. Slopes +25…27 / −10 dB/Bark, masker offset −10 dB, SMR hysteresis +2 / −4 dB with the existing fade.
- A/B switches (matcher, pruning) in the overlay's Tune row, through the Task 5 atomics.
- Re-run the Task 2 battery for both matchers, and the Task 9 bench.

## Stage 3 outline
- Per-track noisiness 0..1. For example, IF variance over the track's last hops, combined with how far the peak's shape is from the Hann main lobe. The estimator is documented in code.
- Overlay desaturation, plus a test that noise-band tracks score higher than tone tracks.
