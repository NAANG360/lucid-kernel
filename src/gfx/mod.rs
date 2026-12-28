//! # Display, Linear Framebuffer HAL & HD Truecolor Console (`gfx`)
//!
//! Hardware-independent linear framebuffer abstraction and crisp 8x16 HD console
//! with zero-allocation ANSI 24-bit SGR (`\x1b[38;2;R;G;Bm`) parsing so both
//! serial terminals and the 1280x720 framebuffer render identical truecolor output.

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

// Workstation Charcoal palette (see DESIGN.md)
const COLOR_BG: u32 = 0x0014_1517;
const COLOR_SURFACE: u32 = 0x001B_1D20;
const COLOR_HAIRLINE: u32 = 0x002B_2E33;
const COLOR_INK: u32 = 0x00E6_E6E2;
const COLOR_MUTED: u32 = 0x008B_9098;
const COLOR_PASS: u32 = 0x0068_B97A;
const COLOR_INFO: u32 = 0x006A_A1D6;
const COLOR_PROMPT: u32 = 0x00D8_A24A;

const HEADER_HEIGHT: u32 = 40;
const MARGIN_X: u32 = 24;
const MARGIN_Y: u32 = 16;
const CELL_W: u32 = 9;   // 8px glyph + 1px horizontal tracking
const CELL_H: u32 = 20;  // 16px glyph + 4px line leading

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnsiState {
    Normal,
    Esc,
    Csi,
}

struct FbConsoleState {
    col: u32,
    row: u32,
    line_fg: u32,
    ansi_fg: Option<u32>,
    ansi_state: AnsiState,
    csi_buf: [u8; 32],
    csi_len: usize,
    line_prefix: [u8; 8],
    prefix_len: usize,
}

impl FbConsoleState {
    const fn new() -> Self {
        Self {
            col: 0,
            row: 0,
            line_fg: COLOR_INK,
            ansi_fg: None,
            ansi_state: AnsiState::Normal,
            csi_buf: [0; 32],
            csi_len: 0,
            line_prefix: [0; 8],
            prefix_len: 0,
        }
    }

    /// Apply a completed CSI SGR sequence (`params` ending in `'m'`).
    /// Supports `0` (reset) and `38;2;R;G;B` (24-bit foreground color).
    fn apply_sgr(&mut self) {
        let mut nums = [0u32; 6];
        let mut count = 0usize;
        let mut cur = 0u32;
        let mut has_digit = false;

        for i in 0..self.csi_len {
            let b = self.csi_buf[i];
            if b.is_ascii_digit() {
                cur = cur.saturating_mul(10).saturating_add((b - b'0') as u32);
                has_digit = true;
            } else if b == b';' {
                if count < nums.len() {
                    nums[count] = cur;
                    count += 1;
                }
                cur = 0;
                has_digit = false;
            }
        }
        if has_digit && count < nums.len() {
            nums[count] = cur;
            count += 1;
        }

        if count == 0 || nums[0] == 0 {
            self.ansi_fg = None;
        } else if count >= 5 && nums[0] == 38 && nums[1] == 2 {
            let r = nums[2].min(255);
            let g = nums[3].min(255);
            let b = nums[4].min(255);
            self.ansi_fg = Some((r << 16) | (g << 8) | b);
        }
    }
}

static ACTIVE_FB: SpinLock<Option<FramebufferInfo>> = SpinLock::new(None);
static FB_CON: SpinLock<FbConsoleState> = SpinLock::new(FbConsoleState::new());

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

/// Draw a single 8x16 ASCII glyph at pixel coordinates `(px, py)`.
pub fn draw_char(px: u32, py: u32, ch: u8, fg: u32, bg: u32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 || px + 8 > fb.width || py + 16 > fb.height {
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

/// Clear the framebuffer and draw a restrained workstation status strip.
pub fn clear_and_draw_chrome() {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    fill_rect(0, 0, fb.width, fb.height, COLOR_BG);
    fill_rect(0, 0, fb.width, HEADER_HEIGHT - 1, COLOR_SURFACE);
    fill_rect(0, HEADER_HEIGHT - 1, fb.width, 1, COLOR_HAIRLINE);

    draw_str(MARGIN_X, 12, "Lucid 0.7.0", COLOR_INK, COLOR_SURFACE);
    draw_str(MARGIN_X + 12 * CELL_W, 12, "Gumball Console", COLOR_MUTED, COLOR_SURFACE);

    let right_label = "1280x720  tty0";
    let right_x = fb.width.saturating_sub(MARGIN_X + (right_label.len() as u32) * CELL_W);
    draw_str(right_x, 12, right_label, COLOR_MUTED, COLOR_SURFACE);

    let mut con = FB_CON.lock();
    con.col = 0;
    con.row = 0;
    con.line_fg = COLOR_INK;
    con.ansi_fg = None;
    con.ansi_state = AnsiState::Normal;
    con.csi_len = 0;
    con.prefix_len = 0;
}

/// Scroll the framebuffer console region up by one text row (in-place blit).
fn scroll_up_one_row(fb: &FramebufferInfo) {
    let top_y = (HEADER_HEIGHT + MARGIN_Y) as usize;
    let bot_y = (fb.height.saturating_sub(MARGIN_Y)) as usize;
    let shift = CELL_H as usize;
    if bot_y <= top_y + shift {
        return;
    }
    let stride_u32 = (fb.pitch as usize) / 4;
    let base = fb.base_addr as *mut u32;

    unsafe {
        for y in top_y..(bot_y - shift) {
            let dst = base.add(y * stride_u32);
            let src = base.add((y + shift) * stride_u32);
            core::ptr::copy(src, dst, fb.width as usize);
        }
    }
    fill_rect(0, (bot_y - shift) as u32, fb.width, shift as u32, COLOR_BG);
}

/// Mirror a character from the serial console onto the HD graphical framebuffer
/// with 24-bit ANSI SGR support and semantic tag coloring.
pub fn console_putc(ch: u8) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let max_cols = (fb.width.saturating_sub(MARGIN_X * 2)) / CELL_W;
    let max_rows = (fb.height.saturating_sub(HEADER_HEIGHT + MARGIN_Y * 2)) / CELL_H;
    if max_cols == 0 || max_rows == 0 {
        return;
    }

    let mut con = FB_CON.lock();

    // Handle ANSI escape sequences cleanly
    match con.ansi_state {
        AnsiState::Esc => {
            if ch == b'[' {
                con.ansi_state = AnsiState::Csi;
                con.csi_len = 0;
            } else {
                con.ansi_state = AnsiState::Normal;
            }
            return;
        }
        AnsiState::Csi => {
            if (0x40..=0x7e).contains(&ch) {
                if ch == b'm' {
                    con.apply_sgr();
                }
                con.ansi_state = AnsiState::Normal;
                con.csi_len = 0;
            } else if con.csi_len < con.csi_buf.len() {
                let idx = con.csi_len;
                con.csi_buf[idx] = ch;
                con.csi_len += 1;
            }
            return;
        }
        AnsiState::Normal => {
            if ch == 0x1b {
                con.ansi_state = AnsiState::Esc;
                return;
            }
        }
    }

    match ch {
        b'\r' => {}
        b'\n' => {
            con.col = 0;
            con.row += 1;
            con.line_fg = COLOR_INK;
            con.prefix_len = 0;
            if con.row >= max_rows {
                con.row = max_rows - 1;
                scroll_up_one_row(&fb);
            }
        }
        0x08 => {
            if con.col > 0 {
                con.col -= 1;
                let px = MARGIN_X + con.col * CELL_W;
                let py = HEADER_HEIGHT + MARGIN_Y + con.row * CELL_H;
                draw_char(px, py, b' ', COLOR_INK, COLOR_BG);
            }
        }
        0x20..=0x7e => {
            if con.ansi_fg.is_none() && con.prefix_len < 8 {
                let idx = con.prefix_len;
                con.line_prefix[idx] = ch;
                con.prefix_len += 1;

                if con.prefix_len == 6 && &con.line_prefix[..6] == b"[PASS]" {
                    con.line_fg = COLOR_PASS;
                    let py = HEADER_HEIGHT + MARGIN_Y + con.row * CELL_H;
                    draw_str(MARGIN_X, py, "[PASS]", COLOR_PASS, COLOR_BG);
                    con.col = 6;
                    return;
                } else if con.prefix_len == 8 && &con.line_prefix[..8] == b"gumball#" {
                    con.line_fg = COLOR_INK;
                    let py = HEADER_HEIGHT + MARGIN_Y + con.row * CELL_H;
                    draw_str(MARGIN_X, py, "gumball#", COLOR_PROMPT, COLOR_BG);
                    con.col = 8;
                    return;
                } else if con.prefix_len == 6
                    && (&con.line_prefix[..6] == b"[boot]"
                        || &con.line_prefix[..6] == b"[kmod]"
                        || &con.line_prefix[..6] == b"[drv ]")
                {
                    let py = HEADER_HEIGHT + MARGIN_Y + con.row * CELL_H;
                    let tag = core::str::from_utf8(&con.line_prefix[..6]).unwrap_or("");
                    draw_str(MARGIN_X, py, tag, COLOR_INFO, COLOR_BG);
                    con.col = 6;
                    return;
                }
            }

            let fg = if let Some(c) = con.ansi_fg {
                c
            } else if con.line_fg == COLOR_PASS && con.col >= 6 {
                COLOR_INK
            } else {
                con.line_fg
            };
            let px = MARGIN_X + con.col * CELL_W;
            let py = HEADER_HEIGHT + MARGIN_Y + con.row * CELL_H;
            draw_char(px, py, ch, fg, COLOR_BG);
            con.col += 1;
            if con.col >= max_cols {
                con.col = 0;
                con.row += 1;
                con.line_fg = COLOR_INK;
                con.prefix_len = 0;
                if con.row >= max_rows {
                    con.row = max_rows - 1;
                    scroll_up_one_row(&fb);
                }
            }
        }
        _ => {}
    }
}
