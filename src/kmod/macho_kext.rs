use super::ksymtab;
use crate::loader::{parse_macho64, MH_KEXT_BUNDLE, MH_OBJECT};

#[derive(Debug, Clone, Copy)]
pub struct KextInfo {
    pub cputype: u32,
    pub filetype: u32,
    pub ncmds: u32,
    pub resolved_syms: usize,
}

/// Validate and bind a macOS `.kext` (Mach-O `MH_KEXT_BUNDLE` or `MH_OBJECT`) against Lucid's Darwin/IOKit KPI.
pub fn load_kext(name: &str, image: &[u8], required_syms: &[&str]) -> Result<KextInfo, &'static str> {
    let hdr = parse_macho64(image).ok_or("invalid Mach-O 64-bit header for .kext")?;
    if hdr.filetype != MH_KEXT_BUNDLE && hdr.filetype != MH_OBJECT {
        return Err(".kext must be MH_KEXT_BUNDLE or MH_OBJECT");
    }

    let mut resolved = 0usize;
    for sym in required_syms {
        if ksymtab::resolve_symbol(sym).is_none() {
            return Err("unresolved Darwin/IOKit KPI symbol in .kext");
        }
        resolved += 1;
    }

    crate::kprintln!(
        "[kmod] loaded Darwin .kext '{}' (cputype={:#x}, filetype={:#x}, bound_kpi_syms={})",
        name, hdr.cputype, hdr.filetype, resolved
    );

    Ok(KextInfo {
        cputype: hdr.cputype,
        filetype: hdr.filetype,
        ncmds: hdr.ncmds,
        resolved_syms: resolved,
    })
}
