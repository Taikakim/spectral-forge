# Pitch Source Hub + Chordification Implementation Plan

> **Status: IMPLEMENTED (2026-12-22, `feature/next-gen-modules-plans`; Bitwig check pending: `docs/superpowers/2026-12-22-pitch-hub-bitwig-checklist.md`).** Check `docs/superpowers/STATUS.md`.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A central pitch hub that produces chord targets from four sources (Spectrum, main Notes, Sidechain notes, MIDI) only when a slot asks, and Harmony › Chordification following the chosen source with a By bin / By note snap switch.

**Architecture:** A new pure-ish module `src/dsp/pitch_hub.rs` owns the per-(source, channel) chord state (fixed arrays, no allocation). The pipeline asks it, per block, which sources the slots request (a pure function of slot types, Harmony modes, sources and snaps), opens the tracker gates accordingly, feeds it per hop after the trackers ran, and passes the result to modules through a new `ModuleContext::pitch` field. Per-slot `PitchSource` and `ChordSnap` persist like `slot_harmony_mode`.

**Tech Stack:** Rust, nih-plug (CLAP), egui; existing `dsp::note_tracker::harmony::{rank_chords, ChordStabilizer}`.

**Spec:** `docs/superpowers/specs/2026-12-22-pitch-source-hub-design.md` (approved by Kim 2026-12-22).

## Global Constraints

- Audio thread: no allocation, no locks, no I/O (`assert_process_allocs`); hub buffers fixed-size, allocated in `new()`.
- Defaults `PitchSource::Spectrum` + `ChordSnap::ByBin` must reproduce today's Chordification output bit-identically (spec §2 anti-goal).
- No extra tracker or chord work when no slot uses a non-Spectrum source or By note (spec §2).
- Patent rule: analysis plus per-bin moves only; no synthesis of notes, no separation, no note editing UI.
- Phase: any frequency-changing bin move follows `docs/superpowers/specs/2026-05-06-phase-handling.md` (every phase accumulator wrapped to `(-π, π]` after each update; no linear blend of audible phases).
- Spec values: Notes/Sidechain chord accumulator tau 0.5 s (`TAU_CHORD_S`), stabiliser dwell 0.3 s (`CHORD_DWELL_S`), chord hold after loss **1.0 s**; MIDI held keys used directly (no recognition, no dwell, no hold); By note moves Born/Active notes only, adds at the destination, source keeps `1 - mix`, a partial shared by two notes moves with the lower note.
- Per-slot settings persist via `persist_out!` / `persist_in!` with serde defaults; old projects load with the defaults.
- Never stage `.claude/scheduled_tasks.lock`, `Cargo.toml` or `examples/note_stats.rs`; stage files explicitly. Never use the Fable model. Commit trailer: `Co-Authored-By: <model> <noreply@anthropic.com>` only.
- Full suite before each commit: `cargo test --no-fail-fast` (known flake `instantaneous_freq_pipeline`: re-run alone).

**Plan ruling (deviation from spec §7, Linked stereo):** the channel closure runs ch0 then ch1 within a hop, so ch1's notes for the current hop do not exist yet when ch0 decides. In Linked mode the hub feeds channel 0's chord accumulator with ch0's current notes **plus ch1's notes from the previous hop** (`main_notes(1)` before ch1's tracker runs), and channel 1 reads channel 0's target. The chord target works as described. **By note part, corrected in the fix wave to spec §7:** in Linked, channel 0 plans the moves from its own notes (which notes, r, MIX, the θ accumulator, the owned spans and harmonic numbers) and channel 1 replays that plan on its own bins (same spans, r, MIX and rotation, no accumulator of its own), so L and R never disagree in pitch or phase. Independent and Mid/Side still move each channel's own notes. Cost if wrong: a one-hop-late contribution from R in the chord target.

## Review Focus

1. Switching a slot's source while audio plays (e.g. Notes → MIDI → Spectrum): no click, no stale chord from the previous source; the new source starts from its own state.
2. Sidechain notes selected with no aux input connected: pass-through, no panic, no tracker started.
3. MIDI selected with no keys held, then keys pressed mid-note: pass-through until a key is held, then snapping from the next block.
4. FFT size or sample-rate change while Notes is selected: the hub resets with the trackers; no stale accumulator.
5. Two Harmony slots on different sources (one MIDI, one Notes) in the same project: each follows its own; requests are the union.

Each line has its test in the owning task (marked **[RF n]**).

---

### Task 1: Pitch hub core (pure logic)

**Files:**
- Create: `src/dsp/pitch_hub.rs` (add `pub mod pitch_hub;` in `src/dsp/mod.rs`)
- Test: `tests/pitch_hub.rs`, `tests/pitch_hub_alloc.rs`

**Interfaces:**
- Consumes: `dsp::note_tracker::harmony::{rank_chords, ChordStabilizer, ChordReading, CHORD_MIN_STRENGTH, CHORD_DWELL_S}`, `dsp::note_tracker::memory::TAU_CHORD_S`, `dsp::modules::harmony_helpers::{best_chord_template, CHORD_TEMPLATES_24}`, `dsp::note_tracker::Note`.
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)] pub enum PitchSource { #[default] Spectrum, Notes, SidechainNotes, Midi }`
  - same derives `pub enum ChordSnap { #[default] ByBin, ByNote }`
  - `#[derive(Clone, Copy, Debug, Default, PartialEq)] pub struct ChordTarget { pub tones: [bool; 12], pub root_pc: u8 }` (`tones` all false = no target)
  - `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub struct HubRequests { pub spectrum: bool, pub notes: bool, pub sc_notes: bool, pub midi: bool, pub main_notes_for_by_note: bool }` with `fn needs_main_notes(&self) -> bool` (notes || main_notes_for_by_note)
  - `pub const CHORD_HOLD_S: f32 = 1.0;`
  - `pub struct PitchHub` with `new() -> Self`, `reset(&mut self, sample_rate: f32, fft_size: usize)`, `begin_block(&mut self, req: HubRequests)`, `update_spectrum(&mut self, ch: usize, chroma: &[f32; 12])`, `update_notes(&mut self, src: PitchSource, ch: usize, notes: &[Note], extra: &[Note])` (`extra` = the other channel's previous-hop notes in Linked, else empty), `update_midi(&mut self, held: &[bool; 128])`, `target(&self, src: PitchSource, ch: usize) -> Option<ChordTarget>`.
  - `pub fn hop_dt(sample_rate: f32, fft_size: usize) -> f32` = fft/4/sr.

Behaviour:
- Spectrum: target = tones of `CHORD_TEMPLATES_24[best_chord_template(chroma).0]`, root from the index (0..=11 major root, 12..=23 minor root −12); no stabiliser, no hold (bit-identity with today).
- Notes/SidechainNotes: per (source, ch) a `[f32; 12]` accumulator decaying with `exp(-dt/TAU_CHORD_S)`, credited `dt × weight` per Born/Active note at its pitch class (weight = the aurora's: confidence-and-level weighting as in `partial_overlay`'s `note_weight`/calm weight; reuse the existing pure fn if one exists, else confidence); strengths = `1 - exp(-acc)` thresholded at `CHORD_MIN_STRENGTH`; bass = pitch class of the lowest Born/Active note; `rank_chords` → `ChordStabilizer::update(dt, ..)`; best reading's `tone_pcs()` and `root_pc` → target. When the stabilised reading is empty, keep the last target for `CHORD_HOLD_S`, then none.
- Midi: `tones[pc] = any held key with that pc`; root = lowest held key's pc; none when nothing is held.
- Sources not requested in `begin_block` are not updated and their state is cleared on the request's rising edge **[RF 1]**.

- [ ] **Step 1: Write failing tests** in `tests/pitch_hub.rs`:
  - `spectrum_target_matches_todays_template` — chroma C,E,G → tones {0,4,7}, root 0; chroma A,C,E → {9,0,4} root 9 (A minor).
  - `midi_held_keys_are_the_target_directly` — keys 60 (C) only → tones {0}; 60+67 (power chord) → {0,7}; 60,62,64,67,69 → those five pcs; root = lowest key's pc; no keys → `target(..) == None`. No dwell: the target changes on the first `update_midi` after the keys change.
  - `notes_chord_settles_after_the_dwell` — feed C3/E3/G3 Active notes every hop at 48 kHz/2048: `None` before 0.3 s + accumulation, C major `{0,4,7}` by 0.6 s.
  - `notes_chord_holds_one_second_after_silence` — after C major is established, feed empty notes: target still C major at 0.9 s, `None` at 1.4 s (the accumulator decay plus `CHORD_HOLD_S`; assert the hold starts when the stabilised reading empties).
  - `coasting_and_dying_notes_do_not_feed_the_chord`.
  - `linked_extra_notes_count` — ch0 notes C,E plus extra G → C major.
  - `unrequested_source_restarts_clean` **[RF 1]** — establish Notes target, `begin_block` without notes for one block, request again: `target == None` until the dwell passes again.
  - `reset_clears_everything` **[RF 4]**.
  - In `tests/pitch_hub_alloc.rs` (copy the allocation-guard pattern of `tests/note_tracker_alloc.rs`): `hub_updates_never_allocate` over all four sources for 200 hops, and `rank_chords_and_stabilizer_never_allocate`.
- [ ] **Step 2: Run** `cargo test --test pitch_hub --test pitch_hub_alloc` — expect compile failure (module missing).
- [ ] **Step 3: Implement** `src/dsp/pitch_hub.rs` as specified. If `rank_chords` or `ChordStabilizer::update` allocates, make it allocation-free without changing its results (the aurora tests in `tests/note_memory.rs` must stay green).
- [ ] **Step 4: Run** the two test files, then `cargo test --test note_memory` — all pass.
- [ ] **Step 5: Commit** `feat(pitch): pitch hub core with Spectrum, Notes, Sidechain and MIDI chord targets`.

### Task 2: Per-slot Pitch source and Snap settings

**Files:**
- Modify: `src/params.rs` (fields next to `slot_harmony_mode` ~241/463, `persist_out!` ~1183, `persist_in!` arm), `src/dsp/fx_matrix.rs` (~489), `src/dsp/modules/mod.rs` (trait defaults ~427), `src/dsp/modules/harmony.rs` (store them), `src/dsp/pipeline.rs` (~1093, push each block like harmony modes)
- Test: `tests/persist_roundtrip.rs` (key list at :56), `tests/harmony_module.rs`

**Interfaces:**
- Consumes: Task 1 `PitchSource`, `ChordSnap`.
- Produces: `params.slot_pitch_source: Arc<Mutex<[PitchSource; 9]>>`, `params.slot_chord_snap: Arc<Mutex<[ChordSnap; 9]>>` (persist keys `"slot_pitch_source"`, `"slot_chord_snap"`); trait `SpectralModule::set_pitch_source(&mut self, _: PitchSource) {}` and `set_chord_snap(&mut self, _: ChordSnap) {}`; `FxMatrix::set_pitch_sources(&[PitchSource; 9])`, `set_chord_snaps(&[ChordSnap; 9])`; `HarmonyModule::{pitch_source(), chord_snap()}` getters.

- [ ] **Step 1: Failing tests:** extend the persist key list with both keys and a round-trip of non-default values (slot 3 = Midi/ByNote); `old_project_without_pitch_keys_loads_defaults`; in `tests/harmony_module.rs` `fx_matrix_pushes_pitch_source_and_snap_to_harmony_slots`.
- [ ] **Step 2: Run** `cargo test --test persist_roundtrip --test harmony_module` — FAIL (fields missing).
- [ ] **Step 3: Implement** mirroring `slot_harmony_inharmonic_submode` exactly (lock pattern `try_lock` on the audio side).
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(pitch): per-slot pitch source and chord snap settings, persisted`.

### Task 3: Pipeline gating and context

**Files:**
- Modify: `src/dsp/pitch_hub.rs` (add `hub_requests`), `src/dsp/partial_tracker/bank.rs` (`notes_gate`, `sc_partials_gate` gain a `HubRequests` input), `src/dsp/pipeline.rs` (gates ~625-645, per-hop feed after the trackers ~1430-1445 and the chromagram ~1410, `hop_ctx.pitch`, `reset` calls `hub.reset`), `src/dsp/modules/mod.rs` (`ModuleContext::pitch`, `None` in `new`)
- Test: `tests/pitch_hub.rs`, `tests/partials_pipeline.rs` (or a new `tests/pitch_hub_pipeline.rs`), `tests/pitch_hub_alloc.rs`

**Interfaces:**
- Consumes: Tasks 1-2.
- Produces: `pub fn hub_requests(slot_types: &[ModuleType; 9], harmony_modes: &[HarmonyMode; 9], sources: &[PitchSource; 9], snaps: &[ChordSnap; 9]) -> HubRequests` (only Harmony slots in Chordification count in this plan; Spectrum requested by such a slot on Spectrum; `main_notes_for_by_note` when such a slot is ByNote); `ModuleContext::pitch: Option<&'block PitchHub>` (modules call `target(source, ch)`); the gates: `notes_gate(slot_types, overlay_notes_view, req)` opens on `req.needs_main_notes()`, sidechain note layer opens on `req.sc_notes && has_aux`.
- Linked feed per the plan ruling; Independent/MidSide per channel; Sidechain Mono: both channels read the mid's notes.

- [ ] **Step 1: Failing tests:** `hub_requests_union_of_two_slots` **[RF 5]** (slot 0 Midi, slot 2 Notes ByNote → midi, notes, main_notes_for_by_note); `defaults_request_only_spectrum`; `non_chordification_harmony_requests_nothing`; pipeline: `sidechain_notes_without_aux_is_passthrough` **[RF 2]** (pipeline with a Harmony/Chordification/SidechainNotes slot, no aux input: output equals input, sidechain tracker not started); `fft_size_change_resets_hub` **[RF 4]**; alloc: `pipeline_with_every_source_never_allocates`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement.** Requests are computed once per block from snapshots already taken (`slot_types_snap`, the harmony modes pushed in Task 2) — no extra locks; `try_lock` with the previous value as fallback.
- [ ] **Step 4: Run** focused tests, then the full suite.
- [ ] **Step 5: Commit** `feat(pitch): pipeline gates and context for the pitch hub`.

### Task 4: Chordification By bin follows the hub

**Files:**
- Modify: `src/dsp/modules/harmony.rs` (`process_chordification` ~445)
- Test: `tests/harmony_module.rs`

**Interfaces:**
- Consumes: `ctx.pitch`, `HarmonyModule::pitch_source()`.
- Produces: By bin snapping toward `target.tones` instead of the template; with `PitchSource::Spectrum` and no `ctx.pitch` it falls back to today's chromagram path.

- [ ] **Step 1: Failing tests:** `spectrum_by_bin_is_bit_identical_to_before` (store today's output for a fixed bins/chroma/curves fixture as a literal or compute it with a copy of the old function in the test; assert exact equality with the hub path); `midi_target_snaps_toward_held_pitch_classes` (target {0} → an off-target bin moves toward C); `no_target_is_passthrough` **[RF 3]** (Midi source, no keys: bins unchanged; then keys held: snapping on the next process call); `source_switch_has_no_stale_chord` **[RF 1]**.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement**; keep AMOUNT/THRESHOLD/SPREAD/MIX semantics unchanged. When the target goes from some to none (or the source changes), the snap fades out over one hop instead of stopping (spec §5.5); add `target_loss_fades_over_one_hop` to Step 1.
- [ ] **Step 4: Run** — PASS, plus `cargo test --test harmony_module --test curve_layout`.
- [ ] **Step 5: Commit** `feat(harmony): Chordification By bin follows the selected pitch source`.

### Task 5: Chordification By note

**Files:**
- Modify: `src/dsp/modules/harmony.rs` (new `process_chordification_by_note`, per-slot state: `note_phase: [(u32 /*note id*/, [f32; 2] /*per channel*/); MAX_NOTES]` or equivalent fixed table, and a scratch output buffer allocated in `reset`)
- Test: `tests/harmony_module.rs`, `tests/pitch_hub_alloc.rs`

**Interfaces:**
- Consumes: `ctx.notes`, `ctx.partials` (spans `low_k..=high_k`, ids; `Note::members` hold `Partial::id + 1`), `ctx.pitch`, `chord_snap()`.
- Produces: By note behaviour.

Algorithm (decided here, spec §5.4):
- For each Born/Active note with level above THRESHOLD (curve sampled at the note's f0 bin, compared like today's per-bin magnitude gate): target pitch = nearest chord tone to f0 in cents (ties: lower); r = 2^(snap_cents/1200) where snap_cents = (target − f0 in cents) × AMOUNT × SPREAD (both sampled at the f0 bin, clamped 0..1 as today). Skip if |snap_cents| < 1.
- Ownership: a partial id listed by several notes belongs to the note with the lowest f0.
- Phase: per note and channel an accumulator θ += 2π · f0 · (r − 1) · hop / sr, wrapped to (−π, π] after every update (phase spec §1); harmonic h's bins are rotated by wrap(h · θ). Accumulators of notes that disappear are dropped; a new note starts at 0.
- Move: for each owned member partial (harmonic h), each bin k in `low_k..=high_k` is placed at k·r, split linearly between floor and ceil destination bins (magnitude weights, rotated phase), scaled by MIX, added into a scratch spectrum; the source bin keeps `1 − MIX`. Destinations outside 1..n−1 are dropped. Bins in no owned span are untouched. Add the scratch into `bins` at the end.
- Linked: channel 0 plans and channel 1 replays the plan (fix wave, spec §7); Independent / Mid/Side: each channel its own notes.

- [ ] **Step 1: Failing tests:** `by_note_keeps_harmonic_ratios` (synthetic tone f0 = 220·2^(50/1200) with 6 harmonics as partials + one note; target A → after processing the energy centroid of every harmonic is at h·220 Hz ± 0.5 bin); `note_on_a_chord_tone_is_not_moved` (bins bit-identical); `coasting_note_is_not_moved`; `moved_energy_adds_at_destination` (destination bin with existing content: result = existing + moved); `shared_partial_moves_with_the_lower_note`; `phase_accumulator_stays_wrapped` (10 000 hops, |θ| ≤ π); `by_note_without_notes_is_passthrough`; alloc `by_note_never_allocates`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** focused, then full suite.
- [ ] **Step 5: Commit** `feat(harmony): Chordification By note moves each note as one harmonic series`.

### Task 6: Harmony popup rows, hovers, docs

**Files:**
- Modify: `src/editor/harmony_popup.rs` (rows "Pitch source" and, for Chordification, "Snap"), `src/editor/theme.rs` (any sizes), CLAUDE.md (architecture: `dsp/pitch_hub.rs`, `ModuleContext::pitch`), `docs/superpowers/STATUS.md`, the spec (As-built section), new `docs/superpowers/2026-12-22-pitch-hub-bitwig-checklist.md`
- Test: `tests/harmony_module.rs` or a popup unit test where the existing popup code is testable (labels/hints tables)

**Interfaces:**
- Consumes: Task 2 params.
- Produces: UI only.

Hover texts (≤ 200 chars each, exact wording is the implementer's, content fixed): Spectrum = today's whole-spectrum chord, major/minor only; Notes = chord from the tracked notes of this input, steadier, nine chord types; Sidechain notes = chord from the sidechain's tracked notes, needs an aux input; MIDI = the held keys are the chord, any voicing; By bin = every off-chord bin moves on its own; By note = each tracked note moves whole so its timbre holds, needs tonal material, and it hears the plugin's dry input, so after another effect it moves where the dry partials were (spec §8.2).

- [ ] **Step 1: Failing tests:** `popup_tables_cover_every_source_and_snap` (every `PitchSource`/`ChordSnap` variant has a label and a non-empty hint ≤ 200 chars); `by_note_hint_mentions_dry_input`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** the rows (selecting writes `params.slot_pitch_source.lock()[slot]` / `slot_chord_snap`), rows visible for Chordification only in this plan; docs; checklist (load a Harmony/Chordification slot; each source audibly follows: MIDI chord from a clip, sidechain synth bends the main audio, Notes on a bass+pad; By bin vs By note A/B on a vocal or pad; no keys held = dry; switching source while playing does not click).
- [ ] **Step 4: Run** full suite; `cargo build --release`.
- [ ] **Step 5: Commit** `feat(harmony): Pitch source and Snap in the Harmony popup; docs and Bitwig checklist`.
