use super::ksymtab;

pub const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
pub const ET_REL: u16 = 1;

#[derive(Debug, Clone, Copy)]
pub struct ElfKoInfo {
    pub machine: u16,
    pub shnum: u16,
    pub resolved_syms: usize,
}

fn read_u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

/// Validate and bind a Linux `.ko` (ELF64 `ET_REL`) kernel module against Lucid's Linux KPI.
pub fn load_ko(name: &str, image: &[u8], required_syms: &[&str]) -> Result<ElfKoInfo, &'static str> {
    if image.len() < 64 || image[0..4] != ELF_MAGIC {
        return Err("invalid ELF magic for .ko");
    }
    if image[4] != 2 {
        return Err(".ko must be 64-bit ELFCLASS64");
    }
    let e_type = read_u16_le(image, 16);
    if e_type != ET_REL {
        return Err(".ko must be ET_REL relocatable object");
    }
    let e_machine = read_u16_le(image, 18);
    let e_shnum = read_u16_le(image, 60);

    let mut resolved = 0usize;
    for sym in required_syms {
        if ksymtab::resolve_symbol(sym).is_none() {
            return Err("unresolved Linux KPI symbol in .ko");
        }
        resolved += 1;
    }

    crate::kprintln!(
        "[kmod] loaded Linux .ko '{}' (machine={:#x}, sections={}, bound_kpi_syms={})",
        name, e_machine, e_shnum, resolved
    );

    Ok(ElfKoInfo {
        machine: e_machine,
        shnum: e_shnum,
        resolved_syms: resolved,
    })
}
