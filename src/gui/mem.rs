//! Allocator tuning. On Linux (glibc) every thread that allocates can get
//! its own malloc arena, and freed memory is rarely returned to the OS, so a
//! multi-threaded app's resident memory creeps upward. We cap the number of
//! arenas and trim the heap after large frees. Other platforms: no-ops.

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod imp {
    extern "C" {
        fn mallopt(param: i32, value: i32) -> i32;
        fn malloc_trim(pad: usize) -> i32;
    }
    const M_ARENA_MAX: i32 = -8;

    pub fn tune() {
        // SAFETY: plain libc call, made before any worker threads start.
        unsafe {
            mallopt(M_ARENA_MAX, 2);
        }
    }

    pub fn trim() {
        // SAFETY: plain libc call; only releases free memory.
        unsafe {
            malloc_trim(0);
        }
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
mod imp {
    pub fn tune() {}
    pub fn trim() {}
}

pub use imp::{trim, tune};
