//! # Lucid Display Compositor (`gfx::compositor`)
//!
//! Windows-first 1280x720 double-buffered software compositor incorporating:
//! - **Windows-first shell:** unified bottom-right System Tray + Clock,
//!   centered Lucid Crescent Launcher with divider + 1:1 app buttons, generous
//!   `36x26 px` neutral window controls (red close reserved for hover),
//!   native scrollbars, and crisp 6 px progress bars.
//! - **macOS touches:** razor-thin 24 px global app menu bar, multi-pass
//!   ambient drop shadows, and top specular rim lighting.
//! - **GNOME touches:** contained bottom-left workspace switcher and pure
//!   neutral charcoal surfaces with WCAG AA+ contrast.

use core::fmt::{self, Write};

use crate::arch;
use crate::drivers::{self, DriverState};
use crate::fs;
use crate::gfx::{self, font, ui_font::{self, Style}};
use crate::kernel::{ipc, task};
use crate::kmod::{self, ModuleFormat};
use crate::mm;
use crate::time;

const MAX_W: usize = 1280;
const MAX_H: usize = 720;
const BACKBUF_PIXELS: usize = MAX_W * MAX_H;
const MAX_WINDOWS: usize = 8;

// Pure neutral charcoal palette — zero blue-slate hue bias (0x00RRGGBB)
const COL_BAR: u32 = 0x0018_181B;
const COL_BAR_BORDER: u32 = 0x0030_3037;
const COL_PILL_BG: u32 = 0x0022_2227;

const COL_WIN_BG_ACTIVE: u32 = 0x0025_252A;
const COL_WIN_BG_INACTIVE: u32 = 0x001E_1E22;
const COL_TERM_BG: u32 = 0x0015_1518;
const COL_TABLE_HDR_BG: u32 = 0x0025_252B;

const COL_TITLE_ACTIVE: u32 = 0x0034_343C;
const COL_TITLE_INACTIVE: u32 = 0x0025_252A;
const COL_SPECULAR_TOP: u32 = 0x0082_8290;

const COL_BORDER_ACTIVE: u32 = 0x0064_6470;
const COL_BORDER_INACTIVE: u32 = 0x0035_353D;
const COL_TRACK: u32 = 0x0032_323A;
const COL_SCROLL_TRACK: u32 = 0x0026_262C;
const COL_SCROLL_THUMB: u32 = 0x0052_525C;

// Single intentional system accent reserved for focus & primary data
const COL_ACCENT: u32 = 0x003B_82F6;
const COL_ACCENT_PILL: u32 = 0x002A_2E37;

// WCAG AA+ neutral ink scale (>= 7:1 on dark charcoal surfaces)
const COL_INK: u32 = 0x00F4_F4F7;
const COL_MENU_INK: u32 = 0x00E0_E0E6;
const COL_SECONDARY: u32 = 0x00C4_C4CC;
const COL_META: u32 = 0x00B4_B4BE;
const COL_LIVE_SOFT: u32 = 0x006A_B882; // Restrained sage green so device names stay primary

// Harmonized cool-silver / system-blue crescent moon inside Terminal
const COL_MOON_1: u32 = 0x00F0_F4F8;
const COL_MOON_2: u32 = 0x00C8_DCF4;
const COL_MOON_3: u32 = 0x008A_B8F8;
const COL_MOON_4: u32 = 0x003B_82F6;

const TOPBAR_H: i32 = 24;
const TITLEBAR_H: i32 = 28;
const TASKBAR_H: i32 = 42;
const TASKBAR_Y: i32 = (MAX_H as i32) - TASKBAR_H;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Terminal,
    Resources,
    Devices,
    Modules,
}

#[derive(Debug, Clone, Copy)]
pub struct Window {
    pub active: bool,
    pub id: u32,
    pub app_name: &'static str,
    pub title: &'static str,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub z: u8,
    pub focused: bool,
    pub kind: WindowKind,
}

impl Window {
    const fn empty() -> Self {
        Self {
            active: false,
            id: 0,
            app_name: "",
            title: "",
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            z: 0,
            focused: false,
            kind: WindowKind::Terminal,
        }
    }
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
    fn blend_px4(&mut self, x: i32, y: i32, fg: u32, alpha4: u8) {
        if alpha4 == 0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let idx = (y as usize) * MAX_W + (x as usize);
        if idx >= BACKBUF_PIXELS {
            return;
        }
        if alpha4 >= 15 {
            unsafe {
                COMPOSITOR_FB.pixels[idx] = fg;
            }
            return;
        }
        unsafe {
            let bg = COMPOSITOR_FB.pixels[idx];
            let a = alpha4 as u32;
            let inv = 15 - a;
            let r = (((fg >> 16) & 0xff) * a + ((bg >> 16) & 0xff) * inv) / 15;
            let g = (((fg >> 8) & 0xff) * a + ((bg >> 8) & 0xff) * inv) / 15;
            let b = ((fg & 0xff) * a + (bg & 0xff) * inv) / 15;
            COMPOSITOR_FB.pixels[idx] = (r << 16) | (g << 8) | b;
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

    /// Subtle studio-matte neutral charcoal wallpaper (#28282E center -> #19191D corners)
    /// so window elevation shadows read with clear macOS/Windows Z-axis depth.
    fn draw_matte_wallpaper(&mut self) {
        let cx = self.w / 2;
        let cy = self.h / 3;
        let max_d2 = (cx * cx + (self.h - cy) * (self.h - cy)).max(1) as u64;
        unsafe {
            for y in 0..self.h {
                let dy = (y - cy) as i64;
                let dy2 = (dy * dy) as u64;
                let off = (y as usize) * MAX_W;
                for x in 0..self.w {
                    let dx = (x - cx) as i64;
                    let d2 = (dx * dx) as u64 + dy2;
                    let t = ((d2 * 16) / max_d2).min(16) as u32;
                    let v = 41 - t; // #29292B -> #19191B
                    let col = (v << 16) | (v << 8) | (v + 2).min(255);
                    COMPOSITOR_FB.pixels[off + x as usize] = col;
                }
            }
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

    /// Multi-pass soft ambient drop shadow for unmistakable Z-axis elevation.
    fn draw_soft_shadow(&mut self, x: i32, y: i32, w: i32, h: i32, focused: bool) {
        if focused {
            self.darken_rect(x - 10, y + 6, w + 20, h + 18, 28);
            self.darken_rect(x - 6, y + 5, w + 12, h + 13, 45);
            self.darken_rect(x - 3, y + 4, w + 6, h + 8, 70);
            self.darken_rect(x - 1, y + 2, w + 2, h + 4, 96);
        } else {
            self.darken_rect(x - 3, y + 3, w + 6, h + 6, 36);
            self.darken_rect(x - 1, y + 2, w + 2, h + 3, 56);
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

    fn draw_mono_char(&mut self, x: i32, y: i32, ch: u8, fg: u32) {
        let glyph = font::glyph(ch);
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
    }

    fn draw_mono(&mut self, mut x: i32, y: i32, s: &str, fg: u32) {
        for ch in s.chars() {
            let b = if ch.is_ascii() { ch as u8 } else { b'?' };
            self.draw_mono_char(x, y, b, fg);
            x += 8;
        }
    }

    fn draw_mono_clipped(&mut self, mut x: i32, y: i32, max_x: i32, s: &str, fg: u32) {
        for ch in s.chars() {
            if x + 8 > max_x {
                break;
            }
            let b = if ch.is_ascii() { ch as u8 } else { b'?' };
            self.draw_mono_char(x, y, b, fg);
            x += 8;
        }
    }

    /// Original 14x14 Lucid Crescent Moon launcher icon.
    fn draw_lucid_crescent_icon(&mut self, x: i32, y: i32, col: u32) {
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

    fn draw_app_icon(&mut self, x: i32, y: i32, kind: WindowKind, col: u32) {
        match kind {
            WindowKind::Terminal => {
                self.stroke_rect(x, y + 1, 14, 12, col);
                self.put_px(x + 3, y + 4, col);
                self.put_px(x + 4, y + 5, col);
                self.put_px(x + 5, y + 6, col);
                self.put_px(x + 4, y + 7, col);
                self.put_px(x + 3, y + 8, col);
                self.fill_rect(x + 7, y + 8, 4, 1, col);
            }
            WindowKind::Resources => {
                self.stroke_rect(x, y + 1, 14, 12, col);
                self.fill_rect(x + 3, y + 7, 2, 4, col);
                self.fill_rect(x + 6, y + 4, 2, 7, col);
                self.fill_rect(x + 9, y + 6, 2, 5, col);
            }
            WindowKind::Devices => {
                self.stroke_rect(x + 3, y + 3, 8, 8, col);
                self.fill_rect(x + 5, y + 5, 4, 4, col);
                self.fill_rect(x + 5, y + 1, 1, 2, col);
                self.fill_rect(x + 8, y + 1, 1, 2, col);
                self.fill_rect(x + 5, y + 11, 1, 2, col);
                self.fill_rect(x + 8, y + 11, 1, 2, col);
                self.fill_rect(x + 1, y + 5, 2, 1, col);
                self.fill_rect(x + 1, y + 8, 2, 1, col);
                self.fill_rect(x + 11, y + 5, 2, 1, col);
                self.fill_rect(x + 11, y + 8, 2, 1, col);
            }
            WindowKind::Modules => {
                self.stroke_rect(x + 1, y + 2, 12, 4, col);
                self.fill_rect(x + 1, y + 8, 12, 1, col);
                self.fill_rect(x + 1, y + 11, 12, 1, col);
            }
        }
    }

    fn draw_tray_icons(&mut self, x: i32, y: i32, col: u32) {
        // Network bars
        self.fill_rect(x, y + 8, 2, 4, col);
        self.fill_rect(x + 3, y + 6, 2, 6, col);
        self.fill_rect(x + 6, y + 4, 2, 8, col);
        self.fill_rect(x + 9, y + 2, 2, 10, col);

        // Volume speaker
        let vx = x + 22;
        self.fill_rect(vx, y + 4, 3, 4, col);
        self.fill_rect(vx + 3, y + 3, 1, 6, col);
        self.fill_rect(vx + 4, y + 2, 1, 8, col);
        self.fill_rect(vx + 5, y + 1, 1, 10, col);
        self.fill_rect(vx + 8, y + 4, 1, 4, col);
        self.fill_rect(vx + 10, y + 3, 1, 6, col);

        // Power / Session menu (Recovery & TTY0 live here)
        let px = x + 44;
        self.fill_rect(px + 4, y + 1, 2, 5, col);
        self.fill_rect(px + 1, y + 3, 1, 6, col);
        self.fill_rect(px + 8, y + 3, 1, 6, col);
        self.fill_rect(px + 2, y + 9, 6, 1, col);
        self.put_px(px + 2, y + 2, col);
        self.put_px(px + 7, y + 2, col);
    }

    /// Windows 11-style 36x26 px right-aligned window controls.
    /// Neutral at rest (red close fill is strictly reserved for pointer hover).
    fn draw_win_controls(&mut self, right_x: i32, top_y: i32, focused: bool) {
        let btn_w = 36;
        let cy = top_y + TITLEBAR_H / 2;
        let fg = if focused { COL_MENU_INK } else { COL_SECONDARY };

        // Close (×) — neutral at rest, no loud red box when unfocused/unhovered
        let close_x = right_x - btn_w - 1;
        let cx = close_x + (btn_w - 8) / 2;
        for i in 0..8i32 {
            self.put_px(cx + i, cy - 4 + i, fg);
            self.put_px(cx + 7 - i, cy - 4 + i, fg);
        }

        // Maximize (□)
        let max_x = close_x - btn_w;
        self.stroke_rect(max_x + (btn_w - 9) / 2, cy - 4, 9, 9, fg);

        // Minimize (—)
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

pub struct Compositor {
    windows: [Window; MAX_WINDOWS],
    cursor_x: i32,
    cursor_y: i32,
}

impl Compositor {
    pub const fn new() -> Self {
        Self {
            windows: [Window::empty(); MAX_WINDOWS],
            cursor_x: 640,
            cursor_y: 360,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_window(
        &mut self,
        id: u32,
        app_name: &'static str,
        title: &'static str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        z: u8,
        focused: bool,
        kind: WindowKind,
    ) {
        for slot in self.windows.iter_mut() {
            if !slot.active {
                *slot = Window {
                    active: true,
                    id,
                    app_name,
                    title,
                    x,
                    y,
                    w,
                    h,
                    z,
                    focused,
                    kind,
                };
                return;
            }
        }
    }

    fn focused_app_name(&self) -> &'static str {
        for w in self.windows.iter() {
            if w.active && w.focused {
                return w.app_name;
            }
        }
        "Lucid"
    }

    /// Razor-thin 24 px macOS Global App Menu bar (clock unified into bottom-right System Tray).
    fn draw_topbar(&self, cv: &mut Canvas) {
        cv.fill_rect(0, 0, cv.w, TOPBAR_H - 1, COL_BAR);
        cv.fill_rect(0, TOPBAR_H - 1, cv.w, 1, COL_BAR_BORDER);

        let app = self.focused_app_name();
        cv.draw_ui(14, 4, app, COL_INK, Style::Bold);
        let mut mx = 14 + ui_font::measure(app, Style::Bold) + 22;
        for item in ["File", "Edit", "View", "Window", "Help"] {
            cv.draw_ui(mx, 4, item, COL_MENU_INK, Style::Regular);
            mx += ui_font::measure(item, Style::Regular) + 18;
        }
    }

    /// Anchored Windows-first 42 px bottom taskbar:
    /// Left: contained GNOME workspace pill | Center: Lucid Launcher + divider + 1:1 app buttons | Right: Unified System Tray + Clock.
    fn draw_taskbar(&self, cv: &mut Canvas) {
        cv.fill_rect(0, TASKBAR_Y, cv.w, 1, COL_BAR_BORDER);
        cv.fill_rect(0, TASKBAR_Y + 1, cv.w, TASKBAR_H - 1, COL_BAR);

        // Contained GNOME workspace switcher pill on far left (matches 28 px tray pill height)
        cv.fill_round_rect(12, TASKBAR_Y + 7, 42, 28, COL_PILL_BG);
        cv.stroke_round_rect(12, TASKBAR_Y + 7, 42, 28, COL_BAR_BORDER);
        cv.fill_round_rect(20, TASKBAR_Y + 18, 16, 6, COL_MENU_INK);
        cv.fill_rect(41, TASKBAR_Y + 19, 4, 4, COL_META);

        // Measure centered launcher + divider + 1:1 app buttons
        let mut group_w = 30 + 17; // Lucid launcher (30) + gap (8) + divider (1) + gap (8)
        for w in self.windows.iter() {
            if w.active {
                let st = if w.focused { Style::Bold } else { Style::Regular };
                let lw = ui_font::measure(w.app_name, st);
                group_w += (10 + 14 + 8 + lw + 12) + 6;
            }
        }

        let mut x = (cv.w - group_w) / 2;

        // Lucid Crescent Launcher button
        cv.fill_round_rect(x, TASKBAR_Y + 6, 30, 30, COL_PILL_BG);
        cv.stroke_round_rect(x, TASKBAR_Y + 6, 30, 30, COL_BAR_BORDER);
        cv.draw_lucid_crescent_icon(x + 8, TASKBAR_Y + 14, COL_INK);
        x += 38;

        // Subtle 1 px vertical divider separating launcher from running windows
        cv.fill_rect(x, TASKBAR_Y + 11, 1, 20, COL_BAR_BORDER);
        x += 9;

        // 1:1 app buttons
        for w in self.windows.iter() {
            if !w.active {
                continue;
            }
            let st = if w.focused { Style::Bold } else { Style::Regular };
            let lw = ui_font::measure(w.app_name, st);
            let btn_w = 10 + 14 + 8 + lw + 12;

            if w.focused {
                cv.fill_round_rect(x, TASKBAR_Y + 5, btn_w, 32, COL_ACCENT_PILL);
                cv.stroke_round_rect(x, TASKBAR_Y + 5, btn_w, 32, COL_BORDER_ACTIVE);
            }

            let icon_col = if w.focused { COL_ACCENT } else { COL_SECONDARY };
            let text_col = if w.focused { COL_INK } else { COL_MENU_INK };
            cv.draw_app_icon(x + 10, TASKBAR_Y + 14, w.kind, icon_col);
            cv.draw_ui(x + 32, TASKBAR_Y + 13, w.app_name, text_col, st);

            if w.focused {
                cv.fill_rect(x + btn_w / 2 - 12, TASKBAR_Y + TASKBAR_H - 3, 24, 2, COL_ACCENT);
            } else {
                cv.fill_rect(x + btn_w / 2 - 2, TASKBAR_Y + TASKBAR_H - 3, 4, 2, COL_META);
            }
            x += btn_w + 6;
        }

        // Unified Windows-first bottom-right System Tray + Live Clock
        let unix = drivers::irq::rtc_unix_secs();
        let (_y, m, d, hh, mm, _ss) = drivers::irq::unix_to_utc(unix);
        let mon = MONTHS.get((m.saturating_sub(1)) as usize).copied().unwrap_or("Dec");
        let mut clk = StackBuf::<20>::new();
        let _ = write!(clk, "{} {:02}  {:02}:{:02}", mon, d, hh, mm);
        let cs = clk.as_str();
        let cw = ui_font::measure(cs, Style::Regular);

        let tray_w = 64 + 12 + cw + 14;
        let tray_x = cv.w - tray_w - 12;
        cv.fill_round_rect(tray_x, TASKBAR_Y + 7, tray_w, 28, COL_PILL_BG);
        cv.stroke_round_rect(tray_x, TASKBAR_Y + 7, tray_w, 28, COL_BAR_BORDER);
        cv.draw_tray_icons(tray_x + 10, TASKBAR_Y + 15, COL_MENU_INK);
        cv.fill_rect(tray_x + 70, TASKBAR_Y + 13, 1, 16, COL_BAR_BORDER);
        cv.draw_ui(tray_x + 79, TASKBAR_Y + 13, cs, COL_INK, Style::Regular);
    }

    fn draw_window(&self, cv: &mut Canvas, win: &Window) {
        // 1. Multi-pass soft ambient drop shadow
        cv.draw_soft_shadow(win.x, win.y, win.w, win.h, win.focused);

        // 2. Window body surface
        let body_bg = if win.kind == WindowKind::Terminal {
            COL_TERM_BG
        } else if win.focused {
            COL_WIN_BG_ACTIVE
        } else {
            COL_WIN_BG_INACTIVE
        };
        cv.fill_round_rect(win.x, win.y, win.w, win.h, body_bg);

        // 3. Elevated titlebar band
        let tb_bg = if win.focused { COL_TITLE_ACTIVE } else { COL_TITLE_INACTIVE };
        cv.fill_rect(win.x + 2, win.y + 1, win.w - 4, 1, tb_bg);
        cv.fill_rect(win.x + 1, win.y + 2, win.w - 2, TITLEBAR_H - 2, tb_bg);
        cv.fill_rect(win.x + 1, win.y + TITLEBAR_H, win.w - 2, 1, COL_BORDER_INACTIVE);

        // 4. Outer rim + top specular highlight on active window
        let border = if win.focused { COL_BORDER_ACTIVE } else { COL_BORDER_INACTIVE };
        cv.stroke_round_rect(win.x, win.y, win.w, win.h, border);
        if win.focused {
            cv.fill_rect(win.x + 2, win.y + 1, win.w - 4, 1, COL_SPECULAR_TOP);
        }

        // 5. Left app icon + proportional title
        let icon_col = if win.focused { COL_ACCENT } else { COL_SECONDARY };
        let title_col = if win.focused { COL_INK } else { COL_SECONDARY };
        let title_style = if win.focused { Style::Bold } else { Style::Regular };
        cv.draw_app_icon(win.x + 10, win.y + 7, win.kind, icon_col);
        cv.draw_ui(win.x + 30, win.y + 6, win.title, title_col, title_style);

        // 6. Neutral Windows-style controls (red close reserved for hover)
        cv.draw_win_controls(win.x + win.w, win.y, win.focused);

        let bx = win.x + 14;
        let by = win.y + TITLEBAR_H + 12;
        let max_x = win.x + win.w - 14;
        let max_y = win.y + win.h - 12;

        match win.kind {
            WindowKind::Terminal => self.render_terminal(cv, bx, by, max_x),
            WindowKind::Resources => self.render_resources(cv, bx, by, max_x, win.w - 28),
            WindowKind::Devices => self.render_devices(cv, bx, by, max_x, max_y),
            WindowKind::Modules => self.render_modules(cv, bx, by, max_x),
        }
    }

    fn render_terminal(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32) {
        cv.draw_mono_clipped(x, y, max_x, "gumball# ", COL_ACCENT);
        cv.draw_mono_clipped(x + 72, y, max_x, "neofetch", COL_INK);
        y += 22;

        let moon: [(&str, u32); 7] = [
            ("      _.._      ", COL_MOON_1),
            ("    .' .-'`     ", COL_MOON_1),
            ("   /  /         ", COL_MOON_2),
            ("   |  |         ", COL_MOON_2),
            ("   \\  '.___.;   ", COL_MOON_3),
            ("    '._  _.'    ", COL_MOON_3),
            ("       ``       ", COL_MOON_4),
        ];
        for (i, (line, col)) in moon.iter().enumerate() {
            cv.draw_mono(x, y + (i as i32 + 1) * 17, line, *col);
        }

        let ix = x + 148;
        let (free, total) = mm::stats();
        let (live_drv, total_drv) = drivers::counts();
        let ms = time::uptime_ms();
        let mhz_w = time::freq_hz() / 1_000_000;
        let mhz_t = (time::freq_hz() % 1_000_000) / 100_000;

        cv.draw_mono_clipped(ix, y, max_x, "lucid@gumball", COL_ACCENT);
        cv.draw_mono_clipped(ix, y + 17, max_x, "-------------", COL_META);

        let mut b = StackBuf::<48>::new();
        let _ = write!(b, "OS: Lucid 0.8.4 {}", arch::ARCH_NAME);
        cv.draw_mono_clipped(ix, y + 34, max_x, b.as_str(), COL_INK);
        cv.draw_mono_clipped(ix, y + 51, max_x, "Shell: gsh + Lucid Compositor", COL_INK);
        cv.draw_mono_clipped(ix, y + 68, max_x, "Formats: .lkx / .llib / .lbin", COL_INK);

        let mut u = StackBuf::<48>::new();
        let _ = write!(u, "Uptime: {}.{:03}s ({}.{} MHz)", ms / 1000, ms % 1000, mhz_w, mhz_t);
        cv.draw_mono_clipped(ix, y + 85, max_x, u.as_str(), COL_INK);

        let mut d = StackBuf::<48>::new();
        let _ = write!(d, "Drivers: {} ({} live)", total_drv, live_drv);
        cv.draw_mono_clipped(ix, y + 102, max_x, d.as_str(), COL_INK);

        let mut m = StackBuf::<48>::new();
        let _ = write!(m, "Memory: {} / {} KiB", (total - free) * 4, total * 4);
        cv.draw_mono_clipped(ix, y + 119, max_x, m.as_str(), COL_INK);

        let swatches = [COL_MOON_4, COL_MOON_3, COL_MOON_2, COL_MOON_1, COL_LIVE_SOFT];
        for (i, &c) in swatches.iter().enumerate() {
            cv.fill_rect(ix + (i as i32) * 22, y + 142, 18, 10, c);
        }

        y += 174;
        cv.draw_mono_clipped(x, y, max_x, "gumball# ", COL_ACCENT);
        cv.draw_mono_clipped(x + 72, y, max_x, "ps", COL_INK);
        y += 18;
        cv.draw_mono_clipped(x, y, max_x, "PID   Port  Personality  Task", COL_META);
        y += 17;
        for t in task::snapshot_tasks().iter() {
            if t.state != task::TaskState::Unused {
                let mut row = StackBuf::<64>::new();
                let _ = write!(row, "{:<5} {:<5} {:<12?} {}", t.pid, t.task_port, t.personality, t.name);
                cv.draw_mono_clipped(x, y, max_x, row.as_str(), COL_INK);
                y += 17;
            }
        }

        y += 8;
        cv.draw_mono_clipped(x, y, max_x, "gumball# ", COL_ACCENT);
        cv.fill_rect(x + 72, y + 13, 8, 2, COL_INK);
    }

    /// Crisp 6 px rectangular bar (tight 1 px corners) so low percentages (~2%) read cleanly as a bar, never a dot.
    fn draw_meter(&self, cv: &mut Canvas, x: i32, y: i32, w: i32, used: usize, total: usize, col: u32) {
        cv.fill_rect(x + 1, y, w - 2, 1, COL_TRACK);
        cv.fill_rect(x, y + 1, w, 4, COL_TRACK);
        cv.fill_rect(x + 1, y + 5, w - 2, 1, COL_TRACK);

        let fill = if total > 0 {
            ((used as i32) * w / (total as i32)).clamp(14, w)
        } else {
            0
        };
        if fill > 2 {
            cv.fill_rect(x + 1, y, fill - 2, 1, col);
            cv.fill_rect(x, y + 1, fill, 4, col);
            cv.fill_rect(x + 1, y + 5, fill - 2, 1, col);
        }
    }

    fn render_resources(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32, bar_w: i32) {
        let (free, total) = mm::stats();
        let used = total.saturating_sub(free);

        cv.draw_ui(x, y + 2, "Memory (4 KB frames)", COL_MENU_INK, Style::Regular);
        let mut v1 = StackBuf::<28>::new();
        let _ = write!(v1, "{} / {} KiB", used * 4, total * 4);
        let v1s = v1.as_str();
        let v1w = ui_font::measure(v1s, Style::LargeBold);
        cv.draw_ui(max_x - v1w, y, v1s, COL_INK, Style::LargeBold);
        y += 23;
        self.draw_meter(cv, x, y, bar_w, used, total, COL_ACCENT);
        y += 18;

        let ports = ipc::active_port_count();
        cv.draw_ui(x, y + 2, "IPC Ports", COL_MENU_INK, Style::Regular);
        let mut v2 = StackBuf::<28>::new();
        let _ = write!(v2, "{} / {} active", ports, ipc::MAX_PORTS);
        let v2s = v2.as_str();
        let v2w = ui_font::measure(v2s, Style::Bold);
        cv.draw_ui(max_x - v2w, y + 2, v2s, COL_INK, Style::Bold);
        y += 22;
        self.draw_meter(cv, x, y, bar_w, ports, ipc::MAX_PORTS, COL_ACCENT);
        y += 18;

        let nodes = fs::node_count();
        cv.draw_ui(x, y + 2, "VFS Mounts", COL_MENU_INK, Style::Regular);
        let mut v3 = StackBuf::<28>::new();
        let _ = write!(v3, "{} / {} nodes", nodes, fs::MAX_NODES);
        let v3s = v3.as_str();
        let v3w = ui_font::measure(v3s, Style::Bold);
        cv.draw_ui(max_x - v3w, y + 2, v3s, COL_INK, Style::Bold);
        y += 22;
        self.draw_meter(cv, x, y, bar_w, nodes, fs::MAX_NODES, COL_SECONDARY);
        y += 18;

        let mhz_w = time::freq_hz() / 1_000_000;
        let mhz_t = (time::freq_hz() % 1_000_000) / 100_000;
        let mut s4 = StackBuf::<64>::new();
        let _ = write!(s4, "Timer: {}.{} MHz   Display: 1280x720 ramfb", mhz_w, mhz_t);
        cv.draw_ui_clipped(x, y, max_x, s4.as_str(), COL_SECONDARY, Style::Regular);
    }

    fn render_devices(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32, max_y: i32) {
        let (live, total) = drivers::counts();
        let mut hdr = StackBuf::<64>::new();
        let _ = write!(hdr, "{} active devices, {} standby drivers", live, total - live);
        cv.draw_ui_clipped(x, y, max_x, hdr.as_str(), COL_SECONDARY, Style::Regular);
        y += 22;

        // Reserve 12 px on the right for a native scrollbar
        let table_right = max_x - 12;
        let col_dev = x + 6;
        let col_cls = x + 162;
        let col_state = x + 254;
        let col_base = x + 332;

        // Sentence-case native table header bar (no ALL-CAPS dashboard tell)
        cv.fill_rect(x, y, table_right - x, 22, COL_TABLE_HDR_BG);
        cv.fill_rect(x, y + 22, table_right - x, 1, COL_BORDER_INACTIVE);
        cv.draw_ui(col_dev, y + 4, "Device", COL_MENU_INK, Style::Bold);
        cv.draw_ui(col_cls, y + 4, "Class", COL_MENU_INK, Style::Bold);
        cv.draw_ui(col_state, y + 4, "State", COL_MENU_INK, Style::Bold);
        cv.draw_ui(col_base, y + 4, "Base", COL_MENU_INK, Style::Bold);
        y += 28;

        let list_top = y;
        let snap = drivers::snapshot();
        let mut shown = 0usize;
        let mut shown_standby = 0usize;
        for pass in 0..2 {
            for d in snap.iter() {
                if !d.active {
                    continue;
                }
                if pass == 0 && d.state != DriverState::Live {
                    continue;
                }
                if pass == 1 {
                    if d.state != DriverState::Standby || shown_standby >= 3 {
                        continue;
                    }
                    shown_standby += 1;
                }
                if y + 20 > max_y {
                    break;
                }

                let mut cls_s = StackBuf::<16>::new();
                let _ = write!(cls_s, "{:?}", d.class);
                let mut base_s = StackBuf::<16>::new();
                let _ = write!(base_s, "{:#x}", d.base_addr);

                // Soft sage-green for Active, WCAG AA neutral for Standby
                let (st_lbl, st_col) = match d.state {
                    DriverState::Live => ("Active", COL_LIVE_SOFT),
                    DriverState::Standby => ("Standby", COL_META),
                };

                cv.draw_ui_clipped(col_dev, y, col_cls - 8, d.name, COL_INK, Style::Regular);
                cv.draw_ui_clipped(col_cls, y, col_state - 8, cls_s.as_str(), COL_SECONDARY, Style::Regular);
                cv.draw_ui_clipped(col_state, y, col_base - 8, st_lbl, st_col, Style::Regular);
                cv.draw_mono_clipped(col_base, y, table_right - 4, base_s.as_str(), COL_META);
                y += 21;
                shown += 1;
            }
        }

        // Native vertical scrollbar signaling scrollable live driver list (shown / total)
        let sb_x = table_right + 4;
        let sb_h = (max_y - list_top).max(24);
        cv.fill_round_rect(sb_x, list_top, 6, sb_h, COL_SCROLL_TRACK);
        let thumb_h = if total > 0 {
            ((shown as i32) * sb_h / (total as i32)).clamp(28, sb_h)
        } else {
            sb_h
        };
        cv.fill_round_rect(sb_x, list_top, 6, thumb_h, COL_SCROLL_THUMB);
    }

    fn render_modules(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32) {
        let col_fmt = x + 6;
        let col_sym = x + 76;
        let col_mod = x + 154;
        let col_lay = x + 334;

        // Sentence-case native table header bar
        cv.fill_rect(x, y, max_x - x, 22, COL_TABLE_HDR_BG);
        cv.fill_rect(x, y + 22, max_x - x, 1, COL_BORDER_INACTIVE);
        cv.draw_ui(col_fmt, y + 4, "Format", COL_MENU_INK, Style::Bold);
        cv.draw_ui(col_sym, y + 4, "Symbols", COL_MENU_INK, Style::Bold);
        cv.draw_ui(col_mod, y + 4, "Module", COL_MENU_INK, Style::Bold);
        cv.draw_ui(col_lay, y + 4, "Layer", COL_MENU_INK, Style::Bold);
        y += 28;

        for m in kmod::snapshot_modules().iter() {
            if !m.active {
                continue;
            }
            let (fmt, layer, col) = match m.format {
                ModuleFormat::LucidLkx => (".lkx", "Native Lucid KPI", COL_ACCENT),
                ModuleFormat::LinuxKo => (".ko", "Linux compat shim", COL_INK),
                ModuleFormat::DarwinKext => (".kext", "Darwin compat shim", COL_INK),
            };
            let mut syms = StackBuf::<8>::new();
            let _ = write!(syms, "{}", m.bound_syms);

            cv.draw_mono(col_fmt, y, fmt, col);
            cv.draw_mono(col_sym, y, syms.as_str(), COL_SECONDARY);
            cv.draw_ui_clipped(col_mod, y, col_lay - 8, m.name, COL_INK, Style::Regular);
            cv.draw_ui_clipped(col_lay, y, max_x, layer, col, Style::Regular);
            y += 22;
        }
        y += 8;
        cv.draw_ui_clipped(
            x + 6,
            y,
            max_x,
            "Native formats: .lbin (exec), .llib (shared), .lkx (kernel)",
            COL_SECONDARY,
            Style::Regular,
        );
    }

    pub fn compose_and_present(&self) {
        let Some(fb) = gfx::info() else { return };
        if fb.base_addr == 0 {
            return;
        }
        let w = (fb.width as i32).min(MAX_W as i32);
        let h = (fb.height as i32).min(MAX_H as i32);
        let mut cv = Canvas { w, h };

        // 1. Studio-matte neutral charcoal wallpaper
        cv.draw_matte_wallpaper();

        // 2. Render windows in ascending Z-order (foreground window casts soft shadow)
        for z_pass in 0..=8u8 {
            for win in self.windows.iter() {
                if win.active && win.z == z_pass {
                    self.draw_window(&mut cv, win);
                }
            }
        }

        // 3. Slim global menu bar & unified Windows-first bottom taskbar
        self.draw_topbar(&mut cv);
        self.draw_taskbar(&mut cv);

        // 4. Crisp pointer cursor
        cv.draw_cursor(self.cursor_x, self.cursor_y);

        // 5. Tear-free atomic blit to live linear framebuffer
        unsafe {
            gfx::blit_buffer(&COMPOSITOR_FB.pixels, MAX_W as u32);
        }
    }
}

/// Launch the Windows-first hybrid desktop with genuine Z-axis depth & asymmetric desktop composition.
pub fn launch_desktop() {
    let mut comp = Compositor::new();
    // Background utility windows with generous desktop margins
    comp.add_window(
        2, "System Resources", "System Resources",
        748, 44, 504, 204, 1, false, WindowKind::Resources,
    );
    comp.add_window(
        3, "Hardware Drivers", "Hardware Drivers",
        748, 266, 504, 384, 2, false, WindowKind::Devices,
    );
    comp.add_window(
        4, "Kernel Modules", "Kernel Modules (.lkx)",
        34, 476, 686, 174, 1, false, WindowKind::Modules,
    );
    // Primary foreground Terminal window (Z=4) casting soft ambient drop shadow across desktop
    comp.add_window(
        1, "Terminal", "Terminal - gsh (lucid@gumball)",
        26, 40, 704, 424, 4, true, WindowKind::Terminal,
    );
    comp.cursor_x = 736;
    comp.cursor_y = 252;
    comp.compose_and_present();
}
