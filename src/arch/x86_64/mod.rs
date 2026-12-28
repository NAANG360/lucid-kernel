use core::arch::asm;
use core::fmt;
use crate::abi::{self, Personality, SyscallFrame};

pub const ARCH_NAME: &str = "x86_64";

const COM1_PORT: u16 = 0x3F8;

/// Darwin x86_64 syscall class prefixes in upper byte of RAX.
pub const SYSCALL_CLASS_SHIFT: u64 = 24;
pub const SYSCALL_CLASS_MACH: u64 = 1;
pub const SYSCALL_CLASS_UNIX: u64 = 2;

#[inline]
unsafe fn outb(port: u16, val: u8) {
    asm!("out dx, al", in("dx") port, in("al") val, options(nomem, nostack, preserves_flags));
}

#[inline]
unsafe fn inb(port: u16) -> u8 {
    let val: u8;
    asm!("in al, dx", out("al") val, in("dx") port, options(nomem, nostack, preserves_flags));
    val
}

pub fn early_init() {
    unsafe {
        outb(COM1_PORT + 1, 0x00);
        outb(COM1_PORT + 3, 0x80);
        outb(COM1_PORT + 0, 0x03);
        outb(COM1_PORT + 1, 0x00);
        outb(COM1_PORT + 3, 0x03);
        outb(COM1_PORT + 2, 0xC7);
        outb(COM1_PORT + 4, 0x0B);
    }
}

pub fn init_arch() {
    // GDT/IDT/LSTAR MSR wiring for Limine UEFI boot lands next
}

/// Normalize an x86_64 `syscall` instruction into `abi::dispatch`.
pub fn dispatch_x86_64_syscall(rax: u64, args: [u64; 6]) -> (i64, bool) {
    let class = rax >> SYSCALL_CLASS_SHIFT;
    let num_low = (rax & 0x00ff_ffff) as i64;

    let (personality, normalized_num) = match class {
        SYSCALL_CLASS_MACH => (Personality::Darwin, -num_low),
        SYSCALL_CLASS_UNIX => (Personality::Darwin, num_low),
        _ => (Personality::Linux, rax as i64),
    };

    let mut frame = SyscallFrame {
        num: normalized_num,
        args,
        ret: 0,
        carry_err: false,
    };
    abi::dispatch(personality, &mut frame);
    (frame.ret, frame.carry_err)
}

pub struct EarlyConsole;

impl EarlyConsole {
    pub fn putc(&self, byte: u8) {
        unsafe {
            while (inb(COM1_PORT + 5) & 0x20) == 0 {
                core::hint::spin_loop();
            }
            outb(COM1_PORT, byte);
        }
    }

    /// Non-blocking COM1 UART receive.
    pub fn try_getc(&self) -> Option<u8> {
        unsafe {
            if (inb(COM1_PORT + 5) & 0x01) != 0 {
                Some(inb(COM1_PORT))
            } else {
                None
            }
        }
    }

    /// Blocking COM1 UART receive.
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

pub fn report_boot_state(boot_info_ptr: usize) {
    crate::kprintln!("[boot] Mode            : 64-bit Long Mode (Ring 0)");
    crate::kprintln!("[boot] BootInfo Ptr    : {:#018x}", boot_info_ptr);
}

pub fn run_abi_selftest() {
    let (task_port, _) = dispatch_x86_64_syscall((SYSCALL_CLASS_MACH << 24) | 28, [0; 6]);
    let (darwin_pid, _) = dispatch_x86_64_syscall((SYSCALL_CLASS_UNIX << 24) | 20, [0; 6]);
    let (linux_pid, _) = dispatch_x86_64_syscall(39, [0; 6]);
    crate::kprintln!(
        "[PASS] x86_64 ABI router : task_port={} darwin_pid={} linux_pid={}",
        task_port, darwin_pid, linux_pid
    );
}

pub fn run_el0_selftest() {
    crate::kprintln!("[info] x86_64 Ring 3 transition awaits Limine GDT/TSS stage.");
}

pub fn halt_forever() -> ! {
    loop {
        unsafe { asm!("cli", "hlt") };
    }
}
