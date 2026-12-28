use crate::kpi;

pub struct KernelSymbol {
    pub name: &'static str,
    pub addr: usize,
}

/// Unified Lucid Kernel Symbol Table (`KSYMTAB`) exported to both `.ko` and `.kext` drivers.
pub fn resolve_symbol(name: &str) -> Option<usize> {
    match name {
        // Linux KPI symbols (.ko)
        "printk" | "_printk" => Some(kpi::linux::printk as usize),
        "kmalloc" | "__kmalloc" => Some(kpi::linux::kmalloc as usize),
        "kfree" => Some(kpi::linux::kfree as usize),

        // Darwin / IOKit KPI symbols (.kext)
        "IOLog" | "_IOLog" => Some(kpi::darwin::_IOLog as usize),
        "IOMalloc" | "_IOMalloc" => Some(kpi::darwin::_IOMalloc as usize),
        "IOFree" | "_IOFree" => Some(kpi::darwin::_IOFree as usize),
        "IOService_register" | "_IOService_register" => Some(kpi::darwin::_IOService_register as usize),

        _ => None,
    }
}
