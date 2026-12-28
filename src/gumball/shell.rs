//! # Gumball Shell (`gsh`)
//!
//! Minimal interactive serial shell running over PL011 (AArch64) or COM1 (x86_64).
//! Currently executes inside the kernel supervisor context for early bring-up and
//! diagnostics; once the VFS + EL0 `execve` pipeline is complete, `gsh` will move
//! into an unprivileged userspace binary backed by `read(0)` / `write(1)`.

use crate::arch::{self, EarlyConsole};
use crate::kernel::{ipc, task};
use crate::kmod::{self, ModuleFormat};
use crate::mm;
use crate::LUCID_CREATOR_MAGIC;

/// Maximum input line length (bytes) accepted by the serial line editor.
const MAX_CMD_LEN: usize = 128;

/// Enter the interactive `gsh` read-eval-print loop. Never returns.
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

/// Read a single line from the active serial console with echo and backspace support.
///
/// Handles both CR (`\r`) and LF (`\n`) line endings so automated QEMU pipes and
/// interactive terminals (`screen`, `minicom`, `picocom`) behave identically.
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
            // Backspace (BS 0x08) or Delete (DEL 0x7F)
            0x08 | 0x7f => {
                if len > 0 {
                    len -= 1;
                    crate::kprint!("\x08 \x08");
                }
            }
            // Printable ASCII range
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

/// Dispatch a trimmed command string. Returns `false` when the user requests a halt.
fn exec_cmd(cmd: &str) -> bool {
    match cmd {
        "help" => {
            crate::kprintln!("Gumball Shell (gsh) built-ins:");
            crate::kprintln!("  uname  - Show kernel & ABI version");
            crate::kprintln!("  fetch  - Show compact system summary");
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
        "fetch" | "neofetch" => {
            let (free, total) = mm::stats();
            let used_kib = (total - free) * 4;
            let total_kib = total * 4;
            crate::kprintln!("  OS       : Lucid Kernel v0.4.0 / Gumball PID 1");
            crate::kprintln!("  Arch     : {}", arch::ARCH_NAME);
            crate::kprintln!("  ABIs     : Darwin (Mach-O / .kext / .dylib) + Linux (ELF64 / .ko / .so)");
            crate::kprintln!("  Memory   : {} KiB / {} KiB (early PMM pool)", used_kib, total_kib);
            crate::kprintln!("  IPC      : {} active Mach ports", ipc::active_port_count());
            crate::kprintln!("  Creator  : NAANG360 (magic {:#018x})", LUCID_CREATOR_MAGIC);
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
        // =====================================================================
        // Unlisted Easter Eggs (kept out of `help` intentionally)
        // =====================================================================
        "naang360" | "credits" | "author" => {
            let tag = LUCID_CREATOR_MAGIC.to_be_bytes();
            let decoded = core::str::from_utf8(&tag).unwrap_or("NAANG360");
            crate::kprintln!("Lucid Kernel & Gumball — engineered by the one and only {}.", decoded);
            crate::kprintln!("Because picking between Darwin and Linux is for people with one bootloader.");
        }
        "elmore" => {
            crate::kprintln!("[elmore] Darwin Mach IPC : STABLE");
            crate::kprintln!("[elmore] Linux ELF ABI   : STABLE");
            crate::kprintln!("[elmore] Reality field   : NOMINAL (Watterson paradox contained)");
        }
        "sudo" => {
            crate::kprintln!("gsh: you are already running in supervisor mode. Try not to triple-fault.");
        }
        "rm -rf /" => {
            crate::kprintln!("gsh: nice try. Gumball still needs that memory.");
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
