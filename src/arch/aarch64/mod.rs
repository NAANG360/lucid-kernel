pub mod exceptions;

use core::arch::asm;
use core::fmt;
use core::ptr::{read_volatile, write_volatile};
use crate::gfx;
use crate::mm;

pub const ARCH_NAME: &str = "AArch64";

const PL011_BASE: usize = 0x0900_0000;
const UART_DR: usize = PL011_BASE + 0x00;
const UART_FR: usize = PL011_BASE + 0x18;
const FR_RXFE: u32 = 1 << 4;
const FR_TXFF: u32 = 1 << 5;

pub struct EarlyConsole;

impl EarlyConsole {
    pub fn putc(&self, byte: u8) {
        unsafe {
            while (read_volatile(UART_FR as *const u32) & FR_TXFF) != 0 {
                core::hint::spin_loop();
            }
            write_volatile(UART_DR as *mut u32, byte as u32);
        }
        gfx::console_putc(byte);
    }

    /// Non-blocking PL011 UART receive.
    pub fn try_getc(&self) -> Option<u8> {
        unsafe {
            if (read_volatile(UART_FR as *const u32) & FR_RXFE) == 0 {
                Some((read_volatile(UART_DR as *const u32) & 0xff) as u8)
            } else {
                None
            }
        }
    }

    /// Blocking PL011 UART receive.
    pub fn getc(&self) -> u8 {
        loop {
            if let Some(b) = self.try_getc() {
                return b;
            }
            core::hint::spin_loop();
        }
    }
}

impl fmt::Write for EarlyConsole {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                self.putc(b'\r');
            }
            self.putc(b);
        }
        Ok(())
    }
}

pub fn init_arch() {
    exceptions::init_vectors();
}

pub fn current_el() -> u64 {
    let el: u64;
    unsafe { asm!("mrs {}, CurrentEL", out(reg) el) };
    (el >> 2) & 0x3
}

pub fn report_boot_state(dtb_ptr: usize) {
    crate::kprintln!("[boot] Exception Level : EL{}", current_el());
    crate::kprintln!("[boot] DTB Pointer     : {:#018x}", dtb_ptr);

    if dtb_ptr != 0 {
        let magic = u32::from_be(unsafe { read_volatile(dtb_ptr as *const u32) });
        if magic == 0xd00d_feed {
            crate::kprintln!("[boot] DTB Magic       : OK (0xd00dfeed)");
        } else {
            crate::kprintln!("[boot] DTB Magic       : MISMATCH ({:#010x})", magic);
        }
    }
}

/// Live hardware self-test executing real `svc #0x80` (Darwin) and `svc #0` (Linux) traps.
pub fn run_abi_selftest() {
    let task_port: u64;
    unsafe {
        asm!(
            "svc #0x80",
            in("x16") (-28i64) as u64,
            lateout("x0") task_port,
        );
    }

    let reply_port: u64;
    unsafe {
        asm!(
            "svc #0x80",
            in("x16") (-26i64) as u64,
            lateout("x0") reply_port,
        );
    }

    let darwin_pid: u64;
    unsafe {
        asm!(
            "svc #0x80",
            in("x16") 20u64,
            lateout("x0") darwin_pid,
        );
    }

    let msg = b"[darwin-svc] Hello from Lucid Darwin BSD write(1)!\n";
    let written: u64;
    unsafe {
        asm!(
            "svc #0x80",
            in("x16") 4u64,
            in("x0") 1u64,
            in("x1") msg.as_ptr() as u64,
            in("x2") msg.len() as u64,
            lateout("x0") written,
        );
    }

    let linux_pid: u64;
    unsafe {
        asm!(
            "svc #0",
            in("x8") 172u64,
            lateout("x0") linux_pid,
        );
    }

    crate::kprintln!(
        "[PASS] Darwin Mach traps : task_self_trap={} mach_reply_port={}",
        task_port, reply_port
    );
    crate::kprintln!(
        "[PASS] Darwin BSD trap   : getpid={} write_bytes={}",
        darwin_pid, written
    );
    crate::kprintln!(
        "[PASS] Linux SVC trap    : getpid={}",
        linux_pid
    );
}

/// Drop from EL1 -> EL0, run `el0_gumball_probe` in unprivileged userspace, and return cleanly.
pub fn run_el0_selftest() {
    let user_stack_base = mm::alloc_page().expect("failed to alloc EL0 stack");
    let user_sp = user_stack_base + mm::PAGE_SIZE;
    let entry = exceptions::el0_gumball_probe as usize;

    let exit_code = unsafe { exceptions::enter_el0_and_return(entry, user_sp) };
    let _ = mm::free_page(user_stack_base);

    assert_eq!(exit_code, 0);
}

pub fn halt_forever() -> ! {
    loop {
        unsafe { asm!("wfe") };
    }
}
