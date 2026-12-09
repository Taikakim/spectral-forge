//! `SeriesFinder::find` must not allocate (audio-thread rule). Same allocator arrangement as
//! `partial_tracker_alloc.rs`: debug builds run inside `assert_no_alloc` (nih_plug installs the
//! allocator), release builds install a counting allocator here.

use spectral_forge::dsp::note_tracker::{NoteConfig, NoteTracker, SeriesFinder};
use spectral_forge::dsp::partial_tracker::{Partial, PartialState};

#[cfg(not(debug_assertions))]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub struct Counting;
    pub static ALLOCS: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        pub static ON: Cell<bool> = const { Cell::new(false) };
    }
    fn tick() {
        if ON.with(|c| c.get()) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
    }
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            tick();
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            tick();
            System.dealloc(p, l)
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, s: usize) -> *mut u8 {
            tick();
            System.realloc(p, l, s)
        }
    }
    #[global_allocator]
    static GLOBAL: Counting = Counting;

    pub fn count<F: FnOnce()>(f: F) -> usize {
        let before = ALLOCS.load(Ordering::Relaxed);
        ON.with(|c| c.set(true));
        f();
        ON.with(|c| c.set(false));
        ALLOCS.load(Ordering::Relaxed) - before
    }
}

#[cfg(debug_assertions)]
fn allocs_in<F: FnOnce()>(f: F) -> usize {
    assert_no_alloc::assert_no_alloc(f);
    0
}

#[cfg(not(debug_assertions))]
fn allocs_in<F: FnOnce()>(f: F) -> usize {
    counting::count(f)
}

fn partial(id: u32, f: f32, amp: f32) -> Partial {
    Partial {
        id,
        freq_hz: f,
        amp,
        slope_hz_s: 0.0,
        age: 20,
        state: PartialState::Active,
        noisiness: 0.0,
        low_k: 0,
        high_k: 0,
    }
}

#[test]
fn find_does_not_allocate() {
    // A chord plus 40 unrelated stacks (the dense case), so every path (claims, sharing, caps) runs.
    let mut ps: Vec<Partial> = Vec::new();
    for &f0 in &[261.626f32, 329.628, 391.995] {
        for h in 1..=8u32 {
            ps.push(partial(ps.len() as u32, f0 * h as f32, 0.1 / h as f32));
        }
    }
    let mut dense: Vec<Partial> = Vec::new();
    for i in 0..40 {
        let f0 = 70.0 * 1.07f32.powi(i);
        for h in 1..=6u32 {
            dense.push(partial(dense.len() as u32, f0 * h as f32, 0.1 / h as f32));
        }
    }
    let cfg = NoteConfig::default();
    let mut f = SeriesFinder::new();
    let mut total = 0usize;
    let allocs = allocs_in(|| {
        for _ in 0..50 {
            total += f.find(&ps, &cfg).len();
            total += f.find(&dense, &cfg).len();
            total += f.find(&[], &cfg).len();
        }
    });
    assert!(total > 0);
    assert_eq!(allocs, 0, "find allocated {allocs} times");
}

fn stack(out: &mut Vec<Partial>, f0: f32, hs: std::ops::RangeInclusive<u32>, gain: f32) {
    for h in hs {
        out.push(partial(out.len() as u32, f0 * h as f32, gain / h as f32));
    }
}

#[test]
fn process_hop_does_not_allocate() {
    // A scripted run through every lifecycle path: births (2-hop confirmation), matches by
    // membership and by pitch/timbre, a glide, a legato step, coasting, dying, removal, revival,
    // dense input at the note cap, then silence.
    let mut hops: Vec<Vec<Partial>> = Vec::new();
    for i in 0..12 {
        let mut ps = Vec::new();
        for (j, &f0) in [261.626f32, 329.628, 391.995].iter().enumerate() {
            stack(&mut ps, f0 * (1.0 + 0.004 * i as f32), 1..=8, 0.1 - 0.02 * j as f32);
        }
        hops.push(ps);
    }
    for _ in 0..4 {
        hops.push(Vec::new()); // coast, die, remove
    }
    for i in 0..6 {
        let mut ps = Vec::new();
        stack(&mut ps, 200.0 + 3.0 * i as f32, 1..=10, 0.1); // new note; ids churn (fresh ids)
        for p in ps.iter_mut() {
            p.id += 1000 * (i as u32 / 2);
        }
        hops.push(ps);
    }
    for _ in 0..6 {
        let mut dense: Vec<Partial> = Vec::new();
        for i in 0..40 {
            stack(&mut dense, 70.0 * 1.07f32.powi(i), 1..=6, 0.1);
        }
        hops.push(dense);
    }
    for _ in 0..8 {
        hops.push(Vec::new());
    }
    let cfg = NoteConfig::default();
    let mut nt = NoteTracker::new();
    nt.reset(48_000.0, 2048);
    let mut total = 0usize;
    let allocs = allocs_in(|| {
        for _ in 0..5 {
            for ps in &hops {
                total += nt.process_hop(ps, &cfg).len();
            }
        }
        nt.reset(48_000.0, 2048);
        total += nt.process_hop(&hops[0], &cfg).len();
    });
    assert!(total > 0);
    assert_eq!(allocs, 0, "process_hop allocated {allocs} times");
}
