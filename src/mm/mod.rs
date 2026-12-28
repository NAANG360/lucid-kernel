pub mod vmm;

use crate::kernel::sync::SpinLock;

pub const PAGE_SIZE: usize = 4096;
/// Early static 1 MiB page pool (256 x 4KB pages) for zero-dependency bring-up.
const POOL_PAGES: usize = 256;

#[repr(C, align(4096))]
struct PagePool {
    mem: [[u8; PAGE_SIZE]; POOL_PAGES],
}

static mut EARLY_POOL: PagePool = PagePool {
    mem: [[0; PAGE_SIZE]; POOL_PAGES],
};

struct FrameAllocator {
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

pub fn alloc_page() -> Option<usize> {
    PMM.lock().alloc_page()
}

pub fn free_page(addr: usize) -> bool {
    PMM.lock().free_page(addr)
}

pub fn stats() -> (usize, usize) {
    let pmm = PMM.lock();
    (pmm.free_pages, POOL_PAGES)
}
