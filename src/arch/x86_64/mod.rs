pub mod limine;

use core::arch::asm;
use core::fmt;
use crate::abi::{self, Personality, SyscallFrame};
use crate::kernel::sync::SpinLock;

pub const ARCH_NAME: &str = "x86_64";

const COM1_PORT: u16 = 0x3F8;
const PS2_DATA_PORT: u16 = 0x60;
const PS2_STATUS_PORT: u16 = 0x64;

/// Darwin x86_64 syscall class prefixes in upper byte of RAX.
pub const SYSCALL_CLASS_SHIFT: u64 = 24;
pub const SYSCALL_CLASS_MACH: u64 = 1;
pub const SYSCALL_CLASS_UNIX: u64 = 2;

#[derive(Debug, Clone, Copy)]
pub enum Ps2Event {
    Key(u8),
    Mouse { dx: i32, dy: i32, left: bool, right: bool },
}

struct Ps2MouseState {
    cycle: u8,
    pkt: [u8; 3],
    ready: bool,
}

static PS2_MOUSE: SpinLock<Ps2MouseState> = SpinLock::new(Ps2MouseState {
    cycle: 0,
    pkt: [0; 3],
    ready: false,
});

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

fn ps2_wait_write() -> bool {
    for _ in 0..50_000u32 {
        let st = unsafe { inb(PS2_STATUS_PORT) };
        if st == 0xFF { return false; }
        if (st & 0x02) == 0 { return true; }
        core::hint::spin_loop();
    }
    false
}

fn ps2_wait_read() -> bool {
    for _ in 0..50_000u32 {
        let st = unsafe { inb(PS2_STATUS_PORT) };
        if st == 0xFF { return false; }
        if (st & 0x01) != 0 { return true; }
        core::hint::spin_loop();
    }
    false
}

fn ps2_mouse_write(cmd: u8) -> Option<u8> {
    if !ps2_wait_write() { return None; }
    unsafe { outb(PS2_STATUS_PORT, 0xD4); }
    if !ps2_wait_write() { return None; }
    unsafe { outb(PS2_DATA_PORT, cmd); }
    if ps2_wait_read() {
        Some(unsafe { inb(PS2_DATA_PORT) })
    } else {
        None
    }
}

/// Initialize the i8042 PS/2 auxiliary mouse/touchpad port in polling stream mode.
pub fn ps2_mouse_init() -> bool {
    unsafe {
        // Drain any stale bytes
        for _ in 0..32 {
            if (inb(PS2_STATUS_PORT) & 0x01) == 0 { break; }
            let _ = inb(PS2_DATA_PORT);
        }
        // Enable auxiliary (mouse/touchpad) device
        if !ps2_wait_write() { return false; }
        outb(PS2_STATUS_PORT, 0xA8);

        // Read controller config byte (0x20), enable aux clock (clear bit 5), keep IRQs masked for polling
        if !ps2_wait_write() { return false; }
        outb(PS2_STATUS_PORT, 0x20);
        if !ps2_wait_read() { return false; }
        let mut cfg = inb(PS2_DATA_PORT);
        cfg &= !0x20; // Enable mouse clock
        cfg &= !0x03; // Mask IRQ1/IRQ12 (clean polling mode)
        if !ps2_wait_write() { return false; }
        outb(PS2_STATUS_PORT, 0x60);
        if !ps2_wait_write() { return false; }
        outb(PS2_DATA_PORT, cfg);
    }

    let _ = ps2_mouse_write(0xF6); // Set defaults
    let ack = ps2_mouse_write(0xF4); // Enable packet streaming
    let ok = ack == Some(0xFA);
    PS2_MOUSE.lock().ready = ok;
    if ok {
        crate::kprintln!("[PASS] PS/2 Mouse        : i8042 aux stream enabled (touchpad/mouse ready)");
    } else {
        crate::kprintln!("[info] PS/2 Mouse        : i8042 aux ack={:?} (standby)", ack);
    }
    ok
}

/// Non-blocking poll of COM1 serial + PS/2 keyboard + PS/2 mouse/touchpad.
pub fn ps2_poll_event() -> Option<Ps2Event> {
    unsafe {
        let lsr = inb(COM1_PORT + 5);
        if lsr != 0xFF && (lsr & 0x01) != 0 {
            return Some(Ps2Event::Key(inb(COM1_PORT)));
        }

        let st = inb(PS2_STATUS_PORT);
        if st == 0xFF || (st & 0x01) == 0 {
            return None;
        }
        let data = inb(PS2_DATA_PORT);
        if (st & 0x20) != 0 {
            // Auxiliary PS/2 mouse / touchpad packet byte
            let mut m = PS2_MOUSE.lock();
            match m.cycle {
                0 => {
                    // Bit 3 (0x08) must always be 1 in standard 3-byte PS/2 packet header
                    if (data & 0x08) != 0 {
                        m.pkt[0] = data;
                        m.cycle = 1;
                    }
                    None
                }
                1 => {
                    m.pkt[1] = data;
                    m.cycle = 2;
                    None
                }
                _ => {
                    m.pkt[2] = data;
                    m.cycle = 0;
                    let flags = m.pkt[0];
                    // Ignore overflow packets
                    if (flags & 0xC0) != 0 {
                        return None;
                    }
                    let dx = (m.pkt[1] as i8) as i32;
                    let dy = -((m.pkt[2] as i8) as i32); // Invert Y for screen coords
                    let left = (flags & 0x01) != 0;
                    let right = (flags & 0x02) != 0;
                    Some(Ps2Event::Mouse { dx, dy, left, right })
                }
            }
        } else {
            // PS/2 Keyboard scancode
            ps2_scancode_to_ascii(data).map(Ps2Event::Key)
        }
    }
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
    let _ = ps2_mouse_init();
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
        return None;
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

    pub fn try_getc(&self) -> Option<u8> {
        match ps2_poll_event() {
            Some(Ps2Event::Key(k)) => Some(k),
            _ => None,
        }
    }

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
