use core::arch::asm;
use core::fmt;
use core::ptr::{read_volatile, write_volatile};

pub const ARCH_NAME: &str = "AArch64";

const PL011_BASE: usize = 0x0900_0000;
const UART_DR: usize = PL011_BASE + 0x00;
const UART_FR: usize = PL011_BASE + 0x18;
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

pub fn halt_forever() -> ! {
    loop {
        unsafe { asm!("wfe") };
    }
}
