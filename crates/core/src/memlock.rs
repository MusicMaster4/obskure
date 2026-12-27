//! Fixed-size secret buffers in pages of their own, locked in RAM on Windows
//! and left out of any crash dump Windows Error Reporting writes.
//!
//! Each buffer gets whole pages so unlocking it on drop can never unlock a
//! neighbour. Locking is best effort: if Windows refuses (working set quota),
//! the bytes are still wiped on drop.

use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};
use std::ptr::NonNull;
use zeroize::Zeroize;

// Windows pages are 4 KiB on every architecture it ships on.
const PAGE: usize = 4096;

pub(crate) struct Locked<const N: usize> {
    ptr: NonNull<[u8; N]>,
    locked: bool,
}

// SAFETY: `Locked` owns its allocation exclusively, like a `Box<[u8; N]>`.
unsafe impl<const N: usize> Send for Locked<N> {}
// SAFETY: shared access only hands out `&[u8; N]`.
unsafe impl<const N: usize> Sync for Locked<N> {}

impl<const N: usize> Locked<N> {
    fn layout() -> Layout {
        let size = N.div_ceil(PAGE).max(1) * PAGE;
        Layout::from_size_align(size, PAGE)
            .unwrap_or_else(|_| handle_alloc_error(Layout::new::<u8>()))
    }

    pub(crate) fn zeroed() -> Self {
        let layout = Self::layout();
        // SAFETY: the layout has a non-zero size.
        let raw = unsafe { alloc_zeroed(layout) };
        let Some(ptr) = NonNull::new(raw.cast::<[u8; N]>()) else {
            handle_alloc_error(layout)
        };
        let locked = os::lock(raw, layout.size());
        os::exclude_from_dumps(raw, layout.size());
        Locked { ptr, locked }
    }

    pub(crate) fn from_slice(bytes: &[u8; N]) -> Self {
        let mut this = Self::zeroed();
        this.bytes_mut().copy_from_slice(bytes);
        this
    }

    pub(crate) fn bytes(&self) -> &[u8; N] {
        // SAFETY: `ptr` is valid, aligned and initialised for the life of `self`.
        unsafe { self.ptr.as_ref() }
    }

    pub(crate) fn bytes_mut(&mut self) -> &mut [u8; N] {
        // SAFETY: as above, and `&mut self` guarantees exclusive access.
        unsafe { self.ptr.as_mut() }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn is_locked(&self) -> bool {
        self.locked
    }
}

impl<const N: usize> Drop for Locked<N> {
    fn drop(&mut self) {
        let layout = Self::layout();
        let raw = self.ptr.as_ptr().cast::<u8>();
        // SAFETY: the allocation is `layout.size()` bytes long and owned by us.
        let all = unsafe { std::slice::from_raw_parts_mut(raw, layout.size()) };
        all.zeroize();
        os::include_in_dumps(raw);
        if self.locked {
            os::unlock(raw, layout.size());
        }
        // SAFETY: allocated in `zeroed` with this exact layout.
        unsafe { dealloc(raw, layout) };
    }
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn VirtualLock(address: *const c_void, size: usize) -> i32;
        fn VirtualUnlock(address: *const c_void, size: usize) -> i32;
        fn WerRegisterExcludedMemoryBlock(address: *const c_void, size: u32) -> i32;
        fn WerUnregisterExcludedMemoryBlock(address: *const c_void) -> i32;
    }

    pub(super) fn lock(ptr: *mut u8, len: usize) -> bool {
        // SAFETY: `ptr..ptr + len` is a live allocation owned by the caller.
        unsafe { VirtualLock(ptr.cast(), len) != 0 }
    }

    pub(super) fn unlock(ptr: *mut u8, len: usize) {
        // SAFETY: same region that was locked; failure only means it was already unlocked.
        unsafe { VirtualUnlock(ptr.cast(), len) };
    }

    /// Best effort: Windows keeps a limited number of these per process.
    pub(super) fn exclude_from_dumps(ptr: *mut u8, len: usize) {
        // SAFETY: `ptr..ptr + len` is a live allocation owned by the caller.
        unsafe { WerRegisterExcludedMemoryBlock(ptr.cast(), len as u32) };
    }

    pub(super) fn include_in_dumps(ptr: *mut u8) {
        // SAFETY: only forgets the registration made for this address.
        unsafe { WerUnregisterExcludedMemoryBlock(ptr.cast()) };
    }
}

#[cfg(not(windows))]
mod os {
    pub(super) fn lock(_ptr: *mut u8, _len: usize) -> bool {
        false
    }

    pub(super) fn unlock(_ptr: *mut u8, _len: usize) {}

    pub(super) fn exclude_from_dumps(_ptr: *mut u8, _len: usize) {}

    pub(super) fn include_in_dumps(_ptr: *mut u8) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_and_page_aligns() {
        let mut key = Locked::<32>::zeroed();
        assert_eq!(key.bytes(), &[0u8; 32]);
        key.bytes_mut()[0] = 7;
        assert_eq!(key.bytes()[0], 7);
        assert_eq!(key.ptr.as_ptr() as usize % PAGE, 0);
        let copy = Locked::<5000>::zeroed();
        assert_eq!(Locked::<5000>::layout().size(), 2 * PAGE);
        drop(copy);
    }

    #[cfg(windows)]
    #[test]
    fn locks_on_windows() {
        let key = Locked::<32>::from_slice(&[1; 32]);
        assert!(key.is_locked());
    }

    #[cfg(windows)]
    #[test]
    fn pages_are_excluded_from_dumps_while_alive() {
        #[link(name = "kernel32")]
        extern "system" {
            fn WerUnregisterExcludedMemoryBlock(address: *const std::ffi::c_void) -> i32;
        }
        let key = Locked::<32>::zeroed();
        let raw = key.ptr.as_ptr().cast::<std::ffi::c_void>();
        // Unregistering succeeds only for a registered block; register it again after.
        // SAFETY: the address of a live allocation.
        assert_eq!(unsafe { WerUnregisterExcludedMemoryBlock(raw) }, 0);
        os::exclude_from_dumps(raw.cast(), PAGE);
        drop(key);
        // SAFETY: as above; the block was unregistered on drop.
        assert_ne!(unsafe { WerUnregisterExcludedMemoryBlock(raw) }, 0);
    }
}
