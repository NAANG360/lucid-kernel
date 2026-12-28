use crate::arch::{self, EarlyConsole};
use crate::kernel::{ipc, task};
use crate::kmod::{self, ModuleFormat};
use crate::mm;

const MAX_CMD_LEN: usize = 128;

/// Interactive Gumball Shell (`gsh`) over PL011 (AArch64) or COM1 (x86_64) serial console.
pub fn run() -> ! {
    crate::kprintln!("\nWelcome to Gumball Shell (gsh) v0.4.0 — type 'help' for commands.");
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

/// Execute a single shell command. Returns `false` to halt.
fn exec_cmd(cmd: &str) -> bool {
    match cmd {
        "help" => {
            crate::kprintln!("Gumball Shell (gsh) built-ins:");
            crate::kprintln!("  uname  - Show kernel & ABI version");
            crate::kprintln!("  ps     - List active tasks and personalities");
            crate::kprintln!("  kmod   - List loaded .ko and .kext drivers");
            crate::kprintln!("  mem    - Show physical page allocator stats");
            crate::kprintln!("  ports  - Show Mach IPC port statistics");
            crate::kprintln!("  abi    - Re-run live Darwin + Linux SVC trap test");
            crate::kprintln!("  el0    - Re-run EL1 -> EL0 Darwin userspace probe");
            crate::kprintln!("  clear  - Clear serial terminal");
            crate::kprintln!("  halt   - Halt CPU0");
        }
        "uname" => {
            crate::kprintln!(
                "Lucid-Gumball 0.4.0 {} Hybrid (Darwin Mach-O/.kext + Linux ELF/.ko)",
                arch::ARCH_NAME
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
                "Mach IPC: active_ports={}/{} | bootstrap_port={}",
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
        }
        // --- Hidden Easter Eggs (unlisted in `help`) ---
        "whoami" | "naang" | "naang360" => {
            crate::kprintln!("root@elmore (the one and only NAANG360)");
            crate::kprintln!("Architect of Lucid Kernel & Gumball. Built from scratch in no_std Rust.");
        }
        "gumball" | "darwin" | "watterson" | "elmore" => {
            crate::kprintln!("Gumball & Darwin online in Elmore.");
            crate::kprintln!("Warning: running Darwin and Linux in the same kernel may bend reality.");
        }
        "gaster" | "entry17" | "fun66" => {
            crate::kprintln!("ENTRY NUMBER SEVENTEEN");
            crate::kprintln!("DARK DARKER YET DARKER");
            crate::kprintln!("THE DARKNESS KEEPS GROWING");
            crate::kprintln!("THE SHADOWS CUTTING DEEPER");
            crate::kprintln!("PHOTON READINGS NEGATIVE");
            crate::kprintln!("THIS NEXT EXPERIMENT SEEMS VERY VERY INTERESTING");
            crate::kprintln!("... WHAT DO YOU TWO THINK?");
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
