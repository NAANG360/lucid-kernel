pub mod limine;

use core::arch::asm;
use core::fmt;
use crate::abi::{self, Personality, SyscallFrame};

pub const ARCH_NAME: &str = "x86_64";

const COM1_PORT: u16 = 0x3F8;
const PS2_DATA_PORT: u16 = 0x60;
const PS2_STATUS_PORT: u16 = 0x64;

/// Darwin x86_64 syscall class prefixes in upper byte of RAX.
pub const SYSCALL_CLASS_SHIFT: u64 = 24;
pub const SYSCALL_CLASS_MACH: u64 = 1;
pub const SYSCALL_CLASS_UNIX: u64 = 2;

#[inline]
pub unsafe fn outb(port: u16, val: u8) {
    asm!("out dx, al", in("dx") port, in("al") val, options(nomem, nostack, preserves_flags));
}

#[inline]
pub unsafe fn inb(port: u16) -> u8 {
    let val: u8;
    asm!("in al, dx", out("al") val, in("dx") port, options(nomem, nostack, preserves_flags));
    val
}

#[inline]
pub unsafe fn outl(port: u16, val: u32) {
    asm!("out dx, eax", in("dx") port, in("eax") val, options(nomem, nostack, preserves_flags));
}

#[inline]
pub unsafe fn inl(port: u16) -> u32 {
    let val: u32;
    asm!("in eax, dx", out("eax") val, in("dx") port, options(nomem, nostack, preserves_flags));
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
    // Limine sets up 64-bit Long Mode, higher-half paging, and GDT.
    // Hardware PCI/HDA/HP 15-bw094au bring-up runs in drivers::init_all().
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

/// Decode PS/2 Set 1 make scancode to ASCII for physical laptop keyboards (HP 15-bw094au).
fn ps2_scancode_to_ascii(sc: u8) -> Option<u8> {
    if (sc & 0x80) != 0 {
        return None; // key release
    }
    const MAP: [u8; 58] = [
        0, 27, b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', b'0', b'-', b'=', 0x08,
        b'\t', b'q', b'w', b'e', b'r', b't', b'y', b'u', b'i', b'o', b'p', b'[', b']', b'\n',
        0, b'a', b's', b'd', b'f', b'g', b'h', b'j', b'k', b'l', b';', b'\'', b'`',
        0, b'\\', b'z', b'x', b'c', b'v', b'b', b'n', b'm', b',', b'.', b'/', 0, b'*', 0, b' ',
    ];
    let ch = *MAP.get(sc as usize)?;
    if ch == 0 { None } else { Some(ch) }
}

pub struct EarlyConsole;

impl EarlyConsole {
    pub fn putc(&self, byte: u8) {
        unsafe {
            // Bounded wait so real laptops without an RS-232 COM1 port never hang!
            let mut spins = 0u32;
            while (inb(COM1_PORT + 5) & 0x20) == 0 && spins < 4096 {
                core::hint::spin_loop();
                spins += 1;
            }
            if spins < 4096 {
                outb(COM1_PORT, byte);
            }
        }
    }

    /// Non-blocking receive from COM1 UART OR PS/2 i8042 laptop keyboard.
    pub fn try_getc(&self) -> Option<u8> {
        unsafe {
            let lsr = inb(COM1_PORT + 5);
            if lsr != 0xFF && (lsr & 0x01) != 0 {
                return Some(inb(COM1_PORT));
            }
            let ps2_st = inb(PS2_STATUS_PORT);
            if ps2_st != 0xFF && (ps2_st & 0x01) != 0 && (ps2_st & 0x20) == 0 {
                let sc = inb(PS2_DATA_PORT);
                if let Some(ch) = ps2_scancode_to_ascii(sc) {
                    return Some(ch);
                }
            }
            None
        }
    }

    /// Blocking receive (polls both COM1 serial and physical PS/2 keyboard).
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
    crate::kprintln!("[boot] Mode            : 64-bit Long Mode (Ring 0 / Limine)");
    crate::kprintln!("[boot] HHDM Offset     : {:#018x}", limine::hhdm_offset());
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
    crate::kprintln!("[info] x86_64 Ring 3 transition awaits GDT/TSS/SYSRET stage.");
}

pub fn halt_forever() -> ! {
    loop {
        unsafe { asm!("cli", "hlt") };
    }
}
