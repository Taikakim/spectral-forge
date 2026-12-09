//! Scratch diagnostic (not part of the plugin): run the partial tracker over a raw
//! mono f32le file and report track churn. Usage:
//!   cargo run --release --example track_stats -- <file.f32[,more.f32...]> <sample_rate> [fft_size] [gate_sigma|-] [--matcher greedy|hungarian] [--pruning threshold|masking]
//! (`-` keeps the default gate_sigma. `--matcher` / `--pruning` may appear anywhere and default to
//! the `TrackerConfig` defaults. The old positional 5th argument `masking` still works and is the
//! same as `--pruning masking`.)
//! Several comma-separated files are analysed one by one, then their counts are summed and the
//! stage-2 selection rules R1-R3 (design spec 4.1; R1 is the excess over a shifted-window control) are evaluated on the sums.
//! Besides churn metrics it reports why tracks ended (`PartialTracker::ended`), re-births and
//! threshold jumps (Step 0 of tracker stage 2).
use std::collections::HashMap;

use num_complex::Complex;
use realfft::RealFftPlanner;
use spectral_forge::dsp::partial_tracker::{CoastCause, EndReason, MatcherKind, PartialTracker, Pruning, TrackerConfig};

/// Counts for the Step 0 tables; `[all, loud]` pairs where a loud subset exists.
#[derive(Default, Clone, Copy)]
struct Counts {
    deaths: [usize; 2],
    /// Deaths by reason: Level, CoastExpired, Lost.
    by_reason: [[usize; 2]; 3],
    /// Deaths with a birth within +-2 hops of the track's last hop and +-100 cents of its last freq.
    rebirth: [usize; 2],
    /// Same, with the window anchored at the end event hop (the hop the track turned Dying).
    rebirth_at_end: [usize; 2],
    /// Chance-level control: deaths whose window shifted 50 hops later still lies inside the clip
    /// (`elig`), the real re-births among those, and the shifted-window rate (`control`).
    elig: [usize; 2],
    rebirth_elig: [usize; 2],
    control: [usize; 2],
    /// Level deaths, and those in a hop where base_threshold_db rose >= 6 dB within 3 hops.
    level: usize,
    level_jump: usize,
    /// CoastExpired deaths, and those whose coast began in a threshold-jump hop (supplementary).
    coast: usize,
    coast_jump: usize,
    /// Coast starts (first unmatched hop) by cause, `[all, loud][GateMiss, NoPeak]`.
    coast_start: [[usize; 2]; 2],
}

impl Counts {
    fn add(&mut self, o: &Counts) {
        for i in 0..2 {
            self.deaths[i] += o.deaths[i];
            self.rebirth[i] += o.rebirth[i];
            self.rebirth_at_end[i] += o.rebirth_at_end[i];
            self.elig[i] += o.elig[i];
            self.rebirth_elig[i] += o.rebirth_elig[i];
            self.control[i] += o.control[i];
            for r in 0..3 {
                self.by_reason[r][i] += o.by_reason[r][i];
            }
        }
        self.level += o.level;
        self.level_jump += o.level_jump;
        self.coast += o.coast;
        self.coast_jump += o.coast_jump;
        for i in 0..2 {
            for c in 0..2 {
                self.coast_start[i][c] += o.coast_start[i][c];
            }
        }
    }
}

/// Hops by which the control window is shifted after a death's last hop.
const CONTROL_SHIFT: usize = 50;

fn pct(a: usize, b: usize) -> f32 {
    if b == 0 { 0.0 } else { 100.0 * a as f32 / b as f32 }
}

fn print_counts(c: &Counts) {
    for (i, label) in ["all", "loud"].iter().enumerate() {
        let d = c.deaths[i];
        println!(
            "  deaths {label}: {d}  Level {} ({:.0}%)  CoastExpired {} ({:.0}%)  Lost {} ({:.0}%)",
            c.by_reason[0][i], pct(c.by_reason[0][i], d),
            c.by_reason[1][i], pct(c.by_reason[1][i], d),
            c.by_reason[2][i], pct(c.by_reason[2][i], d),
        );
        println!(
            "  re-births {label}: {} of {d} ({:.1}%)   [window anchored at end event: {} ({:.1}%)]",
            c.rebirth[i], pct(c.rebirth[i], d), c.rebirth_at_end[i], pct(c.rebirth_at_end[i], d),
        );
        println!(
            "  re-births vs control {label}: rate {:.1}%  control (window shifted +{CONTROL_SHIFT} hops) {:.1}%  excess {:.1} pp   [{} / {} / {} of {} deaths with the shifted window inside the clip]",
            pct(c.rebirth_elig[i], c.elig[i]), pct(c.control[i], c.elig[i]),
            pct(c.rebirth_elig[i], c.elig[i]) - pct(c.control[i], c.elig[i]),
            c.rebirth_elig[i], c.control[i], c.elig[i], c.deaths[i],
        );
    }
    for (i, label) in ["all", "loud"].iter().enumerate() {
        let [gm, np] = c.coast_start[i];
        println!(
            "  coast starts {label}: {}  gate-miss {gm} ({:.1}%)  no-peak {np} ({:.1}%)",
            gm + np, pct(gm, gm + np), pct(np, gm + np),
        );
    }
    println!(
        "  threshold jumps: Level deaths {} of {} ({:.1}%)   [supplementary: CoastExpired deaths whose coast began in a jump hop: {} of {} ({:.1}%)]",
        c.level_jump, c.level, pct(c.level_jump, c.level), c.coast_jump, c.coast, pct(c.coast_jump, c.coast),
    );
}

/// base[h] rose >= 6 dB over the lowest of the previous three hops' base thresholds.
fn threshold_jump(base: &[f32], h: usize) -> bool {
    if h == 0 || !base[h].is_finite() {
        return false;
    }
    let lo = base[h.saturating_sub(3)..h].iter().copied().filter(|b| b.is_finite()).fold(f32::INFINITY, f32::min);
    lo.is_finite() && base[h] - lo >= 6.0
}

fn analyse(path: &str, sr: f32, n: usize, sigma: Option<f32>, matcher: MatcherKind, pruning: Pruning) -> Counts {
    let bytes = std::fs::read(path).unwrap();
    let sig: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let hop = n / 4;
    let hop_ms = hop as f32 / sr * 1000.0;
    let win: Vec<f32> = (0..n).map(|i| (0.5 * (1.0 - (std::f64::consts::TAU * i as f64 / n as f64).cos())) as f32).collect();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let mut cfg = TrackerConfig { matcher, pruning, ..TrackerConfig::default() };
    if let Some(s) = sigma {
        cfg.gate_sigma = s;
    }
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);

    // id -> (first hop, last hop, peak amp dB relative to frame max, sum |dcents|, n dcents, last freq)
    struct T { first: usize, last: usize, peak_rel: f32, jit: f64, nj: u32, lastf: f32, firstf: f32, end: Option<(usize, EndReason)> }
    let mut tracks: HashMap<u32, T> = HashMap::new();
    let mut base: Vec<f32> = Vec::new();
    let mut coast_starts: Vec<(u32, CoastCause)> = Vec::new();
    let mut hops = 0usize;
    let mut track_hops = 0usize;
    let mut start = 0;
    let mut buf = vec![0f32; n];
    let mut spec: Vec<Complex<f32>> = fft.make_output_vec();
    while start + n <= sig.len() {
        for i in 0..n { buf[i] = sig[start + i] * win[i]; }
        fft.process(&mut buf, &mut spec).unwrap();
        tr.process_hop(&spec, &cfg);
        let ps = tr.partials();
        base.push(tr.base_threshold_db());
        let maxa = ps.iter().map(|p| p.amp).fold(1e-12f32, f32::max);
        for p in ps {
            let rel = 20.0 * (p.amp.max(1e-12) / maxa).log10();
            let t = tracks.entry(p.id).or_insert(T { first: hops, last: hops, peak_rel: -999.0, jit: 0.0, nj: 0, lastf: p.freq_hz, firstf: p.freq_hz, end: None });
            if t.last + 1 == hops && t.lastf > 0.0 && p.freq_hz > 0.0 {
                t.jit += (1200.0 * (p.freq_hz / t.lastf).log2()).abs() as f64;
                t.nj += 1;
            }
            t.last = hops;
            t.lastf = p.freq_hz;
            t.peak_rel = t.peak_rel.max(rel);
        }
        // Ended ids were born at least one hop ago, so they are already in the map.
        for &(id, why) in tr.ended() {
            tracks.get_mut(&id).unwrap().end = Some((hops, why));
        }
        coast_starts.extend_from_slice(tr.coast_starts());
        track_hops += ps.len();
        hops += 1;
        start += hop;
    }
    let dur_s = hops as f32 * hop as f32 / sr;
    println!("N={n} hop={hop_ms:.1} ms  hops={hops} ({dur_s:.1} s)  tracks={}  births/s={:.1}  mean tracks/hop={:.1}",
        tracks.len(), tracks.len() as f32 / dur_s, track_hops as f32 / hops as f32);
    for (label, lo) in [("all", -999.0f32), ("loud (peak within 20 dB of frame max)", -20.0)] {
        let mut life: Vec<f32> = tracks.values().filter(|t| t.peak_rel >= lo).map(|t| (t.last - t.first + 1) as f32 * hop_ms).collect();
        if life.is_empty() { continue; }
        life.sort_by(|a, b| a.total_cmp(b));
        let q = |p: f32| life[((life.len() as f32 * p) as usize).min(life.len() - 1)];
        let short = |ms: f32| 100.0 * life.iter().filter(|&&l| l < ms).count() as f32 / life.len() as f32;
        let tot: f32 = life.iter().sum();
        let long_share = 100.0 * life.iter().filter(|&&l| l >= 250.0).sum::<f32>() / tot;
        let jit: Vec<f64> = tracks.values().filter(|t| t.peak_rel >= lo && t.nj > 0).map(|t| t.jit / t.nj as f64).collect();
        let mut jit = jit; jit.sort_by(|a, b| a.total_cmp(b));
        println!("  {label}: n={}  life ms p25/p50/p75/p95 = {:.0}/{:.0}/{:.0}/{:.0}  <50ms {:.0}%  <100ms {:.0}%  <250ms {:.0}%  marker-time in >=250ms tracks {:.0}%  median per-hop |dcents| {:.1}",
            life.len(), q(0.25), q(0.5), q(0.75), q(0.95), short(50.0), short(100.0), short(250.0), long_share,
            jit.get(jit.len() / 2).copied().unwrap_or(0.0));
    }

    // ── Why tracks ended, re-births, threshold jumps ──────────────────────
    let mut births_by_hop: Vec<Vec<(u32, f32)>> = vec![Vec::new(); hops];
    for (&id, t) in &tracks {
        births_by_hop[t.first].push((id, t.firstf));
    }
    let near = |h_lo: usize, h_hi: usize, id: u32, f: f32| {
        (h_lo..=h_hi.min(hops - 1)).any(|h| {
            births_by_hop[h].iter().any(|&(b, bf)| b != id && f > 0.0 && bf > 0.0 && (1200.0 * (bf / f).log2()).abs() <= 100.0)
        })
    };
    let mut c = Counts::default();
    for (&id, t) in &tracks {
        let Some((e, why)) = t.end else { continue };
        let loud = t.peak_rel >= -20.0;
        let r = match why { EndReason::Level => 0, EndReason::CoastExpired => 1, EndReason::Lost => 2 };
        let rb = near(t.last.saturating_sub(2), t.last + 2, id, t.lastf);
        let rb_end = near(e.saturating_sub(2), e + 2, id, t.lastf);
        // Control: the same test with the window anchored CONTROL_SHIFT hops after the death.
        // Deaths whose shifted window runs past the clip end are excluded from both rates.
        let ctl_ok = t.last + CONTROL_SHIFT + 2 < hops;
        let ctl = ctl_ok && near(t.last + CONTROL_SHIFT - 2, t.last + CONTROL_SHIFT + 2, id, t.lastf);
        for (i, on) in [(0, true), (1, loud)] {
            if !on { continue; }
            c.deaths[i] += 1;
            c.by_reason[r][i] += 1;
            c.rebirth[i] += rb as usize;
            c.rebirth_at_end[i] += rb_end as usize;
            if ctl_ok {
                c.elig[i] += 1;
                c.rebirth_elig[i] += rb as usize;
                c.control[i] += ctl as usize;
            }
        }
        match why {
            EndReason::Level => {
                c.level += 1;
                c.level_jump += threshold_jump(&base, e) as usize;
            }
            EndReason::CoastExpired => {
                c.coast += 1;
                // The peak vanished in the hop the coast began: coast_hops before the end event.
                c.coast_jump += threshold_jump(&base, e.saturating_sub(cfg.coast_hops as usize)) as usize;
            }
            EndReason::Lost => {}
        }
    }
    for &(id, cause) in &coast_starts {
        let cc = match cause { CoastCause::GateMiss => 0, CoastCause::NoPeak => 1 };
        c.coast_start[0][cc] += 1;
        if tracks[&id].peak_rel >= -20.0 {
            c.coast_start[1][cc] += 1;
        }
    }
    print_counts(&c);
    c
}

/// Removes `--name value` from `args` and returns the value, if present.
fn take_flag(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    assert!(i + 1 < args.len(), "{name} needs a value");
    let v = args.remove(i + 1);
    args.remove(i);
    Some(v)
}

fn main() {
    let mut a: Vec<String> = std::env::args().collect();
    let matcher = match take_flag(&mut a, "--matcher").as_deref() {
        None => TrackerConfig::default().matcher,
        Some("greedy") => MatcherKind::Greedy,
        Some("hungarian") => MatcherKind::Hungarian,
        Some(o) => panic!("--matcher: expected greedy|hungarian, got {o}"),
    };
    let flag_pruning = match take_flag(&mut a, "--pruning").as_deref() {
        None => None,
        Some("threshold") => Some(Pruning::Threshold),
        Some("masking") => Some(Pruning::Masking),
        Some(o) => panic!("--pruning: expected threshold|masking, got {o}"),
    };
    let sr: f32 = a[2].parse().unwrap();
    let n: usize = a.get(3).map_or(2048, |s| s.parse().unwrap());
    let sigma: Option<f32> = a.get(4).filter(|s| s.as_str() != "-").map(|s| s.parse().unwrap());
    let pruning = if a.get(5).is_some_and(|s| s == "masking") {
        Pruning::Masking
    } else {
        flag_pruning.unwrap_or(TrackerConfig::default().pruning)
    };
    println!("matcher: {matcher:?}  pruning: {pruning:?}");
    let files: Vec<&str> = a[1].split(',').collect();
    let mut sum = Counts::default();
    for f in &files {
        if files.len() > 1 {
            println!("== clip {} ==", f.rsplit('/').next().unwrap_or(f));
        }
        sum.add(&analyse(f, sr, n, sigma, matcher, pruning));
    }
    if files.len() > 1 {
        println!("== combined ({} clips, N={n}) ==", files.len());
        print_counts(&sum);
        let verdict = |name: &str, what: &str, num: usize, den: usize| {
            let p = pct(num, den);
            println!("  {name}: {} ({p:.1} %)  {what}: {num} of {den}", if p >= 25.0 { "MET" } else { "NOT MET" });
        };
        let rate = pct(sum.rebirth_elig[1], sum.elig[1]);
        let ctl = pct(sum.control[1], sum.elig[1]);
        println!(
            "  R1: {} (rate {rate:.1} %, control {ctl:.1} %, excess {:.1} pp)  loud re-births vs +{CONTROL_SHIFT}-hop control; MET needs >= 10 pp",
            if rate - ctl >= 10.0 { "MET" } else { "NOT MET" }, rate - ctl,
        );
        if sum.level == 0 {
            println!(
                "  R2: n/a (0 of 0 Level deaths)  [supplementary: CoastExpired deaths whose coast began in a jump hop: {} of {} ({:.1}%)]",
                sum.coast_jump, sum.coast, pct(sum.coast_jump, sum.coast),
            );
        } else {
            verdict("R2", "threshold-jump Level deaths / Level deaths", sum.level_jump, sum.level);
        }
        verdict("R3", "loud CoastExpired / loud deaths", sum.by_reason[1][1], sum.deaths[1]);
        let [gm, np] = sum.coast_start[1];
        verdict("R3'", "loud gate-miss coast starts / loud coast starts", gm, gm + np);
    }
}
