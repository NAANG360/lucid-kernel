//! # Lucid Display Compositor (`gfx::compositor`)
//!
//! Compact, lightweight 1280x720 double-buffered software compositor blending:
//! - **macOS:** 24 px global menu bar, left window controls, centered titles, floating dock
//! - **Windows:** tight snapped tiling gutters, active taskbar focus bar, live resource bars
//! - **GNOME Shell:** top-left workspace pill, centered UTC clock, app-grid dock launcher
//!
//! Zero heap allocations (`no_std`), single static backbuffer blitted atomically
//! to `qemu-ramfb`. Follows `DESIGN.md` and `avoid-ai-design` principles.

use core::fmt::{self, Write};

use crate::arch;
use crate::drivers::{self, DriverState};
use crate::fs;
use crate::gfx::{self, font};
use crate::kernel::{ipc, task};
use crate::kmod::{self, ModuleFormat};
use crate::mm;
use crate::time;

const MAX_W: usize = 1280;
const MAX_H: usize = 720;
const BACKBUF_PIXELS: usize = MAX_W * MAX_H;
const MAX_WINDOWS: usize = 8;

// Neutral graphite OS palette (0x00RRGGBB)
const COL_GROUND: u32 = 0x001C_1E21;
const COL_BAR: u32 = 0x0015_1719;
const COL_SURFACE: u32 = 0x0022_252A;
const COL_TERM_BG: u32 = 0x0017_191C;
const COL_TITLE_ACTIVE: u32 = 0x002A_2E35;
const COL_TITLE_INACTIVE: u32 = 0x0020_2328;
const COL_BORDER: u32 = 0x0033_3842;
const COL_BORDER_FOCUS: u32 = 0x004B_5362;
const COL_HIGHLIGHT: u32 = 0x0038_3D47;
const COL_SHADOW: u32 = 0x0012_1416;
const COL_INK: u32 = 0x00E8_EAED;
const COL_MUTED: u32 = 0x009A_A0A8;
const COL_DIM: u32 = 0x0066_6C76;
const COL_ACCENT: u32 = 0x005B_9BF8;
const COL_OK: u32 = 0x0063_B375;
const COL_WARN: u32 = 0x00D4_9B42;

// Restrained macOS window control dots (focused vs. unfocused)
const DOT_CLOSE: u32 = 0x00D9_5C55;
const DOT_MIN: u32 = 0x00D8_A146;
const DOT_ZOOM: u32 = 0x005D_B06B;
const DOT_INACTIVE: u32 = 0x003C_414A;

// Moon accent palette (terminal neofetch only)
const COL_MOON_HI: u32 = 0x00F2_DCFA;
const COL_MOON_MID: u32 = 0x00D6_AEF5;
const COL_PERWINKLE: u32 = 0x008C_7BF2;
const COL_COBALT: u32 = 0x005C_72E0;
const COL_MAGENTA: u32 = 0x00EC_56B4;

const TOPBAR_H: i32 = 24;
const TITLEBAR_H: i32 = 24;
const DOCK_H: i32 = 30;
const DOCK_Y: i32 = (MAX_H as i32) - DOCK_H - 6;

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
    pub snap_tag: &'static str,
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
            snap_tag: "",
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

    /// Lightweight 2 px chamfered rounded rectangle (sharp at 1280x720, zero float math).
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
        // 45-degree corner pixels
        self.put_px(x + 1, y + 1, col);
        self.put_px(x + w - 2, y + 1, col);
        self.put_px(x + 1, y + h - 2, col);
        self.put_px(x + w - 2, y + h - 2, col);
    }

    /// Crisp 8x8 circular dot for macOS window controls.
    fn fill_dot8(&mut self, x: i32, y: i32, col: u32) {
        self.fill_rect(x + 2, y, 4, 1, col);
        self.fill_rect(x + 1, y + 1, 6, 1, col);
        self.fill_rect(x, y + 2, 8, 4, col);
        self.fill_rect(x + 1, y + 6, 6, 1, col);
        self.fill_rect(x + 2, y + 7, 4, 1, col);
    }

    fn draw_char(&mut self, x: i32, y: i32, ch: u8, fg: u32) {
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

    fn draw_text(&mut self, mut x: i32, y: i32, s: &str, fg: u32) {
        for b in s.bytes() {
            self.draw_char(x, y, b, fg);
            x += 8;
        }
    }

    fn draw_text_clipped(&mut self, mut x: i32, y: i32, max_x: i32, s: &str, fg: u32) {
        for b in s.bytes() {
            if x + 8 > max_x {
                break;
            }
            self.draw_char(x, y, b, fg);
            x += 8;
        }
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
                    b'2' => self.put_px(cx + dx as i32, cy + dy as i32, COL_SHADOW),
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
        snap_tag: &'static str,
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
                    snap_tag,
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

    /// 24 px hybrid Top Bar: GNOME workspace pill + macOS global menu + GNOME clock + compact tray.
    fn draw_topbar(&self, cv: &mut Canvas) {
        cv.fill_rect(0, 0, cv.w, TOPBAR_H - 1, COL_BAR);
        cv.fill_rect(0, TOPBAR_H - 1, cv.w, 1, COL_BORDER);

        // GNOME Shell workspace indicator pill (active workspace 1, inactive dot 2)
        cv.fill_round_rect(10, 9, 18, 6, COL_INK);
        cv.fill_rect(33, 10, 4, 4, COL_DIM);

        // macOS Global Menu Bar: focused app + real menu items
        let app = self.focused_app_name();
        cv.draw_text(48, 4, app, COL_INK);
        let menu_x = 48 + (app.len() as i32) * 8 + 16;
        cv.draw_text(menu_x, 4, "File   Edit   View   Window   Help", COL_MUTED);

        // GNOME Shell centered UTC date & clock from live PL031 RTC
        let unix = drivers::irq::rtc_unix_secs();
        let (_y, m, d, hh, mm, _ss) = drivers::irq::unix_to_utc(unix);
        let mon = MONTHS.get((m.saturating_sub(1)) as usize).copied().unwrap_or("Dec");
        let mut clk = StackBuf::<24>::new();
        let _ = write!(clk, "{} {:02}  {:02}:{:02} UTC", mon, d, hh, mm);
        let cs = clk.as_str();
        cv.draw_text((cv.w - (cs.len() as i32) * 8) / 2, 4, cs, COL_INK);

        // Windows / macOS compact system tray on the right
        let (free, total) = mm::stats();
        let used_kib = (total - free) * 4;
        let (live_drv, _total_drv) = drivers::counts();
        let mut tray = StackBuf::<48>::new();
        let _ = write!(tray, "{} drv   {} KiB   {}   tty0", live_drv, used_kib, arch::ARCH_NAME);
        let ts = tray.as_str();
        cv.draw_text(cv.w - (ts.len() as i32) * 8 - 12, 4, ts, COL_MUTED);
    }

    /// 30 px floating macOS + Windows + GNOME dock/taskbar hybrid.
    fn draw_dock(&self, cv: &mut Canvas) {
        // Compute tight centered width dynamically
        let mut content_w = 34; // GNOME app-grid button + gap
        for w in self.windows.iter() {
            if w.active {
                content_w += (w.app_name.len() as i32) * 8 + 20 + 6;
            }
        }
        content_w += 10 + 76 + 6 + 52 + 8; // separator + Recovery + TTY0

        let dock_x = (cv.w - content_w) / 2;
        cv.fill_round_rect(dock_x + 1, DOCK_Y + 2, content_w, DOCK_H, COL_SHADOW);
        cv.fill_round_rect(dock_x, DOCK_Y, content_w, DOCK_H, COL_BAR);
        cv.stroke_round_rect(dock_x, DOCK_Y, content_w, DOCK_H, COL_BORDER);
        cv.fill_rect(dock_x + 2, DOCK_Y + 1, content_w - 4, 1, COL_HIGHLIGHT);

        let mut x = dock_x + 8;

        // GNOME 3x3 app grid launcher button
        let gx = x + 6;
        let gy = DOCK_Y + 9;
        for r in 0..3i32 {
            for c in 0..3i32 {
                cv.fill_rect(gx + c * 4, gy + r * 4, 2, 2, COL_MUTED);
            }
        }
        x += 28;

        // Running window items (Windows active bottom bar + macOS background dot)
        for w in self.windows.iter() {
            if !w.active {
                continue;
            }
            let iw = (w.app_name.len() as i32) * 8 + 20;
            if w.focused {
                cv.fill_round_rect(x, DOCK_Y + 4, iw, DOCK_H - 8, COL_TITLE_ACTIVE);
            }
            cv.draw_text(x + 10, DOCK_Y + 7, w.app_name, if w.focused { COL_INK } else { COL_MUTED });

            if w.focused {
                // Windows 11-style crisp active indicator bar
                cv.fill_rect(x + iw / 2 - 8, DOCK_Y + DOCK_H - 3, 16, 2, COL_ACCENT);
            } else {
                // macOS-style subtle open-app dot
                cv.fill_rect(x + iw / 2 - 1, DOCK_Y + DOCK_H - 3, 3, 2, COL_DIM);
            }
            x += iw + 6;
        }

        // Divider before system utilities
        cv.fill_rect(x + 1, DOCK_Y + 6, 1, DOCK_H - 12, COL_BORDER);
        x += 9;

        // Pinned quick-mode items
        cv.draw_text(x + 6, DOCK_Y + 7, "Recovery", COL_WARN);
        x += 76 + 6;
        cv.draw_text(x + 6, DOCK_Y + 7, "TTY0", COL_MUTED);
    }

    fn draw_window(&self, cv: &mut Canvas, win: &Window) {
        // Subtle 2 px workstation shadow
        cv.fill_round_rect(win.x + 2, win.y + 2, win.w, win.h, COL_SHADOW);

        // Window body
        let body_bg = if win.kind == WindowKind::Terminal { COL_TERM_BG } else { COL_SURFACE };
        cv.fill_round_rect(win.x, win.y, win.w, win.h, body_bg);

        // Titlebar band
        let tb_bg = if win.focused { COL_TITLE_ACTIVE } else { COL_TITLE_INACTIVE };
        cv.fill_rect(win.x + 2, win.y + 1, win.w - 4, 1, tb_bg);
        cv.fill_rect(win.x + 1, win.y + 2, win.w - 2, TITLEBAR_H - 2, tb_bg);
        cv.fill_rect(win.x + 1, win.y + TITLEBAR_H, win.w - 2, 1, COL_BORDER);

        // Outer crisp 1 px border + subtle top-edge highlight
        let border = if win.focused { COL_BORDER_FOCUS } else { COL_BORDER };
        cv.stroke_round_rect(win.x, win.y, win.w, win.h, border);
        if win.focused {
            cv.fill_rect(win.x + 2, win.y + 1, win.w - 4, 1, COL_HIGHLIGHT);
        }

        // macOS left-aligned 8x8 window controls (saturated only on focused window)
        let dy = win.y + 8;
        cv.fill_dot8(win.x + 10, dy, if win.focused { DOT_CLOSE } else { DOT_INACTIVE });
        cv.fill_dot8(win.x + 24, dy, if win.focused { DOT_MIN } else { DOT_INACTIVE });
        cv.fill_dot8(win.x + 38, dy, if win.focused { DOT_ZOOM } else { DOT_INACTIVE });

        // Centered macOS / GNOME window title
        let tx = win.x + (win.w - (win.title.len() as i32) * 8) / 2;
        cv.draw_text(tx, win.y + 4, win.title, if win.focused { COL_INK } else { COL_MUTED });

        // Right-aligned Windows snap slot indicator
        let sx = win.x + win.w - (win.snap_tag.len() as i32) * 8 - 10;
        cv.draw_text(sx, win.y + 4, win.snap_tag, COL_DIM);

        let bx = win.x + 12;
        let by = win.y + TITLEBAR_H + 10;
        let max_x = win.x + win.w - 12;
        let max_y = win.y + win.h - 10;

        match win.kind {
            WindowKind::Terminal => self.render_terminal(cv, bx, by, max_x),
            WindowKind::Resources => self.render_resources(cv, bx, by, max_x, win.w - 24),
            WindowKind::Devices => self.render_devices(cv, bx, by, max_x, max_y),
            WindowKind::Modules => self.render_modules(cv, bx, by, max_x),
        }
    }

    fn render_terminal(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32) {
        cv.draw_text_clipped(x, y, max_x, "gumball# neofetch", COL_INK);
        y += 20;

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
            cv.draw_text(x, y + (i as i32 + 1) * 17, line, *col);
        }

        let ix = x + 148;
        let (free, total) = mm::stats();
        let (live_drv, total_drv) = drivers::counts();
        let ms = time::uptime_ms();

        cv.draw_text_clipped(ix, y, max_x, "lucid@gumball", COL_MAGENTA);
        cv.draw_text_clipped(ix, y + 17, max_x, "-------------", COL_COBALT);

        let mut b = StackBuf::<48>::new();
        let _ = write!(b, "OS: Lucid 0.8.1 {}", arch::ARCH_NAME);
        cv.draw_text_clipped(ix, y + 34, max_x, b.as_str(), COL_INK);
        cv.draw_text_clipped(ix, y + 51, max_x, "Shell: gsh + Lucid Compositor", COL_INK);
        cv.draw_text_clipped(ix, y + 68, max_x, "Formats: .lkx / .llib / .lbin", COL_INK);

        let mut u = StackBuf::<48>::new();
        let _ = write!(u, "Uptime: {}.{:03}s ({} Hz)", ms / 1000, ms % 1000, time::freq_hz());
        cv.draw_text_clipped(ix, y + 85, max_x, u.as_str(), COL_INK);

        let mut d = StackBuf::<48>::new();
        let _ = write!(d, "Drivers: {} ({} live)", total_drv, live_drv);
        cv.draw_text_clipped(ix, y + 102, max_x, d.as_str(), COL_INK);

        let mut m = StackBuf::<48>::new();
        let _ = write!(m, "Memory: {} / {} KiB", (total - free) * 4, total * 4);
        cv.draw_text_clipped(ix, y + 119, max_x, m.as_str(), COL_INK);

        let swatches = [COL_COBALT, COL_PERWINKLE, COL_MOON_MID, COL_MOON_HI, COL_MAGENTA];
        for (i, &c) in swatches.iter().enumerate() {
            cv.fill_rect(ix + (i as i32) * 22, y + 142, 18, 10, c);
        }

        y += 174;
        cv.draw_text_clipped(x, y, max_x, "gumball# ps", COL_INK);
        y += 18;
        cv.draw_text_clipped(x, y, max_x, "PID   Port  Personality  Task", COL_MUTED);
        y += 17;
        for t in task::snapshot_tasks().iter() {
            if t.state != task::TaskState::Unused {
                let mut row = StackBuf::<64>::new();
                let _ = write!(row, "{:<5} {:<5} {:<12?} {}", t.pid, t.task_port, t.personality, t.name);
                cv.draw_text_clipped(x, y, max_x, row.as_str(), COL_INK);
                y += 17;
            }
        }

        y += 8;
        cv.draw_text_clipped(x, y, max_x, "gumball# ", COL_INK);
        cv.fill_rect(x + 72, y + 13, 8, 2, COL_INK);
    }

    fn draw_meter(&self, cv: &mut Canvas, x: i32, y: i32, w: i32, used: usize, total: usize, col: u32) {
        cv.fill_rect(x, y, w, 8, COL_BAR);
        cv.fill_rect(x, y, w, 1, COL_BORDER);
        cv.fill_rect(x, y + 7, w, 1, COL_BORDER);
        let fill = if total > 0 {
            ((used as i32) * (w - 2) / (total as i32)).clamp(4, w - 2)
        } else {
            0
        };
        cv.fill_rect(x + 1, y + 1, fill, 6, col);
    }

    fn render_resources(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32, bar_w: i32) {
        let (free, total) = mm::stats();
        let used = total.saturating_sub(free);
        let mut s1 = StackBuf::<56>::new();
        let _ = write!(s1, "Memory (4 KB frames)      {} / {} KiB", used * 4, total * 4);
        cv.draw_text_clipped(x, y, max_x, s1.as_str(), COL_INK);
        y += 18;
        self.draw_meter(cv, x, y, bar_w, used, total, COL_ACCENT);
        y += 18;

        let ports = ipc::active_port_count();
        let mut s2 = StackBuf::<56>::new();
        let _ = write!(s2, "IPC Ports                 {} / {} active", ports, ipc::MAX_PORTS);
        cv.draw_text_clipped(x, y, max_x, s2.as_str(), COL_INK);
        y += 18;
        self.draw_meter(cv, x, y, bar_w, ports, ipc::MAX_PORTS, COL_OK);
        y += 18;

        let nodes = fs::node_count();
        let mut s3 = StackBuf::<56>::new();
        let _ = write!(s3, "VFS Mounts                {} / {} nodes", nodes, fs::MAX_NODES);
        cv.draw_text_clipped(x, y, max_x, s3.as_str(), COL_INK);
        y += 18;
        self.draw_meter(cv, x, y, bar_w, nodes, fs::MAX_NODES, COL_MUTED);
        y += 20;

        let mut s4 = StackBuf::<56>::new();
        let _ = write!(s4, "Clock: {} Hz   Display: 1280x720 ramfb", time::freq_hz());
        cv.draw_text_clipped(x, y, max_x, s4.as_str(), COL_MUTED);
    }

    fn render_devices(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32, max_y: i32) {
        let (live, total) = drivers::counts();
        let mut hdr = StackBuf::<64>::new();
        let _ = write!(hdr, "Live devices ({} active, {} standby)", live, total - live);
        cv.draw_text_clipped(x, y, max_x, hdr.as_str(), COL_MUTED);
        y += 20;

        cv.draw_text_clipped(x, y, max_x, "Device             Class       Bus         Base", COL_DIM);
        y += 18;

        for d in drivers::snapshot().iter() {
            if !d.active || d.state != DriverState::Live {
                continue;
            }
            if y + 17 > max_y {
                break;
            }
            let mut row = StackBuf::<64>::new();
            let _ = write!(row, "{:<18} {:<11?} {:<11?} {:#x}", d.name, d.class, d.bus, d.base_addr);
            cv.draw_text_clipped(x, y, max_x, row.as_str(), COL_INK);
            cv.fill_rect(x - 6, y + 5, 3, 6, COL_OK);
            y += 18;
        }
    }

    fn render_modules(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32) {
        cv.draw_text_clipped(x, y, max_x, "Format   Symbols   Module                 Layer", COL_MUTED);
        y += 20;
        for m in kmod::snapshot_modules().iter() {
            if !m.active {
                continue;
            }
            let (fmt, layer, col) = match m.format {
                ModuleFormat::LucidLkx => (".lkx ", "Native Lucid KPI", COL_ACCENT),
                ModuleFormat::LinuxKo => (".ko  ", "Linux compat shim", COL_INK),
                ModuleFormat::DarwinKext => (".kext", "Darwin compat shim", COL_INK),
            };
            let mut row = StackBuf::<68>::new();
            let _ = write!(row, "{}    {:<9} {:<22} {}", fmt, m.bound_syms, m.name, layer);
            cv.draw_text_clipped(x, y, max_x, row.as_str(), col);
            y += 18;
        }
        y += 10;
        cv.draw_text_clipped(
            x,
            y,
            max_x,
            "Native binaries: .lbin (exec)   .llib (shared)   .lkx (kernel)",
            COL_MUTED,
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

        // 2. Render snapped windows in ascending Z-order
        for z_pass in 0..=8u8 {
            for win in self.windows.iter() {
                if win.active && win.z == z_pass {
                    self.draw_window(&mut cv, win);
                }
            }
        }

        // 3. Top menu bar & compact floating dock
        self.draw_topbar(&mut cv);
        self.draw_dock(&mut cv);

        // 4. Crisp arrow pointer
        cv.draw_cursor(self.cursor_x, self.cursor_y);

        // 5. Tear-free atomic blit to live linear framebuffer
        unsafe {
            gfx::blit_buffer(&COMPOSITOR_FB.pixels, MAX_W as u32);
        }
    }
}

/// Launch the compact macOS/Windows/GNOME hybrid desktop layout (8 px snapped gutters).
pub fn launch_desktop() {
    let mut comp = Compositor::new();
    // Left column (724 px): Terminal (top) + Modules (bottom)
    comp.add_window(
        1, "Terminal", "gsh — lucid@gumball", "[L1]",
        8, 32, 724, 434, 3, true, WindowKind::Terminal,
    );
    comp.add_window(
        4, "Modules", "Kernel Modules (.lkx)", "[L2]",
        8, 474, 724, 202, 1, false, WindowKind::Modules,
    );
    // Right column (532 px): Resources (top) + Devices (bottom)
    comp.add_window(
        2, "Resources", "System Resources", "[R1]",
        740, 32, 532, 198, 2, false, WindowKind::Resources,
    );
    comp.add_window(
        3, "Devices", "Hardware Drivers", "[R2]",
        740, 238, 532, 438, 2, false, WindowKind::Devices,
    );
    comp.cursor_x = 736;
    comp.cursor_y = 234;
    comp.compose_and_present();
}
