//! # Framebuffer Console & Lucid Desktop Manager (`gfx`)

pub mod compositor;
pub mod font;
pub mod icons;
pub mod moon_sprite;
pub mod ui_font;

use crate::drivers;
use crate::kernel::sync::SpinLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgbx8888,
    Bgrx8888,
}

#[derive(Debug, Clone, Copy)]
pub struct FramebufferInfo {
    pub base_addr: usize,
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub bpp: u32,
    pub format: PixelFormat,
    pub driver_name: &'static str,
}

struct GfxState {
    fb: Option<FramebufferInfo>,
    cursor_x: u32,
    cursor_y: u32,
    compositor_active: bool,
}

static GFX_STATE: SpinLock<GfxState> = SpinLock::new(GfxState {
    fb: None,
    cursor_x: 0,
    cursor_y: 0,
    compositor_active: false,
});

const FG_COLOR: u32 = 0x00E6_E9F0;
const BG_COLOR: u32 = 0x000A_0C10;

pub fn init() {}

pub fn register_framebuffer(info: FramebufferInfo) {
    let mut st = GFX_STATE.lock();
    st.fb = Some(info);
    st.cursor_x = 0;
    st.cursor_y = 0;
    st.compositor_active = false;
}

pub fn info() -> Option<FramebufferInfo> {
    GFX_STATE.lock().fb
}

pub fn set_compositor_active(active: bool) {
    GFX_STATE.lock().compositor_active = active;
}

pub fn is_compositor_active() -> bool {
    GFX_STATE.lock().compositor_active
}

pub fn clear_console() {
    let fb = { GFX_STATE.lock().fb };
    let Some(fb) = fb else { return };
    if fb.base_addr == 0 { return; }
    for y in 0..fb.height {
        for x in 0..fb.width {
            write_pixel_raw(&fb, x, y, BG_COLOR);
        }
    }
    let mut st = GFX_STATE.lock();
    st.cursor_x = 0;
    st.cursor_y = 0;
}

pub fn console_putc(b: u8) {
    if is_compositor_active() { return; }
    write_byte(b);
}

pub fn write_text(s: &str) {
    if is_compositor_active() { return; }
    for b in s.bytes() {
        write_byte(b);
    }
}

fn write_byte(b: u8) {
    let (fb_opt, mut cx, mut cy) = {
        let st = GFX_STATE.lock();
        (st.fb, st.cursor_x, st.cursor_y)
    };
    let Some(fb) = fb_opt else { return };
    if fb.base_addr == 0 { return; }
    let cols = (fb.width / 8).max(1);
    let rows = (fb.height / 16).max(1);
    match b {
        b'\r' => cx = 0,
        b'\n' => { cx = 0; cy += 1; }
        0x08 | 0x7f => {
            if cx > 0 { cx -= 1; }
            draw_glyph_raw(&fb, cx * 8, cy * 16, b' ', FG_COLOR, BG_COLOR);
        }
        _ => {
            let ch = if b.is_ascii_graphic() || b == b' ' { b } else { b'.' };
            draw_glyph_raw(&fb, cx * 8, cy * 16, ch, FG_COLOR, BG_COLOR);
            cx += 1;
            if cx >= cols { cx = 0; cy += 1; }
        }
    }
    if cy >= rows {
        scroll_up_raw(&fb, 16);
        cy = rows - 1;
    }
    let mut st = GFX_STATE.lock();
    st.cursor_x = cx;
    st.cursor_y = cy;
}

pub unsafe fn blit_buffer(src: &[u32], src_stride_px: u32) {
    let fb_opt = { GFX_STATE.lock().fb };
    let Some(fb) = fb_opt else { return };
    if fb.base_addr == 0 { return; }
    let copy_w = (fb.width).min(src_stride_px) as usize;
    let copy_h = fb.height as usize;
    let pitch_px = (fb.pitch / 4) as usize;
    let dst = fb.base_addr as *mut u32;
    match fb.format {
        PixelFormat::Rgbx8888 => {
            for y in 0..copy_h {
                let s_off = y * (src_stride_px as usize);
                let d_off = y * pitch_px;
                core::ptr::copy_nonoverlapping(src.as_ptr().add(s_off), dst.add(d_off), copy_w);
            }
        }
        PixelFormat::Bgrx8888 => {
            for y in 0..copy_h {
                let s_off = y * (src_stride_px as usize);
                let d_off = y * pitch_px;
                for x in 0..copy_w {
                    let p = *src.get_unchecked(s_off + x);
                    let r = (p >> 16) & 0xff;
                    let g = (p >> 8) & 0xff;
                    let b = p & 0xff;
                    *dst.add(d_off + x) = (b << 16) | (g << 8) | r;
                }
            }
        }
    }
}

fn draw_glyph_raw(fb: &FramebufferInfo, px_x: u32, px_y: u32, ch: u8, fg: u32, bg: u32) {
    let glyph = font::glyph(ch);
    for (dy, bits) in glyph.iter().enumerate() {
        let y = px_y + dy as u32;
        if y >= fb.height { break; }
        for dx in 0..8u32 {
            let x = px_x + dx;
            if x >= fb.width { break; }
            let col = if (bits & (0x80 >> dx)) != 0 { fg } else { bg };
            write_pixel_raw(fb, x, y, col);
        }
    }
}

fn scroll_up_raw(fb: &FramebufferInfo, lines: u32) {
    if lines >= fb.height { clear_console(); return; }
    let pitch_px = (fb.pitch / 4) as usize;
    let shift_px = (lines * (fb.pitch / 4)) as usize;
    let total_px = ((fb.height * fb.pitch) / 4) as usize;
    unsafe {
        let base = fb.base_addr as *mut u32;
        core::ptr::copy(base.add(shift_px), base, total_px - shift_px);
        let clear_start = (fb.height - lines) as usize * pitch_px;
        for i in clear_start..total_px {
            *base.add(i) = pack_pixel(fb.format, BG_COLOR);
        }
    }
}

#[inline]
fn pack_pixel(fmt: PixelFormat, rgb: u32) -> u32 {
    match fmt {
        PixelFormat::Rgbx8888 => rgb,
        PixelFormat::Bgrx8888 => {
            let r = (rgb >> 16) & 0xff;
            let g = (rgb >> 8) & 0xff;
            let b = rgb & 0xff;
            (b << 16) | (g << 8) | r
        }
    }
}

#[inline]
fn write_pixel_raw(fb: &FramebufferInfo, x: u32, y: u32, rgb: u32) {
    let offset_bytes = (y * fb.pitch + x * (fb.bpp / 8)) as usize;
    let packed = pack_pixel(fb.format, rgb);
    unsafe {
        let ptr = (fb.base_addr + offset_bytes) as *mut u32;
        core::ptr::write_volatile(ptr, packed);
    }
}

pub fn probe_display_banner() {
    if let Some(fb) = info() {
        crate::kprintln!("[gfx] {} {}x{}@{}bpp active", fb.driver_name, fb.width, fb.height, fb.bpp);
    }
    let _ = drivers::counts();
}
