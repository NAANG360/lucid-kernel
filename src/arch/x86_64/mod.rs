use core::arch::asm;
use core::fmt;

pub const ARCH_NAME: &str = "x86_64";

const COM1_PORT: u16 = 0x3F8;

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
        outb(COM1_PORT + 1, 0x00); // Disable interrupts
        outb(COM1_PORT + 3, 0x80); // Enable DLAB
        outb(COM1_PORT + 0, 0x03); // 38400 baud divisor (lo)
        outb(COM1_PORT + 1, 0x00); // divisor (hi)
        outb(COM1_PORT + 3, 0x03); // 8N1
        outb(COM1_PORT + 2, 0xC7); // Enable FIFO
        outb(COM1_PORT + 4, 0x0B); // IRQs enabled, RTS/DSR set
    }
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

pub fn halt_forever() -> ! {
    loop {
        unsafe { asm!("cli", "hlt") };
    }
}
