//! # Gumball Shell (`gsh`)
//!
//! Interactive console shell running over PL011 (AArch64) / COM1 (x86_64) and
//! mirrored onto the 1280x720 truecolor framebuffer.

use crate::arch::{self, EarlyConsole};
use crate::drivers::{self, DriverState};
use crate::fs::{self, NodeKind};
use crate::gfx;
use crate::input::{self, InputEventKind};
use crate::kernel::{ipc, task};
use crate::kmod::{self, ModuleFormat};
use crate::mm;
use crate::time;
use crate::LUCID_CREATOR_MAGIC;

/// Maximum input line length (bytes) accepted by the line editor.
const MAX_CMD_LEN: usize = 128;

// Crescent-moon fetch palette (sampled from user's Lucid moon artwork)
const C_RESET: &str = "\x1b[0m";
const C_MOON_HI: &str = "\x1b[38;2;242;220;250m";  // #F2DCFA pale lilac-white highlight
const C_MOON_MID: &str = "\x1b[38;2;214;174;245m"; // #D6AEF5 soft lavender crescent body
const C_PERWINKLE: &str = "\x1b[38;2;140;123;242m";// #8C7BF2 periwinkle violet
const C_MAGENTA: &str = "\x1b[38;2;236;86;180m";   // #EC56B4 vivid magenta-pink
const C_COBALT: &str = "\x1b[38;2;92;114;224m";    // #5C72E0 cobalt blue
const C_LABEL: &str = "\x1b[38;2;186;156;246m";    // #BA9CF6 soft lavender key labels
const C_VALUE: &str = "\x1b[38;2;230;230;226m";    // #E6E6E2 crisp warm white

/// Enter the interactive `gsh` read-eval-print loop. Never returns.
pub fn run() -> ! {
    crate::kprintln!("\nGumball Shell (gsh) 0.7.0 — type 'help' for commands.");
    let mut buf = [0u8; MAX_CMD_LEN];

    loop {
        crate::kprint!("gumball# ");
        let len = read_line(&mut buf);
        if let Ok(line) = core::str::from_utf8(&buf[..len]) {
            let cmd = line.trim();
            if !cmd.is_empty() && !exec_cmd(cmd) {
                crate::kprintln!("[gsh] Halting Lucid Kernel cleanly.");
                arch::halt_forever();
            }
        }
    }
}

/// Read a single line from the active serial console with echo and backspace support.
fn read_line(buf: &mut [u8; MAX_CMD_LEN]) -> usize {
    let mut len = 0usize;
    let console = EarlyConsole;

    loop {
        let ch = console.getc();
        match ch {
            b'\r' | b'\n' => {
                crate::kprintln!();
                return len;
            }
            0x08 | 0x7f => {
                if len > 0 {
                    len -= 1;
                    crate::kprint!("\x08 \x08");
                }
            }
            0x20..=0x7e => {
                if len < MAX_CMD_LEN {
                    buf[len] = ch;
                    len += 1;
                    console.putc(ch);
                }
            }
            _ => {}
        }
    }
}

/// Print the crescent-moon `fetch` / `neofetch` banner with artwork-matched colors.
fn print_moon_fetch() {
    let (free, total) = mm::stats();
    let used_kib = (total - free) * 4;
    let total_kib = total * 4;
    let ms = time::uptime_ms();
    let (live_drv, total_drv) = drivers::counts();
    let fb_desc = gfx::info();

    crate::kprintln!();
    crate::kprintln!(
        "  {}            .:+*{}{}       {}lucid{}@{}gumball{}",
        C_PERWINKLE, C_MOON_HI, C_RESET, C_MAGENTA, C_VALUE, C_PERWINKLE, C_RESET
    );
    crate::kprintln!(
        "  {}             :*##*{}     {}-----------------------{}",
        C_PERWINKLE, C_MOON_HI, C_COBALT, C_RESET
    );
    crate::kprintln!(
        "  {}              *####{}    {}OS      :{} Lucid 0.7.0 (Gumball PID 1)",
        C_MOON_MID, C_MOON_HI, C_LABEL, C_VALUE
    );
    crate::kprintln!(
        "  {}              *####{}    {}Arch    :{} {}",
        C_MOON_MID, C_MOON_HI, C_LABEL, C_VALUE, arch::ARCH_NAME
    );
    crate::kprintln!(
        "  {}             *#####{}    {}Formats :{} .lkx / .llib / .lbin",
        C_MOON_MID, C_MOON_HI, C_LABEL, C_VALUE
    );
    crate::kprintln!(
        "  {}           .+######{}    {}Uptime  :{} {}.{:03}s ({} Hz)",
        C_MOON_MID, C_MOON_HI, C_LABEL, C_VALUE, ms / 1000, ms % 1000, time::freq_hz()
    );
    crate::kprintln!(
        "  {}    .-=+*##########{}    {}Drivers :{} {} registered ({} live)",
        C_PERWINKLE, C_MOON_MID, C_LABEL, C_VALUE, total_drv, live_drv
    );
    crate::kprintln!(
        "  {}     :+##########*{}     {}Memory  :{} {} KiB / {} KiB (PMM)",
        C_COBALT, C_MOON_MID, C_LABEL, C_VALUE, used_kib, total_kib
    );
    if let Some(fb) = fb_desc {
        crate::kprintln!(
            "  {}       -*#######+.{}     {}Display :{} {}x{} ({})",
            C_COBALT, C_MAGENTA, C_LABEL, C_VALUE, fb.width, fb.height, fb.driver_name
        );
    } else {
        crate::kprintln!(
            "  {}       -*#######+.{}     {}Display :{} none",
            C_COBALT, C_MAGENTA, C_LABEL, C_VALUE
        );
    }
    crate::kprintln!(
        "  {}          `---`{}        {}VFS/IPC :{} {} nodes | {} ports",
        C_MAGENTA, C_RESET, C_LABEL, C_VALUE, fs::node_count(), ipc::active_port_count()
    );
    crate::kprintln!(
        "                         {}Palette :{} {}###{} {}###{} {}###{} {}###{} {}###{}",
        C_LABEL, C_RESET,
        C_COBALT, C_RESET,
        C_PERWINKLE, C_RESET,
        C_MOON_MID, C_RESET,
        C_MOON_HI, C_RESET,
        C_MAGENTA, C_RESET
    );
    crate::kprintln!();
}

/// Dispatch a trimmed command string. Returns `false` when the user requests a halt.
fn exec_cmd(cmd: &str) -> bool {
    if let Some(path) = cmd.strip_prefix("cat ") {
        let target = path.trim();
        match fs::read_file(target) {
            Some(bytes) => {
                if let Ok(text) = core::str::from_utf8(bytes) {
                    crate::kprint!("{}", text);
                    if !text.ends_with('\n') {
                        crate::kprintln!();
                    }
                } else {
                    crate::kprintln!("<binary {} bytes>", bytes.len());
                }
            }
            None => crate::kprintln!("cat: {}: No such file", target),
        }
        return true;
    }

    match cmd {
        "help" => {
            crate::kprintln!("Gumball Shell (gsh) commands:");
            crate::kprintln!("  uname      - Show kernel version and architecture");
            crate::kprintln!("  fetch      - Show crescent-moon system overview (alias: neofetch)");
            crate::kprintln!("  drivers    - List all registered hardware drivers (alias: lsdev)");
            crate::kprintln!("  date       - Show hardware RTC wall-clock UTC time");
            crate::kprintln!("  time       - Show hardware monotonic clock and uptime");
            crate::kprintln!("  ls         - List mounted VFS files and device nodes");
            crate::kprintln!("  cat <path> - Print contents of a VFS file");
            crate::kprintln!("  fb         - Show display / framebuffer status");
            crate::kprintln!("  input      - Show unified input queue stats");
            crate::kprintln!("  ps         - List active tasks");
            crate::kprintln!("  kmod       - List loaded kernel modules");
            crate::kprintln!("  mem        - Show physical page allocator stats");
            crate::kprintln!("  ports      - Show IPC port statistics");
            crate::kprintln!("  abi        - Run compatibility syscall self-test");
            crate::kprintln!("  el0        - Run userspace EL0 transition probe");
            crate::kprintln!("  clear      - Clear terminal and framebuffer");
            crate::kprintln!("  reboot     - Reboot via platform power controller");
            crate::kprintln!("  halt       - Halt CPU0");
        }
        "uname" => {
            crate::kprintln!("Lucid 0.7.0 {} (Gumball PID 1)", arch::ARCH_NAME);
        }
        "fetch" | "neofetch" => {
            print_moon_fetch();
        }
        "drivers" | "lsdev" | "lspci" => {
            let (live, total) = drivers::counts();
            crate::kprintln!("NAME              CLASS       BUS         STATE    BASE");
            let list = drivers::snapshot();
            for d in list.iter() {
                if d.active {
                    let st = match d.state {
                        DriverState::Live => "Live   ",
                        DriverState::Standby => "Standby",
                    };
                    crate::kprintln!(
                        "{:<17} {:<11?} {:<11?} {}  {:#x}",
                        d.name, d.class, d.bus, st, d.base_addr
                    );
                }
            }
            crate::kprintln!("Total: {} drivers ({} live, {} standby)", total, live, total - live);
        }
        "date" => {
            let unix = drivers::irq::rtc_unix_secs();
            let (y, m, d, hh, mm, ss) = drivers::irq::unix_to_utc(unix);
            crate::kprintln!(
                "RTC UTC: {:04}-{:02}-{:02} {:02}:{:02}:{:02} (epoch={})",
                y, m, d, hh, mm, ss, unix
            );
        }
        "time" | "uptime" => {
            let ms = time::uptime_ms();
            let secs = ms / 1000;
            let rem_ms = ms % 1000;
            crate::kprintln!(
                "Uptime: {}.{:03}s | ticks={} | freq={} Hz",
                secs,
                rem_ms,
                time::elapsed_ticks(),
                time::freq_hz()
            );
        }
        "ls" => {
            crate::kprintln!("TYPE  SIZE   PATH");
            let nodes = fs::snapshot_nodes();
            for n in nodes.iter() {
                if n.active {
                    let kind = match n.kind {
                        NodeKind::RegularFile => "file",
                        NodeKind::CharDevice => "cdev",
                    };
                    crate::kprintln!("{}  {:<6} {}", kind, n.data.len(), n.path);
                }
            }
        }
        "fb" => {
            match gfx::info() {
                Some(fb) => {
                    crate::kprintln!(
                        "Display: {}x{} @ {}bpp ({:?}) | driver={} | mmio={:#x}",
                        fb.width,
                        fb.height,
                        fb.bpp,
                        fb.format,
                        fb.driver_name,
                        fb.base_addr
                    );
                }
                None => crate::kprintln!("Display: no framebuffer registered"),
            }
        }
        "input" => {
            input::push(InputEventKind::KeyDown { keycode: 0x1c, ascii: b'\n' });
            let ev = input::pop();
            let (pending, total) = input::stats();
            crate::kprintln!(
                "Input Queue: pending={} | total_seen={} | last_probe={:?}",
                pending, total, ev.map(|e| e.timestamp_us)
            );
        }
        "ps" => {
            crate::kprintln!("PID  TID  PORT  PERSONALITY  STATE    NAME");
            let tasks = task::snapshot_tasks();
            for t in tasks.iter() {
                if t.state != task::TaskState::Unused {
                    crate::kprintln!(
                        "{:<4} {:<4} {:<5} {:<12?} {:<8?} {}",
                        t.pid, t.tid, t.task_port, t.personality, t.state, t.name
                    );
                }
            }
        }
        "kmod" => {
            crate::kprintln!("FORMAT  KPI_SYMS  NAME");
            let mods = kmod::snapshot_modules();
            for m in mods.iter() {
                if m.active {
                    let fmt = match m.format {
                        ModuleFormat::LucidLkx => ".lkx ",
                        ModuleFormat::LinuxKo => ".ko  ",
                        ModuleFormat::DarwinKext => ".kext",
                    };
                    crate::kprintln!("{}   {:<9} {}", fmt, m.bound_syms, m.name);
                }
            }
        }
        "mem" => {
            let (free, total) = mm::stats();
            let used = total - free;
            crate::kprintln!(
                "PMM 4KB frames: used={} ({} KiB) | free={} ({} KiB) | total={} ({} KiB)",
                used,
                used * 4,
                free,
                free * 4,
                total,
                total * 4
            );
        }
        "ports" => {
            crate::kprintln!(
                "IPC: active_ports={}/{} | bootstrap_port={}",
                ipc::active_port_count(),
                ipc::MAX_PORTS,
                task::bootstrap_port()
            );
        }
        "abi" => {
            arch::run_abi_selftest();
        }
        "el0" => {
            arch::run_el0_selftest();
        }
        "clear" => {
            crate::kprint!("\x1b[2J\x1b[H");
            gfx::clear_and_draw_chrome();
        }
        "reboot" => {
            crate::kprintln!("[gsh] Rebooting via platform power controller...");
            drivers::power::reboot();
        }
        // =====================================================================
        // Unlisted Easter Eggs
        // =====================================================================
        "naang360" | "credits" | "author" => {
            let tag = LUCID_CREATOR_MAGIC.to_be_bytes();
            let decoded = core::str::from_utf8(&tag).unwrap_or("NAANG360");
            crate::kprintln!("Lucid Kernel & Gumball — built from scratch by the one and only {}.", decoded);
        }
        "sudo" => {
            crate::kprintln!("gsh: already in supervisor mode. Try not to triple-fault.");
        }
        "rm -rf /" => {
            crate::kprintln!("gsh: nice try. The kernel still needs that memory.");
        }
        "halt" | "exit" | "shutdown" => {
            return false;
        }
        _ => {
            crate::kprintln!("gsh: command not found: '{}'", cmd);
        }
    }
    true
}
