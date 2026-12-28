//! # Gumball Shell (`gsh`)

use crate::arch::{self, EarlyConsole};
use crate::drivers::{self, DriverState};
use crate::fs::{self, NodeKind};
use crate::gfx::{self, compositor::CornerStyle};
use crate::input::{self, InputEventKind};
use crate::kernel::{ipc, task};
use crate::kmod::{self, ModuleFormat};
use crate::mm;
use crate::time;
use crate::LUCID_CREATOR_MAGIC;

const MAX_CMD_LEN: usize = 128;

const C_RESET: &str = "\x1b[0m";
const C_MOON_1: &str = "\x1b[38;2;240;244;248m";
const C_MOON_2: &str = "\x1b[38;2;200;220;244m";
const C_MOON_3: &str = "\x1b[38;2;138;184;248m";
const C_MOON_4: &str = "\x1b[38;2;59;130;246m";
const C_LABEL: &str = "\x1b[38;2;96;165;250m";
const C_VALUE: &str = "\x1b[38;2;244;245;247m";

const SW_1: &str = "\x1b[48;2;59;130;246m   \x1b[0m";
const SW_2: &str = "\x1b[48;2;96;165;250m   \x1b[0m";
const SW_3: &str = "\x1b[48;2;200;220;244m   \x1b[0m";
const SW_4: &str = "\x1b[48;2;240;244;248m   \x1b[0m";
const SW_5: &str = "\x1b[48;2;92;184;120m   \x1b[0m";

pub fn run() -> ! {
    crate::kprintln!("\nGumball Shell (gsh) 0.9.1 - type 'help' for commands.");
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

fn print_moon_fetch() {
    let (free, total) = mm::stats();
    let used_kib = (total - free) * 4;
    let total_kib = total * 4;
    let ms = time::uptime_ms();
    let mhz_w = time::freq_hz() / 1_000_000;
    let mhz_t = (time::freq_hz() % 1_000_000) / 100_000;
    let (live_drv, total_drv) = drivers::counts();
    let fb_desc = gfx::info();

    crate::kprintln!();
    crate::kprintln!("                     {}lucid{}@{}gumball{}", C_LABEL, C_VALUE, C_LABEL, C_RESET);
    crate::kprintln!(r#"  {}      _.._      {}   {}-------------{}"#, C_MOON_1, C_RESET, C_MOON_4, C_RESET);
    crate::kprintln!(r#"  {}    .' .-'`     {}   {}OS:{} Lucid 0.9.1 {}"#, C_MOON_1, C_RESET, C_LABEL, C_VALUE, arch::ARCH_NAME);
    crate::kprintln!(r#"  {}   /  /         {}   {}Kernel:{} Lucid 0.9.1"#, C_MOON_2, C_RESET, C_LABEL, C_VALUE);
    crate::kprintln!(r#"  {}   |  |         {}   {}Uptime:{} {}.{:03}s ({}.{} MHz)"#, C_MOON_2, C_RESET, C_LABEL, C_VALUE, ms / 1000, ms % 1000, mhz_w, mhz_t);
    crate::kprintln!(r#"  {}   \  '.___.;   {}   {}Formats:{} .lkx / .llib / .lbin"#, C_MOON_3, C_RESET, C_LABEL, C_VALUE);
    crate::kprintln!(r#"  {}    '._  _.'    {}   {}Drivers:{} {} ({} live)"#, C_MOON_3, C_RESET, C_LABEL, C_VALUE, total_drv, live_drv);
    crate::kprintln!(r#"  {}       ``       {}   {}Memory:{} {} KiB / {} KiB"#, C_MOON_4, C_RESET, C_LABEL, C_VALUE, used_kib, total_kib);
    if let Some(fb) = fb_desc {
        crate::kprintln!("                     {}Display:{} {}x{} ({})", C_LABEL, C_VALUE, fb.width, fb.height, fb.driver_name);
    } else {
        crate::kprintln!("                     {}Display:{} none", C_LABEL, C_VALUE);
    }
    crate::kprintln!("                     {}VFS/IPC:{} {} nodes, {} ports", C_LABEL, C_VALUE, fs::node_count(), ipc::active_port_count());
    crate::kprintln!("                     {}{}{}{}{}{}", SW_1, SW_2, SW_3, SW_4, SW_5, C_RESET);
    crate::kprintln!();
}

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
            crate::kprintln!("  gui              - Launch clean Lucid Desktop Manager");
            crate::kprintln!("  launchpad        - Open frosted-glass Launchpad (6 real apps)");
            crate::kprintln!("  files            - Open Lucid Files (VFS explorer) & Prism");
            crate::kprintln!("  settings         - Open Lucid Settings (Appearance & Window Borders)");
            crate::kprintln!("  corners sharp    - Switch window & UI borders to sharp corners");
            crate::kprintln!("  corners rounded  - Switch window & UI borders to rounded corners");
            crate::kprintln!("  tty              - Return framebuffer to raw text console");
            crate::kprintln!("  uname            - Show kernel version and architecture");
            crate::kprintln!("  fetch            - Show system overview (alias: neofetch)");
            crate::kprintln!("  drivers          - List registered hardware drivers (alias: lsdev)");
            crate::kprintln!("  date / time      - Show RTC UTC wall clock / monotonic uptime");
            crate::kprintln!("  ls / cat <path>  - Browse mounted VFS files and directories");
            crate::kprintln!("  ps / kmod / mem  - Inspect tasks, kernel modules, and PMM");
            crate::kprintln!("  reboot / halt    - Power control");
        }
        "gui" | "desktop" | "compositor" => {
            gfx::set_compositor_active(true);
            gfx::compositor::launch_desktop();
            crate::kprintln!("[desktop] Lucid Desktop Manager active (corners={:?}).", gfx::compositor::corners());
        }
        "launchpad" | "apps" => {
            gfx::set_compositor_active(true);
            gfx::compositor::launch_launchpad();
            crate::kprintln!("[desktop] Lucid Launchpad active (6 real apps).");
        }
        "files" | "prism" | "finder" => {
            gfx::set_compositor_active(true);
            gfx::compositor::launch_files_and_prism();
            crate::kprintln!("[desktop] Lucid Files & Prism active.");
        }
        "settings" => {
            gfx::set_compositor_active(true);
            gfx::compositor::launch_settings();
            crate::kprintln!("[desktop] Lucid Settings active (corners={:?}).", gfx::compositor::corners());
        }
        "corners sharp" => {
            gfx::compositor::set_corners(CornerStyle::Sharp);
            crate::kprintln!("[settings] Window corners set to Sharp.");
        }
        "corners rounded" => {
            gfx::compositor::set_corners(CornerStyle::Rounded);
            crate::kprintln!("[settings] Window corners set to Rounded.");
        }
        "tty" | "console" => {
            gfx::set_compositor_active(false);
            gfx::clear_console();
            crate::kprintln!("[tty0] Returned to raw framebuffer console.");
        }
        "uname" => crate::kprintln!("Lucid 0.9.1 {} (Gumball PID 1)", arch::ARCH_NAME),
        "fetch" | "neofetch" => print_moon_fetch(),
        "drivers" | "lsdev" | "lspci" => {
            let (live, total) = drivers::counts();
            crate::kprintln!("NAME              CLASS       BUS         STATE    BASE");
            for d in drivers::snapshot().iter() {
                if d.active {
                    let st = match d.state {
                        DriverState::Live => "Live   ",
                        DriverState::Standby => "Standby",
                    };
                    crate::kprintln!("{:<17} {:<11?} {:<11?} {}  {:#x}", d.name, d.class, d.bus, st, d.base_addr);
                }
            }
            crate::kprintln!("Total: {} drivers ({} live, {} standby)", total, live, total - live);
        }
        "date" => {
            let unix = drivers::irq::rtc_unix_secs();
            let (y, m, d, hh, mm, ss) = drivers::irq::unix_to_utc(unix);
            crate::kprintln!("RTC UTC: {:04}-{:02}-{:02} {:02}:{:02}:{:02} (epoch={})", y, m, d, hh, mm, ss, unix);
        }
        "time" | "uptime" => {
            let ms = time::uptime_ms();
            crate::kprintln!("Uptime: {}.{:03}s | ticks={} | freq={} Hz", ms / 1000, ms % 1000, time::elapsed_ticks(), time::freq_hz());
        }
        "ls" => {
            crate::kprintln!("TYPE  SIZE   PATH");
            for n in fs::snapshot_nodes().iter() {
                if n.active {
                    let kind = match n.kind {
                        NodeKind::Directory => "dir ",
                        NodeKind::RegularFile => "file",
                        NodeKind::CharDevice => "cdev",
                    };
                    crate::kprintln!("{}  {:<6} {}", kind, n.data.len(), n.path);
                }
            }
        }
        "fb" => match gfx::info() {
            Some(fb) => crate::kprintln!("Display: {}x{} @ {}bpp ({:?}) | driver={} | mmio={:#x}", fb.width, fb.height, fb.bpp, fb.format, fb.driver_name, fb.base_addr),
            None => crate::kprintln!("Display: no framebuffer registered"),
        },
        "input" => {
            input::push(InputEventKind::KeyDown { keycode: 0x1c, ascii: b'\n' });
            let ev = input::pop();
            let (pending, total) = input::stats();
            crate::kprintln!("Input Queue: pending={} | total_seen={} | last_probe={:?}", pending, total, ev.map(|e| e.timestamp_us));
        }
        "ps" => {
            crate::kprintln!("PID  TID  PORT  PERSONALITY  STATE    NAME");
            for t in task::snapshot_tasks().iter() {
                if t.state != task::TaskState::Unused {
                    crate::kprintln!("{:<4} {:<4} {:<5} {:<12?} {:<8?} {}", t.pid, t.tid, t.task_port, t.personality, t.state, t.name);
                }
            }
        }
        "kmod" => {
            crate::kprintln!("FORMAT  KPI_SYMS  NAME");
            for m in kmod::snapshot_modules().iter() {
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
            crate::kprintln!("PMM 4KB frames: used={} ({} KiB) | free={} ({} KiB) | total={} ({} KiB)", used, used * 4, free, free * 4, total, total * 4);
        }
        "ports" => crate::kprintln!("IPC: active_ports={}/{} | bootstrap_port={}", ipc::active_port_count(), ipc::MAX_PORTS, task::bootstrap_port()),
        "abi" => arch::run_abi_selftest(),
        "el0" => arch::run_el0_selftest(),
        "clear" => {
            crate::kprint!("\x1b[2J\x1b[H");
            gfx::clear_console();
        }
        "reboot" => {
            crate::kprintln!("[gsh] Rebooting via platform power controller...");
            drivers::power::reboot();
        }
        "naang360" | "credits" | "author" => {
            let tag = LUCID_CREATOR_MAGIC.to_be_bytes();
            let decoded = core::str::from_utf8(&tag).unwrap_or("NAANG360");
            crate::kprintln!("Lucid Kernel & Gumball - creator: {}.", decoded);
        }
        "sudo" => crate::kprintln!("gsh: already in supervisor mode. Try not to triple-fault."),
        "rm -rf /" => crate::kprintln!("gsh: nice try. The kernel still needs that memory."),
        "halt" | "exit" | "shutdown" => return false,
        _ => crate::kprintln!("gsh: command not found: '{}'", cmd),
    }
    true
}
