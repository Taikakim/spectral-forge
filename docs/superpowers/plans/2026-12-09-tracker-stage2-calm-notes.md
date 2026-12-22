# Tracker stage 2: Calm, continuity, notes — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Status:** IMPLEMENTED 2026-12-09 (Kim: "implement with agents"). Task 5 (re-join) was skipped on measurement; the design §4.1 acceptance targets were not met (see the design's "Acceptance" table), so defaults stay Greedy + Threshold. Where this plan and the code differ, the code and the design's "As built" notes win.

**Goal:** Make the partial overlay readable (one adaptive Calm knob), cut tracker churn (measured
causes, Hungarian matcher, masking pruning), and add a note layer (harmonic series linked into
notes) with a Notes view.

**Architecture:**
- **Calm:** GUI-only, a per-id adaptive filter replacing `MarkerSmoother`.
- **Continuity:** changes inside `dsp::partial_tracker`, each behind a `TrackerConfig` switch for
  live A/B testing.
- **Notes:** a new `dsp::note_tracker` module fed by the tracker's `Partial`s, gated like partials,
  published as `ctx.notes` / `ctx.sc_notes`, and sent to the editor through the existing overlay
  ring.

**Tech Stack:** Rust, nih-plug (CLAP), egui, rtrb, `assert_no_alloc` tests.

**Spec:** `docs/superpowers/specs/2026-12-09-tracker-stage2-calm-notes-design.md` (approved).
Display behaviour is authoritative in `docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md`
§10; tasks that change display update §10 in the same commit. Stage-1 background:
`docs/superpowers/specs/2026-11-22-partial-tracker-design.md`.

## Global Constraints

- No allocation, lock or I/O on the audio thread (`Pipeline::process`, tracker, note tracker).
  Preallocate in `new()`; prove it with `assert_no_alloc` tests.
- Nothing new costs anything when no slot needs it and the overlay is off (gate checks only).
- `ctx.partials` stays the raw tracker output; Calm never touches the audio side.
- Every visual constant lives in `src/editor/theme.rs`; every overlay painting or hit-test function
  carries the UI-spec contract comment (§5 of the UI spec).
- CPU budget, p99 per channel on one core: tracker ≤ 0.5 %, note layer ≤ 0.2 %
  (`tests/partial_tracker_bench.rs`).
- Kim's clips stay on Kim's drive. Never copy audio into the repo; only numbers go into docs.
  Clips: `/run/media/kim/Aitta/songs/bitwig/new2021/bunkkeri7-waulead-avp/bounce/AVP Lead-bounce-1.wav`
  (saw lead) and
  `/run/media/kim/Aitta/songs/bitwig/new2021/bunker9--haikeapad-summamutikka/bounce/Melody SID-ish backing-bounce-1.wav`
  (SID backing). Convert with `ffmpeg -v error -y -i <wav> -ac 1 -f f32le <out.f32>` into the
  session scratchpad (both are 44.1 kHz).
- Patents: no transient event objects, no per-note separation or resynthesis, no editable note
  objects (design §8). Sidechain analysis uses the sidechain alone.
- Commits: never stage `.claude/scheduled_tasks.lock` or `Cargo.toml` (Kim's local
  `debug = "line-tables-only"`). Branch `feature/next-gen-modules-plans`, main checkout (as
  stage 1).
- Full suite: `cargo test --no-fail-fast`. `instantaneous_freq_pipeline` is a known flake under
  parallel runs: rerun that file alone before treating it as a failure.

## Review Focus

1. **Host tempo missing, 0, NaN or extreme** (stopped transport, 999 BPM): Calm must fall back to
   120 BPM and clamp to sane seconds, never freeze or divide by zero. Test in Task 1.
2. **FFT size or sample rate change while markers hold or fade:** everything clears, nothing stale
   is drawn at the old scale. Test in Task 2.
3. **Silence after sound** (song stops, all tracks end together): markers fade out over hold and
   fade, notes die, no NaN. Tests in Tasks 2 and 12.
4. **Dense input** beyond `MAX_NOTES` series or the Hungarian component cap: graceful capping, no
   panic, budget held. Tests in Tasks 8 and 11.
5. **Sidechain Mono/Stereo switch in Notes view:** stale note frames are dropped like partial
   frames. Test in Task 14.

## Precondition (controller, before Task 1)

Commit the approved, already-tested work that is still uncommitted:
- the 2026-12-03 marker smoothing and FFT-size restart (`src/editor/partial_overlay.rs`,
  `src/editor/theme.rs`, `src/editor_ui.rs`, `src/lib.rs`, `src/dsp/pipeline.rs`,
  `tests/partial_overlay.rs`);
- the UI spec §10 edits;
- the design spec, STATUS.md, this plan and `examples/track_stats.rs`.

Run the full suite first. Message: `feat(overlay): marker glide + min age; FFT size change requests host restart; stage-2 design and plan`.

---

## Part A — Calm

### Task 1: Calm setting, tempo atomic and mapping

**Files:**
- Modify: `src/bridge.rs` (`SharedState`, `OverlayGuiHandles`)
- Modify: `src/dsp/pipeline.rs` (store tempo each block, next to `ctx.bpm` at ~786)
- Modify: `src/editor/partial_overlay.rs` (`PartialsOverlaySettings`, new fn)
- Test: `tests/partial_overlay.rs` (new `mod calm_setting`), `tests/persist_roundtrip.rs`

**Interfaces:**
- Produces:
  - `SharedState::host_bpm: Arc<AtomicF32>` and `OverlayGuiHandles::host_bpm`. The audio thread
    writes `transport.tempo.unwrap_or(0.0) as f32` once per block.
  - `PartialsOverlaySettings::calm_div: u16`: the note-value denominator, serde default `32`.
  - `pub const CALM_DIVS: [u16; 6] = [128, 64, 32, 16, 8, 4];`
  - `pub fn calm_seconds(calm_div: u16, bpm: f32) -> f32`: the length of one `1/calm_div` note.
    A `calm_div` outside `CALM_DIVS` snaps to the nearest entry in log terms; a bpm that is not
    finite or outside 20..=999 uses 120.
  - `pub fn calm_label(calm_div: u16, bpm: f32) -> String`: `"1/32"` when the bpm is valid,
    `"62 ms"` (rounded ms) otherwise.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn calm_seconds_tempo_synced() {
    assert!((calm_seconds(32, 120.0) - 0.0625).abs() < 1e-6);
    assert!((calm_seconds(4, 60.0) - 1.0).abs() < 1e-6);
    assert!((calm_seconds(128, 240.0) - 0.0078125).abs() < 1e-7);
}
#[test] fn calm_seconds_falls_back_to_120() {
    for bpm in [0.0, -5.0, f32::NAN, f32::INFINITY, 5.0, 5000.0] {
        assert!((calm_seconds(32, bpm) - 0.0625).abs() < 1e-6, "bpm {bpm}");
    }
}
#[test] fn calm_div_snaps_to_nearest() {
    assert_eq!(calm_seconds(30, 120.0), calm_seconds(32, 120.0));
    assert_eq!(calm_seconds(0, 120.0), calm_seconds(4, 120.0)); // 0 is treated as 1: nearest is 1/4
    assert_eq!(calm_seconds(9999, 120.0), calm_seconds(128, 120.0));
}
#[test] fn calm_label_forms() {
    assert_eq!(calm_label(32, 120.0), "1/32");
    assert_eq!(calm_label(32, 0.0), "62 ms");
}
```

In `tests/persist_roundtrip.rs`: an old `partials_overlay` JSON without `calm_div` loads as `32`;
a saved `calm_div: 16` round-trips.

- [ ] **Step 2:** `cargo test --test partial_overlay calm_` fails (unresolved names).
- [ ] **Step 3: Implement.** Snapping: pick the `CALM_DIVS` entry minimising
  `|ln(d) − ln(calm_div.max(1))|`. Tempo: write the atomic in `Pipeline::process` where
  `ctx.bpm` is set (relaxed store, no allocation).
- [ ] **Step 4:** `cargo test --test partial_overlay --test persist_roundtrip` passes.
- [ ] **Step 5: Commit** `feat(overlay): Calm setting with tempo-synced note values`.

### Task 2: `CalmMarkers`, the adaptive display filter

**Files:**
- Modify: `src/editor/partial_overlay.rs`: add `CalmMarkers` and remove `MarkerSmoother`. The
  wiring changes in Task 3, so in this task keep `MarkerSmoother` compiling and delete it in Task 3.
- Modify: `src/editor/theme.rs`: add the constants below.
- Test: `tests/partial_overlay.rs` (new `mod calm_filter`).

**Interfaces:**
- Consumes: `calm_seconds` (Task 1); `OverlayFrame`, `CompactPartial`, `PartialState`.
- Produces:

```rust
#[derive(Clone, Copy, Debug)]
pub struct DrawnMarker { pub partial: CompactPartial, pub alpha: f32 } // smoothed freq/amp; alpha 0..1 (hold/fade)
pub struct CalmMarkers { /* fixed-capacity, sorted by id */ }
impl CalmMarkers {
    pub fn new() -> Self;
    pub fn clear(&mut self);
    pub fn sample_rate(&self) -> Option<f32>;
    /// One hop. `calm_s` = calm_seconds(..); `threshold_db` = the tracker's base threshold for
    /// this frame (frame max amp_db + rel_threshold_db, floored at -100 dBFS + 4 dB).
    pub fn push(&mut self, f: &OverlayFrame, calm_s: f32, threshold_db: f32);
    pub fn visible(&self) -> impl Iterator<Item = DrawnMarker> + '_;
    /// The hop of the newest frame (for Born/Dying ramp lookups).
    pub fn hop(&self) -> Option<u64>;
}
pub fn frame_threshold_db(f: &OverlayFrame, rel_threshold_db: f32) -> f32;
```

Theme constants:
- `PARTIAL_CALM_DCUTOFF_HZ = 1.0`
- `PARTIAL_CALM_BETA_OCT` (initial `4.0`) and `PARTIAL_CALM_BETA_DB` (initial `0.05`), tuned in
  Step 3
- `PARTIAL_CALM_W_MIN = 0.25`, `PARTIAL_CALM_W_FULL_DB = 20.0`
- `PARTIAL_CALM_TAKEOVER_CENTS = 50.0`

Remove `PARTIAL_SMOOTH_TAU_S` and `PARTIAL_MIN_AGE_S` in Task 3.

**Behaviour (design §4.2):**
- **Glide:** a 1€ filter per track id on `log2(freq)` and on `amp_db`, stepped once per hop with
  `dt = hop_s`.
  - Derivative low-pass at `PARTIAL_CALM_DCUTOFF_HZ`.
  - `fc = fc_min + beta·|dx̂|` with `fc_min = 3/(2π·calm_s)`.
  - `a = 1/(1 + 1/(2π·fc·dt))`.
  - A new id starts at its raw values.
- **Evidence:** `e += hop_s · w`. `w` is 1 at `threshold_db + 20` or above, falling linearly to
  0.25 at `threshold_db` or below. A marker is drawn once `e ≥ calm_s`.
- **Hold and fade:** when an id is absent from a frame, its entry freezes at the last smoothed
  values. While `held_s < calm_s` it draws with alpha 1; then alpha falls linearly to 0 over
  `calm_s`, and the entry is removed. Only entries that were drawn are held: undrawn entries go
  at once.
- **Take-over:** a new id within 50 cents of a held entry takes that entry over: its smoothing
  state, its evidence and alpha 1, with the new id shown. The nearest held entry wins.
- **Reset:** a hop gap, or a change of sample rate or FFT size, clears everything.

- [ ] **Step 1: Failing tests** (`SR = 48 000`, `N = 2048`, `T = calm_seconds(32, 120.0)`):
  - `step_settles_within_t`: steady 440 Hz long enough to show, then a step to 880 Hz. Within 5 %
    of the octave in log terms by `T + one hop`.
  - `steady_jitter_is_calmed`: 440 Hz ± 5 cents of deterministic pseudo-random jitter over 200
    hops. Output RMS deviation ≤ 1.5 cents.
  - `fast_glide_adapts`: a 1-octave log-linear glide over 100 ms. The maximum lag during the glide
    is ≤ 0.5 × the maximum lag of a plain one-pole at `fc_min`, computed in the test from the same
    input. Within 20 cents of 880 Hz by `2T` after the glide ends.
  - `loud_appears_before_faint`: two new ids, one at `threshold+25 dB` and one at `threshold+1 dB`.
    The loud one is drawn at the first hop with `n·hop_s ≥ T`; the faint one no earlier than
    `3.5·T`.
  - `held_marker_fades_then_goes`: a drawn id vanishes. Alpha is 1 for hops with `held < T`, falls
    through (0,1) during the next `T`, and the entry is gone after `2T`. A never-drawn id vanishes
    immediately.
  - `takeover_inherits_without_blink`: a drawn id 1 at 440 Hz vanishes; next hop id 2 appears at
    445 Hz (19 cents). It is drawn that same hop with alpha 1, freq within 1 cent of id 1's last
    value, `partial.id == 2`. At 470 Hz (114 cents) it is a fresh, undrawn entry instead.
  - `format_change_clears` (Review Focus 2): a held or fading entry, then a frame at another FFT
    size or sample rate. `visible().count() == 0`. Same after a hop gap.
  - `silence_fades_everything` (Review Focus 3): 20 drawn ids, then empty frames. All fade, and all
    are gone after `2T + 1 hop`. No NaN in any output.
- [ ] **Step 2:** `cargo test --test partial_overlay calm_filter` fails.
- [ ] **Step 3: Implement**, then tune `PARTIAL_CALM_BETA_OCT` / `PARTIAL_CALM_BETA_DB` until the
  tests pass. Write the final values and a one-line reason in the constants' doc comments.
- [ ] **Step 4:** tests pass.
- [ ] **Step 5: Commit** `feat(overlay): CalmMarkers adaptive filter with evidence, hold and take-over`.

### Task 3: Wire Calm into the overlay; UI spec §10

**Files:**
- Modify:
  - `src/editor/partial_overlay.rs`:
    - `OverlayGui` uses `CalmMarkers` (`pub calm: CalmMarkers`, replacing `smoother`), passing
      `calm_seconds(s.calm_div, h.host_bpm.load())` and `frame_threshold_db(&f, s.rel_threshold_db)`;
    - `collect_markers`, `paint_partial_overlay` and `hovered_marker` use `DrawnMarker`, with the
      marker colour alpha multiplied by `DrawnMarker.alpha`;
    - the Tune panel gets a **Calm** row of six buttons (`1/128 … 1/4`), the current one
      highlighted, its `calm_label` shown;
    - delete `MarkerSmoother`.
  - `src/editor/theme.rs`: delete `PARTIAL_SMOOTH_TAU_S` and `PARTIAL_MIN_AGE_S`.
  - `src/editor_ui.rs`: call-site renames.
  - `docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md` §10:
    - replace the "Smoothed display" bullet of §10.1 with Calm (design §4.2 rules, the constants
      by name);
    - §10.4: hover reads drawn markers, held ones included;
    - §10.5: add the Calm row to the Tune table (`1/128 … 1/4`, default `1/32`, shown as
      `calm_label`);
    - §10.6: constants table;
    - banner: "Calm approved 2026-12-09".
- Test: `tests/partial_overlay.rs`. Replace `mod smoothing` with `mod calm_wiring`, and update
  `theme_constants_match_spec_10_6`.

**Interfaces:**
- Consumes: Tasks 1–2.
- Produces: `OverlayGui::calm: CalmMarkers`. `OverlayGui::update` reads
  `OverlayGuiHandles::host_bpm`.

- [ ] **Step 1: Failing tests**:
  - `overlay_gui_feeds_and_clears_calm`: the existing smoother test, ported. A stereo-mode switch
    clears it.
  - `hover_finds_held_marker`: a drawn track ends. During hold, `hovered_marker` at its position
    returns it.
  - `calm_setting_changes_timing`: the same frames with `calm_div` 128 versus 4. The marker is drawn
    sooner with 128.
- [ ] **Step 2:** the tests fail.
- [ ] **Step 3:** implement, and edit UI spec §10 as listed.
- [ ] **Step 4:** `cargo test --no-fail-fast` is green. Build and install the dev plugin:
  `cargo build --release --features dev-build && cp target/release/libspectral_forge.so ~/.clap/spectral/dev/spectral_dev.clap`.
- [ ] **Step 5: Commit** `feat(overlay): Calm knob replaces fixed glide and min age (UI spec §10)`.

---

## Part B — Continuity (tracker stage 2)

### Task 4: Step 0, measure the churn causes

**Files:**
- Modify: `src/dsp/partial_tracker/tracker.rs` and `types.rs` (end-reason events).
- Modify: `examples/track_stats.rs`.
- Modify: design spec §4.1 (results table).
- Test: `tests/partial_tracker.rs`.

**Interfaces:**
- Produces:
  - `pub enum EndReason { Level, CoastExpired, Lost }` in `types.rs`.
  - `PartialTracker::ended(&self) -> &[(u32, EndReason)]`: tracks that entered Dying this hop.
    Preallocated with `MAX_TRACKS` capacity and cleared each hop.
  - `PartialTracker::base_threshold_db(&self) -> f32`: this hop's base threshold `T`.

- [ ] **Step 1: Failing tests**:
  - `end_reason_level`: a sine that drops 70 dB in one hop gives `Level`.
  - `end_reason_coast`: a sine that stops gives `CoastExpired` after `coast_hops`.
  - `ended_is_cleared_each_hop`: the list is cleared every hop.
  - `ended_no_alloc`: extend the alloc test.
- [ ] **Step 2:** the tests fail.
- [ ] **Step 3: Implement.** Record each reason where `enter(t, Dying)` is called (`tracker.rs`
  ~262 and ~284; `Lost` is the `lost` branch).
- [ ] **Step 4: Extend `track_stats`.** Per clip and N ∈ {1024, 2048, 4096}, report:
  - deaths by reason (all and loud);
  - re-births: a birth within ±2 hops and ±100 cents of a death's last frequency, as a % of deaths
    (all and loud);
  - threshold jumps: the % of `Level` deaths in hops where `base_threshold_db` rose ≥ 6 dB within
    the previous 3 hops;
  - the stage-1 metrics already printed.
- [ ] **Step 5:** run on both clips (convert per Global Constraints). Write the table into design
  §4.1 under a new heading "Step 0 results (date)". Evaluate the three selection rules and write the
  verdicts under the table:
  - **R1, re-join (Task 5):** loud re-births ≥ 25 % of loud deaths.
  - **R2, threshold smoothing (Task 6):** threshold-jump `Level` deaths ≥ 25 % of `Level` deaths.
  - **R3, uncertainty gate (Task 7):** loud `CoastExpired` deaths ≥ 25 % of loud deaths.
- [ ] **Step 6: Commit** `feat(tracker): end-reason events; churn causes measured on reference clips`.

### Task 5: Re-join (only if R1 holds; otherwise record "skipped: R1 not met" in the ledger)

**Files:** `src/dsp/partial_tracker/tracker.rs`, `types.rs`; test `tests/partial_tracker.rs`.

**Interfaces:**
- Produces:
  - `TrackerConfig::rejoin_hops: u32`, default `3`; `0` disables.
  - Dead track records kept in a preallocated ring of `MAX_TRACKS` entries: id, last freq, slope,
    amp, hops since death.

**Behaviour:** before births, an unclaimed peak within the gate around a recently dead track's
extrapolated frequency takes that track's id. The gate is widened by `(1 + hops_since_death)`, the
dead track's age must be within `rejoin_hops`, and the nearest wins. The track resumes as Active
with its Kalman state re-seeded at the peak.

- [ ] **Step 1: Failing tests**:
  - `rejoin_bridges_dropout`: a sine with a 2-hop dropout (beyond `coast_hops = 0`) keeps one id.
  - `rejoin_respects_window`: a 5-hop dropout gets a new id.
  - `rejoin_off_when_zero`.
  - The stage-1 swap/chatter battery still passes.
- [ ] **Steps 2–4:** fail → implement → pass (`cargo test --test partial_tracker --test partial_tracker_alloc`).
- [ ] **Step 5: Commit** `feat(tracker): re-join recently dead tracks`.

### Task 6: Smoothed threshold reference (only if R2 holds; otherwise record a skip)

**Files:** `tracker.rs`, `types.rs`; test `tests/partial_tracker.rs`.

**Interfaces:**
- Produces: `TrackerConfig::ref_release_db_s: f32`, default `60.0`; `f32::INFINITY` gives the
  stage-1 behaviour.

**Behaviour:** the threshold reference is `max_db` with an instant rise and a release limited to
`ref_release_db_s` per second. The base threshold uses it instead of the raw frame `max_db`.

- [ ] **Step 1: Failing tests**:
  - `quiet_partial_survives_loud_onset`: a −40 dBFS sine, plus a 0 dBFS note entering for 3 hops.
    The quiet track keeps its id when the default `rel_threshold_db` allows it.
  - `reference_release_rate`: after the loud note stops, the threshold falls no faster than the
    release rate.
- [ ] **Steps 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(tracker): release-limited threshold reference`.

### Task 7: Uncertainty-scaled gate (only if R3 holds; otherwise record a skip)

**Files:** `kalman.rs`, `tracker.rs`, `matcher.rs`, `types.rs`; tests `tests/partial_tracker.rs`.

**Interfaces:**
- Produces:
  - `Kalman2::freq_std(&self) -> f32`: the √ of the predicted frequency variance.
  - `TrackerConfig::gate_sigma: f32`, default `3.0`; `0.0` gives the stage-1 fixed gate.
- Behaviour: the per-track gate in Hz is `max(gate_rel·pred, gate_sigma·freq_std)`.

- [ ] **Step 1: Failing tests**:
  - `vibrato_keeps_id_at_large_n`: 6 Hz ±50 cents vibrato at N = 8192 keeps one id over 2 s.
  - `uncertainty_gate_off_matches_stage1`: identical output with `gate_sigma = 0` against a
    reference run.
- [ ] **Steps 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(tracker): Kalman-uncertainty gate`.

### Task 8: Causal Hungarian matcher per component

**Files:**
- Create: `src/dsp/partial_tracker/hungarian.rs`.
- Modify: `matcher.rs` (dispatch), `tracker.rs`, `types.rs`, `mod.rs`.
- Test: `tests/partial_tracker.rs`, `tests/partial_tracker_alloc.rs`, `tests/partial_tracker_bench.rs`.

**Interfaces:**
- Produces:
  - `pub enum MatcherKind { Greedy, Hungarian }`; `TrackerConfig::matcher: MatcherKind`, default
    `Greedy` until Task 10 rules.
  - `pub const HUNGARIAN_COMPONENT_CAP: usize = 24;`
  - `pub struct HungarianMatcher` with the same `assign` contract as `GreedyMatcher`.
- Costs (Neri & Depalle, DAFx 2018):
  - match cost `|f_peak − pred|/pred / gate_rel + λ·|amp_db_peak − amp_db_track|/20`, with
    `λ = 0.25`;
  - a dummy cost of 1.0 lets a track go unmatched or a peak be born.
  - Build connected components of the gate graph. Components with more than
    `HUNGARIAN_COMPONENT_CAP` tracks or peaks use the greedy matcher.
  - O(n³) Kuhn–Munkres on a preallocated cap × cap matrix, padded with dummies.

- [ ] **Step 1: Failing tests**:
  - `hungarian_equals_greedy_without_conflicts`: randomized, with well-separated tracks.
  - `crossing_chirps_fewer_swaps`: two chirps crossing at a small angle. Hungarian swaps ≤ greedy
    and = 0 on the stage-1 crossing case.
  - `component_cap_falls_back` (Review Focus 4): 40 tracks packed into one component give a valid
    assignment, no panic, and the same result as greedy for that component.
  - The no-alloc test runs with `matcher: Hungarian`.
- [ ] **Steps 2–4:** fail → implement → pass. Run the bench
  (`cargo test --release --test partial_tracker_bench -- --ignored --nocapture`), add Hungarian
  rows, and keep within 0.5 %.
- [ ] **Step 5: Commit** `feat(tracker): causal Hungarian matcher with component cap`.

### Task 9: Bark masking pruning

**Files:**
- Create: `src/dsp/partial_tracker/masking.rs`.
- Modify: `tracker.rs`, `types.rs`.
- Test: `tests/partial_tracker.rs`.

**Interfaces:**
- Produces:
  - `pub enum Pruning { Threshold, Masking }`; `TrackerConfig::pruning`, default `Threshold` until
    Task 10 rules.
  - `pub fn bark(f_hz: f32) -> f32`, using Traunmüller: `26.81·f/(1960+f) − 0.53`.
  - `pub fn mask_db(peaks: &[(f32 /*bark*/, f32 /*dB*/)], out: &mut [f32])`.
- Behaviour:
  - Each peak spreads a mask 10 dB below its level, falling 27 dB per Bark toward lower
    frequencies and 10 dB per Bark toward higher ones.
  - Masks add in power, excluding the peak itself.
  - A peak's signal-to-mask ratio (SMR) is its level minus the mask at it.
  - Births need SMR > +2 dB; a track dies when SMR < −4 dB. The absolute floor `floor_dbfs`
    still applies.
  - The O(P²) power sum is acceptable for P ≤ 256 if the bench holds; otherwise use a sorted
    sweep.

- [ ] **Step 1: Failing tests**:
  - `masked_neighbour_pruned`: 1 kHz at 0 dBFS plus 1.1 kHz at −40 dBFS. The quiet one is not born.
  - `distant_quiet_kept`: 1 kHz at 0 dBFS plus 4 kHz at −50 dBFS. Born (the plain −60 dB relative
    threshold also keeps it; this checks it isn't wrongly masked).
  - `isolated_low_level_kept`: −75 dBFS alone gives one track under `Masking`.
  - `smr_hysteresis`: an SMR oscillating between +1 and −3 dB keeps a born track alive.
  - The no-alloc test runs with `Masking`.
- [ ] **Steps 2–4:** fail → implement → pass; the bench stays within budget.
- [ ] **Step 5: Commit** `feat(tracker): Bark signal-to-mask pruning with hysteresis`.

### Task 10: A/B switches, synthetic stand-ins, acceptance

**Files:**
- Modify: `src/bridge.rs` (atomics `tracker_matcher: AtomicU8` and `tracker_pruning: AtomicU8`).
- Modify: `overlay_msg.rs` (`tracker_config_from_live` gains `matcher: u8, pruning: u8`).
- Modify: `partial_overlay.rs` (Tune rows `Matcher [Simple | Full]` and `Pruning [Level | Mask]`;
  settings fields `matcher: u8`, `pruning: u8`, both serde default `0`).
- Modify: `pipeline.rs`.
- Modify: UI spec §10.5 (two rows).
- Create: `tests/common` helpers `saw_portamento_sweep(sr, secs) -> Vec<f32>` and
  `pulse_arpeggio(sr, secs) -> Vec<f32>`:
  - **saw:** band-limited saw, legato portamento of 80 ms between 4 notes, one-pole low-pass sweep
    500 Hz → 4 kHz → 500 Hz;
  - **pulse:** 25 % pulse, 4-note arpeggio at 50 ms per note.
- Test: `tests/partial_tracker.rs` (`mod continuity`).

- [ ] **Step 1: Failing tests:** on both stand-ins at N = 2048, run every switch combination.
  Assert finite output, and that the `Full + Mask` births-per-second is ≤ `Simple + Level`. Leave a
  measured bound as a `const` filled in at Step 3.
- [ ] **Step 2:** the tests fail (helpers missing).
- [ ] **Step 3:** implement the switches and helpers. Run `examples/track_stats` (add `--matcher`
  and `--pruning` flags) on Kim's two clips at N = 2048 for every combination, and write the table
  into design §4.1 "Acceptance (date)". If `Full + Mask` meets the §4.1 targets (births/s ≤ half the
  §1 values, loud median life ≥ 2×), make it the `TrackerConfig` default. Otherwise keep the best
  combination as default and record the shortfall in the ledger for Kim. Fill the CI bounds as the
  measured stand-in values × 1.2.
- [ ] **Step 4:** `cargo test --no-fail-fast` is green; the bench is within budget; install the dev
  plugin.
- [ ] **Step 5: Commit** `feat(tracker): live matcher/pruning A/B; stage-2 acceptance measured`.

---

## Part C — Notes

### Task 11: Note types and per-hop series finder

**Files:**
- Create:
  - `src/dsp/note_tracker/mod.rs`
  - `src/dsp/note_tracker/types.rs`
  - `src/dsp/note_tracker/series.rs`
- Modify: `src/dsp/mod.rs`.
- Test: `tests/note_tracker.rs` (new).

**Interfaces:**
- Produces (in `types.rs`):

```rust
pub const MAX_NOTES: usize = 16;
pub const MAX_NOTE_HARMONICS: usize = 32;
pub const NOTE_PROFILE_LEN: usize = 16;
pub struct NoteConfig { pub tol_cents: f32 /*30*/, pub max_subharmonic: u32 /*4*/,
    pub f0_min_hz: f32 /*30*/, pub f0_max_hz: f32 /*5000*/, pub min_harmonics: u32 /*3*/,
    pub min_low_harmonics: u32 /*2 among h=1..4*/ }
pub struct Series { pub f0_hz: f32, pub score: f32, pub count: u8,
    pub members: [u32; MAX_NOTE_HARMONICS] /*partial index+1 at h-1, 0 = absent*/,
    pub shared: u32 /*bitmask over h<=32 of shared members*/ }
pub struct SeriesFinder { /* preallocated scratch */ }
impl SeriesFinder { pub fn new() -> Self;
    pub fn find(&mut self, partials: &[Partial], cfg: &NoteConfig) -> &[Series]; }
```

`Note` (design §4.3, verbatim fields) also lives in `types.rs`. `members` holds **partial ids**.
`state` reuses `PartialState`.

**Algorithm:**
- Candidates `f/h` for each partial (`h = 1..=max_subharmonic`, within `f0_min..f0_max`); merge
  candidates within `tol_cents`.
- Score = Σ over matched harmonics of `amp_lin^0.5`, + 0.5 per matched harmonic in a consecutive
  run from the lowest matched `h`, − `amp_lin^0.5` for each unexplained partial louder than the
  series' median member that lies strictly between its lowest and highest matched harmonics.
- Accept per `NoteConfig`. Select greedily by score. A partial already claimed may join a later
  series only as shared, and only if it is within `tol_cents/2`.
- At most `MAX_NOTES` series; a series holds at most `MAX_NOTE_HARMONICS` members.

- [ ] **Step 1: Failing tests** (partials built directly as `Partial` values):
  - `single_saw_one_series`: harmonics 1..12 of 220 Hz, 1/h amplitude → 1 series, f0 within
    ±10 cents, count 12.
  - `three_note_chord`: C4/E4/G4 with 8 harmonics each → 3 series with the right f0s.
    Shared-harmonic coincidences are allowed, and marked shared.
  - `missing_fundamental`: harmonics 2..8 of 55 Hz → f0 55 Hz.
  - `octave_pair_not_merged`: A2 and A3, each with odd and even harmonics → 2 series.
  - `two_harmonics_rejected`: only h = 1, 2 → no series.
  - `dense_input_capped` (Review Focus 4): 40 unrelated fundamentals with 6 harmonics each →
    ≤ `MAX_NOTES`, no panic.
  - no allocation in `find` (`assert_no_alloc`).
- [ ] **Steps 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(notes): per-hop harmonic series finder`.

### Task 12: `NoteTracker`, linking series into notes over time

**Files:**
- Create: `src/dsp/note_tracker/tracker.rs`.
- Modify: `mod.rs`.
- Test: `tests/note_tracker.rs`.

**Interfaces:**
- Consumes: `SeriesFinder`, `Series`, `Note`, `NoteConfig` (Task 11); `Kalman2` (`dsp::partial_tracker::kalman`).
- Produces:

```rust
pub struct NoteTracker { /* preallocated */ }
impl NoteTracker { pub fn new() -> Self; pub fn reset(&mut self, sample_rate: f32, fft_size: usize);
    pub fn process_hop(&mut self, partials: &[Partial], cfg: &NoteConfig) -> &[Note]; }
```

`NoteConfig` gains:
- `pitch_gate_cents: f32` (default `150`, applied around the Kalman-predicted f0; **now 100**, see the design's "Tuning (2026-12-22)");
- `timbre_max_db: f32` (default `9.0`, **now 5.0**; mean absolute dB difference over the profile bins
  present in both);
- `profile_tau_s: f32` (default `0.5`);
- `coast_hops: u32` (default `2`) and `fade_hops: u32` (default `2`) — **replaced** by `coast_ms` /
  `fade_ms` (40 ms each, derived into finder hops), see the design's "Tuning (2026-12-22)".

**Linking order:**
1. **Membership:** a series continues note N when series members whose partial ids are in N's
   previous members carry at least half of N's previous level.
2. **Otherwise pitch and timbre:** f0 is within `pitch_gate_cents` of N's prediction, and the
   profile distance to N's average profile is ≤ `timbre_max_db`. Cost = cents/pitch_gate +
   dist/timbre_max; greedy lowest cost first.

**Other rules:**
- A matched note updates its Kalman with the series f0 (`Note.f0_hz` = Kalman freq), its level
  (power sum of members) and its profile (one-pole at `profile_tau_s`).
- Born after a series is seen 2 consecutive hops; coasting and dying as for partials.
- `confidence = clamp(score / (score + 4), 0, 1) · min(age / 8, 1)`.
- Ids are monotone per tracker.

- [ ] **Step 1: Failing tests:** the partial input comes from running the real `PartialTracker` on
  synthesized audio.
  - `portamento_is_one_note`: saw glide A3 → C4 in 100 ms gives one note id throughout.
  - `legato_step_is_two_notes`: a saw step A3 → E4 with no glide gives 2 ids.
  - `filter_sweep_keeps_note`: a saw at A3 under a 500 Hz → 4 kHz sweep over 1 s gives 1 id.
  - `crossing_voices_keep_ids`: a saw (1/h) gliding up through a square (odd harmonics) gliding
    down. Each keeps its id after the crossing; assert by f0 direction after the crossing.
  - `silence_kills_notes` (Review Focus 3): notes die within a bound of 8 hops plus 2 of slack (`coast + fade`, now 40 ms + 40 ms = 8 hops at 2048, see the design's Tuning note);
    the output contains no NaN.
  - no allocation in `process_hop`.
- [ ] **Steps 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(notes): note tracker linking series by membership, pitch and timbre`.

### Task 13: Pipeline integration and budget

**Files:**
- Modify:
  - `src/dsp/modules/mod.rs`: `ModuleSpec::needs_notes: bool`, false in every spec literal;
    `ModuleContext::notes` and `sc_notes: Option<&'block [Note]>`.
  - `src/dsp/partial_tracker/bank.rs`: `notes_gate(slot_types, overlay_notes_view) -> bool`.
    `needs_notes` implies the partials gate. The bank owns `NoteTracker` × 4 (2 main, 2 sc),
    reset with the partial trackers.
  - `src/dsp/pipeline.rs`: run notes after partials per hop when gated; populate the contexts;
    sidechain notes go through the same per-block ring pattern as `sc_partials` (a parallel note
    ring).
  - `src/bridge.rs`: `overlay_view: Arc<AtomicU8>` (0 = Partials, 1 = Notes) in `SharedState` and
    `OverlayGuiHandles`.
  - `tests/partial_tracker_bench.rs`: note rows. Gate: ≤ 0.2 % CPU for the note layer alone, on
    the 3-note chord stand-in at N ∈ {512, 2048, 8192}.
- Test: `tests/partials_pipeline.rs` (gate truth table incl. `needs_notes`; notes `None` when
  ungated, `Some` when gated), `tests/module_trait.rs` (exhaustive `needs_notes == false`
  guard), `tests/partial_tracker_alloc.rs`.

- [ ] **Steps 1–4:** failing tests → implement → pass, with the bench within budget.
- [ ] **Step 5: Commit** `feat(notes): ctx.notes / ctx.sc_notes, lazy gate, budget`.

### Task 14: Overlay transport for note frames

**Files:**
- Modify:
  - `src/dsp/partial_tracker/overlay_msg.rs`:
    - `pub struct CompactNote { id, f0_hz, level_db, harmonic_count: u8, state, members: [(f32 /*freq*/, f32 /*amp_db*/); 32] }`;
    - `pub struct OverlayNoteFrame { hop, sample_rate, fft_size, count: u16, source, sc_mode, notes: [CompactNote; MAX_NOTES] }`;
    - `pub enum OverlayItem { Partials(OverlayFrame), Notes(OverlayNoteFrame) }`;
    - `fill_overlay_note_frame(...)`.
  - `src/bridge.rs`: the ring item type becomes `OverlayItem`.
  - `src/dsp/pipeline.rs`: push `Notes` frames when `overlay_view == 1`, else `Partials`.
  - `src/editor/partial_overlay.rs`: `OverlayGui::update` drains `OverlayItem`s. Partial frames go
    to the trail and Calm as before. Note frames go to a new `NoteTrail` (same ring logic as
    `TrailHistory`, sized for `OverlayNoteFrame`) and to a second `CalmMarkers`, `OverlayGui::note_calm`, keyed by note id
    (add `CalmMarkers::push_notes(&OverlayNoteFrame, calm_s, threshold_db)`, using `f0_hz` and
    `level_db`). On a view switch, both clear.
- Test: `tests/partial_overlay.rs`, `tests/partials_pipeline.rs`.

- [ ] **Step 1: Failing tests:**
  - `notes_view_receives_note_frames`: a pipeline test with the overlay alive and `overlay_view = 1`
    gets `OverlayItem::Notes`.
  - `view_switch_clears`.
  - `stale_sc_note_frames_dropped` (Review Focus 5): after a Mono/Stereo switch, earlier sidechain
    note frames are not drawn.
  - no allocation when filling or pushing note frames.
- [ ] **Steps 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(overlay): note frames on the overlay ring`.

### Task 15: Notes view; UI spec §10

**Files:**
- Modify:
  - `src/editor/partial_overlay.rs`:
    - settings `view: u8` (serde default 0), written to `overlay_view`;
    - controls row `View [Partials | Notes]` left of Hue;
    - `paint_partial_overlay` dispatches on the view. Notes view draws:
      - per drawn note, an outline circle at f0 / level with radius `PARTIAL_NOTE_MARKER_RADIUS`
        (5.0);
      - its member partials as filled dots with radius `PARTIAL_MEMBER_DOT_RADIUS` (1.5), in the
        note's colour (hue modes: ID uses the note id; Pitch uses f0);
      - the trail: one line per note id at f0;
      - non-member partials are not drawn.
    - `format_note_hover`:
      `"{note}{oct} {cents:+} c · {f0:.1} Hz · {level:.1} dBFS · {n} harmonics · id {id} · {state}"`;
    - Tune row `Note tol` 10–60 cents, default 30, `{:.0} c`, written to a new atomic
      `notes_tol_cents` read into `NoteConfig.tol_cents` per block.
  - `src/editor/theme.rs`: the two radii.
  - UI spec §10: a new §10.8 "Notes view" with all of the above, plus the §10.5 and §10.6 rows.
- Test: `tests/partial_overlay.rs`.

- [ ] **Step 1: Failing tests:**
  - `note_hover_format`: e.g.
    `"A3 +0 c · 220.0 Hz · -12.0 dBFS · 8 harmonics · id 3 · active"`;
  - `notes_view_hides_non_members`;
  - `view_persists`, a persist roundtrip incl. old saves → Partials;
  - theme constants test.
- [ ] **Steps 2–4:** fail → implement → pass. Run the full suite and install the dev plugin.
- [ ] **Step 5: Commit** `feat(overlay): Notes view (UI spec §10.8)`.

### Task 16: Docs and Kim's checklist

**Files:**
- Modify:
  - `CLAUDE.md`: architecture tree for `note_tracker/`, `hungarian.rs`, `masking.rs`.
  - `docs/superpowers/STATUS.md`: the design and this plan become IMPLEMENTED, with the acceptance
    outcome.
  - The design spec banner.
  - The stage-1 spec §5: a pointer to the new spec for stages 2–3.
- Create: the Bitwig checklist in the plan workspace report. Calm at 1/32 and 1/128 on both clips;
  the A/B switches; the Notes view on the saw lead (one note through portamento) and the SID
  backing; hover in both views; FFT and tempo changes.

- [ ] **Step 1:** edit the docs.
- [ ] **Step 2: Commit** `docs: stage-2 tracker, Calm and notes recorded`.
