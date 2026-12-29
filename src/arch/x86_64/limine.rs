//! # Limine Boot Protocol Interface (`arch::x86_64::limine`)
//!
//! Zero-dependency `#[repr(C)]` Limine v8+ requests for higher-half x86_64 UEFI
//! and Legacy BIOS booting (QEMU x86_64 and real PCs like HP 15-bw094au).

use core::ptr;

#[repr(C)]
pub struct BaseRevision {
    id: [u64; 2],
    pub revision: u64,
}

#[repr(C)]
pub struct HhdmResponse {
    pub revision: u64,
    pub offset: u64,
}

#[repr(C)]
pub struct HhdmRequest {
    id: [u64; 4],
    revision: u64,
    pub response: *const HhdmResponse,
}

unsafe impl Sync for HhdmRequest {}

#[repr(C)]
pub struct LimineFramebuffer {
    pub address: *mut u8,
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub bpp: u16,
    pub memory_model: u8,
    pub red_mask_size: u8,
    pub red_mask_shift: u8,
    pub green_mask_size: u8,
    pub green_mask_shift: u8,
    pub blue_mask_size: u8,
    pub blue_mask_shift: u8,
}

#[repr(C)]
pub struct FramebufferResponse {
    pub revision: u64,
    pub framebuffer_count: u64,
    pub framebuffers: *const *const LimineFramebuffer,
}

#[repr(C)]
pub struct FramebufferRequest {
    id: [u64; 4],
    revision: u64,
    pub response: *const FramebufferResponse,
}

unsafe impl Sync for FramebufferRequest {}

#[used]
#[link_section = ".requests_start_marker"]
static REQUESTS_START_MARKER: [u64; 4] = [
    0xf6b8f4b39de7d1ae,
    0xfab91a6940fcb9cf,
    0x785c6ed015d3e316,
    0x181e920a7852b9d9,
];

#[used]
#[link_section = ".requests"]
static mut BASE_REVISION: BaseRevision = BaseRevision {
    id: [0xf9562b2d5c95a6c8, 0x6a7b384944536bdc],
    revision: 2,
};

#[used]
#[link_section = ".requests"]
static mut HHDM_REQUEST: HhdmRequest = HhdmRequest {
    id: [
        0xc7b1dd30df4c8b88,
        0x0a82e883a194f07b,
        0x48dcf1cb8ad2b852,
        0x63984e959a98244b,
    ],
    revision: 0,
    response: ptr::null(),
};

#[used]
#[link_section = ".requests"]
static mut FRAMEBUFFER_REQUEST: FramebufferRequest = FramebufferRequest {
    id: [
        0xc7b1dd30df4c8b88,
        0x0a82e883a194f07b,
        0x9d5827dcd881dd75,
        0xa3148604f6fab11b,
    ],
    revision: 0,
    response: ptr::null(),
};

#[used]
#[link_section = ".requests_end_marker"]
static REQUESTS_END_MARKER: [u64; 2] = [0xadc0e0531bb10d03, 0x9572709f31764c62];

/// Return the Limine Higher-Half Direct Map (HHDM) offset, if provided.
pub fn hhdm_offset() -> u64 {
    unsafe {
        let resp = ptr::read_volatile(&HHDM_REQUEST.response);
        if resp.is_null() {
            0
        } else {
            (*resp).offset
        }
    }
}

/// Probe the primary UEFI GOP / VBE linear framebuffer handed off by Limine.
pub fn framebuffer() -> Option<crate::gfx::FramebufferInfo> {
    unsafe {
        let resp = ptr::read_volatile(&FRAMEBUFFER_REQUEST.response);
        if resp.is_null() || (*resp).framebuffer_count == 0 || (*resp).framebuffers.is_null() {
            return None;
        }
        let fb_ptr = *(*resp).framebuffers;
        if fb_ptr.is_null() {
            return None;
        }
        let fb = &*fb_ptr;
        if fb.address.is_null() || fb.width == 0 || fb.height == 0 || fb.bpp < 24 {
            return None;
        }
        let format = if fb.blue_mask_shift == 0 {
            crate::gfx::PixelFormat::Argb8888
        } else {
            crate::gfx::PixelFormat::Bgra8888
        };
        Some(crate::gfx::FramebufferInfo {
            base_addr: fb.address as usize,
            width: fb.width as u32,
            height: fb.height as u32,
            pitch: fb.pitch as u32,
            bpp: fb.bpp as u8,
            format,
            driver_name: "limine-uefi-gop",
        })
    }
}
