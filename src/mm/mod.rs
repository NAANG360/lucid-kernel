//! # Physical Memory Manager (PMM)
//!
//! Bitmap-backed 4 KB page-frame allocator.
//!
//! ## Current Implementation & Future Team Notes
//! During early bring-up (v0.1–v0.4), frames are carved from a static 1 MiB BSS pool
//! (`EARLY_POOL`, 256 pages) so the kernel can bootstrap identically on QEMU `virt`,
//! SDM660 `lavender`, and x86_64 without waiting on DTB/Limine memory-map parsers.
//!
//! **Next step for MM contributors:** Parse the DTB `/memory` node (AArch64) or Limine
//! `MemoryMapResponse` (x86_64) to dynamically size the bitmap over all usable RAM.

pub mod vmm;

use crate::kernel::sync::SpinLock;

/// Architectural base page size (4 KiB on both AArch64 and x86_64).
pub const PAGE_SIZE: usize = 4096;

/// Number of 4 KB frames in the early static bring-up pool (1 MiB total).
const POOL_PAGES: usize = 256;

#[repr(C, align(4096))]
struct PagePool {
    mem: [[u8; PAGE_SIZE]; POOL_PAGES],
}

/// Static page-aligned memory pool backing early frame allocations.
/// Accessed exclusively through [`PMM`] under its [`SpinLock`].
static mut EARLY_POOL: PagePool = PagePool {
    mem: [[0; PAGE_SIZE]; POOL_PAGES],
};

struct FrameAllocator {
    /// 1 bit per 4 KB frame (`0` = free, `1` = allocated).
    bitmap: [u64; POOL_PAGES / 64],
    free_pages: usize,
}

impl FrameAllocator {
    const fn new() -> Self {
        Self {
            bitmap: [0; POOL_PAGES / 64],
            free_pages: POOL_PAGES,
        }
    }

    /// Allocate and zero-fill a single 4 KB physical frame.
    fn alloc_page(&mut self) -> Option<usize> {
        for (word_idx, word) in self.bitmap.iter_mut().enumerate() {
            if *word != u64::MAX {
                for bit in 0..64 {
                    if (*word & (1u64 << bit)) == 0 {
                        *word |= 1u64 << bit;
                        self.free_pages -= 1;
                        let page_idx = word_idx * 64 + bit;
                        let base = unsafe { core::ptr::addr_of!(EARLY_POOL.mem) } as usize;
                        let addr = base + page_idx * PAGE_SIZE;
                        // Zero-fill newly allocated frames to prevent cross-task data leaks.
                        unsafe {
                            core::ptr::write_bytes(addr as *mut u8, 0, PAGE_SIZE);
                        }
                        return Some(addr);
                    }
                }
            }
        }
        None
    }

    /// Return a previously allocated 4 KB frame to the pool.
    /// Returns `false` if `addr` is unaligned, out of bounds, or already free.
    fn free_page(&mut self, addr: usize) -> bool {
        let base = unsafe { core::ptr::addr_of!(EARLY_POOL.mem) } as usize;
        if addr < base || (addr - base) % PAGE_SIZE != 0 {
            return false;
        }
        let page_idx = (addr - base) / PAGE_SIZE;
        if page_idx >= POOL_PAGES {
            return false;
        }
        let word_idx = page_idx / 64;
        let bit = page_idx % 64;
        if (self.bitmap[word_idx] & (1u64 << bit)) != 0 {
            self.bitmap[word_idx] &= !(1u64 << bit);
            self.free_pages += 1;
            return true;
        }
        false
    }
}

static PMM: SpinLock<FrameAllocator> = SpinLock::new(FrameAllocator::new());

/// Allocate a zeroed 4 KB physical page frame, or `None` if the pool is exhausted.
pub fn alloc_page() -> Option<usize> {
    PMM.lock().alloc_page()
}

/// Free a 4 KB physical page frame previously returned by [`alloc_page`].
pub fn free_page(addr: usize) -> bool {
    PMM.lock().free_page(addr)
}

/// Return `(free_pages, total_pages)` for diagnostics (`gsh mem`).
pub fn stats() -> (usize, usize) {
    let pmm = PMM.lock();
    (pmm.free_pages, POOL_PAGES)
}
