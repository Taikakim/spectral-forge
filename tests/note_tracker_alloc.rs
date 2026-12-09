//! `SeriesFinder::find` must not allocate (audio-thread rule). Same allocator arrangement as
//! `partial_tracker_alloc.rs`: debug builds run inside `assert_no_alloc` (nih_plug installs the
//! allocator), release builds install a counting allocator here.

use spectral_forge::dsp::note_tracker::{NoteConfig, SeriesFinder};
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
