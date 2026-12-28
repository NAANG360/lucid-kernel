//! # Lucid Kernel Entry Point
//!
//! Dual-architecture (`AArch64` + `x86_64`) `no_std` hybrid kernel powering
//! Lucid OS, Gumball PID 1, and the double-buffered Lucid Display Compositor.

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
mod time;

use core::panic::PanicInfo;

/// ASCII-encoded creator signature (`"NAANG360"`) embedded in the kernel binary.
pub const LUCID_CREATOR_MAGIC: u64 = 0x4E41_414E_4733_3630;

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("../arch/aarch64/boot.S"));

#[cfg(target_arch = "x86_64")]
#[no_mangle]
pub extern "C" fn _start() -> ! {
    arch::early_init();
    kmain(0)
}

/// Architecture-independent kernel entry point.
#[no_mangle]
pub extern "C" fn kmain(boot_arg: usize) -> ! {
    gfx::init();

    kprintln!("Lucid Kernel 0.8.0 ({})", arch::ARCH_NAME);

    time::init();
    arch::report_boot_state(boot_arg);
    arch::init_arch();
    kernel::task::init();

    fs::init();
    input::push(input::InputEventKind::PointerMove { x: 0, y: 0 });
    let _ = input::pop();
    drivers::init_all();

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
    gumball::shell::run();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("\n[KERNEL PANIC] {}", info);
    kprintln!("[KERNEL PANIC] signature={:#018x} | CPU0 halted.", LUCID_CREATOR_MAGIC);
    arch::halt_forever()
}
