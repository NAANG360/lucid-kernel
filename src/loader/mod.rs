use crate::abi::Personality;

/// 64-bit little-endian Mach-O magic (`MH_MAGIC_64`).
pub const MH_MAGIC_64: u32 = 0xfeed_facf;
/// Universal / Fat Mach-O magic (`FAT_MAGIC`).
pub const FAT_MAGIC: u32 = 0xcafe_babe;
/// Standard ELF magic (`\x7fELF`).
pub const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];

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

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LoadCommand {
    pub cmd: u32,
    pub cmdsize: u32,
}

pub const LC_SEGMENT_64: u32 = 0x19;
pub const LC_LOAD_DYLINKER: u32 = 0x0e;
pub const LC_MAIN: u32 = 0x8000_0028;

/// Inspect raw binary header bytes and select the process Execution Personality.
pub fn detect_personality(image: &[u8]) -> Option<Personality> {
    if image.len() < 4 {
        return None;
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
