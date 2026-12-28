pub mod elf_ko;
pub mod ksymtab;
pub mod macho_kext;

use crate::loader::MH_MAGIC_64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleFormat {
    LinuxKo,
    DarwinKext,
}

/// Auto-detect `.ko` (ELF64) vs `.kext` (Mach-O64) and bind it against Lucid's unified KSYMTAB.
pub fn load_module(name: &str, image: &[u8], required_syms: &[&str]) -> Result<ModuleFormat, &'static str> {
    if image.len() < 4 {
        return Err("module image too small");
    }
    if image[0..4] == elf_ko::ELF_MAGIC {
        elf_ko::load_ko(name, image, required_syms)?;
        return Ok(ModuleFormat::LinuxKo);
    }
    let magic_le = u32::from_le_bytes([image[0], image[1], image[2], image[3]]);
    if magic_le == MH_MAGIC_64 {
        macho_kext::load_kext(name, image, required_syms)?;
        return Ok(ModuleFormat::DarwinKext);
    }
    Err("unknown kernel module format (expected .ko ELF64 or .kext Mach-O64)")
}
