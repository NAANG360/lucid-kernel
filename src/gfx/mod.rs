//! # Display, Linear Framebuffer HAL & Raw Hardware Console (`gfx`)

pub mod compositor;
pub mod desktop_state;
pub mod font;
pub mod icons;
pub mod moon_sprite;
pub mod ramfb;
pub mod ui_font;
pub mod wallpapers;

use crate::kernel::sync::SpinLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Argb8888,
    Bgra8888,
}

#[derive(Debug, Clone, Copy)]
pub struct FramebufferInfo {
    pub base_addr: usize,
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub bpp: u8,
    pub format: PixelFormat,
    pub driver_name: &'static str,
}

const COLOR_BG: u32 = 0x0000_0000;
const COLOR_INK: u32 = 0x00CC_CCCC;
const COLOR_BRIGHT: u32 = 0x00E6_E6E2;
const COLOR_PASS: u32 = 0x006A_B882;
const COLOR_INFO: u32 = 0x008B_5CF6;

const MARGIN_X: u32 = 8;
const MARGIN_Y: u32 = 8;
const CELL_W: u32 = 8;
const CELL_H: u32 = 16;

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
    ansi_bg: Option<u32>,
    ansi_state: AnsiState,
    csi_buf: [u8; 48],
    csi_len: usize,
    line_prefix: [u8; 8],
    prefix_len: usize,
    cursor_drawn: bool,
    compositor_active: bool,
}

impl FbConsoleState {
    const fn new() -> Self {
        Self {
            col: 0,
            row: 0,
            line_fg: COLOR_INK,
            ansi_fg: None,
            ansi_bg: None,
            ansi_state: AnsiState::Normal,
            csi_buf: [0; 48],
            csi_len: 0,
            line_prefix: [0; 8],
            prefix_len: 0,
            cursor_drawn: false,
            compositor_active: false,
        }
    }

    fn apply_sgr(&mut self) {
        let mut nums = [0u32; 12];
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

        if count == 0 {
            self.ansi_fg = None;
            self.ansi_bg = None;
            return;
        }

        let mut i = 0usize;
        while i < count {
            match nums[i] {
                0 => {
                    self.ansi_fg = None;
                    self.ansi_bg = None;
                    i += 1;
                }
                1 => {
                    self.ansi_fg = Some(COLOR_BRIGHT);
                    i += 1;
                }
                38 if i + 4 < count && nums[i + 1] == 2 => {
                    let r = nums[i + 2].min(255);
                    let g = nums[i + 3].min(255);
                    let b = nums[i + 4].min(255);
                    self.ansi_fg = Some((r << 16) | (g << 8) | b);
                    i += 5;
                }
                48 if i + 4 < count && nums[i + 1] == 2 => {
                    let r = nums[i + 2].min(255);
                    let g = nums[i + 3].min(255);
                    let b = nums[i + 4].min(255);
                    self.ansi_bg = Some((r << 16) | (g << 8) | b);
                    i += 5;
                }
                _ => i += 1,
            }
        }
    }
}

static ACTIVE_FB: SpinLock<Option<FramebufferInfo>> = SpinLock::new(None);
static FB_CON: SpinLock<FbConsoleState> = SpinLock::new(FbConsoleState::new());

pub fn init() {
    #[cfg(target_arch = "x86_64")]
    if let Some(fb) = crate::arch::limine::framebuffer() {
        register(fb);
        clear_console();
        return;
    }

    if let Some(fb) = ramfb::try_init() {
        register(fb);
        clear_console();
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

pub fn register(info: FramebufferInfo) {
    *ACTIVE_FB.lock() = Some(info);
}

pub fn info() -> Option<FramebufferInfo> {
    *ACTIVE_FB.lock()
}

pub fn set_compositor_active(active: bool) {
    FB_CON.lock().compositor_active = active;
}

pub fn blit_buffer(src: &[u32], src_stride_px: u32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let copy_w = fb.width.min(src_stride_px) as usize;
    let dst_stride_u32 = (fb.pitch as usize) / 4;
    let dst_base = fb.base_addr as *mut u32;

    for row in 0..(fb.height as usize) {
        let src_off = row * (src_stride_px as usize);
        if src_off + copy_w > src.len() {
            break;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(
                src.as_ptr().add(src_off),
                dst_base.add(row * dst_stride_u32),
                copy_w,
            );
        }
    }
}

#[inline]

/// Fast dirty-rectangle copy from compositor backbuffer to hardware VRAM.
/// Used for instant, zero-lag PS/2 mouse cursor updates without copying 3.6 MB/frame.
pub fn blit_rect(src: &[u32], src_stride_px: u32, x: i32, y: i32, w: i32, h: i32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 || w <= 0 || h <= 0 {
        return;
    }
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x + w).min(fb.width as i32).min(src_stride_px as i32).max(0) as usize;
    let y1 = (y + h).min(fb.height as i32).max(0) as usize;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let copy_w = x1 - x0;
    let dst_stride_u32 = (fb.pitch as usize) / 4;
    let dst_base = fb.base_addr as *mut u32;
    let s_stride = src_stride_px as usize;

    for row in y0..y1 {
        let src_off = row * s_stride + x0;
        if src_off + copy_w > src.len() {
            break;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(
                src.as_ptr().add(src_off),
                dst_base.add(row * dst_stride_u32 + x0),
                copy_w,
            );
        }
    }
}

#[inline]
pub fn put_pixel(x: u32, y: u32, argb: u32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 || x >= fb.width || y >= fb.height {
        return;
    }
    let offset = (y as usize) * (fb.pitch as usize) + (x as usize) * 4;
    unsafe {
        core::ptr::write_volatile((fb.base_addr + offset) as *mut u32, argb);
    }
}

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

pub fn draw_char(px: u32, py: u32, ch: u8, fg: u32, bg: u32) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 || px + CELL_W > fb.width || py + CELL_H > fb.height {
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

pub fn draw_str(mut px: u32, py: u32, s: &str, fg: u32, bg: u32) {
    for b in s.bytes() {
        draw_char(px, py, b, fg, bg);
        px += CELL_W;
    }
}

#[inline]
fn draw_cursor(fb: &FramebufferInfo, col: u32, row: u32, color: u32) {
    let px = MARGIN_X + col * CELL_W;
    let py = MARGIN_Y + row * CELL_H + (CELL_H - 2);
    if px + CELL_W > fb.width || py + 2 > fb.height {
        return;
    }
    fill_rect(px, py, CELL_W, 2, color);
}

fn clear_locked(fb: &FramebufferInfo, con: &mut FbConsoleState) {
    fill_rect(0, 0, fb.width, fb.height, COLOR_BG);
    con.col = 0;
    con.row = 0;
    con.line_fg = COLOR_INK;
    con.ansi_fg = None;
    con.ansi_bg = None;
    con.prefix_len = 0;
    con.cursor_drawn = false;
    con.compositor_active = false;
}

pub fn clear_console() {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let mut con = FB_CON.lock();
    clear_locked(&fb, &mut con);
    draw_cursor(&fb, 0, 0, COLOR_INK);
    con.cursor_drawn = true;
}

fn scroll_up_one_row(fb: &FramebufferInfo) {
    let top_y = MARGIN_Y as usize;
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

pub fn console_putc(ch: u8) {
    let Some(fb) = info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let max_cols = (fb.width.saturating_sub(MARGIN_X * 2)) / CELL_W;
    let max_rows = (fb.height.saturating_sub(MARGIN_Y * 2)) / CELL_H;
    if max_cols == 0 || max_rows == 0 {
        return;
    }

    let mut con = FB_CON.lock();
    if con.compositor_active {
        return;
    }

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
                match ch {
                    b'm' => con.apply_sgr(),
                    b'J' if con.csi_len == 1 && con.csi_buf[0] == b'2' => {
                        clear_locked(&fb, &mut con);
                    }
                    b'H' if con.csi_len == 0 => {
                        if con.cursor_drawn {
                            draw_cursor(&fb, con.col, con.row, COLOR_BG);
                            con.cursor_drawn = false;
                        }
                        con.col = 0;
                        con.row = 0;
                        con.prefix_len = 0;
                    }
                    _ => {}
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

    if con.cursor_drawn {
        draw_cursor(&fb, con.col, con.row, COLOR_BG);
        con.cursor_drawn = false;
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
                let py = MARGIN_Y + con.row * CELL_H;
                draw_char(px, py, b' ', COLOR_INK, COLOR_BG);
            }
        }
        0x20..=0x7e => {
            if con.ansi_fg.is_none() && con.ansi_bg.is_none() && con.prefix_len < 8 {
                let idx = con.prefix_len;
                con.line_prefix[idx] = ch;
                con.prefix_len += 1;

                if con.prefix_len == 6 && &con.line_prefix[..6] == b"[PASS]" {
                    con.line_fg = COLOR_PASS;
                    let py = MARGIN_Y + con.row * CELL_H;
                    draw_str(MARGIN_X, py, "[PASS]", COLOR_PASS, COLOR_BG);
                    con.col = 6;
                    draw_cursor(&fb, con.col, con.row, COLOR_INK);
                    con.cursor_drawn = true;
                    return;
                } else if con.prefix_len == 8 && &con.line_prefix[..8] == b"gumball#" {
                    con.line_fg = COLOR_INK;
                    let py = MARGIN_Y + con.row * CELL_H;
                    draw_str(MARGIN_X, py, "gumball#", COLOR_BRIGHT, COLOR_BG);
                    con.col = 8;
                    draw_cursor(&fb, con.col, con.row, COLOR_INK);
                    con.cursor_drawn = true;
                    return;
                } else if con.prefix_len == 6
                    && (&con.line_prefix[..6] == b"[boot]"
                        || &con.line_prefix[..6] == b"[init]"
                        || &con.line_prefix[..6] == b"[kmod]")
                {
                    let py = MARGIN_Y + con.row * CELL_H;
                    let tag = core::str::from_utf8(&con.line_prefix[..6]).unwrap_or("");
                    draw_str(MARGIN_X, py, tag, COLOR_INFO, COLOR_BG);
                    con.col = 6;
                    draw_cursor(&fb, con.col, con.row, COLOR_INK);
                    con.cursor_drawn = true;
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
            let bg = con.ansi_bg.unwrap_or(COLOR_BG);
            let px = MARGIN_X + con.col * CELL_W;
            let py = MARGIN_Y + con.row * CELL_H;
            draw_char(px, py, ch, fg, bg);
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

    draw_cursor(&fb, con.col, con.row, COLOR_INK);
    con.cursor_drawn = true;
}
