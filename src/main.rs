//! # Lucid Kernel Entry Point

#![no_std]
#![no_main]

mod abi;
mod arch;
mod drivers;
mod fs;
mod gfx;
mod gumball;
mod input;
mod kernel;
mod kmod;
mod kpi;
mod loader;
mod mm;
mod sysapi;
mod time;

use core::panic::PanicInfo;

pub const LUCID_CREATOR_MAGIC: u64 = 0x4E41_414E_4733_3630;

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("../arch/aarch64/boot.S"));

#[cfg(target_arch = "x86_64")]
#[no_mangle]
pub extern "C" fn _start() -> ! {
    arch::early_init();
    kmain(0)
}

#[no_mangle]
pub extern "C" fn kmain(boot_arg: usize) -> ! {
    gfx::init();

    kprintln!("Lucid Kernel 0.17.0 ({})", arch::ARCH_NAME);

    time::init();
    arch::report_boot_state(boot_arg);
    arch::init_arch();
    kernel::task::init();

    fs::init();
    input::push(input::InputEventKind::PointerMove { x: 0, y: 0 });
    let _ = input::pop();
    time::sleep_ms(120);
    drivers::init_all();
    time::sleep_ms(120);
    sysapi::init();

    let fb_drv = gfx::info().map(|f| f.driver_name).unwrap_or("none");
    kprintln!(
        "[PASS] Core Subsystems   : clock={} Hz | vfs={} nodes | fb={} | input=ready",
        time::freq_hz(),
        fs::node_count(),
        fb_drv
    );

    let user_frame = mm::alloc_page().expect("PMM alloc_page failed");
    let mut aspace = mm::vmm::AddressSpace::new().expect("VMM AddressSpace::new failed");
    let test_va = 0x0000_0001_0000_0000usize;
    let flags = mm::vmm::PageFlags::new(
        mm::vmm::PageFlags::READ | mm::vmm::PageFlags::EXEC | mm::vmm::PageFlags::USER,
    );
    aspace.map_page(test_va, user_frame, flags).expect("VMM map_page failed");
    let translated = aspace.translate(test_va + 0x42).expect("VMM translate failed");
    assert_eq!(translated, user_frame + 0x42);
    let (free_pages, total_pages) = mm::stats();
    kprintln!(
        "[PASS] PMM & 4KB VMM     : VA {:#x} -> PA {:#x} ({}/{} pages free)",
        test_va + 0x42, translated, free_pages, total_pages
    );

    arch::run_abi_selftest();
    arch::run_el0_selftest();

    gumball::bootstrap_pid1();

    // On x86_64 with a real UEFI GOP framebuffer, automatically play the boot
    // animation, sound the HDA startup chime, and enter the live mouse desktop.
    // Pressing Esc (or clicking Terminal) drops cleanly to the gumball# shell.
    #[cfg(target_arch = "x86_64")]
    if gfx::info().map(|f| f.base_addr != 0).unwrap_or(false) {
        gfx::set_compositor_active(true);
        gfx::compositor::launch_boot_animation();
        let _ = drivers::audio::play_chime();
        gfx::compositor::run_live_desktop();
    }

    gumball::shell::run();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    use core::fmt::Write;
    let mut msg_buf = PanicBuf::<160>::new();
    let _ = write!(msg_buf, "{}", info.message());
    let mut loc_buf = PanicBuf::<128>::new();
    if let Some(loc) = info.location() {
        let _ = write!(loc_buf, "{}:{}:{}", loc.file(), loc.line(), loc.column());
    } else {
        let _ = write!(loc_buf, "<unknown location>");
    }

    kprintln!("\n============================================================");
    kprintln!("[KERNEL PANIC] Lucid Kernel 0.17.0 ({})", arch::ARCH_NAME);
    kprintln!("[KERNEL PANIC] Reason   : {}", msg_buf.as_str());
    kprintln!("[KERNEL PANIC] Location : {}", loc_buf.as_str());
    kprintln!("[KERNEL PANIC] Signature: {:#018x} | CPU0 halted.", LUCID_CREATOR_MAGIC);
    kprintln!("============================================================");

    gfx::compositor::render_recovery_mode(Some(loc_buf.as_str()));
    arch::halt_forever()
}

struct PanicBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> PanicBuf<N> {
    const fn new() -> Self { Self { buf: [0; N], len: 0 } }
    fn as_str(&self) -> &str { core::str::from_utf8(&self.buf[..self.len]).unwrap_or("") }
}

impl<const N: usize> core::fmt::Write for PanicBuf<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &b in s.as_bytes() {
            if self.len >= N { break; }
            self.buf[self.len] = b;
            self.len += 1;
        }
        Ok(())
    }
}
