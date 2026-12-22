# Note aurora Bitwig checklist: steadier markers, bars, note names, chord and key

For Kim. Dev build: `~/.clap/spectral/dev/spectral_dev.clap` (rebuild with `--features dev-build`
from the `feature/next-gen-modules-plans` branch if in doubt). Written 2026-12-09. Nothing here was
seen in a host yet: it was checked by tests and by reading code, not by eye. The display rules are
in the UI spec §10.9 (`specs/2026-04-23-ui-parameter-spec-design.md`), the design in
`specs/2026-12-09-note-aurora-design.md`.

How to read it: each item is one action and one thing to look for. If something looks wrong, note
the item number, the FFT size, the tempo and the Layers state, and tell me.

Setup for everything below: put Spectral Forge on a track with something that plays held chords
(pad, piano, guitar) and, on a second track, your portamento lead. Turn the overlay on with the
rightmost **Partials** button (top right of the curve area), press **Notes** in the Partials | Notes
pair at the left end of the row, and open **Tune**. The last row of the Tune panel is the new
**Layers** row: `Bars`, `Names`, `Harmony`. Start at FFT 2048, tempo 120, Calm 1/32.

## 1. The three Layers switches

1. Look at Layers on a fresh plugin instance. Look for: `Bars` and `Names` lit, `Harmony` unlit.
   (An old project saved before this build should show the same.)
2. Play a held chord. Look for: soft vertical bars at the chord's notes, and a strip of small
   ticks along the bottom of the curve area with a coloured note-name block under each bar.
3. Switch `Bars` off. Look for: the bars go, the note names and the dots stay. Switch it back on.
4. Switch `Names` off. Look for: the tick strip and name blocks go, and the trail strip drops
   down by about one line. Switch it back on.
5. Switch `Harmony` on. Look for: one more row appears under the note-name line (the trail strip
   rises a little to make room), key text appears at the bottom left (see item 30), and a chord label
   under one note when a chord is clear. Switch it off again. Look for: row and text go, the trail
   strip drops back.
6. Press **Partials** (the view button, not the on/off button). Look for: none of the three layers
   shows in the Partials view. Press **Notes** again.
7. Press **ID** and **Pitch** (the colour-mode buttons). Look for: the bars, name blocks and labels
   keep their pitch-class colours either way; only the note circles, dots and trail change.

## 2. Bars: growth, decay, memory

8. Hold one note for about 10 seconds. Look for: its bar gets brighter and longer over the first
   few seconds, then stops growing (it saturates).
9. Release it. Look for: the bar shortens and dims by itself (the time constant is 3 s by default,
   the `Bar decay` slider); it falls below the bar threshold after about seven to twelve seconds
   depending on how long the note was held (a half-second blip about 7 s, a long hold about 12 s;
   these scale with the slider).
10. Play the same note again before the bar is gone. Look for: the bar relights and grows again from
    where it was, not from nothing.
11. Hold a chord, then a different chord. Look for: the first chord's bars fade while the second's
    grow; a bar's length and brightness show how long and how loudly that pitch sounded lately.
12. Loop a four-bar progression in one key and let it run for a minute. Look for: the bars show only
    the last few seconds (the bar memory is 3 s), so they follow the chords of the current bar or
    two; the minute of history is in the key text (`Harmony` on), not in the bars. The bars do not
    reset at each loop restart (a transport jump ages the memory by the time that passed, it does
    not clear it).
13. Play a loud note and a quiet note. Look for: the loud one has the longer and brighter bar, and
    sits higher (a bar is centred on the note's level).
14. Stop the transport and wait 30 seconds, then press play. Look for: the bars have faded while it
    was stopped (the memory keeps ageing by the clock while no notes arrive). With `Harmony` on, the
    chord label has gone; the key text stays for minutes at the default 60 s `Key window` (a minute
    of a triad takes about 280 s to fall under the evidence floor). To see it drop back to `—`, set
    `Key window` to 10 s first; then it shows `—` after about 35 seconds. (Both are refreshed while no notes arrive, so a stopped host does
    not leave them up for good.)
15. Switch the view to Partials for about 10 seconds and back to Notes. Look for: most bars are
    gone (the bar memory is 3 s, so a short note is gone after 10 s); only a note that was held for
    several seconds keeps a faint bar (a saturated bar drops from about 0.95 to about 0.10 strength
    in 10 s). Do the same with the overlay on/off button. Look for: the same. Then close
    the plugin window for about 30 seconds and reopen it. Look for: the memory is kept but aged by the
    time the window was closed (at most the key window's worth, 60 s by default): after 30 s the bars
    are gone (the bar memory is 3 s), and the key text has lost about 40 % of its history.
16. Change the source (Ch 1 / Ch 2, M / S, SC), or the stereo mode. Look for: the bars start from
    nothing for the new source. Change the FFT size: same.

## 3. Note-name line

17. Play different notes up and down the keyboard. Look for: the tick positions and the `C` labels
    never move; only the name blocks light up and change brightness. Every C has a label (`C2`,
    `C3`, ...) that a name block covers while that C sounds.
18. Play two neighbouring semitones together. Look for: only the stronger name block shows where
    they would overlap. With two near-equal strengths the name shown first stays until the other
    is about 25 % stronger (no flipping back and forth). At the lowest and highest notes the name
    block is cut off at the edge of the curve area, not hanging over it.

## 4. Hover

19. Hover a bar (anywhere along its length). Look for: a one-line text like
    `A3 · +4 c · strength 0.62` (note, cents of the sounding note, how much the memory holds). With
    no note sounding there is no cents part.
20. Move the cursor across a bar column away from the notes' circles. Look for: the bar's text
    replaces the usual `440 Hz / -18.3 dBFS` curve tooltip along the whole bar, not only at the dot.
    Drag a curve node nearby. Look for: no bar text while dragging; the node works as before.
21. Hover a note circle that sits on a bar. Look for: the circle's own text
    (`A3 +0 c · 220.0 Hz · ...`), not the bar's.
22. With `Harmony` on and a chord showing, hover its label (or the note block above it). Look for:
    a text like `Am7/C · also reads as C, Am/C` (for C E G A with C in the bass; the other readings of
    the same notes follow `also reads as`).
23. While still hovering the label. Look for: bars, name blocks, circles and dots of notes the chord
    does not explain drop to about a quarter brightness; chord tones stay bright; each chord tone that
    is not sounding appears as a dashed outline block with its name in the note-name line (and
    nothing dashed in the curve area). A far-away note that is not part of the chord does not move
    the dashed blocks. If a note circle is under the cursor as well, its text shows and the dimming and
    dashed blocks do not. Move off. Look for: everything returns, nothing is left behind.
24. Hold only a chord's root and fifth (a power chord). Look for: no chord label (that is expected,
    see the limits).

## 5. Chord label

25. Play Am, then C, then G7 as held chords, two seconds each. Look for: the label (`m`, nothing for
    C major, `7`) appears under the chord's root block, in the chord row, within about a second of the
    chord starting (the chord reading has its own 0.5 s memory and the label waits about 0.3 s), the
    previous chord's label is gone once the new one shows, and it does not flicker while the chord is
    held. The bars still show the earlier chords' notes fading over seconds: that is the 3 s bar
    memory (`Bar decay`), the label does not read it.
26. Play the same chord in two octaves. Look for: the label sits under the lowest root.
27. Play an arpeggio of a chord. Look for: the label still reads the chord once enough of its notes
    are in the memory.
28. Play a chord with the third in the bass (for example Am over C). Look for: the label under the A
    block says `m` only; the full name with the bass (`Am/C`) is in the hover text, not on the label.
29. Play a cluster or a very dense chord. Look for: more than 8 sounding pitch classes, or an exact
    tie between two readings, gives no label; a dense cluster of 5 to 8 classes can still read as a
    chord (the best fit). Tell me if a label looks wrong.

## 6. Key readout

30. With `Harmony` on, play music in one key (or loop your progression) for about a minute. Look
    for: the key text at the bottom left (above the note-name line) goes from `—` to something like
    `A minor`, and stays steady. It may take a few seconds to appear and the full minute (the 60 s
    `Key window`) to settle.
31. Play noise, a single repeated note, or silence. Look for: `—` (it only states a key it is
    reasonably sure of).
32. Change to a clearly different key and play on for a minute or two. Look for: the text changes over
    time, not at once (a shorter `Key window` follows sooner).
32a. Loop a bass-only line, C, A#, D# with the C played twice as often, for about 20 seconds. Look
    for: `C minor`. Hover the key text. Look for: a short explanation naming the candidate modes
    (Dorian, Phrygian and Aeolian) and what each of a C#, a D, a G# and an A would narrow it to.
32b. Keep looping, and now also play a C#. Look for: after a little while (the note must reach about
    1.5 % of the minute's history) the text becomes `C Phrygian`, and the hover says which major key
    has the same notes (G# major).
32c. With the notes C, C#, D# and A# only, move the bass to A# for a few bars. Look for: the centre
    follows the bass within about the `Centre window` (12 s) and the text reads `A# minor` (Dorian
    and Aeolian both fit; the hover names them and says a G would point to Dorian). Now also play a
    G, at least about 2 % of the notes over a minute (a few short G's in a long loop): `A# Dorian`.
    Move the bass to G# and add a G# (same amount): `G# major`. It should not flicker between
    neighbouring centres. Drag `Centre window` down to 3 s: the centre follows sooner; to 60 s: it
    stays on the old centre much longer.

## 7. Steadier markers (median) and the fade

33. Portamento lead, Notes view, Calm 1/32. Look for: the note circle glides without sudden hops; a
    one-hop wrong value should not move it. It may follow a very fast step a few hops late (the median
    moves after the 4th new sample of its 7: about 35 to 46 ms at FFT 2048); that is expected.
34. Partials view with the same lead. Look for: markers equally steady (the median applies to both
    views).
35. Play a note and release it, with `Bars` off so the circle is easy to see. Look for: the note
    circle and its dots fade out smoothly over about 2 seconds instead of vanishing after a hold.
36. Play the same note again (within half a semitone) while the circle is still fading. Look for:
    it relights within a fraction of a second, without a pop.
37. In the Partials view, release a note. Look for: the old behaviour (hold, then fade, at the Calm
    time), unchanged.

## 8. Trail and paint order

38. Look at the trail strip above the note-name line. Look for: no background; the lines are strong
    at the top (newest) and fade towards the bottom (oldest) so they dissolve into the curves.
39. Look at the stacking. The overlay is painted after the spectrum and before the curves and nodes,
    and within it the bars are first. Look for: the bars sit over the spectrum and under the trail,
    dots, circles, curves and nodes. Judge by feel: is that right? To change it, the one place is the
    `if settings.show_bars { ... }` block near the top of `paint_notes_view` in
    `src/editor/partial_overlay.rs` (move it down to draw the bars over the trail and dots), or the
    overlay call in `src/editor_ui.rs` ("2b. Partial overlay") to move the whole overlay.
40. Edit a curve with the overlay on, bars on, a chord held. Look for: can you still see and grab
    your nodes? Tell me if the bars get in the way.

## 9. CPU and window

41. Overlay on, Notes view, all three layers on, a dense mix. Look for: no visible rise in the
    plugin window's responsiveness; the layers cost nothing on the audio thread (it is all GUI work).
42. Change the window scale (if you use it). Look for: bars, the note line, name blocks, label and key
    text all scale with the window.

## 10. Tuning sliders and the "now" outline (added after your first Bitwig test)

43. Open Tune, look at the Layers group. Look for: five sliders under the Layers row: `Bar fill`
    (80%), `Bar decay` (3.0 s), `Key window` (60.0 s, logarithmic), `Centre window` (12.0 s,
    logarithmic) and `Now window` (0.5 s).
44. Play two or three neighbouring semitones (C, C#, D) with `Bar fill` at 80 %. Look for: each bar
    stands alone, with a slight gap to its neighbour. Drag `Bar fill` to 100 %: the soft edges just
    touch, never overlap. Drag it to 30 %: thin lines with wide gaps. The bars are much narrower than
    before (about 5 px in total at 80 % on an 800 px plot, wider on a wider one). The hover area is
    exactly the drawn width: tell me if the bars are now too thin to see or to hover.
45. Play a note, release it, and drag `Bar decay` to 1 s and to 12 s. Look for: at 1 s the bar is gone
    within about two to four seconds, at 12 s it lingers for around half a minute. The change does not
    make the bars jump, it only changes how fast they decay from then on.
46. Hold a chord. Look for: the name blocks of the sounding notes have a brighter 2 px outline in their
    colour (the notes playing now); release the chord. Look for: the outlines go within about a second
    (the `Now window`), while the blocks and bars of those notes stay for the bar memory. That is the
    long list of recently active notes, with the outline marking what sounds now. Hover the chord
    label: the outlines of unexplained notes dim with their blocks.
47. Drag `Now window` to 0.4 s and to 2 s. Look for: the outline (and the chord label's reading) follows
    a changing chord faster or slower. At 0.4 s a chord tone less than about 4 dB above the tracker
    threshold no longer counts (about 2 dB at 0.5 s). Drag `Key window` to 10 s and to 600 s. Look
    for: the key text follows a modulation within some tens of seconds at 10 s, and takes many
    minutes to move at 600 s.
48. Close and reopen the plugin window, or reload the project. Look for: the four slider values are kept.
    A project saved with the previous build loads with `Bar fill` at 80 %.
49. Rest the pointer on each Tune control, both its name and its slider or buttons (`Threshold` down
    to `Now window`, and each of `Bars`, `Names`, `Harmony`). Look for: a short explanation with the
    default, and no `440 Hz / -18.3 dBFS` curve readout or marker text while the pointer is inside
    the panel. Tell me any text that is unclear or does not match what you see.

## Known limits to expect (not bugs)

- In a dense cluster of notes, only some name blocks are shown: of two overlapping blocks the
  stronger stays.
- Dashed blocks of a hovered chord can overlap the name of a neighbouring sounding note.
- No note line (ticks and labels) until the plugin has seen a sample rate, so for a moment after
  opening it may be missing.
- Power chords (root and fifth) show no chord label; the same goes for a pair that reads equally as
  major or minor. A bare third reads as a chord only when its root is the lowest note.
- A chord tone that is less than about 2 dB above the tracker threshold is too weak for the chord
  reading's 0.5 s memory to count it (its bar and name block still show).
- A triad dominated by its root (weak third and fifth) may fall under the chord-score floor and show
  no label; the weights may need tuning on real material, tell me which chords you expected.
- Stage 2 left one open decision about the take-over alpha: UI spec §10.1 says a take-over is drawn
  at alpha 1, while §10.3 and §10.8 (Born/Dying ramp) can dim a taken-over marker for a few hops. It
  is still open for you to decide (see the stage-2 checklist, "Things I could not check").
- The paint order (bars over the spectrum, under everything else the overlay draws) is a first
  guess: judge it by feel (item 39).
- The key readout names a mode only when exactly one fits the notes heard (Locrian is never named);
  otherwise it shows major or minor. A rare deciding note counts after 1.5 % of the history, and on a
  busy mix a spurious tracker note can keep the mode undecided.
- The harmonic modules do not read any of this yet; it is display only.

## Decisions for you

- **Paint order of the bars** (item 39): keep, or move them over the trail and dots?
- **Take-over alpha** (stage 2, still open): alpha 1 at once, or follow the Born ramp?
- **Chord strictness:** if root-heavy triads or power chords should read, say so and I will tune the
  score weights.
