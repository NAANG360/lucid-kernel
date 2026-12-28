use super::{alloc_page, PAGE_SIZE};

/// Architecture-independent virtual memory protection flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageFlags(pub u64);

impl PageFlags {
    pub const READ: u64 = 1 << 0;
    pub const WRITE: u64 = 1 << 1;
    pub const EXEC: u64 = 1 << 2;
    pub const USER: u64 = 1 << 3;

    pub const fn new(bits: u64) -> Self {
        Self(bits)
    }
}

/// 4-level 4KB page table root (compatible with AArch64 TTBR0_EL1 and x86_64 PML4/CR3).
pub struct AddressSpace {
    root_phys: usize,
    mapped_pages: usize,
}

const DESC_VALID: u64 = 1 << 0;
const DESC_TABLE_OR_PAGE: u64 = 1 << 1;
const DESC_AF: u64 = 1 << 10;
const DESC_AP_USER: u64 = 1 << 6;
const DESC_AP_RO: u64 = 1 << 7;
const DESC_UXN: u64 = 1 << 54;
const DESC_PXN: u64 = 1 << 53;
const ADDR_MASK: u64 = 0x0000_ffff_ffff_f000;

impl AddressSpace {
    /// Allocate a fresh 4KB root page table.
    pub fn new() -> Option<Self> {
        let root_phys = alloc_page()?;
        Some(Self {
            root_phys,
            mapped_pages: 0,
        })
    }

    pub fn root_phys(&self) -> usize {
        self.root_phys
    }

    pub fn mapped_pages(&self) -> usize {
        self.mapped_pages
    }

    /// Map a single 4KB virtual page `va` -> physical frame `pa` across L0 -> L1 -> L2 -> L3.
    pub fn map_page(&mut self, va: usize, pa: usize, flags: PageFlags) -> Result<(), &'static str> {
        let l0_idx = (va >> 39) & 0x1ff;
        let l1_idx = (va >> 30) & 0x1ff;
        let l2_idx = (va >> 21) & 0x1ff;
        let l3_idx = (va >> 12) & 0x1ff;

        let l1 = Self::next_or_alloc(self.root_phys, l0_idx)?;
        let l2 = Self::next_or_alloc(l1, l1_idx)?;
        let l3 = Self::next_or_alloc(l2, l2_idx)?;

        let mut leaf = (pa as u64 & ADDR_MASK) | DESC_VALID | DESC_TABLE_OR_PAGE | DESC_AF;
        if (flags.0 & PageFlags::USER) != 0 {
            leaf |= DESC_AP_USER;
        }
        if (flags.0 & PageFlags::WRITE) == 0 {
            leaf |= DESC_AP_RO;
        }
        if (flags.0 & PageFlags::EXEC) == 0 {
            leaf |= DESC_UXN | DESC_PXN;
        }

        let table = unsafe { core::slice::from_raw_parts_mut(l3 as *mut u64, PAGE_SIZE / 8) };
        table[l3_idx] = leaf;
        self.mapped_pages += 1;
        Ok(())
    }

    /// Software page-table walk verifying `va` -> `pa` translation.
    pub fn translate(&self, va: usize) -> Option<usize> {
        let l0_idx = (va >> 39) & 0x1ff;
        let l1_idx = (va >> 30) & 0x1ff;
        let l2_idx = (va >> 21) & 0x1ff;
        let l3_idx = (va >> 12) & 0x1ff;

        let l1 = Self::next_existing(self.root_phys, l0_idx)?;
        let l2 = Self::next_existing(l1, l1_idx)?;
        let l3 = Self::next_existing(l2, l2_idx)?;

        let table = unsafe { core::slice::from_raw_parts(l3 as *const u64, PAGE_SIZE / 8) };
        let entry = table[l3_idx];
        if (entry & DESC_VALID) == 0 {
            return None;
        }
        Some(((entry & ADDR_MASK) as usize) | (va & 0xfff))
    }

    fn next_existing(table_phys: usize, idx: usize) -> Option<usize> {
        let table = unsafe { core::slice::from_raw_parts(table_phys as *const u64, PAGE_SIZE / 8) };
        let entry = table[idx];
        if (entry & DESC_VALID) == 0 {
            None
        } else {
            Some((entry & ADDR_MASK) as usize)
        }
    }

    fn next_or_alloc(table_phys: usize, idx: usize) -> Result<usize, &'static str> {
        let table = unsafe { core::slice::from_raw_parts_mut(table_phys as *mut u64, PAGE_SIZE / 8) };
        if (table[idx] & DESC_VALID) != 0 {
            return Ok((table[idx] & ADDR_MASK) as usize);
        }
        let next = alloc_page().ok_or("VMM out of page table frames")?;
        table[idx] = (next as u64 & ADDR_MASK) | DESC_VALID | DESC_TABLE_OR_PAGE;
        Ok(next)
    }
}
