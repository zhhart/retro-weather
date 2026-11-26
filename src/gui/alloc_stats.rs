//! Optional heap statistics (build with `--features alloc-stats`).
//! Counts live and peak heap bytes and allocation calls made through Rust's
//! allocator; memory allocated by the GPU driver is not included.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub struct Counting;

pub static LIVE: AtomicUsize = AtomicUsize::new(0);
pub static PEAK: AtomicUsize = AtomicUsize::new(0);
pub static CALLS: AtomicUsize = AtomicUsize::new(0);

fn grew(n: usize) {
    let now = LIVE.fetch_add(n, Relaxed) + n;
    PEAK.fetch_max(now, Relaxed);
    CALLS.fetch_add(1, Relaxed);
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            grew(l.size());
        }
        p
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            grew(l.size());
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size(), Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            LIVE.fetch_sub(l.size(), Relaxed);
            grew(new);
        }
        q
    }
}

/// One-line summary; `frames` is the number of frames since the last call.
pub fn report(frames: u64, last_calls: &mut usize) -> String {
    let calls = CALLS.load(Relaxed);
    let per_frame = (calls - *last_calls) as f64 / frames.max(1) as f64;
    *last_calls = calls;
    format!(
        "heap live {:.1} MiB, peak {:.1} MiB, {:.0} allocations/frame",
        LIVE.load(Relaxed) as f64 / 1048576.0,
        PEAK.load(Relaxed) as f64 / 1048576.0,
        per_frame
    )
}
