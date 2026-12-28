//! # Lucid Desktop Manager & Frosted-Glass Compositor (`gfx::compositor`)

use core::fmt::{self, Write};

use crate::drivers;
use crate::fs::{self, NodeKind};
use crate::gfx::{
    self, font,
    icons::{self, AppIcon, ICON_SIZE},
    moon_sprite::{MOON_DOCK, MOON_DOCK_H, MOON_DOCK_W, MOON_TOPBAR, MOON_TOPBAR_H, MOON_TOPBAR_W},
    ui_font::{self, Style},
};
use crate::kernel::sync::SpinLock;
use crate::time;

const MAX_W: usize = 1280;
const MAX_H: usize = 720;
const BACKBUF_PIXELS: usize = MAX_W * MAX_H;

// cosmosOS neutral dark charcoal tokens (0x00RRGGBB)
const COL_GLASS_BAR: u32 = 0x0010_1010;
const COL_GLASS_SIDEBAR: u32 = 0x0016_1616;
const COL_GLASS_PILL: u32 = 0x002A_2A2A;
const COL_GLASS_BORDER: u32 = 0x0039_3939;
const COL_SPECULAR: u32 = 0x006A_6A6A;

const COL_WIN_BODY: u32 = 0x0016_1616;
const COL_WIN_TITLE: u32 = 0x001E_1E1E;
const COL_WIN_BORDER: u32 = 0x0044_4444;
const COL_ROW_ALT: u32 = 0x001E_1E1E;
const COL_ROW_SEL: u32 = 0x0026_3347;

const COL_ACCENT: u32 = 0x003B_82F6;
const COL_ACCENT_SOFT: u32 = 0x0060_A5FA;
const COL_ACCENT_PILL: u32 = 0x0022_2F42;
const COL_SWITCH_OFF: u32 = 0x0034_3434;

const COL_INK: u32 = 0x00FF_FFFF;
const COL_MENU_INK: u32 = 0x00CF_CFCF;
const COL_SECONDARY: u32 = 0x00B2_BBB5;
const COL_META: u32 = 0x008A_8E94;
const COL_FOLDER_ICON: u32 = 0x0060_A5FA;
const COL_FILE_ICON: u32 = 0x00CF_CFCF;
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
fn hash1d(i: u32, seed: u32) -> i32 {
    let mut x = i.wrapping_mul(374_761_393).wrapping_add(seed.wrapping_mul(668_265_263));
    x = (x ^ (x >> 13)).wrapping_mul(1_274_126_177);
    ((x ^ (x >> 16)) & 0xff) as i32
}

#[inline]
fn noise1d(x: u32, period: u32, seed: u32) -> i32 {
    let xi = x / period;
    let xf = x % period;
    let t = ((xf * 256) / period) as i32;
    let s = (t * t * (768 - 2 * t)) >> 16;
    let a = hash1d(xi, seed);
    let b = hash1d(xi + 1, seed);
    a + (((b - a) * s) >> 8)
}

#[inline]
fn hash2d(ix: u32, iy: u32, seed: u32) -> i32 {
    let mut x = ix
        .wrapping_mul(374_761_393)
        .wrapping_add(iy.wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    x = (x ^ (x >> 13)).wrapping_mul(1_274_126_177);
    ((x ^ (x >> 16)) & 0xff) as i32
}

#[inline]
fn noise2d(x: u32, y: u32, px: u32, py: u32, seed: u32) -> i32 {
    let xi = x / px;
    let xf = x % px;
    let yi = y / py;
    let yf = y % py;
    let tx = ((xf * 256) / px) as i32;
    let ty = ((yf * 256) / py) as i32;
    let sx = (tx * tx * (768 - 2 * tx)) >> 16;
    let sy = (ty * ty * (768 - 2 * ty)) >> 16;
    let v00 = hash2d(xi, yi, seed);
    let v10 = hash2d(xi + 1, yi, seed);
    let v01 = hash2d(xi, yi + 1, seed);
    let v11 = hash2d(xi + 1, yi + 1, seed);
    let a = v00 + (((v10 - v00) * sx) >> 8);
    let b = v01 + (((v11 - v01) * sx) >> 8);
    a + (((b - a) * sy) >> 8)
}

fn fbm_ridge(x: u32, base_y: i32, amp: i32, seed: u32, octaves: u32) -> i32 {
    let mut h = 0i32;
    let mut w = 128i32;
    let mut period = 360u32;
    for o in 0..octaves {
        let n = noise1d(x + seed * 97, period, seed + o * 17);
        let mut r = 255 - (n * 2 - 255).abs();
        r = (r * r) >> 8;
        h += (r * w) >> 8;
        period = (period / 2).max(18);
        w /= 2;
    }
    base_y - ((h * amp) >> 8)
}

fn ensure_wallpaper_cached() {
    unsafe {
        if WALLPAPER_READY {
            return;
        }
    }
    let mut ridges = [[0i32; MAX_W]; 5];
    let params: [(i32, i32, u32, u32); 5] = [
        (455, 195, 11, 5),
        (495, 185, 29, 5),
        (545, 165, 53, 5),
        (600, 135, 81, 4),
        (650, 95, 109, 4),
    ];
    for l in 0..5 {
        let (by, amp, seed, oct) = params[l];
        for x in 0..MAX_W {
            ridges[l][x] = fbm_ridge(x as u32, by, amp, seed, oct);
        }
    }
    let palettes: [([i32; 3], [i32; 3], [i32; 3]); 5] = [
        ([72, 86, 108], [44, 54, 72], [120, 134, 156]),
        ([54, 66, 84], [32, 40, 54], [96, 110, 130]),
        ([40, 48, 62], [22, 27, 36], [72, 84, 102]),
        ([28, 33, 42], [15, 18, 24], [54, 62, 74]),
        ([20, 23, 29], [10, 12, 16], [36, 42, 50]),
    ];
    unsafe {
        for y in 0..MAX_H {
            let yi = y as i32;
            let t = if yi < 480 { (yi * 255) / 480 } else { 255 };
            let (sr, sg, sb) = if t < 160 {
                let u = (t * 255) / 160;
                (10 + ((u * 18) >> 8), 15 + ((u * 26) >> 8), 26 + ((u * 38) >> 8))
            } else {
                let u = ((t - 160) * 255) / 95;
                (28 + ((u * 56) >> 8), 41 + ((u * 48) >> 8), 64 + ((u * 42) >> 8))
            };
            let off = y * MAX_W;
            for x in 0..MAX_W {
                let xi = x as i32;
                let dx = (xi - 860) / 2;
                let dy = yi - 395;
                let d2 = dx * dx + dy * dy * 2;
                let glow = if d2 < 140_000 { (140_000 - d2) / 5500 } else { 0 };
                let mut r = (sr + glow).min(255);
                let mut g = (sg + (glow * 3) / 4).min(255);
                let mut b = (sb + glow / 2).min(255);
                if yi < 380 {
                    let c1 = noise2d((x + y / 3) as u32, (y * 2) as u32, 220, 72, 7);
                    let c2 = noise2d(x as u32, (y * 2) as u32, 110, 36, 19);
                    let cloud = (c1 * 160 + c2 * 96) >> 8;
                    if cloud > 125 {
                        let cw = ((cloud - 125) * (380 - yi)) >> 11;
                        r = (r + cw).min(255);
                        g = (g + cw + (cw >> 3)).min(255);
                        b = (b + cw + (cw >> 2)).min(255);
                    }
                }
                if yi < 270 {
                    let st = hash2d(x as u32, y as u32, 313);
                    if st == 255 && hash2d((x + 7) as u32, (y + 3) as u32, 99) > 228 {
                        let fade = ((270 - yi) * 90) / 270;
                        r = (r + fade).min(255);
                        g = (g + fade).min(255);
                        b = (b + fade + 10).min(255);
                    }
                }
                for l in 0..5 {
                    let ry = ridges[l][x];
                    if yi >= ry {
                        let depth = yi - ry;
                        let slope = if x >= 2 && x + 2 < MAX_W {
                            ridges[l][x - 2] - ridges[l][x + 2]
                        } else {
                            0
                        };
                        let shade = (slope * 2).clamp(-14, 20);
                        let (fog, base, rim) = palettes[l];
                        let m_t = ((depth * 255) / 135).min(255);
                        let mr = (base[0] * m_t + fog[0] * (255 - m_t)) >> 8;
                        let mg = (base[1] * m_t + fog[1] * (255 - m_t)) >> 8;
                        let mb = (base[2] * m_t + fog[2] * (255 - m_t)) >> 8;
                        r = (mr + shade).clamp(0, 255);
                        g = (mg + shade).clamp(0, 255);
                        b = (mb + shade + (shade >> 2)).clamp(0, 255);
                        if depth < 2 && slope >= -2 {
                            let bl = if depth == 0 { 140 } else { 65 };
                            r = (r * (255 - bl) + rim[0] * bl) >> 8;
                            g = (g * (255 - bl) + rim[1] * bl) >> 8;
                            b = (b * (255 - bl) + rim[2] * bl) >> 8;
                        }
                        let tex = (noise2d(x as u32, y as u32, 28, 18, 41) - 128) >> 5;
                        r = (r + tex).clamp(0, 255);
                        g = (g + tex).clamp(0, 255);
                        b = (b + tex).clamp(0, 255);
                    }
                }
                let gn = (((x * 37) ^ (y * 17)) & 3) as i32 - 1;
                let ru = (r + gn).clamp(0, 255) as u32;
                let gu = (g + gn).clamp(0, 255) as u32;
                let bu = (b + gn).clamp(0, 255) as u32;
                WALLPAPER_CACHE[off + x] = (ru << 16) | (gu << 8) | bu;
            }
        }
        WALLPAPER_READY = true;
    }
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

    fn draw_toggle_switch(&mut self, x: i32, y: i32, on: bool) {
        let w = 34;
        let h = 18;
        let track = if on { COL_ACCENT } else { COL_SWITCH_OFF };
        if self.corners == CornerStyle::Sharp {
            self.fill_rect(x, y, w, h, track);
            self.stroke_rect(x, y, w, h, if on { COL_ACCENT_SOFT } else { COL_GLASS_BORDER });
            let kx = if on { x + w - 15 } else { x + 3 };
            self.fill_rect(kx, y + 3, 12, 12, COL_INK);
        } else {
            self.fill_rect(x + 4, y, w - 8, h, track);
            self.fill_rect(x + 2, y + 1, w - 4, h - 2, track);
            self.fill_rect(x + 1, y + 2, w - 2, h - 4, track);
            self.fill_rect(x, y + 4, w, h - 8, track);
            let kx = if on { x + w - 15 } else { x + 3 };
            let ky = y + 3;
            self.fill_rect(kx + 3, ky, 6, 12, COL_INK);
            self.fill_rect(kx + 1, ky + 1, 10, 10, COL_INK);
            self.fill_rect(kx, ky + 3, 12, 6, COL_INK);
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
        if ry + 22 > y + h - 78 { break; }
        if rel == "README.txt" {
            cv.fill_rect(tx, ry - 2, tw, 21, COL_ROW_SEL);
        } else if shown % 2 == 1 {
            cv.fill_rect(tx, ry - 2, tw, 21, COL_ROW_ALT);
        }
        let kind_str = match n.kind {
            NodeKind::Directory => { cv.draw_small_folder(tx + 8, ry + 1, COL_FOLDER_ICON); "Folder" }
            NodeKind::RegularFile => { cv.draw_small_file(tx + 9, ry, COL_FILE_ICON); "Document" }
            NodeKind::CharDevice => { cv.draw_small_file(tx + 9, ry, COL_LIVE); "Device" }
        };
        let mut sz = StackBuf::<16>::new();
        if n.kind == NodeKind::Directory { let _ = write!(sz, "--"); } else { let _ = write!(sz, "{} B", n.data.len()); }
        cv.draw_ui_clipped(tx + 27, ry + 1, tx + 232, rel, COL_INK, Style::Regular);
        cv.draw_ui(tx + 240, ry + 1, kind_str, COL_SECONDARY, Style::Regular);
        cv.draw_mono_clipped(tx + 340, ry + 2, tx + tw - 8, sz.as_str(), COL_META);
        ry += 22;
        shown += 1;
    }

    let foot_y = y + h - 74;
    cv.fill_rect(x + side_w + 1, foot_y, w - side_w - 2, 1, COL_GLASS_BORDER);
    cv.fill_rect(x + side_w + 1, foot_y + 1, w - side_w - 2, 72, COL_ROW_ALT);
    cv.draw_small_file(tx + 4, foot_y + 10, COL_FILE_ICON);
    cv.draw_ui(tx + 22, foot_y + 9, "README.txt", COL_INK, Style::Bold);
    let preview = fs::read_file("/home/lucid/README.txt")
        .and_then(|b| core::str::from_utf8(b).ok())
        .and_then(|s| s.lines().next())
        .unwrap_or("Empty file");
    cv.draw_ui_clipped(tx + 22, foot_y + 27, tx + tw - 8, preview, COL_SECONDARY, Style::Regular);
    let mut st = StackBuf::<48>::new();
    let _ = write!(st, "{} items in /home/lucid  |  {} total VFS nodes", shown, fs::node_count());
    cv.draw_ui(tx + 4, foot_y + 52, st.as_str(), COL_META, Style::SmallBold);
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

    cy += 48;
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

    cv.draw_ui(x + 20, y + 48, "Now Playing", COL_META, Style::SmallBold);
    cv.draw_ui(x + 20, y + 66, "Alpine Dusk - Ambient Synth", COL_INK, Style::LargeBold);
    cv.draw_ui(x + 20, y + 90, "Lucid Local Library  |  48 kHz PCM", COL_SECONDARY, Style::Regular);

    // Waveform bars
    let wy = y + 124;
    for i in 0..48i32 {
        let bx = x + 20 + i * 9;
        let bh = 8 + ((i * 19 + 7) % 34);
        let col = if i < 20 { COL_ACCENT_SOFT } else { COL_GLASS_PILL };
        cv.fill_rect(bx, wy + (44 - bh), 5, bh, col);
    }

    // Transport buttons
    let ty = y + 190;
    for (idx, lbl) in ["Prev", "Play / Pause", "Next", "Queue"].iter().enumerate() {
        let bx = x + 20 + (idx as i32) * 96;
        let bg = if idx == 1 { COL_ACCENT_PILL } else { COL_GLASS_PILL };
        cv.fill_round_rect_alpha(bx, ty, 86, 28, bg, 235);
        cv.stroke_window_border(bx, ty, 86, 28, if idx == 1 { COL_ACCENT } else { COL_GLASS_BORDER });
        cv.draw_ui(bx + 12, ty + 8, lbl, COL_INK, Style::Bold);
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

    const KEYS: [&str; 16] = [
        "C", "+/-", "%", "/",
        "7", "8", "9", "*",
        "4", "5", "6", "-",
        "1", "2", "3", "+",
    ];
    let kw = (w - 28 - 18) / 4;
    let kh = 38;
    for (i, k) in KEYS.iter().enumerate() {
        let r = (i as i32) / 4;
        let c = (i as i32) % 4;
        let bx = x + 14 + c * (kw + 6);
        let by = y + 110 + r * (kh + 6);
        let is_op = c == 3;
        cv.fill_round_rect_alpha(bx, by, kw, kh, if is_op { COL_ACCENT_PILL } else { COL_GLASS_PILL }, 235);
        cv.stroke_window_border(bx, by, kw, kh, if is_op { COL_ACCENT } else { COL_GLASS_BORDER });
        cv.draw_ui(bx + kw / 2 - 4, by + 12, k, COL_INK, Style::Bold);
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
    let mut date_buf = StackBuf::<32>::new();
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
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_out_cubic(step, frames);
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
    let frames = if cfg.animations { 5u32 } else { 1u32 };
    for step in 1..=frames {
        let t = ease_out_cubic(step, frames);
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
    let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
    cv.draw_alpine_wallpaper();
    draw_prism_window(&mut cv, 728, 70, 514, 412, false);
    draw_files_window(&mut cv, 72, 104, 682, 466, true);
    draw_topbar(&mut cv, "Files", &["File", "Edit", "View", "Go", "Window"], 0);
    draw_taskbar(&mut cv, Some(AppIcon::Files), false, 0);
    cv.draw_cursor(704, 336);
    present_frame();
}

pub fn launch_settings() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
    cv.draw_alpine_wallpaper();
    draw_settings_window(&mut cv, 286, 134, 708, 392, true);
    draw_topbar(&mut cv, "Settings", &["View", "Window", "Help"], 0);
    draw_taskbar(&mut cv, Some(AppIcon::Settings), false, 0);
    cv.draw_cursor(640, 360);
    present_frame();
}

pub fn launch_media() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
    cv.draw_alpine_wallpaper();
    draw_media_window(&mut cv, 340, 150, 600, 276);
    draw_topbar(&mut cv, "Media", &["Playback", "Library", "Window"], 0);
    draw_taskbar(&mut cv, Some(AppIcon::Media), false, 0);
    present_frame();
}

pub fn launch_calculator() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
    cv.draw_alpine_wallpaper();
    draw_calculator_window(&mut cv, 460, 118, 360, 386);
    draw_topbar(&mut cv, "Calculator", &["Mode", "Edit", "View"], 0);
    draw_taskbar(&mut cv, Some(AppIcon::Calculator), false, 0);
    present_frame();
}

pub fn launch_clock() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
    cv.draw_alpine_wallpaper();
    draw_clock_window(&mut cv, 360, 154, 560, 286);
    draw_topbar(&mut cv, "Clock", &["Timer", "Stopwatch", "Alarms"], 0);
    draw_taskbar(&mut cv, Some(AppIcon::Clock), false, 0);
    present_frame();
}

pub fn launch_notes() {
    let Some(fb) = gfx::info() else { return };
    if fb.base_addr == 0 { return; }
    let cfg = config();
    let mut cv = Canvas { w: (fb.width as i32).min(MAX_W as i32), h: (fb.height as i32).min(MAX_H as i32), corners: cfg.corners };
    cv.draw_alpine_wallpaper();
    draw_notes_window(&mut cv, 260, 128, 760, 412);
    draw_topbar(&mut cv, "Notes", &["File", "Edit", "Format", "View"], 0);
    draw_taskbar(&mut cv, Some(AppIcon::Notes), false, 0);
    present_frame();
}
