//! # Unified Kernel Symbol Table (`kmod::ksymtab`)
//!
//! Resolves imported symbols for native Lucid `.lkx` extensions as well as
//! compatibility `.ko` and `.kext` drivers.

use crate::kpi;

pub struct KernelSymbol {
    pub name: &'static str,
    pub addr: usize,
}

/// Resolve a symbol name against Lucid's native KPI and compatibility shims.
pub fn resolve_symbol(name: &str) -> Option<usize> {
    match name {
        // Native Lucid KPI (.lkx)
        "lucid_log" => Some(kpi::lucid::lucid_log as usize),
        "lucid_alloc_page" => Some(kpi::lucid::lucid_alloc_page as usize),
        "lucid_free_page" => Some(kpi::lucid::lucid_free_page as usize),
        "lucid_register_device" => Some(kpi::lucid::lucid_register_device as usize),

        // Linux compatibility KPI (.ko)
        "printk" | "_printk" => Some(kpi::linux::printk as usize),
        "kmalloc" | "__kmalloc" => Some(kpi::linux::kmalloc as usize),
        "kfree" => Some(kpi::linux::kfree as usize),

        // Darwin / IOKit compatibility KPI (.kext)
        "IOLog" | "_IOLog" => Some(kpi::darwin::_IOLog as usize),
        "IOMalloc" | "_IOMalloc" => Some(kpi::darwin::_IOMalloc as usize),
        "IOFree" | "_IOFree" => Some(kpi::darwin::_IOFree as usize),
        "IOService_register" | "_IOService_register" => Some(kpi::darwin::_IOService_register as usize),

        _ => None,
    }
}
