//! A global allocator that wipes every block it frees. Secrets pass through code we do not
//! control on their way to and from the page (IPC buffers, JSON values, strings), and a
//! freed block keeps its bytes until reused. Wiping on free leaves none of them behind.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr;

pub struct Wiping;

/// Zeroes `len` bytes at `ptr` in a way the compiler keeps.
///
/// # Safety
/// `ptr` must be valid for writes of `len` bytes.
unsafe fn wipe(ptr: *mut u8, len: usize) {
    // SAFETY: as the caller promises.
    unsafe { ptr::write_bytes(ptr, 0, len) };
    std::hint::black_box(ptr);
}

// SAFETY: every method hands the request to `System` unchanged, and only writes to a block
// it owns before giving it back.
unsafe impl GlobalAlloc for Wiping {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's layout, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the block is ours until freed and holds `layout.size()` bytes.
        unsafe {
            wipe(ptr, layout.size());
            System.dealloc(ptr, layout);
        }
    }

    /// Always moves, so the old block is wiped instead of left to the system allocator.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: GlobalAlloc promises `new_size` rounded to the alignment does not overflow.
        let new_layout = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        // SAFETY: a valid layout of non-zero size, as GlobalAlloc promises.
        let new = unsafe { System.alloc(new_layout) };
        if !new.is_null() {
            // SAFETY: both blocks are live and distinct; the copy fits both.
            unsafe {
                ptr::copy_nonoverlapping(ptr, new, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wipe_zeroes_the_whole_block() {
        let mut block = vec![0xAAu8; 4099];
        // SAFETY: a live buffer of that length.
        unsafe { wipe(block.as_mut_ptr(), block.len()) };
        assert!(block.iter().all(|&b| b == 0));
    }

    #[test]
    fn realloc_keeps_contents_and_alignment() {
        for (size, align, new_size) in [(16, 8, 4096), (4096, 64, 24), (1, 1, 1), (100, 4096, 9000)]
        {
            let layout = Layout::from_size_align(size, align).unwrap();
            // SAFETY: non-zero sizes; every block is freed below with its layout.
            unsafe {
                let p = Wiping.alloc(layout);
                assert!(!p.is_null());
                for i in 0..size {
                    *p.add(i) = (i % 251) as u8;
                }
                let q = Wiping.realloc(p, layout, new_size);
                assert!(!q.is_null());
                assert_eq!(q as usize % align, 0, "aligned to {align}");
                for i in 0..size.min(new_size) {
                    assert_eq!(*q.add(i), (i % 251) as u8);
                }
                Wiping.dealloc(q, Layout::from_size_align(new_size, align).unwrap());
            }
        }
    }

    #[test]
    fn zeroed_blocks_start_zeroed() {
        let layout = Layout::from_size_align(512, 16).unwrap();
        // SAFETY: freed with its layout.
        unsafe {
            let p = Wiping.alloc_zeroed(layout);
            assert!((0..512).all(|i| *p.add(i) == 0));
            Wiping.dealloc(p, layout);
        }
    }
}
