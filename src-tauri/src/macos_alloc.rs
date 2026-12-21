//! macOS global allocator that routes large Rust allocations directly through `mmap`/`munmap`.
//!
//! macOS `libsystem_malloc` (`xzone` on AppKit GUI processes) retains freed `Malloc Large`
//! segments as dirty, non-reclaimable memory when large buffers (> 2 MiB) grow repeatedly via
//! `realloc()` (for example `Vec` growth during scans or queries), driving physical footprint
//! above 1 GiB even when live heap usage is under 20 MiB. Bypassing `xzone` for allocations at
//! or above [`MMAP_THRESHOLD`] returns physical pages to the kernel immediately on `dealloc`
//! while keeping all smaller allocations on [`System`] with zero syscall overhead.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Allocations of at least this many bytes (with alignment <= page size) use anonymous `mmap`.
/// Set to 1 MiB: safely below macOS `xzone`'s 2 MiB `Malloc Large` cliff while avoiding syscall
/// and TLB-shootdown churn on medium IPC JSON strings (256 KiB–900 KiB).
pub const MMAP_THRESHOLD: usize = 1024 * 1024;

/// Darwin `VM_MAKE_TAG(VM_MEMORY_APPLICATION_SPECIFIC_1)` (`240 << 24`) so `vmmap`/`footprint`
/// distinguish these mappings from generic anonymous VM allocations.
const MMAP_VM_TAG: libc::c_int = (240_u32 << 24) as libc::c_int;

static PAGE_SIZE: AtomicUsize = AtomicUsize::new(0);

fn page_size() -> usize {
    let cached = PAGE_SIZE.load(Ordering::Relaxed);
    if cached != 0 {
        return cached;
    }
    // SAFETY: `sysconf(_SC_PAGESIZE)` is thread-safe and has no preconditions.
    let raw = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let size = usize::try_from(raw).ok().filter(|&n| n >= 4096 && n.is_power_of_two()).unwrap_or(16384);
    PAGE_SIZE.store(size, Ordering::Relaxed);
    size
}

fn aligned_len(size: usize, page: usize) -> Option<usize> {
    size.checked_add(page - 1).map(|n| n & !(page - 1))
}

fn use_mmap(layout: Layout, page: usize) -> bool {
    layout.size() >= MMAP_THRESHOLD && layout.align() <= page
}

unsafe fn mmap_alloc(len: usize) -> *mut u8 {
    // SAFETY: anonymous private mapping of `len` bytes with read/write permissions.
    // On macOS, passing `VM_MAKE_TAG(240)` as the `fd` argument with `MAP_ANON` tags the VM region.
    let ptr = unsafe { libc::mmap(ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON, MMAP_VM_TAG, 0) };
    if ptr::eq(ptr, libc::MAP_FAILED) {
        ptr::null_mut()
    } else {
        ptr.cast::<u8>()
    }
}

pub struct MacosAlloc;

// SAFETY: `use_mmap` is a pure function of `(layout, page_size())` and `page_size()` is invariant
// for the process lifetime, so every pointer returned by `alloc`/`alloc_zeroed`/`realloc` is
// later freed or resized through the exact matching backend (`mmap`/`munmap` vs `System`).
unsafe impl GlobalAlloc for MacosAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let page = page_size();
        if use_mmap(layout, page) {
            let Some(len) = aligned_len(layout.size(), page) else { return ptr::null_mut() };
            return unsafe { mmap_alloc(len) };
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let page = page_size();
        if use_mmap(layout, page) {
            // Anonymous `mmap` pages are guaranteed zero-initialized by the kernel.
            let Some(len) = aligned_len(layout.size(), page) else { return ptr::null_mut() };
            return unsafe { mmap_alloc(len) };
        }
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let page = page_size();
        if use_mmap(layout, page) {
            if let Some(len) = aligned_len(layout.size(), page) {
                unsafe {
                    libc::munmap(ptr.cast(), len);
                }
            }
            return;
        }
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, old_layout: Layout, new_size: usize) -> *mut u8 {
        if new_size == 0 {
            return ptr::null_mut();
        }
        let Ok(new_layout) = Layout::from_size_align(new_size, old_layout.align()) else {
            return ptr::null_mut();
        };
        let page = page_size();
        let old_mmap = use_mmap(old_layout, page);
        let new_mmap = use_mmap(new_layout, page);
        if !old_mmap && !new_mmap {
            return unsafe { System.realloc(ptr, old_layout, new_size) };
        }
        if old_mmap && new_mmap {
            let (Some(old_len), Some(new_len)) = (aligned_len(old_layout.size(), page), aligned_len(new_size, page)) else {
                return ptr::null_mut();
            };
            if old_len == new_len {
                return ptr;
            }
            if new_len < old_len {
                // SAFETY: `ptr` is page-aligned and `[ptr + new_len, ptr + old_len)` is the
                // page-aligned tail of this anonymous mapping; unmapping it returns those pages
                // immediately without allocating or copying.
                unsafe {
                    libc::munmap(ptr.add(new_len).cast(), old_len - new_len);
                }
                return ptr;
            }
        }
        let new_ptr = unsafe { self.alloc(new_layout) };
        if new_ptr.is_null() {
            return ptr::null_mut();
        }
        unsafe {
            ptr::copy_nonoverlapping(ptr, new_ptr, old_layout.size().min(new_size));
            self.dealloc(ptr, old_layout);
        }
        new_ptr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_to_large_to_small_realloc_preserves_bytes() {
        let alloc = MacosAlloc;
        let small = Layout::from_size_align(1024, 8).unwrap();
        unsafe {
            let p = alloc.alloc(small);
            assert!(!p.is_null());
            for i in 0..1024 {
                *p.add(i) = (i % 251) as u8;
            }
            // small -> mmap
            let big_size = MMAP_THRESHOLD + 70_000;
            let p = alloc.realloc(p, small, big_size);
            assert!(!p.is_null());
            for i in 0..1024 {
                assert_eq!(*p.add(i), (i % 251) as u8);
            }
            // mmap -> mmap (same page bucket)
            let big_layout = Layout::from_size_align(big_size, 8).unwrap();
            let p2 = alloc.realloc(p, big_layout, big_size + 16);
            assert!(!p2.is_null());
            assert_eq!(*p2.add(1023), (1023 % 251) as u8);
            // mmap -> mmap (larger)
            let big_layout2 = Layout::from_size_align(big_size + 16, 8).unwrap();
            let huge_size = 4 * 1024 * 1024;
            let p3 = alloc.realloc(p2, big_layout2, huge_size);
            assert!(!p3.is_null());
            for i in 0..1024 {
                assert_eq!(*p3.add(i), (i % 251) as u8);
            }
            // mmap -> mmap (smaller: shrinks in place via tail munmap)
            let huge_layout = Layout::from_size_align(huge_size, 8).unwrap();
            let shrunk_size = MMAP_THRESHOLD + 64 * 1024;
            let p3b = alloc.realloc(p3, huge_layout, shrunk_size);
            assert_eq!(p3b, p3, "shrinking within mmap threshold reuses mapping in place");
            for i in 0..1024 {
                assert_eq!(*p3b.add(i), (i % 251) as u8);
            }
            // mmap -> small
            let shrunk_layout = Layout::from_size_align(shrunk_size, 8).unwrap();
            let p4 = alloc.realloc(p3b, shrunk_layout, 512);
            assert!(!p4.is_null());
            for i in 0..512 {
                assert_eq!(*p4.add(i), (i % 251) as u8);
            }
            alloc.dealloc(p4, Layout::from_size_align(512, 8).unwrap());
        }
    }

    #[test]
    fn alloc_zeroed_large_is_zeroed() {
        let alloc = MacosAlloc;
        let layout = Layout::from_size_align(MMAP_THRESHOLD * 2, 16).unwrap();
        unsafe {
            let p = alloc.alloc_zeroed(layout);
            assert!(!p.is_null());
            let slice = std::slice::from_raw_parts(p, layout.size());
            assert!(slice.iter().all(|&b| b == 0));
            alloc.dealloc(p, layout);
        }
    }

    #[test]
    fn over_aligned_large_alloc_falls_back_cleanly() {
        let alloc = MacosAlloc;
        let align = page_size() * 2;
        let layout = Layout::from_size_align(MMAP_THRESHOLD * 2, align).unwrap();
        unsafe {
            let p = alloc.alloc(layout);
            assert!(!p.is_null());
            assert_eq!((p as usize) % align, 0);
            *p = 42;
            let p = alloc.realloc(p, layout, MMAP_THRESHOLD * 3);
            assert!(!p.is_null());
            assert_eq!((p as usize) % align, 0);
            assert_eq!(*p, 42);
            alloc.dealloc(p, Layout::from_size_align(MMAP_THRESHOLD * 3, align).unwrap());
        }
    }
}
