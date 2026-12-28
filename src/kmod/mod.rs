pub mod elf_ko;
pub mod ksymtab;
pub mod macho_kext;

use crate::kernel::sync::SpinLock;
use crate::loader::MH_MAGIC_64;

pub const MAX_MODULES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleFormat {
    LinuxKo,
    DarwinKext,
}

#[derive(Debug, Clone, Copy)]
pub struct LoadedModule {
    pub active: bool,
    pub name: &'static str,
    pub format: ModuleFormat,
    pub bound_syms: usize,
}

impl LoadedModule {
    const fn empty() -> Self {
        Self {
            active: false,
            name: "",
            format: ModuleFormat::LinuxKo,
            bound_syms: 0,
        }
    }
}

static MODULE_REGISTRY: SpinLock<[LoadedModule; MAX_MODULES]> =
    SpinLock::new([LoadedModule::empty(); MAX_MODULES]);

fn register_module(name: &'static str, format: ModuleFormat, bound_syms: usize) {
    let mut reg = MODULE_REGISTRY.lock();
    for slot in reg.iter_mut() {
        if !slot.active {
            *slot = LoadedModule {
                active: true,
                name,
                format,
                bound_syms,
            };
            break;
        }
    }
}

pub fn snapshot_modules() -> [LoadedModule; MAX_MODULES] {
    *MODULE_REGISTRY.lock()
}

/// Auto-detect `.ko` (ELF64) vs `.kext` (Mach-O64) and bind it against Lucid's unified KSYMTAB.
pub fn load_module(
    name: &'static str,
    image: &[u8],
    required_syms: &[&str],
) -> Result<ModuleFormat, &'static str> {
    if image.len() < 4 {
        return Err("module image too small");
    }
    if image[0..4] == elf_ko::ELF_MAGIC {
        let info = elf_ko::load_ko(name, image, required_syms)?;
        register_module(name, ModuleFormat::LinuxKo, info.resolved_syms);
        return Ok(ModuleFormat::LinuxKo);
    }
    let magic_le = u32::from_le_bytes([image[0], image[1], image[2], image[3]]);
    if magic_le == MH_MAGIC_64 {
        let info = macho_kext::load_kext(name, image, required_syms)?;
        register_module(name, ModuleFormat::DarwinKext, info.resolved_syms);
        return Ok(ModuleFormat::DarwinKext);
    }
    Err("unknown kernel module format (expected .ko ELF64 or .kext Mach-O64)")
}
