//! # Lucid Display Compositor (`gfx::compositor`)
//!
//! Double-buffered 1280x720 software compositor and stacking window manager
//! adhering strictly to `DESIGN.md`:
//! - Neutral workstation charcoal backdrop (`#141517`) and surface chrome (`#1B1D20`)
//! - 1 px structural hairlines (`#2B2E33`) and semantic focus/status accents
//! - Zero decorative gradients, zero neon glows, zero fake traffic-light dots
//! - Tear-free offscreen backbuffer blitted atomically to the active framebuffer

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

// DESIGN.md Workstation Charcoal palette (0x00RRGGBB)
const COL_GROUND: u32 = 0x0014_1517;
const COL_SURFACE: u32 = 0x001B_1D20;
const COL_PANEL: u32 = 0x0018_1A1D;
const COL_TITLE_INACTIVE: u32 = 0x001E_2024;
const COL_TITLE_ACTIVE: u32 = 0x0023_272E;
const COL_HAIRLINE: u32 = 0x002B_2E33;
const COL_SHADOW: u32 = 0x000B_0C0E;
const COL_INK: u32 = 0x00E6_E6E2;
const COL_MUTED: u32 = 0x008B_9098;
const COL_PASS: u32 = 0x0068_B97A;
const COL_FOCUS: u32 = 0x006A_A1D6;
const COL_WARN: u32 = 0x00D8_A24A;

// Moon accent palette for terminal neofetch preview
const COL_MOON_HI: u32 = 0x00F2_DCFA;
const COL_MOON_MID: u32 = 0x00D6_AEF5;
const COL_PERWINKLE: u32 = 0x008C_7BF2;
const COL_COBALT: u32 = 0x005C_72E0;
const COL_MAGENTA: u32 = 0x00EC_56B4;

const TOPBAR_H: i32 = 30;
const DOCK_H: i32 = 34;
const TITLEBAR_H: i32 = 28;

#[repr(C, align(4096))]
struct Backbuffer {
    pixels: [u32; BACKBUF_PIXELS],
}

static mut COMPOSITOR_FB: Backbuffer = Backbuffer {
    pixels: [0; BACKBUF_PIXELS],
};

/// Built-in surface content types managed by the compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Terminal,
    SystemMonitor,
    Drivers,
    Modules,
}

/// Stacking window descriptor.
#[derive(Debug, Clone, Copy)]
pub struct Window {
    pub active: bool,
    pub id: u32,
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

/// Zero-allocation stack string formatter for `no_std` UI labels.
struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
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

/// Offscreen canvas backed by [`COMPOSITOR_FB`].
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
                let row_off = (row as usize) * MAX_W;
                for col_x in x0..x1 {
                    COMPOSITOR_FB.pixels[row_off + col_x as usize] = col;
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
        // Crisp 12x16 arrow cursor (1 = white fill, 2 = dark outline)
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

/// Core stacking compositor state.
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

    pub fn add_window(
        &mut self,
        id: u32,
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

    fn draw_topbar(&self, cv: &mut Canvas) {
        cv.fill_rect(0, 0, cv.w, TOPBAR_H - 1, COL_SURFACE);
        cv.fill_rect(0, TOPBAR_H - 1, cv.w, 1, COL_HAIRLINE);

        cv.draw_text(14, 7, "Lucid 0.8.0", COL_INK);
        cv.draw_text(118, 7, "Gumball Compositor", COL_MUTED);

        // Live UTC clock from PL031 RTC
        let unix = drivers::irq::rtc_unix_secs();
        let (y, m, d, hh, mm, ss) = drivers::irq::unix_to_utc(unix);
        let mut clk = StackBuf::<32>::new();
        let _ = write!(clk, "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", y, m, d, hh, mm, ss);
        let clk_s = clk.as_str();
        let cx = (cv.w - (clk_s.len() as i32) * 8) / 2;
        cv.draw_text(cx, 7, clk_s, COL_INK);

        // Right-aligned live memory & display stats
        let (free, total) = mm::stats();
        let used_kib = (total - free) * 4;
        let total_kib = total * 4;
        let mut right = StackBuf::<40>::new();
        let _ = write!(right, "PMM {}/{} KiB   {}x{}", used_kib, total_kib, cv.w, cv.h);
        let rs = right.as_str();
        cv.draw_text(cv.w - (rs.len() as i32) * 8 - 14, 7, rs, COL_MUTED);
    }

    fn draw_dock(&self, cv: &mut Canvas) {
        let y = cv.h - DOCK_H;
        cv.fill_rect(0, y, cv.w, 1, COL_HAIRLINE);
        cv.fill_rect(0, y + 1, cv.w, DOCK_H - 1, COL_SURFACE);

        let mut x = 14;
        for w in self.windows.iter() {
            if !w.active {
                continue;
            }
            let tab_w = (w.title.len() as i32) * 8 + 24;
            let bg = if w.focused { COL_TITLE_ACTIVE } else { COL_PANEL };
            let border = if w.focused { COL_FOCUS } else { COL_HAIRLINE };
            cv.fill_rect(x, y + 5, tab_w, DOCK_H - 10, bg);
            cv.stroke_rect(x, y + 5, tab_w, DOCK_H - 10, border);
            cv.draw_text(x + 12, y + 9, w.title, if w.focused { COL_INK } else { COL_MUTED });
            x += tab_w + 8;
        }

        let (live, total) = drivers::counts();
        let mut st = StackBuf::<36>::new();
        let _ = write!(st, "drivers: {}/{} live", live, total);
        let ss = st.as_str();
        cv.draw_text(cv.w - (ss.len() as i32) * 8 - 14, y + 9, ss, COL_PASS);
    }

    fn draw_window(&self, cv: &mut Canvas, win: &Window) {
        // Flat workstation shadow
        cv.fill_rect(win.x + 4, win.y + 4, win.w, win.h, COL_SHADOW);

        // Window body & border
        cv.fill_rect(win.x, win.y, win.w, win.h, COL_PANEL);
        let border = if win.focused { COL_FOCUS } else { COL_HAIRLINE };
        cv.stroke_rect(win.x, win.y, win.w, win.h, border);

        // Titlebar
        let tb_bg = if win.focused { COL_TITLE_ACTIVE } else { COL_TITLE_INACTIVE };
        cv.fill_rect(win.x + 1, win.y + 1, win.w - 2, TITLEBAR_H - 1, tb_bg);
        cv.fill_rect(win.x + 1, win.y + TITLEBAR_H, win.w - 2, 1, COL_HAIRLINE);

        cv.draw_text(
            win.x + 12,
            win.y + 6,
            win.title,
            if win.focused { COL_INK } else { COL_MUTED },
        );
        // Minimal monochrome window controls (no fake traffic lights)
        cv.draw_text(win.x + win.w - 46, win.y + 6, "_  x", COL_MUTED);

        let body_x = win.x + 14;
        let body_y = win.y + TITLEBAR_H + 12;
        let max_x = win.x + win.w - 14;

        match win.kind {
            WindowKind::Terminal => self.render_terminal_body(cv, body_x, body_y, max_x),
            WindowKind::SystemMonitor => self.render_sysmon_body(cv, body_x, body_y, max_x, win.w - 28),
            WindowKind::Drivers => self.render_drivers_body(cv, body_x, body_y, max_x, win.y + win.h - 14),
            WindowKind::Modules => self.render_modules_body(cv, body_x, body_y, max_x),
        }
    }

    fn render_terminal_body(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32) {
        cv.draw_text_clipped(x, y, max_x, "gumball# neofetch", COL_WARN);
        y += 22;

        // Unmirrored jgs crescent moon + live system info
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
            cv.draw_text(x, y + (i as i32 + 1) * 18, line, *col);
        }

        let ix = x + 152;
        let (free, total) = mm::stats();
        let (live_drv, total_drv) = drivers::counts();
        let ms = time::uptime_ms();

        cv.draw_text_clipped(ix, y, max_x, "lucid@gumball", COL_MAGENTA);
        cv.draw_text_clipped(ix, y + 18, max_x, "-------------", COL_COBALT);

        let mut b = StackBuf::<48>::new();
        let _ = write!(b, "OS: Lucid 0.8.0 {}", arch::ARCH_NAME);
        cv.draw_text_clipped(ix, y + 36, max_x, b.as_str(), COL_INK);

        cv.draw_text_clipped(ix, y + 54, max_x, "Init: Gumball PID 1", COL_INK);
        cv.draw_text_clipped(ix, y + 72, max_x, "Formats: .lkx / .llib / .lbin", COL_INK);

        let mut u = StackBuf::<48>::new();
        let _ = write!(u, "Uptime: {}.{:03}s", ms / 1000, ms % 1000);
        cv.draw_text_clipped(ix, y + 90, max_x, u.as_str(), COL_INK);

        let mut d = StackBuf::<48>::new();
        let _ = write!(d, "Drivers: {} ({} live)", total_drv, live_drv);
        cv.draw_text_clipped(ix, y + 108, max_x, d.as_str(), COL_INK);

        let mut m = StackBuf::<48>::new();
        let _ = write!(m, "Memory: {} / {} KiB", (total - free) * 4, total * 4);
        cv.draw_text_clipped(ix, y + 126, max_x, m.as_str(), COL_INK);

        // Swatch blocks
        let swatches = [COL_COBALT, COL_PERWINKLE, COL_MOON_MID, COL_MOON_HI, COL_MAGENTA];
        for (i, &c) in swatches.iter().enumerate() {
            cv.fill_rect(ix + (i as i32) * 24, y + 150, 20, 12, c);
        }

        y += 184;
        cv.draw_text_clipped(x, y, max_x, "gumball# ps", COL_WARN);
        y += 20;
        cv.draw_text_clipped(x, y, max_x, "PID  PORT  PERSONALITY  NAME", COL_MUTED);
        y += 18;
        for t in task::snapshot_tasks().iter() {
            if t.state != task::TaskState::Unused {
                let mut row = StackBuf::<64>::new();
                let _ = write!(row, "{:<4} {:<5} {:<12?} {}", t.pid, t.task_port, t.personality, t.name);
                cv.draw_text_clipped(x, y, max_x, row.as_str(), COL_INK);
                y += 18;
            }
        }
        y += 6;
        cv.draw_text_clipped(x, y, max_x, "gumball# _", COL_INK);
    }

    fn render_sysmon_body(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32, bar_w: i32) {
        let (free, total) = mm::stats();
        let used = total.saturating_sub(free);

        let mut m = StackBuf::<48>::new();
        let _ = write!(m, "PMM 4KB Pool: {} / {} KiB", used * 4, total * 4);
        cv.draw_text_clipped(x, y, max_x, m.as_str(), COL_INK);
        y += 22;

        // Clean flat usage bar
        cv.fill_rect(x, y, bar_w, 12, COL_GROUND);
        cv.stroke_rect(x, y, bar_w, 12, COL_HAIRLINE);
        let fill_w = if total > 0 {
            ((used as i32) * (bar_w - 2) / (total as i32)).max(6)
        } else {
            0
        };
        cv.fill_rect(x + 1, y + 1, fill_w, 10, COL_FOCUS);
        y += 26;

        let mut ipc_s = StackBuf::<48>::new();
        let _ = write!(ipc_s, "IPC Ports : {} / {} active", ipc::active_port_count(), ipc::MAX_PORTS);
        cv.draw_text_clipped(x, y, max_x, ipc_s.as_str(), COL_INK);
        y += 20;

        let mut vfs_s = StackBuf::<48>::new();
        let _ = write!(vfs_s, "VFS Nodes : {} mounted", fs::node_count());
        cv.draw_text_clipped(x, y, max_x, vfs_s.as_str(), COL_INK);
        y += 20;

        let mut clk_s = StackBuf::<48>::new();
        let _ = write!(clk_s, "Timer Freq: {} Hz", time::freq_hz());
        cv.draw_text_clipped(x, y, max_x, clk_s.as_str(), COL_MUTED);
    }

    fn render_drivers_body(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32, max_y: i32) {
        cv.draw_text_clipped(x, y, max_x, "LIVE HARDWARE DRIVERS", COL_MUTED);
        y += 20;
        let list = drivers::snapshot();
        for d in list.iter() {
            if !d.active || d.state != DriverState::Live {
                continue;
            }
            if y + 18 > max_y {
                break;
            }
            let mut row = StackBuf::<64>::new();
            let _ = write!(row, "[LIVE] {:<15} {:<10?}", d.name, d.class);
            cv.draw_text_clipped(x, y, max_x, row.as_str(), COL_PASS);
            y += 18;
        }
    }

    fn render_modules_body(&self, cv: &mut Canvas, x: i32, mut y: i32, max_x: i32) {
        cv.draw_text_clipped(x, y, max_x, "FORMAT  SYMS  MODULE", COL_MUTED);
        y += 20;
        for m in kmod::snapshot_modules().iter() {
            if !m.active {
                continue;
            }
            let fmt = match m.format {
                ModuleFormat::LucidLkx => ".lkx ",
                ModuleFormat::LinuxKo => ".ko  ",
                ModuleFormat::DarwinKext => ".kext",
            };
            let mut row = StackBuf::<48>::new();
            let _ = write!(row, "{}   {:<5} {}", fmt, m.bound_syms, m.name);
            let col = if m.format == ModuleFormat::LucidLkx { COL_FOCUS } else { COL_INK };
            cv.draw_text_clipped(x, y, max_x, row.as_str(), col);
            y += 18;
        }
    }

    /// Render the full scene into the offscreen backbuffer and present to `ramfb`.
    pub fn compose_and_present(&self) {
        let Some(fb) = gfx::info() else { return };
        if fb.base_addr == 0 {
            return;
        }
        let w = (fb.width as i32).min(MAX_W as i32);
        let h = (fb.height as i32).min(MAX_H as i32);
        let mut cv = Canvas { w, h };

        // 1. Neutral workstation backdrop
        cv.fill_rect(0, 0, w, h, COL_GROUND);

        // 2. Render active windows in ascending Z-order
        for z_pass in 0..=8u8 {
            for win in self.windows.iter() {
                if win.active && win.z == z_pass {
                    self.draw_window(&mut cv, win);
                }
            }
        }

        // 3. Top status bar & bottom window switcher
        self.draw_topbar(&mut cv);
        self.draw_dock(&mut cv);

        // 4. Hardware pointer cursor
        cv.draw_cursor(self.cursor_x, self.cursor_y);

        // 5. Atomic blit to live linear framebuffer
        unsafe {
            gfx::blit_buffer(&COMPOSITOR_FB.pixels, MAX_W as u32);
        }
    }
}

/// Launch the default Lucid Workstation desktop layout on the active framebuffer.
pub fn launch_desktop() {
    let mut comp = Compositor::new();
    comp.add_window(1, "Gumball Terminal", 28, 52, 660, 420, 3, true, WindowKind::Terminal);
    comp.add_window(2, "System Monitor", 712, 52, 540, 178, 1, false, WindowKind::SystemMonitor);
    comp.add_window(3, "Hardware Drivers", 712, 248, 540, 260, 2, false, WindowKind::Drivers);
    comp.add_window(4, "Kernel Modules (.lkx)", 28, 492, 660, 170, 1, false, WindowKind::Modules);
    comp.cursor_x = 694;
    comp.cursor_y = 266;
    comp.compose_and_present();
}
