//! # Native Lucid Kernel Extension Loader (`.lkx`)
//!
//! Parses and binds Lucid's native `.lkx` binary container format.
//!
//! ## `.lkx` Header Layout (24 bytes, little-endian)
//! - `[0..4]`   : Magic bytes `"LKX0"` (`[0x4C, 0x4B, 0x58, 0x30]`)
//! - `[4..6]`   : ABI version (`1`)
//! - `[6..8]`   : Target arch (`1` = AArch64, `2` = x86_64)
//! - `[8..12]`  : Flags
//! - `[12..16]` : Code section size in bytes
//! - `[16..24]` : Entry offset

use super::ksymtab;

/// Native `.lkx` container magic (`"LKX0"`).
pub const LKX_MAGIC: [u8; 4] = *b"LKX0";

#[derive(Debug, Clone, Copy)]
pub struct LkxInfo {
    pub abi_version: u16,
    pub arch: u16,
    pub resolved_syms: usize,
}

fn read_u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

/// Validate a native `.lkx` kernel extension header and bind its native Lucid KPI imports.
pub fn load_lkx(name: &str, image: &[u8], required_syms: &[&str]) -> Result<LkxInfo, &'static str> {
    if image.len() < 24 || image[0..4] != LKX_MAGIC {
        return Err("invalid LKX0 magic for .lkx");
    }
    let abi_version = read_u16_le(image, 4);
    let arch = read_u16_le(image, 6);

    let mut resolved = 0usize;
    for sym in required_syms {
        if ksymtab::resolve_symbol(sym).is_none() {
            return Err("unresolved native Lucid KPI symbol in .lkx");
        }
        resolved += 1;
    }

    crate::kprintln!(
        "[kmod] loaded native .lkx '{}' (abi=v{}, arch={}, bound_syms={})",
        name, abi_version, arch, resolved
    );

    Ok(LkxInfo {
        abi_version,
        arch,
        resolved_syms: resolved,
    })
}
