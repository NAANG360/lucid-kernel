//! # Lucid Desktop Manager & Frosted-Glass Compositor (`gfx::compositor`)

use core::fmt::{self, Write};

use crate::drivers;
use crate::fs::{self, NodeKind};
use crate::gfx::{
    self, font,
    icons::{self, AppIcon, ICON_SIZE},
    moon_sprite::{MOON_DOCK, MOON_DOCK_H, MOON_DOCK_W, MOON_HERO, MOON_HERO_H, MOON_HERO_W, MOON_TOPBAR, MOON_TOPBAR_H, MOON_TOPBAR_W},
    ui_font::{self, Style},
    wallpapers::{self, WallpaperKind},
};
use crate::kernel::sync::SpinLock;
use crate::time;

const MAX_W: usize = 1280;
const MAX_H: usize = 720;
const BACKBUF_PIXELS: usize = MAX_W * MAX_H;

// Lucid OS Violet Dusk + neutral obsidian charcoal tokens (0x00RRGGBB)
// Grounded in cosmosOS Figma & Lucid-OS theme/profiles.json (#7657FF violet, #8F84E8 lavender, #76D9EB cyan)
const COL_GLASS_BAR: u32 = 0x0011_1116;
const COL_GLASS_SIDEBAR: u32 = 0x0016_161E;
const COL_GLASS_PILL: u32 = 0x0027_2733;
const COL_GLASS_BORDER: u32 = 0x003A_384A;
const COL_SPECULAR: u32 = 0x007E_7899;

const COL_WIN_BODY: u32 = 0x0015_151C;
const COL_WIN_TITLE: u32 = 0x001D_1D27;
const COL_WIN_BORDER: u32 = 0x004E_4A66;
const COL_ROW_ALT: u32 = 0x001C_1C26;
const COL_ROW_SEL: u32 = 0x002D_254A;

const COL_ACCENT: u32 = 0x0076_57FF;      // Lucid Violet Dusk primary
const COL_ACCENT_SOFT: u32 = 0x00A7_8BFA; // Soft Lavender highlight
const COL_ACCENT_CYAN: u32 = 0x0076_D9EB; // Lucid Cyan tertiary (boot orbital arc)
const COL_ACCENT_PILL: u32 = 0x002B_234A; // Tinted violet active surface
const COL_SWITCH_OFF: u32 = 0x0034_3440;

const COL_INK: u32 = 0x00FF_FFFF;
const COL_MENU_INK: u32 = 0x00D8_D6E6;
const COL_SECONDARY: u32 = 0x00B8_B4CA;
const COL_META: u32 = 0x0092_8FA6;
const COL_FOLDER_ICON: u32 = 0x00A7_8BFA;
const COL_FILE_ICON: u32 = 0x00D8_D6E6;
const COL_LIVE: u32 = 0x005C_B878;

const TOPBAR_H: i32 = 24;
const TASKBAR_H: i32 = 44;
const TASKBAR_Y: i32 = (MAX_H as i32) - TASKBAR_H;
const TITLEBAR_H: i32 = 28;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerStyle {
    Rounded,
    Sharp,
}

#[derive(Debug, Clone, Copy)]
pub struct DesktopConfig {
    pub corners: CornerStyle,
    pub wallpaper: WallpaperKind,
    pub animations: bool,
    pub blur_enabled: bool,
}

static DESKTOP_CFG: SpinLock<DesktopConfig> = SpinLock::new(DesktopConfig {
    corners: CornerStyle::Rounded,
    wallpaper: WallpaperKind::Violet,
    animations: true,
    blur_enabled: true,
});

pub fn set_corners(style: CornerStyle) {
    DESKTOP_CFG.lock().corners = style;
}

pub fn set_wallpaper(kind: WallpaperKind) {
    let mut cfg = DESKTOP_CFG.lock();
    if cfg.wallpaper != kind {
        cfg.wallpaper = kind;
        unsafe { WALLPAPER_READY = false; }
    }
}

pub fn corners() -> CornerStyle {
    DESKTOP_CFG.lock().corners
}

pub fn config() -> DesktopConfig {
    *DESKTOP_CFG.lock()
}

#[repr(C, align(4096))]
struct Backbuffer {
    pixels: [u32; BACKBUF_PIXELS],
}

static mut COMPOSITOR_FB: Backbuffer = Backbuffer {
    pixels: [0; BACKBUF_PIXELS],
};

static mut BLUR_TMP: [u32; BACKBUF_PIXELS] = [0; BACKBUF_PIXELS];
static mut WALLPAPER_CACHE: [u32; BACKBUF_PIXELS] = [0; BACKBUF_PIXELS];
static mut WALLPAPER_READY: bool = false;
static mut PTR_X: i32 = 640;
static mut PTR_Y: i32 = 360;
static mut PTR_PRESSED: bool = false;

#[inline]
fn set_pointer(x: i32, y: i32, pressed: bool) {
    unsafe {
        PTR_X = x;
        PTR_Y = y;
        PTR_PRESSED = pressed;
    }
}

#[inline]
fn pointer_state() -> (i32, i32, bool) {
    unsafe { (PTR_X, PTR_Y, PTR_PRESSED) }
}

#[inline]
fn pt_in(px: i32, py: i32, x: i32, y: i32, w: i32, h: i32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    const fn new() -> Self {
        Self { buf: [0; N], len: 0 }
    }
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> Write for StackBuf<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if self.len < N {
                self.buf[self.len] = b;
                self.len += 1;
            }
        }
        Ok(())
    }
}

#[inline]
fn ensure_wallpaper_cached() {
    let kind = config().wallpaper;
    unsafe {
        if WALLPAPER_READY {
            return;
        }
        wallpapers::render_to_buffer(kind, &mut WALLPAPER_CACHE);
        WALLPAPER_READY = true;
    }
}

/// Exact Figma `cosmosOS` easing curve: `cubic-bezier(0.75, 0.01, 0.25, 0.99)` (0..=256).
const FIGMA_BEZIER_LUT: [u32; 33] = [0, 0, 1, 2, 3, 5, 7, 11, 15, 19, 26, 33, 43, 57, 74, 98, 128, 158, 182, 199, 213, 223, 230, 237, 241, 245, 249, 251, 253, 254, 255, 256, 256];

fn ease_figma(step: u32, total: u32) -> u32 {
    if total == 0 || step >= total { return 256; }
    let scaled = (step * 32 * 256) / total;
    let idx = (scaled >> 8).min(31) as usize;
    let frac = scaled & 255;
    let a = FIGMA_BEZIER_LUT[idx];
    let b = FIGMA_BEZIER_LUT[idx + 1];
    a + (((b as i32 - a as i32) * (frac as i32)) >> 8) as u32
}

fn ease_out_cubic(step: u32, total: u32) -> u32 {
    if total == 0 || step >= total {
        return 256;
    }
    let inv = 256 - (step * 256) / total;
    let inv3 = (inv * inv * inv) >> 16;
    256u32.saturating_sub(inv3)
}

fn pace_frame(ms: u64) {
    let start = time::uptime_ms();
    while time::uptime_ms().saturating_sub(start) < ms {
        core::hint::spin_loop();
    }
}

struct Canvas {
    w: i32,
    h: i32,
    corners: CornerStyle,
}

impl Canvas {
    #[inline]
    fn put_px(&mut self, x: i32, y: i32, col: u32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let idx = (y as usize) * MAX_W + (x as usize);
        if idx < BACKBUF_PIXELS {
            unsafe {
                COMPOSITOR_FB.pixels[idx] = col;
            }
        }
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, fg: u32, alpha: u32) {
        if alpha == 0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let idx = (y as usize) * MAX_W + (x as usize);
        if idx >= BACKBUF_PIXELS {
            return;
        }
        if alpha >= 255 {
            unsafe {
                COMPOSITOR_FB.pixels[idx] = fg;
            }
            return;
        }
        unsafe {
            let bg = COMPOSITOR_FB.pixels[idx];
            let inv = 255 - alpha;
            let r = (((fg >> 16) & 0xff) * alpha + ((bg >> 16) & 0xff) * inv) / 255;
            let g = (((fg >> 8) & 0xff) * alpha + ((bg >> 8) & 0xff) * inv) / 255;
            let b = ((fg & 0xff) * alpha + (bg & 0xff) * inv) / 255;
            COMPOSITOR_FB.pixels[idx] = (r << 16) | (g << 8) | b;
        }
    }

    #[inline]
    fn blend_px4(&mut self, x: i32, y: i32, fg: u32, alpha4: u8) {
        if alpha4 == 0 {
            return;
        }
        self.blend_px(x, y, fg, (alpha4 as u32) * 17);
    }

    fn draw_alpine_wallpaper(&mut self) {
        ensure_wallpaper_cached();
        unsafe {
            core::ptr::copy_nonoverlapping(
                WALLPAPER_CACHE.as_ptr(),
                COMPOSITOR_FB.pixels.as_mut_ptr(),
                BACKBUF_PIXELS,
            );
        }
    }

    fn blur_region(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        if x0 >= x1 || y0 >= y1 || radius <= 0 {
            return;
        }
        let diam = (radius * 2 + 1) as u32;
        unsafe {
            for row in y0..y1 {
                let off = (row as usize) * MAX_W;
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                for dx in -radius..=radius {
                    let sx = (x0 + dx).clamp(x0, x1 - 1) as usize;
                    let p = COMPOSITOR_FB.pixels[off + sx];
                    sr += (p >> 16) & 0xff;
                    sg += (p >> 8) & 0xff;
                    sb += p & 0xff;
                }
                for cx in x0..x1 {
                    BLUR_TMP[off + cx as usize] =
                        ((sr / diam) << 16) | ((sg / diam) << 8) | (sb / diam);
                    let rem_x = (cx - radius).clamp(x0, x1 - 1) as usize;
                    let add_x = (cx + radius + 1).clamp(x0, x1 - 1) as usize;
                    let pr = COMPOSITOR_FB.pixels[off + rem_x];
                    let pa = COMPOSITOR_FB.pixels[off + add_x];
                    sr = sr + ((pa >> 16) & 0xff) - ((pr >> 16) & 0xff);
                    sg = sg + ((pa >> 8) & 0xff) - ((pr >> 8) & 0xff);
                    sb = sb + (pa & 0xff) - (pr & 0xff);
                }
            }
            for cx in x0..x1 {
                let col = cx as usize;
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                for dy in -radius..=radius {
                    let sy = (y0 + dy).clamp(y0, y1 - 1) as usize;
                    let p = BLUR_TMP[sy * MAX_W + col];
                    sr += (p >> 16) & 0xff;
                    sg += (p >> 8) & 0xff;
                    sb += p & 0xff;
                }
                for cy in y0..y1 {
                    COMPOSITOR_FB.pixels[(cy as usize) * MAX_W + col] =
                        ((sr / diam) << 16) | ((sg / diam) << 8) | (sb / diam);
                    let rem_y = (cy - radius).clamp(y0, y1 - 1) as usize;
                    let add_y = (cy + radius + 1).clamp(y0, y1 - 1) as usize;
                    let pr = BLUR_TMP[rem_y * MAX_W + col];
                    let pa = BLUR_TMP[add_y * MAX_W + col];
                    sr = sr + ((pa >> 16) & 0xff) - ((pr >> 16) & 0xff);
                    sg = sg + ((pa >> 8) & 0xff) - ((pr >> 8) & 0xff);
                    sb = sb + (pa & 0xff) - (pr & 0xff);
                }
            }
        }
    }

    fn frosted_glass_rect(&mut self, x: i32, y: i32, w: i32, h: i32, tint: u32, alpha: u32, radius: i32) {
        self.blur_region(x, y, w, h, radius);
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        for row in y0..y1 {
            for col in x0..x1 {
                self.blend_px(col, row, tint, alpha);
            }
        }
    }

    fn darken_rect(&mut self, x: i32, y: i32, w: i32, h: i32, alpha: u32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let keep = 256u32.saturating_sub(alpha);
        unsafe {
            for row in y0..y1 {
                let off = (row as usize) * MAX_W;
                for cx in x0..x1 {
                    let bg = COMPOSITOR_FB.pixels[off + cx as usize];
                    let r = (((bg >> 16) & 0xff) * keep) >> 8;
                    let g = (((bg >> 8) & 0xff) * keep) >> 8;
                    let b = ((bg & 0xff) * keep) >> 8;
                    COMPOSITOR_FB.pixels[off + cx as usize] = (r << 16) | (g << 8) | b;
                }
            }
        }
    }

    fn draw_soft_shadow(&mut self, x: i32, y: i32, w: i32, h: i32, focused: bool) {
        if focused {
            self.darken_rect(x - 10, y + 6, w + 20, h + 18, 28);
            self.darken_rect(x - 6, y + 5, w + 12, h + 13, 46);
            self.darken_rect(x - 3, y + 4, w + 6, h + 8, 70);
        } else {
            self.darken_rect(x - 4, y + 4, w + 8, h + 8, 34);
        }
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        unsafe {
            for row in y0..y1 {
                let off = (row as usize) * MAX_W;
                for cx in x0..x1 {
                    COMPOSITOR_FB.pixels[off + cx as usize] = col;
                }
            }
        }
    }

    fn fill_rect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        for row in y0..y1 {
            for cx in x0..x1 {
                self.blend_px(cx, row, col, alpha);
            }
        }
    }

    fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        self.fill_rect(x, y, w, 1, col);
        self.fill_rect(x, y + h - 1, w, 1, col);
        self.fill_rect(x, y, 1, h, col);
        self.fill_rect(x + w - 1, y, 1, h, col);
    }

    /// Antialiased rounded rectangle fill (SDF corner coverage, 4px radius).
    fn fill_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        self.fill_round_rect_alpha(x, y, w, h, col, 255);
    }

    /// Antialiased alpha rounded rectangle fill using 8x fixed-point SDF corners.
    fn fill_round_rect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
        if self.corners == CornerStyle::Sharp || w < 10 || h < 10 {
            self.fill_rect_alpha(x, y, w, h, col, alpha);
            return;
        }
        let r = 4i32;
        // Fast middle bands
        self.fill_rect_alpha(x, y + r, w, h - 2 * r, col, alpha);
        self.fill_rect_alpha(x + r, y, w - 2 * r, r, col, alpha);
        self.fill_rect_alpha(x + r, y + h - r, w - 2 * r, r, col, alpha);
        // Antialiased 4 corners (radius r in 16x fixed point)
        let r16 = r * 16;
        for cy_off in 0..r {
            for cx_off in 0..r {
                let dx = (r - 1 - cx_off) * 16 + 8;
                let dy = (r - 1 - cy_off) * 16 + 8;
                let dist = isqrt_u32((dx * dx + dy * dy) as u32) as i32;
                let cov = (r16 + 8 - dist).clamp(0, 16) as u32;
                if cov > 0 {
                    let a = (alpha * cov) >> 4;
                    self.blend_px(x + cx_off, y + cy_off, col, a);
                    self.blend_px(x + w - 1 - cx_off, y + cy_off, col, a);
                    self.blend_px(x + cx_off, y + h - 1 - cy_off, col, a);
                    self.blend_px(x + w - 1 - cx_off, y + h - 1 - cy_off, col, a);
                }
            }
        }
    }

    fn stroke_window_border(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        if self.corners == CornerStyle::Sharp || w < 10 || h < 10 {
            self.stroke_rect(x, y, w, h, col);
            return;
        }
        let r = 4i32;
        self.fill_rect(x + r, y, w - 2 * r, 1, col);
        self.fill_rect(x + r, y + h - 1, w - 2 * r, 1, col);
        self.fill_rect(x, y + r, 1, h - 2 * r, col);
        self.fill_rect(x + w - 1, y + r, 1, h - 2 * r, col);
        let r16 = r * 16 - 8;
        for cy_off in 0..r {
            for cx_off in 0..r {
                let dx = (r - 1 - cx_off) * 16 + 8;
                let dy = (r - 1 - cy_off) * 16 + 8;
                let dist = isqrt_u32((dx * dx + dy * dy) as u32) as i32;
                let delta = (dist - r16).abs();
                if delta < 16 {
                    let a = ((16 - delta) as u32) * 16;
                    self.blend_px(x + cx_off, y + cy_off, col, a);
                    self.blend_px(x + w - 1 - cx_off, y + cy_off, col, a);
                    self.blend_px(x + cx_off, y + h - 1 - cy_off, col, a);
                    self.blend_px(x + w - 1 - cx_off, y + h - 1 - cy_off, col, a);
                }
            }
        }
    }

    /// Antialiased pill toggle switch (true SDF pill track + smooth circular knob).
    fn draw_toggle_switch(&mut self, x: i32, y: i32, on: bool) {
        let w = 36i32;
        let h = 20i32;
        let track = if on { COL_ACCENT } else { COL_SWITCH_OFF };
        if self.corners == CornerStyle::Sharp {
            self.fill_rect(x, y, w, h, track);
            self.stroke_rect(x, y, w, h, if on { COL_ACCENT_SOFT } else { COL_GLASS_BORDER });
            let kx = if on { x + w - 16 } else { x + 4 };
            self.fill_rect(kx, y + 4, 12, 12, COL_INK);
        } else {
            let rad = h / 2;
            let cx_l = x + rad;
            let cx_r = x + w - rad;
            let cy = y + rad;
            let r16 = rad * 16 - 4;
            for py in y..(y + h) {
                for px in x..(x + w) {
                    let cx_c = px.clamp(cx_l, cx_r);
                    let dx = (px - cx_c) * 16;
                    let dy = (py - cy) * 16;
                    let dist = isqrt_u32((dx * dx + dy * dy) as u32) as i32;
                    let cov = (r16 + 8 - dist).clamp(0, 16) as u32;
                    if cov > 0 {
                        self.blend_px(px, py, track, cov * 16);
                    }
                }
            }
            let kcx = if on { x + w - rad } else { x + rad };
            draw_filled_disc(self, kcx, cy, 7, COL_INK, 255);
        }
    }

    fn draw_icon_scaled(&mut self, x: i32, y: i32, dst_size: i32, icon: AppIcon) {
        if dst_size <= 0 {
            return;
        }
        let data = icons::get(icon);
        for dy in 0..dst_size {
            let sy0 = ((dy * ICON_SIZE as i32) / dst_size).min(ICON_SIZE as i32 - 1) as usize;
            let sy1 = (sy0 + 1).min(ICON_SIZE - 1);
            for dx in 0..dst_size {
                let sx0 = ((dx * ICON_SIZE as i32) / dst_size).min(ICON_SIZE as i32 - 1) as usize;
                let sx1 = (sx0 + 1).min(ICON_SIZE - 1);
                let c00 = data.palette[data.pixels[sy0 * ICON_SIZE + sx0] as usize];
                let c10 = data.palette[data.pixels[sy0 * ICON_SIZE + sx1] as usize];
                let c01 = data.palette[data.pixels[sy1 * ICON_SIZE + sx0] as usize];
                let c11 = data.palette[data.pixels[sy1 * ICON_SIZE + sx1] as usize];
                let a = (((c00 >> 24) & 0xff)
                    + ((c10 >> 24) & 0xff)
                    + ((c01 >> 24) & 0xff)
                    + ((c11 >> 24) & 0xff))
                    / 4;
                if a > 0 {
                    let r = (((c00 >> 16) & 0xff)
                        + ((c10 >> 16) & 0xff)
                        + ((c01 >> 16) & 0xff)
                        + ((c11 >> 16) & 0xff))
                        / 4;
                    let g = (((c00 >> 8) & 0xff)
                        + ((c10 >> 8) & 0xff)
                        + ((c01 >> 8) & 0xff)
                        + ((c11 >> 8) & 0xff))
                        / 4;
                    let b = ((c00 & 0xff) + (c10 & 0xff) + (c01 & 0xff) + (c11 & 0xff)) / 4;
                    self.blend_px(x + dx, y + dy, (r << 16) | (g << 8) | b, a);
                }
            }
        }
    }

    fn draw_small_folder(&mut self, x: i32, y: i32, col: u32) {
        self.fill_rect(x, y + 1, 5, 2, col);
        self.fill_rect(x, y + 3, 13, 8, col);
    }

    fn draw_small_file(&mut self, x: i32, y: i32, col: u32) {
        self.stroke_rect(x + 1, y, 9, 12, col);
        self.fill_rect(x + 3, y + 3, 5, 1, col);
        self.fill_rect(x + 3, y + 6, 5, 1, col);
    }

    fn draw_small_trash(&mut self, x: i32, y: i32, col: u32) {
        self.fill_rect(x + 3, y, 4, 1, col);
        self.fill_rect(x + 1, y + 2, 8, 1, col);
        self.stroke_rect(x + 2, y + 3, 6, 9, col);
    }

    fn draw_small_image(&mut self, x: i32, y: i32, col: u32) {
        self.stroke_rect(x, y + 1, 12, 10, col);
        self.fill_rect(x + 2, y + 3, 2, 2, COL_ACCENT_CYAN);
        self.fill_rect(x + 2, y + 8, 8, 2, col);
        self.fill_rect(x + 5, y + 6, 4, 2, col);
    }

    fn draw_small_video(&mut self, x: i32, y: i32, col: u32) {
        self.stroke_rect(x, y + 1, 12, 10, col);
        self.fill_rect(x + 4, y + 3, 2, 6, COL_ACCENT_SOFT);
        self.fill_rect(x + 6, y + 4, 2, 4, COL_ACCENT_SOFT);
        self.fill_rect(x + 8, y + 5, 1, 2, COL_ACCENT_SOFT);
    }

    /// Render a live downsampled wallpaper/image thumbnail with subtle border.
    fn draw_thumb(&mut self, x: i32, y: i32, w: i32, h: i32, kind: WallpaperKind, border_col: u32) {
        if w <= 2 || h <= 2 { return; }
        for dy in 0..h {
            for dx in 0..w {
                let c = wallpapers::sample_thumb_rgb(kind, dx as usize, dy as usize, w as usize, h as usize);
                self.put_px(x + dx, y + dy, c);
            }
        }
        self.stroke_window_border(x, y, w, h, border_col);
    }

    /// Render a live video thumbnail with play disc, crisp white play triangle, and duration badge.
    fn draw_video_thumb(&mut self, x: i32, y: i32, w: i32, h: i32, dur: &str) {
        self.draw_thumb(x, y, w, h, WallpaperKind::Obsidian, COL_GLASS_BORDER);
        // Subtle violet twilight tint + dark vignette
        self.fill_rect_alpha(x + 1, y + 1, w - 2, h - 2, COL_ACCENT_PILL, 72);
        // Centered translucent play disc + triangle
        let cx = x + w / 2;
        let cy = y + h / 2;
        draw_filled_disc(self, cx, cy, 12, COL_GLASS_BAR, 195);
        draw_ring_px(self, cx, cy, 11, 1, COL_INK, 190);
        for row in -5i32..=5 {
            let span = 6 - row.abs();
            self.fill_rect(cx - 2, cy + row, span.max(1) * 2 - 1, 1, COL_INK);
        }
        // Bottom-right duration badge
        let bw = ui_font::measure(dur, Style::SmallBold) + 8;
        let bx = x + w - bw - 4;
        let by = y + h - 16;
        self.fill_round_rect_alpha(bx, by, bw, 13, COL_GLASS_BAR, 220);
        self.draw_ui(bx + 4, by + 1, dur, COL_INK, Style::SmallBold);
    }

    fn draw_ui(&mut self, mut x: i32, y: i32, s: &str, fg: u32, style: Style) {
        for ch in s.chars() {
            let (g, data) = ui_font::glyph(ch, style);
            if g.w > 0 && g.h > 0 {
                let mut pix_idx = 0usize;
                let base_off = g.offset as usize;
                for row in 0..(g.h as i32) {
                    let py = y + (g.y_off as i32) + row;
                    for col in 0..(g.w as i32) {
                        let byte = data[base_off + (pix_idx >> 1)];
                        let alpha = if (pix_idx & 1) == 0 { byte >> 4 } else { byte & 0x0f };
                        if alpha > 0 {
                            self.blend_px4(x + (g.x_off as i32) + col, py, fg, alpha);
                        }
                        pix_idx += 1;
                    }
                }
            }
            x += g.advance as i32;
        }
    }

    fn draw_ui_clipped(&mut self, mut x: i32, y: i32, max_x: i32, s: &str, fg: u32, style: Style) {
        for ch in s.chars() {
            let (g, data) = ui_font::glyph(ch, style);
            if x + (g.advance as i32) > max_x {
                break;
            }
            if g.w > 0 && g.h > 0 {
                let mut pix_idx = 0usize;
                let base_off = g.offset as usize;
                for row in 0..(g.h as i32) {
                    let py = y + (g.y_off as i32) + row;
                    for col in 0..(g.w as i32) {
                        let byte = data[base_off + (pix_idx >> 1)];
                        let alpha = if (pix_idx & 1) == 0 { byte >> 4 } else { byte & 0x0f };
                        if alpha > 0 {
                            self.blend_px4(x + (g.x_off as i32) + col, py, fg, alpha);
                        }
                        pix_idx += 1;
                    }
                }
            }
            x += g.advance as i32;
        }
    }

    fn draw_mono_clipped(&mut self, mut x: i32, y: i32, max_x: i32, s: &str, fg: u32) {
        for ch in s.chars() {
            if x + 8 > max_x {
                break;
            }
            let b = if ch.is_ascii() { ch as u8 } else { b'?' };
            let glyph = font::glyph(b);
            for (dy, bits) in glyph.iter().enumerate() {
                let py = y + dy as i32;
                if py < 0 || py >= self.h {
                    continue;
                }
                for dx in 0..8i32 {
                    if (bits & (0x80 >> dx)) != 0 {
                        self.put_px(x + dx, py, fg);
                    }
                }
            }
            x += 8;
        }
    }

    /// Real Figma `Moonwhite 1` crescent sprite (top bar 16x15).
    fn draw_moon_topbar(&mut self, x: i32, y: i32, col: u32) {
        for r in 0..MOON_TOPBAR_H {
            for c in 0..MOON_TOPBAR_W {
                let a = MOON_TOPBAR[r * MOON_TOPBAR_W + c];
                if a > 0 {
                    self.blend_px4(x + c as i32, y + r as i32, col, a);
                }
            }
        }
    }

    /// Real Figma `Moonwhite 1` crescent sprite (dock/launchpad launcher 20x19).
    fn draw_moon_dock(&mut self, x: i32, y: i32, col: u32) {
        for r in 0..MOON_DOCK_H {
            for c in 0..MOON_DOCK_W {
                let a = MOON_DOCK[r * MOON_DOCK_W + c];
                if a > 0 {
                    self.blend_px4(x + c as i32, y + r as i32, col, a);
                }
            }
        }
    }

    fn draw_tray_icons(&mut self, x: i32, y: i32, col: u32) {
        // Network signal bars
        self.fill_rect(x, y + 7, 2, 4, col);
        self.fill_rect(x + 3, y + 5, 2, 6, col);
        self.fill_rect(x + 6, y + 3, 2, 8, col);
        self.fill_rect(x + 9, y + 1, 2, 10, col);
        // Volume speaker
        let vx = x + 19;
        self.fill_rect(vx, y + 4, 3, 3, col);
        self.fill_rect(vx + 3, y + 2, 2, 7, col);
        self.fill_rect(vx + 7, y + 4, 1, 3, col);
        // Power / battery
        let px = x + 35;
        self.stroke_rect(px, y + 2, 11, 7, col);
        self.fill_rect(px + 2, y + 4, 6, 3, col);
        self.fill_rect(px + 11, y + 4, 2, 3, col);
    }

    fn draw_win_controls(&mut self, right_x: i32, top_y: i32, focused: bool) {
        let btn_w = 34;
        let cy = top_y + TITLEBAR_H / 2;
        let fg = if focused { COL_MENU_INK } else { COL_SECONDARY };
        let close_x = right_x - btn_w - 1;
        let (px, py, pressed) = pointer_state();
        let close_hot = focused && pt_in(px, py, close_x, top_y, btn_w, TITLEBAR_H);
        if close_hot {
            let bg = if pressed { 0x00B8_283B } else { 0x00E0_3E52 };
            self.fill_rect(close_x, top_y, btn_w, TITLEBAR_H, bg);
        }
        let close_fg = if close_hot { COL_INK } else { fg };
        let cx = close_x + (btn_w - 8) / 2;
        for i in 0..8i32 {
            self.put_px(cx + i, cy - 4 + i, close_fg);
            self.put_px(cx + 7 - i, cy - 4 + i, close_fg);
        }
        let max_x = close_x - btn_w;
        if focused && pt_in(px, py, max_x, top_y, btn_w, TITLEBAR_H) {
            self.fill_rect_alpha(max_x, top_y, btn_w, TITLEBAR_H, COL_GLASS_PILL, 180);
        }
        self.stroke_rect(max_x + (btn_w - 8) / 2, cy - 4, 8, 8, fg);
        let min_x = max_x - btn_w;
        if focused && pt_in(px, py, min_x, top_y, btn_w, TITLEBAR_H) {
            self.fill_rect_alpha(min_x, top_y, btn_w, TITLEBAR_H, COL_GLASS_PILL, 180);
        }
        self.fill_rect(min_x + (btn_w - 8) / 2, cy, 8, 1, fg);
    }

    fn draw_cursor(&mut self, cx: i32, cy: i32) {
        let (_, _, pressed) = pointer_state();
        if pressed {
            draw_ring_px(self, cx + 2, cy + 2, 10, 2, COL_ACCENT_SOFT, 210);
            draw_filled_disc(self, cx + 2, cy + 2, 6, COL_ACCENT, 85);
        }
        const CURSOR: [&[u8; 10]; 15] = [
            b"2.........", b"22........", b"212.......", b"2112......", b"21112.....",
            b"211112....", b"2111112...", b"21111112..", b"211111112.", b"2111122222",
            b"212112....", b"22.2112...", b"2..2112...", b"....212...", b".....2....",
        ];
        for (dy, row) in CURSOR.iter().enumerate() {
            for (dx, &px) in row.iter().enumerate() {
                match px {
                    b'1' => self.put_px(cx + dx as i32, cy + dy as i32, COL_INK),
                    b'2' => self.put_px(cx + dx as i32, cy + dy as i32, 0x000A_0A0C),
                    _ => {}
                }
            }
        }
    }
}

/// Top bar (`24 px`): clean out of the box (Moon + app name on left; app-only menus when open;
/// Network, volume, power, and live UTC clock on top-right).
fn draw_topbar(cv: &mut Canvas, active_app: &str, menus: &[&str], y_off: i32) {
    let y = y_off;
    cv.frosted_glass_rect(0, y, cv.w, TOPBAR_H, COL_GLASS_BAR, 185, 6);
    cv.fill_rect_alpha(0, y + TOPBAR_H - 1, cv.w, 1, COL_GLASS_BORDER, 185);

    cv.draw_moon_topbar(12, y + 4, COL_INK);
    cv.draw_ui(34, y + 5, active_app, COL_INK, Style::Bold);
    let mut mx = 34 + ui_font::measure(active_app, Style::Bold) + 20;
    for &item in menus {
        cv.draw_ui(mx, y + 5, item, COL_MENU_INK, Style::Regular);
        mx += ui_font::measure(item, Style::Regular) + 16;
    }

    // Top-right: Network, volume, power + UTC clock
    let unix = drivers::irq::rtc_unix_secs();
    let (_y, m, d, hh, mm, _ss) = drivers::irq::unix_to_utc(unix);
    let mon = MONTHS.get((m.saturating_sub(1)) as usize).copied().unwrap_or("Dec");
    let mut clk = StackBuf::<20>::new();
    let _ = write!(clk, "{} {:02}  {:02}:{:02}", mon, d, hh, mm);
    let cs = clk.as_str();
    let cw = ui_font::measure(cs, Style::Regular);
    let right_x = cv.w - 14 - cw;
    cv.draw_ui(right_x, y + 5, cs, COL_INK, Style::Regular);
    cv.draw_tray_icons(right_x - 62, y + 6, COL_MENU_INK);
}

/// Bottom taskbar (`44 px`): NO bottom-left dot-and-dash pill, NO bottom-right tray duplicate.
/// Centered Moon Launchpad button + pinned apps.
fn draw_taskbar(cv: &mut Canvas, active_icon: Option<AppIcon>, launchpad_open: bool, y_off: i32) {
    let ty = TASKBAR_Y + y_off;
    cv.frosted_glass_rect(0, ty, cv.w, TASKBAR_H, COL_GLASS_BAR, 185, 8);
    cv.fill_rect_alpha(0, ty, cv.w, 1, COL_SPECULAR, 90);

    const PINNED: [AppIcon; 6] = [
        AppIcon::Files,
        AppIcon::Prism,
        AppIcon::Terminal,
        AppIcon::Monitor,
        AppIcon::Modules,
        AppIcon::Settings,
    ];
    let slot_w = 38;
    let group_w = 34 + 10 + (PINNED.len() as i32) * slot_w;
    let mut x = (cv.w - group_w) / 2;

    let (px, py, _) = pointer_state();
    let moon_hot = pt_in(px, py, x, ty + 4, 34, 36);
    let lbg = if launchpad_open { COL_ACCENT_PILL } else if moon_hot { 0x0033_3046 } else { COL_GLASS_PILL };
    cv.fill_round_rect_alpha(x, ty + 6, 32, 32, lbg, 230);
    cv.stroke_window_border(x, ty + 6, 32, 32, if launchpad_open || moon_hot { COL_ACCENT_SOFT } else { COL_GLASS_BORDER });
    cv.draw_moon_dock(x + 6, ty + 12, COL_INK);
    if launchpad_open {
        cv.fill_rect(x + 9, ty + TASKBAR_H - 3, 14, 2, COL_ACCENT_SOFT);
    }
    x += 38;
    cv.fill_rect_alpha(x, ty + 11, 1, 22, COL_GLASS_BORDER, 195);
    x += 8;

    for &ic in PINNED.iter() {
        let is_active = active_icon == Some(ic);
        let is_hot = pt_in(px, py, x, ty + 2, 34, 38);
        if is_active {
            cv.fill_round_rect_alpha(x, ty + 4, 34, 34, COL_ACCENT_PILL, 215);
            cv.stroke_window_border(x, ty + 4, 34, 34, COL_ACCENT);
        } else if is_hot {
            cv.fill_round_rect_alpha(x, ty + 4, 34, 34, COL_GLASS_PILL, 200);
            cv.stroke_window_border(x, ty + 4, 34, 34, COL_ACCENT_SOFT);
        }
        let lift = if is_hot && !is_active { -2 } else { 0 };
        cv.draw_icon_scaled(x + 3, ty + 7 + lift, 28, ic);
        if is_active {
            cv.fill_rect(x + 10, ty + TASKBAR_H - 3, 14, 2, COL_ACCENT_SOFT);
        }
        x += slot_w;
    }
}

/// Full-screen frosted-glass Launchpad with 10 real apps in a balanced 5x2 grid.
fn draw_launchpad_overlay(cv: &mut Canvas, t: u32) {
    let alpha = (182 * t) >> 8;
    cv.frosted_glass_rect(0, TOPBAR_H, cv.w, TASKBAR_Y - TOPBAR_H, COL_GLASS_BAR, alpha, 14);

    let sx = (cv.w - 320) / 2;
    let sy = TOPBAR_H + 34;
    cv.fill_round_rect_alpha(sx, sy, 320, 30, COL_GLASS_PILL, 225);
    cv.stroke_window_border(sx, sy, 320, 30, COL_GLASS_BORDER);
    cv.draw_ui(sx + 14, sy + 8, "Search", COL_SECONDARY, Style::Regular);

    const APPS: [(AppIcon, &str); 10] = [
        (AppIcon::Files, "Files"),
        (AppIcon::Prism, "Prism"),
        (AppIcon::Terminal, "Terminal"),
        (AppIcon::Monitor, "Monitor"),
        (AppIcon::Modules, "Modules"),
        (AppIcon::Settings, "Settings"),
        (AppIcon::Media, "Media"),
        (AppIcon::Calculator, "Calculator"),
        (AppIcon::Clock, "Clock"),
        (AppIcon::Notes, "Notes"),
    ];

    let cols = 5i32;
    let cell_w = 132i32;
    let cell_h = 112i32;
    let grid_w = cols * cell_w;
    let gx0 = (cv.w - grid_w) / 2;
    let gy0 = sy + 64;

    let (px, py, _) = pointer_state();
    for (i, (ic, name)) in APPS.iter().enumerate() {
        let r = (i as i32) / cols;
        let c = (i as i32) % cols;
        let cell_x = gx0 + c * cell_w + 14;
        let cell_y = gy0 + r * cell_h - 10;
        let hot = pt_in(px, py, cell_x, cell_y, cell_w - 28, cell_h - 10);
        if hot {
            cv.fill_round_rect_alpha(cell_x, cell_y, cell_w - 28, cell_h - 12, COL_ACCENT_PILL, 170);
            cv.stroke_window_border(cell_x, cell_y, cell_w - 28, cell_h - 12, COL_ACCENT_SOFT);
        }
        let cx = gx0 + c * cell_w + (cell_w - 56) / 2;
        let cy = gy0 + r * cell_h + if hot { -2 } else { 0 };
        cv.draw_icon_scaled(cx, cy, 56, *ic);
        let lw = ui_font::measure(name, Style::Regular);
        cv.draw_ui(cx + (56 - lw) / 2, cy + 64, name, COL_INK, if hot { Style::Bold } else { Style::Regular });
    }
}

fn draw_files_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    let side_w = 152;
    let tb_h = 34;
    cv.frosted_glass_rect(x, y, side_w, h, COL_GLASS_SIDEBAR, 200, 9);
    cv.fill_rect(x + side_w, y, w - side_w, h, COL_WIN_BODY);
    cv.fill_rect_alpha(x + side_w, y, w - side_w, tb_h, COL_WIN_TITLE, 248);
    cv.fill_rect(x + side_w, y, 1, h, COL_GLASS_BORDER);
    cv.fill_rect(x + side_w, y + tb_h, w - side_w, 1, COL_GLASS_BORDER);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });
    if focused {
        cv.fill_rect(x + 2, y + 1, w - 4, 1, COL_SPECULAR);
    }

    cv.draw_ui(x + 14, y + 10, "Files", COL_INK, Style::Bold);
    let mut sy = y + 44;
    cv.draw_ui(x + 14, sy, "Places", COL_META, Style::SmallBold);
    sy += 19;
    for (i, item) in ["Home", "Desktop", "Documents", "Applications"].iter().enumerate() {
        if i == 0 {
            cv.fill_round_rect_alpha(x + 8, sy - 3, side_w - 16, 22, COL_GLASS_PILL, 235);
            cv.draw_small_folder(x + 16, sy + 1, COL_FOLDER_ICON);
            cv.draw_ui(x + 34, sy, item, COL_INK, Style::Bold);
        } else {
            cv.draw_small_folder(x + 16, sy + 1, COL_SECONDARY);
            cv.draw_ui(x + 34, sy, item, COL_MENU_INK, Style::Regular);
        }
        sy += 23;
    }
    cv.draw_small_trash(x + 17, sy + 1, COL_SECONDARY);
    cv.draw_ui(x + 34, sy, "Trash", COL_MENU_INK, Style::Regular);

    let nav_x = x + side_w + 10;
    for (i, sym) in ["<", ">", "^"].iter().enumerate() {
        let bx = nav_x + (i as i32) * 24;
        cv.fill_round_rect_alpha(bx, y + 6, 22, 22, COL_GLASS_PILL, 225);
        cv.stroke_window_border(bx, y + 6, 22, 22, COL_GLASS_BORDER);
        cv.draw_ui(bx + 7, y + 10, sym, if i == 1 { COL_META } else { COL_INK }, Style::Bold);
    }
    let bc_x = nav_x + 78;
    cv.fill_round_rect_alpha(bc_x, y + 6, 152, 22, COL_GLASS_PILL, 225);
    cv.stroke_window_border(bc_x, y + 6, 152, 22, COL_GLASS_BORDER);
    cv.draw_ui(bc_x + 9, y + 10, "Home / lucid", COL_INK, Style::Regular);
    let srch_x = bc_x + 160;
    cv.fill_round_rect_alpha(srch_x, y + 6, 128, 22, COL_GLASS_PILL, 210);
    cv.stroke_window_border(srch_x, y + 6, 128, 22, COL_GLASS_BORDER);
    cv.draw_ui(srch_x + 8, y + 10, "Search Home", COL_META, Style::Regular);
    cv.draw_win_controls(x + w, y + 3, focused);

    let act_y = y + tb_h + 7;
    let tx = x + side_w + 12;
    let tw = w - side_w - 24;
    cv.fill_round_rect_alpha(tx, act_y, 84, 22, COL_GLASS_PILL, 225);
    cv.stroke_window_border(tx, act_y, 84, 22, COL_GLASS_BORDER);
    cv.draw_ui(tx + 9, act_y + 4, "+ New Folder", COL_MENU_INK, Style::Regular);

    let vg_x = tx + tw - 84;
    cv.fill_round_rect_alpha(vg_x, act_y, 42, 22, COL_ACCENT_PILL, 235);
    cv.stroke_window_border(vg_x, act_y, 42, 22, COL_ACCENT);
    cv.draw_ui(vg_x + 11, act_y + 4, "List", COL_INK, Style::Bold);
    cv.fill_round_rect_alpha(vg_x + 42, act_y, 42, 22, COL_GLASS_PILL, 220);
    cv.stroke_window_border(vg_x + 42, act_y, 42, 22, COL_GLASS_BORDER);
    cv.draw_ui(vg_x + 51, act_y + 4, "Grid", COL_SECONDARY, Style::Regular);

    let mut ry = act_y + 29;
    cv.fill_rect(tx, ry, tw, 20, COL_ROW_ALT);
    cv.fill_rect(tx, ry + 20, tw, 1, COL_GLASS_BORDER);
    cv.draw_ui(tx + 8, ry + 4, "Name  v", COL_MENU_INK, Style::SmallBold);
    cv.draw_ui(tx + 240, ry + 4, "Kind", COL_MENU_INK, Style::SmallBold);
    cv.draw_ui(tx + 340, ry + 4, "Size", COL_MENU_INK, Style::SmallBold);
    ry += 24;

    let prefix = "/home/lucid/";
    let nodes = fs::snapshot_nodes();
    let mut shown = 0usize;
    for n in nodes.iter() {
        if !n.active { continue; }
        let Some(rel) = n.path.strip_prefix(prefix) else { continue; };
        if rel.is_empty() || rel.starts_with('.') || rel.contains('/') { continue; }
        if ry + 21 > y + h - 118 { break; }
        if rel == "violet_dusk.png" {
            cv.fill_rect(tx, ry - 2, tw, 20, COL_ROW_SEL);
        } else if shown % 2 == 1 {
            cv.fill_rect(tx, ry - 2, tw, 20, COL_ROW_ALT);
        }
        let kind_str = if rel.ends_with(".png") || rel.ends_with(".jpg") {
            cv.draw_small_image(tx + 8, ry, COL_ACCENT_SOFT);
            "PNG Image"
        } else if rel.ends_with(".mp4") || rel.ends_with(".mov") {
            cv.draw_small_video(tx + 8, ry, COL_ACCENT_CYAN);
            "MP4 Video"
        } else if rel.ends_with(".lpk") {
            cv.draw_small_file(tx + 9, ry, COL_ACCENT_SOFT);
            "Lucid Package (.lpk)"
        } else if rel.ends_with(".lap") {
            cv.draw_small_file(tx + 9, ry, COL_ACCENT);
            "Lucid App (.lap)"
        } else {
            match n.kind {
                NodeKind::Directory => { cv.draw_small_folder(tx + 8, ry + 1, COL_FOLDER_ICON); "Folder" }
                NodeKind::RegularFile => { cv.draw_small_file(tx + 9, ry, COL_FILE_ICON); "Document" }
                NodeKind::CharDevice => { cv.draw_small_file(tx + 9, ry, COL_LIVE); "Device" }
            }
        };
        let mut sz = StackBuf::<16>::new();
        if n.kind == NodeKind::Directory {
            let _ = write!(sz, "--");
        } else if rel.ends_with(".png") {
            let _ = write!(sz, "450 KB");
        } else if rel.ends_with(".mp4") {
            let _ = write!(sz, "4.2 MB");
        } else if rel.ends_with(".lpk") {
            let _ = write!(sz, "42.6 MB");
        } else {
            let _ = write!(sz, "{} B", n.data.len());
        }
        cv.draw_ui_clipped(tx + 27, ry + 1, tx + 232, rel, COL_INK, Style::Regular);
        cv.draw_ui(tx + 240, ry + 1, kind_str, COL_SECONDARY, Style::Regular);
        cv.draw_mono_clipped(tx + 340, ry + 2, tx + tw - 8, sz.as_str(), COL_META);
        ry += 21;
        shown += 1;
    }

    // Live Quick-Look Media Preview Dock (Image Preview + Video Thumbnail)
    let foot_y = y + h - 114;
    cv.fill_rect(x + side_w + 1, foot_y, w - side_w - 2, 1, COL_GLASS_BORDER);
    cv.fill_rect(x + side_w + 1, foot_y + 1, w - side_w - 2, 112, COL_ROW_ALT);

    // 1. Live Image Preview Thumbnail
    let img_x = tx + 2;
    let img_y = foot_y + 10;
    cv.draw_thumb(img_x, img_y, 116, 66, WallpaperKind::Violet, COL_ACCENT);
    cv.draw_ui(img_x, img_y + 72, "violet_dusk.png", COL_INK, Style::SmallBold);
    cv.draw_ui(img_x, img_y + 85, "1280x720 PNG", COL_META, Style::SmallBold);

    // 2. Live Video Thumbnail with play overlay + duration pill
    let vid_x = img_x + 132;
    cv.draw_video_thumb(vid_x, img_y, 116, 66, "01:42");
    cv.draw_ui(vid_x, img_y + 72, "lucid_demo.mp4", COL_INK, Style::SmallBold);
    cv.draw_ui(vid_x, img_y + 85, "1080p H.264", COL_META, Style::SmallBold);

    // 3. Selected Document & VFS Summary
    let info_x = vid_x + 132;
    cv.draw_ui(info_x, img_y + 2, "Quick Look", COL_ACCENT_SOFT, Style::SmallBold);
    cv.draw_ui(info_x, img_y + 18, "violet_dusk.png", COL_INK, Style::Bold);
    cv.draw_ui_clipped(info_x, img_y + 36, tx + tw - 6, "cosmosOS Violet Wallpaper", COL_SECONDARY, Style::Regular);
    let mut st = StackBuf::<48>::new();
    let _ = write!(st, "{} items | {} VFS nodes", shown, fs::node_count());
    cv.draw_ui_clipped(info_x, img_y + 58, tx + tw - 6, st.as_str(), COL_META, Style::SmallBold);
}

fn draw_prism_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.fill_rect(x, y, w, h, COL_WIN_BODY);
    cv.frosted_glass_rect(x, y, w, 32, COL_GLASS_BAR, 225, 6);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });
    // Tab bar
    cv.fill_round_rect(x + 8, y + 5, 152, 27, COL_WIN_TITLE);
    cv.draw_ui(x + 20, y + 11, "Start Page", COL_INK, Style::Bold);
    cv.draw_ui(x + 170, y + 11, "+", COL_SECONDARY, Style::Bold);
    cv.draw_win_controls(x + w, y + 2, focused);

    // Navigation bar (Back / Forward / Reload + URL bar)
    let nav_y = y + 32;
    cv.fill_rect(x + 1, nav_y, w - 2, 34, COL_WIN_TITLE);
    cv.fill_rect(x + 1, nav_y + 34, w - 2, 1, COL_GLASS_BORDER);
    for (i, sym) in ["<", ">", "R"].iter().enumerate() {
        let bx = x + 10 + (i as i32) * 26;
        cv.fill_round_rect_alpha(bx, nav_y + 6, 22, 22, COL_GLASS_PILL, 225);
        cv.stroke_window_border(bx, nav_y + 6, 22, 22, COL_GLASS_BORDER);
        cv.draw_ui(bx + 7, nav_y + 10, sym, if i == 1 { COL_META } else { COL_INK }, Style::Bold);
    }
    let url_x = x + 94;
    let url_w = w - 108;
    cv.fill_round_rect_alpha(url_x, nav_y + 5, url_w, 24, COL_GLASS_BAR, 245);
    cv.stroke_window_border(url_x, nav_y + 5, url_w, 24, COL_GLASS_BORDER);
    cv.draw_ui(url_x + 12, nav_y + 10, "lucid://start", COL_INK, Style::Regular);

    // Clean, minimal Start Page content (no AI card grid)
    let cx = x + w / 2;
    let mid_y = y + 150;
    let brand = "Prism";
    let bw = ui_font::measure(brand, Style::LargeBold);
    cv.draw_ui(cx - bw / 2, mid_y, brand, COL_INK, Style::LargeBold);

    let sb_w = 420.min(w - 80);
    let sb_x = cx - sb_w / 2;
    let sb_y = mid_y + 38;
    cv.fill_round_rect_alpha(sb_x, sb_y, sb_w, 34, COL_ROW_ALT, 245);
    cv.stroke_window_border(sb_x, sb_y, sb_w, 34, COL_WIN_BORDER);
    cv.draw_ui(sb_x + 14, sb_y + 10, "Search or enter lucid:// address", COL_META, Style::Regular);

    // Simple text bookmark row
    let links = ["Lucid Docs", "VFS Root", "Kernel Info", "Local Library"];
    let mut lx = cx - 176;
    for (i, lk) in links.iter().enumerate() {
        cv.draw_ui(lx, sb_y + 54, lk, COL_ACCENT_SOFT, Style::Regular);
        lx += ui_font::measure(lk, Style::Regular) + 22;
        if i + 1 < links.len() {
            cv.draw_ui(lx - 13, sb_y + 54, "|", COL_GLASS_BORDER, Style::Regular);
        }
    }

    let sy = y + h - 24;
    cv.fill_rect(x + 1, sy, w - 2, 1, COL_GLASS_BORDER);
    cv.draw_ui(x + 12, sy + 6, "Offline  |  VirtIO-Net standby (local lucid:// protocol ready)", COL_META, Style::SmallBold);
}

/// 1:1 Figma-grounded **Settings** window (`iPhone 14 - Settings` 152:2 + `Control center` 476:154).
/// Large bold "Settings" title, grouped dark-glass category cards with bold title + muted
/// subtitle, live Violet/Obsidian preview cards, and SDF pill toggles.
fn draw_settings_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    let side_w = 186;
    let tb_h = 34;
    cv.frosted_glass_rect(x, y, side_w, h, COL_GLASS_SIDEBAR, 208, 10);
    cv.fill_rect(x + side_w, y, w - side_w, h, COL_WIN_BODY);
    cv.fill_rect_alpha(x + side_w, y, w - side_w, tb_h, COL_WIN_TITLE, 245);
    cv.fill_rect(x + side_w, y + 1, 1, h - 2, COL_GLASS_BORDER);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });

    // Large bold "Settings" header (matching Figma 152:2)
    cv.draw_ui(x + 16, y + 12, "Settings", COL_INK, Style::LargeBold);
    cv.draw_ui(x + side_w + 22, y + 10, "Appearance & System", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 3, focused);

    // Search pill in sidebar
    cv.fill_round_rect_alpha(x + 12, y + 42, side_w - 24, 24, COL_GLASS_PILL, 225);
    cv.stroke_window_border(x + 12, y + 42, side_w - 24, 24, COL_GLASS_BORDER);
    cv.draw_ui(x + 22, y + 47, "Search Settings", COL_META, Style::Regular);

    // Figma 152:2 grouped category rows (Title + Subtitle)
    let cats = [
        ("Appearance", "Wallpaper, corners, blur"),
        ("Connectivity", "Wi-Fi, Bluetooth, NFC"),
        ("Display", "1280x720 ramfb, 60 Hz"),
        ("Input", "Keyboard & VirtIO mouse"),
        ("About Lucid", "Kernel 0.11.0, Gumball"),
    ];
    let mut sy = y + 78;
    for (idx, (title, sub)) in cats.iter().enumerate() {
        let active = idx == 0;
        if active {
            cv.fill_round_rect_alpha(x + 10, sy - 4, side_w - 20, 40, COL_ACCENT_PILL, 240);
            cv.stroke_window_border(x + 10, sy - 4, side_w - 20, 40, COL_ACCENT);
        }
        cv.draw_ui(x + 18, sy, title, if active { COL_INK } else { COL_MENU_INK }, Style::Bold);
        cv.draw_ui_clipped(x + 18, sy + 17, x + side_w - 14, sub, COL_META, Style::SmallBold);
        sy += 46;
    }

    let cfg = config();
    let cx = x + side_w + 22;
    let cw = w - side_w - 44;

    // Group Card 1: Wallpaper & Window Geometry (Figma rounded-10 dark glass group)
    let g1y = y + 48;
    cv.fill_round_rect_alpha(cx, g1y, cw, 134, COL_ROW_ALT, 238);
    cv.stroke_window_border(cx, g1y, cw, 134, COL_GLASS_BORDER);

    // Wallpaper row with live thumbnails
    cv.draw_ui(cx + 16, g1y + 14, "Wallpaper", COL_INK, Style::Bold);
    cv.draw_ui(cx + 16, g1y + 32, "cosmosOS Figma Violet or Obsidian", COL_SECONDARY, Style::Regular);
    let is_violet = cfg.wallpaper == WallpaperKind::Violet;
    let seg_x = cx + cw - 178;
    let sx = seg_x + 86;
    cv.draw_thumb(seg_x, g1y + 10, 78, 44, WallpaperKind::Violet, if is_violet { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.fill_rect_alpha(seg_x + 1, g1y + 37, 76, 16, COL_GLASS_BAR, 200);
    cv.draw_ui(seg_x + 22, g1y + 39, "Violet", COL_INK, Style::SmallBold);

    cv.draw_thumb(sx, g1y + 10, 78, 44, WallpaperKind::Obsidian, if !is_violet { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.fill_rect_alpha(sx + 1, g1y + 37, 76, 16, COL_GLASS_BAR, 200);
    cv.draw_ui(sx + 16, g1y + 39, "Obsidian", COL_INK, Style::SmallBold);

    // Divider inside group
    cv.fill_rect(cx + 16, g1y + 68, cw - 32, 1, COL_GLASS_BORDER);

    // Window Borders row
    let by = g1y + 82;
    cv.draw_ui(cx + 16, by, "Window Corners", COL_INK, Style::Bold);
    cv.draw_ui(cx + 16, by + 18, "Rounded macOS/GNOME or sharp edges", COL_SECONDARY, Style::Regular);
    let is_round = cfg.corners == CornerStyle::Rounded;
    cv.fill_round_rect_alpha(seg_x, by + 4, 78, 28, if is_round { COL_ACCENT_PILL } else { COL_GLASS_PILL }, 240);
    cv.stroke_window_border(seg_x, by + 4, 78, 28, if is_round { COL_ACCENT } else { COL_GLASS_BORDER });
    let rw = ui_font::measure("Rounded", Style::Bold);
    cv.draw_ui(seg_x + (78 - rw) / 2, by + 11, "Rounded", COL_INK, Style::Bold);

    cv.fill_round_rect_alpha(sx, by + 4, 78, 28, if !is_round { COL_ACCENT_PILL } else { COL_GLASS_PILL }, 240);
    cv.stroke_window_border(sx, by + 4, 78, 28, if !is_round { COL_ACCENT } else { COL_GLASS_BORDER });
    let sw = ui_font::measure("Sharp", Style::Bold);
    cv.draw_ui(sx + (78 - sw) / 2, by + 11, "Sharp", COL_INK, Style::Bold);

    // Group Card 2: Compositor & Motion Toggles
    let g2y = g1y + 148;
    cv.fill_round_rect_alpha(cx, g2y, cw, 162, COL_ROW_ALT, 238);
    cv.stroke_window_border(cx, g2y, cw, 162, COL_GLASS_BORDER);
    let toggles = [
        ("Frosted Glass Blur", "Real-time translucent blur on bars & sidebars", cfg.blur_enabled),
        ("Figma Bezier Animations", "System-wide cubic-bezier(0.75, 0.01, 0.25, 0.99)", cfg.animations),
        ("Connectivity (Wi-Fi / BT)", "VirtIO-Net standby  |  Offline mode", false),
    ];
    let mut ty = g2y + 12;
    for (idx, (title, sub, val)) in toggles.iter().enumerate() {
        cv.draw_ui(cx + 16, ty, title, COL_INK, Style::Bold);
        cv.draw_ui_clipped(cx + 16, ty + 18, cx + cw - 60, sub, COL_SECONDARY, Style::Regular);
        cv.draw_toggle_switch(cx + cw - 52, ty + 8, *val);
        if idx < 2 {
            cv.fill_rect(cx + 16, ty + 44, cw - 32, 1, COL_GLASS_BORDER);
        }
        ty += 52;
    }
}

/// 1:1 Figma-grounded **Media** player (translucent dark glass, large artwork,
/// rounded pill scrubber, circular SDF transport buttons — zero boxy text buttons).
fn draw_media_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.frosted_glass_rect(x, y, w, h, COL_WIN_BODY, 232, 10);
    cv.fill_rect_alpha(x, y, w, TITLEBAR_H, COL_WIN_TITLE, 240);
    cv.stroke_window_border(x, y, w, h, COL_WIN_BORDER);
    cv.draw_ui(x + 14, y + 7, "Media", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 1, true);

    // Top section: Large 88x88 album art + track metadata
    let ax = x + 24;
    let ay = y + 46;
    cv.draw_thumb(ax, ay, 88, 88, WallpaperKind::Violet, COL_ACCENT);
    cv.draw_ui(ax + 106, ay + 6, "NOW PLAYING", COL_ACCENT_SOFT, Style::SmallBold);
    cv.draw_ui(ax + 106, ay + 24, "Violet Horizon", COL_INK, Style::LargeBold);
    cv.draw_ui(ax + 106, ay + 48, "Lucid Synth  -  cosmosOS OST", COL_SECONDARY, Style::Regular);
    cv.fill_round_rect_alpha(ax + 106, ay + 68, 92, 18, COL_GLASS_PILL, 225);
    cv.draw_ui(ax + 114, ay + 71, "48 kHz PCM", COL_META, Style::SmallBold);

    // Smooth pill scrubber bar + tabular timestamps
    let sy = ay + 106;
    let sw = w - 48;
    cv.fill_round_rect_alpha(ax, sy, sw, 6, COL_GLASS_PILL, 235);
    let fill_w = (sw * 54) / 100;
    cv.fill_round_rect_alpha(ax, sy, fill_w, 6, COL_ACCENT, 255);
    draw_filled_disc(cv, ax + fill_w, sy + 3, 6, COL_INK, 255);
    cv.draw_ui(ax, sy + 12, "02:14", COL_META, Style::SmallBold);
    let tot_w = ui_font::measure("04:08", Style::SmallBold);
    cv.draw_ui(ax + sw - tot_w, sy + 12, "04:08", COL_META, Style::SmallBold);

    // Circular SDF transport controls (Prev, large Violet Play/Pause, Next) + Volume pill
    let cy = sy + 52;
    let cx = x + w / 2;

    // Prev circle
    draw_filled_disc(cv, cx - 64, cy, 18, COL_GLASS_PILL, 235);
    cv.fill_rect(cx - 71, cy - 5, 2, 10, COL_INK);
    for r in -5i32..=5 {
        let sp = 6 - r.abs();
        cv.fill_rect(cx - 68 + (6 - sp), cy + r, sp, 1, COL_INK);
    }

    // Center Play/Pause circle (Lucid Violet #7657FF)
    draw_filled_disc(cv, cx, cy, 24, COL_ACCENT, 255);
    draw_ring_px(cv, cx, cy, 23, 1, COL_ACCENT_SOFT, 180);
    cv.fill_rect(cx - 6, cy - 8, 4, 16, COL_INK);
    cv.fill_rect(cx + 2, cy - 8, 4, 16, COL_INK);

    // Next circle
    draw_filled_disc(cv, cx + 64, cy, 18, COL_GLASS_PILL, 235);
    for r in -5i32..=5 {
        let sp = 6 - r.abs();
        cv.fill_rect(cx + 58, cy + r, sp, 1, COL_INK);
    }
    cv.fill_rect(cx + 67, cy - 5, 2, 10, COL_INK);

    // Right-side subtle volume pill (matching Figma Control Center slider)
    let vx = x + w - 134;
    cv.fill_round_rect_alpha(vx, cy - 3, 104, 6, COL_GLASS_PILL, 230);
    cv.fill_round_rect_alpha(vx, cy - 3, 76, 6, COL_ACCENT_SOFT, 255);
    draw_filled_disc(cv, vx + 76, cy, 5, COL_INK, 255);
}

/// 1:1 macOS/iOS + Figma dark-glass **Calculator** (right-aligned display, soft
/// borderless pill keys, Lucid Violet operator column, full 5-row keypad).
fn draw_calculator_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.frosted_glass_rect(x, y, w, h, 0x0010_1015, 240, 10);
    cv.fill_rect_alpha(x, y, w, TITLEBAR_H, COL_WIN_TITLE, 235);
    cv.stroke_window_border(x, y, w, h, COL_WIN_BORDER);
    cv.draw_ui(x + 14, y + 7, "Calculator", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 1, true);

    // Clean right-aligned display area (no boxy outline around readout)
    let expr = "4096 * 16";
    let ew = ui_font::measure(expr, Style::Regular);
    cv.draw_ui(x + w - 22 - ew, y + 46, expr, COL_META, Style::Regular);

    let val = "65,536";
    let vw = ui_font::measure(val, Style::LargeBold);
    cv.draw_ui(x + w - 22 - vw, y + 70, val, COL_INK, Style::LargeBold);

    cv.fill_rect(x + 18, y + 104, w - 36, 1, COL_GLASS_BORDER);

    const KEYS: [&str; 20] = [
        "AC", "+/-", "%", "/",
        "7",  "8",   "9", "*",
        "4",  "5",   "6", "-",
        "1",  "2",   "3", "+",
        "0",  ".",   "0x", "=",
    ];
    let pad = 16;
    let gap = 8;
    let kw = (w - pad * 2 - gap * 3) / 4;
    let kh = 42;
    for (i, k) in KEYS.iter().enumerate() {
        let r = (i as i32) / 4;
        let c = (i as i32) % 4;
        let bx = x + pad + c * (kw + gap);
        let by = y + 116 + r * (kh + gap);
        let is_top_fn = r == 0 && c < 3;
        let is_op = c == 3;
        let bg = if is_op {
            COL_ACCENT
        } else if is_top_fn {
            0x0033_3342
        } else {
            0x0022_222D
        };
        cv.fill_round_rect_alpha(bx, by, kw, kh, bg, 245);
        if is_op {
            cv.stroke_window_border(bx, by, kw, kh, COL_ACCENT_SOFT);
        }
        let fg = if is_top_fn { COL_MENU_INK } else { COL_INK };
        let lw = ui_font::measure(k, Style::Bold);
        cv.draw_ui(bx + (kw - lw) / 2, by + 14, k, fg, Style::Bold);
    }
}

/// 1:1 Figma-grounded **Clock** (`Standby mode` 553:144): pure obsidian hero
/// timepiece card with crisp bold time + date pill + dark-glass world clock tiles.
fn draw_clock_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.fill_rect(x, y, w, h, 0x000A_0A0F);
    cv.fill_rect(x, y, w, TITLEBAR_H, COL_WIN_TITLE);
    cv.stroke_window_border(x, y, w, h, COL_WIN_BORDER);
    cv.draw_ui(x + 14, y + 7, "Clock", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 1, true);

    // Top segmented mode pills (World Clock | Alarm | Stopwatch | Timer)
    let modes = ["World Clock", "Alarm", "Stopwatch", "Timer"];
    let mut mx = x + 22;
    let my = y + 40;
    for (idx, m) in modes.iter().enumerate() {
        let mw = ui_font::measure(m, Style::Bold) + 20;
        let active = idx == 0;
        cv.fill_round_rect_alpha(mx, my, mw, 24, if active { COL_ACCENT_PILL } else { COL_GLASS_PILL }, 235);
        cv.stroke_window_border(mx, my, mw, 24, if active { COL_ACCENT } else { COL_GLASS_BORDER });
        cv.draw_ui(mx + 10, my + 5, m, if active { COL_INK } else { COL_SECONDARY }, Style::Bold);
        mx += mw + 8;
    }

    // Figma Standby Mode (553:144) Hero Timepiece Card
    let unix = drivers::irq::rtc_unix_secs();
    let (yr, mo, dy, hh, mm, ss) = drivers::irq::unix_to_utc(unix);
    let hx = x + 22;
    let hy = y + 76;
    let hw = w - 44;
    cv.fill_round_rect_alpha(hx, hy, hw, 84, 0x0013_131C, 245);
    cv.stroke_window_border(hx, hy, hw, 84, COL_GLASS_BORDER);

    let mut now_buf = StackBuf::<32>::new();
    let _ = write!(now_buf, "{:02}:{:02}:{:02}", hh, mm, ss);
    cv.draw_ui(hx + 22, hy + 18, now_buf.as_str(), COL_INK, Style::LargeBold);
    cv.draw_ui(hx + 22 + ui_font::measure(now_buf.as_str(), Style::LargeBold) + 8, hy + 22, "UTC", COL_ACCENT_SOFT, Style::Bold);

    let mname = MONTHS[((mo.saturating_sub(1)) as usize).min(11)];
    let mut date_buf = StackBuf::<48>::new();
    let _ = write!(date_buf, "{} {}, {:04}  -  Kernel RTC", mname, dy, yr);
    cv.draw_ui(hx + 22, hy + 50, date_buf.as_str(), COL_SECONDARY, Style::Regular);

    // Live Standby badge pill on right of hero card (100x34 radius-10 inspired)
    cv.fill_round_rect_alpha(hx + hw - 104, hy + 25, 84, 30, COL_ACCENT_PILL, 240);
    cv.stroke_window_border(hx + hw - 104, hy + 25, 84, 30, COL_ACCENT);
    cv.draw_ui(hx + hw - 88, hy + 33, "RTC Sync", COL_INK, Style::SmallBold);

    // World Clock dark-glass rows
    let mut cy = hy + 98;
    for (city, zone, offset) in [
        ("UTC (Coordinated Universal)", "Kernel RTC", "+00:00"),
        ("Asia / Kolkata", "India Standard Time", "+05:30"),
        ("America / New York", "Eastern Time", "-05:00"),
    ] {
        cv.fill_round_rect_alpha(hx, cy, hw, 42, COL_ROW_ALT, 235);
        cv.stroke_window_border(hx, cy, hw, 42, COL_GLASS_BORDER);
        cv.draw_ui(hx + 16, cy + 7, city, COL_INK, Style::Bold);
        cv.draw_ui(hx + 16, cy + 23, zone, COL_META, Style::SmallBold);
        let ow = ui_font::measure(offset, Style::Bold);
        cv.draw_ui(hx + hw - 16 - ow, cy + 14, offset, COL_ACCENT_SOFT, Style::Bold);
        cy += 50;
    }
}

/// 1:1 macOS/iOS + Figma frosted-sidebar **Notes** window (VFS-backed `/home/lucid/notes.md`).
fn draw_notes_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    let side_w = 204;
    let tb_h = 34;
    cv.frosted_glass_rect(x, y, side_w, h, COL_GLASS_SIDEBAR, 206, 10);
    cv.fill_rect(x + side_w, y, w - side_w, h, COL_WIN_BODY);
    cv.fill_rect_alpha(x + side_w, y, w - side_w, tb_h, COL_WIN_TITLE, 245);
    cv.fill_rect(x + side_w, y + 1, 1, h - 2, COL_GLASS_BORDER);
    cv.stroke_window_border(x, y, w, h, COL_WIN_BORDER);

    cv.draw_ui(x + 16, y + 10, "Notes", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 3, true);

    // Editor toolbar pills
    let tx = x + side_w + 16;
    for (idx, lbl) in ["+ New Note", "Format", "Export"].iter().enumerate() {
        let bx = tx + (idx as i32) * 86;
        let bw = if idx == 0 { 80 } else { 68 };
        let bg = if idx == 0 { COL_ACCENT_PILL } else { COL_GLASS_PILL };
        cv.fill_round_rect_alpha(bx, y + 6, bw, 22, bg, 235);
        cv.stroke_window_border(bx, y + 6, bw, 22, if idx == 0 { COL_ACCENT } else { COL_GLASS_BORDER });
        let lw = ui_font::measure(lbl, Style::SmallBold);
        cv.draw_ui(bx + (bw - lw) / 2, y + 11, lbl, COL_INK, Style::SmallBold);
    }

    // Sidebar note cards with preview snippets
    let items = [
        ("notes.md", "Lucid OS Notes - .lbin, .llib", "Today"),
        ("README.txt", "Welcome to Lucid OS 0.11.0", "Dec 28"),
        ("os-release", "NAME=\"Lucid\" INIT=\"Gumball\"", "System"),
    ];
    let mut sy = y + 44;
    for (idx, (name, snip, tag)) in items.iter().enumerate() {
        let active = idx == 0;
        cv.fill_round_rect_alpha(x + 10, sy, side_w - 20, 48, if active { COL_ACCENT_PILL } else { COL_ROW_ALT }, 235);
        cv.stroke_window_border(x + 10, sy, side_w - 20, 48, if active { COL_ACCENT } else { COL_GLASS_BORDER });
        cv.draw_ui(x + 18, sy + 8, name, COL_INK, Style::Bold);
        let tw = ui_font::measure(tag, Style::SmallBold);
        cv.draw_ui(x + side_w - 18 - tw, sy + 9, tag, COL_META, Style::SmallBold);
        cv.draw_ui_clipped(x + 18, sy + 27, x + side_w - 18, snip, COL_SECONDARY, Style::SmallBold);
        sy += 56;
    }

    // Editorial note pane reading live VFS `/home/lucid/notes.md`
    let ex = x + side_w + 28;
    cv.draw_ui(ex, y + 50, "VFS  /home/lucid/notes.md  -  Saved locally", COL_META, Style::SmallBold);
    let mut ny = y + 76;
    let body = fs::read_file("/home/lucid/notes.md")
        .and_then(|b| core::str::from_utf8(b).ok())
        .unwrap_or("# Lucid OS Notes\n- Native formats: .lbin, .llib, .lkx\n");
    for line in body.lines() {
        if ny + 24 > y + h - 18 { break; }
        if let Some(h1) = line.strip_prefix("# ") {
            cv.draw_ui_clipped(ex, ny, x + w - 24, h1, COL_INK, Style::LargeBold);
            ny += 30;
        } else {
            cv.draw_ui_clipped(ex, ny, x + w - 24, line, COL_MENU_INK, Style::Regular);
            ny += 22;
        }
    }
}

fn present_frame() {
    unsafe { gfx::blit_buffer(&COMPOSITOR_FB.pixels, MAX_W as u32); }
}

/// macOS `.dmg`-style Proprietary `.lpk` Installer Window (`LucidStudio.lpk` -> `/Applications`).
fn draw_lpk_installer_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.fill_round_rect_alpha(x, y, w, h, COL_WIN_BODY, 250);
    cv.fill_rect(x + 1, y + 1, w - 2, TITLEBAR_H + 4, COL_WIN_TITLE);
    cv.fill_rect(x + 1, y + TITLEBAR_H + 5, w - 2, 1, COL_GLASS_BORDER);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });

    let (pkg, prog) = crate::sysapi::appmgr::active_lpk();
    let mut title_buf = StackBuf::<64>::new();
    let _ = write!(title_buf, "{}  -  Mounted at {}", pkg.pkg_file, pkg.volume_mount);
    cv.draw_ui(x + 16, y + 8, title_buf.as_str(), COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 2, focused);

    // Subtle brushed installer canvas (like a macOS DMG drag-to-Applications sheet)
    let stage_x = x + 22;
    let stage_y = y + 48;
    let stage_w = w - 44;
    let stage_h = 196;
    cv.fill_round_rect_alpha(stage_x, stage_y, stage_w, stage_h, 0x0011_1118, 240);
    cv.stroke_window_border(stage_x, stage_y, stage_w, stage_h, COL_GLASS_BORDER);

    let (px, py, pressed) = pointer_state();

    // Left drop source: Proprietary .lap bundle card
    let left_x = stage_x + 48;
    let left_y = stage_y + 34;
    let left_hot = pt_in(px, py, left_x, left_y, 154, 128);
    cv.fill_round_rect_alpha(left_x, left_y, 154, 128, if left_hot { COL_ACCENT_PILL } else { COL_ROW_ALT }, 235);
    cv.stroke_window_border(left_x, left_y, 154, 128, if left_hot { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.draw_icon_scaled(left_x + 49, left_y + 18, 56, AppIcon::Modules);
    let lw1 = ui_font::measure(pkg.bundle_file, Style::Bold);
    cv.draw_ui(left_x + (154 - lw1) / 2, left_y + 84, pkg.bundle_file, COL_INK, Style::Bold);
    let mut vbuf = StackBuf::<32>::new();
    let _ = write!(vbuf, "v{}  |  {}.{} MB", pkg.version, pkg.size_mb_x10 / 10, pkg.size_mb_x10 % 10);
    let vw = ui_font::measure(vbuf.as_str(), Style::SmallBold);
    cv.draw_ui(left_x + (154 - vw) / 2, left_y + 104, vbuf.as_str(), COL_SECONDARY, Style::SmallBold);

    // Center: Crisp violet directional arrow (Drag to Applications)
    let mid_x = stage_x + stage_w / 2;
    let mid_y = stage_y + stage_h / 2 - 4;
    cv.fill_rect(mid_x - 32, mid_y - 2, 54, 4, COL_ACCENT_SOFT);
    for step in 0..10i32 {
        cv.fill_rect(mid_x + 22 - step, mid_y - step, 2, step * 2 + 1, COL_ACCENT_SOFT);
    }
    let hint = if pkg.installed { "Installed" } else { "Drag to install" };
    let hw = ui_font::measure(hint, Style::SmallBold);
    cv.draw_ui(mid_x - hw / 2, mid_y + 22, hint, if pkg.installed { COL_LIVE } else { COL_META }, Style::SmallBold);

    // Right drop target: /Applications folder
    let right_x = stage_x + stage_w - 48 - 154;
    let right_y = stage_y + 34;
    let right_hot = pt_in(px, py, right_x, right_y, 154, 128);
    cv.fill_round_rect_alpha(right_x, right_y, 154, 128, if right_hot || pkg.installed { COL_ACCENT_PILL } else { COL_ROW_ALT }, 235);
    cv.stroke_window_border(right_x, right_y, 154, 128, if pkg.installed { COL_LIVE } else if right_hot { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.draw_icon_scaled(right_x + 49, right_y + 18, 56, AppIcon::Files);
    let app_lbl = "Applications";
    let aw = ui_font::measure(app_lbl, Style::Bold);
    cv.draw_ui(right_x + (154 - aw) / 2, right_y + 84, app_lbl, COL_INK, Style::Bold);
    let path_lbl = "/Applications";
    let pw = ui_font::measure(path_lbl, Style::SmallBold);
    cv.draw_ui(right_x + (154 - pw) / 2, right_y + 104, path_lbl, COL_SECONDARY, Style::SmallBold);

    // Bottom proprietary code-signature & action bar
    let by = stage_y + stage_h + 16;
    let mut sig = StackBuf::<80>::new();
    let _ = write!(sig, "Signature: {}  |  {} (Closed-Source)", pkg.sig_fingerprint, pkg.publisher);
    cv.draw_ui_clipped(stage_x, by + 2, stage_x + stage_w - 156, sig.as_str(), COL_SECONDARY, Style::SmallBold);

    // Progress bar when installing or installed
    let bar_w = stage_w - 168;
    cv.fill_round_rect_alpha(stage_x, by + 24, bar_w, 8, COL_GLASS_PILL, 230);
    if prog > 0 {
        let fw = ((bar_w as u32 * prog as u32) / 100).max(10) as i32;
        cv.fill_round_rect_alpha(stage_x, by + 24, fw, 8, if prog >= 100 { COL_LIVE } else { COL_ACCENT }, 255);
    }

    // Install / Installed button
    let btn_w = 148;
    let btn_x = stage_x + stage_w - btn_w;
    let btn_y = by + 4;
    let btn_hot = pt_in(px, py, btn_x, btn_y, btn_w, 32);
    let btn_bg = if pkg.installed {
        0x001E_402B
    } else if btn_hot && pressed {
        0x005B_3EE0
    } else if btn_hot {
        0x008A_6DFF
    } else {
        COL_ACCENT
    };
    let btn_bd = if pkg.installed { COL_LIVE } else { COL_ACCENT_SOFT };
    cv.fill_round_rect_alpha(btn_x, btn_y, btn_w, 32, btn_bg, 255);
    cv.stroke_window_border(btn_x, btn_y, btn_w, 32, btn_bd);
    let cta = if pkg.installed { "Installed" } else { "Install .lap" };
    let cw = ui_font::measure(cta, Style::Bold);
    cv.draw_ui(btn_x + (btn_w - cw) / 2, btn_y + 9, cta, COL_INK, Style::Bold);
}

/// Proprietary Lucid App Manager Window (lists installed `.lap` bundles & `.lpk` packages).
fn draw_appmgr_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.fill_round_rect_alpha(x, y, w, h, COL_WIN_BODY, 250);
    cv.fill_rect(x + 1, y + 1, w - 2, TITLEBAR_H + 4, COL_WIN_TITLE);
    cv.fill_rect(x + 1, y + TITLEBAR_H + 5, w - 2, 1, COL_GLASS_BORDER);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });

    cv.draw_ui(x + 16, y + 8, "Lucid App Manager  -  Proprietary .lap / .lpk", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 2, focused);

    let cx = x + 20;
    let cw = w - 40;
    let mut hdr = StackBuf::<80>::new();
    let _ = write!(
        hdr,
        "{} installed .lap bundles  |  Foreign Linux/macOS apps blocked by policy",
        crate::sysapi::appmgr::installed_count()
    );
    cv.draw_ui(cx, y + 46, hdr.as_str(), COL_SECONDARY, Style::Regular);

    // Column headers
    let mut ry = y + 74;
    cv.fill_rect(cx, ry, cw, 22, COL_ROW_ALT);
    cv.fill_rect(cx, ry + 22, cw, 1, COL_GLASS_BORDER);
    cv.draw_ui(cx + 10, ry + 5, "Bundle (.lap)", COL_MENU_INK, Style::SmallBold);
    cv.draw_ui(cx + 190, ry + 5, "Bundle ID", COL_MENU_INK, Style::SmallBold);
    cv.draw_ui(cx + 370, ry + 5, "Version", COL_MENU_INK, Style::SmallBold);
    cv.draw_ui(cx + 455, ry + 5, "Size", COL_MENU_INK, Style::SmallBold);
    cv.draw_ui(cx + 545, ry + 5, "Signature", COL_MENU_INK, Style::SmallBold);
    ry += 26;

    let apps = crate::sysapi::appmgr::snapshot_apps();
    let mut row_i = 0usize;
    for app in apps.iter() {
        if !app.installed { continue; }
        if ry + 24 > y + h - 42 { break; }
        if row_i % 2 == 1 {
            cv.fill_rect(cx, ry - 2, cw, 22, COL_ROW_ALT);
        }
        cv.draw_ui_clipped(cx + 10, ry + 2, cx + 182, app.bundle_file, COL_INK, Style::Bold);
        cv.draw_ui_clipped(cx + 190, ry + 2, cx + 362, app.bundle_id, COL_SECONDARY, Style::Regular);
        cv.draw_ui(cx + 370, ry + 2, app.version, COL_META, Style::Regular);
        let mut sbuf = StackBuf::<16>::new();
        let _ = write!(sbuf, "{}.{} MB", app.size_mb_x10 / 10, app.size_mb_x10 % 10);
        cv.draw_mono_clipped(cx + 455, ry + 3, cx + 538, sbuf.as_str(), COL_META);
        cv.draw_ui(cx + 545, ry + 2, if app.verified { "Verified" } else { "Blocked" }, COL_LIVE, Style::SmallBold);
        ry += 23;
        row_i += 1;
    }

    let fy = y + h - 30;
    cv.fill_rect(x + 1, fy - 6, w - 2, 1, COL_GLASS_BORDER);
    cv.draw_ui(cx, fy + 2, "CLI: lpm list | lpm install LucidStudio.lpk | lpm remove LucidStudio.lap", COL_META, Style::SmallBold);
}

pub fn launch_lpk_installer() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((26 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_lpk_installer_window(&mut cv, 310, 174 + dy, 660, 322, true);
        draw_topbar(&mut cv, "Lucid Installer", &["Package", "Verify", "Window"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Modules), false, 0);
        let (px, py, _) = pointer_state();
        cv.draw_cursor(px, py);
        present_frame();
        if step < frames { pace_frame(14); }
    }
}

pub fn launch_app_manager() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((26 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_appmgr_window(&mut cv, 260, 114 + dy, 760, 444, true);
        draw_topbar(&mut cv, "App Manager", &["Bundles", "Packages", "Security"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Modules), false, 0);
        let (px, py, _) = pointer_state();
        cv.draw_cursor(px, py);
        present_frame();
        if step < frames { pace_frame(14); }
    }
}

pub fn launch_desktop() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 6u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let top_off = -((((TOPBAR_H as u32) * (256 - t)) >> 8) as i32);
        let bot_off = (((TASKBAR_H as u32) * (256 - t)) >> 8) as i32;
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_topbar(&mut cv, "Lucid", &[], top_off);
        draw_taskbar(&mut cv, None, false, bot_off);
        cv.draw_cursor(640, 360);
        present_frame();
        if step < frames { pace_frame(16); }
    }
}

pub fn launch_launchpad() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 6u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_launchpad_overlay(&mut cv, t);
        draw_topbar(&mut cv, "Launchpad", &[], 0);
        draw_taskbar(&mut cv, None, true, 0);
        cv.draw_cursor(640, 360);
        present_frame();
        if step < frames { pace_frame(16); }
    }
}

pub fn launch_files() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((28 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_files_window(&mut cv, 260, 84 + dy, 760, 504, true);
        draw_topbar(&mut cv, "Files", &["File", "Edit", "View", "Go", "Window"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Files), false, 0);
        let (px, py, _) = pointer_state();
        cv.draw_cursor(px, py);
        present_frame();
        if step < frames { pace_frame(14); }
    }
}

pub fn launch_prism() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((28 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_prism_window(&mut cv, 230, 88 + dy, 820, 488, true);
        draw_topbar(&mut cv, "Prism", &["File", "Edit", "View", "History", "Window"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Prism), false, 0);
        let (px, py, _) = pointer_state();
        cv.draw_cursor(px, py);
        present_frame();
        if step < frames { pace_frame(14); }
    }
}

pub fn launch_settings() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((26 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_settings_window(&mut cv, 248, 108 + dy, 784, 424, true);
        draw_topbar(&mut cv, "Settings", &["View", "Window", "Help"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Settings), false, 0);
        cv.draw_cursor(640, 360);
        present_frame();
        if step < frames { pace_frame(14); }
    }
}

pub fn launch_media() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((26 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_media_window(&mut cv, 340, 146 + dy, 600, 278);
        draw_topbar(&mut cv, "Media", &["Playback", "Library", "Window"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Media), false, 0);
        present_frame();
        if step < frames { pace_frame(14); }
    }
}

pub fn launch_calculator() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((26 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_calculator_window(&mut cv, 470, 104 + dy, 340, 382);
        draw_topbar(&mut cv, "Calculator", &["Mode", "Edit", "View"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Calculator), false, 0);
        present_frame();
        if step < frames { pace_frame(14); }
    }
}

pub fn launch_clock() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((26 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_clock_window(&mut cv, 340, 116 + dy, 600, 344);
        draw_topbar(&mut cv, "Clock", &["Timer", "Stopwatch", "Alarms"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Clock), false, 0);
        present_frame();
        if step < frames { pace_frame(14); }
    }
}

pub fn launch_notes() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((26 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_notes_window(&mut cv, 260, 128 + dy, 760, 412);
        draw_topbar(&mut cv, "Notes", &["File", "Edit", "Format", "View"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Notes), false, 0);
        present_frame();
        if step < frames { pace_frame(14); }
    }
}

// 64-step integer cosine table (cos(2*pi*i/64) * 256) for no_std orbital animation
const COS64: [i32; 64] = [
    256, 255, 251, 245, 237, 226, 213, 198,
    181, 162, 142, 121,  98,  74,  50,  25,
      0, -25, -50, -74, -98,-121,-142,-162,
   -181,-198,-213,-226,-237,-245,-251,-255,
   -256,-255,-251,-245,-237,-226,-213,-198,
   -181,-162,-142,-121, -98, -74, -50, -25,
      0,  25,  50,  74,  98, 121, 142, 162,
    181, 198, 213, 226, 237, 245, 251, 255,
];

#[inline]
fn isqrt_u32(n: u32) -> u32 {
    if n == 0 { return 0; }
    let mut x = n;
    let mut y = (x + 1) >> 1;
    while y < x {
        x = y;
        y = (x + n / x) >> 1;
    }
    x
}

/// Real antialiased 40x38 Figma `Moonwhite 1` sprite (zero 2x pixel doubling).
fn draw_moon_hero(cv: &mut Canvas, x: i32, y: i32, col: u32) {
    for row in 0..MOON_HERO_H {
        for col_i in 0..MOON_HERO_W {
            let a = MOON_HERO[row * MOON_HERO_W + col_i];
            if a != 0 {
                cv.blend_px4(x + col_i as i32, y + row as i32, col, a);
            }
        }
    }
}

/// Antialiased SDF ring (16x fixed-point radial distance).
fn draw_ring_px(cv: &mut Canvas, cx: i32, cy: i32, r: i32, thickness: i32, col: u32, alpha: u32) {
    let r_out = r + thickness + 2;
    let r_mid16 = r * 16 + thickness * 8;
    let half_t16 = thickness * 8;
    for dy in -r_out..=r_out {
        for dx in -r_out..=r_out {
            let dist = isqrt_u32(((dx * 16) * (dx * 16) + (dy * 16) * (dy * 16)) as u32) as i32;
            let edge = (dist - r_mid16).abs();
            let cov = (half_t16 + 12 - edge).clamp(0, 16) as u32;
            if cov > 0 {
                cv.blend_px(cx + dx, cy + dy, col, (alpha * cov) >> 4);
            }
        }
    }
}

/// Antialiased SDF filled disc (16x fixed-point radial distance).
fn draw_filled_disc(cv: &mut Canvas, cx: i32, cy: i32, r: i32, col: u32, alpha: u32) {
    let r16 = r * 16;
    let bound = r + 1;
    for dy in -bound..=bound {
        for dx in -bound..=bound {
            let dist = isqrt_u32(((dx * 16) * (dx * 16) + (dy * 16) * (dy * 16)) as u32) as i32;
            let cov = (r16 + 8 - dist).clamp(0, 16) as u32;
            if cov > 0 {
                cv.blend_px(cx + dx, cy + dy, col, (alpha * cov) >> 4);
            }
        }
    }
}

/// Boot Animation 1 — 1:1 Figma `iPhone 14 - Boot Animation` (`125:395` / `125:760`):
/// Pure `#000000` ground, centered `MOON_HERO`, and the exact `308x57` (`r=25`) pill track
/// with the `#D9D9D9` (`82x39`) capsule gliding smoothly via `ease_figma`.
fn draw_pill_capsule(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
    let rad = h / 2;
    let cx_l = x + rad;
    let cx_r = x + w - rad;
    let cy = y + rad;
    let r16 = rad * 16 - 4;
    for py in y..(y + h) {
        for px in x..(x + w) {
            let cx_c = px.clamp(cx_l, cx_r);
            let dx = (px - cx_c) * 16;
            let dy = (py - cy) * 16;
            let dist = isqrt_u32((dx * dx + dy * dy) as u32) as i32;
            let cov = (r16 + 8 - dist).clamp(0, 16) as u32;
            if cov > 0 {
                cv.blend_px(px, py, col, (alpha * cov) >> 4);
            }
        }
    }
}

fn draw_pill_outline(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
    let rad = h / 2;
    let cx_l = x + rad;
    let cx_r = x + w - rad;
    let cy = y + rad;
    let r16 = rad * 16 - 8;
    for py in y..(y + h) {
        for px in x..(x + w) {
            let cx_c = px.clamp(cx_l, cx_r);
            let dx = (px - cx_c) * 16;
            let dy = (py - cy) * 16;
            let dist = isqrt_u32((dx * dx + dy * dy) as u32) as i32;
            let delta = (dist - r16).abs();
            if delta < 16 {
                let a = (alpha * ((16 - delta) as u32)) >> 4;
                cv.blend_px(px, py, col, a);
            }
        }
    }
}

pub fn launch_boot_animation() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 18u32 } else { 1u32 };

    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let mut cv = Canvas {
            w: (fb.width as i32).min(MAX_W as i32),
            h: (fb.height as i32).min(MAX_H as i32),
            corners: cfg.corners,
        };
        // Exact Figma 125:395 pure black ground
        cv.fill_rect(0, 0, cv.w, cv.h, 0x0000_0000);

        let cx = cv.w / 2;
        let cy = cv.h / 2;

        // Centered Figma Moonwhite 1 mark above the pill bar
        draw_moon_hero(&mut cv, cx - (MOON_HERO_W as i32) / 2, cy - 86, COL_INK);

        // Exact Figma 125:395 pill track (308x57) + sliding #D9D9D9 capsule (82x39)
        let track_w = 308;
        let track_h = 56;
        let tx = cx - track_w / 2;
        let ty = cy - 10;
        draw_pill_capsule(&mut cv, tx, ty, track_w, track_h, 0x0012_1216, 255);
        draw_pill_outline(&mut cv, tx, ty, track_w, track_h, 0x0034_343E, 255);

        let cap_w = 82;
        let cap_h = 38;
        let travel = track_w - cap_w - 18;
        let cap_x = tx + 9 + (((travel as u32) * t) >> 8) as i32;
        let cap_y = ty + (track_h - cap_h) / 2;
        draw_pill_capsule(&mut cv, cap_x, cap_y, cap_w, cap_h, 0x00D9_D9D9, 255);

        present_frame();
        if step < frames { pace_frame(28); }
    }
}

/// Boot Animation 2 — 1:1 Figma `iPhone 14 - Textstart` (`125:514` -> `125:395`):
/// Pure `#000000` ground with kinetic `MOON_HERO` + `LucidOS` wordmark glide.
pub fn launch_boot_animation_textstart() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 12u32 } else { 1u32 };

    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let mut cv = Canvas {
            w: (fb.width as i32).min(MAX_W as i32),
            h: (fb.height as i32).min(MAX_H as i32),
            corners: cfg.corners,
        };
        cv.fill_rect(0, 0, cv.w, cv.h, 0x0000_0000);

        let cx = cv.w / 2;
        let cy = cv.h / 2;
        let slide = (((42 * (256 - t)) >> 8) as i32);
        let title = "LucidOS";
        let tw = ui_font::measure(title, Style::LargeBold);
        let mw = MOON_HERO_W as i32;
        let total_w = mw + 16 + tw;
        let x0 = cx - total_w / 2;
        draw_moon_hero(&mut cv, x0 - slide / 2, cy - (MOON_HERO_H as i32) / 2 - 2, COL_INK);
        cv.draw_ui(x0 + mw + 16 + slide / 2, cy - 10, title, COL_INK, Style::LargeBold);

        present_frame();
        if step < frames { pace_frame(24); }
    }
}

/// 1:1 Figma OOBE Renderer (`125:1252` Setupstart -> `125:1422` Setupwifi -> `125:1555` Activation):
/// Exact `#C7B9FF` soft periwinkle canvas, `#000000` black headings, `#D275CE` orchid pills,
/// and live hover/press states.
fn draw_oobe_stage(cv: &mut Canvas, stage: u32, spin_step: u32) {
    // Exact Figma OOBE periwinkle canvas #C7B9FF
    cv.fill_rect(0, 0, cv.w, cv.h, 0x00C7_B9FF);

    // Subtle soft ambient lavender-pink radial clouds matching Figma Star 15 / Star 16
    draw_filled_disc(cv, 140, 120, 210, 0x00D8_C2FF, 70);
    draw_filled_disc(cv, cv.w - 150, cv.h - 110, 230, 0x00DE_AEFF, 75);

    let cx = cv.w / 2;
    let cy = cv.h / 2;
    let (px, py, pressed) = pointer_state();

    // Subtle top progress indicator (3 stages: Welcome -> Wi-Fi -> Activation)
    for i in 0..3i32 {
        let dot_x = cx - 28 + i * 28;
        let col = if i as u32 == stage { 0x0016_1224 } else { 0x009B_8AD6 };
        draw_filled_disc(cv, dot_x, 42, if i as u32 == stage { 5 } else { 4 }, col, 255);
    }

    match stage {
        0 => {
            // Stage 0: Figma 125:1252 (Setupstart) + com.cosmos.setup Welcome
            draw_moon_hero(cv, cx - (MOON_HERO_W as i32) / 2, cy - 150, 0x0016_1224);

            let h1 = "Let's set up your device";
            let h1w = ui_font::measure(h1, Style::LargeBold);
            cv.draw_ui(cx - h1w / 2, cy - 84, h1, 0x0000_0000, Style::LargeBold);

            let sub = "Running LucidOS 0.11.0  -  Your desktop. Your pace.";
            let sw = ui_font::measure(sub, Style::Regular);
            cv.draw_ui(cx - sw / 2, cy - 52, sub, 0x002E_2647, Style::Regular);

            // Exact Figma #D275CE pill button (288x52)
            let bx = cx - 144;
            let by = cy + 20;
            let hot = pt_in(px, py, bx, by, 288, 52);
            let pill_col = if hot && pressed { 0x00B8_5CB4 } else if hot { 0x00DF_84DB } else { 0x00D2_75CE };
            draw_pill_capsule(cv, bx, by, 288, 52, pill_col, 255);
            if hot {
                draw_pill_outline(cv, bx, by, 288, 52, 0x00FF_FFFF, 180);
            }
            let cta = "Let's start!";
            let cw = ui_font::measure(cta, Style::Bold);
            cv.draw_ui(cx - cw / 2, by + 18, cta, COL_INK, Style::Bold);
        }
        1 => {
            // Stage 1: Figma 125:1422 (Setupwifi)
            let h1 = "Connect to Wi-Fi";
            let h1w = ui_font::measure(h1, Style::LargeBold);
            cv.draw_ui(cx - h1w / 2, cy - 134, h1, 0x0000_0000, Style::LargeBold);

            let sub = "Choose a network to get your device online.";
            let sw = ui_font::measure(sub, Style::Regular);
            cv.draw_ui(cx - sw / 2, cy - 102, sub, 0x002E_2647, Style::Regular);

            // Primary #D275CE LucidWi-Fi pill (288x52)
            let bx = cx - 144;
            let by = cy - 42;
            let hot = pt_in(px, py, bx, by, 288, 52);
            let pill_col = if hot && pressed { 0x00B8_5CB4 } else if hot { 0x00DF_84DB } else { 0x00D2_75CE };
            draw_pill_capsule(cv, bx, by, 288, 52, pill_col, 255);
            if hot {
                draw_pill_outline(cv, bx, by, 288, 52, 0x00FF_FFFF, 180);
            }
            // Crisp Wi-Fi bars inside pill
            cv.fill_rect(bx + 28, by + 29, 3, 5, COL_INK);
            cv.fill_rect(bx + 33, by + 25, 3, 9, COL_INK);
            cv.fill_rect(bx + 38, by + 21, 3, 13, COL_INK);
            let net1 = "LucidWi-Fi";
            let n1w = ui_font::measure(net1, Style::Bold);
            cv.draw_ui(cx - n1w / 2, by + 18, net1, COL_INK, Style::Bold);

            // Secondary network pill (LucidAP.NET from Kiwi Setup 2)
            let by2 = by + 66;
            draw_pill_capsule(cv, bx, by2, 288, 46, 0x00B6_A5F5, 255);
            draw_pill_outline(cv, bx, by2, 288, 46, 0x0091_7DD9, 255);
            let net2 = "LucidAP.NET";
            let n2w = ui_font::measure(net2, Style::Regular);
            cv.draw_ui(cx - n2w / 2, by2 + 15, net2, 0x0016_1224, Style::Regular);

            // Offline option
            let off = "Set up offline";
            let ow = ui_font::measure(off, Style::Bold);
            cv.draw_ui(cx - ow / 2, by2 + 68, off, 0x002E_2647, Style::Bold);
        }
        _ => {
            // Stage 2: Figma 125:1555 (Activation)
            let h1 = "Verifying and activating device...";
            let h1w = ui_font::measure(h1, Style::LargeBold);
            cv.draw_ui(cx - h1w / 2, cy - 110, h1, 0x0000_0000, Style::LargeBold);

            let sub = "Configuring lucid@gumball and cosmosOS Violet desktop";
            let sw = ui_font::measure(sub, Style::Regular);
            cv.draw_ui(cx - sw / 2, cy - 78, sub, 0x002E_2647, Style::Regular);

            // Smooth orbital activation spinner
            draw_ring_px(cv, cx, cy + 28, 34, 3, 0x00A8_96EB, 255);
            let start_idx = ((spin_step * 5) as usize) & 63;
            for k in 0..18usize {
                let idx = (start_idx + k) & 63;
                let px_s = cx + (35 * COS64[idx]) / 256;
                let py_s = cy + 28 + (35 * COS64[(idx + 48) & 63]) / 256;
                draw_filled_disc(cv, px_s, py_s, 3, 0x00D2_75CE, 255);
            }
        }
    }

    cv.draw_cursor(px, py);
}

pub fn launch_oobe() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    set_pointer(640, 406, false);
    let mut cv = Canvas {
        w: (fb.width as i32).min(MAX_W as i32),
        h: (fb.height as i32).min(MAX_H as i32),
        corners: cfg.corners,
    };
    draw_oobe_stage(&mut cv, 0, 0);
    present_frame();
}

/// Interactive Desktop Session State for real cursor-moving, hovering, and clicking demo.
#[derive(Clone, Copy)]
struct DemoState {
    active_app: Option<AppIcon>,
    launchpad_open: bool,
    oobe_stage: Option<u32>,
    oobe_spin: u32,
}

fn render_demo_frame(st: &DemoState, open_t: u32) {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let mut cv = Canvas {
        w: (fb.width as i32).min(MAX_W as i32),
        h: (fb.height as i32).min(MAX_H as i32),
        corners: cfg.corners,
    };

    if let Some(stage) = st.oobe_stage {
        draw_oobe_stage(&mut cv, stage, st.oobe_spin);
        present_frame();
        return;
    }

    cv.draw_alpine_wallpaper();
    let dy = (((26 * (256 - open_t)) >> 8) as i32);

    if st.launchpad_open {
        draw_launchpad_overlay(&mut cv, open_t);
        draw_topbar(&mut cv, "Launchpad", &[], 0);
        draw_taskbar(&mut cv, None, true, 0);
    } else {
        match st.active_app {
            None => {
                draw_topbar(&mut cv, "Lucid", &[], 0);
                draw_taskbar(&mut cv, None, false, 0);
            }
            Some(AppIcon::Files) => {
                draw_files_window(&mut cv, 260, 84 + dy, 760, 504, true);
                draw_topbar(&mut cv, "Files", &["File", "Edit", "View", "Go", "Window"], 0);
                draw_taskbar(&mut cv, Some(AppIcon::Files), false, 0);
            }
            Some(AppIcon::Prism) => {
                draw_prism_window(&mut cv, 230, 88 + dy, 820, 488, true);
                draw_topbar(&mut cv, "Prism", &["File", "Edit", "View", "History", "Window"], 0);
                draw_taskbar(&mut cv, Some(AppIcon::Prism), false, 0);
            }
            Some(AppIcon::Calculator) => {
                draw_calculator_window(&mut cv, 460, 108 + dy, 360, 344 + 88);
                draw_topbar(&mut cv, "Calculator", &["Mode", "Edit", "View"], 0);
                draw_taskbar(&mut cv, Some(AppIcon::Calculator), false, 0);
            }
            Some(AppIcon::Media) => {
                draw_media_window(&mut cv, 340, 150 + dy, 600, 276);
                draw_topbar(&mut cv, "Media", &["Playback", "Library", "Window"], 0);
                draw_taskbar(&mut cv, Some(AppIcon::Media), false, 0);
            }
            Some(AppIcon::Clock) => {
                draw_clock_window(&mut cv, 360, 154 + dy, 560, 286);
                draw_topbar(&mut cv, "Clock", &["Timer", "Stopwatch", "Alarms"], 0);
                draw_taskbar(&mut cv, Some(AppIcon::Clock), false, 0);
            }
            Some(AppIcon::Notes) => {
                draw_notes_window(&mut cv, 260, 128 + dy, 760, 412);
                draw_topbar(&mut cv, "Notes", &["File", "Edit", "Format", "View"], 0);
                draw_taskbar(&mut cv, Some(AppIcon::Notes), false, 0);
            }
            Some(AppIcon::Settings) => {
                draw_settings_window(&mut cv, 286, 114 + dy, 708, 434, true);
                draw_topbar(&mut cv, "Settings", &["View", "Window", "Help"], 0);
                draw_taskbar(&mut cv, Some(AppIcon::Settings), false, 0);
            }
            _ => {
                draw_topbar(&mut cv, "Lucid", &[], 0);
                draw_taskbar(&mut cv, st.active_app, false, 0);
            }
        }
    }

    let (px, py, _) = pointer_state();
    cv.draw_cursor(px, py);
    present_frame();
}

fn demo_glide(st: &DemoState, tx: i32, ty: i32, steps: u32) {
    let (sx, sy, _) = pointer_state();
    for step in 1..=steps {
        let t = ease_figma(step, steps);
        let nx = sx + (((tx - sx) * (t as i32)) >> 8);
        let ny = sy + (((ty - sy) * (t as i32)) >> 8);
        set_pointer(nx, ny, false);
        render_demo_frame(st, 256);
        pace_frame(24);
    }
}

fn demo_click(st: &DemoState, tx: i32, ty: i32) {
    demo_glide(st, tx, ty, 10);
    set_pointer(tx, ty, true);
    render_demo_frame(st, 256);
    pace_frame(95);
    set_pointer(tx, ty, false);
    render_demo_frame(st, 256);
    pace_frame(55);
}

fn demo_animate_open(st: &DemoState) {
    for step in 1..=5u32 {
        render_demo_frame(st, ease_figma(step, 5));
        pace_frame(20);
    }
}

fn demo_shot(name: &str) {
    crate::kprintln!("[walkthrough:shot] {}", name);
    pace_frame(420);
}

/// Continuous interactive cursor-driven walkthrough of the entire Lucid OS desktop.
/// Glides the real cursor, triggers hover/press states, clicks OOBE pills, taskbar icons,
/// Launchpad apps, window close buttons, and Settings wallpaper/corner toggles.
pub fn run_interactive_walkthrough() {
    // 1. Figma Boot Animation 1 (125:395 sliding capsule) & 2 (125:514 Textstart)
    launch_boot_animation();
    demo_shot("02-bootanim-figma-pill");
    launch_boot_animation_textstart();
    demo_shot("03-bootanim-textstart");

    // 2. Interactive 1:1 Figma OOBE (#C7B9FF + #D275CE pills)
    set_pointer(420, 260, false);
    let mut st = DemoState { active_app: None, launchpad_open: false, oobe_stage: Some(0), oobe_spin: 0 };
    render_demo_frame(&st, 256);
    pace_frame(240);
    demo_glide(&st, 640, 406, 12); // Hover "Let's start!"
    demo_shot("04-oobe-welcome");
    demo_click(&st, 640, 406);     // Click "Let's start!"

    // Stage 1: Connect to Wi-Fi
    st.oobe_stage = Some(1);
    render_demo_frame(&st, 256);
    pace_frame(160);
    demo_glide(&st, 640, 344, 10); // Hover "LucidWi-Fi"
    demo_shot("05-oobe-wifi");
    demo_click(&st, 640, 344);     // Click "LucidWi-Fi"

    // Stage 2: Activation spinner
    st.oobe_stage = Some(2);
    for sp in 0..10u32 {
        st.oobe_spin = sp;
        render_demo_frame(&st, 256);
        if sp == 5 { demo_shot("06-oobe-activating"); }
        pace_frame(45);
    }

    // 3. Enter Desktop (cosmosOS Violet)
    st.oobe_stage = None;
    set_pointer(640, 360, false);
    launch_desktop();
    demo_shot("07-desktop-violet");

    // Taskbar slot centers (group_w = 272 -> x0 = 504):
    // Moon = 520, Files = 567, Prism = 605, Terminal = 643, Monitor = 681, Modules = 719, Settings = 757
    let tb_y = TASKBAR_Y + 22;

    // 4. Click Files icon on taskbar -> opens Files ALONE -> hover/click red X to close
    demo_click(&st, 567, tb_y);
    st.active_app = Some(AppIcon::Files);
    demo_animate_open(&st);
    demo_glide(&st, 560, 440, 8); // Glide over image/video previews
    demo_shot("08-files-standalone");
    demo_click(&st, 1002, 98);    // Hover & click Files close 'X' (turns red!)
    st.active_app = None;
    render_demo_frame(&st, 256);
    pace_frame(160);

    // 5. Click Prism icon on taskbar -> opens Prism ALONE -> hover/click red X to close
    demo_click(&st, 605, tb_y);
    st.active_app = Some(AppIcon::Prism);
    demo_animate_open(&st);
    demo_glide(&st, 640, 290, 8);
    demo_shot("09-prism-standalone");
    demo_click(&st, 1032, 102);   // Close Prism
    st.active_app = None;
    render_demo_frame(&st, 256);
    pace_frame(160);

    // 6. Click Moon Launchpad button -> hover & click Calculator
    demo_click(&st, 520, tb_y);
    st.launchpad_open = true;
    demo_animate_open(&st);
    // Calculator is row 1, col 2 -> x = 310 + 2*132 + 66 = 640, y = 122 + 112 + 28 = 262
    demo_glide(&st, 640, 262, 10);
    demo_shot("10-launchpad-hover");
    demo_click(&st, 640, 262);
    st.launchpad_open = false;
    st.active_app = Some(AppIcon::Calculator);
    demo_animate_open(&st);
    demo_shot("11-calculator");
    demo_click(&st, 802, 122);    // Close Calculator
    st.active_app = None;
    render_demo_frame(&st, 256);
    pace_frame(120);

    // 7. Click Settings on taskbar -> click Obsidian wallpaper card -> click Sharp corners -> back to Violet/Rounded
    demo_click(&st, 757, tb_y);
    st.active_app = Some(AppIcon::Settings);
    demo_animate_open(&st);
    demo_shot("12-settings-violet");

    // Settings Wallpaper Obsidian card center: seg_x = 286 + 152 + 20 + (708-152-40) - 156 = 818, sx = 898 -> center (936, 226)
    demo_click(&st, 936, 226);
    set_wallpaper(WallpaperKind::Obsidian);
    render_demo_frame(&st, 256);
    demo_shot("13-settings-obsidian");

    // Settings Sharp corners button center: (936, 179)
    demo_click(&st, 936, 179);
    set_corners(CornerStyle::Sharp);
    render_demo_frame(&st, 256);
    demo_shot("14-settings-sharp");

    // Restore Violet & Rounded, then close Settings
    demo_click(&st, 856, 226);
    set_wallpaper(WallpaperKind::Violet);
    set_corners(CornerStyle::Rounded);
    render_demo_frame(&st, 256);
    pace_frame(140);
    demo_click(&st, 976, 128);    // Close Settings
    st.active_app = None;
    render_demo_frame(&st, 256);
    pace_frame(200);

    // 7b. Interactive macOS .dmg-style .lpk Installer (LucidStudio.lpk -> /Applications/LucidStudio.lap)
    let _ = crate::sysapi::appmgr::mount_lpk("LucidStudio.lpk");
    set_pointer(640, 360, false);
    launch_lpk_installer();
    // Glide cursor to "Install .lap" button at (310 + 22 + 616 - 74 = 874, 174 + 48 + 196 + 16 + 20 = 454)
    for step in 1..=10u32 {
        let t = ease_figma(step, 10);
        let nx = 640 + (((874 - 640) * (t as i32)) >> 8);
        let ny = 360 + (((454 - 360) * (t as i32)) >> 8);
        set_pointer(nx, ny, false);
        let Some(fb) = gfx::info() else { break };
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: config().corners };
        cv.draw_alpine_wallpaper();
        draw_lpk_installer_window(&mut cv, 310, 174, 660, 322, true);
        draw_topbar(&mut cv, "Lucid Installer", &["Package", "Verify", "Window"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Modules), false, 0);
        cv.draw_cursor(nx, ny);
        present_frame();
        pace_frame(20);
    }
    demo_shot("14b-lpk-installer");
    set_pointer(874, 454, true);
    let _ = crate::sysapi::appmgr::install_lpk("LucidStudio.lpk");
    for pct in [25u8, 55, 85, 100] {
        crate::sysapi::appmgr::set_install_progress(pct);
        set_pointer(874, 454, pct < 50);
        if let Some(fb) = gfx::info() {
            let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: config().corners };
            cv.draw_alpine_wallpaper();
            draw_lpk_installer_window(&mut cv, 310, 174, 660, 322, true);
            draw_topbar(&mut cv, "Lucid Installer", &["Package", "Verify", "Window"], 0);
            draw_taskbar(&mut cv, Some(AppIcon::Modules), false, 0);
            cv.draw_cursor(874, 454);
            present_frame();
        }
        pace_frame(45);
    }
    demo_shot("14c-lpk-installed");

    // 8. Apple iTunes / DFU-style Recovery Mode
    launch_recovery_mode();
    demo_shot("15-recovery-dfu");
}

/// Apple iTunes / DFU-style Recovery Mode (`gfx::compositor::render_recovery_mode`).
///
/// Minimalist pure-black `#000000` restore screen:
/// - Centered `lucid.os/restore` support URL in crisp `Lucid Sans`
/// - Clean monochrome laptop outline (with Lucid Moon emblem on display)
/// - Upward arrow pointing from a sleek USB-C connector + cord toward the laptop
/// - Subtle DFU status footer (and optional fault code if entered from `#[panic_handler]`)
fn draw_recovery_frame(cv: &mut Canvas, fade: u32, fault_code: Option<&str>) {
    cv.fill_rect(0, 0, cv.w, cv.h, 0x0000_0000);

    let cx = cv.w / 2;
    let cy = cv.h / 2;
    let fg_bright = 0x00F2_F2F7;
    let fg_mid = 0x00AE_AEB2;
    let fg_dim = 0x0063_6366;

    // 1. Support URL cleanly centered above the hardware graphic (iOS 13-18 Restore style)
    let url = "lucid.os/restore";
    let uw = ui_font::measure(url, Style::LargeBold);
    cv.draw_ui(cx - uw / 2, cy - 178, url, fg_bright, Style::LargeBold);

    // 2. Minimalist MacBook / Laptop silhouette (centered at cy - 68)
    let scr_w = 148;
    let scr_h = 94;
    let sx = cx - scr_w / 2;
    let sy = cy - 122;
    // Outer bezel
    cv.fill_round_rect_alpha(sx, sy, scr_w, scr_h, 0x000D_0D10, fade);
    cv.stroke_window_border(sx, sy, scr_w, scr_h, fg_bright);
    cv.stroke_window_border(sx + 1, sy + 1, scr_w - 2, scr_h - 2, fg_mid);
    // Inner display panel
    cv.fill_rect_alpha(sx + 8, sy + 8, scr_w - 16, scr_h - 16, 0x0016_161B, fade);
    // Tiny webcam dot
    cv.fill_rect_alpha(cx - 1, sy + 4, 2, 2, fg_dim, fade);
    // Crisp Lucid Moon mark centered on the laptop screen
    cv.draw_moon_dock(cx - (MOON_DOCK_W as i32) / 2, sy + (scr_h - MOON_DOCK_H as i32) / 2, fg_bright);
    // Laptop base deck + subtle notch
    let base_w = 186;
    let bx = cx - base_w / 2;
    let by = sy + scr_h + 2;
    cv.fill_round_rect_alpha(bx, by, base_w, 8, fg_bright, fade);
    cv.fill_rect_alpha(cx - 16, by, 32, 3, 0x002C_2C30, fade);

    // 3. Upward arrow pointing from USB-C cable toward laptop (cy + 8 .. cy + 44)
    let ay_top = cy + 6;
    let ay_bot = cy + 42;
    // Arrow shaft
    cv.fill_rect_alpha(cx - 1, ay_top + 4, 3, ay_bot - ay_top - 4, fg_mid, fade);
    // Arrowhead (antialiased chevron)
    for step in 0..10i32 {
        cv.blend_px(cx - step, ay_top + step, fg_bright, fade);
        cv.blend_px(cx - step - 1, ay_top + step, fg_mid, fade >> 1);
        cv.blend_px(cx + step, ay_top + step, fg_bright, fade);
        cv.blend_px(cx + step + 1, ay_top + step, fg_mid, fade >> 1);
    }

    // 4. Sleek USB-C connector + cable (cy + 58 .. cy + 160)
    // Metallic USB-C tip
    let tip_w = 14;
    let tip_h = 14;
    cv.fill_round_rect_alpha(cx - tip_w / 2, cy + 58, tip_w, tip_h, fg_mid, fade);
    cv.fill_rect_alpha(cx - 4, cy + 62, 8, 2, 0x001C_1C1E, fade);
    // Connector housing (clean white/silver plug body)
    let plug_w = 24;
    let plug_h = 34;
    cv.fill_round_rect_alpha(cx - plug_w / 2, cy + 72, plug_w, plug_h, fg_bright, fade);
    // Strain-relief collar
    let col_w = 14;
    let col_h = 12;
    cv.fill_round_rect_alpha(cx - col_w / 2, cy + 106, col_w, col_h, fg_mid, fade);
    // Cable descending cleanly
    cv.fill_rect_alpha(cx - 3, cy + 118, 6, 48, fg_dim, fade);
    cv.fill_rect_alpha(cx - 1, cy + 118, 2, 48, fg_mid, fade);

    // 5. Calm bottom DFU status line (no giant error box)
    let status = "Recovery Mode (DFU)  -  Connect to host computer to restore Lucid OS";
    let sw = ui_font::measure(status, Style::Regular);
    cv.draw_ui(cx - sw / 2, cv.h - 62, status, fg_mid, Style::Regular);

    if let Some(code) = fault_code {
        let mut fbuf = StackBuf::<96>::new();
        let _ = write!(fbuf, "DFU-0x01  |  {}  |  Arch: {}", code, crate::arch::ARCH_NAME);
        let fw = ui_font::measure(fbuf.as_str(), Style::SmallBold);
        cv.draw_ui(cx - fw / 2, cv.h - 38, fbuf.as_str(), fg_dim, Style::SmallBold);
    } else {
        let meta = "Lucid Recovery 0.11.0  |  USB-C DFU Standby";
        let mw = ui_font::measure(meta, Style::SmallBold);
        cv.draw_ui(cx - mw / 2, cv.h - 38, meta, fg_dim, Style::SmallBold);
    }
}

/// Immediate lock-free Recovery / DFU screen (safe to call from `#[panic_handler]`).
pub fn render_recovery_mode(fault_code: Option<&str>) {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let mut cv = Canvas {
        w: (fb.width as i32).min(MAX_W as i32),
        h: (fb.height as i32).min(MAX_H as i32),
        corners: CornerStyle::Rounded,
    };
    draw_recovery_frame(&mut cv, 255, fault_code);
    present_frame();
}

/// Animated entry into Apple iTunes / DFU-style Recovery Mode.
pub fn launch_recovery_mode() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 8u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let mut cv = Canvas {
            w: (fb.width as i32).min(MAX_W as i32),
            h: (fb.height as i32).min(MAX_H as i32),
            corners: CornerStyle::Rounded,
        };
        draw_recovery_frame(&mut cv, t.min(255), None);
        present_frame();
        if step < frames { pace_frame(20); }
    }
}
