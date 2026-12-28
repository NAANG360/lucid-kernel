//! # Display, Linear Framebuffer HAL & Graphical Console (`gfx`)
//!
//! Hardware-independent linear framebuffer abstraction designed to sit beneath
//! Lucid-OS's future window compositor, plus an early 8x8 bitmap font console
//! with a dark-violet header bar.
//!
//! ## Backends
//! - **AArch64 (QEMU)**: Auto-probed via [`ramfb::try_init`] (`-device ramfb`)
//! - **x86_64**: Populated from Limine GOP (`FramebufferResponse`)
//! - **Mobile / SDM660**: Populated from DTB `simple-framebuffer`
//! - **Headless Serial Boot**: Falls back to a virtual descriptor (`base_addr = 0`).

pub mod font;
pub mod ramfb;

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

// Lucid dark-violet palette (0x00RRGGBB)
const COLOR_BG: u32 = 0x000B_0A12;
const COLOR_HEADER_BG: u32 = 0x0016_1226;
const COLOR_VIOLET_ACCENT: u32 = 0x007C_3AED;
const COLOR_TEXT: u32 = 0x00E2_E8F0;
const COLOR_TITLE: u32 = 0x00C4_B5FD;

const HEADER_HEIGHT: u32 = 34;
const MARGIN_X: u32 = 12;
const CELL_W: u32 = 8;
const CELL_H: u32 = 10;

struct FbConsoleState {
    col: u32,
    row: u32,
}

static ACTIVE_FB: SpinLock<Option<FramebufferInfo>> = SpinLock::new(None);
static FB_CON: SpinLock<FbConsoleState> = SpinLock::new(FbConsoleState { col: 0, row: 0 });

/// Probe live display hardware (`qemu-ramfb`) and fall back to a headless virtual
/// descriptor if no display device is attached.
pub fn init() {
    if let Some(fb) = ramfb::try_init() {
        register(fb);
        clear_and_draw_chrome();
    } else {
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
}

/// Register or replace the active system framebuffer.
pub fn register(info: FramebufferInfo) {
    *ACTIVE_FB.lock() = Some(info);
}

/// Query the active framebuffer descriptor.
pub fn info() -> Option<FramebufferInfo> {
    *ACTIVE_FB.lock()
}

/// Write a single 32-bit XRGB/ARGB pixel at `(x, y)` if a live framebuffer is mapped.
#[inline]
pub fn put_pixel(x: u32, y: u32, argb: u32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 || x >= fb.width || y >= fb.height {
        return;
    }
    let offset = (y as usize) * (fb.pitch as usize) + (x as usize) * 4;
    // SAFETY: Caller registered a valid framebuffer of at least `height * pitch` bytes.
    unsafe {
        core::ptr::write_volatile((fb.base_addr + offset) as *mut u32, argb);
    }
}

/// Fill an axis-aligned rectangle with a solid 32-bit color.
pub fn fill_rect(x: u32, y: u32, w: u32, h: u32, argb: u32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let max_x = (x.saturating_add(w)).min(fb.width);
    let max_y = (y.saturating_add(h)).min(fb.height);
    for row in y..max_y {
        let row_ptr = (fb.base_addr + (row as usize) * (fb.pitch as usize)) as *mut u32;
        for col in x..max_x {
            unsafe {
                core::ptr::write_volatile(row_ptr.add(col as usize), argb);
            }
        }
    }
}

/// Draw a single 8x8 ASCII glyph at pixel coordinates `(px, py)`.
pub fn draw_char(px: u32, py: u32, ch: u8, fg: u32, bg: u32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 || px + 8 > fb.width || py + 8 > fb.height {
        return;
    }
    let bitmap = font::glyph(ch);
    for (dy, bits) in bitmap.iter().enumerate() {
        let row_ptr = (fb.base_addr + ((py + dy as u32) as usize) * (fb.pitch as usize)) as *mut u32;
        for dx in 0..8u32 {
            let on = (bits & (0x80 >> dx)) != 0;
            let color = if on { fg } else { bg };
            unsafe {
                core::ptr::write_volatile(row_ptr.add((px + dx) as usize), color);
            }
        }
    }
}

/// Draw a string directly at pixel coordinates `(px, py)`.
pub fn draw_str(mut px: u32, py: u32, s: &str, fg: u32, bg: u32) {
    for b in s.bytes() {
        draw_char(px, py, b, fg, bg);
        px += CELL_W;
    }
}

/// Clear the framebuffer and draw the dark-violet Lucid OS top status bar.
pub fn clear_and_draw_chrome() {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    fill_rect(0, 0, fb.width, fb.height, COLOR_BG);
    fill_rect(0, 0, fb.width, HEADER_HEIGHT - 2, COLOR_HEADER_BG);
    fill_rect(0, HEADER_HEIGHT - 2, fb.width, 2, COLOR_VIOLET_ACCENT);
    draw_str(
        MARGIN_X,
        12,
        "LUCID KERNEL v0.5.1  |  GUMBALL PID 1  |  DARWIN + LINUX HYBRID  |  NAANG360",
        COLOR_TITLE,
        COLOR_HEADER_BG,
    );
    let mut con = FB_CON.lock();
    con.col = 0;
    con.row = 0;
}

/// Mirror a single character from the serial console onto the graphical framebuffer.
pub fn console_putc(ch: u8) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let max_cols = (fb.width.saturating_sub(MARGIN_X * 2)) / CELL_W;
    let max_rows = (fb.height.saturating_sub(HEADER_HEIGHT + 16)) / CELL_H;
    if max_cols == 0 || max_rows == 0 {
        return;
    }

    let mut con = FB_CON.lock();
    match ch {
        b'\r' => {}
        b'\n' => {
            con.col = 0;
            con.row += 1;
            if con.row >= max_rows {
                drop(con);
                clear_and_draw_chrome();
            }
        }
        0x08 => {
            if con.col > 0 {
                con.col -= 1;
                let px = MARGIN_X + con.col * CELL_W;
                let py = HEADER_HEIGHT + 8 + con.row * CELL_H;
                draw_char(px, py, b' ', COLOR_TEXT, COLOR_BG);
            }
        }
        0x20..=0x7e => {
            let px = MARGIN_X + con.col * CELL_W;
            let py = HEADER_HEIGHT + 8 + con.row * CELL_H;
            draw_char(px, py, ch, COLOR_TEXT, COLOR_BG);
            con.col += 1;
            if con.col >= max_cols {
                con.col = 0;
                con.row += 1;
                if con.row >= max_rows {
                    drop(con);
                    clear_and_draw_chrome();
                }
            }
        }
        _ => {}
    }
}
