//! # Lucid Desktop Manager & Frosted-Glass Compositor (`gfx::compositor`)
//!
//! A true desktop environment (not a tiling window manager):
//! - **Clean Desktop (`gui`):** Serene twilight wallpaper, neat desktop items,
//!   frosted-glass macOS global menu bar, and frosted-glass Windows-first
//!   bottom taskbar with pinned supersampled squircle app icons & unified
//!   System Tray + Clock. Zero auto-opened window clutter.
//! - **Lucid Launchpad (`launchpad`):** Full-screen macOS-style frosted-glass
//!   app launcher over the blurred desktop with search bar and 12 crisp 48x48
//!   squircle icons.
//! - **Lucid Files (`files`):** Live VFS-backed file manager with frosted-glass
//!   sidebar, breadcrumb bar, and file list, paired with **Lucid Prism** (a
//!   clean Safari-inspired Lucid browser).

use core::fmt::{self, Write};

use crate::drivers;
use crate::fs::{self, NodeKind};
use crate::gfx::{
    self, font,
    icons::{self, AppIcon, ICON_SIZE},
    ui_font::{self, Style},
};

const MAX_W: usize = 1280;
const MAX_H: usize = 720;
const BACKBUF_PIXELS: usize = MAX_W * MAX_H;

// Lucid Frosted-Glass + Violet Accent Palette (0x00RRGGBB)
const COL_GLASS_BAR: u32 = 0x0016_1520;
const COL_GLASS_SIDEBAR: u32 = 0x001B_1928;
const COL_GLASS_PILL: u32 = 0x0024_2234;
const COL_GLASS_BORDER: u32 = 0x0046_425E;
const COL_SPECULAR: u32 = 0x008A_84AA;

const COL_WIN_BODY: u32 = 0x001A_1922;
const COL_WIN_TITLE: u32 = 0x0025_2332;
const COL_WIN_BORDER: u32 = 0x0052_4D6E;
const COL_ROW_ALT: u32 = 0x0020_1F2B;

// Intentional Lucid Violet accents
const COL_VIOLET: u32 = 0x008B_5CF6;
const COL_VIOLET_SOFT: u32 = 0x00A7_8BFA;
const COL_VIOLET_TINT: u32 = 0x0034_2952;

// High-contrast WCAG AA+ inks
const COL_INK: u32 = 0x00F6_F6FA;
const COL_MENU_INK: u32 = 0x00E4_E4EE;
const COL_SECONDARY: u32 = 0x00C4_C2D2;
const COL_META: u32 = 0x00A8_A6BA;
const COL_LIVE: u32 = 0x006A_C48A;

const TOPBAR_H: i32 = 26;
const TASKBAR_H: i32 = 50;
const TASKBAR_Y: i32 = (MAX_H as i32) - TASKBAR_H;
const TITLEBAR_H: i32 = 30;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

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

struct Canvas {
    w: i32,
    h: i32,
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

    /// Fast O(W*H) separable two-pass box blur over `[x..x+w, y..y+h]` for real frosted glass.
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

    fn fill_round_rect_alpha(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32, alpha: u32) {
        if w < 6 || h < 6 {
            self.fill_rect_alpha(x, y, w, h, col, alpha);
            return;
        }
        self.fill_rect_alpha(x + 2, y, w - 4, 1, col, alpha);
        self.fill_rect_alpha(x + 1, y + 1, w - 2, 1, col, alpha);
        self.fill_rect_alpha(x, y + 2, w, h - 4, col, alpha);
        self.fill_rect_alpha(x + 1, y + h - 2, w - 2, 1, col, alpha);
        self.fill_rect_alpha(x + 2, y + h - 1, w - 4, 1, col, alpha);
    }

    /// Chill, serene atmospheric twilight wallpaper with soft violet-indigo horizon glow.
    fn draw_chill_wallpaper(&mut self) {
        let gx1 = (self.w * 68) / 100;
        let gy1 = (self.h * 34) / 100;
        let gx2 = (self.w * 26) / 100;
        let gy2 = (self.h * 66) / 100;

        unsafe {
            for y in 0..self.h {
                let ty = (y as u32) * 256 / (self.h as u32);
                let base_r = 14 + ((ty * 10) >> 8);
                let base_g = 14 + ((ty * 9) >> 8);
                let base_b = 23 + ((ty * 18) >> 8);

                let dy1 = (y - gy1) as i64;
                let dy1_2 = dy1 * dy1;
                let dy2 = (y - gy2) as i64;
                let dy2_2 = dy2 * dy2;

                let off = (y as usize) * MAX_W;
                for x in 0..self.w {
                    let dx1 = (x - gx1) as i64;
                    let d1 = (dx1 * dx1) / 3 + dy1_2;
                    let w1 = if d1 < 160_000 {
                        let inv = (160_000 - d1) as u32;
                        ((inv >> 8) * (inv >> 8)) >> 13
                    } else {
                        0
                    };

                    let dx2 = (x - gx2) as i64;
                    let d2 = (dx2 * dx2) / 3 + dy2_2;
                    let w2 = if d2 < 140_000 {
                        let inv = (140_000 - d2) as u32;
                        ((inv >> 8) * (inv >> 8)) >> 13
                    } else {
                        0
                    };

                    let r = (base_r + (w1 * 76) / 64 + (w2 * 28) / 64).min(255);
                    let g = (base_g + (w1 * 42) / 64 + (w2 * 40) / 64).min(255);
                    let b = (base_b + (w1 * 124) / 64 + (w2 * 86) / 64).min(255);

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

    fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        self.fill_rect(x, y, w, 1, col);
        self.fill_rect(x, y + h - 1, w, 1, col);
        self.fill_rect(x, y, 1, h, col);
        self.fill_rect(x + w - 1, y, 1, h, col);
    }

    fn fill_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        if w < 6 || h < 6 {
            self.fill_rect(x, y, w, h, col);
            return;
        }
        self.fill_rect(x + 2, y, w - 4, 1, col);
        self.fill_rect(x + 1, y + 1, w - 2, 1, col);
        self.fill_rect(x, y + 2, w, h - 4, col);
        self.fill_rect(x + 1, y + h - 2, w - 2, 1, col);
        self.fill_rect(x + 2, y + h - 1, w - 4, 1, col);
    }

    fn stroke_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        if w < 6 || h < 6 {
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

    fn draw_icon_48(&mut self, x: i32, y: i32, icon: AppIcon) {
        let data = icons::get(icon);
        for row in 0..ICON_SIZE {
            let py = y + row as i32;
            let base = row * ICON_SIZE;
            for col in 0..ICON_SIZE {
                let c = data.palette[data.pixels[base + col] as usize];
                let a = (c >> 24) & 0xff;
                if a > 0 {
                    self.blend_px(x + col as i32, py, c & 0x00ff_ffff, a);
                }
            }
        }
    }

    fn draw_icon_scaled(&mut self, x: i32, y: i32, dst_size: i32, icon: AppIcon) {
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
        self.draw_ui(x, y + 1, s, 0x0008_0810, style);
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
                    b'2' => self.put_px(cx + dx as i32, cy + dy as i32, 0x000A_0A10),
                    _ => {}
                }
            }
        }
    }
}

fn draw_topbar(cv: &mut Canvas, active_app: &str) {
    cv.frosted_glass_rect(0, 0, cv.w, TOPBAR_H, COL_GLASS_BAR, 155, 6);
    cv.fill_rect_alpha(0, TOPBAR_H - 1, cv.w, 1, COL_GLASS_BORDER, 160);

    cv.draw_lucid_crescent(14, 6, COL_VIOLET_SOFT);
    cv.draw_ui(36, 5, active_app, COL_INK, Style::Bold);
    let mut mx = 36 + ui_font::measure(active_app, Style::Bold) + 22;
    for item in ["File", "Edit", "View", "Go", "Window", "Help"] {
        cv.draw_ui(mx, 5, item, COL_MENU_INK, Style::Regular);
        mx += ui_font::measure(item, Style::Regular) + 18;
    }
}

fn draw_taskbar(cv: &mut Canvas, active_icon: Option<AppIcon>, launchpad_open: bool) {
    cv.frosted_glass_rect(0, TASKBAR_Y, cv.w, TASKBAR_H, COL_GLASS_BAR, 165, 8);
    cv.fill_rect_alpha(0, TASKBAR_Y, cv.w, 1, COL_SPECULAR, 95);

    cv.fill_round_rect_alpha(14, TASKBAR_Y + 11, 44, 28, COL_GLASS_PILL, 185);
    cv.stroke_round_rect(14, TASKBAR_Y + 11, 44, 28, COL_GLASS_BORDER);
    cv.fill_round_rect(22, TASKBAR_Y + 22, 16, 6, COL_VIOLET_SOFT);
    cv.fill_rect(43, TASKBAR_Y + 23, 4, 4, COL_META);

    const PINNED: [AppIcon; 6] = [
        AppIcon::Files,
        AppIcon::Prism,
        AppIcon::Terminal,
        AppIcon::Monitor,
        AppIcon::Notes,
        AppIcon::Settings,
    ];
    let slot_w = 44;
    let group_w = 38 + 14 + (PINNED.len() as i32) * slot_w;
    let mut x = (cv.w - group_w) / 2;

    let lbg = if launchpad_open { COL_VIOLET_TINT } else { COL_GLASS_PILL };
    cv.fill_round_rect_alpha(x, TASKBAR_Y + 8, 34, 34, lbg, 210);
    cv.stroke_round_rect(
        x,
        TASKBAR_Y + 8,
        34,
        34,
        if launchpad_open { COL_VIOLET_SOFT } else { COL_GLASS_BORDER },
    );
    cv.draw_lucid_crescent(x + 10, TASKBAR_Y + 18, if launchpad_open { COL_INK } else { COL_VIOLET_SOFT });
    if launchpad_open {
        cv.fill_rect(x + 9, TASKBAR_Y + TASKBAR_H - 3, 16, 2, COL_VIOLET_SOFT);
    }
    x += 42;

    cv.fill_rect_alpha(x, TASKBAR_Y + 13, 1, 24, COL_GLASS_BORDER, 200);
    x += 10;

    for &ic in PINNED.iter() {
        let is_active = active_icon == Some(ic);
        if is_active {
            cv.fill_round_rect_alpha(x, TASKBAR_Y + 5, 40, 40, COL_VIOLET_TINT, 195);
            cv.stroke_round_rect(x, TASKBAR_Y + 5, 40, 40, COL_VIOLET);
        }
        cv.draw_icon_scaled(x + 4, TASKBAR_Y + 9, 32, ic);
        if is_active {
            cv.fill_rect(x + 12, TASKBAR_Y + TASKBAR_H - 3, 16, 2, COL_VIOLET_SOFT);
        }
        x += slot_w;
    }

    let unix = drivers::irq::rtc_unix_secs();
    let (_y, m, d, hh, mm, _ss) = drivers::irq::unix_to_utc(unix);
    let mon = MONTHS.get((m.saturating_sub(1)) as usize).copied().unwrap_or("Dec");
    let mut clk = StackBuf::<20>::new();
    let _ = write!(clk, "{} {:02}  {:02}:{:02}", mon, d, hh, mm);
    let cs = clk.as_str();
    let cw = ui_font::measure(cs, Style::Regular);

    let tray_w = 64 + 14 + cw + 14;
    let tray_x = cv.w - tray_w - 14;
    cv.fill_round_rect_alpha(tray_x, TASKBAR_Y + 11, tray_w, 28, COL_GLASS_PILL, 185);
    cv.stroke_round_rect(tray_x, TASKBAR_Y + 11, tray_w, 28, COL_GLASS_BORDER);
    cv.draw_tray_icons(tray_x + 10, TASKBAR_Y + 19, COL_MENU_INK);
    cv.fill_rect(tray_x + 70, TASKBAR_Y + 17, 1, 16, COL_GLASS_BORDER);
    cv.draw_ui(tray_x + 80, TASKBAR_Y + 17, cs, COL_INK, Style::Regular);
}

fn draw_desktop_icons(cv: &mut Canvas) {
    const ITEMS: [(AppIcon, &str); 3] = [
        (AppIcon::Files, "Lucid Files"),
        (AppIcon::Prism, "Prism"),
        (AppIcon::Terminal, "Terminal"),
    ];
    let mut y = TOPBAR_H + 24;
    for (ic, lbl) in ITEMS.iter() {
        let ix = 34;
        cv.draw_icon_48(ix, y, *ic);
        let lw = ui_font::measure(lbl, Style::Regular);
        cv.draw_ui_shadow(ix + (48 - lw) / 2, y + 54, lbl, COL_INK, Style::Regular);
        y += 94;
    }
}

fn draw_launchpad_overlay(cv: &mut Canvas) {
    cv.frosted_glass_rect(0, TOPBAR_H, cv.w, TASKBAR_Y - TOPBAR_H, 0x0012_101C, 145, 14);

    let sw = 320;
    let sh = 34;
    let sx = (cv.w - sw) / 2;
    let sy = TOPBAR_H + 34;
    cv.fill_round_rect_alpha(sx, sy, sw, sh, COL_GLASS_PILL, 210);
    cv.stroke_round_rect(sx, sy, sw, sh, COL_VIOLET_SOFT);
    cv.stroke_round_rect(sx + 14, sy + 10, 11, 11, COL_SECONDARY);
    cv.put_px(sx + 25, sy + 21, COL_SECONDARY);
    cv.put_px(sx + 26, sy + 22, COL_SECONDARY);
    cv.draw_ui(sx + 34, sy + 9, "Search Lucid apps...", COL_SECONDARY, Style::Regular);

    const GRID: [(AppIcon, &str); 12] = [
        (AppIcon::Files, "Files"),
        (AppIcon::Prism, "Prism"),
        (AppIcon::Terminal, "Terminal"),
        (AppIcon::Settings, "Settings"),
        (AppIcon::Monitor, "Monitor"),
        (AppIcon::Notes, "Notes"),
        (AppIcon::Modules, "Modules"),
        (AppIcon::Store, "Lucid Store"),
        (AppIcon::Media, "Media"),
        (AppIcon::Calculator, "Calculator"),
        (AppIcon::Clock, "Clock"),
        (AppIcon::Recovery, "Recovery"),
    ];

    let cols = 4;
    let cell_w = 180;
    let cell_h = 134;
    let grid_w = cols * cell_w;
    let start_x = (cv.w - grid_w) / 2;
    let start_y = sy + 68;

    for (idx, (ic, name)) in GRID.iter().enumerate() {
        let col = (idx as i32) % cols;
        let row = (idx as i32) / cols;
        let cx = start_x + col * cell_w + (cell_w - 48) / 2;
        let cy = start_y + row * cell_h;

        cv.darken_rect(cx + 2, cy + 6, 44, 46, 70);
        cv.draw_icon_48(cx, cy, *ic);
        let lw = ui_font::measure(name, Style::Regular);
        cv.draw_ui_shadow(cx + (48 - lw) / 2, cy + 58, name, COL_INK, Style::Regular);
    }

    let py = TASKBAR_Y - 34;
    cv.fill_round_rect(cv.w / 2 - 14, py, 8, 8, COL_VIOLET_SOFT);
    cv.fill_round_rect(cv.w / 2 + 4, py, 8, 8, COL_GLASS_BORDER);
}

fn draw_files_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    let side_w = 168;

    cv.frosted_glass_rect(x, y, side_w, h, COL_GLASS_SIDEBAR, 188, 9);
    cv.fill_rect(x + side_w, y, w - side_w, h, COL_WIN_BODY);

    cv.fill_rect_alpha(x + side_w, y, w - side_w, TITLEBAR_H + 8, COL_WIN_TITLE, 240);
    cv.fill_rect(x + side_w, y, 1, h, COL_GLASS_BORDER);
    cv.fill_rect(x + side_w, y + TITLEBAR_H + 8, w - side_w, 1, COL_GLASS_BORDER);

    cv.stroke_round_rect(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });
    if focused {
        cv.fill_rect(x + 2, y + 1, w - 4, 1, COL_SPECULAR);
    }

    cv.draw_ui(x + 16, y + 10, "Lucid Files", COL_INK, Style::Bold);
    let mut sy = y + 48;
    cv.draw_ui(x + 16, sy, "Favorites", COL_META, Style::SmallBold);
    sy += 22;
    for (i, item) in ["Home", "Desktop", "Documents", "Applications"].iter().enumerate() {
        if i == 0 {
            cv.fill_round_rect_alpha(x + 10, sy - 4, side_w - 20, 24, COL_VIOLET_TINT, 225);
            cv.fill_rect(x + 10, sy, 3, 16, COL_VIOLET_SOFT);
            cv.draw_ui(x + 20, sy, item, COL_INK, Style::Bold);
        } else {
            cv.draw_ui(x + 20, sy, item, COL_MENU_INK, Style::Regular);
        }
        sy += 26;
    }
    sy += 12;
    cv.draw_ui(x + 16, sy, "System", COL_META, Style::SmallBold);
    sy += 22;
    for item in ["/etc", "/dev", "/proc"] {
        cv.draw_ui(x + 20, sy, item, COL_SECONDARY, Style::Regular);
        sy += 24;
    }

    cv.fill_round_rect_alpha(x + side_w + 14, y + 7, 220, 24, COL_GLASS_PILL, 210);
    cv.stroke_round_rect(x + side_w + 14, y + 7, 220, 24, COL_GLASS_BORDER);
    cv.draw_ui(x + side_w + 24, y + 11, "Lucid  /  home  /  lucid", COL_INK, Style::Regular);
    cv.draw_win_controls(x + w, y + 4, focused);

    let tx = x + side_w + 16;
    let tw = w - side_w - 32;
    let mut ry = y + TITLEBAR_H + 18;
    cv.fill_rect(tx, ry, tw, 22, COL_ROW_ALT);
    cv.fill_rect(tx, ry + 22, tw, 1, COL_GLASS_BORDER);
    cv.draw_ui(tx + 8, ry + 4, "Name", COL_MENU_INK, Style::Bold);
    cv.draw_ui(tx + 240, ry + 4, "Kind", COL_MENU_INK, Style::Bold);
    cv.draw_ui(tx + 350, ry + 4, "Size", COL_MENU_INK, Style::Bold);
    ry += 28;

    let nodes = fs::snapshot_nodes();
    let mut row_idx = 0usize;
    for n in nodes.iter() {
        if !n.active {
            continue;
        }
        if ry + 24 > y + h - 28 {
            break;
        }
        if row_idx % 2 == 1 {
            cv.fill_rect(tx, ry - 3, tw, 24, COL_ROW_ALT);
        }
        let (kind_str, col) = match n.kind {
            NodeKind::Directory => ("Folder", COL_VIOLET_SOFT),
            NodeKind::RegularFile => ("File", COL_INK),
            NodeKind::CharDevice => ("Device", COL_LIVE),
        };
        let mut sz = StackBuf::<16>::new();
        if n.kind == NodeKind::Directory {
            let _ = write!(sz, "--");
        } else {
            let _ = write!(sz, "{} B", n.data.len());
        }
        cv.draw_ui_clipped(tx + 8, ry, tx + 230, n.path, col, Style::Regular);
        cv.draw_ui(tx + 240, ry, kind_str, COL_SECONDARY, Style::Regular);
        cv.draw_mono_clipped(tx + 350, ry, tx + tw - 8, sz.as_str(), COL_META);
        ry += 25;
        row_idx += 1;
    }

    let mut st = StackBuf::<48>::new();
    let _ = write!(st, "{} items in VFS  -  Lucid RamFS", fs::node_count());
    cv.draw_ui(tx + 8, y + h - 22, st.as_str(), COL_META, Style::SmallBold);
}

fn draw_prism_window(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, focused: bool) {
    cv.draw_soft_shadow(x, y, w, h, focused);
    cv.frosted_glass_rect(x, y, w, 42, COL_GLASS_SIDEBAR, 195, 8);
    cv.fill_rect(x, y + 42, w, h - 42, COL_WIN_BODY);
    cv.fill_rect(x, y + 42, w, 1, COL_GLASS_BORDER);
    cv.stroke_round_rect(x, y, w, h, if focused { COL_WIN_BORDER } else { COL_GLASS_BORDER });
    if focused {
        cv.fill_rect(x + 2, y + 1, w - 4, 1, COL_SPECULAR);
    }

    cv.draw_ui(x + 16, y + 13, "Prism", COL_VIOLET_SOFT, Style::Bold);
    let url_w = 240;
    let url_x = x + (w - url_w) / 2 - 20;
    cv.fill_round_rect_alpha(url_x, y + 8, url_w, 26, COL_GLASS_PILL, 220);
    cv.stroke_round_rect(url_x, y + 8, url_w, 26, COL_GLASS_BORDER);
    cv.draw_ui(url_x + 14, y + 13, "lucid://start", COL_INK, Style::Regular);
    cv.draw_win_controls(x + w, y + 6, focused);

    let cx = x + 36;
    let mut cy = y + 74;
    cv.draw_ui(cx, cy, "Lucid Prism", COL_INK, Style::LargeBold);
    cy += 26;
    cv.draw_ui(cx, cy, "Private, native WebKit-inspired browser for Lucid OS.", COL_SECONDARY, Style::Regular);
    cy += 38;

    cv.draw_ui(cx, cy, "Favorites", COL_MENU_INK, Style::Bold);
    cy += 26;
    for (i, (title, sub)) in [
        ("Lucid Docs", "docs.lucid.local"),
        ("Lucid Labs", "code.lucid.local"),
        ("Kernel Status", "lucid://system"),
    ]
    .iter()
    .enumerate()
    {
        let bx = cx + (i as i32) * 144;
        cv.fill_round_rect_alpha(bx, cy, 132, 68, COL_GLASS_PILL, 210);
        cv.stroke_round_rect(bx, cy, 132, 68, COL_GLASS_BORDER);
        cv.fill_rect(bx + 12, cy + 12, 24, 4, COL_VIOLET_SOFT);
        cv.draw_ui(bx + 12, cy + 26, title, COL_INK, Style::Bold);
        cv.draw_ui_clipped(bx + 12, cy + 44, bx + 124, sub, COL_META, Style::SmallBold);
    }

    cy += 92;
    cv.fill_round_rect_alpha(cx, cy, w - 72, 64, COL_ROW_ALT, 235);
    cv.stroke_round_rect(cx, cy, w - 72, 64, COL_GLASS_BORDER);
    cv.draw_ui(cx + 16, cy + 14, "Privacy Shield Active", COL_LIVE, Style::Bold);
    cv.draw_ui(
        cx + 16,
        cy + 36,
        "0 trackers allowed  -  Sandboxed Lucid IPC renderer",
        COL_SECONDARY,
        Style::Regular,
    );
}

fn present_frame() {
    unsafe {
        gfx::blit_buffer(&COMPOSITOR_FB.pixels, MAX_W as u32);
    }
}

pub fn launch_desktop() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let mut cv = Canvas {
        w: (fb.width as i32).min(MAX_W as i32),
        h: (fb.height as i32).min(MAX_H as i32),
    };
    cv.draw_chill_wallpaper();
    draw_desktop_icons(&mut cv);
    draw_topbar(&mut cv, "Lucid");
    draw_taskbar(&mut cv, None, false);
    cv.draw_cursor(640, 360);
    present_frame();
}

pub fn launch_launchpad() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let mut cv = Canvas {
        w: (fb.width as i32).min(MAX_W as i32),
        h: (fb.height as i32).min(MAX_H as i32),
    };
    cv.draw_chill_wallpaper();
    draw_desktop_icons(&mut cv);
    draw_launchpad_overlay(&mut cv);
    draw_topbar(&mut cv, "Launchpad");
    draw_taskbar(&mut cv, None, true);
    cv.draw_cursor(640, 360);
    present_frame();
}

pub fn launch_files_and_prism() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 {
        return;
    }
    let mut cv = Canvas {
        w: (fb.width as i32).min(MAX_W as i32),
        h: (fb.height as i32).min(MAX_H as i32),
    };
    cv.draw_chill_wallpaper();
    draw_desktop_icons(&mut cv);
    draw_prism_window(&mut cv, 720, 74, 514, 412, false);
    draw_files_window(&mut cv, 118, 112, 650, 466, true);
    draw_topbar(&mut cv, "Lucid Files");
    draw_taskbar(&mut cv, Some(AppIcon::Files), false);
    cv.draw_cursor(704, 340);
    present_frame();
}
