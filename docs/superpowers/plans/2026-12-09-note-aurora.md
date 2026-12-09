# Note aurora, steadier markers and harmony readout — Implementation Plan

> **Status:** IMPLEMENTED-pending-Kim's-check (built 2026-12-09, all 11 tasks plus a final-review fix wave on `feature/next-gen-modules-plans`; see `docs/superpowers/STATUS.md`, where it is listed as IN PROGRESS until Kim has judged it in Bitwig: `docs/superpowers/2026-12-09-aurora-bitwig-checklist.md`). Where this plan and the code differ, the code, the design's "As built" notes and UI spec §10.9 win (for example the chord label reads a separate 0.5 s accumulator, not the 6 s bar memory, and there is no `C6` template).

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the Notes view glanceable: median-steadied markers, aurora bars with a decaying pitch memory, notes that fade instead of vanishing, a fixed note-name line, one chord label under its root, and an optional key readout.

**Architecture:** All logic is GUI-side. Two pure, egui-free modules in `src/dsp/note_tracker/` (`memory.rs`: decaying per-semitone pitch memory; `harmony.rs`: key estimate, chord readings, stabiliser, missing-tone placement) are fed from the existing Calm-filtered note frames in `OverlayGui::update`. `src/editor/partial_overlay.rs` gains primitive collectors (testable as data) and painters for bars, the note line and the chord label; settings gain three bools. Nothing changes on the audio thread, the overlay ring, `ctx` or the tracker.

**Tech Stack:** Rust, nih-plug-egui (egui `Mesh` for bars), existing `CalmCore` / `CalmMarkers`, `serde` settings.

**Spec:** `docs/superpowers/specs/2026-12-09-note-aurora-design.md` (approved by Kim 2026-12-09; section numbers below are its). Authoritative display spec: `docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md` §10 (amended in Task 11). Read `docs/superpowers/STATUS.md` before relying on any other plan or spec. Mockups for the look: `.superpowers/brainstorm/*/content/chord-label.html` (final look) and `aurora-look-v2.html` (bars; ignore the wind effect).

## Global Constraints

- GUI side only: no change to `OverlayItem`, the overlay ring, `ModuleContext`, the bridge, the tracker or anything on the audio thread. (§3)
- Constants for colours, sizes, counts and time constants shown on screen go in `src/editor/theme.rs` only; pure-logic constants (time constants, profiles, thresholds) live in the pure modules as `pub const`. (§3)
- UI spec §10 stays authoritative. If it and the design disagree on a detail you cannot settle, STOP and ask Kim. (§3)
- Paint order inside the existing overlay slot (`src/editor_ui.rs` "2b. Partial overlay", after the spectrum, before curves and nodes): bars first, then trail, dots, outlines, note line, chord row, readout. Keep the bar paint call in one function called from one place so it is easy to move. (§3)
- New settings fields have serde defaults; an old save loads with `show_bars = true`, `show_note_line = true`, `show_harmony = false`. A bad value falls back for that field only. (§3, §5.7)
- Bars, the note line and the chord label always use the **pitch-class hue** (`HueMode::PitchClass`), whatever the dot hue mode. Bars are centred on the note's **f0 outline** position (`PARTIAL_NOTE_MARKER_RADIUS`), not a member dot. (§5)
- Memory lifetime: a hop gap ages the memory by the gap (capped at one `TAU_KEY_S`), it never clears it; a sample-rate, FFT-size, source, sidechain-mode or stereo-mode change clears it; a Partials/Notes switch or the overlay being off keeps it and ages it by wall-clock time while it is not fed. (§5)
- Bars, note line, chord label and readout draw in the Notes view only. The Partials view is unchanged except for the median (Task 4). (§2)
- Analysis and display only: no note boxes, editing, separation or resynthesis (stage-2 design §8).
- Never use the Fable model for building or reviewing (CLAUDE.md). Never commit `.claude/scheduled_tasks.lock` or `Cargo.toml` (Kim's uncommitted edits): stage files explicitly, never `git add -A` / `commit -a`. End every commit message with the two attribution lines given for this session (`Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and `Claude-Session: https://claude.ai/code/session_016ip1xnhrpRnfLbCj6BtVyV`, with your own model name if you are not Sonnet 5.5).
- Test commands: `cargo test <name>`; the full suite is `cargo test --no-fail-fast` (known flaky: `instantaneous_freq_pipeline::*` races in parallel; re-run it alone).

## Review Focus

Inputs the spec implies but its tests would not otherwise exercise (each is pinned by a test in the named task):

1. **Silence / no notes:** empty memory gives no bars, no chord, no key ("—"), no NaN (Task 1, 2, 3, 7).
2. **Off-axis notes:** f0 below 20 Hz or above the axis maximum, or outside the 120-bin range, is ignored without panic and draws no bar (Task 1, 7).
3. **Pause / loop / FFT change:** a hop gap ages the memory instead of wiping it; an FFT-size change clears it; a view switch keeps it (Task 1, 6).
4. **Dense or ambiguous input:** all 16 notes sounding, or all 12 pitch classes, gives no chord rather than a wrong one, and bounded work; identical note sets give ranked readings, not an error (Task 3).
5. **Non-finite input:** NaN / infinite level, confidence or frequency never enters the memory or the histogram (Task 1, 4).

---

### Task 1: `NoteMemory` — decaying per-semitone pitch memory (§5.2)

**Files:**
- Create: `src/dsp/note_tracker/memory.rs`
- Modify: `src/dsp/note_tracker/mod.rs` (add `pub mod memory;` and re-export `NoteMemory`)
- Test: `tests/note_memory.rs` (create)

**Interfaces:**
- Produces (pure, no egui, fixed arrays, no allocation):
  - `pub const MEMORY_MIDI_MIN: i32 = 16; pub const MEMORY_MIDI_MAX: i32 = 135; pub const MEMORY_BINS: usize = 120;`
  - `pub const TAU_BARS_S: f32 = 6.0; pub const TAU_KEY_S: f32 = 20.0; pub const ACC_REF: f32 = 1.0;`
  - `pub fn midi_of_freq(freq_hz: f32) -> Option<i32>` (nearest semitone, A4 = 440 Hz = MIDI 69; `None` for non-finite, <= 0, or outside MIN..=MAX)
  - `pub fn freq_of_midi(midi: i32) -> f32`
  - `#[derive(Clone, Copy, Debug, Default)] pub struct MemoryBin { pub acc: f32, pub level_db: f32, pub conf: f32 }`
  - `pub struct NoteMemory` with:
    - `pub fn new() -> Self`, `pub fn clear(&mut self)`
    - `pub fn begin_hop(&mut self, hop: u64, sample_rate: f32, fft_size: u32) -> f32` — returns the hop duration `dt = (fft_size/4)/sample_rate`; clears on a changed `(sample_rate, fft_size)`; on `hop > last + 1` ages by `min((hop - last - 1) as f32 * dt, TAU_KEY_S)`; then ages by `dt`
    - `pub fn advance(&mut self, dt_s: f32)` — multiplies every bin's `acc` by `exp(-dt/TAU_BARS_S)` and the pitch-class histogram by `exp(-dt/TAU_KEY_S)`; ignores non-finite or negative `dt_s`
    - `pub fn add(&mut self, f0_hz: f32, level_db: f32, conf: f32, weight: f32, dt_s: f32)` — `acc += dt*weight` in the nearest bin, pitch-class histogram likewise (same increment); sets the bin's `level_db`, `conf`; ignores any non-finite argument or an off-range f0
    - `pub fn strength(&self, midi: i32) -> f32` = `1 - exp(-acc/ACC_REF)`, 0 outside the range
    - `pub fn bin(&self, midi: i32) -> Option<&MemoryBin>`
    - `pub fn pitch_class_histogram(&self) -> &[f32; 12]` (index = midi mod 12, C = 0)
    - `pub fn sounding(&self, min_strength: f32) -> ([f32; 12], Option<u8>)` — per pitch class the max strength among bins with strength >= `min_strength`, and the pitch class of the lowest such bin

- [ ] **Step 1: Write the failing tests** in `tests/note_memory.rs` (names and assertions):
  - `midi_of_freq_maps_a4_and_rejects_bad`: `midi_of_freq(440.0)==Some(69)`, `midi_of_freq(440.0*2f32.powf(0.4/12.0))==Some(69)` and `.. 0.6/12 ..==Some(70)`, `midi_of_freq(f32::NAN)==None`, `midi_of_freq(0.0)==None`, `midi_of_freq(5.0)==None`, `midi_of_freq(30000.0)==None`.
  - `add_accumulates_and_saturates`: 100 × `add(220.0,-20.0,0.9,1.0,0.1)` → `strength(57)` rises monotonically, stays `< 1.0`, and `> 0.99` after 1000 adds.
  - `decay_follows_tau`: after one `add` giving `acc = a`, `advance(TAU_BARS_S)` leaves `acc ≈ a/e` (±1e-4); the pitch-class histogram decays slower (`≈ a·exp(-TAU_BARS_S/TAU_KEY_S)`).
  - `returning_pitch_relights`: add, advance 10 s, strength fell below 0.2·before; add again → strength rises above its decayed value.
  - `quarter_tone_detune_uses_nearest_bin`: `add(220.0*2f32.powf(0.4/12.0), ..)` lands in midi 57; `0.6/12` lands in 58.
  - `non_finite_input_is_ignored` (Review Focus 5): `add` with NaN freq / level / conf / weight / dt and with `f32::INFINITY` leaves every bin and the histogram bit-identical to before; `advance(NAN)` and `advance(-1.0)` change nothing.
  - `off_range_freq_is_ignored_without_panic` (Review Focus 2): `add(5.0,..)`, `add(1e9,..)` change nothing.
  - `silence_gives_zero_strength` (Review Focus 1): fresh `NoteMemory`: every `strength(m)` is 0.0 for `m` in -5..200; `sounding(0.05)` returns a `None` bass and all-zero classes.
  - `hop_gap_ages_instead_of_clearing` (Review Focus 3): `begin_hop(10,48000.,2048)`, add; `begin_hop(40,...)` (gap 29 hops) → strength reduced but `> 0`; a gap of 100_000 hops ages by at most `TAU_KEY_S` and does not panic or clear; `begin_hop(41, 48000., 4096)` (FFT change) clears everything.
  - `sounding_reports_lowest_bass_and_class_strengths`: add A2 (110 Hz) and E4 and A3 strongly; `sounding(0.1)`: bass pitch class 9, class 9 strength is the max of A2/A3, class 4 > 0, class 0 == 0.
  - `memory_has_fixed_size`: `std::mem::size_of::<NoteMemory>()` is at most 2 KiB (fixed arrays; no `Vec`).

- [ ] **Step 2: Run to verify failure**: `cargo test --test note_memory` → compile error (module missing).
- [ ] **Step 3: Implement `memory.rs`** to the signatures above; `exp` via `f32::exp`; bins index `midi - MEMORY_MIDI_MIN`.
- [ ] **Step 4: Run**: `cargo test --test note_memory` → all pass.
- [ ] **Step 5: Commit** `feat(notes): NoteMemory, a decaying per-semitone pitch memory` (stage `src/dsp/note_tracker/memory.rs`, `src/dsp/note_tracker/mod.rs`, `tests/note_memory.rs`).

---

### Task 2: Key estimate (§5.6)

**Files:**
- Create: `src/dsp/note_tracker/harmony.rs`
- Modify: `src/dsp/note_tracker/mod.rs` (`pub mod harmony;`)
- Test: `tests/note_memory.rs` (append) — keep key/chord tests in this file.

**Interfaces:**
- Consumes: `NoteMemory::pitch_class_histogram() -> &[f32; 12]` (Task 1).
- Produces:
  - `pub const KEY_MIN_EVIDENCE: f32 = 1.0;` (sum of the histogram below which the key is "—"), `pub const KEY_MIN_CONFIDENCE: f32 = 0.05;`
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct KeyGuess { pub tonic_pc: u8, pub minor: bool, pub confidence: f32 }`
  - `impl KeyGuess { pub fn name(&self) -> String }` → `"A minor"`, `"C major"`, `"C# major"` (sharps, no flats)
  - `pub fn estimate_key(hist: &[f32; 12]) -> Option<KeyGuess>` — Pearson correlation of the rotated histogram with the Krumhansl-Kessler profiles, major `[6.35,2.23,3.48,2.33,4.38,4.09,2.52,5.19,2.39,3.66,2.29,2.88]`, minor `[6.33,2.68,3.52,5.38,2.60,3.53,2.54,4.75,3.98,2.69,3.34,3.17]`; confidence = best correlation minus second best (over the other 23 keys); `None` below `KEY_MIN_EVIDENCE`, below `KEY_MIN_CONFIDENCE`, for a flat or non-finite histogram.

- [ ] **Step 1: Write the failing tests**: `key_c_major_scale` (histogram with weight 1.0 on C D E F G A B, extra on C and G → `C major`, `confidence > 0.05`); `key_a_minor_scale` (A B C D E F G with emphasis on A, E → `A minor`); `key_empty_history_is_none` (all zeros → `None`; also all NaN → `None`); `key_flat_histogram_is_none` (all 12 classes equal at 1.0 → `None`); `key_below_evidence_is_none` (C-major shape scaled so the sum is 0.5 → `None`); `key_name_formats` (`KeyGuess{tonic_pc:1,minor:false,..}.name()=="C# major"`).
- [ ] **Step 2: Run** `cargo test --test note_memory key_` → fail.
- [ ] **Step 3: Implement `estimate_key` and `KeyGuess::name`** in `harmony.rs`.
- [ ] **Step 4: Run** → pass.
- [ ] **Step 5: Commit** `feat(notes): key estimate from the pitch-class history`.

---

### Task 3: Chord readings, stabiliser, missing-tone placement (§5.6)

**Files:**
- Modify: `src/dsp/note_tracker/harmony.rs`
- Test: `tests/note_memory.rs` (append)

**Interfaces:**
- Consumes: `NoteMemory::sounding(min_strength) -> ([f32; 12], Option<u8>)` (Task 1).
- Produces:
  - `pub const CHORD_MIN_STRENGTH: f32 = 0.15;` `pub const CHORD_DWELL_S: f32 = 0.3;` `pub const CHORD_SCORE_FLOOR: f32 = 0.5;`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Quality { Maj, Min, Dim, Aug, Sus2, Sus4, Maj7, Min7, Dom7 }` with `pub fn suffix(self) -> &'static str` (`""`, `"m"`, `"dim"`, `"aug"`, `"sus2"`, `"sus4"`, `"maj7"`, `"m7"`, `"7"`) and `pub fn intervals(self) -> &'static [u8]` (semitones above the root, root included, e.g. Min7 `[0,3,7,10]`).
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct ChordReading { pub root_pc: u8, pub quality: Quality, pub bass_pc: Option<u8>, pub score: f32 }` with `pub fn name(&self) -> String` (`"Am7"`, `"Am7/C"` when the bass pitch class is a chord tone other than the root; `"C"` for a major triad) and `pub fn tone_pcs(&self) -> [bool; 12]`.
  - `#[derive(Clone, Copy, Debug, Default, PartialEq)] pub struct ChordReadings { pub list: [Option<ChordReading>; 3] }` with `pub fn best(&self) -> Option<&ChordReading>` and `pub fn is_empty(&self) -> bool`.
  - `pub fn rank_chords(strengths: &[f32; 12], bass_pc: Option<u8>) -> ChordReadings` — candidates: 12 roots × the 9 qualities; score = (strength-weighted share of chord tones present) − (share of missing chord tones, weighted by 1/size) − (share of sounding strength not explained), plus a bonus when the root is the bass; keep the top three at or above `CHORD_SCORE_FLOOR`; none for fewer than two sounding pitch classes, or when more than 8 classes sound.
  - `pub struct ChordStabilizer` with `new()`, `reset()`, `pub fn update(&mut self, dt_s: f32, candidate: &ChordReadings) -> &ChordReadings`: the shown readings change only after the same best `(root_pc, quality)` has led for `CHORD_DWELL_S`; an empty candidate clears the shown readings after the same dwell.
  - `pub fn missing_tones(reading: &ChordReading, sounding_midis: &[i32]) -> Vec<(u8, i32)>` — for each chord pitch class with no sounding midi, `(pc, midi)` of the placement nearest the sounding chord notes: inside their span if some octave of the class fits, else the nearest octave above/below the span; result sorted by midi; empty when `sounding_midis` is empty.

- [ ] **Step 1: Write the failing tests**:
  - `am7_set_ranks_am7_first` — strengths 1.0 on A, C, E, G with bass A → `best().name()=="Am7"`, and `C6` is not representable (no 6 template): the list contains `Am` or `C` triad readings after it; scores strictly descending.
  - `c_major_triad_name_is_bare_c` — C E G, bass C → `"C"`; bass E → `"C/E"`.
  - `extra_note_lowers_but_keeps` — A C E plus a weak D (0.3): best is `Am` still present in the list, its score lower than for A C E alone.
  - `fewer_than_two_classes_is_empty` (Review Focus 1) — one class, none → `is_empty()`.
  - `dense_or_full_chromatic_gives_no_chord` (Review Focus 4) — all 12 classes at 1.0 → empty; 9 classes → empty; call time for all-12 is bounded (no loop over inputs; assert nothing but result).
  - `identical_sets_are_ranked_not_an_error` (Review Focus 4) — A C E G with bass C: the list has ≥ 2 readings with distinct `(root_pc, quality)`, no two equal.
  - `non_finite_strengths_give_empty` (Review Focus 5) — NaN in one class → empty, no panic.
  - `stabilizer_holds_previous_until_dwell` — feed `Am` for 0.2 s then `C`: shown stays empty until 0.3 s of `Am`; after 0.3 s shows `Am`; switching to `C` shows `Am` until `C` has led 0.3 s; an empty candidate clears after the dwell.
  - `missing_tones_inside_span` — `Em` (E B) sounding at midis 40 (E2), 47 (B2), 52 (E3): missing G → `[(7, 43)]` (G2, inside the span).
  - `missing_tones_outside_span_nearest_octave` — C E sounding at 60, 64: missing G → `[(7, 67)]` (nearest above, since inside the span no G fits).
  - `missing_tones_empty_when_nothing_sounds` — `&[]` → empty.
  - `name_and_suffix_table` — every `Quality` suffix as listed above.
- [ ] **Step 2: Run** `cargo test --test note_memory` → the new tests fail.
- [ ] **Step 3: Implement** the items above in `harmony.rs`; the template table is the 9 `Quality::intervals`.
- [ ] **Step 4: Run** → pass.
- [ ] **Step 5: Commit** `feat(notes): ranked chord readings, stabiliser and missing-tone placement`.

---

### Task 4: Median before Calm (§5.1)

**Files:**
- Modify: `src/editor/partial_overlay.rs` (`CalmEntry`, `CalmCore::push`), `src/editor/theme.rs`
- Test: `tests/partial_overlay.rs` (append, using public `CalmMarkers::push` / `push_notes` / `visible*`; if the existing Calm tests live in `src/editor/partial_overlay.rs`'s `mod tests`, put these beside them)

**Interfaces:**
- Produces: `pub const PARTIAL_CALM_MEDIAN_HOPS: usize = 7;` in `theme.rs` (doc: hops of `log2(freq)` medianed before the Calm glide; about 75 ms at 44.1 kHz / FFT 2048). `CalmEntry<T>` gains `ring: [f32; th::PARTIAL_CALM_MEDIAN_HOPS]`, `ring_len: u8`, `ring_pos: u8`. The median of the filled part of the ring (a single sample passes unchanged; an even count uses the lower-middle value) is the `raw` input of the frequency `one_euro_step`. A take-over carries the ring with the entry. A new entry's ring is seeded with its first sample. Levels are not medianed.

- [ ] **Step 1: Write the failing tests**:
  - `median_rejects_one_hop_octave_jump`: a partial at 440 Hz for 20 hops, one hop at 880 Hz, then 440 Hz again: the drawn frequency never exceeds 440·2^(10/1200).
  - `median_passes_a_real_step_after_four_hops`: 440 Hz for 20 hops then 466.16 Hz (one semitone up) held: after 3 further hops the drawn frequency is still 440 Hz ± 0.01 (3 of 7 samples are new, the median is old); after 4 hops it has begun to move (> 440.5 Hz) because the median switched; it keeps rising on the next hops.
  - `median_does_not_change_a_steady_marker`: constant 440 Hz → drawn 440 Hz ±0.01 Hz.
  - `median_applies_to_notes_too`: the same one-hop jump on `push_notes` f0.
  - `takeover_keeps_the_median_ring`: a note vanishes, a new id within 50 c takes over; the first new sample cannot jump the glide by more than the ring median allows.
- [ ] **Step 2: Run** `cargo test --test partial_overlay median_` → fail.
- [ ] **Step 3: Implement** the ring and `median_of(&ring, len)` (insertion sort of ≤ 7 floats on the stack, no allocation); ignore non-finite frequencies exactly as the existing skip does (the skip happens before the ring is touched). Update any existing Calm test whose timing depends on the immediate response (a one-line comment per test saying why).
- [ ] **Step 4: Run** `cargo test --test partial_overlay` and `cargo test partial_overlay` (lib tests) → pass.
- [ ] **Step 5: Commit** `feat(overlay): median over the last hops of frequency before the Calm glide`.

---

### Task 5: Notes fade over 2 s and relight (§5.4)

**Files:**
- Modify: `src/editor/partial_overlay.rs` (`CalmCore`, `CalmEntry`, `CalmCore::visible`, `CalmMarkers::new`), `src/editor/theme.rs`
- Test: `tests/partial_overlay.rs`

**Interfaces:**
- Produces: `pub const PARTIAL_NOTE_FADE_S: f32 = 2.0;` and `pub const PARTIAL_NOTE_RELIGHT_S: f32 = 0.15;` in `theme.rs`. `CalmCore` gains `fade_s: Option<f32>`: `None` keeps the current hold-then-fade (`CalmCore::new(MAX_TRACKS)` for partials); `Some(s)` makes held alpha `1 - held_s / s` with the held entry kept for `s` seconds (the notes core is built with `Some(PARTIAL_NOTE_FADE_S)`). `CalmEntry` gains `relight_from: f32` and `relight_t: f32`: a take-over sets `relight_from` to the alpha the held entry had at that moment and `relight_t = 0`; the live alpha is then `relight_from + (1 - relight_from) * min(1, relight_t / PARTIAL_NOTE_RELIGHT_S)`; entries never taken over have alpha 1. Applies to the notes core only (the partials core keeps its behaviour and its tests unchanged). Held notes still draw only their outline (their member data is stale; §10.8).

- [ ] **Step 1: Write the failing tests**:
  - `note_fades_linearly_over_two_seconds`: a drawn note disappears from the frames; `visible_notes()` alpha at ~1.0 s is `0.5 ± 0.05`, at ~1.95 s `< 0.05`, gone after 2.0 s.
  - `partial_markers_keep_hold_then_fade`: the existing partial behaviour (hold `calm_s`, fade over `calm_s`) is unchanged.
  - `note_relights_without_a_pop`: a faded note (alpha ≈ 0.5) is taken over by a new id within 50 c; the alpha right after take-over is ≈ 0.5 (no jump to 1), reaches ≥ 0.99 after 0.15 s.
  - `fresh_note_has_alpha_one`: a note that was never held has alpha 1.0 immediately.
- [ ] **Step 2: Run** `cargo test --test partial_overlay note_` → fail.
- [ ] **Step 3: Implement** as specified.
- [ ] **Step 4: Run** `cargo test --test partial_overlay` plus the existing overlay lib tests → pass.
- [ ] **Step 5: Commit** `feat(overlay): notes fade over 2 s and relight smoothly on take-over`.

---

### Task 6: Settings, feeding and lifetime (§5.2, §5.7)

**Files:**
- Modify: `src/editor/partial_overlay.rs` (`PartialsOverlaySettings`, `OverlayGui`, `OverlayGui::update`, `controls_ui` Tune panel), `src/editor/theme.rs` if a constant is needed
- Test: `tests/partial_overlay.rs`, `tests/persist_roundtrip.rs` (append)

**Interfaces:**
- Consumes: `NoteMemory` (Task 1), `ChordStabilizer`, `rank_chords`, `estimate_key` (Tasks 2–3).
- Produces:
  - `PartialsOverlaySettings` gains `pub show_bars: bool` (default `true`), `pub show_note_line: bool` (default `true`), `pub show_harmony: bool` (default `false`).
  - `pub struct NotesLayers { pub memory: NoteMemory, pub stabilizer: ChordStabilizer, pub key: Option<KeyGuess>, pub chord: ChordReadings }` (the shown readings), `impl NotesLayers { pub fn new() -> Self; pub fn clear(&mut self); }`; `OverlayGui` gets `pub layers: NotesLayers` and a private `last_update: Option<std::time::Instant>`.
  - `pub fn feed_note_memory(calm: &CalmMarkers, frame_hop: u64, sample_rate: f32, fft_size: u32, threshold_db: f32, mem: &mut NoteMemory) -> f32` — calls `mem.begin_hop(..)` and then `mem.add(f0_hz, level_db, confidence, calm_weight(level_db - threshold_db), dt)` for every `visible_notes()` entry with `live == true`; returns `dt`.
  - In `OverlayGui::update`: after `note_calm.push_notes(..)` call `feed_note_memory`, then recompute `layers.key = estimate_key(..)` and `layers.chord = *layers.stabilizer.update(dt, &rank_chords(..sounding(CHORD_MIN_STRENGTH)..))` at most every 4th note frame. A `reset` (source / sidechain-mode / stereo change, overlay just opened) clears `layers`; a view switch (`clear_views`) does NOT clear `layers`. While no note frame is fed in a call (Partials view, overlay off, empty ring) `layers.memory.advance(wall_dt)` with `wall_dt` from `last_update` (capped at 1 s); this includes the `!s.enabled` early return.
  - A "Layers" group in the Tune panel (below Calm) with `bar_button` toggles `Bars`, `Names`, `Harmony` bound to the three settings.
  - `PartialsOverlaySettings` doc updated for the three fields.

- [ ] **Step 1: Write the failing tests**:
  - `settings_old_save_loads_with_layer_defaults` (in `tests/persist_roundtrip.rs` or `partial_overlay.rs`, following the existing settings test style): JSON of the previous struct (no new fields) deserialises to `show_bars == true`, `show_note_line == true`, `show_harmony == false`; a JSON with `"show_bars": "x"` falls back for that field only if the existing `persist_in!`/serde pattern allows it, else asserts the documented behaviour of the other fields (e.g. `view`).
  - `settings_roundtrip_keeps_layer_flags`.
  - `feed_adds_only_live_notes`: push two note frames, one note then vanishes (held): after the vanish hop the memory's bin for the held note gains nothing further.
  - `feed_uses_smoothed_pitch`: a note at 220.0 Hz fed with a one-hop jump (Task 4 median) lands in midi 57 only.
  - `view_switch_keeps_layers_but_reset_clears` (drives `OverlayGui::update` with a test `OverlayGuiHandles` as the existing update tests do): after a Notes→Partials→Notes switch `layers.memory.strength(57) > 0`; after a source change it is 0.
  - `fft_change_clears_memory`: note frames at fft 2048 then 4096 → memory cleared (Review Focus 3).
  - `not_fed_ages_by_wall_clock`: `OverlayGui::age_layers(&mut self, dt_s: f32)` (public; `update` calls it with the measured wall-clock dt from `last_update`, capped at 1 s, whenever no note frame was fed) reduces `strength` by `exp(-0.5/TAU_BARS_S)` ±5 % for `age_layers(0.5)`; a test also drives `update` with no frames and checks it does not panic and does not change a fresh memory. (Integration tests cannot use `#[cfg(test)]` items of the library, so the dt is passed in through `age_layers`.)
- [ ] **Step 2: Run** the new tests → fail.
- [ ] **Step 3: Implement** the settings fields (serde default via the existing `#[serde(default)]` struct), `NotesLayers`, `feed_note_memory`, the update wiring and the Tune panel group. Keep the controls-row layout unchanged.
- [ ] **Step 4: Run** `cargo test --test partial_overlay --test persist_roundtrip` and `cargo build` → pass.
- [ ] **Step 5: Commit** `feat(overlay): layer settings, pitch memory feeding and chord/key estimates in the overlay`.

---

### Task 7: Aurora bars — primitives and painting (§5.3)

**Files:**
- Modify: `src/editor/partial_overlay.rs` (new collector and painter; `paint_partial_overlay`, `paint_notes_view` get the layers), `src/editor/theme.rs`, `src/editor_ui.rs` (pass `&overlay_gui.layers` and the pointer position)
- Test: `tests/partial_overlay.rs`

**Interfaces:**
- Consumes: `NoteMemory` (`strength`, `bin`, `freq_of_midi`), `CalmMarkers::visible_notes`, `freq_to_x`, `db_inner_rect`, `db_y` (via `point_pos`), `HueMode::PitchClass`.
- Produces:
  - `theme.rs`: `PARTIAL_BAR_S_MIN: f32 = 0.05`, `PARTIAL_BAR_L0: f32 = 0.05`, `PARTIAL_BAR_L1: f32 = 0.34` (fractions of the rect height), `PARTIAL_BAR_CORE_PX: f32 = 5.0` (half-width of the core: the note marker radius), `PARTIAL_BAR_FALLOFF_PX: f32 = 12.0`, `PARTIAL_BAR_BRIGHT_MIN: f32 = 0.25`.
  - `#[derive(Clone, Copy, Debug)] pub struct AuroraBar { pub midi: i32, pub x: f32, pub y_centre: f32, pub half_len: f32, pub strength: f32, pub brightness: f32, pub live_cents: Option<f32>, pub hue_deg: f32, pub level_db: f32 }`
  - `pub fn collect_aurora_bars(rect: Rect, memory: &NoteMemory, calm: &CalmMarkers, db_min: f32, db_max: f32, scale: f32, out: &mut Vec<AuroraBar>)` — one bar per bin with `strength > PARTIAL_BAR_S_MIN` whose frequency is on the axis (`freq_to_x`); `x` = the semitone centre; `y_centre` = the y of the live note's smoothed (f0, level) when a live note maps to that bin, else of the bin's last `level_db`; `half_len = rect.height() * (L0 + L1*strength) * (0.5 + 0.5*conf)` capped so the bar stays inside `rect`; `brightness = BRIGHT_MIN + (1 - BRIGHT_MIN)*strength`; `hue_deg` from the pitch-class hue of the semitone. Clears `out` first; bounded by 120.
  - `fn paint_aurora_bars(painter: &Painter, bars: &[AuroraBar], rect: Rect, scale: f32, dim: Option<&[bool; 12]>)` — one `egui::Mesh` per bar: a grid (about 9 columns × 12 rows) with per-vertex alpha; vertical alpha from 0 at the tips through a smooth curve (smoothstep) to full at the centre, horizontal falloff Gaussian-like from the core to `FALLOFF_PX`; colour from `partial_color`-style lightness/chroma at `level_db` with the bar's hue, alpha `brightness`; clipped to `rect`; `dim` multiplies alpha by 0.25 for bars whose `midi.rem_euclid(12)` class is `false` (used by Task 10).
  - `paint_partial_overlay` gains `layers: &NotesLayers` and `cursor: Option<Pos2>`; in the Notes view, when `settings.show_bars`, bars are drawn first (before trail, dots, outlines).

- [ ] **Step 1: Write the failing tests**:
  - `bar_for_known_note`: memory with 200 × `add(220.0, -20.0, 1.0, 1.0, 0.05)`; with the same note live in `calm`: exactly one bar, `midi == 57`, `x` equals `freq_to_x(220.0, ..)`, `y_centre` equals the note marker y within 0.5 px, `half_len > 0` and `<= rect.height()/2`.
  - `longer_for_louder_and_more_certain`: same pitch, conf 1.0 vs 0.2 and strength high vs low → half_len ordering.
  - `no_bar_below_s_min`: one tiny `add` → no bar; silence → no bars, no panic (Review Focus 1).
  - `bar_for_non_live_bin_uses_last_level`: after the note vanishes the bar keeps x and uses the bin's last level for y.
  - `off_axis_bins_have_no_bar` (Review Focus 2): bins at midi 16 (≈ 20.6 Hz, on axis) vs a memory built for a sample rate whose axis max is below a high bin → the high bin gives no bar; `freq_to_x == None` is respected; no panic.
  - `bars_stay_inside_rect`: loudest note at the top: `y_centre - half_len >= rect.top()` and `y_centre + half_len <= rect.bottom()` (clamped).
  - `bar_colour_is_pitch_class_whatever_hue_mode`: `hue_deg` equals `HueMode::PitchClass.hue(0, freq_of_midi(m))` for both `hue_mode` settings.
  - `paint_aurora_bars_builds_meshes_without_panic`: run the painter on an `egui::Context` test painter (use `egui::Context::default()` + `Painter::new` with a layer id as the existing overlay paint tests do) for 0, 1 and 120 bars.
- [ ] **Step 2: Run** `cargo test --test partial_overlay bar_` → fail.
- [ ] **Step 3: Implement** the collector, painter and the call order; update `editor_ui.rs` to pass `&overlay_gui.layers` and `ui.input(|i| i.pointer.hover_pos())`.
- [ ] **Step 4: Run** `cargo test --test partial_overlay` and `cargo build` → pass.
- [ ] **Step 5: Commit** `feat(overlay): aurora bars from the pitch memory in the Notes view`.

---

### Task 8: Bar hover (§5.3)

**Files:**
- Modify: `src/editor/partial_overlay.rs` (`OverlayGui::hovered_text`, new `hovered_bar`, `format_bar_hover`)
- Test: `tests/partial_overlay.rs`

**Interfaces:**
- Consumes: `collect_aurora_bars` (Task 7), `hit_test_note`.
- Produces:
  - `pub fn format_bar_hover(midi: i32, live_cents: Option<f32>, strength: f32) -> String` → `"A3 · +4 c · strength 0.62"` (cents part omitted when `None`: `"A3 · strength 0.62"`; ASCII minus; note name from `NOTE_NAMES`, octave `midi/12 - 1`).
  - `pub fn hit_test_bar(cursor: Pos2, bars: &[AuroraBar], rect: Rect, hit_margin: f32) -> Option<usize>` — the bar whose rectangle `[x ± (core + margin)] × [y_centre ± half_len]` contains the cursor; the nearest by `|dx|` when several.
  - `OverlayGui::hovered_text` (Notes view, `show_bars` on): order of priority: note outline (`hovered_note`) → chord label (Task 10) → bar. Over the controls row or Tune panel nothing is returned (existing `over_controls`).

- [ ] **Step 1: Write the failing tests**: `format_bar_hover_with_and_without_cents`; `bar_hit_anywhere_along_the_column` (cursor at the bar's top quarter inside the column hits; 30 px beside it misses); `outline_wins_over_bar` (cursor on an outline that sits on a bar → `hovered_text` returns the note hover text); `bar_hover_off_when_bars_off`; `bar_hover_ignored_over_controls`.
- [ ] **Step 2: Run** → fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --test partial_overlay` → pass.
- [ ] **Step 5: Commit** `feat(overlay): hover on aurora bars names the note`.

---

### Task 9: Note-name line and lighter trail (§5.5)

**Files:**
- Modify: `src/editor/partial_overlay.rs`, `src/editor/theme.rs`
- Test: `tests/partial_overlay.rs`

**Interfaces:**
- Produces:
  - `theme.rs`: `PARTIAL_NOTE_LINE_PX: f32 = 16.0`, `PARTIAL_CHORD_ROW_PX: f32 = 14.0`, `PARTIAL_NOTE_BLOCK_HALF_PX: f32 = 6.0`, `PARTIAL_TRAIL_AGE_MIN_ALPHA: f32 = 0.25`.
  - `pub struct NoteLineLayout { pub line: Rect, pub chord_row: Rect, pub trail_rect: Rect }` and `pub fn note_line_layout(rect: Rect, scale: f32, show_note_line: bool, show_chord_row: bool) -> NoteLineLayout`: `chord_row` is the bottom `PARTIAL_CHORD_ROW_PX*scale` of `rect` (zero height when `!show_chord_row`), `line` sits directly above it (zero height when `!show_note_line`), `trail_rect` is `rect` with its bottom raised by both heights (the trail strip keeps `PARTIAL_TRAIL_FRAC` of this rect).
  - `#[derive(Clone, Copy, Debug)] pub struct NoteBlock { pub midi: i32, pub rect: Rect, pub hue_deg: f32, pub strength: f32, pub name: &'static str }` and `pub fn collect_note_line(layout: &NoteLineLayout, memory: &NoteMemory, rect: Rect, sample_rate: f32, out_blocks: &mut Vec<NoteBlock>, out_ticks: &mut Vec<(f32, bool)>)` — one tick per semitone on the axis (`(x, is_c)`), one block (width `2*BLOCK_HALF_PX`) per bin with `strength > PARTIAL_BAR_S_MIN`; label positions are the semitone centres and never depend on the notes.
  - Painting: ticks (taller on C), a label `C{oct}` under every C tick, a coloured block with the pitch-class name (no octave) per drawn bar, brightness `0.4 + 0.6*strength`; trail segments in the Notes view get alpha multiplied by `lerp(1.0, PARTIAL_TRAIL_AGE_MIN_ALPHA, age_frac)` where `age_frac = (y - strip_top)/strip_h`. The Partials view trail is unchanged.
  - `show_note_line` gates the line; the chord row exists only with `show_harmony` (Task 10 draws into it).

- [ ] **Step 1: Write the failing tests**: `layout_stacks_chord_row_then_line_then_trail` (heights, order, `trail_rect.bottom() == line.top()` when both on; equals `rect.bottom()` when both off); `layout_scales`; `ticks_are_fixed_regardless_of_notes` (same ticks for empty and full memory); `one_tick_per_semitone_on_axis` (count equals the number of midis in range whose frequency maps on the axis; C ticks flagged at midi % 12 == 0); `blocks_only_for_drawn_bars`; `block_x_matches_bar_x`; `notes_trail_fades_with_age` (a segment at the strip's top has alpha factor 1.0, at the bottom `≈ PARTIAL_TRAIL_AGE_MIN_ALPHA`); `partials_trail_unchanged` (existing trail tests still pass untouched); `note_line_off_means_trail_rect_is_rect`.
- [ ] **Step 2: Run** → fail.
- [ ] **Step 3: Implement** and route `paint_notes_view` through `layout.trail_rect` for `trail_segments`.
- [ ] **Step 4: Run** `cargo test --test partial_overlay` → pass.
- [ ] **Step 5: Commit** `feat(overlay): fixed note-name line, lighter notes trail`.

---

### Task 10: Chord label and hover effects (§5.6)

**Files:**
- Modify: `src/editor/partial_overlay.rs`
- Test: `tests/partial_overlay.rs`

**Interfaces:**
- Consumes: `NotesLayers.chord` (shown readings), `missing_tones`, `ChordReading::{name, tone_pcs}`, `note_line_layout`, `NoteBlock`.
- Produces:
  - `pub struct ChordLabel { pub text: &'static str, pub pos: Pos2, pub hit: Rect, pub root_midi: i32, pub reading: ChordReading }` and `pub fn collect_chord_label(layout: &NoteLineLayout, layers: &NotesLayers, rect: Rect, sample_rate: f32, scale: f32) -> Option<ChordLabel>` — the label sits centred under the root's note-line block, in `chord_row`, at the **lowest** sounding bin (`strength > PARTIAL_BAR_S_MIN`) whose pitch class is the root; `text` is `quality.suffix()` (empty for a major triad); `hit` is the union of the text rect and the root block rect. `None` when `!show_harmony`, no shown chord, or the root has no sounding bin or is off-axis.
  - `pub fn chord_hover_tones(label: &ChordLabel) -> [bool; 12]` (the reading's chord tones).
  - `pub fn format_chord_hover(readings: &ChordReadings) -> String` → `"Am7 / C"` style: the best reading's full name (with slash), then `" · also reads as C, Am"` listing the other readings' names (omitted when none).
  - When the cursor is inside `label.hit`: (a) every bar, note-line block, outline and member dot of a sounding note whose pitch class is not in `chord_hover_tones` is drawn at alpha × 0.25 (the `dim` parameter threaded through `paint_aurora_bars`, the note line, outlines and dots); (b) each tone from `missing_tones(reading, sounding_midis)` that lands on the axis is drawn as a dashed outline block in the note line (no fill, pitch-class hue, name inside); nothing is drawn in the curve area for it; (c) the label is highlighted (faint backing). With no hover none of (a)-(c) is drawn.
  - `OverlayGui::hovered_text` returns `format_chord_hover` when the cursor is inside `label.hit` (priority: note outline → chord label → bar).

- [ ] **Step 1: Write the failing tests**:
  - `label_sits_under_lowest_root`: A2 and A3 both sounding, shown chord Am7 → `label.root_midi == 45` (A2) and `label.pos.x == freq_to_x(110.0, ..)`; with A2 absent → A3.
  - `major_triad_label_text_is_empty_but_has_a_hit_rect`: shown `C` → `text == ""`, `hit` contains the root block rect.
  - `label_none_when_off_or_no_chord_or_root_not_sounding` (Review Focus 1): each case → `None`.
  - `dim_set_marks_non_chord_tones`: reading Am7 + a sounding D5 → dimmed bars/blocks are exactly the D class (collect with a `dim` mask and compare the alphas in the built primitives, not pixels).
  - `missing_tone_block_for_em_without_g`: Em (E B) sounding → one dashed block at the G2 semitone x in the note line, none in the curve area.
  - `no_hover_no_dim_no_dashed`.
  - `format_chord_hover_lists_alternatives`: Am7 with C also reading → starts with `"Am7"`, contains `"also reads as"`; no alternatives → no suffix.
  - `hover_priority_outline_then_label_then_bar`.
  - `label_ignored_over_controls` (cursor over the row or Tune panel → no hover effect, no text).
- [ ] **Step 2: Run** → fail.
- [ ] **Step 3: Implement** collectors, painting, the dim mask and the hover wiring; the hover state is computed each frame from `cursor` (no persisted state).
- [ ] **Step 4: Run** `cargo test --test partial_overlay` → pass.
- [ ] **Step 5: Commit** `feat(overlay): chord label under its root with dim-and-dashed hover`.

---

### Task 11: Key readout, docs and checklist

**Files:**
- Modify: `src/editor/partial_overlay.rs`, `src/editor/theme.rs`, `docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md`, `docs/superpowers/STATUS.md`, `docs/superpowers/specs/2026-12-09-note-aurora-design.md` (status line), `CLAUDE.md`
- Create: `docs/superpowers/2026-12-09-aurora-bitwig-checklist.md`
- Test: `tests/partial_overlay.rs`

**Interfaces:**
- Produces:
  - `pub fn format_key_text(key: Option<&KeyGuess>) -> String` → `"A minor"`, or `"—"` for `None`.
  - Painting (when `show_harmony`, Notes view): the key text at the bottom left of the curve area directly above the note line (above `layout.line`), small, with a faint backing; `theme.rs`: `PARTIAL_KEY_TEXT_PX: f32 = 12.0`. The layout's `chord_row` exists whenever `show_harmony` is on (Task 9).
  - UI spec: new §10.9 "Note aurora" (bars, note line, chord label, readout, hover, the three switches, theme constants, the median, the 2 s note fade); amendments to §10.2 (strip raised by the note line and chord row; Notes-view trail fades with age), §10.3 (bars / note line / chord label use pitch-class hue), §10.5 (Layers group in Tune), §10.6 (new constants), §10.7 (code reference), §10.8 (fading outlines, bars first in the Notes view). Final constant values are recorded in the spec and `theme.rs`.
  - `STATUS.md`: rows for the new design and this plan; the design's status line set to IMPLEMENTED with the date once all tasks pass. `CLAUDE.md`: architecture entries for `note_tracker/memory.rs`, `note_tracker/harmony.rs`, and the new overlay layers, in the existing style.
  - `docs/superpowers/2026-12-09-aurora-bitwig-checklist.md`: numbered steps for Kim in Bitwig: the three Layers toggles, bar growth and decay on a held chord and a loop, the note-name line staying fixed, hover on a bar and on a label, dim-and-dashed on hover, the key text after about 20 s, the median steadiness, the 2 s fade and relight, paint-order feel (bars vs spectrum: where to change it), and the known limits.

- [ ] **Step 1: Write the failing tests**: `format_key_text_some_and_none`; `key_text_only_with_show_harmony_in_notes_view` (primitive-level: a `collect_key_text(layout, layers, settings) -> Option<(Pos2, String)>` returns `None` for the other cases); `layout_reserves_chord_row_only_with_harmony`.
- [ ] **Step 2: Run** → fail.
- [ ] **Step 3: Implement** the readout and `collect_key_text`; write the docs and the checklist. Verify each documented claim against the code (names, constants, defaults) before committing.
- [ ] **Step 4: Run** the full suite `cargo test --no-fail-fast` → no failures (re-run the known flaky test alone if it fails); `cargo build --release`.
- [ ] **Step 5: Commit** `feat(overlay): key readout; docs: UI spec §10.9, STATUS, CLAUDE.md and the aurora checklist` (stage exactly the files listed above).

---

## Self-review (done by the plan author)

- **Spec coverage:** §5.1 → Task 4; §5.2 → Tasks 1, 6; §5.3 bars → Tasks 7–8; §5.4 → Task 5; §5.5 → Task 9; §5.6 key → Tasks 2, 11, chords/hover → Tasks 3, 10; §5.7 → Task 6; §8 tests → each task; §6/§7 are non-goals (wind, mode names, pinning, audio-side memory, tinting) and have no task.
- **Type consistency:** `NoteMemory`, `ChordReadings`, `ChordReading`, `Quality`, `KeyGuess`, `NotesLayers`, `AuroraBar`, `NoteBlock`, `NoteLineLayout`, `ChordLabel` are each defined once and used with the names above; `PARTIAL_BAR_S_MIN` is shared by Tasks 7, 9, 10.
- **Proportion:** about twice the design's length, mostly tests and signatures; no function bodies except fixed values (Krumhansl-Kessler profiles).
- **Known judgement calls recorded for the builder:** the trail's age fade applies to the Notes view only; held notes draw outlines only (their member data is stale), the "dot fade" is the outline's fade; the chord-score weights are the implementer's, pinned by the Task 3 tests, not by exact numbers.
