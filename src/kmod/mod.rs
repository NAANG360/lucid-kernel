//! # Universal Kernel Module Loader (`kmod`)
//!
//! Loads native Lucid Kernel Extensions (`.lkx`) as first-class drivers, and
//! optionally loads compatibility drivers (`.ko` and `.kext`) when needed.

pub mod elf_ko;
pub mod ksymtab;
pub mod lucid_lkx;
pub mod macho_kext;

use crate::kernel::sync::SpinLock;
use crate::loader::MH_MAGIC_64;

/// Maximum number of concurrently tracked kernel modules.
pub const MAX_MODULES: usize = 16;

/// Binary container format of a loaded kernel driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleFormat {
    /// Native Lucid Kernel Extension (`.lkx`).
    LucidLkx,
    /// Linux ELF64 compatibility module (`.ko`).
    LinuxKo,
    /// Darwin Mach-O 64-bit compatibility extension (`.kext`).
    DarwinKext,
}

/// Metadata entry stored in the global module registry for `gsh kmod`.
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
            format: ModuleFormat::LucidLkx,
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

/// Return a lock-free copy of the loaded module table for diagnostics.
pub fn snapshot_modules() -> [LoadedModule; MAX_MODULES] {
    *MODULE_REGISTRY.lock()
}

/// Inspect `image`, auto-detect `.lkx` (native) or `.ko`/`.kext` (compat), and bind KPI symbols.
pub fn load_module(
    name: &'static str,
    image: &[u8],
    required_syms: &[&str],
) -> Result<ModuleFormat, &'static str> {
    if image.len() < 4 {
        return Err("module image too small");
    }
    if image[0..4] == lucid_lkx::LKX_MAGIC {
        let info = lucid_lkx::load_lkx(name, image, required_syms)?;
        register_module(name, ModuleFormat::LucidLkx, info.resolved_syms);
        return Ok(ModuleFormat::LucidLkx);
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
    Err("unknown kernel module format (expected .lkx, .ko, or .kext)")
}
