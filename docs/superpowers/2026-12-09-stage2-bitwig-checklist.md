# Stage 2 Bitwig checklist: Calm, tracker switches, Notes view

For Kim. Dev build: `~/.clap/spectral/dev/spectral_dev.clap` (installed from the stage-2 branch;
rebuild with `--features dev-build` if in doubt). Written 2026-12-09. Nothing here was seen in a
host yet: all of it was checked by tests and by reading code, not by eye.

How to read it: each item is one action and one thing to look for. If something looks wrong, note
the item number, the FFT size, the tempo and the Tune values, and tell me.

Setup for everything below: put Spectral Forge on a track with your saw/portamento lead
(legato glide) and, on a second track, the fast SID-like backing. Play the loop. Open the
overlay with the on/off **Partials** toggle (the rightmost button of the controls row, top right
of the curve area). Once the overlay is on, the row also shows a **Partials | Notes** pair at its
left end (the view buttons), then the **ID | Pitch** colour-mode buttons, the source buttons and
**Tune**. Two buttons are labelled "Partials": the toggle at the far right switches the overlay on
and off, the one in the pair switches the view. Open **Tune** for the controls. Start at FFT 2048 and tempo 120 unless an item says otherwise.

## 1. Calm (markers settle)

1. On the portamento lead, in the Partials view, open Tune and press Calm **1/32** (the default).
   Look for: markers that settle after a short moment instead of flickering, and that follow the
   glide smoothly instead of jumping.
2. Press Calm **1/128**. Look for: markers that react faster and look busier than at 1/32.
3. Press Calm **1/4**. Look for: very calm, slow markers; short sounds may barely show.
4. Back to 1/32. Play the fast SID arpeggio. Look for: every arpeggio note still shows up (they
   may be a little late); the picture should not turn into a smear.
5. On the SID arpeggio, switch between 1/128, 1/32 and 1/4. Look for: the faster the setting, the
   more individual notes you can see; the slower, the steadier the picture.
6. Let a loud note end (stop the clip or release the note). Look for: the marker stays where it was for a moment
   (hold), then fades out. Longer settings (1/4) should hold and fade for longer than short ones
   (1/128). Hold and fade should each take about the Calm time.
7. Start a new note near the same pitch (within about half a semitone) while a marker is still
   holding. Look for: the held marker is taken over by the new note without blinking.
8. Look at the text beside the Calm buttons. Look for: with Bitwig's transport it shows the note
   value (for example `1/32`). It shows milliseconds (for example `62 ms`) only when the host gives
   no tempo; this is hard to provoke in Bitwig, so do not worry if you never see it.
9. Change the project tempo from 120 to 60 BPM and back while playing. Look for: the label stays at
   the note value, but the settling time follows the tempo (at 60 BPM, 1/32 is twice as long as at
   120). The markers should look a little slower at 60 BPM than at 120.
10. Try an extreme tempo (20 and 300 BPM). Look for: nothing freezes and nothing flashes; the
    markers just settle more slowly or quickly.

## 2. A/B switches in Tune (Matcher and Pruning)

The plugin starts with Matcher **Simple** and Pruning **Level** (the stage-1 behaviour). The other
settings are experiments for you to judge.

11. Matcher: press **Full** while the lead or the SID plays. Look for: almost no difference to
    Simple on most material. Full takes longer to compute but should not look worse. A bug would
    be: markers disappearing, jumping wildly, or the plugin getting clearly slower or glitching.
12. Press **Simple** again. Look for: the picture goes back to what you had before.
13. Pruning: press **Mask** on the SID backing. Look for: many quiet markers next to loud ones
    disappear (loud partials hide their quiet neighbours), so the picture is much cleaner but also
    emptier. Real notes should still show. A bug would be: loud notes disappearing, or the screen
    going blank on a normal signal.
14. With Mask on, press Full as well. Look for: the same cleaner picture; no flicker beyond what
    Mask alone gave.
15. Compare Level and Mask on the portamento lead. Look for: a steadier line with Mask, but notes
    may also end a little earlier (Mask shortens how long loud markers live in my measurements).
    Tell me which you prefer.
16. Set both back to **Simple** and **Level** before the next section.

## 3. Notes view

17. Press **Notes** in the Partials | Notes pair (the view buttons, left of the ID | Pitch colour-mode
    buttons). Look for: the partial markers disappear and
    larger outline circles appear, one per note, each with small filled dots for the harmonics
    that belong to it. Quiet extra partials that belong to no note are not drawn.
18. On the portamento lead, play the glide. Look for: one note circle sliding through the whole
    glide, not a new note every semitone. (It may drop and restart once at the very start or end.)
19. On the SID backing, look for: a few short notes following the arpeggio, not dozens.
20. On a chord (three voices with several harmonics each), look for: one note circle per voice,
    each with its own colour.
21. Press **ID** and **Pitch** (the colour-mode buttons) in Notes view. Look for: ID gives each note its own colour
    that stays with it; Pitch colours by pitch class of the note.
22. The faint line behind the markers (the trail): look for one line per note at its fundamental.
23. In Tune, drag **Note tol** (10 to 60 cents). Look for: at 10 c fewer notes and fewer dots (only
    very exact harmonics count), at 60 c more dots and more tolerant notes. 30 is the default.
24. In the Partials | Notes pair (the view buttons, left end of the row; not the on/off Partials
    toggle at the right end), press **Partials**, then **Notes**, then **Partials** again several
    times while playing. Look for: each view works every time; after a switch the new view may be empty for a fraction of a
    second and then fills. A bug would be: the old view's markers stuck on screen, or no drawing at
    all.
25. Notes view with Calm 1/128 and 1/4. Look for: Calm applies to notes too (note outlines settle,
    hold and fade like markers).

## 4. Hover

26. Partials view: hover a marker. Look for a one-line text in exactly this form:
    `220.0 Hz · A3 +0 c · -12.0 dBFS · id 3 · active`
    (frequency, note name with octave and cents, level, track id, state; state is one of `born`,
    `active`, `coasting`, `dying`).
27. Notes view: hover a note outline. Look for exactly this form:
    `A3 +0 c · 220.0 Hz · -12.0 dBFS · 8 harmonics · id 3 · active`
    (note, f0, level, number of harmonics, note id, state).
28. Notes view: hover one of the small dots. Look for: no text of its own for the dot; only the
    note circle gives hover text.
29. Move the cursor over the controls row and the open Tune panel. Look for: no hover text there.
30. Hover a marker and drag a curve node nearby. Look for: no hover text while dragging.

## 5. FFT size and tempo changes while running

31. With the overlay on (both views, one after the other), change the FFT size from 2048 to 512,
    then 8192, then 16384 and back. Look for: markers reset and rebuild at the new size; no stale
    markers at the old scale; no crash or sound glitch.
32. At FFT 512 in Notes view, look for: notes still follow the lead, though possibly updating less
    often than at 2048 (the note search runs every second hop).
33. Change the tempo during playback with Calm at 1/4. Look for: nothing breaks; the settling time
    follows the tempo (see item 9).
34. Stop the transport, wait, start it again. Look for: markers fade out over hold plus fade, and
    nothing weird (stuck or flickering) happens when it restarts.

## 6. Sidechain source and Mono/Stereo sidechain

35. Route a sidechain into the plugin. In the controls row choose the **SC** source button (Mono
    sidechain mode). Look for: markers for the sidechain signal in Partials view.
36. Press **Notes** with the SC source selected. Look for: notes found on the sidechain signal
    alone (not mixed with the main input).
37. In Tune, switch SC mode from **Mono** to **Stereo**. Look for: the source buttons become
    `SC L` and `SC R`; the picture clears and refills; no old frames from the Mono mode are drawn.
38. Switch back to Mono while in Notes view. Look for: the same: clear, then refill, no stale
    notes.
39. Switch the source between Ch 1 / Ch 2 (or M / S) and SC in Notes view. Look for: the picture
    clears and refills for the new source each time.

## 7. CPU

40. Notes view on, a dense full mix on the track (many instruments, full band). Watch Bitwig's CPU
    meter for the plugin or the track. Look for: a visible rise compared with Partials view or with
    the overlay closed. The note layer only runs while Notes is open (or a module needs notes), so
    closing the overlay or switching to Partials must bring the cost back down.
41. Same at FFT 512. Look for: a somewhat higher cost than at 2048 (about 0.8 % of one core per
    channel for the note layer on top of the tracker; with Notes view open on stereo input both main
    channels run notes, so about 2x that, roughly 1.6 %).
42. Close the overlay. Look for: the CPU goes back to the level it had before stage 2.

## Known limits to expect (not bugs)

- Two voices crossing in the bass register (around 150 to 300 Hz) lose one voice in Notes view. At
  400 to 800 Hz they keep their ids.
- A note that enters 12 dB under a sustained one may never appear, if it shares harmonics with the
  loud note and entered after it.
- Notes quieter than 24 dB under the loudest note of the moment do not start a note (a tunable, in
  `NoteConfig::birth_range_db`).
- A bass at about 41 Hz with a treble note around 987 Hz at the same time: the treble may not be found.
- The stage-2 tracker fixes reduced churn only modestly and did **not** reach the 2x targets
  (births per second at most half, loud tracks living twice as long). Calm is the main visual fix.
  The Mask option halves births on the SID clip but shortens how long loud markers live.
- The note layer on dense full-band material is expensive; in the dev overlay it costs about 0.8 %
  of a core at FFT 512 (measured on a three-voice chord of 12 harmonics each), more on a full mix. It is opt-in.
- Re-join of broken tracks (a new id taking over a just-dead one) was not built: it only helped at
  FFT 1024 and below in the measurements.

## Things I could not check without a host

- The Tune panel: the extra rows (Matcher, Pruning, Note tol, Calm) and whether the panel layout
  looks tidy and fits.
- The widened controls row (Partials | Notes view buttons, ID | Pitch, Source, Tune, on/off Partials toggle) at your usual window size and scale.
- Marker, note outline and member dot sizes and colours, and whether the outline vs dots read well.
- The Born ramp: after a Calm take-over, a marker may dim for a few hops because it takes the new
  track's fade-in alpha. Tell me if you see a taken-over marker flicker or dim.

## Decisions for you

- **`gate_sigma` default 3.0 or 4.0?** At 3.0 a 6 Hz vibrato of 50 cents loses its id once at very
  large FFT sizes (8192); 4.0 holds it but lets the picture jitter slightly more (Calm hides most
  of it).
- **Overlay ring size:** it holds 512 frames and now takes 2.27 MB (was 2.11 MB), allocated once
  on the GUI side. Shrink it?
- **Time-based finder cadence for the note layer at small FFT sizes** (about every 10 ms whatever
  the FFT size), so FFT 512 costs less than its current 0.8 % of a core, at the price of notes
  updating at the same pace at every size.
- **Re-enable re-join for small FFT sizes?** Measured useful only at N = 1024; not at 2048 or 4096.
- **Stereo Link selector in the plugin window?** Still an open question from earlier.
- **Harmonic-module design conversation** and **the offline reverb renderer**: both approved, to
  be scheduled.
