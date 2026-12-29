# Audible defaults Bitwig checklist: every mode should sound at its default settings

For Kim. Dev build: `~/.clap/spectral/dev/spectral_dev.clap` (rebuild with `--features dev-build`
from the `feature/next-gen-modules-plans` branch if in doubt). Written 2026-12-29. Nothing here was
heard in a host yet: it was checked by the survey tests (`tests/module_default_effect.rs`) and by
reading code, not by ear. The design is in `specs/2026-12-27-audible-defaults-design.md`.

Build: a build from commit dc6e805 was installed 2026-12-29 03:30 at
`~/.clap/spectral/dev/spectral_dev.clap`. A build older than 703b5eb will not pass items 11, 12,
17-19 (they test the Freeze, Phase Smear, back-send and Bin Swapper fixes from the commits up to 703b5eb).

How to read it: each item is one action and one thing to listen or look for. If something sounds
wrong, note the item number, the module and mode, the FFT size, the stereo mode and the buffer size,
and tell me.

Setup for everything below: a track with a rich loop (drums plus a pad or a chord, something with
bass, mids and top end), Spectral Forge on the track, one slot with the module. Assign the module
fresh, so the slot loads its default curves. FFT 2048, stereo Linked, MIX at 100 %. Listen to the
slot against the same loop with the slot bypassed or removed. Check that the loop is still there,
changed in a way you can hear, and not quieter or louder by more than a few dB. Past modes at Age /
Delay 100 % need at least 4 s of loop before you judge them (item 10).

## 1. Each changed mode, on a rich loop

For each mode, look for: an audible change; no silence; no blow-up or sudden loudness. The
mode names are the ones in the popup.

1. **Kinetics:** Hooke, Gravity Well, Inertial Mass, Orbital Phase, Ferromagnetism, Thermal
   Expansion, Tuning Fork, Diamagnet. Thermal Expansion is subtle by design: a slow detune of the
   loudest partials. Listen for a drift, not a change in level.
2. **Circuit:** BBD Bins, Spectral Schmitt, Crossover Distortion, Vactrol, Transformer Saturation,
   Power Sag, Component Drift, PCB Crosstalk, Slew Distortion, Bias Fuzz. Bias Fuzz is a heavy
   colour by design. Power Sag sits about 3 dB down at the default. BBD Bins: with the loop
   stopped, the output should be silent (no hiss).
3. **Life:** Viscosity, Surface Tension, Crystallization, Archimedes, Non-Newtonian, Stiction,
   Yield, Capillary, Sandpaper, Brownian. Archimedes: listen for ducking on the loud parts, and for zipper noise.
   Brownian: slight drift upward (about +0.3 dB per slot in a chain).
4. **Modulate:** Phase Phaser, Bin Swapper, RM/FM Matrix, Diode RM, Ground Loop, Gravity Phaser,
   PLL Tear, FM Network. RM/FM Matrix and Diode RM need a sidechain: with none they pass through,
   so check them with a kick or drum bus on the aux input. Ground Loop: a hum at the programme's
   level, not a tone at a fixed level.
5. **Future:** Print-Through, Pre-Echo. Print-Through: a sustained tone should not grow more than
   about 3 dB. After a note ends, listen for a soft echo.
6. **Geometry:** Chladni, Helmholtz.
7. **Punch:** Direct and Inverse, both with a kick or drum bus on the aux input. Direct at 100 %
   carves a clear dip at each peak of the aux; 200 % mutes them.
8. **Harmony:** Chordification (unchanged on Spectrum + By bin), Undertone, Companding, Formant
   Rotation, Lifter, Inharmonic, Harmonic Generator, Shuffler. You tried Formant Rotation and Lifter
   before: listen again at the new defaults. Formant Rotation: Shift Ratio at 75 % is no shift; at
   100 % the sound is a major third up. Lifter: at 100 % the envelope is exaggerated a little, not
   a lot.
9. **Contrast:** Spatial, Temporal, Tilt. Tilt on kick-heavy material: the top end can dip about
   2 dB. Listen for that dip. A new Contrast slot starts at about 2:1 on Ratio.
10. **Past:** Granular, DecaySorter, Convolution, Reverse, Stretch. DecaySorter and Reverse: strong
    defaults, the sound changes a lot. Past Threshold loads at about -60 dBFS on a new slot.
    Granular and Convolution at Age / Delay 100 % stay dry until the history fills (about 4 s):
    let the loop play at least 4 s before judging.
11. **Freeze:** Freeze level sits near the +3 dB limit at some FFT sizes, so check the level on
    the meter. Stereo: each channel should freeze on its own (not one channel playing the other's
    frame). A new slot loads Threshold at about -60 dBFS: it should freeze after a moment of signal,
    not on the first sample.
12. **Phase Smear:** up to +6 dB louder than before at default; check the level against the bypass.
    With its PLPV toggle off (a Bitwig parameter-list entry, not in the plugin UI) and the global
    PLPV on, expect no audible smear. This is a known issue that predates this work; note it, do not
    chase it.

## 2. Rhythm: transport running

Rhythm needs the host transport playing, which the tests could not check. For each of the three
modes (Euclidean, Arpeggiator, Phase Reset):

13. Start the transport. Look for: a gating, arpeggio or reset you can hear in time with the tempo.
14. Stop the transport. Note what you hear (silence, held sound, or dry). Tell me which.

## 3. Sidechain fix

15. Dynamics, sidechain from a kick on the aux input, at host buffer sizes 64, 128 and 256. Start
    the aux (the kick track) in the middle of playback, not from the start. Look for: the ducking
    is the same whichever the buffer size; no late or double-triggered ducks at the start of the
    aux.
16. Watch the sidechain-active indicator while the aux plays and while it is silent. Look for: it
    does not flicker on and off while the aux is steadily playing.

## 4. Routing matrix back send

17. Connect a back send (a cell whose send goes to an earlier slot in the chain) at 0.5, then 1.0.
    Look for: the output does not change at all, as the matrix help says. Before this build it got
    louder and could run away.

## 5. Bin Swapper at other FFT sizes

18. Bin Swapper at FFT 512 and at FFT 8192, same loop. Look for: the swap sounds the same distance
    apart as at 2048 (Reach is in Hz now). Before this build it moved the spectrum down at 512.

## 6. Stereo modes

19. Freeze, Life Non-Newtonian and Life Stiction: Independent stereo, with the right channel quiet
    or unrelated to the left. Look for: each channel behaves as it does in Linked; the quiet channel
    does not take the loud one's state.

## What to send back

For each problem: item number, module and mode, FFT size, stereo mode, buffer size, and one word
for what you heard (silent, too loud, pumping, clicks, hum, other).
