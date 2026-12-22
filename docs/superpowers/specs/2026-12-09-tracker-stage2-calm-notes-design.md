# Partial tracker stage 2: Calm display, track continuity, note layer — design

**Status:** IMPLEMENTED 2026-12-09 (approved by Kim the same day). Calm and the Notes view are delivered; the §4.1 acceptance targets were **not** met by any matcher/pruning combination (see the §4.1 "Acceptance (2026-12-09)" table), so the defaults stay Greedy + Threshold; re-join was skipped on measurement. "As built" notes in §4.1 and §4.3 record where the build differs from this design. · **Date:** 2026-12-09
**Builds on:** [`2026-11-22-partial-tracker-design.md`](2026-11-22-partial-tracker-design.md) (stage 1,
implemented; its §5 stage 2–3 outline is revised here). Display behaviour lands in the UI spec
[`2026-04-23-ui-parameter-spec-design.md`](2026-04-23-ui-parameter-spec-design.md) §10 once this is
approved; that spec stays authoritative.
**Patents:** see §8.

## 1. Intent and why

Kim reviewed the stage-1 overlay in Bitwig (2026-12-03 … 12-09). The markers change too fast to
read, even with the 80 ms glide and 100 ms minimum age added on 2026-12-03. Kim wants:

- markers with inertia that settle in about a 1/32 note, ideally **adaptive, under one knob**;
- transient noise filtered out;
- for polyphonic material, a way to find **credible harmonic series** and to **follow continuous
  notes** over time. Following separate instruments (voices) would be great but is optional.

**Measured cause (2026-12-09).** `examples/track_stats.rs` ran the stage-1 tracker over two of
Kim's bounces (44.1 kHz, mono sum, default Tune):

| N = 2048 | Saw lead (filtered, legato portamento, 6.3 s) | SID-like backing (30.8 s) |
|---|---|---|
| Births per second | 189 | 549 |
| Tracks per hop (mean) | 40 | 78 |
| Median track life, all / loud (peak within 20 dB of the frame max) | 116 / 313 ms | 104 / 139 ms |
| Tracks shorter than 100 ms | 44 % | 44 % |
| Median per-hop pitch change | 4 cents | 5 cents |

Pitch jitter is small. The motion Kim sees is **churn**: tracks ending and new ids starting. Per-id
smoothing cannot hide that, because each new id starts from its raw position. The causes of the
churn are not yet known (§4.1 measures them first). The clips stay on Kim's drive: only their
numbers enter docs, and tests use synthetic stand-ins.

## 2. Goals, non-goals, anti-goals

**Goals**
1. **Calm** (display): one knob that makes the overlay readable, adaptive to how stable each track is.
2. **Continuity** (tracker): far fewer births per second and longer-lived loud tracks on the two
   yardstick clips, with no regression on the stage-1 test battery.
3. **Notes** (new analysis): per hop, partials grouped into harmonic series, linked over time into
   notes with a stable id; published as `ctx.notes` and drawn by the overlay.

**Non-goals (this round)**
- Voices (instrument lines across notes). Deferred until a module needs them on a mixed signal
  (§7). Nothing here blocks adding them.
- The Harmonic module itself. It gets its own design; this round only gives it its input.
- Replacing `dsp/harmonic_groups.rs` (bin-peak groups used by Harmony). Possible later merge.
- Stage 3 noisiness, beyond what §4.2 needs.

**Anti-goals**
- Calm or the note layer changing `ctx.partials` (modules must see the raw tracker).
- Any allocation, lock or I/O on the audio thread; any new cost when nothing asks for notes.
- A display that hides real musical events (a fast arpeggio must still show its notes).

## 3. Approaches considered

| Part | Option | Trade-off | Pick |
|---|---|---|---|
| Calm | A. Fixed glide plus separate Attack / Hold / Release / Settle controls | Kim's first sketch. Four knobs to balance; fixed glide lags portamento. | — |
| | **B. One adaptive knob**: adaptive glide (1€ filter) plus evidence-based appear / hold / fade, all scaled by the knob | Kim asked for adaptive under one knob. Fewer knobs, follows glides, calms steady notes. | **Kim, 2026-12-09** |
| | C. Only stronger minimum age | Hides churn without fixing anything; kills fast notes. | — |
| Continuity | **A. Diagnose churn, then stage 2 as outlined** (causal Hungarian matcher, Bark-masking pruning) plus whatever the diagnosis adds | Evidence first; the outlined parts were already chosen. | **mine** |
| | B. Just loosen the gate and lengthen coasting | Cheap, but trades churn for swaps and ghost tracks blind. | — |
| Notes | **A. Note layer on the tracker's partials** | Partials already have ids, sub-bin pitch and continuity, so notes inherit stability. | **Kim, 2026-12-09** |
| | B. Extend bin-peak `harmonic_groups.rs` | No partial identity; 4 groups, 16 harmonics; would duplicate the tracker. | — |
| | C. Voices directly | Research-grade for mixes; the plugin usually sits on one instrument's track. | deferred |

## 4. Design

### 4.1 Continuity: tracker stage 2

**Step 0: measure the churn causes.** Extend `examples/track_stats.rs` (kept in the repo as the
stage-2 yardstick) to record, per track: why it ended (below threshold / no peak in gate after
coasting / matched elsewhere), and per birth whether a track died within ±2 hops and ±1 semitone
(a likely break of one track). Run it on both clips at N = 1024 / 2048 / 4096 and record the table
in this spec. The fixes below are prioritised by that table.

**Then, as outlined in the stage-1 spec §5** (unchanged unless the measurement says otherwise):
- Causal Hungarian assignment (Neri & Depalle, DAFx 2018) per connected component of the gate
  graph, greedy fallback above a size cap.
- Bark signal-to-mask pruning before matching, with hysteresis (+2 / −4 dB), replacing the plain
  relative threshold. This targets the quiet chatter.
- Candidate additions, each only if the measurement shows its cause:
  - **Re-join:** a birth within `rejoin_hops` *(proposal 3)* of a death, within the death's
    predicted trajectory (gate widened by the elapsed hops), takes over the dead id.
  - **Level-aware death:** a track whose level is dropping smoothly (filter sweep) coasts longer.
  - **Gate on the Kalman prediction's uncertainty** instead of a fixed relative gate.
- Live A/B switch in the Tune panel: simple / full matcher, threshold / masking pruning.

**Acceptance** *(proposals, ruled by Kim after Step 0)*: on both clips at N = 2048, births per
second at most half of the table in §1 and loud-track median life at least doubled; stage-1 swap and
chatter bounds still pass; synthetic stand-ins (§6) pin the gains in CI; p99 still within 0.5 % of a
core per channel.

**Step 0 results (2026-12-09)**

Measured with `examples/track_stats.rs` on the two clips of §1 (both 44.1 kHz; saw lead = clip 1, SID
backing = clip 2) using `PartialTracker::ended()` (end reasons) and `base_threshold_db()`. "Loud" =
the track's level came within 20 dB of its frame's loudest partial at some hop. A death is a track
that entered `Dying`; each reason cell is a pair of counts, `all / loud` (all deaths / loud deaths); the rate tables below split these into separate loud and all columns.

| N | clip | births/s | deaths all | deaths loud | Level (all / loud) | CoastExpired (all / loud) | Lost (all / loud) |
|---|---|---|---|---|---|---|---|
| 1024 | 1 | 184.1 | 1147 | 170 | 0 / 0 | 1147 / 170 | 0 / 0 |
| 1024 | 2 | 439.2 | 13544 | 3621 | 0 / 0 | 13544 / 3621 | 0 / 0 |
| 1024 | both |  | 14691 | 3791 | 0 / 0 | 14691 / 3791 | 0 / 0 |
| 2048 | 1 | 189.4 | 1172 | 123 | 0 / 0 | 1172 / 123 | 0 / 0 |
| 2048 | 2 | 549.0 | 16915 | 2884 | 0 / 0 | 16914 / 2883 | 1 / 1 |
| 2048 | both |  | 18087 | 3007 | 0 / 0 | 18086 / 3006 | 1 / 1 |
| 4096 | 1 | 226.8 | 1388 | 114 | 0 / 0 | 1388 / 114 | 0 / 0 |
| 4096 | 2 | 581.9 | 17904 | 2277 | 0 / 0 | 17866 / 2264 | 38 / 13 |
| 4096 | both |  | 19292 | 2391 | 0 / 0 | 19254 / 2378 | 38 / 13 |

A re-birth is a birth of a new id within +-2 hops of the dead track's last output hop and +-100
cents of its last frequency (each death counted once). Because that window is wide and clip 2 is
dense (about 550 births/s at N = 2048), a **chance-level control** uses the same test with the
window anchored 50 hops after the death's last hop. Deaths whose shifted window runs past the clip
end are dropped from both rates. Rates in %, excess in percentage points (pp):

| N | clip | loud deaths in control | loud rate (%) | loud control (%) | loud excess (pp) | all rate (%) | all control (%) | all excess (pp) |
|---|---|---|---|---|---|---|---|---|
| 1024 | 1 | 164 | 42.1 | 15.9 | 26.2 | 38.4 | 16.9 | 21.5 |
| 1024 | 2 | 3621 | 52.4 | 23.1 | 29.2 | 46.0 | 25.7 | 20.3 |
| 1024 | both | 3785 | 51.9 | 22.8 | 29.1 | 45.4 | 25.0 | 20.4 |
| 2048 | 1 | 116 | 42.2 | 35.3 | 6.9 | 37.9 | 31.2 | 6.8 |
| 2048 | 2 | 2884 | 42.3 | 39.9 | 2.4 | 36.3 | 43.3 | -7.0 |
| 2048 | both | 3000 | 42.3 | 39.7 | 2.5 | 36.4 | 42.6 | -6.2 |
| 4096 | 1 | 101 | 53.5 | 41.6 | 11.9 | 44.5 | 43.1 | 1.5 |
| 4096 | 2 | 2277 | 54.5 | 58.8 | -4.4 | 59.3 | 64.0 | -4.7 |
| 4096 | both | 2378 | 54.4 | 58.1 | -3.7 | 58.4 | 62.8 | -4.4 |

Threshold jumps (`base_threshold_db` rose >= 6 dB over the lowest of the previous 3 hops):
`Level` deaths are 0 at every N, so the specified measure is 0 of 0. As a supplementary
measure, the share of `CoastExpired` deaths whose coast began in a jump hop (the hop the peak
vanished) is, clip 1 / clip 2 / both: N=1024 4.9 % / 13.6 % / 12.9 %; N=2048 11.2 % / 26.7 % /
25.7 %; N=4096 22.8 % / 36.7 % / 35.7 %.

**Finding: `Level` is a dead branch at stage 1.** Peaks are detected at the death threshold
itself and a parabolic peak is never below its bin magnitude, so a matched peak never reads
below the death threshold. A track whose level falls below threshold loses its peak instead and
ends as `CoastExpired`; "below threshold" and "no peak in gate" cannot be told apart by end reason.
Essentially every death is therefore `CoastExpired` (all but 1 of 18087 at N = 2048), which makes
R3 true by construction and R2 vacuous as specified.

**Selection rules, at N = 2048 from the summed counts of both clips** (per-clip in brackets, clip 1 / clip 2):
- **R1, re-join (Task 5): NOT MET (rate 42.3 %, control 39.7 %, excess 2.5 pp)**, needs an excess of
  at least 10 pp [6.9 pp / 2.4 pp]. Most of the raw re-birth rate is what the window finds by
  chance. The earlier "42.2 % MET" reading had no control and is withdrawn. The excess is clear
  only at N = 1024 (29.1 pp) and absent at N = 4096 (-3.7 pp).
- **R2, threshold smoothing (Task 6): n/a (0 of 0 Level deaths)**. On the supplementary measure it
  is borderline, 25.7 % [11.2 % / 26.7 %], and clip 1 alone is below 25 %.
- **R3, uncertainty gate (Task 7): MET (100.0 %)**: loud `CoastExpired` 3006 of 3007 loud deaths
  [100 % / 99.97 %]. Not discriminating: see the finding above.

**R3' (discriminating sub-measure, Task 7 Step A).** A coast start is the first hop a track has no
matched peak (`PartialTracker::coast_starts()`). It is a *gate miss* when, at that hop, some detected
peak (claimed or not) at or above the death threshold lies outside the track's gate but within 3x it
(`gate < |f_peak - pred| <= 3 gate`, `gate = gate_rel * pred`); otherwise a *no-peak* start. Loud =
the Step 0 definition. Counts are loud coast starts (gate-miss / all), measured at the commit that
added `coast_starts()` (the release-limited threshold reference is in, so the death counts differ
slightly from the table above):

| N | clip 1 | clip 2 | both |
|---|---|---|---|
| 1024 | 212 / 355 (59.7 %) | 3844 / 5131 (74.9 %) | 4056 / 5486 (73.9 %) |
| 2048 | 158 / 219 (72.1 %) | 4073 / 5258 (77.5 %) | 4231 / 5477 (77.3 %) |
| 4096 | 298 / 343 (86.9 %) | 4121 / 4999 (82.4 %) | 4419 / 5342 (82.7 %) |

**R3': MET (77.3 %)** at N = 2048 (needs >= 25 %). Caveat: a gate-miss band 1-3 gates wide holds a
peak by chance in a dense spectrum. A one-off chance control (same test with the prediction
displaced +24 % so the band cannot see the track's own partial; not committed) gives 45.3 % /
59.9 % / 79.3 % at N = 1024 / 2048 / 4096, so the excess over chance is about 28.6 / 17.4 / 3.4 pp:
clear at small N, vanishing at N = 4096. The rule is met either way at N = 2048.
The R3' table above was produced with the fixed gate (`gate_sigma = 0` semantics: the uncertainty gate did not exist yet); with `gate_sigma = 3` the loud gate-miss share at N = 2048 is 78.4 % (4126 of 5266).

**Task 7 Step B (uncertainty gate) landed**, `gate_sigma = 3.0`. Per-track gate =
`max(gate_rel * pred, gate_sigma * sigma)`, sigma = Kalman predicted-frequency std, the sigma term
capped at 25 % of `pred`. On the clips at N = 2048 (`track_stats ... 2048 0` is stage 1):
births/s 182.4 -> 170.7 (clip 1) and 508.0 -> 479.0 (clip 2); loud median life 313 -> 325 ms and
128 -> 151 ms. Loud median per-hop |dcents| rises (5.2 -> 5.8, 4.5 -> 7.1): the wider gate keeps
tracks across noisier matches. The 6 Hz +-50 cent vibrato at N = 8192 keeps one id only from
`gate_sigma >= 4`; at 3.0 the track is lost once, 19.2 Hz from a peak against an 18.7 Hz gate.

**Acceptance (2026-12-09)**

All four switch combinations (Tune panel Matcher x Pruning), N = 2048, 44.1 kHz, `gate_sigma 3.0`,
default Tune, measured with `track_stats ... 2048 - --matcher M --pruning P`. Clip 1 = saw lead,
clip 2 = SID-like backing (§1). Loud = peak within 20 dB of the frame max.

| Combination | Births/s, clip 1 / clip 2 | Loud median life, clip 1 / clip 2 | Crossing swaps, 48 k / 96 k (N = 2048) |
|---|---|---|---|
| Greedy + Threshold (default) | 170.7 / 479.0 | 325 / 151 ms | 4 / 5 |
| Greedy + Masking | 141.5 / 250.3 | 244 / 128 ms | 4 / 5 |
| Hungarian + Threshold | 171.2 / 475.6 | 325 / 151 ms | 4 / 5 |
| Hungarian + Masking | 162.3 / 265.3 | 244 / 116 ms | 4 / 5 |
| Targets (half / double of §1) | <= 94.5 / <= 274.5 | >= 626 / >= 278 ms | 0 (stage 2 aim) |
| Stage 1 (§1, for reference) | 189 / 549 | 313 / 139 ms | 4 / 5 |

Swaps are the `stack_crossing_swaps` case of `crossing_chirp_no_swaps` (h1-8 stack plus a 300 ->
2000 Hz glide); no combination changes them.

Verdict: **targets not met.** Hungarian + Masking meets the births target on clip 2 only (265.3 <=
274.5; clip 1 162.3 against 94.5) and misses the life target on both (244 / 116 ms against
626 / 278 ms); Masking costs loud median life (325 -> 244 ms, 151 -> 116-128 ms) for its births
saving. No combination improves both births/s and loud median life on both clips over Greedy +
Threshold, so **the `TrackerConfig` default stays Greedy + Threshold** and the golden hashes are
unchanged. Shortfall for Kim: the switches are live in the Tune panel for A/B in Bitwig; the
remaining churn is the later continuity items (re-join, level-aware death).

Synthetic stand-ins (`common::saw_portamento_sweep`, `common::pulse_arpeggio`, 4 s at 44.1 kHz,
N = 2048), births/s: saw 557.0 / 220.2 / 501.5 / 136.2 and pulse 358.2 / 326.0 / 351.0 / 483.2 in the
table's row order. On the saw, Hungarian + Masking is far below the default (136 against 557). On the
pulse arpeggio it is **above** it (483.2 against 358.2): the aim "Hungarian + Masking births/s <=
default" is not met there, and the matching test is `#[ignore]`d with this record
(`pulse_arpeggio_full_mask_not_more_births_than_default`). CI pins every combination's births/s at
measured x 1.2 (`mod continuity` in `tests/partial_tracker.rs`).

**As built (§4.1).** Re-join (Task 5) was skipped: R1 was not met at N = 2048 (excess over chance
2.5 pp; 29.1 pp at N = 1024 only). The Hungarian matcher and Bark masking are live A/B switches in
the Tune panel (Matcher Simple/Full, Pruning Level/Mask), off by default (selection rule: a
non-default only if it improves births/s and loud median life on both clips). The defaults of the
two items that did land are `gate_sigma = 3.0` (4.0 holds the 6 Hz vibrato at N = 8192) and
`ref_release_db_s = 60`. Hungarian here equals greedy on crossing swaps and costs more CPU
(noise + tone, N = 512: about 0.57 % p99 against 0.40-0.45 %); its bench rows are informational.

### 4.2 Calm (display only)

One Tune-panel knob, **Calm**, in tempo-synced note values from 1/128 to 1/4 *(default 1/32)*,
shown as e.g. `1/32`. With no host tempo it maps to ms at 120 BPM (1/32 = 62.5 ms) and shows ms.
Its value `T` (seconds) sets everything below. `T` reaches the GUI through a new `host_bpm` atomic
in `SharedState`, written by the audio thread from `transport.tempo` each block.

- **Adaptive glide** (1€ filter, Casiez et al. 2012) per track id, stepped once per hop, on
  `log2(freq)` (octaves) and on `amp_db`. Cutoff `fc = fc_min + beta * |d/dt|` of the filtered
  derivative, `fc_min = 3 / (2π T)` so a steady value settles to ~95 % in about `T`. `beta` is
  fixed per quantity in `theme.rs`. *(Amended 2026-12-09 while planning: the original target of
  ≤ ~20 cents of lag on a 1-octave portamento in 100 ms is unreachable at hop rate, because a 12 000
  cents/s glide would need a cutoff above the ~43 Hz hop Nyquist. The pinned bound is now: at most
  half the lag of a plain one-pole at `fc_min`, and within 20 cents of the target by 2 `T` after the
  glide ends.)* Replaces the fixed 80 ms one-pole from 2026-12-03.
- **Appear by evidence.** Each track accumulates evidence per hop:
  `e += hop_s * w(level)`, where `w` is 1 at 20 dB or more above the tracker's threshold, falling
  linearly to 0.25 at the threshold. The marker appears once `e >= T`. A loud stable partial shows
  after about `T`; a faint one needs up to 4 `T`. This replaces the fixed 100 ms minimum age.
- **Hold and fade.** After its track ends, a marker stays at its last smoothed position for `T`,
  then fades out over `T`. A new track within the hold window and within 50 cents takes over the
  held marker (no blink). Display-only re-join; the tracker's ids stay as they are.
- **Unchanged:** the trail strip keeps raw tracker data. Hover reads the drawn markers.

### 4.3 Notes (new analysis)

Runs per channel after the tracker, on its `Partial`s, only when gated (§5).

**Per hop, find harmonic series**
- **Candidates:** each partial above 30 Hz proposes f0 = f/h for h = 1..`MAX_SUBHARMONIC` *(4)*,
  within 30 Hz … 5 kHz.
- **Score** a candidate f0 by the partials it explains: partial k counts as harmonic h when
  `|1200·log2(f_k / (h·f0))| <= tol` *(proposal ±30 cents, absorbing piano-like stretch)*.
  - Score = number of matched harmonics, weighted by level;
  - plus an evenness term: matched harmonics should be consecutive from low h;
  - minus a penalty for strong unexplained partials between matched harmonics (guards against
    octave and fifth errors).
  - Exact weights are left to the builder, documented in code.
- **Accept** a series with at least 3 matched harmonics, at least 2 of them among h = 1..4. The
  fundamental need not be present (missing-fundamental basses still count).
- **Select** greedily by score. A partial belongs to at most one series, except a partial within
  tolerance of two accepted series' harmonics, which is shared and marked shared.
- **Limits:** at most `MAX_NOTES` *(16)* series per hop, 32 harmonics each.

**Over time, link series into notes**
- **Membership overlap first.** A series continues an existing note when they share partial ids
  carrying at least half of the note's level. Because partial ids are stable, this keeps a note
  alive while upper harmonics churn.
- **Otherwise pitch and timbre:**
  - **Pitch:** the f0 lies within a gate of the note's Kalman-predicted f0, so a portamento is one
    note.
  - **Timbre:** the harmonic profile (levels of h = 1..16 in dB relative to the strongest) is
    within a distance of the note's slowly updated average profile (time constant ~0.5 s). A
    filter sweep stays one note; a jump to a different sound does not.
  - Two series competing for one note go to the better combined pitch and timbre cost (greedy;
    a Hungarian matcher is unnecessary at 16 notes).
- **Births, deaths and coasting** mirror the partial tracker: hysteresis, a short coast, a fade.
- **A legato step** to a new pitch (outside the pitch gate) is a new note. Linking notes into
  lines is the deferred voice layer.

**As built (§4.3).** Deviations, each from a measurement:
- **Re-ranked greedy selection.** The best queued series is re-judged against the claims already
  made (members shared with a selected series leave its level sum) instead of one plain score sort:
  with a plain sort a sub-octave ghost series (f0/2 explaining a real note's even harmonics)
  outscored the real note. Score formula unchanged. An exact octave pair is honestly one series
  (the octave test detunes the upper note by 40 cents).
- **Four added note-linking rules, and `birth_range_db = 24 dB`.** The literal rules gave 23 / 14 /
  19 distinct ids for the portamento / legato step / filter sweep stand-ins (expected 1 / 2 / 1);
  with the additions they give 1 / 2 / 1. The rules: membership also needs the series f0 inside the
  pitch gate; a birth candidate's partial ids must persist to the next hop; a series mostly
  re-explaining a matched note's partials is a ghost and cannot start a note; a series must be
  within `NoteConfig::birth_range_db` (24 dB) of the loudest series of the hop to start a note
  (existing notes are unaffected). Cost: a real note entering more than 24 dB under a louder one is
  not drawn until it is within 24 dB, and a saw entering 12 dB under a sustained note with
  overlapping harmonics may never become a note (the ghost rule depends on onset order).
- **`beyond_cap` sharing needs a corroborated wide-band series.** Partials above a selected
  series' 32-harmonic cap count as shared only when that series has at least 3 members at h = 29..32
  and both neighbouring harmonics are present. Without that, any wide-band bass hid a treble voice
  (bass + treble sweep: treble found 0 / 4 against 2 / 4 at the base); with it the sweep equals the
  base commit for 8 / 16 / 32 harmonics and is no worse at 60 / 100.
- **Finder throttling, `finder_every = 2`.** The series finder runs every 2nd hop and the notes
  coast on their Kalman prediction in between. Dense input cost about 165-200 us per finder run
  (about 14 us on a chord), over the 0.2 % budget at small FFT sizes. Measured note-layer p99 (3 x
  12-harmonic chord): N = 512 0.80 % (informational, not gated), N = 2048 0.165 %, N = 8192 0.032 %.
  Full-band material is over budget (3 saws at N = 2048 about 1.8 %, dense about 1.7 %); the layer
  is opt-in. A time-based finder cadence (about every 10 ms whatever the FFT size) is the open
  follow-up.
- **`Note::members` stores `Partial::id + 1`** (0 = absent), because partial ids start at 0. The
  audio-side `fill_overlay_note_frame` does the subtraction (it resolves each member to a
  frequency and level from the same hop's partials); the GUI never sees partial ids. A held
  (coasting) note keeps its last members, which may no longer exist.
- **Known limit:** two voices crossing in the bass (150 to 300 Hz) lose one voice's id (an
  `#[ignore]`d test pins it); at 400 to 800 Hz ids are kept.

**Tuning (2026-12-22).** Kim reported that on a busy mix the note layer feels sticky and joins
consecutive notes into one gliding note. Measured offline on the full mix (FFT 2048, 48 kHz) and on
synthetic MIDI proxies (the exported stems held no isolated bass; numbers only, no audio in the
repo). Causes: a dense mix gives 150 to 230 partials per hop, so the finder returns series at almost
any f0; a note matched to one gets a large Kalman rate, its prediction slides 50 to 100 cents per
finder hop, and the next series within the pitch gate and the timbre limit continued it (94 % of
within-note steps of 80 cents or more were pitch-and-timbre links). An unmatched note also
reported the still-extrapolating prediction, and coast / fade counted finder hops, so a dead note
lived about 341 ms at FFT 8192. Four changes, all in `src/dsp/note_tracker/`:
- `NoteConfig::timbre_max_db` 9 to 5 dB;
- `NoteConfig::pitch_gate_cents` 150 to 100 (the gate and the Kalman prediction used for linking
  are unchanged otherwise);
- an unmatched (Coasting or Dying) note holds the f0 it had when it was last matched. Born and
  Active notes still report the Kalman prediction between finder hops;
- `NoteConfig::coast_hops` / `fade_hops` are replaced by `coast_ms` / `fade_ms` (default 40 ms
  each). The tracker derives finder-hop counts `ceil(ms / 1000 / (hop_s * finder_every))`, at least
  1 (`ms <= 0` means no phase). At 2048 / 48 kHz that is 2 and 2, exactly the old behaviour; at 8192
  it is 1 and 1. At 8192 `fade_n` = 1 and a note is born with age 2, so it is Active from its first
  hop: the tracker never reports `Born` there (that state, and the "born" text of the overlay hover,
  appears only at sizes where `fade_n` is 2 or more).

Measured (FFT 2048): full-mix within-note steps of 80 cents or more 1730 to 172 (150 cents or more:
851 to 53), displayed f0 drift p90 3691 cents (the all-hops metric of the investigation: coasting notes and the between-hop predictions) to 0 (measured over Coasting and Dying hops only; the all-hops p90 after the change is 40 cents), share of hops with
more than 4 live notes 99.9 % to 58.6 %; busy-mix melody test (127 notes) merged tracks 16 to 0
(missed notes 11 to 12); synthetic bass 11 tracks, 0 missed, 0 merged, unchanged. At FFT 8192 the
bass note overhang past its note-off falls from 410 to 252 ms (median).

Cost: a wide vibrato (+-100 cents at 5.5 Hz) can now split a note once (vib100 proxy: 4 to 6
tracks; +-50 cents is unaffected, 4 tracks). FFT 8192 is too long for fast melodic material: in
the 127-note melody proxy it misses 39 notes with the old settings and 48 with the new (81 on the
busy mix), where 2048 misses none (12 on the busy mix), so use 2048 for such
material. Rejected by the investigation: splitting a note on a pitch jump (it splits glides) and
centring the gate on the last measurement (notes get stickier, one lived 12 s).

**Output** (fixed capacity, no allocation): `ctx.notes: Option<&[Note]>` and `ctx.sc_notes`.

```rust
pub struct Note {
    pub id: u32,              // stable for the note's life, per channel
    pub f0_hz: f32,           // smoothed by the note's Kalman filter; Coasting / Dying notes hold the last matched f0
    pub level_db: f32,        // power sum of member partials, dBFS
    pub harmonic_count: u8,   // matched harmonics this hop
    pub members: [u32; 32],   // partial ids, index h-1 (0 = absent)
    pub profile: [f32; 16],   // averaged harmonic profile, dB rel. strongest
    pub confidence: f32,      // 0..1 from score and age
    pub age: u32,             // hops
    pub state: PartialState,  // Born / Active / Coasting / Dying, reused
}
```

### 4.4 Overlay changes (become UI spec §10 additions on approval)

- **View** `[Partials | Notes]` in the controls row, next to Hue. Partials is today's view plus
  Calm. **Notes** draws:
  - one larger outline marker per note at its f0 and level;
  - small dots for its member partials in the note's colour;
  - non-member partials hidden.
- **Note colour:** the hue modes apply to the note (ID, or Pitch class of f0). Calm applies to note
  markers the same way.
- **Note hover:** `"{note}{oct} {cents:+} c · {f0:.1} Hz · {level:.1} dBFS · {n} harmonics · id {id} · {state}"`.
- **Trail in Notes view:** one line per note at f0. No note boxes, no editing (see §8).
- **Transport:** in Notes view the pipeline pushes note frames, not partial frames: a fixed-size
  `OverlayNoteFrame` (hop, format, source, notes, plus each note's member partials' frequency and
  level) into the existing ring. The ring item becomes an enum of the two frame kinds, and the
  heartbeat and source rules are unchanged.
- **Tune panel:** Calm knob; stage-2 A/B switches (matcher, pruning); note tolerance (cents) as a
  dev control.

## 5. Where it runs and cost

- `ModuleSpec.needs_notes` (default false) implies `needs_partials`. Notes compute when any
  active slot needs them or the overlay's Notes view is visible; the sidechain likewise. This is
  the same gate style as partials, and the same reset rules.
- Budget (p99, one core, per channel): tracker stays ≤ 0.5 %; note layer ≤ 0.2 % *(proposal)*,
  measured by extending `tests/partial_tracker_bench.rs`.
- Calm runs on the GUI thread only.

## 6. Tests

- **Synthetic stand-ins:**
  - a filtered saw with legato portamento and a filter sweep;
  - a fast pulse-wave arpeggio (SID-like);
  - a three-note chord of mixed timbres with two voices crossing in pitch.
- **Continuity:** births per second and loud-track life on the stand-ins, bounded by values
  measured after the fix; existing stage-1 battery unchanged.
- **Notes:**
  - chord → 3 notes with correct f0 (±10 cents) and stable ids;
  - portamento → 1 note;
  - legato step → 2 notes;
  - a filter sweep keeps the note;
  - crossing voices keep their ids through the crossing (timbre);
  - missing fundamental found;
  - an octave pair is not merged into one note when both have their own odd harmonics.
- **Calm:**
  - the 1€ glide settles in about `T` on a step;
  - a fast glide lags no more than the bound;
  - evidence order: loud before faint;
  - hold and take-over without a blink;
  - knob ↔ tempo mapping including no tempo.
- **Real-time:** no allocation in the note layer (`assert_no_alloc`); gate off costs nothing.
- **Manual (Kim, Bitwig):** both clips through the overlay in both views at the default Calm.

## 7. Later: voices

Link notes into lines by register and timbre continuity across silences. It works in easy cases
(bass / lead / pad) and is unreliable for crossing lines of similar timbre or chords from one
instrument. Add it only when a module needs it on a mixed bus. `Note.profile` and ids are the
inputs it would use.

## 8. Patents

Engineering screen, not legal advice. Report 10 / digest rules still apply (sidechain analysis
from the sidechain alone). **Celemony US 8,022,286** (live to ~2029-06-15): claim 1 needs, together:
event (transient) objects, note objects, associating them in time, per-note spectral portions
resynthesised per note, and a monitor time/frequency display of note objects. **Kim decided
2026-12-08** that continuous note tracking is wanted. This design tracks notes and shows them
live, but has no transient event objects, no per-note separation or resynthesis, and no editable
note objects. Any later design that adds per-note resynthesis **and** an editable note display
must be screened first.

## 9. Order of work (plans follow approval)

1. **Calm** (small, GUI only, plus the `host_bpm` atomic): Kim sees an immediate difference.
2. **Stage 2 continuity:** Step 0 measurement, then fixes by measured cause, then Hungarian /
   masking.
3. **Note layer** and the Notes view.
4. Stage 3 noisiness only if notes still suffer from noise.

## 10. My calls (check these)

- Calm default 1/32 and range 1/128 … 1/4; ms fallback at 120 BPM.
- Evidence weighting (1 to 0.25), hold = fade = `T`, 50-cent take-over.
- Note limits: 16 notes, 32 harmonics, subharmonics up to 4, ±30 cents, ≥ 3 harmonics with ≥ 2
  in h = 1..4, f0 30 Hz … 5 kHz.
- Membership overlap before pitch / timbre linking; timbre average time constant ~0.5 s.
- A legato step is a new note.
- Notes view hides non-member partials.
- Acceptance numbers in §4.1 and the 0.2 % note budget are proposals for Kim to rule.

## 11. Left to the builder

Score weights; timbre distance measure and threshold; 1€ `beta` values; the exact candidate
pruning that keeps the note layer within budget; the measurement table format.
