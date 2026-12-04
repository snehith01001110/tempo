//! The `dj` process's allocator (PF-04, ADR 0049): the system allocator, except that blocks of
//! [`DIRECT_MIN_BYTES`] or more (decoded songs, stem windows, analysis buffers) are mapped from
//! the kernel directly and given back to it when they are freed.
//!
//! Why: macOS's allocator keeps freed large blocks resident in its large cache, and only ages
//! them out on later allocator activity (about 30 s after, measured), so a song the set has
//! played past stayed resident next to the songs that replaced it (PF-04's second trap: 599 MB
//! held for 80 s at the start of a set whose plan changed as tracks joined). Turning the cache
//! off for the whole process (`MallocLargeCache=0`) met the budget but slowed every large
//! allocation (an audit 62 → 87 s). Mapping only the very large blocks gives the songs' memory
//! back at once and leaves everything smaller to the system allocator and its caches.
//!
//! Audio first: a zeroed block is touched page by page before it is handed out, as the
//! allocator's own `calloc` does when it reuses a cached block, so the render thread never
//! faults a page of it in. Other blocks are written first by whoever allocated them (the
//! loader thread for a song), never by the render thread, which neither allocates nor frees.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};

/// Blocks of at least this many bytes are mapped directly. A four-minute song's channel at
/// 48 kHz is 46 MB; a 124 s stem window's channel 24 MB.
pub(crate) const DIRECT_MIN_BYTES: usize = 8 << 20;

/// Stride for touching a fresh mapping (the smallest page size of any supported machine).
const TOUCH_STRIDE: usize = 4096;

/// Tag for the mappings, so `vmmap` lists them apart ("Memory Tag 240", the first tag macOS
/// reserves for applications).
#[cfg(target_os = "macos")]
const VM_TAG: libc::c_int = 240 << 24;
#[cfg(not(target_os = "macos"))]
const VM_TAG: libc::c_int = -1;

/// The allocator: see the module documentation.
pub(crate) struct DjAllocator;

/// Whether a block of `layout` is mapped directly. A pure function of the layout, so `dealloc`
/// and `realloc` decide as `alloc` did.
fn direct(layout: Layout) -> bool {
    layout.size() >= DIRECT_MIN_BYTES && layout.align() <= TOUCH_STRIDE
}

/// `size` rounded up to whole pages of [`TOUCH_STRIDE`] (the kernel rounds to its own page).
fn mapped_len(size: usize) -> usize {
    size.div_ceil(TOUCH_STRIDE) * TOUCH_STRIDE
}

/// Maps `size` bytes of zeroed, private memory; null on failure.
fn map(size: usize) -> *mut u8 {
    // SAFETY: an anonymous private mapping at an address of the kernel's choosing touches no
    // memory we own; the result is checked against MAP_FAILED before use.
    let p = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            mapped_len(size),
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_ANON | libc::MAP_PRIVATE,
            VM_TAG,
            0,
        )
    };
    if p == libc::MAP_FAILED {
        std::ptr::null_mut()
    } else {
        p.cast()
    }
}

// SAFETY: every block is either the system allocator's (passed through unchanged) or a fresh
// mapping of at least `layout.size()` bytes, page aligned (so aligned for any `layout` that
// `direct` accepts), unmapped exactly once in `dealloc`; which of the two is decided by
// `direct(layout)` alone, and the caller passes the same layout to `dealloc` as to `alloc`.
unsafe impl GlobalAlloc for DjAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if direct(layout) {
            map(layout.size())
        } else {
            // SAFETY: the caller's contract for `alloc` is the system allocator's.
            unsafe { System.alloc(layout) }
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !direct(layout) {
            // SAFETY: the caller's contract for `alloc_zeroed` is the system allocator's.
            return unsafe { System.alloc_zeroed(layout) };
        }
        let p = map(layout.size());
        if !p.is_null() {
            // Fault every page in here, not on whichever thread reads it first.
            let len = mapped_len(layout.size());
            let mut at = 0;
            while at < len {
                // SAFETY: `at` < `len`, inside the mapping just made, writable; writing the
                // zero it already holds changes nothing but residency.
                unsafe { p.add(at).write_volatile(0) };
                at += TOUCH_STRIDE;
            }
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if direct(layout) {
            // SAFETY: `ptr` came from `map` with this layout's size (the caller's contract:
            // same layout as at allocation), and is unmapped once.
            unsafe { libc::munmap(ptr.cast(), mapped_len(layout.size())) };
        } else {
            // SAFETY: the system allocator made `ptr` with this layout.
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the caller guarantees `new_size` with `layout.align()` is a valid layout.
        let new = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        if !direct(layout) && !direct(new) {
            // SAFETY: both blocks are the system allocator's.
            return unsafe { System.realloc(ptr, layout, new_size) };
        }
        // Across or within mapped blocks: a new block, a copy, the old one freed. Copied, not
        // remapped, so the new block's pages are resident (PF-04's first trap).
        // SAFETY: `new` is a valid non-zero layout (the caller's contract).
        let fresh = unsafe { self.alloc(new) };
        if !fresh.is_null() {
            // SAFETY: both blocks are valid for the smaller size and do not overlap; `ptr`
            // was allocated here with `layout`.
            unsafe {
                std::ptr::copy_nonoverlapping(ptr, fresh, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
        }
        fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_blocks_are_mapped_and_round_trip() {
        let a = DjAllocator;
        let small = Layout::from_size_align(1 << 20, 8).unwrap();
        let big = Layout::from_size_align(DIRECT_MIN_BYTES + 3, 8).unwrap();
        assert!(!direct(small) && direct(big));
        // SAFETY: valid layouts; every block is freed once with its layout.
        unsafe {
            let z = a.alloc_zeroed(big);
            assert!(!z.is_null());
            assert!((0..big.size()).step_by(4093).all(|i| *z.add(i) == 0));
            *z.add(big.size() - 1) = 7;
            // Grow within the mapped sizes, then shrink to the system's: contents kept.
            let g = a.realloc(z, big, 2 * big.size());
            assert_eq!(*g.add(big.size() - 1), 7);
            *g = 9;
            let s = a.realloc(g, Layout::from_size_align(2 * big.size(), 8).unwrap(), 64);
            assert_eq!(*s, 9);
            // And from the system's back to a mapping.
            let m = a.realloc(s, Layout::from_size_align(64, 8).unwrap(), big.size());
            assert_eq!(*m, 9);
            a.dealloc(m, big);
        }
    }

    #[test]
    fn vectors_of_songs_work_through_it() {
        let v: Vec<f32> = (0..(DIRECT_MIN_BYTES / 4 + 10)).map(|i| i as f32).collect();
        let w = v.clone();
        assert_eq!(v[v.len() - 1], w[w.len() - 1]);
        let z = vec![0.0f32; DIRECT_MIN_BYTES];
        assert!(z.iter().step_by(1021).all(|x| *x == 0.0));
    }
}
