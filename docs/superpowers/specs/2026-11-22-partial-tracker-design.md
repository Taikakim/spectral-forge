# Causal partial tracker + track overlay — design

**Status:** Stage 1 IMPLEMENTED (2026-11-24), reviewed by Kim 2026-12-09; stage 2 IMPLEMENTED 2026-12-09 under the stage-2 spec (see §5); stage 3 not started. · **Approved:** 2026-11-22 · **Date:** 2026-11-22
**Research:** `ideas/next-gen-modules/research/12-digest-2026-11.md` (read first), reports 08 and 09.
**Patents:** mechanism 2 (causal partial tracking) screened clear in report 10 / digest. Sidechain
tracks are computed from the sidechain alone (iZotope US 11,469,731 rule).

## 1. Intent

A shared, real-time analysis stage that turns each hop's spectrum into a list of **tracked
partials** — sinusoids with a stable identity across hops. It is infrastructure: the Harmonic
module, additive resynthesis and sympathetic resonance will read it. Nothing consumes it yet, so
it ships with a **live overlay on the spectrum display** that lets Kim judge the tracker on real
material inside Bitwig: swaps, chatter, vibrato breaks, coasting.

Success = on Kim's own material the overlay shows continuous tracks through vibrato and
crossings, few short "chatter" tracks on noise, and the test battery (§8) passes within the CPU
budget.

## 2. Goals, non-goals, anti-goals

**Goals**
- Causal tracker (zero lookahead, no extra latency) on the dry pipeline input, one tracker per
  pipeline channel, plus one per sidechain channel.
- Exposed to modules as `ctx.partials` / `ctx.sc_partials`, lazily computed.
- Overlay: partial markers on the spectrum + a scrolling trail strip, two hue modes (Track ID and
  Pitch class), toggled by Kim.
- Built in stages (§5) with the assignment step swappable so the simple and the full matcher can
  be A/B'd on the overlay.

**Non-goals**
- Any module that consumes tracks (Harmonic etc. are separate specs).
- Tracking a slot's *input* (option B in the brainstorm). Add later only if a consumer needs it.
- Consonance colouring (needs a target chord → belongs to Harmonic).
- Offline/WAV tooling.

**Anti-goals** (failure even if it "works")
- Any audio-thread allocation, lock or I/O. Any added latency or lookahead (no zombie back-fill).
- CPU cost when nothing asks for tracks and the overlay is hidden (must be zero).
- Changing the behaviour of the existing `ctx.peaks` / `detect_peaks` that PLPV relies on.
- A velocity clamp in bins/hop (digest: breaks vibrato at large N). Limits are relative (Δf/f) or
  in Hz/s.

## 3. Constraints (from the codebase)

- STFT: N ∈ {512…16384}, H = N/4, periodic Hann² WOLA, latency N. Main and sidechain
  `StftHelper`s are both created with latency 0 and the same N, so they produce the same number of
  hops per block in the same order.
- Existing lazy analysis lives in `Pipeline` and is gated by `ModuleSpec` flags
  (`needs_instantaneous_freq`, `needs_cepstrum`, …, `src/dsp/modules/mod.rs:524`). Results are
  per-channel buffers in `Pipeline`, sized at `MAX_NUM_BINS`, exposed through `ModuleContext`.
- `detect_peaks` (`src/dsp/plpv.rs`): bin > k±1 and k±2, no sub-bin refinement, `MAX_PEAKS = 256`
  (`pipeline.rs:49`). IF: `compute_instantaneous_freq` (`dsp/instantaneous_freq.rs`).
- Sidechain: one stereo aux, its own STFT pass that runs **before** the main hop loop over the
  whole block (`pipeline.rs` ~560–620). Its complex spectra are in `sc_complex_bufs[0..2]` (L/R)
  inside that closure; slots currently receive only magnitude envelopes.
- GUI ↔ audio uses `triple_buffer` (latest value only). There is no SPSC queue crate yet.
- Display: `editor/spectrum_display.rs` draws a single-frame spectrum inside `curve_rect`
  (`editor_ui.rs` ~425); x from `bin_x`, all colours/sizes in `editor/theme.rs`. The UI parameter
  spec (`2026-04-23-ui-parameter-spec-design.md`) is authoritative for display behaviour — the
  overlay is new display behaviour and gets an addendum to that spec (§7.5).

## 4. Approaches considered

| | Approach | Trade-off |
|---|---|---|
| A | Full research design in one go (Kalman + Neri–Depalle Hungarian + Bark SMR + hysteresis + coasting + noisiness + overlay) | Least total code; when the overlay looks wrong there are six interacting suspects. Hungarian needs a component-size cap and fallback anyway. |
| **B** | **Staged, assignment swappable** (§5) | **Chosen by Kim.** Each stage ships something visible; the simple matcher stays as the fallback for oversized components and as the A/B reference. |
| C | Port an existing tracker | Dropped: Loris (GPL) / SMS (AGPL) incompatible with our CC0 source; cathar (Rust) is not causal-assignment / RT-checked. |

## 5. Stages

> **Stages 2–3 are revised by** [`2026-12-09-tracker-stage2-calm-notes-design.md`](2026-12-09-tracker-stage2-calm-notes-design.md)
> (implemented 2026-12-09: Hungarian matcher and masking as live A/B switches, off by default, plus Calm and the
> note layer). Stage 3 (noisiness) is still only the outline below.

**Stage 1 — end to end, simple matcher**
- Peak list per hop (reuse `detect_peaks` output or the same rule) → sub-bin frequency (§6.2).
- 2-state Kalman per track (frequency, frequency rate), process noise ∝ f².
- Greedy matcher: peaks in descending amplitude, each takes the nearest unclaimed predicted track
  within the relative gate Δf/f ≤ 0.03; unmatched peaks are birth candidates.
- Plain dB threshold with hysteresis (birth > T + 2 dB, death < T − 4 dB) and a 1–2 hop amplitude
  fade; coasting 2–3 hops on the prediction with decaying confidence, then death.
- `needs_partials` flag, `ctx.partials`, `ctx.sc_partials`, the GUI transport and the overlay
  with both hue modes. Test battery §8.

**Stage 2 — full matcher + masking**
- Neri & Depalle (DAFx 2018) causal Hungarian with dummy birth/death costs and midpoint
  continuity costs, run per connected component of the gate graph. Components above a size cap
  fall back to the greedy matcher for that component.
- Bark SMR pruning *before* graph construction (slopes +25…27 dB/Bark downward, −10 dB/Bark
  upward, −10 dB masker offset), replacing the plain threshold; hysteresis on SMR (+2 / −4 dB)
  plus the same fade.
- A switch (simple / full matcher, threshold / SMR pruning) reachable from the overlay so Kim can
  A/B live.

**Stage 3 — noisiness weight**
- Per-track noisiness in 0..1 (Loris idea: e.g. IF stability / sidelobe shape over the track's
  recent hops), shown on the overlay as desaturation. Exact estimator left to the builder,
  documented in code.

## 6. Tracker design

### 6.1 Where it runs
- Main: inside the main hop closure, per channel, after the dry spectrum is available and before
  slots run — same place and same gating style as cepstrum/chromagram. Runs if **any active slot's
  `ModuleSpec.needs_partials` is true OR the overlay is visible** (GUI → audio `AtomicBool` in
  `SharedState`).
- Channels follow the pipeline: Linked/Independent → L and R; MidSide → M and S. One tracker per
  channel (Kim agreed; matches per-channel module state).
- Sidechain: inside the sidechain STFT closure, one tracker per sidechain channel (L, R), only
  when an active slot needs sidechain partials or the overlay shows the sidechain. Because that pass
  runs for the whole block before the main loop, each sidechain hop's partial frame is written to a
  small preallocated per-block ring; main hop *i* of the block reads sidechain frame *i*. A test
  must prove the hop alignment (§8).
- When the gate turns off, trackers keep their memory but stop updating; when it turns back on
  they reset (all tracks die cleanly — no stale coasting). On FFT-size change or `reset()` they
  reset.

### 6.2 Frequency estimate
- Phase-difference IF evaluated at the bin nearest the track's **Kalman-predicted** frequency
  (midpoint-bin IF), not only at the detected peak bin. Unambiguous to ±2 bins static and
  |chirp| < 1.5 bins/hop at 4× overlap.
- Fallback to parabolic interpolation on log magnitude when the IF is not self-consistent with
  the bin it was measured at (|f_if − k_if·bin_hz| > 0.75 bins). New peaks (no prediction) use the
  peak bin's IF with the same check. *(Amended 2026-11-23: the original "IF vs peak position"
  rule compared two different instants — midpoint vs current frame — and fired on every chirp
  above ~1 bin/hop, replacing a good IF with a worse parabolic value.)*
- **Time convention (2026-11-23):** the phase-difference IF describes the *midpoint* between the
  previous and current frame centres, so the IF bin is chosen nearest the predicted midpoint
  frequency `(f_prev + f_pred)/2`, clamped to the peak bin ± 2. `Partial.freq_hz` is reported at
  the current frame centre: `f_cur = f_mid + slope·dt/2`. Measured IF error floor on a
  2 oct/s chirp at N=4096 is ~12 cents (reviewer simulation).
- Needs its own previous-phase state per tracker (sidechain has none today).

### 6.3 Track record
Fixed-capacity, ≤ 256 tracks per tracker, sorted by frequency each hop:

```rust
pub struct Partial {
    pub id: u32,          // stable for the track's life, monotonically assigned per tracker
    pub freq_hz: f32,     // sub-bin estimate
    pub amp: f32,         // linear, after birth/death fade
    pub slope_hz_s: f32,  // Kalman frequency rate
    pub age: u32,         // hops since birth
    pub state: PartialState, // Born | Active | Coasting | Dying
    pub noisiness: f32,   // 0 until stage 3
    pub low_k: u32, pub high_k: u32, // bin span (Voronoi skirt of its peak)
}
```

`ctx.partials: Option<&[Partial]>` (current channel), `ctx.sc_partials: Option<&[Partial]>`
Sidechain tracking has two modes (Kim, 2026-11-22):
- **Mono (default):** one tracker on the complex mid `(L+R)/√2` of the sidechain; both pipeline
  channels see the same tracks and IDs, so stereo differences in the key signal can't make L
  and R react differently. Anti-phase sidechain content cancels — acceptable; use Stereo then.
- **Stereo:** sidechain channel `ch` for pipeline channel `ch` (0 = L, 1 = R) in every stereo
  mode.
The mode is a dev control in the overlay's Tune row (same config channel), not an automatable
param, until a consumer needs it per slot. `ModuleContext` is shared by all slots in a hop, so
per-slot source matching waits for a consumer that needs it. IDs let consumers keep
per-track state (oscillator phase, resonance level).

### 6.4 Tunables
Gate 0.03, coast hops, hysteresis, threshold, fade length, component cap live in one
`TrackerConfig` with the research defaults. **Not** exposed as plugin parameters in this work
(my call — avoids committing to a parameter layout before a consumer exists).

**Live dev controls from stage 1 (Kim: yes):** threshold, gate and coast length are adjustable
from the overlay controls while running, sent to the audio thread through a lock-free config
channel (e.g. a small triple buffer or atomics read once per block). The stage-1 threshold is
**relative to the loudest peak in the frame** (dB below it), with an absolute floor so silence
yields no tracks. Stage-2 A/B switches use the same channel.

## 7. Overlay

### 7.1 Transport
The GUI must see **every hop** (at N=512 a hop is 2.9 ms; 60 fps would miss 1–2-hop chatter tracks,
which is exactly what the overlay must show). Use a lock-free SPSC ring of compact hop frames
(audio pushes, GUI drains each frame; drop frames when full — never block). Compact record per
track ≈ `{id, freq_hz, amp_db, state}`. My call: add the `rtrb` crate (RT-safe, no alloc on push);
the builder may write an equivalent fixed ring instead if preferred.

### 7.2 What is drawn
- **Markers:** a dot per live partial on the spectrum, x = frequency via the same mapping as
  `bin_x` (sub-bin, not snapped), y = its amplitude on the existing dB scale.
- **Trail strip:** drawn **over the bottom of `curve_rect`** (Kim's choice: the curves there are a
  thin peak line, the bottom is mostly free, and very quiet peaks matter less). Shared x axis; each
  track is a line scrolling over the last ~2–3 s, newest at the top. No layout change, nothing
  moves when the overlay toggles. The overlay is non-interactive apart from marker hover, so it
  never takes clicks or drags from curve nodes.
- **Style (Kim):** thin unfilled lines and outline markers, darkened and semi-transparent so the
  curves stay readable on top.

```
 dB ┤      ╱╲  input line (as now)
    ┤ ●   ╱  ╲●     ●          ← markers = live partials
    ┤╱ ╲_╱    ╲_╱╲_╱ ╲___
    ├────────────────────────── freq (shared axis)
  t │ │   ┆    │╲     │          ← trail strip, one line per track
    │ │   ┆    │ ╲    │            solid = active, dashed = coasting
    │ │        │  │   │            fades in at birth, out at death
```

### 7.3 Encoding
- Lightness + chroma = amplitude, in OKLCH, after Latent Forge's `consonanceColor.ts`
  (`SAO/latent-forge/src/lib/chroma/`): loud = darker/more saturated relative to the panel,
  quiet = fades into it. Port the OKLCH → sRGB maths (~20 lines) into the editor; constants in
  `theme.rs`. Panel is dark, so the lightness direction is inverted versus Latent Forge (loud =
  brighter) — builder tunes the ramp for our theme.
- Dashed = Coasting; alpha ramp = Born/Dying; desaturated = noisy (stage 3).
- **Hue, two modes (Kim: "do both", toggle):**
  - **Track ID:** hue = golden-ratio step of `id` (`(id · 0.618…) mod 1 · 360°`), so neighbouring
    IDs differ strongly and a swap is a visible colour jump.
  - **Pitch class:** hue = `360° · ((cents re C) mod 1200) / 1200`, continuous, so a detuned
    partial sits between the 12 semitone hues. Reference A4 = 440 Hz.

### 7.4 Controls
Small overlay controls near the existing spectrum controls: overlay on/off, hue mode
(ID / Pitch), source (main ch 0 / main ch 1 / sidechain L / sidechain R); in stage 2 the matcher
and pruning A/B switches. Overlay state persists with the editor state, not as automatable params.

### 7.5 UI spec addendum
Add a section to `2026-04-23-ui-parameter-spec-design.md` covering the marker mapping, trail strip
height/time span, encoding and hover text (hover a marker → `freq Hz · note ±cents · amp dB ·
id · state`). **The addendum is the first overlay task of the plan and Kim approves it before any
overlay code is written** (my call — the UI spec is authoritative).

### 7.6 Hover and the spectrum line (my calls)
- **Hover precedence:** curve nodes and curves keep priority; a marker's hover text shows only
  when the cursor is not over a node/curve hit target. Node editing must behave identically with
  the overlay on. Marker hover goes through the shared `paint_hover_text` path, extended to take a
  pre-formatted text variant — the extension is part of the addendum, not a second hover path.
- **Markers show their own source,** not the spectrum line. The line stays the existing
  peak-held max over channels; markers are one source at one hop, so they usually sit at or below
  the line, and with a sidechain source they are unrelated to it. The addendum states this so it
  isn't read as a bug.

## 8. Tests and budget
In `tests/partial_tracker.rs`, driving the tracker directly with synthetic spectra from the real
STFT (periodic Hann, 4×), at N = 512, 2048, 8192:
- Crossing chirp vs a harmonic stack → 0 ID swaps on clean signal.
- 10-harmonic vibrato (6 Hz, ±50 c) → ≥ 95 % continuity on harmonics 6–10.
- Tone in noise → short-track rate below a calibrated bound; never > 256 tracks.
- Stationary sine → frequency error < a few cents after 2 hops.
- Sidechain hop alignment: same signal on main and sidechain → identical track frames per hop.
- No allocation (`assert_process_allocs` path) and gate-off = no tracker work.
- Benchmark: p99 per channel-hop at 256 tracks, release build. **Budget (ruled 2026-12-02, Kim):
  p99 hop time ≤ 0.5 % of one core per channel**, i.e. p99 / hop duration ≤ 0.005 at 48 kHz. This
  replaces the starting budget of ≤ 40 µs per hop, which was the wrong yardstick at large N (a hop
  at N = 8192 is 42.7 ms of audio).
Stage-1 (greedy) gates, ruled 2026-11-23: swaps counted only where the chirp is > 3 bins from a
component, bounded by the measured value; **0 swaps is the stage-2 (Hungarian) target**. Chatter
counts tracks with < 5 matched hops; stage 2's SMR pruning should cut it. When a track's in-window sweep
(max |slope| over the last 4 hops · N²/sr²) exceeds 1 bin, the tracker uses the parabolic peak
instead of IF (IF is biased by within-window sweep, e.g. vibrato at N ≥ 4096).
Thresholds are starting points from report 09 §5; calibrate and write the final numbers in the
test file.

### Stage-1 benchmark (measured 2026-11-24)
`tests/partial_tracker_bench.rs` (`#[ignore]`; `cargo test --release --test partial_tracker_bench
-- --ignored --nocapture`). Time of `PartialTracker::process_hop` per channel-hop, 10 000 hops per
case after 500 warm-up hops, precomputed STFT frames (only the tracker call is timed), default
`TrackerConfig`, 48 kHz. CPU: AMD Ryzen 9 9900X 12-Core. Signals are periodic over 262 144 samples
so the frame list wraps seamlessly. Sines are equal-amplitude from 50 Hz up to 0.9·Nyquist at ≥ 4-bin
spacing, capped at 256 (N = 512 has only 257 bins, so 58 fit; N = 2048 fits 230). p99 is shown for
two runs (run 1 / run 2) to give the run-to-run spread.

| Signal | N | Live tracks (max) | p50 µs | p99 µs (run 1 / run 2) |
|--------|---|-------------------|--------|------------------------|
| noise + 1 kHz tone | 512 | 82 | 14.2 | 16.6 / 16.4 |
| 58 sines | 512 | 57 | 9.2 | 11.9 / 11.8 |
| noise + 1 kHz tone | 2048 | 256 | 85.1 | 107.5 / 107.9 |
| 230 sines | 2048 | 230 | 58.9 | 66.6 / 92.4 |
| 255 sines (3.6-bin spacing) | 2048 | 255 | 76.8 | 90.2 / 88.3 |
| noise + 1 kHz tone | 8192 | 256 | 196.7 | 265.8 / 238.6 |
| 256 sines | 8192 | 256 | 93.4 | 110.5 / 122.6 |

**Result: the ≤ 40 µs p99 budget is NOT met** at the 256-track cases (N = 2048: 66–92 µs; N = 8192:
110–123 µs). It is met only at N = 512, where fewer tracks exist (≤ 82). Per channel-hop the cost
also grows with N (noise + tone, ~70–256 tracks: 14 → 85 → 197 µs p50), so it is not driven by
track count alone; per-bin work (magnitudes, peak scan) is the likely contributor. Not profiled and
not optimised in stage 1. Per-hop budget context: at N = 2048 a hop is 10.7 ms of audio, so 90 µs per
channel-hop is ~0.8 % of one core per channel (≈ 1.7 % in stereo) — well inside real-time, but over
the starting budget. Decide whether to relax the budget or optimise (profile first) after the
overlay review.

### After matcher/phase optimisation (2026-12-01)
A stage profile showed the greedy matcher (O(peaks × tracks)) and `atan2` of every bin dominated.
Two changes (commit 0475f59), both output-identical (bit-identical partials on test signals;
the matcher is checked by a randomized equivalence test against the old loop):
`matcher::GreedyMatcher` sorts eligible tracks by prediction and scans only the gate window
`pred ∈ [f/(1+g), f/(1−g)]` per peak; the tracker keeps the previous hop's complex bins and takes
`arg()` only at the IF bin (`estimate_freq_bins`). Same bench, same machine, two runs. The
"before" column is a re-run of the stage-1 code on the same day, for a like-for-like comparison.

| Signal | N | p99 µs before (run 1 / run 2) | p50 µs after | p99 µs after (run 1 / run 2) |
|--------|---|-------------------------------|--------------|------------------------------|
| noise + 1 kHz tone | 512 | 18.7 / 16.5 | 9.1 | 10.6 / 10.5 |
| 58 sines | 512 | 10.4 / 10.6 | 6.9 | 7.7 / 7.8 |
| noise + 1 kHz tone | 2048 | 91.8 / 113.3 | 41.1 | 49.7 / 44.7 |
| 230 sines (gated) | 2048 | 65.1 / 85.0 | 28.8 | 33.2 / 32.1 |
| 255 sines, 3.6-bin (gated) | 2048 | 81.7 / 80.6 | 39.9 | 44.2 / 43.8 |
| noise + 1 kHz tone | 8192 | 274.2 / 207.2 | 109.3 | 119.4 / 115.2 |
| 256 sines (gated) | 8192 | 100.7 / 101.4 | 45.3 | 50.7 / 49.0 |

**Result: the ≤ 40 µs p99 gate still does NOT pass** for two of the three gated cases: 255 sines
at N = 2048 (44 µs) and 256 sines at N = 8192 (49–51 µs). 230 sines at N = 2048 passes (32–33 µs).
p99 dropped by roughly half in every 2048/8192 case. Not optimised further (per the task brief);
the remaining cost was not re-profiled.

**Budget restated as CPU share (2026-12-02).** Same build, one run, p99 as a share of the hop's
real-time duration (one core, one channel):

| Signal | N | p99 µs | p99 % of a core |
|---|---|---|---|
| noise + 1 kHz tone | 512 | 10.9 | 0.41 |
| 58 sines | 512 | 7.4 | 0.28 |
| noise + 1 kHz tone | 2048 | 43.6 | 0.41 |
| 230 sines (gated) | 2048 | 32.2 | 0.30 |
| 255 sines (gated) | 2048 | 42.3 | 0.40 |
| noise + 1 kHz tone | 8192 | 113.0 | 0.27 |
| 256 sines (gated) | 8192 | 49.2 | 0.12 |

**Result: the 0.5 % gate passes in every case**, gated or not. The bench
(`tests/partial_tracker_bench.rs`) asserts it for the gated cases.

## 8b. Plan scope (my call)
The plan covers stage 1 in detail and stages 2–3 as outlines. Work stops after stage 1 for Kim to
judge the overlay on real material; stage 2's costs and component cap are tuned from that, and
stage 2–3 get detailed plans afterwards.

## 9. Left to the builder
- Exact Kalman noise constants, coasting confidence decay, fade shape.
- Component size cap and dummy-cost values (stage 2), within report 09's guidance.
- Noisiness estimator (stage 3).
- Trail strip height and colour-ramp tuning within the UI spec addendum.
- Whether to reuse `detect_peaks` output directly or run the same rule into the tracker's own
  buffer (must not change `ctx.peaks`).
