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
        let cx = close_x + (btn_w - 8) / 2;
        for i in 0..8i32 {
            self.put_px(cx + i, cy - 4 + i, fg);
            self.put_px(cx + 7 - i, cy - 4 + i, fg);
        }
        let max_x = close_x - btn_w;
        self.stroke_rect(max_x + (btn_w - 8) / 2, cy - 4, 8, 8, fg);
        let min_x = max_x - btn_w;
        self.fill_rect(min_x + (btn_w - 8) / 2, cy, 8, 1, fg);
    }

    fn draw_cursor(&mut self, cx: i32, cy: i32) {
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

    let lbg = if launchpad_open { COL_ACCENT_PILL } else { COL_GLASS_PILL };
    cv.fill_round_rect_alpha(x, ty + 6, 32, 32, lbg, 220);
    cv.stroke_window_border(x, ty + 6, 32, 32, if launchpad_open { COL_ACCENT_SOFT } else { COL_GLASS_BORDER });
    cv.draw_moon_dock(x + 6, ty + 12, COL_INK);
    if launchpad_open {
        cv.fill_rect(x + 9, ty + TASKBAR_H - 3, 14, 2, COL_ACCENT_SOFT);
    }
    x += 38;
    cv.fill_rect_alpha(x, ty + 11, 1, 22, COL_GLASS_BORDER, 195);
    x += 8;

    for &ic in PINNED.iter() {
        let is_active = active_icon == Some(ic);
        if is_active {
            cv.fill_round_rect_alpha(x, ty + 4, 34, 34, COL_ACCENT_PILL, 210);
            cv.stroke_window_border(x, ty + 4, 34, 34, COL_ACCENT);
        }
        cv.draw_icon_scaled(x + 3, ty + 7, 28, ic);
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

    for (i, (ic, name)) in APPS.iter().enumerate() {
        let r = (i as i32) / cols;
        let c = (i as i32) % cols;
        let cx = gx0 + c * cell_w + (cell_w - 56) / 2;
        let cy = gy0 + r * cell_h;
        cv.draw_icon_scaled(cx, cy, 56, *ic);
        let lw = ui_font::measure(name, Style::Regular);
        cv.draw_ui(cx + (56 - lw) / 2, cy + 64, name, COL_INK, Style::Regular);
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
    cv.frosted_glass_rect(x, y, w, 30, COL_GLASS_BAR, 220, 6);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });
    cv.fill_round_rect(x + 8, y + 5, 138, 25, COL_WIN_TITLE);
    cv.draw_ui(x + 18, y + 10, "Start Page", COL_INK, Style::Regular);
    cv.draw_win_controls(x + w, y + 1, focused);
    let nav_y = y + 30;
    cv.fill_rect(x + 1, nav_y, w - 2, 32, COL_WIN_TITLE);
    cv.fill_round_rect_alpha(x + 88, nav_y + 5, w - 102, 22, COL_GLASS_BAR, 245);
    cv.stroke_window_border(x + 88, nav_y + 5, w - 102, 22, COL_GLASS_BORDER);
    cv.draw_ui(x + 98, nav_y + 9, "lucid://start", COL_INK, Style::Regular);
    let sy = y + h - 22;
    cv.fill_rect(x + 1, sy, w - 2, 1, COL_GLASS_BORDER);
    cv.draw_ui(x + 12, sy + 5, "Offline  |  VirtIO-Net not attached", COL_META, Style::SmallBold);
}

fn draw_settings_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    let side_w = 152;
    let tb_h = 34;
    cv.frosted_glass_rect(x, y, side_w, h, COL_GLASS_SIDEBAR, 198, 9);
    cv.fill_rect(x + side_w, y, w - side_w, h, COL_WIN_BODY);
    cv.fill_rect_alpha(x + side_w, y, w - side_w, tb_h, COL_WIN_TITLE, 248);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });
    cv.draw_ui(x + 14, y + 10, "Settings", COL_INK, Style::Bold);
    cv.draw_ui(x + side_w + 18, y + 10, "Appearance", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 3, focused);

    // Populate Settings sidebar cleanly
    for (idx, nav) in ["Appearance", "Wallpaper", "Display", "Input", "System"].iter().enumerate() {
        let ny = y + 48 + (idx as i32) * 30;
        if idx == 0 {
            cv.fill_round_rect_alpha(x + 8, ny - 4, side_w - 16, 24, COL_ACCENT_PILL, 230);
            cv.stroke_window_border(x + 8, ny - 4, side_w - 16, 24, COL_ACCENT);
        }
        cv.draw_ui(x + 18, ny + 1, nav, if idx == 0 { COL_INK } else { COL_SECONDARY }, if idx == 0 { Style::Bold } else { Style::Regular });
    }

    let cfg = config();
    let cx = x + side_w + 20;
    let cw = w - side_w - 40;
    let mut cy = y + 52;
    cv.draw_ui(cx, cy, "Window Borders", COL_INK, Style::Bold);
    let is_round = cfg.corners == CornerStyle::Rounded;
    let seg_x = cx + cw - 156;
    cv.fill_round_rect_alpha(seg_x, cy + 2, 76, 26, if is_round { COL_ACCENT_PILL } else { COL_GLASS_PILL }, 240);
    cv.stroke_window_border(seg_x, cy + 2, 76, 26, if is_round { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.draw_ui(seg_x + 14, cy + 8, "Rounded", COL_INK, Style::Bold);
    let sx = seg_x + 80;
    cv.fill_rect(sx, cy + 2, 76, 26, if !is_round { COL_ACCENT_PILL } else { COL_GLASS_PILL });
    cv.stroke_rect(sx, cy + 2, 76, 26, if !is_round { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.draw_ui(sx + 21, cy + 8, "Sharp", COL_INK, Style::Bold);

    cy += 42;
    cv.draw_ui(cx, cy, "Wallpaper", COL_INK, Style::Bold);
    cv.draw_ui(cx, cy + 16, "cosmosOS Figma Violet or Obsidian", COL_SECONDARY, Style::Regular);
    let is_violet = cfg.wallpaper == WallpaperKind::Violet;
    cv.draw_thumb(seg_x, cy - 2, 76, 42, WallpaperKind::Violet, if is_violet { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.fill_rect_alpha(seg_x + 1, cy + 23, 74, 16, COL_GLASS_BAR, 195);
    cv.draw_ui(seg_x + 20, cy + 25, "Violet", COL_INK, Style::SmallBold);
    cv.draw_thumb(sx, cy - 2, 76, 42, WallpaperKind::Obsidian, if !is_violet { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.fill_rect_alpha(sx + 1, cy + 23, 74, 16, COL_GLASS_BAR, 195);
    cv.draw_ui(sx + 14, cy + 25, "Obsidian", COL_INK, Style::SmallBold);

    cy += 56;
    for (title, sub, val) in [
        ("Frosted Glass Blur", "Real-time translucent blur on bars", cfg.blur_enabled),
        ("Motion & Animations", "Smooth cubic ease-out transitions", cfg.animations),
        ("Show Clock Seconds", "Display seconds in top-right tray", false),
    ] {
        cv.draw_ui(cx, cy, title, COL_INK, Style::Bold);
        cv.draw_ui(cx, cy + 16, sub, COL_SECONDARY, Style::Regular);
        cv.draw_toggle_switch(cx + cw - 34, cy + 6, val);
        cy += 48;
    }
}

/// Custom Lucid **Media** window (tracks, waveform, transport, equalizer).
fn draw_media_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.fill_rect(x, y, w, h, COL_WIN_BODY);
    cv.fill_rect(x, y, w, TITLEBAR_H, COL_WIN_TITLE);
    cv.stroke_window_border(x, y, w, h, COL_WIN_BORDER);
    cv.draw_ui(x + 14, y + 7, "Media", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 1, true);

    cv.draw_thumb(x + 20, y + 46, 58, 58, WallpaperKind::Violet, COL_ACCENT);
    cv.draw_ui(x + 92, y + 46, "Now Playing", COL_ACCENT_SOFT, Style::SmallBold);
    cv.draw_ui(x + 92, y + 62, "Violet Horizon - Lucid Synth", COL_INK, Style::LargeBold);
    cv.draw_ui(x + 92, y + 88, "Lucid Local Library  |  48 kHz PCM  |  02:14 / 04:08", COL_SECONDARY, Style::Regular);

    // Waveform bars
    let wy = y + 124;
    for i in 0..48i32 {
        let bx = x + 20 + i * 9;
        let bh = 8 + ((i * 19 + 7) % 34);
        cv.fill_rect(bx, wy + (44 - bh), 5, bh, if i < 20 { COL_ACCENT_SOFT } else { COL_GLASS_PILL });
    }

    // Transport buttons
    let ty = y + 190;
    for (idx, lbl) in ["Prev", "Play / Pause", "Next", "Queue"].iter().enumerate() {
        let bw = if idx == 1 { 112 } else { 86 };
        let bx = x + 20 + match idx {
            0 => 0,
            1 => 96,
            2 => 218,
            _ => 314,
        };
        let bg = if idx == 1 { COL_ACCENT_PILL } else { COL_GLASS_PILL };
        cv.fill_round_rect_alpha(bx, ty, bw, 28, bg, 235);
        cv.stroke_window_border(bx, ty, bw, 28, if idx == 1 { COL_ACCENT } else { COL_GLASS_BORDER });
        let lw = ui_font::measure(lbl, Style::Bold);
        cv.draw_ui(bx + (bw - lw) / 2, ty + 8, lbl, COL_INK, Style::Bold);
    }
}

/// Custom Lucid **Calculator** window (scientific/programmer mode bar + keypad).
fn draw_calculator_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.fill_rect(x, y, w, h, COL_WIN_BODY);
    cv.fill_rect(x, y, w, TITLEBAR_H, COL_WIN_TITLE);
    cv.stroke_window_border(x, y, w, h, COL_WIN_BORDER);
    cv.draw_ui(x + 14, y + 7, "Calculator", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 1, true);

    cv.fill_rect(x + 14, y + 42, w - 28, 56, COL_GLASS_BAR);
    cv.stroke_rect(x + 14, y + 42, w - 28, 56, COL_GLASS_BORDER);
    cv.draw_ui(x + 24, y + 50, "HEX / DEC  |  4096 * 16", COL_META, Style::SmallBold);
    cv.draw_ui(x + 24, y + 70, "65536", COL_INK, Style::LargeBold);

    const KEYS: [&str; 20] = [
        "C", "+/-", "%", "/",
        "7", "8", "9", "*",
        "4", "5", "6", "-",
        "1", "2", "3", "+",
        "0", ".", "0x", "=",
    ];
    let kw = (w - 28 - 18) / 4;
    let kh = 38;
    for (i, k) in KEYS.iter().enumerate() {
        let r = (i as i32) / 4;
        let c = (i as i32) % 4;
        let bx = x + 14 + c * (kw + 6);
        let by = y + 110 + r * (kh + 6);
        let is_eq = i == 19;
        let is_op = c == 3 && !is_eq;
        let bg = if is_eq { COL_ACCENT } else if is_op { COL_ACCENT_PILL } else { COL_GLASS_PILL };
        let bd = if is_eq { COL_ACCENT_SOFT } else if is_op { COL_ACCENT } else { COL_GLASS_BORDER };
        cv.fill_round_rect_alpha(bx, by, kw, kh, bg, 240);
        cv.stroke_window_border(bx, by, kw, kh, bd);
        let lw = ui_font::measure(k, Style::Bold);
        cv.draw_ui(bx + (kw - lw) / 2, by + 12, k, COL_INK, Style::Bold);
    }
}

/// Custom Lucid **Clock** window (RTC UTC readout, world clocks, stopwatch).
fn draw_clock_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.fill_rect(x, y, w, h, COL_WIN_BODY);
    cv.fill_rect(x, y, w, TITLEBAR_H, COL_WIN_TITLE);
    cv.stroke_window_border(x, y, w, h, COL_WIN_BORDER);
    cv.draw_ui(x + 14, y + 7, "Clock", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 1, true);

    let unix = drivers::irq::rtc_unix_secs();
    let (yr, mo, dy, hh, mm, ss) = drivers::irq::unix_to_utc(unix);
    let mut now_buf = StackBuf::<32>::new();
    let _ = write!(now_buf, "{:02}:{:02}:{:02} UTC", hh, mm, ss);
    cv.draw_ui(x + 22, y + 50, now_buf.as_str(), COL_INK, Style::LargeBold);
    let mut date_buf = StackBuf::<64>::new();
    let _ = write!(date_buf, "{:04}-{:02}-{:02}  |  Timer  |  Stopwatch  |  Alarms", yr, mo, dy);
    cv.draw_ui(x + 22, y + 78, date_buf.as_str(), COL_SECONDARY, Style::Regular);

    let mut cy = y + 118;
    for (city, offset) in [("UTC (Kernel RTC)", "+00:00"), ("Asia/Kolkata (IST)", "+05:30"), ("America/New_York", "-05:00")] {
        cv.fill_rect(x + 22, cy, w - 44, 34, COL_ROW_ALT);
        cv.stroke_rect(x + 22, cy, w - 44, 34, COL_GLASS_BORDER);
        cv.draw_ui(x + 34, cy + 10, city, COL_INK, Style::Bold);
        cv.draw_ui(x + w - 96, cy + 10, offset, COL_ACCENT_SOFT, Style::Regular);
        cy += 42;
    }
}

/// Custom Lucid **Notes** window (VFS-backed `/home/lucid/notes.md`).
fn draw_notes_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
    cv.draw_soft_shadow(x, y, w, h, true);
    cv.fill_rect(x, y, w, h, COL_WIN_BODY);
    cv.fill_rect(x, y, w, TITLEBAR_H, COL_WIN_TITLE);
    cv.stroke_window_border(x, y, w, h, COL_WIN_BORDER);
    cv.draw_ui(x + 14, y + 7, "Notes", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 1, true);

    cv.fill_rect(x + 1, y + TITLEBAR_H, 164, h - TITLEBAR_H, COL_GLASS_SIDEBAR);
    cv.fill_rect(x + 165, y + TITLEBAR_H, 1, h - TITLEBAR_H, COL_GLASS_BORDER);
    cv.draw_ui(x + 14, y + 42, "notes.md", COL_INK, Style::Bold);
    cv.draw_ui(x + 14, y + 66, "README.txt", COL_SECONDARY, Style::Regular);
    cv.draw_ui(x + 14, y + 90, "os-release", COL_SECONDARY, Style::Regular);

    let mut ny = y + 46;
    let body = fs::read_file("/home/lucid/notes.md")
        .and_then(|b| core::str::from_utf8(b).ok())
        .unwrap_or("# Lucid OS Notes\n- Native formats: .lbin, .llib, .lkx\n");
    for line in body.lines() {
        if ny + 20 > y + h - 12 { break; }
        cv.draw_ui_clipped(x + 182, ny, x + w - 16, line, COL_INK, Style::Regular);
        ny += 20;
    }
}

fn present_frame() {
    unsafe { gfx::blit_buffer(&COMPOSITOR_FB.pixels, MAX_W as u32); }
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

pub fn launch_files_and_prism() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((28 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
        cv.draw_alpine_wallpaper();
        draw_prism_window(&mut cv, 728, 70 + dy, 514, 412, false);
        draw_files_window(&mut cv, 72, 96 + dy, 682, 488, true);
        draw_topbar(&mut cv, "Files", &["File", "Edit", "View", "Go", "Window"], 0);
        draw_taskbar(&mut cv, Some(AppIcon::Files), false, 0);
        cv.draw_cursor(704, 336);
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
        draw_settings_window(&mut cv, 286, 114 + dy, 708, 434, true);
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
        draw_media_window(&mut cv, 340, 150 + dy, 600, 276);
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
        draw_calculator_window(&mut cv, 460, 108 + dy, 360, 344 + 88);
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
        draw_clock_window(&mut cv, 360, 154 + dy, 560, 286);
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

/// Native Lucid OS boot animation modeled on `Lucid-OS/tools/generate_bootanimation.py`
/// and the `cosmosOS` Figma Boot Animation frames (dusk wallpaper + orbital crescent + wordmark).
pub fn launch_boot_animation() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 12u32 } else { 1u32 };

    for step in 1..=frames {
        let t = ease_out_cubic(step, frames);
        let mut cv = Canvas {
            w: (fb.width as i32).min(MAX_W as i32),
            h: (fb.height as i32).min(MAX_H as i32),
            corners: cfg.corners,
        };
        cv.draw_alpine_wallpaper();
        // Twilight scrim matching generate_bootanimation.py (INK #0D0C1F)
        cv.darken_rect(0, 0, cv.w, cv.h, 138);

        let cx = cv.w / 2;
        let cy = cv.h / 2 - 34;

        // Quiet lavender orbital ring (#8F84E8)
        draw_ring_px(&mut cv, cx, cy, 46, 2, COL_ACCENT_SOFT, (220 * t) >> 8);

        // Sweeping cyan orbital arc (#76D9EB)
        let start_idx = ((step * 3) as usize) & 63;
        for k in 0..18usize {
            let idx = (start_idx + k) & 63;
            let cos_v = COS64[idx];
            let sin_v = COS64[(idx + 48) & 63];
            let px = cx + (56 * cos_v) / 256;
            let py = cy + (56 * sin_v) / 256;
            draw_filled_disc(&mut cv, px, py, 2, COL_ACCENT_CYAN, (240 * t) >> 8);
        }

        // Orbiting Lucid Violet dot (#7657FF)
        let dot_idx = (start_idx + 18) & 63;
        let dot_x = cx + (56 * COS64[dot_idx]) / 256;
        let dot_y = cy + (56 * COS64[(dot_idx + 48) & 63]) / 256;
        draw_filled_disc(&mut cv, dot_x, dot_y, 5, COL_ACCENT, (255 * t) >> 8);

        // Centered Figma Moonwhite 1 crescent mark (2x)
        let mw = MOON_HERO_W as i32;
        let mh = MOON_HERO_H as i32;
        draw_moon_hero(&mut cv, cx - mw / 2, cy - mh / 2, COL_INK);

        // Wordmark & calm subtitle
        let title = "LUCID OS";
        let tw = ui_font::measure(title, Style::LargeBold);
        cv.draw_ui(cx - tw / 2, cy + 74, title, COL_INK, Style::LargeBold);

        let sub = "Lucid Kernel 0.9.6  |  Gumball Compositor";
        let sw = ui_font::measure(sub, Style::Regular);
        cv.draw_ui(cx - sw / 2, cy + 102, sub, COL_SECONDARY, Style::Regular);

        // Clean boot progress bar
        let bar_w = 220;
        let bx = cx - bar_w / 2;
        let by = cy + 134;
        cv.fill_round_rect_alpha(bx, by, bar_w, 5, COL_GLASS_PILL, 210);
        let fill_w = (((bar_w as u32) * t) >> 8).max(16) as i32;
        cv.fill_round_rect_alpha(bx, by, fill_w, 5, COL_ACCENT, 255);

        present_frame();
        if step < frames { pace_frame(28); }
    }
}

/// Boot Animation 2 — Figma `iPhone 14 - Textstart` (`125:514` -> `125:395`):
/// Pure obsidian canvas, kinetic `MOON_HERO` glide + `LucidOS` wordmark reveal
/// driven by Figma's `cubic-bezier(0.75, 0.01, 0.25, 0.99)` curve.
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
        cv.fill_rect(0, 0, cv.w, cv.h, 0x0007_070B);

        let cx = cv.w / 2;
        let cy = cv.h / 2;

        // Subtle violet horizon glow line expanding from center
        let line_w = (((320 * t) >> 8) as i32).max(12);
        cv.fill_rect_alpha(cx - line_w / 2, cy + 44, line_w, 2, COL_ACCENT, (220 * t) >> 8);
        cv.fill_rect_alpha(cx - line_w / 3, cy + 44, (line_w * 2) / 3, 2, COL_ACCENT_SOFT, (255 * t) >> 8);

        // Kinetic Moon + "LucidOS" lockup sliding smoothly into center
        let slide = (((48 * (256 - t)) >> 8) as i32);
        let title = "LucidOS";
        let tw = ui_font::measure(title, Style::LargeBold);
        let mw = MOON_HERO_W as i32;
        let total_w = mw + 16 + tw;
        let x0 = cx - total_w / 2;
        draw_moon_hero(&mut cv, x0 - slide / 2, cy - (MOON_HERO_H as i32) / 2 - 4, COL_INK);
        cv.draw_ui(x0 + mw + 16 + slide / 2, cy - 11, title, COL_INK, Style::LargeBold);

        let sub = "Starting Gumball Compositor...";
        let sw = ui_font::measure(sub, Style::Regular);
        cv.draw_ui(cx - sw / 2, cy + 62 + slide / 3, sub, COL_META, Style::Regular);

        present_frame();
        if step < frames { pace_frame(24); }
    }
}

/// Native Lucid OS Out-of-Box Experience (OOBE) adapted from `com.cosmos.setup`
/// (`MainActivity.java`) and Figma `Welcome!` / `Setupwifi` / `Kiwi - Setup` frames,
/// with smooth Figma bezier entrance + live wallpaper preview thumbnails.
pub fn launch_oobe() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let frames = if cfg.animations { 6u32 } else { 1u32 };

    for step in 1..=frames {
        let t = ease_figma(step, frames);
        let dy = (((32 * (256 - t)) >> 8) as i32);
        let mut cv = Canvas {
            w: (fb.width as i32).min(MAX_W as i32),
            h: (fb.height as i32).min(MAX_H as i32),
            corners: cfg.corners,
        };
        cv.draw_alpine_wallpaper();
        cv.frosted_glass_rect(0, 0, cv.w, cv.h, COL_GLASS_BAR, (118 * t) >> 8, 12);

        let cw = 700;
        let ch = 500;
        let cx = (cv.w - cw) / 2;
        let cy = (cv.h - ch) / 2 + dy;

        cv.draw_soft_shadow(cx, cy, cw, ch, true);
        cv.fill_round_rect_alpha(cx, cy, cw, ch, COL_WIN_BODY, 248);
        cv.stroke_window_border(cx, cy, cw, ch, COL_WIN_BORDER);

        // Top step bar
        cv.fill_rect(cx + 1, cy + 1, cw - 2, 42, COL_WIN_TITLE);
        cv.fill_rect(cx + 1, cy + 43, cw - 2, 1, COL_GLASS_BORDER);
        cv.draw_moon_dock(cx + 18, cy + 12, COL_INK);
        cv.draw_ui(cx + 46, cy + 14, "Lucid Setup", COL_INK, Style::Bold);

        let steps = ["1 Welcome", "2 Wi-Fi", "3 Appearance", "4 Ready"];
        let mut sx = cx + cw - 332;
        for (idx, st) in steps.iter().enumerate() {
            let active = idx == 0;
            let col = if active { COL_ACCENT_SOFT } else { COL_META };
            cv.draw_ui(sx, cy + 15, st, col, if active { Style::Bold } else { Style::Regular });
            sx += ui_font::measure(st, Style::Bold) + 18;
        }

        let px = cx + 34;
        let pw = cw - 68;
        cv.draw_ui(px, cy + 62, "Let's set up your device", COL_INK, Style::LargeBold);
        cv.draw_ui(px, cy + 92, "Running Lucid OS 0.9.6 (AArch64)  -  Your desktop. Your pace.", COL_SECONDARY, Style::Regular);

        // Row 1: Live Wallpaper Preview Thumbnails (cosmosOS Violet vs Obsidian)
        let r1y = cy + 128;
        cv.fill_round_rect_alpha(px, r1y, pw, 74, COL_ROW_ALT, 238);
        cv.stroke_window_border(px, r1y, pw, 74, COL_GLASS_BORDER);
        cv.draw_ui(px + 18, r1y + 18, "Wallpaper & Theme", COL_INK, Style::Bold);
        cv.draw_ui(px + 18, r1y + 39, "cosmosOS Violet (default) or Obsidian", COL_SECONDARY, Style::Regular);
        let is_violet = cfg.wallpaper == WallpaperKind::Violet;
        cv.draw_thumb(px + pw - 186, r1y + 13, 82, 48, WallpaperKind::Violet, if is_violet { COL_ACCENT } else { COL_GLASS_BORDER });
        cv.fill_rect_alpha(px + pw - 185, r1y + 44, 80, 16, COL_GLASS_BAR, 195);
        cv.draw_ui(px + pw - 163, r1y + 46, "Violet", COL_INK, Style::SmallBold);
        cv.draw_thumb(px + pw - 96, r1y + 13, 82, 48, WallpaperKind::Obsidian, if !is_violet { COL_ACCENT } else { COL_GLASS_BORDER });
        cv.fill_rect_alpha(px + pw - 95, r1y + 44, 80, 16, COL_GLASS_BAR, 195);
        cv.draw_ui(px + pw - 79, r1y + 46, "Obsidian", COL_INK, Style::SmallBold);

        // Row 2: Window Geometry
        let r2y = r1y + 84;
        cv.fill_round_rect_alpha(px, r2y, pw, 58, COL_ROW_ALT, 238);
        cv.stroke_window_border(px, r2y, pw, 58, COL_GLASS_BORDER);
        cv.draw_ui(px + 18, r2y + 12, "Window Geometry", COL_INK, Style::Bold);
        cv.draw_ui(px + 18, r2y + 32, "Rounded macOS/GNOME corners or sharp edges", COL_SECONDARY, Style::Regular);
        let is_round = cfg.corners == CornerStyle::Rounded;
        cv.fill_round_rect_alpha(px + pw - 180, r2y + 16, 78, 26, if is_round { COL_ACCENT_PILL } else { COL_GLASS_PILL }, 240);
        cv.stroke_window_border(px + pw - 180, r2y + 16, 78, 26, if is_round { COL_ACCENT } else { COL_GLASS_BORDER });
        cv.draw_ui(px + pw - 166, r2y + 21, "Rounded", COL_INK, Style::Bold);
        cv.fill_round_rect_alpha(px + pw - 94, r2y + 16, 78, 26, if !is_round { COL_ACCENT_PILL } else { COL_GLASS_PILL }, 240);
        cv.stroke_window_border(px + pw - 94, r2y + 16, 78, 26, if !is_round { COL_ACCENT } else { COL_GLASS_BORDER });
        cv.draw_ui(px + pw - 73, r2y + 21, "Sharp", COL_INK, Style::Bold);

        // Row 3: Connect to Wi-Fi (Figma Setupwifi 125:1422 + Kiwi Setup 2 322:10)
        let r3y = r2y + 68;
        cv.fill_round_rect_alpha(px, r3y, pw, 62, COL_ROW_ALT, 238);
        cv.stroke_window_border(px, r3y, pw, 62, COL_GLASS_BORDER);
        cv.draw_ui(px + 18, r3y + 13, "Connect to Wi-Fi  (LucidWi-Fi / LucidAP.NET)", COL_INK, Style::Bold);
        cv.draw_ui(px + 18, r3y + 34, "Set up offline  |  lucid@gumball local account ready", COL_SECONDARY, Style::Regular);
        cv.fill_round_rect_alpha(px + pw - 94, r3y + 18, 78, 26, COL_GLASS_PILL, 235);
        cv.stroke_window_border(px + pw - 94, r3y + 18, 78, 26, COL_GLASS_BORDER);
        cv.draw_ui(px + pw - 76, r3y + 23, "Offline", COL_LIVE, Style::Bold);

        // Bottom footer
        let fy = cy + ch - 62;
        cv.fill_rect(cx + 1, fy - 10, cw - 2, 1, COL_GLASS_BORDER);
        cv.draw_ui(px, fy + 10, "All preferences stay local on this device.", COL_META, Style::Regular);

        let btn_w = 136;
        let btn_x = cx + cw - 34 - btn_w;
        cv.fill_round_rect_alpha(btn_x, fy + 2, btn_w, 34, COL_ACCENT, 255);
        cv.stroke_window_border(btn_x, fy + 2, btn_w, 34, COL_ACCENT_SOFT);
        let cta = "Let's start!";
        let cta_w = ui_font::measure(cta, Style::Bold);
        cv.draw_ui(btn_x + (btn_w - cta_w) / 2, fy + 11, cta, COL_INK, Style::Bold);

        cv.draw_cursor(btn_x + btn_w / 2, fy + 19);
        present_frame();
        if step < frames { pace_frame(16); }
    }
}

/// Graphical Kernel Panic Screen (rendered directly onto the linear framebuffer
/// by `#[panic_handler]` or previewed via `gsh` `panicscreen`).
pub fn render_panic_screen(reason: &str, location: &str, arch_name: &str, magic: u64) {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let mut cv = Canvas {
        w: (fb.width as i32).min(MAX_W as i32),
        h: (fb.height as i32).min(MAX_H as i32),
        corners: CornerStyle::Rounded,
    };
    // Deep obsidian-crimson backdrop (zero lock contention on WALLPAPER_CACHE/DESKTOP_CFG)
    cv.fill_rect(0, 0, cv.w, cv.h, 0x0010_0A14);
    cv.fill_rect_alpha(0, 0, cv.w, 6, 0x00E0_3E52, 255);

    let cw = 740;
    let ch = 360;
    let cx = (cv.w - cw) / 2;
    let cy = (cv.h - ch) / 2;

    cv.draw_soft_shadow(cx, cy, cw, ch, true);
    cv.fill_round_rect_alpha(cx, cy, cw, ch, 0x0018_121E, 250);
    cv.stroke_window_border(cx, cy, cw, ch, 0x00E0_3E52);

    // Header with Moon mark + Panic badge
    draw_moon_hero(&mut cv, cx + 28, cy + 26, COL_INK);
    cv.draw_ui(cx + 84, cy + 28, "Lucid Kernel Panic", 0x00FF_6B7A, Style::LargeBold);
    cv.draw_ui(cx + 84, cy + 54, "Your system encountered an unrecoverable kernel error and halted safely.", COL_SECONDARY, Style::Regular);

    cv.fill_rect(cx + 28, cy + 86, cw - 56, 1, COL_GLASS_BORDER);

    // Diagnostics box
    let bx = cx + 28;
    let by = cy + 104;
    let bw = cw - 56;
    cv.fill_round_rect_alpha(bx, by, bw, 178, 0x0011_0D16, 255);
    cv.stroke_window_border(bx, by, bw, 178, COL_GLASS_BORDER);

    cv.draw_ui(bx + 16, by + 14, "Reason", COL_META, Style::SmallBold);
    cv.draw_ui_clipped(bx + 16, by + 30, bx + bw - 16, reason, COL_INK, Style::Bold);

    cv.draw_ui(bx + 16, by + 62, "Source Location", COL_META, Style::SmallBold);
    cv.draw_mono_clipped(bx + 16, by + 78, bx + bw - 16, location, COL_ACCENT_CYAN);

    let (free_pages, total_pages) = crate::mm::stats();
    let ms = time::uptime_ms();
    let mut sys_buf = StackBuf::<96>::new();
    let _ = write!(
        sys_buf,
        "Arch: {}  |  Kernel: 0.9.6  |  Uptime: {}.{:03}s  |  PMM: {}/{} free",
        arch_name, ms / 1000, ms % 1000, free_pages, total_pages
    );
    cv.draw_ui(bx + 16, by + 110, "System State", COL_META, Style::SmallBold);
    cv.draw_mono_clipped(bx + 16, by + 126, bx + bw - 16, sys_buf.as_str(), COL_SECONDARY);

    let mut sig_buf = StackBuf::<64>::new();
    let _ = write!(sig_buf, "Signature: {:#018x}  |  CPU0 Halted", magic);
    cv.draw_mono_clipped(bx + 16, by + 150, bx + bw - 16, sig_buf.as_str(), COL_META);

    cv.draw_ui(cx + 28, cy + ch - 46, "Serial console log captured. Power-cycle or reset QEMU to restart.", COL_SECONDARY, Style::Regular);

    present_frame();
}
