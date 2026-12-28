//! # Userspace Binary & Dynamic Library Loader (`loader`)
//!
//! Classifies native Lucid executables (`.lbin`) and shared libraries (`.llib`),
//! as well as compatibility ELF64 (`.so`) and Mach-O 64-bit (`.dylib`) binaries.

use crate::abi::Personality;

/// Native Lucid executable magic (`"LBIN"`).
pub const LBIN_MAGIC: [u8; 4] = *b"LBIN";
/// Native Lucid shared library magic (`"LLIB"`).
pub const LLIB_MAGIC: [u8; 4] = *b"LLIB";

/// 64-bit little-endian Mach-O magic (`MH_MAGIC_64`).
pub const MH_MAGIC_64: u32 = 0xfeed_facf;
/// Universal / Fat Mach-O magic (`FAT_MAGIC`).
pub const FAT_MAGIC: u32 = 0xcafe_babe;
/// Standard ELF magic (`\x7fELF`).
pub const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];

// Mach-O file types
pub const MH_OBJECT: u32 = 0x1;
pub const MH_EXECUTE: u32 = 0x2;
pub const MH_DYLIB: u32 = 0x6;
pub const MH_KEXT_BUNDLE: u32 = 0xb;

// Mach-O load commands
pub const LC_SEGMENT_64: u32 = 0x19;
pub const LC_SYMTAB: u32 = 0x02;
pub const LC_LOAD_DYLINKER: u32 = 0x0e;
pub const LC_MAIN: u32 = 0x8000_0028;

// ELF64 file & program header types
pub const ET_EXEC: u16 = 2;
pub const ET_DYN: u16 = 3;
pub const PT_LOAD: u32 = 1;
pub const PT_DYNAMIC: u32 = 2;
pub const PT_INTERP: u32 = 3;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MachHeader64 {
    pub magic: u32,
    pub cputype: u32,
    pub cpusubtype: u32,
    pub filetype: u32,
    pub ncmds: u32,
    pub sizeofcmds: u32,
    pub flags: u32,
    pub reserved: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserspaceKind {
    LucidExecutable,     // .lbin
    LucidSharedLibrary,  // .llib
    LinuxExecutable,
    LinuxSharedObject,   // .so (ET_DYN)
    DarwinExecutable,
    DarwinDylib,         // .dylib (MH_DYLIB)
}

/// Inspect raw binary header bytes and select the process Execution Personality.
pub fn detect_personality(image: &[u8]) -> Option<Personality> {
    if image.len() < 4 {
        return None;
    }
    if image[0..4] == LBIN_MAGIC || image[0..4] == LLIB_MAGIC {
        return Some(Personality::Lucid);
    }
    if image[0..4] == ELF_MAGIC {
        return Some(Personality::Linux);
    }
    let magic_le = u32::from_le_bytes([image[0], image[1], image[2], image[3]]);
    let magic_be = u32::from_be_bytes([image[0], image[1], image[2], image[3]]);
    if magic_le == MH_MAGIC_64 || magic_be == FAT_MAGIC {
        return Some(Personality::Darwin);
    }
    None
}

/// Classify a userspace binary (`.lbin`, `.llib`, `.so`, `.dylib`, or executables).
pub fn classify_userspace(image: &[u8]) -> Option<UserspaceKind> {
    if image.len() >= 4 {
        if image[0..4] == LBIN_MAGIC {
            return Some(UserspaceKind::LucidExecutable);
        }
        if image[0..4] == LLIB_MAGIC {
            return Some(UserspaceKind::LucidSharedLibrary);
        }
    }
    if image.len() >= 20 && image[0..4] == ELF_MAGIC {
        let e_type = u16::from_le_bytes([image[16], image[17]]);
        return match e_type {
            ET_EXEC => Some(UserspaceKind::LinuxExecutable),
            ET_DYN => Some(UserspaceKind::LinuxSharedObject),
            _ => None,
        };
    }
    if let Some(hdr) = parse_macho64(image) {
        return match hdr.filetype {
            MH_EXECUTE => Some(UserspaceKind::DarwinExecutable),
            MH_DYLIB => Some(UserspaceKind::DarwinDylib),
            _ => None,
        };
    }
    None
}

/// Parse a 64-bit Mach-O header safely without unaligned reads.
pub fn parse_macho64(image: &[u8]) -> Option<MachHeader64> {
    if image.len() < core::mem::size_of::<MachHeader64>() {
        return None;
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([image[off], image[off + 1], image[off + 2], image[off + 3]])
    };
    let magic = read_u32(0);
    if magic != MH_MAGIC_64 {
        return None;
    }
    Some(MachHeader64 {
        magic,
        cputype: read_u32(4),
        cpusubtype: read_u32(8),
        filetype: read_u32(12),
        ncmds: read_u32(16),
        sizeofcmds: read_u32(20),
        flags: read_u32(24),
        reserved: read_u32(28),
    })
}
