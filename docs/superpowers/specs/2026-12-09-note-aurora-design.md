# Note aurora, steadier markers and harmony readout — design

**Status:** APPROVED by Kim 2026-12-09 (look confirmed on the mockups: aurora bars, note-name line, one chord label under its root with dim-and-dashed hover). BUILT 2026-12-09 (plan `2026-12-09-note-aurora.md`, 11 tasks); small deviations from this text are recorded under "As built" in §5, so it is not marked IMPLEMENTED until Kim has judged it in Bitwig (`../2026-12-09-aurora-bitwig-checklist.md`). · **Date:** 2026-12-09
**Builds on:** [`2026-12-09-tracker-stage2-calm-notes-design.md`](2026-12-09-tracker-stage2-calm-notes-design.md)
(implemented; Calm and the Notes view are its deliverables). Display behaviour lands in the UI spec
[`2026-04-23-ui-parameter-spec-design.md`](2026-04-23-ui-parameter-spec-design.md) §10 (new §10.9, with
amendments to §10.2, §10.3 and §10.8) when this is approved; that spec stays authoritative.
**Patents:** see §8 of the stage-2 design. This design stays inside it: analysis and display only.

## 1. Intent and why

Kim tried stage 2 in Bitwig (2026-12-09). Calm is calmer, but:

- the markers are still **impossible to track with the mouse**, and they **stutter a bit**;
- the real goal is to see **at one glance which notes are present**, without playing catch with small
  moving dots. "Most users are interested in the notes present, which dictate how the harmonic
  modules process the sound."

So the overlay gains a calm, glanceable **memory of recent notes**: soft vertical bars at the
detected pitches that grow brighter and longer the more a pitch has sounded lately (so the scale and
harmony show through), a fixed note-name line, and an optional key / chord readout. The dots,
trails and hover stay; the new layers are options.

## 2. Goals, non-goals, anti-goals

**Goals**

1. **Steadier markers.** A median over the last few hops of each marker's frequency before the Calm
   glide, so a one-hop wrong value does not move the marker.
2. **Aurora bars (Notes view).** One vertical bar per note, at the note's semitone, centred on the
   note's dot level and extending up and down. Same width as the dot, soft horizontal falloff,
   softly rounded ends. Length and brightness follow loudness and certainty, and **accumulate**:
   a pitch that sounded again recently adds to the bar's length and brightness; it then decays.
   Bars have a fade-out lifetime and relight on reactivation. The whole bar is a hover target and
   names the note.
3. **Fade, don't vanish.** A note's dot and outline fade towards the background over about 2 s
   instead of disappearing, and relight when the pitch returns.
4. **Fixed note-name line** along the bottom edge of the curve area: one tick per semitone, labels
   on every C and on every lit note. Positions never move.
5. **Harmony readout** (option): stationary text at the bottom left of the curve area with the
   estimated key and mode, and the current **chord** as its abbreviated quality (`m`, `m7`, `7`, ...)
   under the chord's root in the note-name line; hovering it dims the notes it does not explain and
   marks its missing chord tones.
6. **Every new layer is switchable** (bars, note names, readout). The trail strip stays, drawn
   lighter.

**Non-goals**

- No change on the audio thread, the overlay ring, `ctx` or the tracker. Harmonic modules do not
  read any of this yet (see §6).
- No wind dispersal on the bars' upper half (Kim's idea, parked: §7).
- No note boxes, no editing, no separation or resynthesis (stage-2 design §8).
- Mode names were parked here; the key readout has since learned them (see "Key in three steps" in §5).
- Bars are Notes-view only. The Partials view keeps its dots, trails and hover as now.

**Anti-goals** (a failure even if it works)

- Bars that crawl, flicker or jump: they are the stable layer.
- A busy picture that hides the curves and nodes the user is editing.
- A readout that states a key or chord it is not sure of: unsure shows "—".
- Anything that looks like a piano-roll editor.

## 3. Constraints

- **GUI side only.** All new logic runs in the editor from the note frames the overlay already
  receives; nothing is added to the audio thread, `OverlayItem`, `ModuleContext` or the bridge.
- **Real-time rules untouched.** No allocation on the audio thread; GUI-side per-frame work is
  bounded and uses fixed-size state (no unbounded growth).
- **Authoritative spec.** UI spec §10 governs display. This design amends it (§5.6); the build
  updates the spec in the same change. If the spec and this design disagree on a detail the builder
  cannot settle, stop and ask Kim.
- **Theme constants** go in `src/editor/theme.rs` only.
- **Compatibility.** New persisted settings fields have serde defaults, so old saves load. A saved
  value out of range loads as the default for that field only.
- **Paint order** (Kim on "drawn under everything": "I'll have to see how it feels", so this is a first guess to try in Bitwig; keep the bar paint call easy to move, e.g. one function called from one place). The overlay is painted after the spectrum and before the curves and nodes
  (`src/editor_ui.rs`, "2b. Partial overlay"). Bars are drawn first within that slot, then trail,
  dots, outlines, note line, readout. So bars sit over the spectrum and **under the curves, nodes,
  trail and dots**. This is the reading of "drawn under everything" (my call: Kim to confirm).
- No Fable model use for building or reviewing this (CLAUDE.md).

## 4. Approaches considered

1. **Display-only, GUI-side memory (chosen).** A pure struct (no egui) holds the pitch memory and
   the harmony estimates and is fed from the note frames in the editor, beside `CalmMarkers`.
   No audio-thread risk, no ring or state change. The memory starts empty when the editor opens
   and refills within seconds; modules cannot use it yet. Because it is a pure struct it can move to
   the audio side later.
2. **Memory on the audio side** (`ctx.harmony`, shared by the display and the Harmonic module).
   One source of truth, but audio-thread work, a new ring field, and a data shape designed before
   the Harmonic module's design exists. Rejected for now.
3. **Bars from the current frame only** (tracers without memory). Simplest, but the memory is what
   makes scale and harmony visible, which is the point. Rejected.

Kim left the how to the builder after approach 1 was recommended; the choice is recorded here as my
call.

## 5. The design

**Settled during the builder check (my calls):**
- **Memory lifetime.** A hop gap (transport stop, seek, loop, a stalled GUI) does **not** clear the
  memory: it ages by the elapsed time of the gap (`gap_hops * hop_dt`, with the gap size capped at
  one `tau_key`). A sample-rate, FFT-size or overlay-source change clears it. A Partials/Notes
  switch or turning the overlay off keeps it and ages it by wall-clock time while it is not fed.
  This keeps "what was played lately" across a looped section.
- **Bar and note-line colour** always use the **pitch-class hue**, whatever the dot hue mode is
  (ID or Pitch). A bar belongs to a semitone, not to a note id, so an id colour would change on
  every retrigger. The dots keep their own hue mode.
- **"The dot"** for the bar's centre and width is the note's **f0 outline** (position at f0 and note
  level, `PARTIAL_NOTE_MARKER_RADIUS`), not a member dot and not the loudest member.

**As built (2026-12-09; the code and UI spec §10.9 are the source of truth where they differ from this text):**
- **The memory survives closing and reopening the editor window** (the editor's user state lives
  as long as the plugin instance), unlike §4 approach 1's "starts empty when the editor opens". The
  first update after a reopen ages it by the real elapsed time since the previous update, capped at
  `TAU_KEY_S` (now the key window, at least 60 s; later stalls: 1 s per GUI frame). A new plugin
  instance starts empty.
- **Memory ageing source.** By hop clock while note frames flow; by wall clock only after
  `WALL_AGE_AFTER_S` = 0.25 s without a fed note frame (never both for the same span: the first feed
  afterwards calls `forget_hop`). A change of source, sidechain mode or stereo mode also clears it.
- **Estimate cadence.** Key and chord readings are recomputed every 4th fed note frame
  (`LAYER_ESTIMATE_EVERY`, about 46 ms at FFT 2048 / 44.1 kHz), more often than §5.6's "a few times a
  second"; the 300 ms chord dwell is fed the time those frames cover, so it is unaffected.
- **Bar width.** First build: core half-width 5 px (the note outline radius), then a 12 px falloff:
  about 3.4 outline radii to zero in all, against §5.3's "about 2.5 dot radii". Halved after Kim's
  Bitwig test (see "After the first Bitwig test" below): 2.5 px core, 6 px falloff at the slider's 1.0.
- **Chord reading uses its own 0.5 s accumulator** (`TAU_CHORD_S`, `NoteMemory::sounding_now`),
  because the original 6 s bar memory kept old chords for 14-20 s: Am -> C -> G7 held 2 s each never showed C
  or G7. The key and the bars keep the slow memories. Tuned by a simulation test (0.3-0.8 s; 0.5 s
  shows every change within about a second and still reads notes only 2 dB above the threshold).
- **Missing chord tones** are placed relative to the sounding *chord tones* of the fast chord memory
  only (an out-of-chord note does not move a dashed block), and a chord tone that still has a name
  block is not also drawn dashed (`collect_chord_missing`).
- **No `C6` template.** There are nine templates (maj, min, dim, aug, sus2, sus4, maj7, m7, 7); the
  alternative readings of a note set come from those, e.g. C E G A with C in the bass reads
  `Am7/C`, also `C`, `Am/C`.
- **Name line:** clipped to its rectangle, with hysteresis between near-equal neighbours
  (`PARTIAL_NOTE_NAME_HYSTERESIS`); the chord hover effects stand down while a note outline wins
  the tooltip; key and chord are also refreshed while no note frames arrive (wall-clock ageing).
- **Chord label font** is `FONT_SIZE_TINY` (8 px); the key text is `PARTIAL_KEY_TEXT_PX` (12 px) in the
  tonic's pitch-class hue (neutral for the unsure dash), on a faint backing.
- **Wrong-typed settings.** The three new flags have serde defaults for a *missing* field; a field of
  the wrong type makes the whole overlay blob fail to load (all overlay settings default), as for the
  existing fields.

**After the first Bitwig test (Task 12, 2026-12-09).** Kim found the bars too wide and too
long-lived, and wanted both a long-term list of recently active notes and a transient "playing now"
view. What changed, and why:
- **Bars half as wide:** `PARTIAL_BAR_CORE_PX` 5 -> 2.5 and `PARTIAL_BAR_FALLOFF_PX` 12 -> 6, times a
  new `bar_width` slider (0.5..3, default 1) so the width can be tuned live. The bar hover follows
  the drawn width.
- **Faster memories, as sliders "for now":** defaults `TAU_BARS_S` 6 -> 3 s (`bar_decay_s`, 1..12 s)
  and `TAU_KEY_S` 20 -> 60 s (`key_window_s`, 5..600 s, logarithmic: Kim wants the key to be able to
  follow a longer span), `TAU_CHORD_S` stays 0.5 s (`now_window_s`, 0.2..2 s). The constants are now
  the defaults; `NoteMemory::set_taus(MemoryTaus)` takes the values (each clamped to 0.05..3600 s,
  non-finite ignored) and the overlay pushes them every `update`. A change never clears or jumps the
  memory. The cap on a hop gap and on the first update after a reopen is the configured key window
  (never below 60 s; `NoteMemory::age_cap_s`). The settings are saved with serde defaults and
  clamped on load.
- **The "now" outline.** The name blocks are the long list of recently active notes (the bar
  memory); the notes sounding *now* are marked by a 2 px brighter outline round their block, decided
  by Kim without a mockup. "Now" is the fast chord accumulator (the same memory that drives the chord
  label): a note with strength `>= PARTIAL_NOW_MIN` (0.15) in it gets the outline, alpha = that
  strength clamped to 0.35..1, hue = the block's, lightness 0.85, dimmed by the chord-hover mask like
  the block. It is one more field on `NoteBlock` (`now`), no new layer or switch.
- Not changed in this round: the key estimator and the chord scoring (the key readout became mode-aware later, see "Key in three steps" below).

**After the second Bitwig look (Task 13).** Kim: the aurora of adjacent semitones should not
overlap; the Tune parameters need hover help; no useless options that can break the experience. This
supersedes the width, range and hover-reach statements above and in §5.3.
- **Bar fill replaces Bar width.** The old half-width was 8.5 px at 1x, wider than the distance
  between adjacent semitones (about 6.5 px on an 800 px plot). The total half-width is now
  `bar_fill` (0.3..1, default 0.8) times half the semitone spacing, a `PARTIAL_BAR_CORE_FRAC` = 0.3
  core and the rest gradient, so bars cannot overlap. The hover reach is the drawn half-width (the
  6 px hit margin is gone). `PARTIAL_BAR_CORE_PX`, `_FALLOFF_PX`, `_HIT_MARGIN_PX` and `bar_width`
  are removed; an old save with `bar_width` still loads. The price: bars are about a third as wide
  as before, and thinner still on a narrow plot.
- **Ranges.** `Bar decay` stays 1..12 s (Kim: 1000 ms is usable for fast music, 500 ms is not
  wanted). `Key window` 10..600 s (was 5). `Now window` 0.4..2 s (was 0.2): in the Am -> C -> G7
  simulation, 0.2 and 0.3 s never read chords of weight-0.5 notes; 0.4 s reads every chord within
  1.0 s at weights 1.0 and 0.5 (`tests/note_memory.rs`).
- **Hover help** on every Tune control (`partial_overlay::help`). Inside the open Tune panel the §3
  curve tooltip is now suppressed too (except during a node drag): only the marker text was
  suppressed there before.

### 5.1 Median before Calm

`CalmCore` keeps, per entry, a small ring of the last `PARTIAL_CALM_MEDIAN_HOPS = 7` input values of
`log2(freq_hz)` (about 75 ms at 44.1 kHz / FFT 2048). The median of the filled part of the ring (all
of it once full, fewer samples while filling, a single sample passes unchanged) replaces the raw
value as the input of `one_euro_step`. It applies to both views (the core is shared), adds about 3
hops of latency, and a take-over carries the ring with the entry. Levels are not median-filtered.
Existing Calm tests are updated where the delay matters.

### 5.2 Pitch memory (pure logic, no egui)

A new file `src/dsp/note_tracker/memory.rs` (pure; used GUI-side now) defines `NoteMemory`:

- **Bins:** one per semitone, MIDI 16 … 135 (covers 20 Hz … about 20 kHz); fixed array, no
  allocation. Each bin holds `acc` (accumulated evidence, decays), `level_db` and `conf` (last
  seen), `last_seen_s`.
- **Update per hop** (dt = hop seconds) for every note that Calm currently draws and that is live:
  `acc[bin] += dt * w`, with `w` from the note's confidence and its level above the display
  threshold (same shape as `calm_weight`); `level_db` / `conf` refreshed. Bin = nearest semitone to
  the **median-filtered** f0.
- **Decay:** every bin, every hop: `acc *= exp(-dt / tau_bars)`, `tau_bars` default **3 s** (6 s in the
  first build; the "Bar decay" slider, 1..12 s). Strength `s = 1 - exp(-acc / acc_ref)`, so repeated notes saturate rather than grow
  forever.
- Cleared on a hop gap or a sample-rate / FFT change, as Calm is. Display only.

### 5.3 Aurora bars

For each bin with `s > s_min`:

- **x:** the semitone's centre on the frequency axis; the dot shows the true pitch and the trail
  shows drift (my call).
- **y centre:** the live note's dot y (its level); for a bin with no live note, the bin's last level.
- **Half-length:** `H * (L0 + L1 * s) * (0.5 + 0.5 * conf)`, capped at the curve area; so loud,
  certain and often-played pitches are long. Ends are soft: opacity falls with a smooth curve
  (smoothstep-like) to zero at the tips, with no hard edge.
- **Width:** the dot's diameter as the core, with a soft horizontal falloff (Gaussian-like, about
  2.5 dot radii to zero).
- **Brightness:** `0.25 + 0.75 * s`, in the note's colour (hue mode as for the dots).
- **Lifetime:** a note that stops no longer adds, and `acc` decays, so the bar shortens and dims by
  itself over a few `tau_bars`; a pitch that returns adds again and relights (no extra state).
- Drawing: one `egui::Mesh` per bar (a small grid with per-vertex alpha), not per-pixel rects.
- **Hover:** the whole bar rectangle plus the existing hit margin is a target; it shows the note
  name (e.g. `A3`), the cents offset of the live note if any, and the bar strength. Dot and outline
  hits keep priority; a bar tooltip shows only when no dot or outline is hit.

### 5.4 Fading dots

In the Notes view a vanished note's outline and member dots fade to the background over
`PARTIAL_NOTE_FADE_S = 2.0 s` (linear alpha) instead of the Calm hold + fade, and relight when a
note appears within the existing take-over range (50 cents), ramping back up over about 150 ms
instead of popping. The Partials view keeps its current Calm hold and fade, so a dense partial
display does not clutter (my call).

### 5.5 Note-name line and trail

- A line at the bottom edge of the curve area, inside it, height `PARTIAL_NOTE_LINE_PX` (about 28,
  scaled): a tick per semitone (taller on C), a label on every C and a coloured block with the note
  name (no octave) on every note with a drawn bar, brightness following `s`. Fixed positions; only
  brightness and colour change.
- The trail strip keeps its 22 % of the curve area and sits directly above the line (its bottom edge
  moves up by the line height when the line is on). It is drawn with no background fill and with
  opacity falling with age, so the old end almost disappears into the curves (my call).

**Key in three steps (2026-12-22, after Kim's bassline C, A#, D#).** The 24-key correlation read the
Phrygian piece C, C#, D#, F, G, G#, A# as "C minor", and Kim's tunes often keep one note set while the
centre moves through the modes. `harmony.rs` now reads the key in three steps (UI spec §10.9 has the
full rules):

1. *Note set*: the pitch classes with at least `SET_MIN_SHARE` (1.5 %) of the slow key histogram
   (the Key window), so a rare deciding note such as a C# at about 2 % counts and 1 % noise does not.
2. *Centre*: from a second, shorter histogram, weighted towards the bass (`centre_weight`: 1.0 from
   middle C up, 2.0 at C2 and below) with its own slider, `Centre window` (default 12 s, 3..60 s). The
   heaviest pitch class when it leads the runner-up by `CENTRE_LEAD` (1.25x), otherwise the
   Krumhansl-Kessler tonic of that histogram; `KeyTracker` changes the held centre only when a
   challenger outweighs it by `CENTRE_SWITCH` (1.2x).
3. *Mode*: the modes whose scale around the centre contains the whole set; one candidate is named
   ("C Phrygian"), several or none give "major" or "minor" by the third and stay undecided. Notes
   below the set threshold never decide a mode, so with the centre on A# the same piece reads an
   undecided "A# minor" (Dorian and Aeolian both fit the loud notes; the quiet G would tell them
   apart) and with the centre on G# an undecided "G# major". Locrian is never offered as a
   candidate: a tonic with a diminished fifth is not a stable centre, so a set that fits Locrian is
   read through the major / minor fallback instead (the hover says Locrian is not named).

Hovering the key text shows `KeyReading::explain`: the mode, the major key with the same notes and
the centre's source for a decided reading; the candidate modes and the notes that would narrow them
(with what is left) for an undecided one. Limits: the deciding note counts only after `SET_MIN_SHARE`; on a busy mix
spurious tracker series can add stray pitch classes that keep the mode undecided. The constants
(`SET_MIN_SHARE`, `CENTRE_LEAD`, `CENTRE_SWITCH`) are `pub` and tunable.

### 5.6 Harmony readout and UI spec amendments

`NoteMemory` also holds a **pitch-class histogram** with a longer decay (`tau_key` default 60 s, 20 s in
the first build; the "Key window" slider),
fed the same way. Estimates, recomputed at most a few times a second:

- **Key:** first built as a correlation of the histogram with the 24 Krumhansl-Kessler major and
  minor profiles (`Tonic major|minor`, "—" below a confidence floor or minimum evidence). Replaced by
  the three-step reading (note set, centre, mode) described under "Key in three steps" in §5; the
  Krumhansl-Kessler profiles remain the fallback for the centre and for major / minor.
- **Chord (one reading shown, alternatives on hover).** Input: the pitch classes of notes whose
  strength is above a small threshold (so an arpeggio still reads as a chord, and a note that just
  stopped does not vanish at once). As built this is the fast 0.5 s chord memory, not the 6 s bar
  memory (see "As built" above). Score every candidate (triads: maj, min, dim, aug, sus2, sus4;
  sevenths: maj7, m7, 7; a short fixed template table, no extensions beyond that) by: chord tones
  present, chord tones missing, sounding notes the chord does not explain, and whether the root is
  the lowest note. The best reading above a score floor is **the** chord; the others (up to two)
  are kept only for the tooltip ("also reads as C, Am/C"). Fewer than two distinct pitch classes shows
  nothing. The shown chord changes only after the same candidate has led for about 300 ms, so it
  does not flicker. The same note set can legitimately give several readings (C E G A with C in the
  bass = `Am7/C`, `C` and `Am/C`; there is no `C6` template); that is expected. In practice one chord is present at a time, so one reading is shown.
- **Chord label (Kim's idea: abbreviated names under each root).** In a row directly under the
  note-name line (inside the curve area, height `PARTIAL_CHORD_ROW_PX`, about 14, scaled) the
  chord's **abbreviated quality** (`m`, `m7`, `maj7`, `7`, `dim`, `aug`, `sus2`, `sus4`; nothing for
  a major triad) is drawn centred under the note-line block of its **root**, at the root's fixed
  semitone x; if the root sounds in several octaves, under the **lowest** one. The label moves only
  when the chord changes. The bass note is not spelled out (the note line already shows the lowest
  lit note); the tooltip gives the full name (`Am7`, `Am7/C`) and the alternative readings.
  **No connecting lines.** Hovering the label (or the root block) highlights it and:
  1. **Dims what the reading does not explain:** the note-line blocks, bars and dots of sounding
     notes that are not chord tones drop to about 25 % opacity; chord tones stay at full strength.
  2. **Shows the assumed missing chord tones:** each chord tone that is not sounding is drawn as a
     **dashed outline block** in the note line (name inside, no fill), at the position nearest to
     the sounding chord notes (inside their span if there is room, otherwise the nearest octave
     above or below). Nothing dashed is drawn in the curve area itself.
  Nothing extra is drawn when nothing is hovered (calm by default).
- The key text is drawn at the bottom left of the curve area above the note line, small, with a
  faint backing. The key text, the chord label and its hover effects are all behind the one `show_harmony`
  switch, off by default.

Amendments the build makes to the UI spec: §10.2 (strip height with the note line, lighter drawing),
§10.3 (colour of bars follows the dot colour mode), §10.8 (fading note dots, bars as the first layer
of the Notes view), new §10.9 (bars, note line, readout, hover, theme constants). §10.5 gains the
switches below.

### 5.7 Switches and persistence

`PartialsOverlaySettings` gains `show_bars: bool` (default **true**), `show_note_line: bool`
(default **true**), `show_harmony: bool` (default **false**). They live in a "Layers" group in the
Tune panel, not in the controls row (my call: the row is already wide). Missing fields load as the
defaults. The bars and the readout draw only in the Notes view; the note line draws in the Notes
view only too (the Partials view has no notes).

## 6. Later, not now

- Harmonic modules reading the same memory: move `NoteMemory` to the audio side and expose it on
  `ctx` once that module's design exists (the pure struct is built for this).
- Per-pitch click-to-pin of a bar, tinting out-of-key notes (mode names are done, see "Key in three steps").

## 7. Noted for later: wind

Kim's idea, kept out of this build to stay clean: the **upper half** of each bar disperses
sideways like smoke (widening, leaning, a few wisps). The mockup in
`.superpowers/brainstorm/*/content/aurora-look-v2.html` shows a version. It is display only and
can be added as one more option without touching the memory.

## 8. Tests the build must have

- `NoteMemory`: accumulation adds and saturates; decay halves as the time constant says; a pitch
  that returns relights; clears on a hop gap and on an FFT change; the semitone bin of a
  quarter-tone-detuned note is the nearest one.
- Chord: a note set A C E G gives `Am7` as the shown reading, with `C` and `Am` among the alternatives; ranking prefers the reading with the root in the bass; an extra non-chord note lowers a reading but does not
  remove it; the sets of dimmed notes and of missing chord tones for a hovered reading are correct, and a missing tone is placed at the octave nearest the sounding chord notes.
- Memory lifetime: a hop gap ages the memory by the gap instead of clearing it; an FFT-size change
  clears it.
- Key: a C major scale gives C major, a bassline C, A#, D# gives an undecided C minor, the piece C, C#,
  D#, F, G, G#, A# gives C Phrygian, noise or an empty history gives "—". Chord: Am, C, G7 triads/sevenths from note sets, slash bass, fewer than two
  pitch classes gives "—", the dwell time holds the previous text.
- Median: a single-hop outlier does not move the glide; a real step passes after about 3 hops; a
  take-over keeps the ring.
- Primitive collection (like `collect_note_primitives`): bar x/y/length for a known note, no bar
  below `s_min`, bars clipped to the rect, hover precedence (dot over bar), note-line geometry
  and fixed label positions.
- Persistence: an old saved overlay struct loads with the new fields at their defaults.
- No-allocation assertions are not needed (GUI), but `NoteMemory` uses fixed arrays; a test pins
  that its size does not depend on the input.

## 9. What is left to the builder

Exact constants (`L0`, `L1`, `s_min`, `acc_ref`, widths, colours, lightness), the mesh layout of a
bar, the Krumhansl-Kessler profile values, the chord template table, the confidence floors, the
exact Tune-panel layout of the Layers group, and where the memory is fed (beside the existing
`push_notes`). The builder decides these within §5 and records the final values in the UI spec and
`theme.rs`. A Bitwig checklist for Kim is added to
`docs/superpowers/2026-12-09-stage2-bitwig-checklist.md` or a new file next to it.
