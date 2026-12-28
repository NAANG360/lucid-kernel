//! # Lucid Display Compositor (`gfx::compositor`)
//!
//! Windows-first 1280x720 double-buffered software compositor incorporating the
//! strongest ergonomics of macOS (slim global app menu bar) and GNOME (centered
//! clock and uncluttered neutral chrome):
//! - **Typography:** Anti-aliased proportional DejaVu Sans (`ui_font`) for all
//!   UI chrome; monospace (`font`) strictly for Terminal output and tabular data.
//! - **Windows-First Chrome:** Right-aligned minimize/maximize/close controls,
//!   left app icon + title, clear active window elevation (`#3B82F6` focus
//!   border + brighter titlebar + drop shadow), anchored Windows 11-style bottom
//!   taskbar with icon+label app buttons and right-side System Tray.
//! - **Zero AI Defaults:** Neutral graphite surfaces with a single intentional
//!   system-blue accent (`#3B82F6`), no purple-on-slate chrome, no debug tags.

use core::fmt::{self, Write};

use crate::arch;
use crate::drivers::{self, DriverState};
use crate::fs;
use crate::gfx::{self, font, ui_font::{self, Weight}};
use crate::kernel::{ipc, task};
use crate::kmod::{self, ModuleFormat};
use crate::mm;
use crate::time;

const MAX_W: usize = 1280;
const MAX_H: usize = 720;
const BACKBUF_PIXELS: usize = MAX_W * MAX_H;
const MAX_WINDOWS: usize = 8;

// Neutral graphite + Windows System Blue palette (0x00RRGGBB)
const COL_GROUND: u32 = 0x0014_1619;
const COL_BAR: u32 = 0x001A_1D21;
const COL_BAR_BORDER: u32 = 0x002B_3038;

const COL_WIN_BG_ACTIVE: u32 = 0x0023_272D;
const COL_WIN_BG_INACTIVE: u32 = 0x001C_1F24;
const COL_TERM_BG: u32 = 0x0014_171B;

const COL_TITLE_ACTIVE: u32 = 0x002E_333B;
const COL_TITLE_INACTIVE: u32 = 0x001E_2126;

const COL_BORDER_INACTIVE: u32 = 0x002C_313A;
const COL_ACCENT: u32 = 0x003B_82F6;       // Single intentional Windows System Blue
const COL_ACCENT_SOFT: u32 = 0x0027_364D;  // Subtle active taskbar pill fill

const COL_SHADOW_DEEP: u32 = 0x000A_0B0D;
const COL_SHADOW_SOFT: u32 = 0x0010_1215;

const COL_INK: u32 = 0x00EB_EDF0;
const COL_MUTED: u32 = 0x0093_9AA5;
const COL_DIM: u32 = 0x0065_6C77;
const COL_LIVE: u32 = 0x0052_B768;
const COL_CLOSE_HOVER: u32 = 0x00C9_4F4A;

// Crescent moon artwork palette (used ONLY inside Terminal neofetch)
const COL_MOON_HI: u32 = 0x00F2_DCFA;
const COL_MOON_MID: u32 = 0x00D6_AEF5;
const COL_PERWINKLE: u32 = 0x008C_7BF2;
const COL_COBALT: u32 = 0x005C_72E0;
const COL_MAGENTA: u32 = 0x00EC_56B4;

const TOPBAR_H: i32 = 26;
const TITLEBAR_H: i32 = 28;
const TASKBAR_H: i32 = 40;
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

    /// Alpha-blend `fg` over existing backbuffer pixel using 4-bit alpha (`0..=15`).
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

    /// Render anti-aliased proportional sans-serif UI text (`ui_font`).
    fn draw_ui(&mut self, mut x: i32, y: i32, s: &str, fg: u32, weight: Weight) {
        for ch in s.chars() {
            let (g, data) = ui_font::glyph(ch, weight);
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

    fn draw_ui_clipped(&mut self, mut x: i32, y: i32, max_x: i32, s: &str, fg: u32, weight: Weight) {
        for ch in s.chars() {
            let (g, data) = ui_font::glyph(ch, weight);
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

    /// Render 8x16 monospace text strictly for Terminal & tabular data values.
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

    /// Draw crisp 14x14 monochrome/accent vector icons for apps and taskbar.
    fn draw_app_icon(&mut self, x: i32, y: i32, kind: WindowKind, col: u32) {
        match kind {
            WindowKind::Terminal => {
                // Terminal window box + `>_` prompt
                self.stroke_rect(x, y + 1, 14, 12, col);
                self.put_px(x + 3, y + 4, col);
                self.put_px(x + 4, y + 5, col);
                self.put_px(x + 5, y + 6, col);
                self.put_px(x + 4, y + 7, col);
                self.put_px(x + 3, y + 8, col);
                self.fill_rect(x + 7, y + 8, 4, 1, col);
            }
            WindowKind::Resources => {
                // System bar chart / pulse icon
                self.stroke_rect(x, y + 1, 14, 12, col);
                self.fill_rect(x + 3, y + 7, 2, 4, col);
                self.fill_rect(x + 6, y + 4, 2, 7, col);
                self.fill_rect(x + 9, y + 6, 2, 5, col);
            }
            WindowKind::Devices => {
                // Hardware chip / IC icon with pins
                self.stroke_rect(x + 3, y + 3, 8, 8, col);
                self.fill_rect(x + 5, y + 5, 4, 4, col);
                // Top & bottom pins
                self.fill_rect(x + 5, y + 1, 1, 2, col);
                self.fill_rect(x + 8, y + 1, 1, 2, col);
                self.fill_rect(x + 5, y + 11, 1, 2, col);
                self.fill_rect(x + 8, y + 11, 1, 2, col);
                // Left & right pins
                self.fill_rect(x + 1, y + 5, 2, 1, col);
                self.fill_rect(x + 1, y + 8, 2, 1, col);
                self.fill_rect(x + 11, y + 5, 2, 1, col);
                self.fill_rect(x + 11, y + 8, 2, 1, col);
            }
            WindowKind::Modules => {
                // Stacked kernel extension layers
                self.stroke_rect(x + 1, y + 2, 12, 4, col);
                self.fill_rect(x + 1, y + 8, 12, 1, col);
                self.fill_rect(x + 1, y + 11, 12, 1, col);
            }
        }
    }

    /// Windows 11-style 4-pane Start / App Launcher icon (14x14).
    fn draw_start_icon(&mut self, x: i32, y: i32, col: u32) {
        self.fill_rect(x, y, 6, 6, col);
        self.fill_rect(x + 8, y, 6, 6, col);
        self.fill_rect(x, y + 8, 6, 6, col);
        self.fill_rect(x + 8, y + 8, 6, 6, col);
    }

    /// Clean pixel-drawn Quick Settings tray icons (Wi-Fi, Volume, Power/System).
    fn draw_tray_icons(&mut self, x: i32, y: i32, col: u32) {
        // 1. Signal / Network bars (x..x+12)
        self.fill_rect(x, y + 8, 2, 3, col);
        self.fill_rect(x + 3, y + 6, 2, 5, col);
        self.fill_rect(x + 6, y + 4, 2, 7, col);
        self.fill_rect(x + 9, y + 2, 2, 9, col);

        // 2. Speaker / Volume icon (x+22..x+34)
        let vx = x + 22;
        self.fill_rect(vx, y + 4, 3, 4, col);
        self.fill_rect(vx + 3, y + 3, 1, 6, col);
        self.fill_rect(vx + 4, y + 2, 1, 8, col);
        self.fill_rect(vx + 5, y + 1, 1, 10, col);
        self.fill_rect(vx + 8, y + 4, 1, 4, col);
        self.fill_rect(vx + 10, y + 3, 1, 6, col);

        // 3. Power / Session menu icon (Recovery & TTY0 live here) (x+44..x+54)
        let px = x + 44;
        self.fill_rect(px + 4, y + 1, 2, 5, col);
        self.fill_rect(px + 1, y + 3, 1, 6, col);
        self.fill_rect(px + 8, y + 3, 1, 6, col);
        self.fill_rect(px + 2, y + 9, 6, 1, col);
        self.put_px(px + 2, y + 2, col);
        self.put_px(px + 7, y + 2, col);
    }

    /// Windows right-aligned window controls: `—`, `□`, `×` (plus optional snap glyph).
    fn draw_win_controls(&mut self, right_x: i32, top_y: i32, focused: bool) {
        let col = if focused { COL_INK } else { COL_DIM };
        let cy = top_y + 13;

        // Close (×) at right_x - 18
        let cx = right_x - 20;
        let close_col = if focused { COL_CLOSE_HOVER } else { COL_DIM };
        for i in 0..8i32 {
            self.put_px(cx + i, cy - 4 + i, close_col);
            self.put_px(cx + 7 - i, cy - 4 + i, close_col);
        }

        // Maximize (□) at right_x - 46
        let mx = right_x - 46;
        self.stroke_rect(mx, cy - 4, 8, 8, col);

        // Minimize (—) at right_x - 72
        let min_x = right_x - 72;
        self.fill_rect(min_x, cy, 8, 1, col);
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
                    b'2' => self.put_px(cx + dx as i32, cy + dy as i32, COL_SHADOW_DEEP),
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

    /// Slim 26 px top bar: macOS Global App Menu (left) + GNOME centered clock + clean Quick Settings icons (right).
    fn draw_topbar(&self, cv: &mut Canvas) {
        cv.fill_rect(0, 0, cv.w, TOPBAR_H - 1, COL_BAR);
        cv.fill_rect(0, TOPBAR_H - 1, cv.w, 1, COL_BAR_BORDER);

        // macOS global app menu in proportional sans-serif
        let app = self.focused_app_name();
        cv.draw_ui(14, 5, app, COL_INK, Weight::Bold);
        let mut mx = 14 + ui_font::measure(app, Weight::Bold) + 20;
        for item in ["File", "Edit", "View", "Window", "Help"] {
            cv.draw_ui(mx, 5, item, COL_MUTED, Weight::Regular);
            mx += ui_font::measure(item, Weight::Regular) + 16;
        }

        // GNOME centered live UTC clock (proportional sans-serif)
        let unix = drivers::irq::rtc_unix_secs();
        let (_y, m, d, hh, mm, _ss) = drivers::irq::unix_to_utc(unix);
        let mon = MONTHS.get((m.saturating_sub(1)) as usize).copied().unwrap_or("Dec");
        let mut clk = StackBuf::<24>::new();
        let _ = write!(clk, "{} {:02}  {:02}:{:02}", mon, d, hh, mm);
        let cs = clk.as_str();
        let cw = ui_font::measure(cs, Weight::Bold);
        cv.draw_ui((cv.w - cw) / 2, 5, cs, COL_INK, Weight::Bold);

        // Clean system tray icons on the right (no raw kernel debug strings)
        cv.draw_tray_icons(cv.w - 72, 7, COL_MUTED);
    }

    /// Windows 11-style anchored bottom taskbar (`40 px`) with centered icon+label apps & right System Tray.
    fn draw_taskbar(&self, cv: &mut Canvas) {
        cv.fill_rect(0, TASKBAR_Y, cv.w, 1, COL_BAR_BORDER);
        cv.fill_rect(0, TASKBAR_Y + 1, cv.w, TASKBAR_H - 1, COL_BAR);

        // Measure centered Windows 11 app group (Start + running apps with icons + proportional labels)
        let mut group_w = 34; // Start button + gap
        for w in self.windows.iter() {
            if w.active {
                let lw = ui_font::measure(w.app_name, Weight::Regular);
                group_w += (10 + 14 + 8 + lw + 12) + 6;
            }
        }

        let mut x = (cv.w - group_w) / 2;

        // Windows Start / App Grid button
        cv.fill_round_rect(x, TASKBAR_Y + 6, 28, 28, COL_TITLE_INACTIVE);
        cv.draw_start_icon(x + 7, TASKBAR_Y + 13, COL_ACCENT);
        x += 34;

        // Icon + label taskbar items
        for w in self.windows.iter() {
            if !w.active {
                continue;
            }
            let weight = if w.focused { Weight::Bold } else { Weight::Regular };
            let lw = ui_font::measure(w.app_name, weight);
            let btn_w = 10 + 14 + 8 + lw + 12;

            if w.focused {
                cv.fill_round_rect(x, TASKBAR_Y + 5, btn_w, 30, COL_ACCENT_SOFT);
                cv.stroke_round_rect(x, TASKBAR_Y + 5, btn_w, 30, COL_BAR_BORDER);
            }

            let icon_col = if w.focused { COL_ACCENT } else { COL_MUTED };
            let text_col = if w.focused { COL_INK } else { COL_MUTED };
            cv.draw_app_icon(x + 10, TASKBAR_Y + 13, w.kind, icon_col);
            cv.draw_ui(x + 32, TASKBAR_Y + 12, w.app_name, text_col, weight);

            if w.focused {
                // Windows 11 crisp active bottom pill
                cv.fill_rect(x + btn_w / 2 - 10, TASKBAR_Y + TASKBAR_H - 3, 20, 2, COL_ACCENT);
            } else {
                // Subtle open-app dot
                cv.fill_rect(x + btn_w / 2 - 2, TASKBAR_Y + TASKBAR_H - 3, 4, 2, COL_DIM);
            }
            x += btn_w + 6;
        }

        // Far-left subtle OS workspace pill (GNOME touch tucked cleanly out of the way)
        cv.fill_round_rect(14, TASKBAR_Y + 17, 16, 6, COL_MUTED);
        cv.fill_rect(35, TASKBAR_Y + 18, 4, 4, COL_DIM);

        // Far-right Windows System Tray (Session/Power menu for Recovery & TTY0 + quick status)
        let sys_lbl = "System";
        let sw = ui_font::measure(sys_lbl, Weight::Regular);
        let sx = cv.w - sw - 26;
        cv.fill_round_rect(sx - 10, TASKBAR_Y + 7, sw + 22, 26, COL_TITLE_INACTIVE);
        cv.stroke_round_rect(sx - 10, TASKBAR_Y + 7, sw + 22, 26, COL_BAR_BORDER);
        cv.fill_rect(sx - 2, TASKBAR_Y + 17, 5, 5, COL_LIVE);
        cv.draw_ui(sx + 8, TASKBAR_Y + 12, sys_lbl, COL_MUTED, Weight::Regular);
    }

    fn draw_window(&self, cv: &mut Canvas, win: &Window) {
        // Multi-step drop shadow (stronger elevation on focused window)
        if win.focused {
            cv.fill_round_rect(win.x + 5, win.y + 6, win.w, win.h, COL_SHADOW_SOFT);
            cv.fill_round_rect(win.x + 3, win.y + 4, win.w, win.h, COL_SHADOW_DEEP);
        } else {
            cv.fill_round_rect(win.x + 2, win.y + 2, win.w, win.h, COL_SHADOW_DEEP);
        }

        // Window body
        let body_bg = if win.kind == WindowKind::Terminal {
            COL_TERM_BG
        } else if win.focused {
            COL_WIN_BG_ACTIVE
        } else {
            COL_WIN_BG_INACTIVE
        };
        cv.fill_round_rect(win.x, win.y, win.w, win.h, body_bg);

        // Titlebar band
        let tb_bg = if win.focused { COL_TITLE_ACTIVE } else { COL_TITLE_INACTIVE };
        cv.fill_rect(win.x + 2, win.y + 1, win.w - 4, 1, tb_bg);
        cv.fill_rect(win.x + 1, win.y + 2, win.w - 2, TITLEBAR_H - 2, tb_bg);
        cv.fill_rect(win.x + 1, win.y + TITLEBAR_H, win.w - 2, 1, COL_BORDER_INACTIVE);

        // Strong active focus border (Windows System Blue) vs. muted inactive border
        let border = if win.focused { COL_ACCENT } else { COL_BORDER_INACTIVE };
        cv.stroke_round_rect(win.x, win.y, win.w, win.h, border);

        // Windows-style left app icon + proportional title (no ??? glyphs, no [L1] tags)
        let icon_col = if win.focused { COL_ACCENT } else { COL_DIM };
        let title_col = if win.focused { COL_INK } else { COL_MUTED };
        let title_wt = if win.focused { Weight::Bold } else { Weight::Regular };
        cv.draw_app_icon(win.x + 10, win.y + 7, win.kind, icon_col);
        cv.draw_ui(win.x + 30, win.y + 6, win.title, title_col, title_wt);

        // Windows-style right-aligned controls (minimize, maximize, close)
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

        // Unmirrored jgs crescent moon (monospaced inside Terminal)
        let moon: [(&str, u32); 7] = [
            ("      _.._      ", COL_MOON_HI),
            ("    .' .-'`     ", COL_MOON_HI),
            ("   /  /         ", COL_MOON_MID),
            ("   |  |         ", COL_MOON_MID),
            ("   \\  '.___.;   ", COL_PERWINKLE),
            ("    '._  _.'    ", COL_COBALT),
            ("       ``       ", COL_MAGENTA),
        ];
        for (i, (line, col)) in moon.iter().enumerate() {
            cv.draw_mono(x, y + (i as i32 + 1) * 17, line, *col);
        }

        let ix = x + 148;
        let (free, total) = mm::stats();
        let (live_drv, total_drv) = drivers::counts();
        let ms = time::uptime_ms();
        let freq_mhz_whole = time::freq_hz() / 1_000_000;
        let freq_mhz_tenth = (time::freq_hz() % 1_000_000) / 100_000;

        cv.draw_mono_clipped(ix, y, max_x, "lucid@gumball", COL_ACCENT);
        cv.draw_mono_clipped(ix, y + 17, max_x, "-------------", COL_DIM);

        let mut b = StackBuf::<48>::new();
        let _ = write!(b, "OS: Lucid 0.8.2 {}", arch::ARCH_NAME);
        cv.draw_mono_clipped(ix, y + 34, max_x, b.as_str(), COL_INK);
        cv.draw_mono_clipped(ix, y + 51, max_x, "Shell: gsh + Lucid Compositor", COL_INK);
        cv.draw_mono_clipped(ix, y + 68, max_x, "Formats: .lkx / .llib / .lbin", COL_INK);

        let mut u = StackBuf::<48>::new();
        let _ = write!(u, "Uptime: {}.{:03}s ({}.{} MHz)", ms / 1000, ms % 1000, freq_mhz_whole, freq_mhz_tenth);
        cv.draw_mono_clipped(ix, y + 85, max_x, u.as_str(), COL_INK);

        let mut d = StackBuf::<48>::new();
        let _ = write!(d, "Drivers: {} ({} live)", total_drv, live_drv);
        cv.draw_mono_clipped(ix, y + 102, max_x, d.as_str(), COL_INK);

        let mut m = StackBuf::<48>::new();
        let _ = write!(m, "Memory: {} / {} KiB", (total - free) * 4, total * 4);
        cv.draw_mono_clipped(ix, y + 119, max_x, m.as_str(), COL_INK);

        let swatches = [COL_COBALT, COL_PERWINKLE, COL_MOON_MID, COL_MOON_HI, COL_MAGENTA];
        for (i, &c) in swatches.iter().enumerate() {
            cv.fill_rect(ix + (i as i32) * 22, y + 142, 18, 10, c);
        }

        y += 174;
        cv.draw_mono_clipped(x, y, max_x, "gumball# ", COL_ACCENT);
        cv.draw_mono_clipped(x + 72, y, max_x, "ps", COL_INK);
        y += 18;
        cv.draw_mono_clipped(x, y, max_x, "PID   Port  Personality  Task", COL_MUTED);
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

    fn draw_meter(&self, cv: &mut Canvas, x: i32, y: i32, w: i32, used: usize, total: usize, col: u32) {
        cv.fill_round_rect(x, y, w, 7, COL_GROUND);
        let fill = if total > 0 {
            ((used as i32) * (w - 2) / (total as i32)).clamp(6, w - 2)
        } else {
            0
        };
        cv.fill_rect(x + 1, y + 1, fill, 5, col);
    }

    fn render_resources(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32, bar_w: i32) {
        let (free, total) = mm::stats();
        let used = total.saturating_sub(free);

        // Proportional UI label on left, right-aligned monospace numeric readout
        cv.draw_ui(x, y, "Memory (4 KB frames)", COL_INK, Weight::Regular);
        let mut v1 = StackBuf::<28>::new();
        let _ = write!(v1, "{} / {} KiB", used * 4, total * 4);
        let v1s = v1.as_str();
        cv.draw_mono(max_x - (v1s.len() as i32) * 8, y, v1s, COL_MUTED);
        y += 20;
        self.draw_meter(cv, x, y, bar_w, used, total, COL_ACCENT);
        y += 18;

        let ports = ipc::active_port_count();
        cv.draw_ui(x, y, "IPC Ports", COL_INK, Weight::Regular);
        let mut v2 = StackBuf::<28>::new();
        let _ = write!(v2, "{} / {} active", ports, ipc::MAX_PORTS);
        let v2s = v2.as_str();
        cv.draw_mono(max_x - (v2s.len() as i32) * 8, y, v2s, COL_MUTED);
        y += 20;
        self.draw_meter(cv, x, y, bar_w, ports, ipc::MAX_PORTS, COL_ACCENT);
        y += 18;

        let nodes = fs::node_count();
        cv.draw_ui(x, y, "VFS Mounts", COL_INK, Weight::Regular);
        let mut v3 = StackBuf::<28>::new();
        let _ = write!(v3, "{} / {} nodes", nodes, fs::MAX_NODES);
        let v3s = v3.as_str();
        cv.draw_mono(max_x - (v3s.len() as i32) * 8, y, v3s, COL_MUTED);
        y += 20;
        self.draw_meter(cv, x, y, bar_w, nodes, fs::MAX_NODES, COL_MUTED);
        y += 20;

        // Human-readable frequency (62.5 MHz instead of 62500000 Hz)
        let mhz_w = time::freq_hz() / 1_000_000;
        let mhz_t = (time::freq_hz() % 1_000_000) / 100_000;
        let mut s4 = StackBuf::<64>::new();
        let _ = write!(s4, "Timer: {}.{} MHz   Display: 1280x720 ramfb", mhz_w, mhz_t);
        cv.draw_ui_clipped(x, y, max_x, s4.as_str(), COL_MUTED, Weight::Regular);
    }

    fn render_devices(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32, max_y: i32) {
        let (live, total) = drivers::counts();
        let mut hdr = StackBuf::<64>::new();
        let _ = write!(hdr, "{} active hardware devices, {} standby drivers", live, total - live);
        cv.draw_ui_clipped(x, y, max_x, hdr.as_str(), COL_MUTED, Weight::Regular);
        y += 22;

        // Exact pixel-aligned column X offsets (header & data match pixel-for-pixel)
        let col_dev = x + 16;
        let col_cls = x + 178;
        let col_bus = x + 280;
        let col_base = x + 388;

        cv.draw_ui(col_dev, y, "Device", COL_DIM, Weight::Bold);
        cv.draw_ui(col_cls, y, "Class", COL_DIM, Weight::Bold);
        cv.draw_ui(col_bus, y, "Bus", COL_DIM, Weight::Bold);
        cv.draw_ui(col_base, y, "Base", COL_DIM, Weight::Bold);
        y += 18;
        cv.fill_rect(x, y, max_x - x, 1, COL_BORDER_INACTIVE);
        y += 8;

        for d in drivers::snapshot().iter() {
            if !d.active || d.state != DriverState::Live {
                continue;
            }
            if y + 18 > max_y {
                break;
            }
            // Generously padded status dot (6x6 at x+2, text starts at x+16 = 8 px gap)
            cv.fill_round_rect(x + 2, y + 5, 6, 6, COL_LIVE);

            let mut cls_s = StackBuf::<16>::new();
            let _ = write!(cls_s, "{:?}", d.class);
            let mut bus_s = StackBuf::<16>::new();
            let _ = write!(bus_s, "{:?}", d.bus);
            let mut base_s = StackBuf::<16>::new();
            let _ = write!(base_s, "{:#x}", d.base_addr);

            cv.draw_mono_clipped(col_dev, y, col_cls - 8, d.name, COL_INK);
            cv.draw_mono_clipped(col_cls, y, col_bus - 8, cls_s.as_str(), COL_MUTED);
            cv.draw_mono_clipped(col_bus, y, col_base - 8, bus_s.as_str(), COL_MUTED);
            cv.draw_mono_clipped(col_base, y, max_x, base_s.as_str(), COL_DIM);
            y += 20;
        }
    }

    fn render_modules(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32) {
        let col_fmt = x;
        let col_sym = x + 76;
        let col_mod = x + 156;
        let col_lay = x + 360;

        cv.draw_ui(col_fmt, y, "Format", COL_DIM, Weight::Bold);
        cv.draw_ui(col_sym, y, "Symbols", COL_DIM, Weight::Bold);
        cv.draw_ui(col_mod, y, "Module", COL_DIM, Weight::Bold);
        cv.draw_ui(col_lay, y, "Layer", COL_DIM, Weight::Bold);
        y += 18;
        cv.fill_rect(x, y, max_x - x, 1, COL_BORDER_INACTIVE);
        y += 8;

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
            cv.draw_mono(col_sym, y, syms.as_str(), COL_MUTED);
            cv.draw_mono_clipped(col_mod, y, col_lay - 8, m.name, COL_INK);
            cv.draw_ui_clipped(col_lay, y, max_x, layer, col, Weight::Regular);
            y += 20;
        }
        y += 10;
        cv.draw_ui_clipped(
            x,
            y,
            max_x,
            "Native binaries: .lbin (exec), .llib (shared), .lkx (kernel)",
            COL_MUTED,
            Weight::Regular,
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

        // 1. Matte neutral graphite desktop ground
        cv.fill_rect(0, 0, w, h, COL_GROUND);

        // 2. Render windows in ascending Z-order (active window elevated on top)
        for z_pass in 0..=8u8 {
            for win in self.windows.iter() {
                if win.active && win.z == z_pass {
                    self.draw_window(&mut cv, win);
                }
            }
        }

        // 3. Slim global top bar & Windows 11-style bottom taskbar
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

/// Launch the Windows-first hybrid desktop layout (breathing room + clear focus hierarchy).
pub fn launch_desktop() {
    let mut comp = Compositor::new();
    // Primary focused Terminal window (elevated Z=4, generous breathing room)
    comp.add_window(
        1, "Terminal", "gsh - lucid@gumball",
        16, 40, 694, 424, 4, true, WindowKind::Terminal,
    );
    // Kernel Modules cleanly tucked below Terminal
    comp.add_window(
        4, "Modules", "Kernel Modules (.lkx)",
        16, 476, 694, 190, 1, false, WindowKind::Modules,
    );
    // Right-side Windows Snap column: System Resources + Hardware Drivers
    comp.add_window(
        2, "Resources", "System Resources",
        724, 40, 540, 200, 2, false, WindowKind::Resources,
    );
    comp.add_window(
        3, "Devices", "Hardware Drivers",
        724, 252, 540, 414, 2, false, WindowKind::Devices,
    );
    comp.cursor_x = 716;
    comp.cursor_y = 246;
    comp.compose_and_present();
}
