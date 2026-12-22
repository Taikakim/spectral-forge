# Pitch source hub, and Chordification that follows it (design)

> **Status: IMPLEMENTED (2026-12-22, `feature/next-gen-modules-plans`; Bitwig check pending).** Approved by Kim 2026-12-22.
> Deviations from this text are listed under "As built" at the end. Check `docs/superpowers/STATUS.md` before relying on this document.

## 1. Intent

Kim wants the pitch-aware effects to follow pitch from a source chosen per slot. The note tracker
(`dsp::note_tracker`) is the new, steadier way to hear pitch. MIDI and the sidechain make it a
sound-design tool: for example, a sidechain synth or a MIDI clip decides the chord that the main
audio is bent into. Kim, 2026-12-22: "the harmoniser could also take in MIDI. And, any other
modules too which deal with pitch. Or, the audio pitch followers can also have sidechain audio
input as the source, this will make the effect more versatile as a sound design tool."

Start with Harmony › Chordification following the **chord**; then the other modules that deal with
pitch.

## 2. Goals, non-goals, anti-goals

**Goals**
- One central **pitch hub** in the pipeline that can produce every kind of pitch output and
  computes only what some slot asks for this block (Kim's idea: "a global source, which can output
  every mode, and which disables the ones not requested to conserve resources").
- Each pitch-aware slot picks its **pitch source**: `Spectrum` (today's behaviour), `Notes` (main
  input's tracked notes), `Sidechain notes`, `MIDI`.
- Chordification gets two **snap styles** on a switch, both kept because they sound different
  (Kim: "either might be interesting for sound design purposes"):
  - **By bin** (today's algorithm): every out-of-chord bin moves on its own toward the nearest
    chord tone.
  - **By note**: each tracked note of the main input moves as one harmonic series, all its partials
    by the same ratio, so its f0 lands on the nearest chord tone and its timbre holds.
- Later tasks (separate plans, after Chordification is judged by ear): Undertone and Harmonic
  Generator take fundamentals from the hub instead of their top-5 magnitude peaks; Companding takes
  its fundamental/overtone classes from note members; Kinetics' GravityWell `WellSource` folds into
  the hub sources.

**Non-goals**
- Rhythm's MIDI use (arpeggiator step on note-on) and Modulate's per-bin frequency use: not pitch
  following; untouched.
- Key/mode-following snap ("snap to the scale"): possible later, not now. Kim chose the chord.
- MIDI velocity or sample-accurate MIDI timing (v1 MIDI is block-start held notes, as today).

**Anti-goals**
- Existing presets must sound exactly as before: defaults are `Spectrum` + `By bin`.
- No cost when nothing asks: with no slot on a non-Spectrum source, no extra tracker or chord work
  runs (the trackers keep their existing gates for the overlay and `needs_notes`).
- Patent rule: analysis plus per-bin moves only. No note boxes, no note editing UI, no separation
  into stems, no resynthesis. "By note" moves the existing bins of a note's partial spans; it does
  not synthesise a note.

## 3. Constraints

- Audio thread: no allocation, no locks, no I/O (`assert_process_allocs`). Per-slot state is
  pre-allocated; the hub's buffers are fixed-size.
- Phase handling: `docs/superpowers/specs/2026-05-06-phase-handling.md` is authoritative for any
  bin move that changes a bin's frequency (By note moves partials by a non-integer bin ratio).
- UI: `docs/superpowers/specs/2026-04-23-ui-parameter-spec-design.md` for any curve/hover display;
  theme constants in `src/editor/theme.rs`.
- Per-slot settings persist like `slot_harmony_mode` (`Arc<Mutex<[T; 9]>>` in params, `persist_out!`,
  serde defaults so old projects load).
- Stereo modes: the trackers run per channel (Linked/Independent: L/R; MidSide: M/S); sidechain
  tracking is Mono (mid) or Stereo per `ScTrackMode`.

## 4. Approaches considered

1. **Pitch source per slot, module-side work** — each slot computes its own chord from the ctx.
   Rejected: duplicated work when several slots follow the same source.
2. **Source picker per module** (like Kinetics' `WellSource` today). Quickest for one module, but
   each module grows its own picker and chord copy; menus drift. Rejected.
3. **One global source for the whole plugin.** Simplest UI, but one slot could not follow MIDI while
   another follows the sidechain. Rejected.
4. **Global hub that produces every output lazily, per-slot selection (chosen by Kim).** The hub
   computes, per block and channel, only the outputs requested by the current slots' source
   settings; each slot reads the one it selected.

## 5. Design

### 5.1 Pitch frames

One `PitchFrame` per (source, channel, hop), fixed-size, `Copy` where practical:
- `pitches`: up to `MAX_NOTES` (16) entries `{ f0_hz, weight 0..1, note_id: Option<u32> }`
  (note_id only for the Notes source; MIDI uses equal-tempered f0 of held notes, weight 1).
- `pc_strength: [f32; 12]` and `bass_pc: Option<u8>`.
- `chord: Option<ChordReading>`: the stabilised chord (see 5.3).

Sources:
- **Spectrum**: today's `ctx.chromagram` (pitch classes only, `pitches` empty, `bass_pc` None).
  Chord: best of today's 24 templates, exactly as today (no stabiliser), so presets do not change.
- **Notes**: the main input's notes for this channel (`ctx.notes`).
- **Sidechain notes**: `ctx.sc_notes` (Mono: the mid's notes for both channels; Stereo: per channel).
- **MIDI**: `ctx.midi_notes` held notes, used **directly** as the snap target set (Kim,
  2026-12-22): no chord recognition, no dwell, no hold; any voicing works, a single held key snaps
  everything to that pitch class; no keys held = no target = pass-through.

### 5.2 Hub and gating

- Each `ModuleSpec` gains a way to say which of its modes are pitch-aware; each slot's chosen
  source is a persisted per-slot setting (`slot_pitch_source: [PitchSource; 9]`, default Spectrum).
  The hub computes the union of sources requested by slots whose current mode is pitch-aware.
- Requesting Notes opens the main note gate; Sidechain notes opens the sidechain note gate (only
  with an aux input present); MIDI needs nothing new; Spectrum keeps `needs_chromagram`.
- **By note** always needs the main input's notes (it moves the main input's tracked partials),
  whatever the chord source is; requesting it opens the main note gate.
- The existing gates (`notes_gate`, `sc_partials_gate`) take the hub's requests as an extra input,
  so the overlay and `needs_notes` keep working. The trackers still reset on a rising gate edge.
- The frames are built once per hop inside the STFT closure after the trackers ran, and passed to
  modules through `ModuleContext` (e.g. `pitch: Option<&PitchFrames>`), read by source.

### 5.3 Chord from pitches (Notes, Sidechain notes)

- Reuse the aurora's pure chord logic (`dsp::note_tracker::harmony::rank_chords`,
  `ChordStabilizer`; nine qualities, bass-weighted, 0.3 s dwell). It is fixed-size already; the
  builder must verify `rank_chords`/`ChordStabilizer::update` never allocate and keep them
  allocation-free (the GUI-only `explain`/`name` strings stay GUI-only).
- Pitch-class strengths from the source: Notes/Sidechain: a short decaying accumulator like the
  aurora's chord accumulator (`TAU_CHORD_S` 0.5 s) over the notes' f0, weighted by confidence and
  level as the aurora does. (MIDI bypasses this section, see 5.1.) The stabiliser runs per (source, channel) in the hub, not per slot.
- No chord (fewer than two classes, a tie, silence): the hub **holds the last chord for 1 s**,
  then reports none. With no chord the module passes the audio through unchanged.

### 5.4 Chordification snap styles

Per-slot setting `slot_chord_snap: [ChordSnap; 9]` with `ByBin` (default) and `ByNote`; shown in the
Harmony popup when the mode is Chordification, under the source choice.
- **By bin**: today's algorithm with the chord from the selected source. AMOUNT, THRESHOLD,
  SPREAD, MIX keep their current meaning.
- **By note**: for each Active (or Born) note of the main input on this channel, ratio
  r = f_target / f0, where f_target is the nearest chord tone (in the octave nearest f0). Every
  member partial's span (`Partial::low_k..=high_k`) is moved to `k × r`, with fractional-bin
  placement and phase advanced per the phase-handling spec. AMOUNT × SPREAD scales the move in
  cents (as today's snap), THRESHOLD gates notes by level, MIX blends. Bins not in any note's
  spans are left alone. A note already on a chord tone is not moved. Coasting/Dying notes are not
  moved (their partials may be gone).
- The curves keep their per-bin evaluation where it makes sense (THRESHOLD, MIX at the note's f0
  bin for By note).

### 5.5 UI

- Harmony popup: a "Pitch source" row (Spectrum / Notes / Sidechain notes / MIDI) for pitch-aware
  modes, and a "Snap" row (By bin / By note) for Chordification. Hover hints say what each does,
  and for Sidechain notes that it needs an aux input; for By note that it needs tonal material.
- The source choice is per slot and persists; switching it never clicks (the snap fades over one
  hop when the chord changes from some to none).

### 5.6 Tests (to be detailed in the plan)

Pure: chord-from-pitches per source, the 1 s hold, MIDI chord; By-note ratio and target choice;
gating union; persistence round-trip and old-project defaults. Audio: Spectrum + By bin output is
bit-identical to today's on a fixture; no-allocation test with every source and both snap styles;
By note keeps a synthetic harmonic tone's harmonic ratios (all partials moved by the same ratio).

## 6. Left to the builder

- Exact types and where the hub lives (a new `src/dsp/pitch_hub.rs` is suggested).
- How the per-mode "pitch-aware" flag is expressed on `ModuleSpec`.
- Fractional-bin placement method for By note (within the phase-handling spec).
- Chord strength accumulator details for Notes/Sidechain (follow the aurora's).

## 7. Calls made after the builder check (Claude's, for Kim to check)

- **Linked stereo shares one decision.** In Linked mode the hub sums both channels' pitch-class
  strengths into one chord per hop, and By note uses channel 0's notes (mid in MidSide) to drive
  the moves on both channels, so L and R never disagree in pitch. Independent and MidSide stay per
  channel. Spectrum + By bin keeps today's per-channel behaviour (bit-identical anti-goal).
- **By note adds, like By bin.** Moved energy is added at the destination; the source bins keep
  `1 - mix` of their energy (no holes beyond what MIX asks). A partial shared by two notes (octave
  partials) moves with the lower note.

## 8. Kim's answers (2026-12-22)

1. MIDI: the held keys are used directly as the snap set (5.1).
2. By note on a slot whose input an earlier slot changed: accepted as a documented limit. The
   trackers hear the plugin's dry input, so By note moves the bins where the dry partials were.
   The Harmony popup hover for By note says so.

## As built (2026-12-22)

Added after implementation (`feature/next-gen-modules-plans`, commits `369a685` … `892b27b`). Where
this list and the sections above differ, the code and this list win.

- **Linked stereo (chord):** channel 0's Notes / Sidechain chord accumulates channel 0's current
  notes plus channel 1's previous-hop notes (Sidechain: only in Stereo sc mode). Channel 1 reads
  channel 0's target (`PitchHub::mirror_channel0`). Switching the stereo mode clears channel 1's
  chord state (`set_linked`). Not the summed pitch-class strengths of §7.
- **Linked stereo (By note):** as §7 says, channel 0 drives both channels. Channel 0 plans from its
  own notes (THRESHOLD test, r, MIX, the θ accumulator, the owned spans and harmonic numbers) and
  stores the plan in fixed module state; channel 1 plans nothing and advances no θ, it replays that
  plan on its own bins (same spans, r, MIX and rotation) and passes through when channel 0 left no
  plan for the hop. Independent and Mid/Side move each channel's own notes. (The first build moved
  each channel's own notes in Linked; the final review corrected it.)
- **Audio-side note weight:** `memory::evidence_weight` (shared with the overlay). Threshold proxy =
  loudest note level − 60 dB, floor −96 dB. The hub reuses `NoteMemory`, so octave doublings count once,
  as in the aurora.
- **Context type:** `ModuleContext::pitch: Option<&PitchHub>` (not the `PitchFrames` of §5.2). No
  per-source `PitchFrame` type was built; the hub stores one `ChordTarget` per source and channel.
- **Target loss:** the snap fades over one hop at 0.5 × MIX, then passes through. Switching between
  two sources that both have a target changes instantly, like a chord change.
- **By note, harmonics:** harmonic h = member index + 1. The (−1)^k Hann-parity sign is removed at the
  source bin and restored at the destination. Under PLPV the moved bins' phase is written into the
  shared unwrapped-phase buffer, overriding an earlier slot's PLPV phase edit at those bins.
- **By note, rotation:** a note is moved only while its plan is non-zero (1-cent floor, above
  THRESHOLD, off a chord tone). While it is not moved its partials keep their input phase and its
  accumulator θ is held, not reset. When it moves again the rotation resumes from the held θ. Only target
  loss fades. f0 floor `BY_NOTE_MIN_F0_HZ` = 27.5 Hz (A0).
- **By note, tracked states:** only Born / Active notes move; Coasting and Dying notes do not.
