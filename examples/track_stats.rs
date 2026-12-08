//! Scratch diagnostic (not part of the plugin): run the stage-1 partial tracker over a raw
//! mono f32le file and report track churn. Usage:
//!   cargo run --release --example track_stats -- <file.f32> <sample_rate> [fft_size]
use std::collections::HashMap;

use num_complex::Complex;
use realfft::RealFftPlanner;
use spectral_forge::dsp::partial_tracker::{PartialTracker, TrackerConfig};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let sr: f32 = a[2].parse().unwrap();
    let n: usize = a.get(3).map_or(2048, |s| s.parse().unwrap());
    let sig: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let hop = n / 4;
    let hop_ms = hop as f32 / sr * 1000.0;
    let win: Vec<f32> = (0..n).map(|i| (0.5 * (1.0 - (std::f64::consts::TAU * i as f64 / n as f64).cos())) as f32).collect();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let cfg = TrackerConfig::default();
    let mut tr = PartialTracker::new();
    tr.reset(sr, n);

    // id -> (first hop, last hop, peak amp dB relative to frame max, sum |dcents|, n dcents, last freq)
    struct T { first: usize, last: usize, peak_rel: f32, jit: f64, nj: u32, lastf: f32 }
    let mut tracks: HashMap<u32, T> = HashMap::new();
    let mut hops = 0usize;
    let mut track_hops = 0usize;
    let mut start = 0;
    let mut buf = vec![0f32; n];
    let mut spec: Vec<Complex<f32>> = fft.make_output_vec();
    while start + n <= sig.len() {
        for i in 0..n { buf[i] = sig[start + i] * win[i]; }
        fft.process(&mut buf, &mut spec).unwrap();
        let ps = tr.process_hop(&spec, &cfg);
        let maxa = ps.iter().map(|p| p.amp).fold(1e-12f32, f32::max);
        for p in ps {
            let rel = 20.0 * (p.amp.max(1e-12) / maxa).log10();
            let t = tracks.entry(p.id).or_insert(T { first: hops, last: hops, peak_rel: -999.0, jit: 0.0, nj: 0, lastf: p.freq_hz });
            if t.last + 1 == hops && t.lastf > 0.0 && p.freq_hz > 0.0 {
                t.jit += (1200.0 * (p.freq_hz / t.lastf).log2()).abs() as f64;
                t.nj += 1;
            }
            t.last = hops;
            t.lastf = p.freq_hz;
            t.peak_rel = t.peak_rel.max(rel);
        }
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
}
