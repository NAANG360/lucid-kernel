//! # Virtual Memory Manager (VMM)
//!
//! 4-level 4 KB page table manager (`L0 -> L1 -> L2 -> L3`, 48-bit VA space).
//! Descriptor bit layout currently targets AArch64 VMSAv8-64 (`TTBR0_EL1`); x86_64
//! `PML4`/`CR3` flag encoding will be gated behind `#[cfg(target_arch)]` when
//! Limine higher-half paging is wired up.

use super::{alloc_page, PAGE_SIZE};

/// Architecture-independent virtual page permission flags.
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

/// Per-task virtual address space rooted at a 4 KB-aligned L0/PML4 table.
pub struct AddressSpace {
    root_phys: usize,
    mapped_pages: usize,
}

// AArch64 VMSAv8-64 4KB granule descriptor bits
const DESC_VALID: u64 = 1 << 0;          // Entry is valid
const DESC_TABLE_OR_PAGE: u64 = 1 << 1;  // Table descriptor (L0-L2) or Page descriptor (L3)
const DESC_AP_USER: u64 = 1 << 6;        // AP[1]: allow EL0 access
const DESC_AP_RO: u64 = 1 << 7;          // AP[2]: read-only
const DESC_AF: u64 = 1 << 10;            // Access Flag (must be 1 to avoid Access Flag fault)
const DESC_PXN: u64 = 1 << 53;           // Privileged Execute-Never
const DESC_UXN: u64 = 1 << 54;           // Unprivileged Execute-Never
const ADDR_MASK: u64 = 0x0000_ffff_ffff_f000;

#[inline]
fn entry_to_addr(entry: u64) -> usize {
    let mut addr = entry & ADDR_MASK;
    #[cfg(target_arch = "x86_64")]
    if (addr & (1u64 << 47)) != 0 {
        addr |= 0xffff_0000_0000_0000;
    }
    addr as usize
}

impl AddressSpace {
    /// Allocate a fresh, zeroed 4 KB root page table from the PMM.
    pub fn new() -> Option<Self> {
        let root_phys = alloc_page()?;
        Some(Self {
            root_phys,
            mapped_pages: 0,
        })
    }

    /// Physical address of the root page table (suitable for `TTBR0_EL1` / `CR3`).
    pub fn root_phys(&self) -> usize {
        self.root_phys
    }

    /// Number of 4 KB leaf pages mapped in this address space.
    pub fn mapped_pages(&self) -> usize {
        self.mapped_pages
    }

    /// Map a single 4 KB virtual page `va` -> physical frame `pa` with `flags`.
    /// Intermediate L1/L2/L3 tables are allocated on demand from the PMM.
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

        // SAFETY: `l3` is a valid, 4KB-aligned physical frame allocated by the PMM.
        // Currently assumes identity-mapped kernel RAM during early bring-up.
        let table = unsafe { core::slice::from_raw_parts_mut(l3 as *mut u64, PAGE_SIZE / 8) };
        table[l3_idx] = leaf;
        self.mapped_pages += 1;
        Ok(())
    }

    /// Software page-table walk translating `va` to its mapped physical address.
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
        Some(entry_to_addr(entry) | (va & 0xfff))
    }

    fn next_existing(table_phys: usize, idx: usize) -> Option<usize> {
        let table = unsafe { core::slice::from_raw_parts(table_phys as *const u64, PAGE_SIZE / 8) };
        let entry = table[idx];
        if (entry & DESC_VALID) == 0 {
            None
        } else {
            Some(entry_to_addr(entry))
        }
    }

    fn next_or_alloc(table_phys: usize, idx: usize) -> Result<usize, &'static str> {
        let table = unsafe { core::slice::from_raw_parts_mut(table_phys as *mut u64, PAGE_SIZE / 8) };
        if (table[idx] & DESC_VALID) != 0 {
            return Ok(entry_to_addr(table[idx]));
        }
        let next = alloc_page().ok_or("VMM out of page table frames")?;
        table[idx] = (next as u64 & ADDR_MASK) | DESC_VALID | DESC_TABLE_OR_PAGE;
        Ok(next)
    }
}
