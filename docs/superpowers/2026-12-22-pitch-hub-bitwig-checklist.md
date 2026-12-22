# Pitch source hub Bitwig checklist: Chordification follows notes, sidechain or MIDI

For Kim. Dev build: `~/.clap/spectral/dev/spectral_dev.clap` (rebuild with `--features dev-build`
from the `feature/next-gen-modules-plans` branch if in doubt). Written 2026-12-22. Nothing here was
seen in a host yet: it was checked by tests and by reading code, not by ear or by eye. The design is
in `specs/2026-12-22-pitch-source-hub-design.md`.

How to read it: each item is one action and one thing to listen or look for. If something sounds
wrong, note the item number, the FFT size, the Pitch source, the Snap and the stereo mode, and tell
me.

Setup for everything below: put Spectral Forge on a track and give a slot the **Harmony** module.
Click the slot's **Mode: ...** button to open the Harmony popup and choose **Chordification**. Two
new groups appear under the mode list, only while Chordification is selected: **Pitch source**
(`Spectrum`, `Notes`, `Sidechain notes`, `MIDI`) and **Snap** (`By bin`, `By note`). The popup stays
open after a click; **Close** dismisses it. Start at FFT 2048, stereo Linked, AMOUNT and MIX at 1
across the curve (SPREAD wide enough to hear the snap), THRESHOLD low.

## 1. The popup rows

1. Open the popup on a fresh Harmony slot. Look for: Chordification selected, `Spectrum` lit under
   Pitch source and `By bin` lit under Snap. (An old project saved before this build must show the
   same.)
2. Pick any other mode (Undertone, Shuffler). Look for: the Pitch source and Snap groups vanish.
   Pick Chordification again. Look for: they return with your last choices still lit.
3. Hover each of the six entries. Look for: a hint under 200 characters that says what it does.
   `Sidechain notes` says it needs an aux input; `By note` says it needs tonal material and that it
   hears the plugin's dry input.
4. Put Harmony on two slots and give them different sources. Close and reopen the project. Look for:
   each slot keeps its own Pitch source and Snap.

## 2. Spectrum + By bin is unchanged

5. Load a project saved with the previous build that uses Chordification, or compare against the
   previous dev build on the same clip. Look for: the same sound with `Spectrum` + `By bin` (the
   defaults). It is meant to be bit-identical.
6. With these defaults, watch the CPU meter against the previous build with the same Chordification
   slot (`Spectrum` / `By bin`). Look for: no extra cost beyond what Chordification already had.

## 3. MIDI

7. Choose `MIDI`. Send a held C major chord (C, E, G) to the plugin, over a sustained pad or noise.
   Route: put the MIDI clip on the same track as Spectral Forge (the plugin accepts note input), or
   route another track's notes to it with Bitwig's Note Receiver device in front of the plugin.
   Route not yet tried in Bitwig. Look for: the audio bends into C major. The chord is whatever
   keys you hold, in any voicing.
8. Play a chord that the Spectrum source could never name (a sus4, a seventh, a cluster). Look for:
   the audio snaps to exactly those keys; there is no recognition step and no delay before it
   follows.
9. Hold no keys. Look for: the audio passes through unchanged (the dry sound, no snapping).
10. Press keys while the pad is already sounding. Look for: dry until a key is held, then snapping
    from about the next block. Release the keys. Look for: the snap goes away within about one hop,
    without a click.

## 4. Sidechain notes

11. Choose `Sidechain notes` with no aux input connected. Look for: the audio passes through, no
    crash, no CPU jump.
12. Route a synth on another track into the plugin's sidechain input (aux), playing a slow chord
    progression, and play a pad or a noisy loop on the main track. Look for: the main audio bends
    into the synth's chords, following its changes.
13. Mute the synth. Look for: the last chord stays for about two seconds, then the audio passes
    through (the chord first fades from memory, about 0.5 to 0.9 s, the stabiliser then needs
    0.3 s, and only then does the 1 s hold start).

## 5. Notes

14. Choose `Notes` on a bass-plus-pad loop. Look for: the audio bends toward the chord the tracker
    hears in that same loop. It should be steadier than `Spectrum`, and it can name more chord
    kinds (nine types, not only major and minor).
15. Switch between `Spectrum` and `Notes` a few times on the same loop. Look for: `Notes` changes
    chord less often (it needs about 0.3 s of agreement before it moves to a new chord).
16. Play silence, or one unpitched noise, then a chord. Look for: with no clear chord the audio
    passes through; the first chord appears after a short delay, not at once.

## 6. By bin against By note

17. On a vocal or a pad, choose `Notes` (or `MIDI`) and compare `By bin` and `By note` by switching
    between them. Look for: `By bin` moves each bin on its own, so a note's overtones can drift
    apart and sound smeared; `By note` moves each note whole, so the timbre holds and it sounds like
    a pitch shift of that note.
18. With `By note`, play something not tonal (drums, noise). Look for: little or nothing moves
    (it needs tonal material); it does not make a mess.
19. With `By note`, put the Harmony slot after another slot inside the plugin that changes the
    pitch (for example an earlier Harmony slot in Chordification). Look for: it moves where the
    partials were at the plugin's input, not where the earlier slot put them. This is a known limit
    (the trackers hear the plugin's own input), not a fault.
    Then put a pitch shifter as a host effect before Spectral Forge instead. Look for: `By note`
    follows the shifted audio, because that is the plugin's input.
20. With `By note` and a chord from `MIDI`, hold the notes while a sustained pad plays. Look for: the
    pad's notes land on the held chord's tones, and the pad's tone colour stays close to the
    original.
21. Switch Linked, Independent and Mid/Side stereo. Look for: in Linked the left and right agree on
    the target pitch; in the other two each channel follows its own notes. Then play a panned or
    wide pad with `By note` in Linked. Look for: L and R move together; sum to mono and hear no
    phasiness or comb filtering.

## 7. Switching while playing

22. Play a loop and click through `Spectrum`, `Notes`, `MIDI`, `Spectrum` while it runs. Look for:
    no clicks and no stale chord from the previous source; each new source starts from its own
    state.
23. Do the same with `By bin` and `By note`. Look for: no click; the note-phase state restarts
    cleanly when you come back to `By note`.
24. Change the FFT size while `Notes` is selected (2048 to 4096 and back). Look for: the
    chord may drop out briefly while the trackers restart, then it returns; no hung or stale chord
    afterwards.
25. Put two Harmony slots on different sources (one `MIDI`, one `Notes`). Look for: each follows its
    own source.

## What was not checked

- Nothing was heard in a host. The tests check the chord choice, the By note ratios, the phase
  wrapping, the hold, the fades and that nothing allocates; whether it sounds musical is for you.
- The cost of `By note` with many notes on 16384-point FFTs was not measured in a host.
- MIDI is read at block start (as the other MIDI modules do): all of a block's events are drained
  before the block is processed, so a key pressed mid-block applies from the start of that block,
  up to one block early.

## Decisions for you

- **Should Notes hold the chord for 1 s after the reading empties (about 2 s after the notes stop)?** The 1 s is the spec value; shorter feels
  tighter, longer is smoother.
- **Is the By note timbre hold worth a separate switch,** or should `By note` be the default once
  you have heard it? The default stays `By bin` so that old projects sound the same.
