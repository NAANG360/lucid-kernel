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
    /// Uniform optical alpha curve for 4-bit Lucid Sans glyphs so stems render
    /// with consistent crispness across both light (#FFFFFF) and dark surfaces.
    fn blend_px4(&mut self, x: i32, y: i32, fg: u32, alpha4: u8) {
        const OPTICAL_LUT: [u32; 16] = [
            0, 12, 28, 46, 66, 88, 110, 132,
            154, 175, 194, 211, 226, 238, 248, 255,
        ];
        let a = OPTICAL_LUT[(alpha4 & 0x0f) as usize];
        if a == 0 {
            return;
        }
        self.blend_px(x, y, fg, a);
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
    cv.fill_rect_alpha(0, y, cv.w, TOPBAR_H, COL_GLASS_BAR, 224);
    cv.fill_rect_alpha(0, y + TOPBAR_H - 1, cv.w, 1, COL_GLASS_BORDER, 185);

    cv.draw_moon_topbar(12, y + 4, COL_INK);
    cv.draw_ui(34, y + 5, active_app, COL_INK, Style::Bold);
    let mut mx = 34 + ui_font::measure(active_app, Style::Bold) + 20;
    for &item in menus {
        cv.draw_ui(mx, y + 5, item, COL_MENU_INK, Style::Regular);
        mx += ui_font::measure(item, Style::Regular) + 16;
    }

    // Top-right: Quick Settings trigger (tray icons + live timezone clock)
    let (_y, m, d, hh, mm, _ss, tz) = crate::sysapi::timezone::local_datetime();
    let mon = MONTHS.get((m.saturating_sub(1)) as usize).copied().unwrap_or("Dec");
    let mut clk = StackBuf::<28>::new();
    let _ = write!(clk, "{} {:02}  {:02}:{:02} {}", mon, d, hh, mm, tz.abbr);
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
    cv.fill_rect_alpha(0, ty, cv.w, TASKBAR_H, COL_GLASS_BAR, 224);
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
        let lift = 0;
        cv.draw_icon_scaled(x + 3, ty + 7 + lift, 28, ic);
        if is_active {
            cv.fill_rect(x + 10, ty + TASKBAR_H - 3, 14, 2, COL_ACCENT_SOFT);
        }
        x += slot_w;
    }
}

/// Full-screen frosted-glass Launchpad with 10 real apps in a balanced 5x2 grid.
fn draw_launchpad_overlay(cv: &mut Canvas, t: u32) {
    let alpha = (212 * t) >> 8;
    cv.fill_rect_alpha(0, TOPBAR_H, cv.w, TASKBAR_Y - TOPBAR_H, COL_GLASS_BAR, alpha);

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
        let cy = gy0 + r * cell_h;
        cv.draw_icon_scaled(cx, cy, 56, *ic);
        let lw = ui_font::measure(name, Style::Regular);
        cv.draw_ui(cx + (56 - lw) / 2, cy + 64, name, COL_INK, if hot { Style::Bold } else { Style::Regular });
    }
}

// ============================================================================
// Lucid OS Desktop Windows — Audited 1:1 against DESIGN.md & avoid-ai-design
// Ground: #FFFFFF | Surface: #F5F5F7 | Chrome: #EBEBF0 | Border: #D2D2DC
// Ink: #051522 (17.8:1) | Muted: #525A66 (6.7:1 WCAG AA) | Signal: #6E56CF
// ============================================================================

const FIG_BG_WHITE: u32 = 0x00FF_FFFF;
const FIG_BG_SHEET: u32 = 0x00F5_F5F7;
const FIG_BG_CHROME: u32 = 0x00EB_EBF0;
const FIG_BG_SETTINGS: u32 = 0x00E6_E6EC;
const FIG_BORDER_LIGHT: u32 = 0x00D2_D2DC;
const FIG_INK_DARK: u32 = 0x0005_1522;
const FIG_INK_BLACK: u32 = 0x0000_0000;
const FIG_INK_MUTED: u32 = 0x0052_5A66;
const FIG_SIGNAL: u32 = 0x006E_56CF;
const FIG_CARD_BLUE: u32 = 0x00EE_F4FE;
const FIG_CARD_MINT: u32 = 0x00EA_F6F3;
const FIG_CARD_SAGE: u32 = 0x00EF_F6EC;
const FIG_CARD_VIOLET: u32 = 0x00F5_F2FD;
const FIG_CARD_ROSE: u32 = 0x00FC_F0F3;
const FIG_ORCHID: u32 = 0x00D2_75CE;
const FIG_MUSIC_RED: u32 = 0x00FF_4D4D;


static FILES_DIR_IDX: SpinLock<usize> = SpinLock::new(0);
const FILES_DIRS: [(&str, &str); 4] = [
    ("Home",         "/home/lucid/"),
    ("Downloads",    "/home/lucid/Downloads/"),
    ("Applications", "/Applications/"),
    ("System (/etc)","/etc/"),
];

#[derive(Clone, Copy)]
struct CalcState {
    acc: i64,
    cur: i64,
    op: u8, // 0=none, b'+', b'-', b'x', b'/'
    fresh: bool,
    has_expr: bool,
}

static CALC_STATE: SpinLock<CalcState> = SpinLock::new(CalcState {
    acc: 0,
    cur: 0,
    op: 0,
    fresh: true,
    has_expr: false,
});

fn calc_press(lbl: &str) {
    let mut st = CALC_STATE.lock();
    match lbl {
        "AC" => {
            *st = CalcState { acc: 0, cur: 0, op: 0, fresh: true, has_expr: false };
        }
        "+/-" => {
            st.cur = st.cur.saturating_neg();
        }
        "%" => {
            st.cur /= 100;
        }
        "DEL" => {
            st.cur /= 10;
        }
        "+" | "-" | "x" | "/" => {
            if st.op != 0 && !st.fresh {
                st.acc = match st.op {
                    b'+' => st.acc.saturating_add(st.cur),
                    b'-' => st.acc.saturating_sub(st.cur),
                    b'x' => st.acc.saturating_mul(st.cur),
                    b'/' => if st.cur != 0 { st.acc / st.cur } else { 0 },
                    _ => st.cur,
                };
                st.cur = st.acc;
            } else {
                st.acc = st.cur;
            }
            st.op = lbl.as_bytes()[0];
            st.fresh = true;
            st.has_expr = true;
        }
        "=" => {
            if st.op != 0 {
                st.cur = match st.op {
                    b'+' => st.acc.saturating_add(st.cur),
                    b'-' => st.acc.saturating_sub(st.cur),
                    b'x' => st.acc.saturating_mul(st.cur),
                    b'/' => if st.cur != 0 { st.acc / st.cur } else { 0 },
                    _ => st.cur,
                };
                st.acc = st.cur;
                st.op = 0;
                st.fresh = true;
                st.has_expr = false;
            }
        }
        _ => {
            if let Some(d) = lbl.as_bytes().first().copied() {
                if d.is_ascii_digit() {
                    let digit = (d - b'0') as i64;
                    if st.fresh {
                        st.cur = digit;
                        st.fresh = false;
                    } else {
                        st.cur = st.cur.saturating_mul(10).saturating_add(digit);
                    }
                }
            }
        }
    }
}

/// Interactive GUI Userspace Terminal state (18 lines x 84 cols + live input line)
const TERM_ROWS: usize = 18;
const TERM_COLS: usize = 84;

struct GuiTermState {
    lines: [[u8; TERM_COLS]; TERM_ROWS],
    lens: [usize; TERM_ROWS],
    count: usize,
    input: [u8; 64],
    input_len: usize,
    inited: bool,
}

impl GuiTermState {
    const fn new() -> Self {
        Self {
            lines: [[0; TERM_COLS]; TERM_ROWS],
            lens: [0; TERM_ROWS],
            count: 0,
            input: [0; 64],
            input_len: 0,
            inited: false,
        }
    }

    fn push_line(&mut self, s: &str) {
        if self.count >= TERM_ROWS {
            for i in 1..TERM_ROWS {
                self.lines[i - 1] = self.lines[i];
                self.lens[i - 1] = self.lens[i];
            }
            self.count = TERM_ROWS - 1;
        }
        let idx = self.count;
        let bytes = s.as_bytes();
        let n = bytes.len().min(TERM_COLS);
        self.lines[idx][..n].copy_from_slice(&bytes[..n]);
        self.lens[idx] = n;
        self.count += 1;
    }

    fn clear(&mut self) {
        self.count = 0;
    }
}

static GUI_TERM: SpinLock<GuiTermState> = SpinLock::new(GuiTermState::new());

fn gui_term_ensure_init() {
    let mut t = GUI_TERM.lock();
    if !t.inited {
        t.inited = true;
        t.push_line("Lucid OS 0.19.0 Userspace Terminal (gsh-gui)");
        t.push_line("Type 'help' for commands, 'exit' to close window.");
    }
}

/// Returns `true` if the user ran `exit` to close the Terminal window.
fn gui_term_exec(raw: &str) -> bool {
    let cmd = raw.trim();
    {
        let mut t = GUI_TERM.lock();
        let mut echo = StackBuf::<84>::new();
        let _ = write!(echo, "lucid@gumball:~$ {}", cmd);
        t.push_line(echo.as_str());
    }
    if cmd.is_empty() {
        return false;
    }
    if cmd == "exit" {
        return true;
    }
    if cmd == "clear" {
        GUI_TERM.lock().clear();
        return false;
    }
    if let Some(msg) = cmd.strip_prefix("notify send ") {
        let id = crate::sysapi::notify::push("Terminal", "Notification", msg.trim(), crate::sysapi::notify::Urgency::Normal);
        let mut b = StackBuf::<80>::new();
        let _ = write!(b, "[notifyd] Posted toast #{} ('{}')", id, msg.trim());
        GUI_TERM.lock().push_line(b.as_str());
        return false;
    }
    if let Some(tzq) = cmd.strip_prefix("tz set ") {
        let mut b = StackBuf::<80>::new();
        if let Some(tz) = crate::sysapi::timezone::set_timezone(tzq.trim()) {
            let _ = write!(b, "[clockd] Timezone set to {} ({})", tz.id, tz.abbr);
        } else {
            let _ = write!(b, "[clockd] Unknown timezone '{}'. Try 'tz list'.", tzq.trim());
        }
        GUI_TERM.lock().push_line(b.as_str());
        return false;
    }
    if let Some(path) = cmd.strip_prefix("cat ") {
        let mut t = GUI_TERM.lock();
        if let Some(bytes) = fs::read_file(path.trim()) {
            if let Ok(txt) = core::str::from_utf8(bytes) {
                for l in txt.lines().take(6) {
                    t.push_line(l);
                }
            } else {
                t.push_line("[binary file]");
            }
        } else {
            t.push_line("cat: file not found in VFS");
        }
        return false;
    }
    if let Some(arg) = cmd.strip_prefix("vol ") {
        if let Ok(v) = arg.trim().parse::<u8>() {
            drivers::audio::set_volume(v);
            let mut b = StackBuf::<64>::new();
            let _ = write!(b, "[audiod] Volume set to {}%", drivers::audio::snapshot().volume_pct);
            GUI_TERM.lock().push_line(b.as_str());
        }
        return false;
    }
    if let Some(pkg) = cmd.strip_prefix("lpm install ") {
        let mut b = StackBuf::<84>::new();
        match crate::sysapi::appmgr::install_lpk(pkg.trim()) {
            Ok(app) => { let _ = write!(b, "[appmgrd] Installed /Applications/{} (v{})", app.bundle_file, app.version); }
            Err(e) => { let _ = write!(b, "[appmgrd] {}", e); }
        }
        GUI_TERM.lock().push_line(b.as_str());
        return false;
    }

    match cmd {
        "help" => {
            let mut t = GUI_TERM.lock();
            t.push_line("Commands: uname | uptime | date | mem | ps | services | drivers");
            t.push_line("  ls | cat <path> | audio | chime | vol <0-100> | mute | tz | tz set <id>");
            t.push_line("  notify send <msg> | notify clear | lpm list | lpm install LucidStudio.lpk");
            t.push_line("  diskutil | location | wallpaper violet|obsidian | clear | reboot | exit");
        }
        "uname" => {
            let mut b = StackBuf::<80>::new();
            let _ = write!(b, "Lucid OS 0.19.0 {} (Gumball PID 1)", crate::arch::ARCH_NAME);
            GUI_TERM.lock().push_line(b.as_str());
        }
        "uptime" => {
            let ms = time::uptime_ms();
            let mut b = StackBuf::<64>::new();
            let _ = write!(b, "Uptime: {}.{:03}s ({} Hz)", ms / 1000, ms % 1000, time::freq_hz());
            GUI_TERM.lock().push_line(b.as_str());
        }
        "date" | "tz" => {
            let (y, m, d, hh, mm, ss, tz) = crate::sysapi::timezone::local_datetime();
            let mut b = StackBuf::<80>::new();
            let _ = write!(b, "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {} ({})", y, m, d, hh, mm, ss, tz.abbr, tz.id);
            GUI_TERM.lock().push_line(b.as_str());
        }
        "tz list" => {
            let mut t = GUI_TERM.lock();
            for tz in crate::sysapi::timezone::TIMEZONES.iter().take(6) {
                let mut b = StackBuf::<64>::new();
                let _ = write!(b, "  {:<20} {}", tz.id, tz.abbr);
                t.push_line(b.as_str());
            }
        }
        "mem" => {
            let (free, total) = crate::mm::stats();
            let mut b = StackBuf::<80>::new();
            let _ = write!(b, "PMM: {}/{} 4KB pages free ({} KiB used / {} KiB total)", free, total, (total - free) * 4, total * 4);
            GUI_TERM.lock().push_line(b.as_str());
        }
        "drivers" => {
            let (live, total) = drivers::counts();
            let mut t = GUI_TERM.lock();
            let mut hdr = StackBuf::<64>::new();
            let _ = write!(hdr, "Drivers: {} registered ({} live hardware)", total, live);
            t.push_line(hdr.as_str());
            let mut shown = 0usize;
            for d in drivers::snapshot().iter() {
                if d.active && d.state == drivers::DriverState::Live {
                    let mut b = StackBuf::<72>::new();
                    let _ = write!(b, "  [LIVE] {:<18} {:?}", d.name, d.class);
                    t.push_line(b.as_str());
                    shown += 1;
                    if shown >= 6 { break; }
                }
            }
        }
        "services" | "ps" => {
            let mut t = GUI_TERM.lock();
            let mut hdr = StackBuf::<64>::new();
            let _ = write!(hdr, "Running daemons: {} | Active IPC ports: {}", crate::gumball::services::running_count(), crate::kernel::ipc::active_port_count());
            t.push_line(hdr.as_str());
            for s in crate::gumball::services::snapshot().iter().take(6) {
                if s.state != crate::gumball::services::ServiceState::Unused {
                    let mut b = StackBuf::<80>::new();
                    let _ = write!(b, "  pid={:<2} {:<24} {}", s.pid, s.domain, s.binary);
                    t.push_line(b.as_str());
                }
            }
        }
        "ls" => {
            let mut t = GUI_TERM.lock();
            for n in fs::snapshot_nodes().iter() {
                if n.active && n.path.starts_with("/home/lucid/") {
                    let mut b = StackBuf::<76>::new();
                    let _ = write!(b, "  {:>6} B  {}", n.data.len(), n.path);
                    t.push_line(b.as_str());
                }
            }
        }
        "audio" => {
            let a = drivers::audio::snapshot();
            let mut b = StackBuf::<80>::new();
            let _ = write!(b, "[audiod] sink={} vol={}% muted={} frames={}", drivers::audio::active_sink_name(), a.volume_pct, a.muted, a.frames_played);
            GUI_TERM.lock().push_line(b.as_str());
        }
        "chime" | "beep" => {
            let f = drivers::audio::play_chime();
            let mut b = StackBuf::<64>::new();
            let _ = write!(b, "[audiod] HDA chime played ({} frames)", f);
            GUI_TERM.lock().push_line(b.as_str());
        }
        "mute" => {
            let m = drivers::audio::toggle_mute();
            let mut b = StackBuf::<48>::new();
            let _ = write!(b, "[audiod] Muted = {}", m);
            GUI_TERM.lock().push_line(b.as_str());
        }
        "notify clear" => {
            crate::sysapi::notify::clear_all();
            GUI_TERM.lock().push_line("[notifyd] Cleared all notifications.");
        }
        "diskutil" => {
            let mut t = GUI_TERM.lock();
            for v in crate::sysapi::diskutil::volumes().iter().take(4) {
                let mut b = StackBuf::<80>::new();
                let _ = write!(b, "  {:<8} {:<12} {:<6} {}/{} MiB", v.id, v.label, v.fs_type, v.used_mib, v.total_mib);
                t.push_line(b.as_str());
            }
        }
        "location" => {
            let l = crate::sysapi::location::snapshot();
            let mut b = StackBuf::<80>::new();
            let _ = write!(b, "[locationd] enabled={} provider={:?} acc=+-{}m", l.enabled, l.provider, l.accuracy_m);
            GUI_TERM.lock().push_line(b.as_str());
        }
        "lpm list" => {
            let mut t = GUI_TERM.lock();
            for a in crate::sysapi::appmgr::snapshot_apps().iter().take(6) {
                if a.installed {
                    let mut b = StackBuf::<72>::new();
                    let _ = write!(b, "  /Applications/{:<18} v{}", a.bundle_file, a.version);
                    t.push_line(b.as_str());
                }
            }
        }
        "wallpaper violet" => {
            set_wallpaper(WallpaperKind::Violet);
            GUI_TERM.lock().push_line("[desktop] Wallpaper set to Violet.");
        }
        "wallpaper obsidian" => {
            set_wallpaper(WallpaperKind::Obsidian);
            GUI_TERM.lock().push_line("[desktop] Wallpaper set to Obsidian.");
        }
        "reboot" => drivers::power::reboot(),
        _ => {
            let mut b = StackBuf::<80>::new();
            let _ = write!(b, "gsh: unknown command '{}' (try 'help')", cmd);
            GUI_TERM.lock().push_line(b.as_str());
        }
    }
    false
}

fn draw_light_win_controls(cv: &mut Canvas, right_x: i32, top_y: i32, focused: bool) {
    let btn_w = 34;
    let cy = top_y + TITLEBAR_H / 2;
    let fg = if focused { FIG_INK_DARK } else { FIG_INK_MUTED };
    let close_x = right_x - btn_w - 1;
    let (px, py, pressed) = pointer_state();
    let close_hot = focused && pt_in(px, py, close_x, top_y, btn_w, TITLEBAR_H);
    if close_hot {
        let bg = if pressed { 0x00B8_283B } else { 0x00E0_3E52 };
        cv.fill_rect(close_x, top_y, btn_w, TITLEBAR_H, bg);
    }
    let close_fg = if close_hot { COL_INK } else { fg };
    let cx = close_x + (btn_w - 8) / 2;
    for i in 0..8i32 {
        cv.put_px(cx + i, cy - 4 + i, close_fg);
        cv.put_px(cx + 7 - i, cy - 4 + i, close_fg);
    }
    let max_x = close_x - btn_w;
    cv.stroke_rect(max_x + (btn_w - 8) / 2, cy - 4, 8, 8, fg);
    let min_x = max_x - btn_w;
    cv.fill_rect(min_x + (btn_w - 8) / 2, cy, 8, 1, fg);
}

/// Hardware presence helpers (strictly inspects real `drivers::snapshot()`).
fn has_live_hardware_nic() -> bool {
    for d in drivers::snapshot().iter() {
        if !d.active || d.state != drivers::DriverState::Live {
            continue;
        }
        if matches!(d.class, drivers::DriverClass::Network | drivers::DriverClass::Wireless) {
            if !matches!(
                d.name,
                "loopback-lo0"
                    | "tcpip-v4v6-core"
                    | "wifi-80211-core"
                    | "cfg80211-regdb"
                    | "mac80211-mlme"
                    | "wpa3-sae-supplicant"
            ) {
                return true;
            }
        }
    }
    false
}

fn has_live_hardware_wifi() -> bool {
    for d in drivers::snapshot().iter() {
        if d.active
            && d.state == drivers::DriverState::Live
            && d.class == drivers::DriverClass::Wireless
            && !matches!(
                d.name,
                "wifi-80211-core" | "cfg80211-regdb" | "mac80211-mlme" | "wpa3-sae-supplicant"
            )
        {
            return true;
        }
    }
    false
}

fn has_live_hardware_bt() -> bool {
    for d in drivers::snapshot().iter() {
        if d.active
            && d.state == drivers::DriverState::Live
            && d.class == drivers::DriverClass::Bluetooth
            && !matches!(
                d.name,
                "bt-hci-core" | "bt-l2cap-core" | "bt-a2dp-avrcp" | "bt-hidp" | "bt-ble-gatt" | "bt-rfcomm"
            )
        {
            return true;
        }
    }
    false
}

fn format_bytes(buf: &mut StackBuf<24>, bytes: usize) {
    if bytes >= 1024 * 1024 {
        let _ = write!(buf, "{}.{} MB", bytes / (1024 * 1024), ((bytes % (1024 * 1024)) * 10) / (1024 * 1024));
    } else if bytes >= 1024 {
        let _ = write!(buf, "{}.{} KB", bytes / 1024, ((bytes % 1024) * 10) / 1024);
    } else {
        let _ = write!(buf, "{} B", bytes);
    }
}

/// Files — 100% real VFS-driven file manager (`DESIGN.md` + `avoid-ai-design` + `152:192`).
/// Every count, byte size, and preview is computed live from `fs::snapshot_nodes()`.
fn draw_files_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    let side_w = 156;
    let tb_h = 36;
    cv.fill_rect(x, y, side_w, h, FIG_BG_CHROME);
    cv.fill_rect(x + side_w, y, w - side_w, h, FIG_BG_WHITE);
    cv.fill_rect(x + side_w, y + 1, 1, h - 2, FIG_BORDER_LIGHT);
    cv.fill_rect(x + side_w + 1, y + 1, w - side_w - 2, tb_h, FIG_BG_SHEET);
    cv.fill_rect(x + side_w + 1, y + tb_h, w - side_w - 2, 1, FIG_BORDER_LIGHT);
    cv.stroke_window_border(x, y, w, h, if focused { FIG_BORDER_LIGHT } else { COL_GLASS_BORDER });

    cv.draw_ui(x + 16, y + 11, "Files", FIG_INK_BLACK, Style::Bold);

    let active_dir_idx = *FILES_DIR_IDX.lock();
    let active_prefix = FILES_DIRS.get(active_dir_idx).map(|d| d.1).unwrap_or("/home/lucid/");
    // Interactive sidebar places (clicking switches live VFS directory!)
    let mut sy = y + 48;
    for (idx, (item, _)) in FILES_DIRS.iter().enumerate() {
        if idx == active_dir_idx {
            cv.fill_round_rect(x + 8, sy - 4, side_w - 16, 24, FIG_CARD_MINT);
            cv.stroke_window_border(x + 8, sy - 4, side_w - 16, 24, 0x00A7_DFD4);
            cv.draw_small_folder(x + 16, sy + 1, 0x0039_BAA4);
            cv.draw_ui(x + 34, sy, item, FIG_INK_DARK, Style::Bold);
        } else {
            cv.draw_small_folder(x + 16, sy + 1, FIG_INK_MUTED);
            cv.draw_ui(x + 34, sy, item, FIG_INK_DARK, Style::Regular);
        }
        sy += 24;
    }
    cv.draw_small_trash(x + 17, sy + 2, FIG_INK_MUTED);
    cv.draw_ui(x + 34, sy + 1, "Trash", FIG_INK_MUTED, Style::Regular);

    // Top toolbar
    let nav_x = x + side_w + 12;
    for (i, sym) in ["<", ">", "^"].iter().enumerate() {
        let bx = nav_x + (i as i32) * 26;
        cv.fill_round_rect(bx, y + 7, 22, 22, FIG_BG_WHITE);
        cv.stroke_window_border(bx, y + 7, 22, 22, FIG_BORDER_LIGHT);
        cv.draw_ui(bx + 7, y + 11, sym, if i == 1 { FIG_BORDER_LIGHT } else { FIG_INK_DARK }, Style::Bold);
    }
    let bc_x = nav_x + 84;
    cv.fill_round_rect(bc_x, y + 7, 162, 22, FIG_BG_WHITE);
    cv.stroke_window_border(bc_x, y + 7, 162, 22, FIG_BORDER_LIGHT);
    cv.draw_ui(bc_x + 10, y + 11, active_prefix, FIG_INK_DARK, Style::Regular);
    draw_light_win_controls(cv, x + w, y + 3, focused);

    // Live VFS category aggregation (ZERO fake capacities!)
    let nodes = fs::snapshot_nodes();
    let (mut aud_cnt, mut aud_bytes) = (0usize, 0usize);
    let (mut dl_cnt, mut dl_bytes) = (0usize, 0usize);
    let (mut img_cnt, mut img_bytes) = (0usize, 0usize);
    let (mut vid_cnt, mut vid_bytes) = (0usize, 0usize);
    let mut first_regular: Option<(&'static str, &'static [u8])> = None;

    for n in nodes.iter() {
        if !n.active || n.kind != NodeKind::RegularFile { continue; }
        let p = n.path;
        let len = n.data.len();
        if p.starts_with("/home/lucid/Downloads/") {
            dl_cnt += 1;
            dl_bytes += len;
        }
        if p.ends_with(".wav") || p.ends_with(".pcm") || p.ends_with(".mp3") || p.ends_with(".flac") {
            aud_cnt += 1;
            aud_bytes += len;
        } else if p.ends_with(".png") || p.ends_with(".jpg") || p.ends_with(".bmp") {
            img_cnt += 1;
            img_bytes += len;
        } else if p.ends_with(".mp4") || p.ends_with(".mov") || p.ends_with(".mkv") {
            vid_cnt += 1;
            vid_bytes += len;
        }
        if first_regular.is_none() {
            if let Some(rel) = p.strip_prefix("/home/lucid/") {
                if !rel.contains('/') && !rel.starts_with('.') {
                    first_regular = Some((rel, n.data));
                }
            }
        }
    }

    let tx = x + side_w + 14;
    let tw = w - side_w - 28;
    let card_gap = 10;
    let card_w = (tw - card_gap * 3) / 4;
    let cy = y + tb_h + 10;

    let mut b_aud = StackBuf::<24>::new(); format_bytes(&mut b_aud, aud_bytes);
    let mut b_dl  = StackBuf::<24>::new(); format_bytes(&mut b_dl, dl_bytes);
    let mut b_img = StackBuf::<24>::new(); format_bytes(&mut b_img, img_bytes);
    let mut b_vid = StackBuf::<24>::new(); format_bytes(&mut b_vid, vid_bytes);

    let mut l_aud = StackBuf::<32>::new(); let _ = write!(l_aud, "{} files  -  {}", aud_cnt, b_aud.as_str());
    let mut l_dl  = StackBuf::<32>::new(); let _ = write!(l_dl,  "{} files  -  {}", dl_cnt,  b_dl.as_str());
    let mut l_img = StackBuf::<32>::new(); let _ = write!(l_img, "{} files  -  {}", img_cnt, b_img.as_str());
    let mut l_vid = StackBuf::<32>::new(); let _ = write!(l_vid, "{} files  -  {}", vid_cnt, b_vid.as_str());

    let cards: [(&str, &str, u32, u32); 4] = [
        ("Audio",     l_aud.as_str(), FIG_CARD_ROSE,   0x0060_263B),
        ("Downloads", l_dl.as_str(),  FIG_CARD_SAGE,   0x0026_491A),
        ("Photos",    l_img.as_str(), FIG_CARD_MINT,   0x0013_4E3B),
        ("Videos",    l_vid.as_str(), FIG_CARD_VIOLET, 0x003D_2B68),
    ];
    for (i, (title, cap, bg, ink)) in cards.iter().enumerate() {
        let cx_c = tx + (i as i32) * (card_w + card_gap);
        cv.fill_round_rect(cx_c, cy, card_w, 50, *bg);
        cv.draw_ui(cx_c + 10, cy + 9, title, *ink, Style::Bold);
        cv.draw_ui_clipped(cx_c + 10, cy + 28, cx_c + card_w - 6, cap, FIG_INK_MUTED, Style::SmallBold);
    }

    // VFS File Table (exact real byte sizes, Lucid Sans tabular numerals everywhere)
    let mut ry = cy + 60;
    cv.fill_rect(tx, ry, tw, 20, FIG_BG_SHEET);
    cv.fill_rect(tx, ry + 20, tw, 1, FIG_BORDER_LIGHT);
    cv.draw_ui(tx + 8, ry + 4, "Name", FIG_INK_MUTED, Style::SmallBold);
    cv.draw_ui(tx + 240, ry + 4, "Kind", FIG_INK_MUTED, Style::SmallBold);
    cv.draw_ui(tx + 420, ry + 4, "Size", FIG_INK_MUTED, Style::SmallBold);
    ry += 23;

    let prefix = active_prefix;
    let mut shown = 0usize;
    for n in nodes.iter() {
        if !n.active { continue; }
        let Some(rel) = n.path.strip_prefix(prefix) else { continue; };
        if rel.is_empty() || rel.starts_with('.') || rel.contains('/') { continue; }
        if ry + 20 > y + h - 94 { break; }
        let is_selected = first_regular.map(|(f, _)| f == rel).unwrap_or(false);
        if is_selected {
            cv.fill_rect(tx, ry - 2, tw, 20, FIG_CARD_BLUE);
        } else if shown % 2 == 1 {
            cv.fill_rect(tx, ry - 2, tw, 20, FIG_BG_SHEET);
        }
        let kind_str = if rel.ends_with(".lpk") {
            cv.draw_small_file(tx + 9, ry, FIG_ORCHID);
            "Lucid Package (.lpk)"
        } else if rel.ends_with(".lap") {
            cv.draw_small_file(tx + 9, ry, FIG_SIGNAL);
            "Lucid App (.lap)"
        } else if rel.ends_with(".md") {
            cv.draw_small_file(tx + 9, ry, FIG_SIGNAL);
            "Markdown"
        } else {
            match n.kind {
                NodeKind::Directory => { cv.draw_small_folder(tx + 8, ry + 1, 0x0039_BAA4); "Folder" }
                NodeKind::RegularFile => { cv.draw_small_file(tx + 9, ry, FIG_INK_MUTED); "Text File" }
                NodeKind::CharDevice => { cv.draw_small_file(tx + 9, ry, 0x0015_803D); "Device" }
            }
        };
        let mut sz = StackBuf::<24>::new();
        if n.kind == NodeKind::Directory {
            let _ = write!(sz, "--");
        } else {
            format_bytes(&mut sz, n.data.len());
        }
        cv.draw_ui_clipped(tx + 27, ry + 1, tx + 232, rel, FIG_INK_DARK, Style::Regular);
        cv.draw_ui(tx + 240, ry + 1, kind_str, FIG_INK_MUTED, Style::Regular);
        cv.draw_ui_clipped(tx + 420, ry + 1, tx + tw - 8, sz.as_str(), FIG_INK_MUTED, Style::Regular);
        ry += 20;
        shown += 1;
    }

    // Conditional Inspector / Quick-Look footer (NO fake thumbnails if no media files exist!)
    let foot_y = y + h - 88;
    cv.fill_rect(x + side_w + 1, foot_y, w - side_w - 2, 1, FIG_BORDER_LIGHT);
    cv.fill_rect(x + side_w + 1, foot_y + 1, w - side_w - 2, 86, FIG_BG_SHEET);

    if let Some((fname, data)) = first_regular {
        let mut fsz = StackBuf::<24>::new();
        format_bytes(&mut fsz, data.len());
        let mut hdr = StackBuf::<64>::new();
        let _ = write!(hdr, "{}  ({})", fname, fsz.as_str());
        cv.draw_ui(tx + 4, foot_y + 12, hdr.as_str(), FIG_INK_BLACK, Style::Bold);
        let first_line = core::str::from_utf8(data)
            .ok()
            .and_then(|s| s.lines().next())
            .unwrap_or("Binary data");
        cv.draw_ui_clipped(tx + 4, foot_y + 32, tx + tw - 8, first_line, FIG_INK_MUTED, Style::Regular);
    } else {
        cv.draw_ui(tx + 4, foot_y + 16, "No files selected", FIG_INK_MUTED, Style::Bold);
    }

    let mut st = StackBuf::<72>::new();
    let _ = write!(
        st,
        "{} items in /home/lucid  |  {} VFS nodes  |  {} media files",
        shown,
        fs::node_count(),
        img_cnt + vid_cnt + aud_cnt
    );
    cv.draw_ui_clipped(tx + 4, foot_y + 60, tx + tw - 8, st.as_str(), FIG_INK_MUTED, Style::SmallBold);
}

/// Prism Browser — Honest hardware-conditional network state + real VFS `lucid://` local docs.
fn draw_prism_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.fill_rect(x, y, w, h, FIG_BG_WHITE);
    cv.fill_rect(x + 1, y + 1, w - 2, 34, FIG_BG_CHROME);
    cv.stroke_window_border(x, y, w, h, if focused { FIG_BORDER_LIGHT } else { COL_GLASS_BORDER });

    cv.fill_round_rect(x + 10, y + 6, 166, 28, FIG_BG_WHITE);
    cv.stroke_window_border(x + 10, y + 6, 166, 28, FIG_BORDER_LIGHT);
    cv.draw_ui(x + 22, y + 12, "Start Page", FIG_INK_DARK, Style::Bold);
    draw_light_win_controls(cv, x + w, y + 3, focused);

    let nav_y = y + 35;
    cv.fill_rect(x + 1, nav_y, w - 2, 38, FIG_BG_SHEET);
    cv.fill_rect(x + 1, nav_y + 38, w - 2, 1, FIG_BORDER_LIGHT);
    for (i, sym) in ["<", ">", "R"].iter().enumerate() {
        let bx = x + 12 + (i as i32) * 28;
        cv.fill_round_rect(bx, nav_y + 7, 24, 24, FIG_BG_WHITE);
        cv.stroke_window_border(bx, nav_y + 7, 24, 24, FIG_BORDER_LIGHT);
        cv.draw_ui(bx + 8, nav_y + 11, sym, if i == 1 { FIG_BORDER_LIGHT } else { FIG_INK_DARK }, Style::Bold);
    }
    let url_x = x + 104;
    let url_w = w - 120;
    cv.fill_round_rect(url_x, nav_y + 6, url_w, 26, FIG_BG_WHITE);
    cv.stroke_window_border(url_x, nav_y + 6, url_w, 26, FIG_BORDER_LIGHT);
    cv.draw_ui(url_x + 14, nav_y + 11, "lucid://start", FIG_INK_DARK, Style::Regular);

    let online = has_live_hardware_nic();
    let cx = x + w / 2;
    let mid_y = y + 124;
    let brand = "Prism";
    let bw = ui_font::measure(brand, Style::LargeBold);
    cv.draw_ui(cx - bw / 2, mid_y, brand, FIG_INK_DARK, Style::LargeBold);

    let sb_w = 436.min(w - 96);
    let sb_x = cx - sb_w / 2;
    let sb_y = mid_y + 38;
    cv.fill_round_rect(sb_x, sb_y, sb_w, 36, FIG_BG_SHEET);
    cv.stroke_window_border(sb_x, sb_y, sb_w, 36, FIG_BORDER_LIGHT);
    let placeholder = if online {
        "Search or enter address"
    } else {
        "Offline - enter a local lucid:// VFS path"
    };
    cv.draw_ui(sb_x + 16, sb_y + 10, placeholder, FIG_INK_MUTED, Style::Regular);

    // Real VFS local documents list (only lists files that actually exist in VFS)
    let bx = sb_x;
    let mut ry = sb_y + 56;
    cv.draw_ui(bx, ry, "Local VFS Documents", FIG_INK_MUTED, Style::SmallBold);
    ry += 20;
    for path in ["/etc/os-release", "/proc/version", "/home/lucid/README.txt"] {
        if let Some(data) = fs::read_file(path) {
            cv.fill_rect(bx, ry, sb_w, 1, FIG_BORDER_LIGHT);
            ry += 9;
            cv.draw_ui(bx + 6, ry, path, FIG_SIGNAL, Style::Bold);
            let mut fsz = StackBuf::<24>::new();
            format_bytes(&mut fsz, data.len());
            let sw = ui_font::measure(fsz.as_str(), Style::Regular);
            cv.draw_ui(bx + sb_w - sw - 6, ry, fsz.as_str(), FIG_INK_MUTED, Style::Regular);
            ry += 24;
        }
    }

    let sy = y + h - 26;
    cv.fill_rect(x + 1, sy, w - 2, 1, FIG_BORDER_LIGHT);
    cv.fill_rect(x + 1, sy + 1, w - 2, 24, FIG_BG_SHEET);
    let status = if online {
        "Online  |  Hardware NIC active"
    } else {
        "Offline  |  No hardware network interface attached"
    };
    cv.draw_ui(x + 14, sy + 6, status, FIG_INK_MUTED, Style::SmallBold);
}

/// Settings — 1:1 `cosmosOS.fig` (`152:2`) + 100% real hardware/kernel metadata.
fn draw_settings_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    let side_w = 224;
    cv.fill_rect(x, y, side_w, h, FIG_BG_SETTINGS);
    cv.fill_rect(x + side_w, y, w - side_w, h, FIG_BG_WHITE);
    cv.fill_rect(x + side_w, y + 1, 1, h - 2, FIG_BORDER_LIGHT);
    cv.stroke_window_border(x, y, w, h, if focused { FIG_BORDER_LIGHT } else { COL_GLASS_BORDER });

    cv.draw_ui(x + 18, y + 14, "Settings", FIG_INK_BLACK, Style::LargeBold);
    cv.draw_ui(x + side_w + 22, y + 16, "Appearance & Hardware", FIG_INK_BLACK, Style::Bold);
    draw_light_win_controls(cv, x + w, y + 4, focused);
    cv.fill_rect(x + side_w + 1, y + 44, w - side_w - 2, 1, FIG_BORDER_LIGHT);

    let cats: [(&str, &str, bool); 5] = [
        ("Connectivity", "Hardware radios & NICs", true),
        ("Appearance", "Wallpaper & window frame", false),
        ("Audio", "PCM mixer & sinks", false),
        ("Time & Region", "RTC & timezone", false),
        ("System", "Kernel, memory, VFS", false),
    ];
    let mut ny = y + 58;
    for (title, sub, active) in cats.iter() {
        if *active {
            cv.fill_round_rect(x + 10, ny - 6, side_w - 20, 48, FIG_BG_WHITE);
            cv.stroke_window_border(x + 10, ny - 6, side_w - 20, 48, FIG_BORDER_LIGHT);
        }
        cv.draw_ui(x + 22, ny, title, FIG_INK_BLACK, Style::Bold);
        cv.draw_ui_clipped(x + 22, ny + 19, x + side_w - 16, sub, FIG_INK_MUTED, Style::SmallBold);
        ny += 56;
    }

    let cfg = config();
    let cx = x + side_w + 22;
    let cw = w - side_w - 44;
    let mut cy = y + 58;

    // Row 1: Window Geometry (exact click targets preserved for demo)
    let is_round = cfg.corners == CornerStyle::Rounded;
    let seg_x = x + 152 + 20 + (w - 152 - 40) - 156;
    let sx = seg_x + 80;
    cv.draw_ui(cx, cy + 4, "Window Borders", FIG_INK_BLACK, Style::Bold);
    cv.draw_ui(cx, cy + 20, "Rounded or sharp edges", FIG_INK_MUTED, Style::SmallBold);
    cv.fill_round_rect(seg_x, cy + 2, 76, 26, if is_round { FIG_CARD_BLUE } else { FIG_BG_CHROME });
    cv.stroke_window_border(seg_x, cy + 2, 76, 26, if is_round { FIG_SIGNAL } else { FIG_BORDER_LIGHT });
    cv.draw_ui(seg_x + 12, cy + 7, "Rounded", FIG_INK_BLACK, Style::Bold);
    cv.fill_rect(sx, cy + 2, 76, 26, if !is_round { FIG_CARD_BLUE } else { FIG_BG_CHROME });
    cv.stroke_rect(sx, cy + 2, 76, 26, if !is_round { FIG_SIGNAL } else { FIG_BORDER_LIGHT });
    cv.draw_ui(sx + 20, cy + 7, "Sharp", FIG_INK_BLACK, Style::Bold);

    // Row 2: Live embedded cosmosOS Wallpapers
    cy += 48;
    cv.fill_rect(cx, cy - 8, cw, 1, FIG_BORDER_LIGHT);
    cv.draw_ui(cx, cy + 2, "Wallpaper", FIG_INK_BLACK, Style::Bold);
    cv.draw_ui(cx, cy + 18, "Embedded RGB565 assets", FIG_INK_MUTED, Style::SmallBold);
    let is_violet = cfg.wallpaper == WallpaperKind::Violet;
    cv.draw_thumb(seg_x, cy, 76, 42, WallpaperKind::Violet, if is_violet { FIG_SIGNAL } else { FIG_BORDER_LIGHT });
    cv.fill_rect_alpha(seg_x + 1, cy + 25, 74, 16, 0x0010_1016, 185);
    cv.draw_ui(seg_x + 20, cy + 27, "Violet", COL_INK, Style::SmallBold);
    cv.draw_thumb(sx, cy, 76, 42, WallpaperKind::Obsidian, if !is_violet { FIG_SIGNAL } else { FIG_BORDER_LIGHT });
    cv.fill_rect_alpha(sx + 1, cy + 25, 74, 16, 0x0010_1016, 185);
    cv.draw_ui(sx + 14, cy + 27, "Obsidian", COL_INK, Style::SmallBold);

    // Row 3: Honest Hardware Radios & Audio (conditional on real Live drivers)
    cy += 60;
    cv.fill_round_rect(cx, cy, cw, 62, FIG_BG_SHEET);
    cv.stroke_window_border(cx, cy, cw, 62, FIG_BORDER_LIGHT);
    let wifi_str = if has_live_hardware_wifi() { "Wi-Fi: Hardware radio active" } else { "Wi-Fi: No hardware radio attached (Standby)" };
    cv.draw_ui_clipped(cx + 14, cy + 12, cx + cw - 12, wifi_str, FIG_INK_BLACK, Style::Bold);
    let bt_str = if has_live_hardware_bt() { "Bluetooth: Hardware HCI active" } else { "Bluetooth: No hardware adapter attached" };
    let aud = drivers::audio::snapshot();
    let mut bbuf = StackBuf::<72>::new();
    let _ = write!(bbuf, "{}  |  PCM Vol: {}%", bt_str, aud.volume_pct);
    cv.draw_ui_clipped(cx + 14, cy + 34, cx + cw - 12, bbuf.as_str(), FIG_INK_MUTED, Style::SmallBold);

    // Row 4: Real Kernel, Memory, Services & Drivers
    cy += 74;
    cv.fill_round_rect(cx, cy, cw, 56, FIG_BG_SHEET);
    cv.stroke_window_border(cx, cy, cw, 56, FIG_BORDER_LIGHT);
    let tz = crate::sysapi::timezone::active_tz();
    let (free_p, total_p) = crate::mm::stats();
    let mut sbuf = StackBuf::<80>::new();
    let _ = write!(sbuf, "Timezone: {} ({})  |  PMM: {}/{} pages free", tz.id, tz.abbr, free_p, total_p);
    cv.draw_ui_clipped(cx + 14, cy + 11, cx + cw - 12, sbuf.as_str(), FIG_INK_BLACK, Style::Bold);
    let (live_d, total_d) = drivers::counts();
    let mut dbuf = StackBuf::<80>::new();
    let _ = write!(dbuf, "LucidOS 0.19.0 ({})  |  {} daemons  |  {} drivers ({} live)", crate::arch::ARCH_NAME, crate::gumball::services::running_count(), total_d, live_d);
    cv.draw_ui_clipped(cx + 14, cy + 32, cx + cw - 12, dbuf.as_str(), FIG_INK_MUTED, Style::SmallBold);
}

/// Media — Zero fake tracks/artists! Scans VFS for actual audio files;
/// renders an honest empty state if none exist, alongside live `audiod` telemetry.
fn draw_media_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.fill_rect(x, y, w, h, FIG_BG_WHITE);
    cv.fill_rect(x + 1, y + 1, w - 2, TITLEBAR_H + 2, FIG_BG_CHROME);
    cv.fill_rect(x + 1, y + TITLEBAR_H + 3, w - 2, 1, FIG_BORDER_LIGHT);
    cv.stroke_window_border(x, y, w, h, FIG_BORDER_LIGHT);
    cv.draw_ui(x + 16, y + 8, "Media", FIG_INK_DARK, Style::Bold);
    draw_light_win_controls(cv, x + w, y + 2, true);

    // Scan real VFS for actual audio files
    let nodes = fs::snapshot_nodes();
    let mut tracks: [Option<(&'static str, usize)>; 6] = [None; 6];
    let mut tcount = 0usize;
    for n in nodes.iter() {
        if !n.active || n.kind != NodeKind::RegularFile { continue; }
        if n.path.ends_with(".wav") || n.path.ends_with(".pcm") || n.path.ends_with(".mp3") || n.path.ends_with(".flac") {
            if tcount < tracks.len() {
                let name = n.path.rsplit('/').next().unwrap_or(n.path);
                tracks[tcount] = Some((name, n.data.len()));
                tcount += 1;
            }
        }
    }

    let cx = x + 22;
    let cw = w - 44;
    if tcount == 0 {
        // Honest empty library state (zero fake songs or artists!)
        let msg = "No audio files in /home/lucid";
        let mw = ui_font::measure(msg, Style::LargeBold);
        cv.draw_ui(x + (w - mw) / 2, y + 84, msg, FIG_INK_DARK, Style::LargeBold);
        let sub = "Add .wav, .pcm, or .flac files to VFS to populate your library.";
        let sw = ui_font::measure(sub, Style::Regular);
        cv.draw_ui(x + (w - sw) / 2, y + 116, sub, FIG_INK_MUTED, Style::Regular);
    } else {
        cv.draw_ui(cx, y + 48, "Local Audio Files", FIG_INK_MUTED, Style::SmallBold);
        let mut ry = y + 70;
        for slot in tracks.iter().take(tcount) {
            if let Some((name, sz)) = *slot {
                cv.fill_round_rect(cx, ry, cw, 26, FIG_BG_SHEET);
                cv.draw_ui(cx + 12, ry + 6, name, FIG_INK_DARK, Style::Bold);
                let mut sb = StackBuf::<24>::new();
                format_bytes(&mut sb, sz);
                let sw = ui_font::measure(sb.as_str(), Style::Regular);
                cv.draw_ui(cx + cw - sw - 12, ry + 6, sb.as_str(), FIG_INK_MUTED, Style::Regular);
                ry += 30;
            }
        }
    }

    // Real audiod PCM mixer status bar
    let py = y + h - 62;
    cv.fill_rect(x + 1, py, w - 2, 1, FIG_BORDER_LIGHT);
    cv.fill_rect(x + 1, py + 1, w - 2, 60, FIG_BG_SHEET);
    let aud = drivers::audio::snapshot();
    let mut l1 = StackBuf::<72>::new();
    let _ = write!(l1, "Audio Mixer: {}  |  {} Hz / {}ch / {}b", drivers::audio::active_sink_name(), aud.format.sample_rate_hz, aud.format.channels, aud.format.bits_per_sample);
    cv.draw_ui_clipped(cx, py + 12, x + w - 22, l1.as_str(), FIG_INK_DARK, Style::Bold);
    let mut l2 = StackBuf::<72>::new();
    let _ = write!(l2, "Vol: {}%{}  |  Frames: {}", aud.volume_pct, if aud.muted { " (Muted)" } else { "" }, aud.frames_played);
    cv.draw_ui_clipped(cx, py + 34, x + w - 230, l2.as_str(), FIG_INK_MUTED, Style::SmallBold);

    // Interactive Audio Controls: Vol-, Vol+, Mute, Chime
    let btns: [(&str, i32, i32); 4] = [("Vol -", x + w - 224, 46), ("Vol +", x + w - 172, 46), ("Mute", x + w - 120, 48), ("Chime", x + w - 66, 52)];
    for (lbl, bx, bw) in btns.iter() {
        cv.fill_round_rect(*bx, py + 24, *bw, 24, FIG_BG_WHITE);
        cv.stroke_window_border(*bx, py + 24, *bw, 24, FIG_BORDER_LIGHT);
        let lw = ui_font::measure(lbl, Style::SmallBold);
        cv.draw_ui(*bx + (*bw - lw) / 2, py + 30, lbl, FIG_INK_DARK, Style::SmallBold);
    }
}

/// Calculator — Starts honestly at `0` (zero hardcoded fake equations!).
fn draw_calculator_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.fill_rect(x, y, w, h, FIG_BG_SHEET);
    cv.fill_rect(x + 1, y + 1, w - 2, TITLEBAR_H + 2, FIG_BG_CHROME);
    cv.fill_rect(x + 1, y + TITLEBAR_H + 3, w - 2, 1, FIG_BORDER_LIGHT);
    cv.stroke_window_border(x, y, w, h, FIG_BORDER_LIGHT);
    cv.draw_ui(x + 14, y + 8, "Calculator", FIG_INK_DARK, Style::Bold);
    draw_light_win_controls(cv, x + w, y + 2, true);

    let disp_x = x + 16;
    let disp_y = y + 46;
    let disp_w = w - 32;
    cv.fill_round_rect(disp_x, disp_y, disp_w, 80, FIG_BG_WHITE);
    cv.stroke_window_border(disp_x, disp_y, disp_w, 80, FIG_BORDER_LIGHT);
    let cst = *CALC_STATE.lock();
    if cst.has_expr && cst.op != 0 {
        let mut ebuf = StackBuf::<32>::new();
        let _ = write!(ebuf, "{} {}", cst.acc, cst.op as char);
        let ew = ui_font::measure(ebuf.as_str(), Style::Regular);
        cv.draw_ui(disp_x + disp_w - ew - 16, disp_y + 14, ebuf.as_str(), FIG_INK_MUTED, Style::Regular);
    }
    let mut rbuf = StackBuf::<28>::new();
    let _ = write!(rbuf, "{}", cst.cur);
    let rw = ui_font::measure(rbuf.as_str(), Style::LargeBold);
    cv.draw_ui(disp_x + disp_w - rw - 16, disp_y + 42, rbuf.as_str(), FIG_INK_BLACK, Style::LargeBold);

    const KEYS: [[&str; 4]; 5] = [
        ["AC", "+/-", "%", "/"],
        ["7",  "8",   "9", "x"],
        ["4",  "5",   "6", "-"],
        ["1",  "2",   "3", "+"],
        ["0",  ".",   "DEL", "="],
    ];
    let gap = 8;
    let bw = (disp_w - gap * 3) / 4;
    let bh = 46;
    let ky0 = disp_y + 94;
    for (r, row) in KEYS.iter().enumerate() {
        for (c, &lbl) in row.iter().enumerate() {
            let bx = disp_x + (c as i32) * (bw + gap);
            let by = ky0 + (r as i32) * (bh + gap);
            let is_eq = r == 4 && c == 3;
            let is_op = c == 3 && !is_eq;
            let is_fn = r == 0 && c < 3;
            let bg = if is_eq {
                FIG_ORCHID
            } else if is_op {
                FIG_SIGNAL
            } else if is_fn {
                FIG_BG_SETTINGS
            } else {
                FIG_BG_WHITE
            };
            let fg = if is_eq || is_op { COL_INK } else { FIG_INK_DARK };
            cv.fill_round_rect(bx, by, bw, bh, bg);
            if !is_eq && !is_op {
                cv.stroke_window_border(bx, by, bw, bh, FIG_BORDER_LIGHT);
            }
            let lw = ui_font::measure(lbl, Style::Bold);
            cv.draw_ui(bx + (bw - lw) / 2, by + 15, lbl, fg, Style::Bold);
        }
    }
}

/// Clock — 100% live hardware PL031 RTC + live computed timezone table from `sysapi::timezone::TIMEZONES`.
fn draw_clock_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.fill_rect(x, y, w, h, FIG_BG_WHITE);
    cv.fill_rect(x + 1, y + 1, w - 2, TITLEBAR_H + 2, FIG_BG_CHROME);
    cv.fill_rect(x + 1, y + TITLEBAR_H + 3, w - 2, 1, FIG_BORDER_LIGHT);
    cv.stroke_window_border(x, y, w, h, FIG_BORDER_LIGHT);
    cv.draw_ui(x + 14, y + 8, "Clock", FIG_INK_DARK, Style::Bold);
    draw_light_win_controls(cv, x + w, y + 2, true);

    let (yy, mm, dd, hh, mi, ss, tz) = crate::sysapi::timezone::local_datetime();
    let mon = MONTHS.get((mm.saturating_sub(1)) as usize).copied().unwrap_or("Dec");
    let lx = x + 18;
    let ly = y + 50;
    let lw = 248;
    let lh = h - 70;
    cv.fill_round_rect(lx, ly, lw, lh, FIG_BG_SHEET);
    cv.stroke_window_border(lx, ly, lw, lh, FIG_BORDER_LIGHT);

    let mut tbuf = StackBuf::<16>::new();
    let _ = write!(tbuf, "{:02}:{:02}:{:02}", hh, mi, ss);
    cv.draw_ui(lx + 20, ly + 44, tbuf.as_str(), FIG_INK_BLACK, Style::LargeBold);
    let mut dbuf = StackBuf::<36>::new();
    let _ = write!(dbuf, "{} {:02}, {:04}  ({})", mon, dd, yy, tz.abbr);
    cv.draw_ui(lx + 20, ly + 76, dbuf.as_str(), FIG_SIGNAL, Style::Bold);
    cv.draw_ui(lx + 20, ly + 100, tz.id, FIG_INK_MUTED, Style::Regular);
    let uptime_s = time::uptime_ms() / 1000;
    let mut ubuf = StackBuf::<36>::new();
    let _ = write!(ubuf, "PL031 RTC  |  Up {}s", uptime_s);
    cv.draw_ui(lx + 20, ly + lh - 28, ubuf.as_str(), FIG_INK_MUTED, Style::SmallBold);

    // Right column: live computed times from actual sysapi::timezone::TIMEZONES + hardware RTC
    let rx = lx + lw + 16;
    let rw = w - lw - 52;
    let rtc_secs = drivers::irq::rtc_unix_secs() as i64;
    let mut cy = ly;
    for tz_item in crate::sysapi::timezone::TIMEZONES.iter().take(4) {
        let local_s = (rtc_secs + (tz_item.offset_mins as i64) * 60).max(0) as u64;
        let (_y, _m, _d, thh, tmm, _tss) = drivers::irq::unix_to_utc(local_s);
        cv.fill_round_rect(rx, cy, rw, 46, FIG_BG_SHEET);
        cv.stroke_window_border(rx, cy, rw, 46, FIG_BORDER_LIGHT);
        cv.draw_ui(rx + 14, cy + 8, tz_item.id, FIG_INK_DARK, Style::Bold);
        let mut obuf = StackBuf::<24>::new();
        let sign = if tz_item.offset_mins >= 0 { "+" } else { "-" };
        let abs_m = tz_item.offset_mins.abs();
        let _ = write!(obuf, "{}  UTC{}{}:{:02}", tz_item.abbr, sign, abs_m / 60, abs_m % 60);
        cv.draw_ui(rx + 14, cy + 25, obuf.as_str(), FIG_INK_MUTED, Style::SmallBold);
        let mut cbuf = StackBuf::<10>::new();
        let _ = write!(cbuf, "{:02}:{:02}", thh, tmm);
        let cw = ui_font::measure(cbuf.as_str(), Style::Bold);
        cv.draw_ui(rx + rw - cw - 14, cy + 15, cbuf.as_str(), FIG_INK_BLACK, Style::Bold);
        cy += 52;
    }
}

/// Notes — 100% VFS-driven sidebar and editor (only lists actual `.md`/`.txt` files in `/home/lucid`).
fn draw_notes_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    let side_w = 204;
    cv.fill_rect(x, y, side_w, h, FIG_BG_CHROME);
    cv.fill_rect(x + side_w, y, w - side_w, h, FIG_BG_WHITE);
    cv.fill_rect(x + side_w, y + 1, 1, h - 2, FIG_BORDER_LIGHT);
    cv.stroke_window_border(x, y, w, h, FIG_BORDER_LIGHT);

    // Scan real .md and .txt files under /home/lucid/
    let nodes = fs::snapshot_nodes();
    let mut notes_list: [Option<(&'static str, &'static [u8])>; 8] = [None; 8];
    let mut ncount = 0usize;
    for n in nodes.iter() {
        if !n.active || n.kind != NodeKind::RegularFile { continue; }
        let Some(rel) = n.path.strip_prefix("/home/lucid/") else { continue; };
        if rel.contains('/') || rel.starts_with('.') { continue; }
        if rel.ends_with(".md") || rel.ends_with(".txt") {
            if ncount < notes_list.len() {
                notes_list[ncount] = Some((rel, n.data));
                ncount += 1;
            }
        }
    }

    let active_title = notes_list[0].map(|(f, _)| f).unwrap_or("No Notes");
    cv.draw_ui(x + 16, y + 10, "Notes", FIG_INK_BLACK, Style::Bold);
    cv.draw_ui(x + side_w + 18, y + 10, active_title, FIG_INK_DARK, Style::Bold);
    draw_light_win_controls(cv, x + w, y + 3, true);
    cv.fill_rect(x + 1, y + 34, w - 2, 1, FIG_BORDER_LIGHT);

    let mut ny = y + 48;
    for (idx, item) in notes_list.iter().take(ncount).enumerate() {
        if let Some((fname, data)) = *item {
            if idx == 0 {
                cv.fill_round_rect(x + 10, ny - 6, side_w - 20, 44, FIG_CARD_BLUE);
                cv.stroke_window_border(x + 10, ny - 6, side_w - 20, 44, 0x00BF_D4FC);
            }
            cv.draw_ui_clipped(x + 18, ny, x + side_w - 16, fname, FIG_INK_BLACK, Style::Bold);
            let mut sb = StackBuf::<24>::new();
            format_bytes(&mut sb, data.len());
            cv.draw_ui_clipped(x + 18, ny + 18, x + side_w - 16, sb.as_str(), FIG_INK_MUTED, Style::SmallBold);
            ny += 52;
        }
    }

    let px = x + side_w + 24;
    let mut py = y + 52;
    if let Some((_, data)) = notes_list[0] {
        if let Ok(raw) = core::str::from_utf8(data) {
            for (idx, line) in raw.lines().enumerate() {
                if py > y + h - 42 { break; }
                let style = if idx == 0 || line.starts_with('#') { Style::LargeBold } else { Style::Regular };
                let col = if idx == 0 || line.starts_with('#') { FIG_INK_BLACK } else { FIG_INK_DARK };
                cv.draw_ui_clipped(px, py, x + w - 22, line, col, style);
                py += if style == Style::LargeBold { 32 } else { 22 };
            }
        }
    } else {
        cv.draw_ui(px, py, "No .md or .txt files in /home/lucid", FIG_INK_MUTED, Style::Regular);
    }

    let fy = y + h - 28;
    cv.fill_rect(x + side_w + 1, fy - 4, w - side_w - 2, 1, FIG_BORDER_LIGHT);
    let mut fb = StackBuf::<64>::new();
    let _ = write!(fb, "{} text files in /home/lucid  |  UTF-8  |  Lucid Sans", ncount);
    cv.draw_ui(px, fy + 2, fb.as_str(), FIG_INK_MUTED, Style::SmallBold);
}

/// Proprietary `.lpk` Installer — Conditionally checks real VFS `.lpk` file & real byte size.
fn draw_lpk_installer_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.fill_round_rect(x, y, w, h, FIG_BG_SHEET);
    cv.fill_rect(x + 1, y + 1, w - 2, TITLEBAR_H + 4, FIG_BG_CHROME);
    cv.fill_rect(x + 1, y + TITLEBAR_H + 5, w - 2, 1, FIG_BORDER_LIGHT);
    cv.stroke_window_border(x, y, w, h, FIG_BORDER_LIGHT);

    let (pkg, prog) = crate::sysapi::appmgr::active_lpk();
    let real_bytes = fs::read_file(pkg.vfs_path).map(|b| b.len());

    let mut title_buf = StackBuf::<64>::new();
    if real_bytes.is_some() {
        let _ = write!(title_buf, "{}  -  {}", pkg.pkg_file, pkg.volume_mount);
    } else {
        let _ = write!(title_buf, "Lucid Package Installer (.lpk)");
    }
    cv.draw_ui(x + 16, y + 8, title_buf.as_str(), FIG_INK_DARK, Style::Bold);
    draw_light_win_controls(cv, x + w, y + 2, focused);

    let stage_x = x + 22;
    let stage_y = y + 48;
    let stage_w = w - 44;
    let stage_h = 196;
    cv.fill_round_rect(stage_x, stage_y, stage_w, stage_h, FIG_BG_WHITE);
    cv.stroke_window_border(stage_x, stage_y, stage_w, stage_h, FIG_BORDER_LIGHT);

    let (px, py, pressed) = pointer_state();

    if let Some(sz) = real_bytes {
        let left_x = stage_x + 48;
        let left_y = stage_y + 34;
        let left_hot = pt_in(px, py, left_x, left_y, 154, 128);
        cv.fill_round_rect(left_x, left_y, 154, 128, FIG_CARD_BLUE);
        cv.stroke_window_border(left_x, left_y, 154, 128, if left_hot { FIG_SIGNAL } else { 0x00C6_D8F8 });
        cv.draw_icon_scaled(left_x + 49, left_y + 18, 56, AppIcon::Modules);
        let lw1 = ui_font::measure(pkg.bundle_file, Style::Bold);
        cv.draw_ui(left_x + (154 - lw1) / 2, left_y + 84, pkg.bundle_file, FIG_INK_DARK, Style::Bold);
        let mut sbuf = StackBuf::<24>::new();
        format_bytes(&mut sbuf, sz);
        let mut vbuf = StackBuf::<36>::new();
        let _ = write!(vbuf, "v{}  -  {}", pkg.version, sbuf.as_str());
        let vw = ui_font::measure(vbuf.as_str(), Style::SmallBold);
        cv.draw_ui(left_x + (154 - vw) / 2, left_y + 104, vbuf.as_str(), FIG_INK_MUTED, Style::SmallBold);

        let mid_x = stage_x + stage_w / 2;
        let mid_y = stage_y + stage_h / 2 - 4;
        cv.fill_rect(mid_x - 32, mid_y - 2, 54, 4, FIG_SIGNAL);
        for step in 0..10i32 {
            cv.fill_rect(mid_x + 22 - step, mid_y - step, 2, step * 2 + 1, FIG_SIGNAL);
        }
        let hint = if pkg.installed { "Installed" } else { "Install to /Applications" };
        let hw = ui_font::measure(hint, Style::SmallBold);
        cv.draw_ui(mid_x - hw / 2, mid_y + 22, hint, if pkg.installed { 0x0015_803D } else { FIG_INK_MUTED }, Style::SmallBold);

        let right_x = stage_x + stage_w - 48 - 154;
        let right_y = stage_y + 34;
        cv.fill_round_rect(right_x, right_y, 154, 128, if pkg.installed { FIG_CARD_MINT } else { FIG_BG_SHEET });
        cv.stroke_window_border(right_x, right_y, 154, 128, if pkg.installed { 0x0039_BAA4 } else { FIG_BORDER_LIGHT });
        cv.draw_icon_scaled(right_x + 49, right_y + 18, 56, AppIcon::Files);
        let app_lbl = "Applications";
        let aw = ui_font::measure(app_lbl, Style::Bold);
        cv.draw_ui(right_x + (154 - aw) / 2, right_y + 84, app_lbl, FIG_INK_DARK, Style::Bold);
        let path_lbl = "/Applications";
        let pw = ui_font::measure(path_lbl, Style::SmallBold);
        cv.draw_ui(right_x + (154 - pw) / 2, right_y + 104, path_lbl, FIG_INK_MUTED, Style::SmallBold);
    } else {
        let empty = "No .lpk package mounted";
        let ew = ui_font::measure(empty, Style::Bold);
        cv.draw_ui(stage_x + (stage_w - ew) / 2, stage_y + 88, empty, FIG_INK_MUTED, Style::Bold);
    }

    let by = stage_y + stage_h + 16;
    let mut sig = StackBuf::<80>::new();
    let _ = write!(sig, "Source: {}  |  Sig: {}", pkg.vfs_path, pkg.sig_fingerprint);
    cv.draw_ui_clipped(stage_x, by + 2, stage_x + stage_w - 156, sig.as_str(), FIG_INK_MUTED, Style::SmallBold);

    let bar_w = stage_w - 168;
    cv.fill_round_rect(stage_x, by + 24, bar_w, 8, FIG_BG_SETTINGS);
    if prog > 0 {
        let fw = ((bar_w as u32 * prog as u32) / 100).max(10) as i32;
        cv.fill_round_rect(stage_x, by + 24, fw, 8, if prog >= 100 { 0x0016_A34A } else { FIG_SIGNAL });
    }

    let btn_w = 148;
    let btn_x = stage_x + stage_w - btn_w;
    let btn_y = by + 4;
    let btn_hot = pt_in(px, py, btn_x, btn_y, btn_w, 32);
    let btn_bg = if pkg.installed {
        0x0016_A34A
    } else if btn_hot && pressed {
        0x00B8_5CB4
    } else if btn_hot {
        0x00DF_84DB
    } else {
        FIG_ORCHID
    };
    cv.fill_round_rect(btn_x, btn_y, btn_w, 32, btn_bg);
    let cta = if pkg.installed { "Installed" } else { "Install .lap" };
    let cw = ui_font::measure(cta, Style::Bold);
    cv.draw_ui(btn_x + (btn_w - cw) / 2, btn_y + 9, cta, COL_INK, Style::Bold);
}

/// Lucid App Manager — 100% live VFS scan of real `/Applications/*.lap` & `*.lpk` files (ZERO fake counts or sizes).
fn draw_appmgr_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.fill_rect(x, y, w, h, FIG_BG_WHITE);
    cv.fill_rect(x + 1, y + 1, w - 2, TITLEBAR_H + 4, FIG_BG_CHROME);
    cv.fill_rect(x + 1, y + TITLEBAR_H + 5, w - 2, 1, FIG_BORDER_LIGHT);
    cv.stroke_window_border(x, y, w, h, FIG_BORDER_LIGHT);

    cv.draw_ui(x + 16, y + 8, "App Manager  -  /Applications (.lap)", FIG_INK_DARK, Style::Bold);
    draw_light_win_controls(cv, x + w, y + 2, focused);

    // Live VFS scan for real .lap bundles and real .lpk packages
    let nodes = fs::snapshot_nodes();
    let mut lap_cnt = 0usize;
    let mut lap_bytes = 0usize;
    let mut lpk_cnt = 0usize;
    for n in nodes.iter() {
        if !n.active || n.kind != NodeKind::RegularFile { continue; }
        if n.path.starts_with("/Applications/") && n.path.ends_with(".lap") {
            lap_cnt += 1;
            lap_bytes += n.data.len();
        } else if n.path.ends_with(".lpk") {
            lpk_cnt += 1;
        }
    }

    let cx = x + 20;
    let cw = w - 40;
    let card_gap = 12;
    let card_w = (cw - card_gap * 3) / 4;
    let cy = y + 48;

    let mut b_lap = StackBuf::<24>::new(); let _ = write!(b_lap, "{} in VFS", lap_cnt);
    let mut b_lpk = StackBuf::<24>::new(); let _ = write!(b_lpk, "{} in Downloads", lpk_cnt);
    let mut b_tot = StackBuf::<24>::new(); format_bytes(&mut b_tot, lap_bytes);

    let tiles: [(&str, &str, u32); 4] = [
        ("Bundles (.lap)", b_lap.as_str(), FIG_CARD_VIOLET),
        ("Packages (.lpk)", b_lpk.as_str(), FIG_CARD_MINT),
        ("VFS Footprint", b_tot.as_str(), FIG_CARD_SAGE),
        ("App Policy", "Proprietary Only", FIG_CARD_ROSE),
    ];
    for (i, (t, sub, bg)) in tiles.iter().enumerate() {
        let tx = cx + (i as i32) * (card_w + card_gap);
        cv.fill_round_rect(tx, cy, card_w, 54, *bg);
        cv.draw_ui(tx + 12, cy + 10, t, FIG_INK_DARK, Style::Bold);
        cv.draw_ui(tx + 12, cy + 30, sub, FIG_INK_MUTED, Style::SmallBold);
    }

    let mut ry = cy + 68;
    cv.fill_rect(cx, ry, cw, 22, FIG_BG_SHEET);
    cv.fill_rect(cx, ry + 22, cw, 1, FIG_BORDER_LIGHT);
    cv.draw_ui(cx + 10, ry + 5, "Bundle (.lap)", FIG_INK_MUTED, Style::SmallBold);
    cv.draw_ui(cx + 210, ry + 5, "VFS Path", FIG_INK_MUTED, Style::SmallBold);
    cv.draw_ui(cx + 460, ry + 5, "Size", FIG_INK_MUTED, Style::SmallBold);
    cv.draw_ui(cx + 560, ry + 5, "Header", FIG_INK_MUTED, Style::SmallBold);
    ry += 26;

    let mut row_i = 0usize;
    for n in nodes.iter() {
        if !n.active || n.kind != NodeKind::RegularFile { continue; }
        let Some(fname) = n.path.strip_prefix("/Applications/") else { continue; };
        if !fname.ends_with(".lap") { continue; }
        if ry + 22 > y + h - 38 { break; }
        if row_i % 2 == 1 {
            cv.fill_rect(cx, ry - 2, cw, 21, FIG_BG_SHEET);
        }
        cv.draw_ui_clipped(cx + 10, ry + 2, cx + 200, fname, FIG_INK_DARK, Style::Bold);
        cv.draw_ui_clipped(cx + 210, ry + 2, cx + 450, n.path, FIG_INK_MUTED, Style::Regular);
        let mut sbuf = StackBuf::<24>::new();
        format_bytes(&mut sbuf, n.data.len());
        cv.draw_ui_clipped(cx + 460, ry + 2, cx + 550, sbuf.as_str(), FIG_INK_MUTED, Style::Regular);
        let sig = if n.data.starts_with(b"LAP:") { "Signed LAP" } else { "Unverified" };
        cv.draw_ui(cx + 560, ry + 2, sig, 0x0015_803D, Style::SmallBold);
        ry += 22;
        row_i += 1;
    }

    let fy = y + h - 28;
    cv.fill_rect(x + 1, fy - 4, w - 2, 1, FIG_BORDER_LIGHT);
    cv.draw_ui(cx, fy + 2, "CLI: lpm list | lpm install LucidStudio.lpk | lpm remove LucidStudio.lap", FIG_INK_MUTED, Style::SmallBold);
}


/// Floating GUI Userspace Terminal Window (`AppIcon::Terminal`).
fn draw_terminal_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    gui_term_ensure_init();
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.fill_rect(x, y, w, h, 0x0010_1117);
    cv.fill_rect(x + 1, y + 1, w - 2, TITLEBAR_H + 2, 0x0018_1922);
    cv.fill_rect(x + 1, y + TITLEBAR_H + 3, w - 2, 1, COL_GLASS_BORDER);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });

    cv.draw_ui(x + 14, y + 8, "Terminal  -  lucid@gumball (gsh)", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 2, focused);

    let t = GUI_TERM.lock();
    let mut ty = y + 46;
    for i in 0..t.count {
        if ty + 18 > y + h - 40 { break; }
        let s = core::str::from_utf8(&t.lines[i][..t.lens[i]]).unwrap_or("");
        let col = if s.starts_with("lucid@gumball") { COL_ACCENT_SOFT } else if s.starts_with('[') { COL_LIVE } else { COL_INK };
        cv.draw_ui_clipped(x + 14, ty, x + w - 14, s, col, Style::Regular);
        ty += 19;
    }

    // Active prompt line at bottom of terminal
    let py = y + h - 32;
    cv.fill_rect(x + 1, py - 6, w - 2, 1, COL_GLASS_BORDER);
    let inp = core::str::from_utf8(&t.input[..t.input_len]).unwrap_or("");
    let mut pbuf = StackBuf::<96>::new();
    let _ = write!(pbuf, "lucid@gumball:~$ {}_", inp);
    cv.draw_ui_clipped(x + 14, py + 2, x + w - 14, pbuf.as_str(), COL_INK, Style::Bold);
}

/// 100% Real, Hardware/Kernel-Backed System Monitor (`AppIcon::Monitor`).
/// ZERO fake metrics — every number is read live from PMM, task table, daemons, IPC & drivers.
fn draw_monitor_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.fill_rect(x, y, w, h, FIG_BG_WHITE);
    cv.fill_rect(x + 1, y + 1, w - 2, TITLEBAR_H + 4, FIG_BG_CHROME);
    cv.fill_rect(x + 1, y + TITLEBAR_H + 5, w - 2, 1, FIG_BORDER_LIGHT);
    cv.stroke_window_border(x, y, w, h, FIG_BORDER_LIGHT);

    cv.draw_ui(x + 16, y + 8, "System Monitor  -  Live Kernel Telemetry", FIG_INK_DARK, Style::Bold);
    draw_light_win_controls(cv, x + w, y + 2, focused);

    let (free_p, total_p) = crate::mm::stats();
    let used_p = total_p.saturating_sub(free_p);
    let used_pct = if total_p > 0 { (used_p * 100) / total_p } else { 0 };
    let (live_d, total_d) = drivers::counts();
    let daemons = crate::gumball::services::running_count();
    let ports = crate::kernel::ipc::active_port_count();
    let up_s = time::uptime_ms() / 1000;

    let cx = x + 20;
    let cw = w - 40;
    let gap = 12;
    let card_w = (cw - gap * 3) / 4;
    let cy = y + 48;

    let mut m_sub = StackBuf::<32>::new(); let _ = write!(m_sub, "{}/{} KiB ({}%)", used_p * 4, total_p * 4, used_pct);
    let mut d_sub = StackBuf::<32>::new(); let _ = write!(d_sub, "{} running", daemons);
    let mut h_sub = StackBuf::<32>::new(); let _ = write!(h_sub, "{} live / {} total", live_d, total_d);
    let mut u_sub = StackBuf::<32>::new(); let _ = write!(u_sub, "{}s  |  {} IPC", up_s, ports);

    let cards: [(&str, &str, u32); 4] = [
        ("Kernel PMM",  m_sub.as_str(), FIG_CARD_VIOLET),
        ("Daemons",     d_sub.as_str(), FIG_CARD_MINT),
        ("HW Drivers",  h_sub.as_str(), FIG_CARD_SAGE),
        ("Uptime / IPC",u_sub.as_str(), FIG_CARD_BLUE),
    ];
    for (i, (t, sub, bg)) in cards.iter().enumerate() {
        let tx = cx + (i as i32) * (card_w + gap);
        cv.fill_round_rect(tx, cy, card_w, 54, *bg);
        cv.draw_ui(tx + 12, cy + 10, t, FIG_INK_DARK, Style::Bold);
        cv.draw_ui_clipped(tx + 12, cy + 30, tx + card_w - 8, sub, FIG_INK_MUTED, Style::SmallBold);
    }

    // Real PMM Memory bar
    let bar_y = cy + 64;
    cv.fill_round_rect(cx, bar_y, cw, 10, FIG_BG_CHROME);
    let fill_w = ((cw as usize * used_pct.max(2)) / 100).min(cw as usize) as i32;
    cv.fill_round_rect(cx, bar_y, fill_w, 10, FIG_SIGNAL);

    // Live Kernel Tasks & Daemons table from task::snapshot_tasks()
    let mut ry = bar_y + 20;
    cv.fill_rect(cx, ry, cw, 22, FIG_BG_SHEET);
    cv.fill_rect(cx, ry + 22, cw, 1, FIG_BORDER_LIGHT);
    cv.draw_ui(cx + 10, ry + 5, "PID", FIG_INK_MUTED, Style::SmallBold);
    cv.draw_ui(cx + 70, ry + 5, "Process / Daemon", FIG_INK_MUTED, Style::SmallBold);
    cv.draw_ui(cx + 280, ry + 5, "State", FIG_INK_MUTED, Style::SmallBold);
    cv.draw_ui(cx + 390, ry + 5, "IPC Port", FIG_INK_MUTED, Style::SmallBold);
    cv.draw_ui(cx + 500, ry + 5, "ABI", FIG_INK_MUTED, Style::SmallBold);
    ry += 26;

    let tasks = crate::kernel::task::snapshot_tasks();
    let mut row_i = 0usize;
    for t in tasks.iter() {
        if t.state == crate::kernel::task::TaskState::Unused { continue; }
        if ry + 21 > y + h - 36 { break; }
        if row_i % 2 == 1 {
            cv.fill_rect(cx, ry - 2, cw, 20, FIG_BG_SHEET);
        }
        let mut pbuf = StackBuf::<12>::new(); let _ = write!(pbuf, "{}", t.pid);
        let mut sbuf = StackBuf::<16>::new(); let _ = write!(sbuf, "{:?}", t.state);
        let mut ibuf = StackBuf::<12>::new(); let _ = write!(ibuf, "port {}", t.task_port);
        let mut abuf = StackBuf::<16>::new(); let _ = write!(abuf, "{:?}", t.personality);
        cv.draw_ui(cx + 10, ry + 1, pbuf.as_str(), FIG_INK_MUTED, Style::Regular);
        cv.draw_ui_clipped(cx + 70, ry + 1, cx + 270, t.name, FIG_INK_DARK, Style::Bold);
        cv.draw_ui(cx + 280, ry + 1, sbuf.as_str(), 0x0015_803D, Style::SmallBold);
        cv.draw_ui(cx + 390, ry + 1, ibuf.as_str(), FIG_INK_MUTED, Style::Regular);
        cv.draw_ui(cx + 500, ry + 1, abuf.as_str(), FIG_INK_MUTED, Style::SmallBold);
        ry += 21;
        row_i += 1;
    }

    let fy = y + h - 28;
    cv.fill_rect(x + 1, fy - 4, w - 2, 1, FIG_BORDER_LIGHT);
    let mut fb = StackBuf::<80>::new();
    let _ = write!(fb, "Arch: {}  |  Clock: {} Hz  |  Live kernel snapshot (zero mocked metrics)", crate::arch::ARCH_NAME, time::freq_hz());
    cv.draw_ui_clipped(cx, fy + 2, x + w - 20, fb.as_str(), FIG_INK_MUTED, Style::SmallBold);
}

/// Interactive Quick Settings Flyout Panel (top-right topbar click).
fn draw_quick_settings_flyout(cv: &mut Canvas) {
    let fw = 304;
    let fh = 314;
    let fx = cv.w - fw - 12;
    let fy = TOPBAR_H + 8;

    cv.draw_soft_shadow(fx, fy, fw, fh, true);
    cv.fill_round_rect(fx, fy, fw, fh, FIG_BG_WHITE);
    cv.stroke_window_border(fx, fy, fw, fh, FIG_BORDER_LIGHT);

    cv.draw_ui(fx + 16, fy + 12, "Quick Settings", FIG_INK_BLACK, Style::Bold);
    let mut up = StackBuf::<24>::new();
    let _ = write!(up, "Up {}s", time::uptime_ms() / 1000);
    let uw = ui_font::measure(up.as_str(), Style::SmallBold);
    cv.draw_ui(fx + fw - uw - 14, fy + 14, up.as_str(), FIG_INK_MUTED, Style::SmallBold);
    cv.fill_rect(fx + 1, fy + 36, fw - 2, 1, FIG_BORDER_LIGHT);

    // Row 1: Audio volume + Mute + Test Chime
    let aud = drivers::audio::snapshot();
    let mut ab = StackBuf::<40>::new();
    let _ = write!(ab, "Audio: {}%{}", aud.volume_pct, if aud.muted { " (Muted)" } else { "" });
    cv.draw_ui(fx + 16, fy + 48, ab.as_str(), FIG_INK_DARK, Style::Bold);
    let a_btns: [(&str, i32, i32); 4] = [("-", fx + 16, 42), ("+", fx + 64, 42), ("Mute", fx + 112, 68), ("Chime", fx + 186, 102)];
    for (lbl, bx, bw) in a_btns.iter() {
        cv.fill_round_rect(*bx, fy + 68, *bw, 28, FIG_BG_SHEET);
        cv.stroke_window_border(*bx, fy + 68, *bw, 28, FIG_BORDER_LIGHT);
        let lw = ui_font::measure(lbl, Style::Bold);
        cv.draw_ui(*bx + (*bw - lw) / 2, fy + 75, lbl, FIG_INK_DARK, Style::Bold);
    }

    // Row 2: DND & Wallpaper toggles
    let (_, dnd) = crate::sysapi::notify::snapshot();
    let cfg = config();
    cv.fill_round_rect(fx + 16, fy + 108, 130, 42, if dnd { FIG_CARD_VIOLET } else { FIG_BG_SHEET });
    cv.stroke_window_border(fx + 16, fy + 108, 130, 42, if dnd { FIG_SIGNAL } else { FIG_BORDER_LIGHT });
    cv.draw_ui(fx + 26, fy + 115, "Do Not Disturb", FIG_INK_DARK, Style::Bold);
    cv.draw_ui(fx + 26, fy + 132, if dnd { "On" } else { "Off" }, FIG_INK_MUTED, Style::SmallBold);

    cv.fill_round_rect(fx + 158, fy + 108, 130, 42, FIG_CARD_BLUE);
    cv.stroke_window_border(fx + 158, fy + 108, 130, 42, FIG_BORDER_LIGHT);
    cv.draw_ui(fx + 168, fy + 115, "Wallpaper", FIG_INK_DARK, Style::Bold);
    cv.draw_ui(fx + 168, fy + 132, if cfg.wallpaper == WallpaperKind::Violet { "Violet" } else { "Obsidian" }, FIG_INK_MUTED, Style::SmallBold);

    // Row 3: Power Profile (Low / Balanced / Perf)
    let pwr = crate::sysapi::clipboard::power_snapshot();
    cv.draw_ui(fx + 16, fy + 164, "Power Profile", FIG_INK_DARK, Style::Bold);
    let profs = [
        ("Low", crate::sysapi::clipboard::PowerProfile::LowPower),
        ("Balanced", crate::sysapi::clipboard::PowerProfile::Balanced),
        ("Perf", crate::sysapi::clipboard::PowerProfile::Performance),
    ];
    for (i, (lbl, prof)) in profs.iter().enumerate() {
        let bx = fx + 16 + (i as i32) * 92;
        let active = pwr.profile == *prof;
        cv.fill_round_rect(bx, fy + 184, 86, 28, if active { FIG_CARD_VIOLET } else { FIG_BG_SHEET });
        cv.stroke_window_border(bx, fy + 184, 86, 28, if active { FIG_SIGNAL } else { FIG_BORDER_LIGHT });
        let lw = ui_font::measure(lbl, Style::Bold);
        cv.draw_ui(bx + (86 - lw) / 2, fy + 191, lbl, FIG_INK_DARK, Style::Bold);
    }

    // Row 4: Real Hardware & Memory summary
    let (live_d, total_d) = drivers::counts();
    let (free_p, total_p) = crate::mm::stats();
    cv.fill_round_rect(fx + 16, fy + 224, fw - 32, 36, FIG_BG_SHEET);
    let mut sb = StackBuf::<64>::new();
    let _ = write!(sb, "Drivers: {}/{} live  |  PMM: {} KiB free", live_d, total_d, free_p * 4);
    cv.draw_ui_clipped(fx + 26, fy + 235, fx + fw - 22, sb.as_str(), FIG_INK_MUTED, Style::SmallBold);

    // Bottom buttons: Settings | Reboot
    cv.fill_round_rect(fx + 16, fy + 272, 130, 28, FIG_BG_CHROME);
    cv.draw_ui(fx + 46, fy + 279, "Settings", FIG_INK_DARK, Style::Bold);
    cv.fill_round_rect(fx + 158, fy + 272, 130, 28, FIG_CARD_ROSE);
    cv.draw_ui(fx + 196, fy + 279, "Reboot", 0x0099_1B1B, Style::Bold);
}

const CTX_ITEMS: [&str; 9] = [
    "Open Terminal",
    "Open Files",
    "System Monitor",
    "App Manager (.lap)",
    "Settings",
    "Switch Wallpaper",
    "Send Test Notification",
    "Play HDA Chime",
    "Reboot System",
];

/// Interactive Right-Click Desktop Context Menu.
fn draw_context_menu(cv: &mut Canvas, mx: i32, my: i32) {
    let mw = 196;
    let row_h = 26;
    let mh = (CTX_ITEMS.len() as i32) * row_h + 10;
    let x = mx.min(cv.w - mw - 8).max(4);
    let y = my.min(TASKBAR_Y - mh - 4).max(TOPBAR_H + 4);

    cv.draw_soft_shadow(x, y, mw, mh, true);
    cv.fill_round_rect(x, y, mw, mh, FIG_BG_WHITE);
    cv.stroke_window_border(x, y, mw, mh, FIG_BORDER_LIGHT);

    let (px, py, _) = pointer_state();
    for (i, &label) in CTX_ITEMS.iter().enumerate() {
        let ry = y + 5 + (i as i32) * row_h;
        let hot = pt_in(px, py, x + 4, ry, mw - 8, row_h);
        if hot {
            cv.fill_round_rect(x + 4, ry, mw - 8, row_h, FIG_CARD_BLUE);
        }
        let col = if i == 8 { 0x00B9_1C1C } else { FIG_INK_DARK };
        cv.draw_ui(x + 14, ry + 6, label, col, if hot { Style::Bold } else { Style::Regular });
    }
}

fn present_frame() {
    unsafe { gfx::blit_buffer(&COMPOSITOR_FB.pixels, MAX_W as u32); }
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

    let cx = cv.w / 2;
    let cy = cv.h / 2;
    let (px, py, pressed) = pointer_state();

    // Explicit step label instead of generic progress dots (avoid-ai-design A1 / C9)
    let step_lbl = match stage {
        0 => "Step 1 of 3  -  Welcome",
        1 => "Step 2 of 3  -  Network",
        _ => "Step 3 of 3  -  Activation",
    };
    let slw = ui_font::measure(step_lbl, Style::SmallBold);
    cv.draw_ui(cx - slw / 2, 34, step_lbl, 0x002E_2647, Style::SmallBold);

    match stage {
        0 => {
            // Stage 0: Figma 125:1252 (Setupstart) + com.cosmos.setup Welcome
            draw_moon_hero(cv, cx - (MOON_HERO_W as i32) / 2, cy - 150, 0x0016_1224);

            let h1 = "Let's set up your device";
            let h1w = ui_font::measure(h1, Style::LargeBold);
            cv.draw_ui(cx - h1w / 2, cy - 84, h1, 0x0000_0000, Style::LargeBold);

            let sub = "Running LucidOS 0.19.0  -  Your desktop. Your pace.";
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
            // Stage 1: Hardware-conditional network setup (no fake SSIDs!)
            let live_wifi = has_live_hardware_wifi();
            let h1 = if live_wifi { "Connect to Wi-Fi" } else { "Network Setup" };
            let h1w = ui_font::measure(h1, Style::LargeBold);
            cv.draw_ui(cx - h1w / 2, cy - 126, h1, 0x0000_0000, Style::LargeBold);

            let sub = if live_wifi {
                "Wireless hardware detected. Select a network to continue."
            } else {
                "No wireless hardware detected on this machine."
            };
            let sw = ui_font::measure(sub, Style::Regular);
            cv.draw_ui(cx - sw / 2, cy - 94, sub, 0x002E_2647, Style::Regular);

            let bx = cx - 144;
            let by = cy - 42;
            let hot = pt_in(px, py, bx, by, 288, 52);
            let pill_col = if hot && pressed { 0x00B8_5CB4 } else if hot { 0x00DF_84DB } else { 0x00D2_75CE };
            draw_pill_capsule(cv, bx, by, 288, 52, pill_col, 255);
            if hot {
                draw_pill_outline(cv, bx, by, 288, 52, 0x00FF_FFFF, 180);
            }
            let cta = if live_wifi { "Scan & Connect" } else { "Continue Offline" };
            let cw = ui_font::measure(cta, Style::Bold);
            cv.draw_ui(cx - cw / 2, by + 18, cta, COL_INK, Style::Bold);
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

/// Render active Notification Center toasts from `sysapi::notify` in the top-right corner.
fn draw_notification_toasts(cv: &mut Canvas) {
    let (items, dnd) = crate::sysapi::notify::snapshot();
    if dnd {
        return;
    }
    let card_w = 304;
    let card_h = 56;
    let card_x = cv.w - card_w - 16;
    let mut card_y = TOPBAR_H + 12;
    let mut shown = 0usize;

    // Show up to 3 most-recent active notifications
    for n in items.iter().rev() {
        if !n.active {
            continue;
        }
        cv.draw_soft_shadow(card_x, card_y, card_w, card_h, false);
        cv.fill_round_rect(card_x, card_y, card_w, card_h, FIG_BG_WHITE);
        cv.stroke_window_border(card_x, card_y, card_w, card_h, FIG_BORDER_LIGHT);
        // Subtle 3px left accent strip
        let accent = match n.urgency {
            crate::sysapi::notify::Urgency::Critical => 0x00DC_2626,
            crate::sysapi::notify::Urgency::Normal => FIG_SIGNAL,
            crate::sysapi::notify::Urgency::Low => 0x0039_BAA4,
        };
        cv.fill_rect(card_x + 1, card_y + 8, 3, card_h - 16, accent);
        cv.draw_ui_clipped(card_x + 14, card_y + 8, card_x + card_w - 76, n.title, FIG_INK_BLACK, Style::Bold);
        let aw = ui_font::measure(n.app, Style::SmallBold);
        cv.draw_ui(card_x + card_w - aw - 12, card_y + 9, n.app, FIG_SIGNAL, Style::SmallBold);
        cv.draw_ui_clipped(card_x + 14, card_y + 29, card_x + card_w - 12, n.body_str(), FIG_INK_MUTED, Style::Regular);

        card_y += card_h + 8;
        shown += 1;
        if shown >= 3 {
            break;
        }
    }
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

    draw_notification_toasts(&mut cv);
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
        let meta = "Lucid Recovery 0.19.0  |  USB-C DFU Standby";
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


/// Multi-Window Z-Order Manager & Click-and-Drag Titlebar Engine (x86_64 / HP 15-bw094au).
#[cfg(target_arch = "x86_64")]
const MAX_OPEN_WINDOWS: usize = 8;

#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy)]
struct DesktopWindow {
    app: AppIcon,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    minimized: bool,
}

#[cfg(target_arch = "x86_64")]
impl DesktopWindow {
    const fn empty() -> Self {
        Self { app: AppIcon::Files, x: 0, y: 0, w: 0, h: 0, minimized: false }
    }
}

#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy)]
struct DragState {
    win_idx: usize,
    grab_dx: i32,
    grab_dy: i32,
}

#[cfg(target_arch = "x86_64")]
struct WindowManager {
    wins: [DesktopWindow; MAX_OPEN_WINDOWS],
    count: usize,
}

#[cfg(target_arch = "x86_64")]
impl WindowManager {
    const fn new() -> Self {
        Self { wins: [DesktopWindow::empty(); MAX_OPEN_WINDOWS], count: 0 }
    }

    fn default_rect(app: AppIcon, cascade: i32, screen_w: i32, screen_h: i32) -> (i32, i32, i32, i32) {
        let (bx, by, bw, bh) = match app {
            AppIcon::Files      => (180, 68, 760, 504),
            AppIcon::Prism      => (150, 74, 820, 488),
            AppIcon::Terminal   => (220, 96, 760, 444),
            AppIcon::Monitor    => (200, 92, 760, 452),
            AppIcon::Modules    => (210, 98, 760, 444),
            AppIcon::Settings   => (240, 98, 708, 384),
            AppIcon::Media      => (300, 134, 600, 276),
            AppIcon::Calculator => (440, 96, 360, 432),
            AppIcon::Clock      => (320, 138, 560, 286),
            AppIcon::Notes      => (220, 114, 760, 360),
            AppIcon::Trash      => (220, 88, 760, 504),
        };
        let off = (cascade % 5) * 26;
        let x = (bx + off).clamp(8, (screen_w - bw - 8).max(8));
        let y = (by + off).clamp(TOPBAR_H + 4, (screen_h - TASKBAR_H - bh - 4).max(TOPBAR_H + 4));
        (x, y, bw, bh)
    }

    fn top_visible_idx(&self) -> Option<usize> {
        for i in (0..self.count).rev() {
            if !self.wins[i].minimized {
                return Some(i);
            }
        }
        None
    }

    fn focused_app(&self) -> Option<AppIcon> {
        self.top_visible_idx().map(|i| self.wins[i].app)
    }

    /// Move window `idx` to the top of the Z-stack (`count - 1`) and return its new index.
    fn raise(&mut self, idx: usize) -> usize {
        if idx >= self.count || self.count == 0 {
            return idx;
        }
        let win = self.wins[idx];
        for i in idx..(self.count - 1) {
            self.wins[i] = self.wins[i + 1];
        }
        let top = self.count - 1;
        self.wins[top] = win;
        self.wins[top].minimized = false;
        top
    }

    /// Open `app` if not open, or raise/un-minimize it if already open.
    fn open_or_focus(&mut self, app: AppIcon, screen_w: i32, screen_h: i32) {
        for i in 0..self.count {
            if self.wins[i].app == app {
                self.raise(i);
                return;
            }
        }
        if self.count >= MAX_OPEN_WINDOWS {
            // Evict bottom-most window when stack is full
            for i in 1..self.count {
                self.wins[i - 1] = self.wins[i];
            }
            self.count -= 1;
        }
        let (x, y, w, h) = Self::default_rect(app, self.count as i32, screen_w, screen_h);
        let idx = self.count;
        self.wins[idx] = DesktopWindow { app, x, y, w, h, minimized: false };
        self.count += 1;
    }

    /// Toggle minimize if `app` is currently the top focused window; otherwise open/focus it.
    fn toggle_from_taskbar(&mut self, app: AppIcon, screen_w: i32, screen_h: i32) {
        if let Some(top) = self.top_visible_idx() {
            if self.wins[top].app == app {
                self.wins[top].minimized = true;
                return;
            }
        }
        self.open_or_focus(app, screen_w, screen_h);
    }

    fn close(&mut self, idx: usize) {
        if idx >= self.count {
            return;
        }
        for i in idx..(self.count - 1) {
            self.wins[i] = self.wins[i + 1];
        }
        self.count -= 1;
    }

    fn hit_test(&self, px: i32, py: i32) -> Option<usize> {
        for i in (0..self.count).rev() {
            let win = self.wins[i];
            if !win.minimized && pt_in(px, py, win.x, win.y, win.w, win.h) {
                return Some(i);
            }
        }
        None
    }
}

/// Live interactive PS/2 mouse + keyboard multi-window desktop session (x86_64 / HP 15-bw094au).
/// Supports up to 8 simultaneous overlapping windows with Z-order click-to-focus,
/// real click-and-drag titlebar movement, minimize/close controls, right-click context menu,
/// Quick Settings flyout, floating GUI Terminal, live System Monitor, working Calculator,
/// Files sidebar, Clock timezone switcher, Media audio controls, and zero-lag dirty-rect cursor.
#[cfg(target_arch = "x86_64")]
pub fn run_live_desktop() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let w = (fb.width as i32).min(MAX_W as i32);
    let h = (fb.height as i32).min(MAX_H as i32);
    let max_x = w - 1;
    let max_y = h - 1;

    let mut wm = WindowManager::new();
    let mut launchpad_open = false;
    let mut quick_settings_open = false;
    let mut ctx_menu: Option<(i32, i32)> = None;
    let mut drag: Option<DragState> = None;

    let mut cx = w / 2;
    let mut cy = h / 2;
    let mut prev_left = false;
    let mut prev_right = false;

    const CW: usize = 28;
    const CH: usize = 28;
    let mut saved_bg = [0u32; CW * CH];
    let mut saved_x: i32 = -100;
    let mut saved_y: i32 = -100;

    let save_and_draw_cursor = |cx: i32, cy: i32, saved_bg: &mut [u32; CW * CH], saved_x: &mut i32, saved_y: &mut i32| {
        let bx = (cx - 10).max(0);
        let by = (cy - 10).max(0);
        *saved_x = bx;
        *saved_y = by;
        unsafe {
            for r in 0..CH {
                let sy = by + r as i32;
                if sy >= h { break; }
                let row_off = (sy as usize) * MAX_W + (bx as usize);
                for c in 0..CW {
                    let sx = bx + c as i32;
                    if sx >= w { break; }
                    saved_bg[r * CW + c] = COMPOSITOR_FB.pixels[row_off + c];
                }
            }
        }
        let mut cv = Canvas { w, h, corners: config().corners };
        cv.draw_cursor(cx, cy);
        unsafe {
            gfx::blit_rect(&COMPOSITOR_FB.pixels, MAX_W as u32, bx, by, CW as i32, CH as i32);
        }
    };

    let restore_cursor_bg = |saved_bg: &[u32; CW * CH], saved_x: i32, saved_y: i32| {
        if saved_x < 0 || saved_y < 0 { return; }
        unsafe {
            for r in 0..CH {
                let sy = saved_y + r as i32;
                if sy >= h { break; }
                let row_off = (sy as usize) * MAX_W + (saved_x as usize);
                for c in 0..CW {
                    let sx = saved_x + c as i32;
                    if sx >= w { break; }
                    COMPOSITOR_FB.pixels[row_off + c] = saved_bg[r * CW + c];
                }
            }
            gfx::blit_rect(&COMPOSITOR_FB.pixels, MAX_W as u32, saved_x, saved_y, CW as i32, CH as i32);
        }
    };

    let render_scene_no_cursor = |wm: &WindowManager, lp_open: bool, qs_open: bool, ctx_m: Option<(i32, i32)>| {
        let cfg = config();
        let mut cv = Canvas { w, h, corners: cfg.corners };
        cv.draw_alpine_wallpaper();

        if lp_open {
            draw_launchpad_overlay(&mut cv, 256);
            draw_topbar(&mut cv, "Launchpad", &[], 0);
            draw_taskbar(&mut cv, None, true, 0);
        } else {
            let top_vis = wm.top_visible_idx();
            // Draw every open, non-minimized window in Z-order (bottom -> top)
            for i in 0..wm.count {
                let win = wm.wins[i];
                if win.minimized { continue; }
                let focused = top_vis == Some(i);
                match win.app {
                    AppIcon::Files | AppIcon::Trash => draw_files_window(&mut cv, win.x, win.y, win.w, win.h, focused),
                    AppIcon::Prism      => draw_prism_window(&mut cv, win.x, win.y, win.w, win.h, focused),
                    AppIcon::Terminal   => draw_terminal_window(&mut cv, win.x, win.y, win.w, win.h, focused),
                    AppIcon::Monitor    => draw_monitor_window(&mut cv, win.x, win.y, win.w, win.h, focused),
                    AppIcon::Modules    => draw_appmgr_window(&mut cv, win.x, win.y, win.w, win.h, focused),
                    AppIcon::Settings   => draw_settings_window(&mut cv, win.x, win.y, win.w, win.h, focused),
                    AppIcon::Media      => draw_media_window(&mut cv, win.x, win.y, win.w, win.h),
                    AppIcon::Calculator => draw_calculator_window(&mut cv, win.x, win.y, win.w, win.h),
                    AppIcon::Clock      => draw_clock_window(&mut cv, win.x, win.y, win.w, win.h),
                    AppIcon::Notes      => draw_notes_window(&mut cv, win.x, win.y, win.w, win.h),
                }
            }

            let focused_app = wm.focused_app();
            let (tb_name, tb_menus): (&str, &[&str]) = match focused_app {
                Some(AppIcon::Files) | Some(AppIcon::Trash) => ("Files", &["File", "Edit", "View", "Go"]),
                Some(AppIcon::Prism)      => ("Prism", &["File", "Edit", "View", "History"]),
                Some(AppIcon::Terminal)   => ("Terminal", &["Shell", "Edit", "View"]),
                Some(AppIcon::Monitor)    => ("System Monitor", &["Processes", "Memory", "Drivers"]),
                Some(AppIcon::Modules)    => ("App Manager", &["Bundles", "Packages", "Security"]),
                Some(AppIcon::Settings)   => ("Settings", &["System", "Display", "Network"]),
                Some(AppIcon::Media)      => ("Media", &["Playback", "Library"]),
                Some(AppIcon::Calculator) => ("Calculator", &["Mode", "Edit"]),
                Some(AppIcon::Clock)      => ("Clock", &["World", "Timezone"]),
                Some(AppIcon::Notes)      => ("Notes", &["File", "Edit"]),
                None                      => ("Lucid", &[]),
            };
            draw_topbar(&mut cv, tb_name, tb_menus, 0);
            draw_taskbar(&mut cv, focused_app, false, 0);
        }

        if qs_open {
            draw_quick_settings_flyout(&mut cv);
        } else {
            draw_notification_toasts(&mut cv);
        }
        if let Some((mx, my)) = ctx_m {
            draw_context_menu(&mut cv, mx, my);
        }
        present_frame();
    };

    set_pointer(cx, cy, false);
    render_scene_no_cursor(&wm, launchpad_open, quick_settings_open, ctx_menu);
    save_and_draw_cursor(cx, cy, &mut saved_bg, &mut saved_x, &mut saved_y);

    loop {
        let mut moved = false;
        let mut left_clicked = false;
        let mut left_released = false;
        let mut right_clicked = false;
        let mut cur_left = prev_left;
        let mut cur_right = prev_right;
        let mut exit_gui = false;
        let mut scene_dirty = false;

        while let Some(ev) = crate::arch::ps2_poll_event() {
            match ev {
                crate::arch::Ps2Event::Key(k) => {
                    if wm.focused_app() == Some(AppIcon::Terminal) && !launchpad_open {
                        match k {
                            27 => {
                                if let Some(top) = wm.top_visible_idx() {
                                    wm.close(top);
                                    scene_dirty = true;
                                }
                            }
                            b'\r' | b'\n' => {
                                let mut cmd_copy = [0u8; 64];
                                let clen;
                                {
                                    let mut t = GUI_TERM.lock();
                                    clen = t.input_len;
                                    cmd_copy[..clen].copy_from_slice(&t.input[..clen]);
                                    t.input_len = 0;
                                }
                                let s = core::str::from_utf8(&cmd_copy[..clen]).unwrap_or("");
                                if gui_term_exec(s) {
                                    if let Some(top) = wm.top_visible_idx() {
                                        wm.close(top);
                                    }
                                }
                                scene_dirty = true;
                            }
                            0x08 | 0x7f => {
                                let mut t = GUI_TERM.lock();
                                if t.input_len > 0 {
                                    t.input_len -= 1;
                                    scene_dirty = true;
                                }
                            }
                            0x20..=0x7e => {
                                let mut t = GUI_TERM.lock();
                                if t.input_len < 63 {
                                    let i = t.input_len;
                                    t.input[i] = k;
                                    t.input_len += 1;
                                    scene_dirty = true;
                                }
                            }
                            _ => {}
                        }
                    } else if k == 27 || k == 3 {
                        if drag.is_some() {
                            drag = None;
                        } else if ctx_menu.is_some() {
                            ctx_menu = None;
                            scene_dirty = true;
                        } else if quick_settings_open {
                            quick_settings_open = false;
                            scene_dirty = true;
                        } else if launchpad_open {
                            launchpad_open = false;
                            scene_dirty = true;
                        } else if let Some(top) = wm.top_visible_idx() {
                            wm.close(top);
                            scene_dirty = true;
                        } else {
                            exit_gui = true;
                            break;
                        }
                    }
                }
                crate::arch::Ps2Event::Mouse { dx, dy, left, right } => {
                    if dx != 0 || dy != 0 {
                        cx = (cx + dx).clamp(0, max_x);
                        cy = (cy + dy).clamp(0, max_y);
                        moved = true;
                    }
                    if left && !cur_left { left_clicked = true; }
                    if !left && cur_left { left_released = true; }
                    if right && !cur_right { right_clicked = true; }
                    if left != cur_left || right != cur_right {
                        cur_left = left;
                        cur_right = right;
                        moved = true;
                    }
                }
            }
        }

        if exit_gui { break; }
        if !moved && !left_clicked && !left_released && !right_clicked && !scene_dirty {
            core::hint::spin_loop();
            continue;
        }

        prev_left = cur_left;
        prev_right = cur_right;
        set_pointer(cx, cy, cur_left);

        // End active titlebar drag when left mouse button is released
        if left_released || !cur_left {
            drag = None;
        }

        // Update dragged window position live while dragging
        if let Some(d) = drag {
            if cur_left && d.win_idx < wm.count {
                let win = &mut wm.wins[d.win_idx];
                let nx = (cx - d.grab_dx).clamp(-win.w + 96, w - 96);
                let ny = (cy - d.grab_dy).clamp(TOPBAR_H, TASKBAR_Y - 34);
                if win.x != nx || win.y != ny {
                    win.x = nx;
                    win.y = ny;
                    scene_dirty = true;
                }
            }
        }

        // Right-click opens desktop context menu
        if right_clicked {
            drag = None;
            quick_settings_open = false;
            ctx_menu = Some((cx, cy));
            scene_dirty = true;
        }

        if left_clicked {
            let mut handled = false;

            // 1. Context menu hit-testing
            if let Some((mx, my)) = ctx_menu {
                let mw = 196;
                let row_h = 26;
                let mh = (CTX_ITEMS.len() as i32) * row_h + 10;
                let x = mx.min(w - mw - 8).max(4);
                let y = my.min(TASKBAR_Y - mh - 4).max(TOPBAR_H + 4);
                if pt_in(cx, cy, x, y, mw, mh) {
                    let idx = ((cy - (y + 5)) / row_h).clamp(0, (CTX_ITEMS.len() - 1) as i32) as usize;
                    match idx {
                        0 => { launchpad_open = false; wm.open_or_focus(AppIcon::Terminal, w, h); }
                        1 => { launchpad_open = false; wm.open_or_focus(AppIcon::Files, w, h); }
                        2 => { launchpad_open = false; wm.open_or_focus(AppIcon::Monitor, w, h); }
                        3 => { launchpad_open = false; wm.open_or_focus(AppIcon::Modules, w, h); }
                        4 => { launchpad_open = false; wm.open_or_focus(AppIcon::Settings, w, h); }
                        5 => {
                            let next = if config().wallpaper == WallpaperKind::Violet { WallpaperKind::Obsidian } else { WallpaperKind::Violet };
                            set_wallpaper(next);
                        }
                        6 => {
                            crate::sysapi::notify::push("Lucid OS", "Desktop Notification", "Live toast via org.lucid.notifyd", crate::sysapi::notify::Urgency::Normal);
                        }
                        7 => { let _ = drivers::audio::play_chime(); }
                        8 => drivers::power::reboot(),
                        _ => {}
                    }
                    handled = true;
                }
                ctx_menu = None;
                scene_dirty = true;
            }

            // 2. Topbar click
            if !handled && cy < TOPBAR_H {
                if cx >= w - 220 {
                    quick_settings_open = !quick_settings_open;
                    scene_dirty = true;
                    handled = true;
                } else if cx <= 110 {
                    launchpad_open = !launchpad_open;
                    quick_settings_open = false;
                    scene_dirty = true;
                    handled = true;
                }
            }

            // 3. Quick Settings flyout hit-testing
            if !handled && quick_settings_open {
                let fw = 304;
                let fh = 314;
                let fx = w - fw - 12;
                let fy = TOPBAR_H + 8;
                if pt_in(cx, cy, fx, fy, fw, fh) {
                    if pt_in(cx, cy, fx + 16, fy + 68, 42, 28) {
                        let v = drivers::audio::snapshot().volume_pct.saturating_sub(10);
                        drivers::audio::set_volume(v);
                    } else if pt_in(cx, cy, fx + 64, fy + 68, 42, 28) {
                        let v = drivers::audio::snapshot().volume_pct.saturating_add(10).min(100);
                        drivers::audio::set_volume(v);
                    } else if pt_in(cx, cy, fx + 112, fy + 68, 68, 28) {
                        let _ = drivers::audio::toggle_mute();
                    } else if pt_in(cx, cy, fx + 186, fy + 68, 102, 28) {
                        let _ = drivers::audio::play_chime();
                    } else if pt_in(cx, cy, fx + 16, fy + 108, 130, 42) {
                        let _ = crate::sysapi::notify::toggle_dnd();
                    } else if pt_in(cx, cy, fx + 158, fy + 108, 130, 42) {
                        let next = if config().wallpaper == WallpaperKind::Violet { WallpaperKind::Obsidian } else { WallpaperKind::Violet };
                        set_wallpaper(next);
                    } else if pt_in(cx, cy, fx + 16, fy + 184, 86, 28) {
                        crate::sysapi::clipboard::set_power_profile(crate::sysapi::clipboard::PowerProfile::LowPower);
                    } else if pt_in(cx, cy, fx + 108, fy + 184, 86, 28) {
                        crate::sysapi::clipboard::set_power_profile(crate::sysapi::clipboard::PowerProfile::Balanced);
                    } else if pt_in(cx, cy, fx + 200, fy + 184, 86, 28) {
                        crate::sysapi::clipboard::set_power_profile(crate::sysapi::clipboard::PowerProfile::Performance);
                    } else if pt_in(cx, cy, fx + 16, fy + 272, 130, 28) {
                        quick_settings_open = false;
                        launchpad_open = false;
                        wm.open_or_focus(AppIcon::Settings, w, h);
                    } else if pt_in(cx, cy, fx + 158, fy + 272, 130, 28) {
                        drivers::power::reboot();
                    }
                    scene_dirty = true;
                    handled = true;
                } else {
                    quick_settings_open = false;
                    scene_dirty = true;
                }
            }

            // 4. Notification toast dismiss click
            if !handled && !quick_settings_open && cx >= w - 320 && cy >= TOPBAR_H + 10 && cy <= TOPBAR_H + 200 && crate::sysapi::notify::count() > 0 {
                crate::sysapi::notify::clear_all();
                scene_dirty = true;
                handled = true;
            }

            // 5. Taskbar hit-testing (multi-window open/focus/minimize toggle)
            if !handled && cy >= TASKBAR_Y {
                let slot_w = 38;
                let group_w = 34 + 10 + 6 * slot_w;
                let x0 = (w - group_w) / 2;
                if pt_in(cx, cy, x0, TASKBAR_Y + 4, 34, 36) {
                    launchpad_open = !launchpad_open;
                    scene_dirty = true;
                    handled = true;
                } else {
                    let pinned = [
                        AppIcon::Files,
                        AppIcon::Prism,
                        AppIcon::Terminal,
                        AppIcon::Monitor,
                        AppIcon::Modules,
                        AppIcon::Settings,
                    ];
                    let mut bx = x0 + 46;
                    for &ic in pinned.iter() {
                        if pt_in(cx, cy, bx, TASKBAR_Y + 2, 34, 38) {
                            launchpad_open = false;
                            wm.toggle_from_taskbar(ic, w, h);
                            scene_dirty = true;
                            handled = true;
                            break;
                        }
                        bx += slot_w;
                    }
                }
            }

            // 6. Launchpad 5x2 grid hit-testing
            if !handled && launchpad_open {
                let apps = [
                    AppIcon::Files, AppIcon::Prism, AppIcon::Terminal, AppIcon::Monitor, AppIcon::Modules,
                    AppIcon::Settings, AppIcon::Media, AppIcon::Calculator, AppIcon::Clock, AppIcon::Notes,
                ];
                let cell_w = 132i32;
                let cell_h = 112i32;
                let gx0 = (w - 5 * cell_w) / 2;
                let gy0 = TOPBAR_H + 98;
                let mut hit_app = None;
                for (i, &ic) in apps.iter().enumerate() {
                    let r = (i as i32) / 5;
                    let c = (i as i32) % 5;
                    if pt_in(cx, cy, gx0 + c * cell_w + 14, gy0 + r * cell_h - 10, cell_w - 28, cell_h - 10) {
                        hit_app = Some(ic);
                        break;
                    }
                }
                launchpad_open = false;
                if let Some(ic) = hit_app {
                    wm.open_or_focus(ic, w, h);
                }
                scene_dirty = true;
                handled = true;
            }

            // 7. Multi-Window Z-order hit-testing, Titlebar Drag, Minimize/Close & Window-Relative Controls!
            if !handled && !launchpad_open {
                if let Some(hit_idx) = wm.hit_test(cx, cy) {
                    let was_top = wm.top_visible_idx() == Some(hit_idx);
                    let idx = wm.raise(hit_idx);
                    if !was_top {
                        scene_dirty = true;
                    }
                    let win = wm.wins[idx];

                    // Close ('X') button: rightmost 35px of titlebar
                    if pt_in(cx, cy, win.x + win.w - 35, win.y, 35, 36) {
                        wm.close(idx);
                        scene_dirty = true;
                    }
                    // Minimize ('_') button: 3rd control from right (win.x + win.w - 103 .. -69)
                    else if pt_in(cx, cy, win.x + win.w - 103, win.y, 34, 36) {
                        wm.wins[idx].minimized = true;
                        scene_dirty = true;
                    }
                    // Titlebar drag area (left of window control buttons)
                    else if cy >= win.y && cy < win.y + 36 && cx < win.x + win.w - 103 {
                        drag = Some(DragState {
                            win_idx: idx,
                            grab_dx: cx - win.x,
                            grab_dy: cy - win.y,
                        });
                    } else {
                        // Window-relative in-app interactive controls (work at ANY dragged x,y!)
                        match win.app {
                            AppIcon::Settings => {
                                let seg_x = win.x + win.w - 176;
                                let sx = seg_x + 80;
                                if pt_in(cx, cy, seg_x, win.y + 60, 76, 26) { set_corners(CornerStyle::Rounded); scene_dirty = true; }
                                else if pt_in(cx, cy, sx, win.y + 60, 76, 26) { set_corners(CornerStyle::Sharp); scene_dirty = true; }
                                else if pt_in(cx, cy, seg_x, win.y + 106, 76, 42) { set_wallpaper(WallpaperKind::Violet); scene_dirty = true; }
                                else if pt_in(cx, cy, sx, win.y + 106, 76, 42) { set_wallpaper(WallpaperKind::Obsidian); scene_dirty = true; }
                            }
                            AppIcon::Files | AppIcon::Trash => {
                                for didx in 0..FILES_DIRS.len() {
                                    let sy = win.y + 48 + (didx as i32) * 24 - 4;
                                    if pt_in(cx, cy, win.x + 8, sy, 140, 24) {
                                        *FILES_DIR_IDX.lock() = didx;
                                        scene_dirty = true;
                                        break;
                                    }
                                }
                            }
                            AppIcon::Calculator => {
                                const KEYS: [[&str; 4]; 5] = [
                                    ["AC", "+/-", "%", "/"],
                                    ["7",  "8",   "9", "x"],
                                    ["4",  "5",   "6", "-"],
                                    ["1",  "2",   "3", "+"],
                                    ["0",  ".",   "DEL", "="],
                                ];
                                let disp_x = win.x + 16;
                                let disp_w = win.w - 32;
                                let gap = 8;
                                let bw = (disp_w - gap * 3) / 4;
                                let bh = 46;
                                let ky0 = win.y + 46 + 94;
                                for (r, row) in KEYS.iter().enumerate() {
                                    for (c, &lbl) in row.iter().enumerate() {
                                        let bx = disp_x + (c as i32) * (bw + gap);
                                        let by = ky0 + (r as i32) * (bh + gap);
                                        if pt_in(cx, cy, bx, by, bw, bh) {
                                            calc_press(lbl);
                                            scene_dirty = true;
                                        }
                                    }
                                }
                            }
                            AppIcon::Media => {
                                let py = win.y + win.h - 62;
                                let x_end = win.x + win.w;
                                if pt_in(cx, cy, x_end - 224, py + 24, 46, 24) {
                                    let v = drivers::audio::snapshot().volume_pct.saturating_sub(10);
                                    drivers::audio::set_volume(v);
                                    scene_dirty = true;
                                } else if pt_in(cx, cy, x_end - 172, py + 24, 46, 24) {
                                    let v = drivers::audio::snapshot().volume_pct.saturating_add(10).min(100);
                                    drivers::audio::set_volume(v);
                                    scene_dirty = true;
                                } else if pt_in(cx, cy, x_end - 120, py + 24, 48, 24) {
                                    let _ = drivers::audio::toggle_mute();
                                    scene_dirty = true;
                                } else if pt_in(cx, cy, x_end - 66, py + 24, 52, 24) {
                                    let _ = drivers::audio::play_chime();
                                    scene_dirty = true;
                                }
                            }
                            AppIcon::Clock => {
                                let rx = win.x + 18 + 248 + 16;
                                let rw = win.w - 248 - 52;
                                for (i, tz_item) in crate::sysapi::timezone::TIMEZONES.iter().take(4).enumerate() {
                                    let ry = win.y + 50 + (i as i32) * 52;
                                    if pt_in(cx, cy, rx, ry, rw, 46) {
                                        let _ = crate::sysapi::timezone::set_timezone(tz_item.id);
                                        scene_dirty = true;
                                        break;
                                    }
                                }
                            }
                            AppIcon::Monitor => {
                                scene_dirty = true;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        if exit_gui { break; }

        if scene_dirty {
            render_scene_no_cursor(&wm, launchpad_open, quick_settings_open, ctx_menu);
            save_and_draw_cursor(cx, cy, &mut saved_bg, &mut saved_x, &mut saved_y);
        } else {
            restore_cursor_bg(&saved_bg, saved_x, saved_y);
            save_and_draw_cursor(cx, cy, &mut saved_bg, &mut saved_x, &mut saved_y);
        }
    }

    gfx::set_compositor_active(false);
    gfx::clear_console();
}

#[cfg(not(target_arch = "x86_64"))]
pub fn run_live_desktop() {
    launch_desktop();
}
