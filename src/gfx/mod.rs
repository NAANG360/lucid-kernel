//! # Display & Linear Framebuffer HAL (`gfx`)
//!
//! Hardware-independent linear framebuffer abstraction designed to sit beneath
//! Lucid-OS's future window compositor and boot splash.
//!
//! ## Backends
//! - **x86_64**: Populated from Limine GOP (`FramebufferResponse`)
//! - **AArch64 (QEMU)**: Populated from `ramfb` / VirtIO-GPU
//! - **AArch64 (Mobile / SDM660)**: Populated from DTB `simple-framebuffer`
//! - **Headless Serial Boot**: Registers a virtual descriptor (`base_addr = 0`)
//!   so compositor plumbing can query display geometry safely before GPU attach.

use crate::kernel::sync::SpinLock;

/// Supported 32-bit linear pixel formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Argb8888,
    Bgra8888,
}

/// Linear framebuffer geometry and memory backing descriptor.
#[derive(Debug, Clone, Copy)]
pub struct FramebufferInfo {
    /// Physical/virtual base address of pixel memory (`0` if headless/virtual).
    pub base_addr: usize,
    pub width: u32,
    pub height: u32,
    /// Bytes per scanline (stride).
    pub pitch: u32,
    pub bpp: u8,
    pub format: PixelFormat,
    pub driver_name: &'static str,
}

static ACTIVE_FB: SpinLock<Option<FramebufferInfo>> = SpinLock::new(None);

/// Initialize the display subsystem with a default headless virtual descriptor
/// until a real hardware framebuffer (GOP / SimpleFB / VirtIO-GPU) attaches.
pub fn init_headless() {
    register(FramebufferInfo {
        base_addr: 0,
        width: 1280,
        height: 720,
        pitch: 1280 * 4,
        bpp: 32,
        format: PixelFormat::Argb8888,
        driver_name: "headless-virtual",
    });
}

/// Register or replace the active system framebuffer.
pub fn register(info: FramebufferInfo) {
    *ACTIVE_FB.lock() = Some(info);
}

/// Query the active framebuffer descriptor.
pub fn info() -> Option<FramebufferInfo> {
    *ACTIVE_FB.lock()
}

/// Write a single 32-bit ARGB pixel at `(x, y)` if a live MMIO framebuffer is mapped.
pub fn put_pixel(x: u32, y: u32, argb: u32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 || x >= fb.width || y >= fb.height {
        return;
    }
    let offset = (y as usize) * (fb.pitch as usize) + (x as usize) * 4;
    // SAFETY: Caller registered a valid MMIO framebuffer of at least `height * pitch` bytes.
    unsafe {
        core::ptr::write_volatile((fb.base_addr + offset) as *mut u32, argb);
    }
}

/// Fill an axis-aligned rectangle with a solid 32-bit ARGB color.
pub fn fill_rect(x: u32, y: u32, w: u32, h: u32, argb: u32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let max_x = (x.saturating_add(w)).min(fb.width);
    let max_y = (y.saturating_add(h)).min(fb.height);
    for row in y..max_y {
        for col in x..max_x {
            put_pixel(col, row, argb);
        }
    }
}
