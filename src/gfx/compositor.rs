//! # Lucid Desktop Manager & Frosted-Glass Compositor (`gfx::compositor`)
//!
//! Neutral charcoal frosted-glass desktop environment with:
//! - **Clean Desktop (`gui`):** Calm architectural graphite wallpaper, Trash on
//!   desktop (no duplicate app icons), frosted-glass top menu bar, and
//!   Windows-first bottom taskbar with 6 real pinned apps + unified Tray/Clock.
//! - **Lucid Launchpad (`launchpad`):** Full-screen blurred frosted-glass
//!   launcher with ONLY the 6 real OS apps (no fake bloat, no second page dot,
//!   and no dead menu-bar items while open).
//! - **Lucid Files (`files`):** Real directory-filtered VFS explorer with
//!   `< > ↑` nav controls, relative filenames, inline folder/file icons, and
//!   Trash sidebar entry, alongside a stripped-down **Lucid Prism** browser.
//! - **Lucid Settings (`settings`):** Live **Window Corners (`Rounded` / `Sharp`)**
//!   toggle (`corners sharp` / `corners rounded`) and smooth cubic ease-out
//!   animations across desktop, Launchpad, and window transitions.

use core::fmt::{self, Write};

use crate::drivers;
use crate::fs::{self, NodeKind};
use crate::gfx::{
    self, font,
    icons::{self, AppIcon, ICON_SIZE},
    ui_font::{self, Style},
};
use crate::kernel::sync::SpinLock;
use crate::time;

const MAX_W: usize = 1280;
const MAX_H: usize = 720;
const BACKBUF_PIXELS: usize = MAX_W * MAX_H;

// Pure neutral charcoal frosted-glass palette — zero purple/slate soup (0x00RRGGBB)
const COL_GLASS_BAR: u32 = 0x0015_1619;
const COL_GLASS_SIDEBAR: u32 = 0x001A_1B1F;
const COL_GLASS_PILL: u32 = 0x0024_262B;
const COL_GLASS_BORDER: u32 = 0x003B_3E46;
const COL_SPECULAR: u32 = 0x007E_828E;

const COL_WIN_BODY: u32 = 0x001B_1C20;
const COL_WIN_TITLE: u32 = 0x0025_272C;
const COL_WIN_BORDER: u32 = 0x004D_515B;
const COL_ROW_ALT: u32 = 0x0021_2328;

// Single restrained semantic accent (System Blue)
const COL_ACCENT: u32 = 0x003B_82F6;
const COL_ACCENT_SOFT: u32 = 0x0060_A5FA;
const COL_ACCENT_PILL: u32 = 0x0024_3044;

// WCAG AA+ neutral inks
const COL_INK: u32 = 0x00F4_F5F7;
const COL_MENU_INK: u32 = 0x00E0_E2E6;
const COL_SECONDARY: u32 = 0x00BE_C2CA;
const COL_META: u32 = 0x00A4_A8B2;
const COL_FOLDER_ICON: u32 = 0x0060_A5FA;
const COL_FILE_ICON: u32 = 0x00C8_CCD4;
const COL_LIVE: u32 = 0x005C_B878;

const TOPBAR_H: i32 = 26;
const TASKBAR_H: i32 = 50;
const TASKBAR_Y: i32 = (MAX_H as i32) - TASKBAR_H;
const TITLEBAR_H: i32 = 30;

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
    pub animations: bool,
    pub blur_enabled: bool,
}

static DESKTOP_CFG: SpinLock<DesktopConfig> = SpinLock::new(DesktopConfig {
    corners: CornerStyle::Rounded,
    animations: true,
    blur_enabled: true,
});

pub fn set_corners(style: CornerStyle) {
    DESKTOP_CFG.lock().corners = style;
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

/// Integer cubic ease-out in fixed-point `0..=256` (`1 - (1 - t)^3`).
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

    /// Fast O(W*H) separable two-pass box blur for frosted translucent glass.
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

    /// Clean dark architectural graphite wallpaper — layered geometric shadow planes,
    /// zero purple radial orb blobs, ready to be swapped for a custom user image later.
    fn draw_architectural_wallpaper(&mut self) {
        unsafe {
            for y in 0..self.h {
                // Calm matte graphite vertical slope: #1E2025 (top) -> #131418 (bottom)
                let ty = (y as u32) * 256 / (self.h as u32);
                let base = 30u32.saturating_sub((ty * 11) >> 8);
                let off = (y as usize) * MAX_W;

                // Subtle architectural diagonal light planes (pure neutral luminance, no neon/purple)
                let ridge1 = (self.h * 56) / 100 - (y * 1) / 3;
                let _ = ridge1;
                for x in 0..self.w {
                    let mut v = base;
                    // Diagonal architectural plane 1 (soft brushed-aluminum light edge)
                    let p1 = y * 3 + x - 1480;
                    if p1 > 0 {
                        v = v.saturating_add(5);
                        if p1 < 24 {
                            v = v.saturating_add((24 - p1 as u32) / 5);
                        }
                    }
                    // Diagonal architectural plane 2 (deeper foreground ridge)
                    let p2 = y * 4 - x - 1320;
                    if p2 > 0 {
                        v = v.saturating_sub(4);
                    }
                    // Subtle micro-dither grain so gradients never band
                    let grain = (((x * 17) ^ (y * 31)) & 1) as u32;
                    let r = (v + grain).min(255);
                    let g = (v + grain + 1).min(255);
                    let b = (v + grain + 3).min(255);
                    COMPOSITOR_FB.pixels[off + x as usize] = (r << 16) | (g << 8) | b;
                }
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
            self.darken_rect(x - 1, y + 2, w + 2, h + 4, 92);
        } else {
            self.darken_rect(x - 4, y + 4, w + 8, h + 8, 34);
            self.darken_rect(x - 1, y + 2, w + 2, h + 4, 54);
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

    fn fill_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        if self.corners == CornerStyle::Sharp || w < 6 || h < 6 {
            self.fill_rect(x, y, w, h, col);
            return;
        }
        self.fill_rect(x + 2, y, w - 4, 1, col);
        self.fill_rect(x + 1, y + 1, w - 2, 1, col);
        self.fill_rect(x, y + 2, w, h - 4, col);
        self.fill_rect(x + 1, y + h - 2, w - 2, 1, col);
        self.fill_rect(x + 2, y + h - 1, w - 4, 1, col);
    }

    fn fill_round_rect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
        if self.corners == CornerStyle::Sharp || w < 6 || h < 6 {
            self.fill_rect_alpha(x, y, w, h, col, alpha);
            return;
        }
        self.fill_rect_alpha(x + 2, y, w - 4, 1, col, alpha);
        self.fill_rect_alpha(x + 1, y + 1, w - 2, 1, col, alpha);
        self.fill_rect_alpha(x, y + 2, w, h - 4, col, alpha);
        self.fill_rect_alpha(x + 1, y + h - 2, w - 2, 1, col, alpha);
        self.fill_rect_alpha(x + 2, y + h - 1, w - 4, 1, col, alpha);
    }

    fn stroke_window_border(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        if self.corners == CornerStyle::Sharp || w < 6 || h < 6 {
            self.stroke_rect(x, y, w, h, col);
            return;
        }
        self.fill_rect(x + 2, y, w - 4, 1, col);
        self.fill_rect(x + 2, y + h - 1, w - 4, 1, col);
        self.fill_rect(x, y + 2, 1, h - 4, col);
        self.fill_rect(x + w - 1, y + 2, 1, h - 4, col);
        self.put_px(x + 1, y + 1, col);
        self.put_px(x + w - 2, y + 1, col);
        self.put_px(x + 1, y + h - 2, col);
        self.put_px(x + w - 2, y + h - 2, col);
    }

    fn draw_icon_48(&mut self, x: i32, y: i32, icon: AppIcon, alpha_scale: u32) {
        let data = icons::get(icon);
        for row in 0..ICON_SIZE {
            let py = y + row as i32;
            let base = row * ICON_SIZE;
            for col in 0..ICON_SIZE {
                let c = data.palette[data.pixels[base + col] as usize];
                let a = (((c >> 24) & 0xff) * alpha_scale) >> 8;
                if a > 0 {
                    self.blend_px(x + col as i32, py, c & 0x00ff_ffff, a);
                }
            }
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

    /// Crisp 14x12 inline folder icon for Lucid Files rows & sidebar.
    fn draw_small_folder(&mut self, x: i32, y: i32, col: u32) {
        self.fill_rect(x, y + 1, 6, 2, col);
        self.fill_rect(x, y + 3, 14, 9, col);
        self.fill_rect(x + 1, y + 4, 12, 1, 0x00BF_DBFE);
    }

    /// Crisp 12x14 inline document/file icon for Lucid Files rows.
    fn draw_small_file(&mut self, x: i32, y: i32, col: u32) {
        self.stroke_rect(x + 1, y, 10, 13, col);
        self.fill_rect(x + 3, y + 4, 6, 1, col);
        self.fill_rect(x + 3, y + 7, 6, 1, col);
        self.fill_rect(x + 3, y + 10, 4, 1, col);
    }

    /// Crisp 12x14 inline trash bin icon for Lucid Files sidebar.
    fn draw_small_trash(&mut self, x: i32, y: i32, col: u32) {
        self.fill_rect(x + 4, y, 4, 1, col);
        self.fill_rect(x + 1, y + 2, 10, 1, col);
        self.stroke_rect(x + 2, y + 3, 8, 10, col);
        self.fill_rect(x + 5, y + 5, 1, 6, col);
        self.fill_rect(x + 7, y + 5, 1, 6, col);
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

    fn draw_ui_shadow(&mut self, x: i32, y: i32, s: &str, fg: u32, style: Style) {
        self.draw_ui(x, y + 1, s, 0x0008_080C, style);
        self.draw_ui(x, y, s, fg, style);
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

    fn draw_lucid_crescent(&mut self, x: i32, y: i32, col: u32) {
        const ICON: [&[u8; 14]; 14] = [
            b".....1111.....",
            b"...11111......",
            b"..1111........",
            b".1111.........",
            b".111..........",
            b"1111..........",
            b"1111..........",
            b"1111..........",
            b"1111..........",
            b".111..........",
            b".1111.......1.",
            b"..1111....11..",
            b"...11111111...",
            b".....1111.....",
        ];
        for (dy, row) in ICON.iter().enumerate() {
            for (dx, &px) in row.iter().enumerate() {
                if px == b'1' {
                    self.put_px(x + dx as i32, y + dy as i32, col);
                }
            }
        }
    }

    fn draw_tray_icons(&mut self, x: i32, y: i32, col: u32) {
        self.fill_rect(x, y + 8, 2, 4, col);
        self.fill_rect(x + 3, y + 6, 2, 6, col);
        self.fill_rect(x + 6, y + 4, 2, 8, col);
        self.fill_rect(x + 9, y + 2, 2, 10, col);

        let vx = x + 22;
        self.fill_rect(vx, y + 4, 3, 4, col);
        self.fill_rect(vx + 3, y + 3, 1, 6, col);
        self.fill_rect(vx + 4, y + 2, 1, 8, col);
        self.fill_rect(vx + 5, y + 1, 1, 10, col);
        self.fill_rect(vx + 8, y + 4, 1, 4, col);
        self.fill_rect(vx + 10, y + 3, 1, 6, col);

        let px = x + 44;
        self.fill_rect(px + 4, y + 1, 2, 5, col);
        self.fill_rect(px + 1, y + 3, 1, 6, col);
        self.fill_rect(px + 8, y + 3, 1, 6, col);
        self.fill_rect(px + 2, y + 9, 6, 1, col);
        self.put_px(px + 2, y + 2, col);
        self.put_px(px + 7, y + 2, col);
    }

    fn draw_win_controls(&mut self, right_x: i32, top_y: i32, focused: bool) {
        let btn_w = 36;
        let cy = top_y + TITLEBAR_H / 2;
        let fg = if focused { COL_MENU_INK } else { COL_SECONDARY };

        let close_x = right_x - btn_w - 1;
        let cx = close_x + (btn_w - 8) / 2;
        for i in 0..8i32 {
            self.put_px(cx + i, cy - 4 + i, fg);
            self.put_px(cx + 7 - i, cy - 4 + i, fg);
        }

        let max_x = close_x - btn_w;
        self.stroke_rect(max_x + (btn_w - 9) / 2, cy - 4, 9, 9, fg);

        let min_x = max_x - btn_w;
        self.fill_rect(min_x + (btn_w - 9) / 2, cy, 9, 1, fg);
    }

    fn draw_cursor(&mut self, cx: i32, cy: i32) {
        const CURSOR: [&[u8; 10]; 15] = [
            b"2.........",
            b"22........",
            b"212.......",
            b"2112......",
            b"21112.....",
            b"211112....",
            b"2111112...",
            b"21111112..",
            b"211111112.",
            b"2111122222",
            b"212112....",
            b"22.2112...",
            b"2..2112...",
            b"....212...",
            b".....2....",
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

/// Frosted-glass top bar (`26 px`). When `show_menus` is false (e.g. Launchpad), hides dead menus.
fn draw_topbar(cv: &mut Canvas, active_app: &str, show_menus: bool, y_off: i32) {
    let y = y_off;
    cv.frosted_glass_rect(0, y, cv.w, TOPBAR_H, COL_GLASS_BAR, 165, 6);
    cv.fill_rect_alpha(0, y + TOPBAR_H - 1, cv.w, 1, COL_GLASS_BORDER, 165);

    cv.draw_lucid_crescent(14, y + 6, COL_INK);
    cv.draw_ui(36, y + 5, active_app, COL_INK, Style::Bold);
    if show_menus {
        let mut mx = 36 + ui_font::measure(active_app, Style::Bold) + 22;
        for item in ["File", "Edit", "View", "Window", "Help"] {
            cv.draw_ui(mx, y + 5, item, COL_MENU_INK, Style::Regular);
            mx += ui_font::measure(item, Style::Regular) + 18;
        }
    }
}

/// Frosted-glass Windows-first bottom taskbar (`50 px`) with the 6 real pinned apps + unified Tray & Clock.
fn draw_taskbar(cv: &mut Canvas, active_icon: Option<AppIcon>, launchpad_open: bool, y_off: i32) {
    let ty = TASKBAR_Y + y_off;
    cv.frosted_glass_rect(0, ty, cv.w, TASKBAR_H, COL_GLASS_BAR, 170, 8);
    cv.fill_rect_alpha(0, ty, cv.w, 1, COL_SPECULAR, 95);

    // Contained workspace switcher on far left
    cv.fill_round_rect_alpha(14, ty + 11, 44, 28, COL_GLASS_PILL, 185);
    cv.stroke_window_border(14, ty + 11, 44, 28, COL_GLASS_BORDER);
    cv.fill_round_rect(22, ty + 22, 16, 6, COL_MENU_INK);
    cv.fill_rect(43, ty + 23, 4, 4, COL_META);

    // 6 REAL pinned apps only (zero fake apps)
    const PINNED: [AppIcon; 6] = [
        AppIcon::Files,
        AppIcon::Prism,
        AppIcon::Terminal,
        AppIcon::Monitor,
        AppIcon::Modules,
        AppIcon::Settings,
    ];
    let slot_w = 44;
    let group_w = 38 + 14 + (PINNED.len() as i32) * slot_w;
    let mut x = (cv.w - group_w) / 2;

    // Lucid Launchpad / Crescent button
    let lbg = if launchpad_open { COL_ACCENT_PILL } else { COL_GLASS_PILL };
    cv.fill_round_rect_alpha(x, ty + 8, 34, 34, lbg, 210);
    cv.stroke_window_border(
        x,
        ty + 8,
        34,
        34,
        if launchpad_open { COL_ACCENT_SOFT } else { COL_GLASS_BORDER },
    );
    cv.draw_lucid_crescent(x + 10, ty + 18, COL_INK);
    if launchpad_open {
        cv.fill_rect(x + 9, ty + TASKBAR_H - 3, 16, 2, COL_ACCENT_SOFT);
    }
    x += 42;

    // 1 px divider
    cv.fill_rect_alpha(x, ty + 13, 1, 24, COL_GLASS_BORDER, 200);
    x += 10;

    for &ic in PINNED.iter() {
        let is_active = active_icon == Some(ic);
        if is_active {
            cv.fill_round_rect_alpha(x, ty + 5, 40, 40, COL_ACCENT_PILL, 205);
            cv.stroke_window_border(x, ty + 5, 40, 40, COL_ACCENT);
        }
        cv.draw_icon_scaled(x + 4, ty + 9, 32, ic);
        if is_active {
            cv.fill_rect(x + 12, ty + TASKBAR_H - 3, 16, 2, COL_ACCENT_SOFT);
        }
        x += slot_w;
    }

    // Unified Windows-first bottom-right System Tray + Live Clock
    let unix = drivers::irq::rtc_unix_secs();
    let (_y, m, d, hh, mm, _ss) = drivers::irq::unix_to_utc(unix);
    let mon = MONTHS.get((m.saturating_sub(1)) as usize).copied().unwrap_or("Dec");
    let mut clk = StackBuf::<20>::new();
    let _ = write!(clk, "{} {:02}  {:02}:{:02}", mon, d, hh, mm);
    let cs = clk.as_str();
    let cw = ui_font::measure(cs, Style::Regular);

    let tray_w = 64 + 14 + cw + 14;
    let tray_x = cv.w - tray_w - 14;
    cv.fill_round_rect_alpha(tray_x, ty + 11, tray_w, 28, COL_GLASS_PILL, 185);
    cv.stroke_window_border(tray_x, ty + 11, tray_w, 28, COL_GLASS_BORDER);
    cv.draw_tray_icons(tray_x + 10, ty + 19, COL_MENU_INK);
    cv.fill_rect(tray_x + 70, ty + 17, 1, 16, COL_GLASS_BORDER);
    cv.draw_ui(tray_x + 80, ty + 17, cs, COL_INK, Style::Regular);
}

/// Clean desktop: ONLY Trash in the bottom-right corner above the taskbar (zero duplicate app icons).
fn draw_desktop_trash(cv: &mut Canvas) {
    let tx = cv.w - 88;
    let ty = TASKBAR_Y - 96;
    cv.draw_icon_48(tx, ty, AppIcon::Trash, 256);
    let lbl = "Trash";
    let lw = ui_font::measure(lbl, Style::Regular);
    cv.draw_ui_shadow(tx + (48 - lw) / 2, ty + 54, lbl, COL_INK, Style::Regular);
}

/// Launchpad showing ONLY the 6 real Lucid OS apps (single page, no fake bloat, eased animation `t` 0..=256).
fn draw_launchpad_overlay(cv: &mut Canvas, t: u32) {
    let blur_r = ((14 * t) >> 8).max(2) as i32;
    let bg_alpha = (150 * t) >> 8;
    cv.frosted_glass_rect(0, TOPBAR_H, cv.w, TASKBAR_Y - TOPBAR_H, 0x0011_1216, bg_alpha, blur_r);

    let slide = ((28 * (256 - t)) >> 8) as i32;

    // Centered search pill
    let sw = 320;
    let sh = 34;
    let sx = (cv.w - sw) / 2;
    let sy = TOPBAR_H + 54 + slide;
    cv.fill_round_rect_alpha(sx, sy, sw, sh, COL_GLASS_PILL, (215 * t) >> 8);
    cv.stroke_window_border(sx, sy, sw, sh, COL_GLASS_BORDER);
    cv.stroke_rect(sx + 14, sy + 10, 10, 10, COL_SECONDARY);
    cv.put_px(sx + 24, sy + 20, COL_SECONDARY);
    cv.put_px(sx + 25, sy + 21, COL_SECONDARY);
    cv.draw_ui(sx + 34, sy + 9, "Search applications...", COL_SECONDARY, Style::Regular);

    // 3 x 2 Grid of the 6 REAL OS apps (no Lucid Store, no Recovery, no fake stubs)
    const REAL_APPS: [(AppIcon, &str); 6] = [
        (AppIcon::Files, "Files"),
        (AppIcon::Prism, "Prism"),
        (AppIcon::Terminal, "Terminal"),
        (AppIcon::Monitor, "Monitor"),
        (AppIcon::Modules, "Modules"),
        (AppIcon::Settings, "Settings"),
    ];

    let cols = 3;
    let cell_w = 210;
    let cell_h = 152;
    let grid_w = cols * cell_w;
    let start_x = (cv.w - grid_w) / 2;
    let start_y = sy + 92;

    for (idx, (ic, name)) in REAL_APPS.iter().enumerate() {
        let col = (idx as i32) % cols;
        let row = (idx as i32) / cols;
        let cx = start_x + col * cell_w + (cell_w - 48) / 2;
        let cy = start_y + row * cell_h + slide;

        cv.darken_rect(cx + 2, cy + 6, 44, 46, (68 * t) >> 8);
        cv.draw_icon_48(cx, cy, *ic, t);
        let lw = ui_font::measure(name, Style::Regular);
        cv.draw_ui_shadow(cx + (48 - lw) / 2, cy + 58, name, COL_INK, Style::Regular);
    }
}

/// Real **Lucid Files** explorer: `< > ↑` nav buttons, filtered `/home/lucid` relative entries,
/// inline folder/file icons, plain white/grey text, and Trash in the sidebar.
fn draw_files_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    let side_w = 166;

    cv.frosted_glass_rect(x, y, side_w, h, COL_GLASS_SIDEBAR, 192, 9);
    cv.fill_rect(x + side_w, y, w - side_w, h, COL_WIN_BODY);

    let tb_h = TITLEBAR_H + 8;
    cv.fill_rect_alpha(x + side_w, y, w - side_w, tb_h, COL_WIN_TITLE, 245);
    cv.fill_rect(x + side_w, y, 1, h, COL_GLASS_BORDER);
    cv.fill_rect(x + side_w, y + tb_h, w - side_w, 1, COL_GLASS_BORDER);

    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });
    if focused {
        cv.fill_rect(x + 2, y + 1, w - 4, 1, COL_SPECULAR);
    }

    // Sidebar (clean neutral pill selection, zero glowing left accent stripe)
    cv.draw_ui(x + 16, y + 11, "Files", COL_INK, Style::Bold);
    let mut sy = y + 48;
    cv.draw_ui(x + 16, sy, "Places", COL_META, Style::SmallBold);
    sy += 22;
    for (i, item) in ["Home", "Desktop", "Documents", "Applications"].iter().enumerate() {
        if i == 0 {
            cv.fill_round_rect_alpha(x + 10, sy - 4, side_w - 20, 24, COL_GLASS_PILL, 235);
            cv.draw_small_folder(x + 18, sy + 1, COL_FOLDER_ICON);
            cv.draw_ui(x + 38, sy, item, COL_INK, Style::Bold);
        } else {
            cv.draw_small_folder(x + 18, sy + 1, COL_SECONDARY);
            cv.draw_ui(x + 38, sy, item, COL_MENU_INK, Style::Regular);
        }
        sy += 26;
    }
    // Trash entry with real trash icon
    cv.draw_small_trash(x + 19, sy + 1, COL_SECONDARY);
    cv.draw_ui(x + 38, sy, "Trash", COL_MENU_INK, Style::Regular);
    sy += 34;

    cv.draw_ui(x + 16, sy, "System", COL_META, Style::SmallBold);
    sy += 22;
    for item in ["/etc", "/dev", "/proc"] {
        cv.draw_small_folder(x + 18, sy + 1, COL_META);
        cv.draw_ui(x + 38, sy, item, COL_SECONDARY, Style::Regular);
        sy += 24;
    }

    // Explorer toolbar: `<` `>` `↑` nav buttons + accurate breadcrumb
    let nav_x = x + side_w + 12;
    for (i, sym) in ["<", ">", "^"].iter().enumerate() {
        let bx = nav_x + (i as i32) * 28;
        cv.fill_round_rect_alpha(bx, y + 7, 24, 24, COL_GLASS_PILL, 220);
        cv.stroke_window_border(bx, y + 7, 24, 24, COL_GLASS_BORDER);
        cv.draw_ui(bx + 8, y + 11, sym, if i == 1 { COL_META } else { COL_INK }, Style::Bold);
    }

    let bc_x = nav_x + 90;
    cv.fill_round_rect_alpha(bc_x, y + 7, 210, 24, COL_GLASS_PILL, 220);
    cv.stroke_window_border(bc_x, y + 7, 210, 24, COL_GLASS_BORDER);
    cv.draw_ui(bc_x + 10, y + 11, "Home  /  lucid", COL_INK, Style::Regular);
    cv.draw_win_controls(x + w, y + 4, focused);

    // Sentence-case table header bar
    let tx = x + side_w + 16;
    let tw = w - side_w - 32;
    let mut ry = y + tb_h + 12;
    cv.fill_rect(tx, ry, tw, 22, COL_ROW_ALT);
    cv.fill_rect(tx, ry + 22, tw, 1, COL_GLASS_BORDER);
    cv.draw_ui(tx + 8, ry + 4, "Name", COL_MENU_INK, Style::Bold);
    cv.draw_ui(tx + 240, ry + 4, "Kind", COL_MENU_INK, Style::Bold);
    cv.draw_ui(tx + 340, ry + 4, "Size", COL_MENU_INK, Style::Bold);
    ry += 28;

    // Filter VFS strictly to `/home/lucid/` children and display clean relative names + icons
    let prefix = "/home/lucid/";
    let nodes = fs::snapshot_nodes();
    let mut shown = 0usize;
    for n in nodes.iter() {
        if !n.active {
            continue;
        }
        let Some(rel) = n.path.strip_prefix(prefix) else {
            continue;
        };
        if rel.is_empty() || rel.starts_with('.') || rel.contains('/') {
            continue;
        }
        if ry + 24 > y + h - 28 {
            break;
        }
        if shown % 2 == 1 {
            cv.fill_rect(tx, ry - 3, tw, 24, COL_ROW_ALT);
        }
        let kind_str = match n.kind {
            NodeKind::Directory => {
                cv.draw_small_folder(tx + 8, ry + 1, COL_FOLDER_ICON);
                "Folder"
            }
            NodeKind::RegularFile => {
                cv.draw_small_file(tx + 9, ry, COL_FILE_ICON);
                "Document"
            }
            NodeKind::CharDevice => {
                cv.draw_small_file(tx + 9, ry, COL_LIVE);
                "Device"
            }
        };
        let mut sz = StackBuf::<16>::new();
        if n.kind == NodeKind::Directory {
            let _ = write!(sz, "--");
        } else {
            let _ = write!(sz, "{} B", n.data.len());
        }
        // Plain high-contrast neutral text (zero dim purple links)
        cv.draw_ui_clipped(tx + 28, ry, tx + 230, rel, COL_INK, Style::Regular);
        cv.draw_ui(tx + 240, ry, kind_str, COL_SECONDARY, Style::Regular);
        cv.draw_mono_clipped(tx + 340, ry, tx + tw - 8, sz.as_str(), COL_META);
        ry += 26;
        shown += 1;
    }

    let mut st = StackBuf::<48>::new();
    let _ = write!(st, "{} items in /home/lucid  ({} total VFS)", shown, fs::node_count());
    cv.draw_ui(tx + 8, y + h - 22, st.as_str(), COL_META, Style::SmallBold);
}

/// Stripped-down, honest **Lucid Prism** browser: clean centered URL bar + plain bookmark row.
/// Zero 3-card grid, zero purple top dashes, zero fake marketing/privacy banners.
fn draw_prism_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.frosted_glass_rect(x, y, w, 40, COL_GLASS_SIDEBAR, 200, 8);
    cv.fill_rect(x, y + 40, w, h - 40, COL_WIN_BODY);
    cv.fill_rect(x, y + 40, w, 1, COL_GLASS_BORDER);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });
    if focused {
        cv.fill_rect(x + 2, y + 1, w - 4, 1, COL_SPECULAR);
    }

    cv.draw_ui(x + 14, y + 12, "Prism", COL_INK, Style::Bold);
    let url_w = 220;
    let url_x = x + (w - url_w) / 2 - 22;
    cv.fill_round_rect_alpha(url_x, y + 7, url_w, 26, COL_GLASS_PILL, 225);
    cv.stroke_window_border(url_x, y + 7, url_w, 26, COL_GLASS_BORDER);
    cv.draw_ui(url_x + 12, y + 12, "lucid://start", COL_INK, Style::Regular);
    cv.draw_win_controls(x + w, y + 5, focused);

    // Dead-simple centered start page
    let mid_x = x + w / 2;
    let title = "Prism";
    let tw = ui_font::measure(title, Style::LargeBold);
    cv.draw_ui(mid_x - tw / 2, y + 112, title, COL_INK, Style::LargeBold);

    let box_w = 330;
    let bx = mid_x - box_w / 2;
    let by = y + 148;
    cv.fill_round_rect_alpha(bx, by, box_w, 32, COL_GLASS_PILL, 235);
    cv.stroke_window_border(bx, by, box_w, 32, COL_GLASS_BORDER);
    cv.draw_ui(bx + 14, by + 8, "Enter local address or lucid:// path", COL_META, Style::Regular);

    // Flat row of plain bookmark links (no cards, no top dashes)
    let mut lx = bx + 16;
    let ly = by + 54;
    for link in ["Lucid Docs", "VFS Root", "Kernel Info"] {
        cv.draw_ui(lx, ly, link, COL_ACCENT_SOFT, Style::Regular);
        lx += ui_font::measure(link, Style::Regular) + 28;
    }

    cv.draw_ui(bx + 44, y + h - 32, "Offline mode - network stack pending", COL_META, Style::SmallBold);
}

/// Real **Lucid Settings** window showing live **Window Corners (`Rounded` / `Sharp`)** switcher.
fn draw_settings_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    let side_w = 152;
    cv.frosted_glass_rect(x, y, side_w, h, COL_GLASS_SIDEBAR, 196, 9);
    cv.fill_rect(x + side_w, y, w - side_w, h, COL_WIN_BODY);
    cv.fill_rect_alpha(x + side_w, y, w - side_w, TITLEBAR_H + 6, COL_WIN_TITLE, 245);
    cv.fill_rect(x + side_w, y, 1, h, COL_GLASS_BORDER);
    cv.fill_rect(x + side_w, y + TITLEBAR_H + 6, w - side_w, 1, COL_GLASS_BORDER);
    cv.stroke_window_border(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });
    if focused {
        cv.fill_rect(x + 2, y + 1, w - 4, 1, COL_SPECULAR);
    }

    cv.draw_ui(x + 16, y + 11, "Settings", COL_INK, Style::Bold);
    let mut sy = y + 52;
    for (i, cat) in ["Appearance", "Display", "Input", "System"].iter().enumerate() {
        if i == 0 {
            cv.fill_round_rect_alpha(x + 10, sy - 4, side_w - 20, 24, COL_GLASS_PILL, 235);
            cv.draw_ui(x + 18, sy, cat, COL_INK, Style::Bold);
        } else {
            cv.draw_ui(x + 18, sy, cat, COL_MENU_INK, Style::Regular);
        }
        sy += 28;
    }

    cv.draw_ui(x + side_w + 18, y + 10, "Appearance", COL_INK, Style::Bold);
    cv.draw_win_controls(x + w, y + 3, focused);

    let cfg = config();
    let cx = x + side_w + 22;
    let mut cy = y + 58;

    // 1. Window Corners toggle (`Rounded` vs `Sharp`)
    cv.draw_ui(cx, cy, "Window Borders", COL_INK, Style::Bold);
    cv.draw_ui(cx, cy + 18, "Switch between rounded and sharp window corners", COL_SECONDARY, Style::Regular);
    cy += 44;

    let is_round = cfg.corners == CornerStyle::Rounded;
    // Rounded button
    cv.fill_round_rect_alpha(cx, cy, 112, 30, if is_round { COL_ACCENT_PILL } else { COL_GLASS_PILL }, 240);
    cv.stroke_window_border(cx, cy, 112, 30, if is_round { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.draw_ui(cx + 26, cy + 8, "Rounded", if is_round { COL_INK } else { COL_SECONDARY }, Style::Bold);

    // Sharp button
    let sx = cx + 124;
    cv.fill_rect(sx, cy, 112, 30, if !is_round { COL_ACCENT_PILL } else { COL_GLASS_PILL });
    cv.stroke_rect(sx, cy, 112, 30, if !is_round { COL_ACCENT } else { COL_GLASS_BORDER });
    cv.draw_ui(sx + 34, cy + 8, "Sharp", if !is_round { COL_INK } else { COL_SECONDARY }, Style::Bold);

    cy += 52;
    cv.fill_rect(cx, cy, w - side_w - 44, 1, COL_GLASS_BORDER);
    cy += 18;

    // 2. Frosted Blur & Animations status
    cv.draw_ui(cx, cy, "Frosted Glass Blur", COL_INK, Style::Bold);
    cv.draw_ui(cx + 210, cy, if cfg.blur_enabled { "Enabled" } else { "Off" }, COL_LIVE, Style::Bold);
    cy += 28;
    cv.draw_ui(cx, cy, "Window & Launchpad Animations", COL_INK, Style::Bold);
    cv.draw_ui(cx + 210, cy, if cfg.animations { "Enabled" } else { "Off" }, COL_LIVE, Style::Bold);
    cy += 34;
    cv.draw_ui(cx, cy, "CLI: corners sharp | corners rounded", COL_META, Style::SmallBold);
}

fn present_frame() {
    unsafe {
        gfx::blit_buffer(&COMPOSITOR_FB.pixels, MAX_W as u32);
    }
}

/// 1. Clean Desktop Environment (`gui`) with smooth eased topbar/taskbar entrance animation.
pub fn launch_desktop() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_out_cubic(step, frames);
        let top_off = -((((TOPBAR_H as u32) * (256 - t)) >> 8) as i32);
        let bot_off = (((TASKBAR_H as u32) * (256 - t)) >> 8) as i32;
        let mut cv = Canvas {
            w: (fb.width as i32).min(MAX_W as i32),
            h: (fb.height as i32).min(MAX_H as i32),
            corners: cfg.corners,
        };
        cv.draw_architectural_wallpaper();
        draw_desktop_trash(&mut cv);
        draw_topbar(&mut cv, "Lucid", true, top_off);
        draw_taskbar(&mut cv, None, false, bot_off);
        cv.draw_cursor(640, 360);
        present_frame();
        if step < frames {
            pace_frame(16);
        }
    }
}

/// 2. Full Frosted-Glass Launchpad (`launchpad`) with smooth cubic ease-out blur + slide animation.
pub fn launch_launchpad() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_out_cubic(step, frames);
        let mut cv = Canvas {
            w: (fb.width as i32).min(MAX_W as i32),
            h: (fb.height as i32).min(MAX_H as i32),
            corners: cfg.corners,
        };
        cv.draw_architectural_wallpaper();
        draw_desktop_trash(&mut cv);
        draw_launchpad_overlay(&mut cv, t);
        // No dead desktop menus while Launchpad is open full-screen
        draw_topbar(&mut cv, "Launchpad", false, 0);
        draw_taskbar(&mut cv, None, true, 0);
        cv.draw_cursor(640, 360);
        present_frame();
        if step < frames {
            pace_frame(16);
        }
    }
}

/// 3. **Lucid Files** + **Lucid Prism** (`files`) with eased window slide-up animation.
pub fn launch_files_and_prism() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let cfg = config();
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_out_cubic(step, frames);
        let slide = ((36 * (256 - t)) >> 8) as i32;
        let mut cv = Canvas {
            w: (fb.width as i32).min(MAX_W as i32),
            h: (fb.height as i32).min(MAX_H as i32),
            corners: cfg.corners,
        };
        cv.draw_architectural_wallpaper();
        draw_desktop_trash(&mut cv);
        draw_prism_window(&mut cv, 736, 78 + slide / 2, 502, 392, false);
        draw_files_window(&mut cv, 88, 114 + slide, 650, 456, true);
        draw_topbar(&mut cv, "Files", true, 0);
        draw_taskbar(&mut cv, Some(AppIcon::Files), false, 0);
        cv.draw_cursor(710, 336);
        present_frame();
        if step < frames {
            pace_frame(16);
        }
    }
}

/// 4. **Lucid Settings** (`settings`) demonstrating live Rounded / Sharp window corner switching.
pub fn launch_settings() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let cfg = config();
    let frames = if cfg.animations { 4u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_out_cubic(step, frames);
        let slide = ((28 * (256 - t)) >> 8) as i32;
        let mut cv = Canvas {
            w: (fb.width as i32).min(MAX_W as i32),
            h: (fb.height as i32).min(MAX_H as i32),
            corners: cfg.corners,
        };
        cv.draw_architectural_wallpaper();
        draw_desktop_trash(&mut cv);
        draw_settings_window(&mut cv, 310, 146 + slide, 660, 360, true);
        draw_topbar(&mut cv, "Settings", true, 0);
        draw_taskbar(&mut cv, Some(AppIcon::Settings), false, 0);
        cv.draw_cursor(640, 360);
        present_frame();
        if step < frames {
            pace_frame(16);
        }
    }
}
