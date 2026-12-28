//! # Lucid Kernel Entry Point
//!
//! Dual-architecture (`AArch64` + `x86_64`) `no_std` hybrid kernel powering
//! Lucid OS and Gumball PID 1. Native kernel extensions use `.lkx`, shared
//! libraries use `.llib`, and executables use `.lbin`, with a unified hardware
//! driver stack (`src/drivers`) covering buses, storage, networking, HID, USB,
//! audio, display, power, and sensors.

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
    // Attach graphical framebuffer first so the boot log renders on screen too.
    gfx::init();

    kprintln!("Lucid Kernel 0.7.0 ({})", arch::ARCH_NAME);

    // Bring up monotonic hardware clock, trap vectors, and PID 0 (`kernel_task`).
    time::init();
    arch::report_boot_state(boot_arg);
    arch::init_arch();
    kernel::task::init();

    // Bring up VFS, Input Queue, and the complete hardware driver stack.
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

    // 1. Verify PMM frame allocation + 4-level 4 KB VMM page-table walk.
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

    // 2. Initialize & verify compatibility syscall layers + EL0 transition.
    arch::run_abi_selftest();
    arch::run_el0_selftest();

    // 3. Bring up Gumball PID 1 (`gumballd`), native `.lkx` drivers, and compat layers.
    gumball::bootstrap_pid1();

    // 4. Hand control to the interactive Gumball Shell (`gsh`).
    gumball::shell::run();
}

/// Global `no_std` panic handler. Prints the panic location/message and halts CPU0.
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("\n[KERNEL PANIC] {}", info);
    kprintln!("[KERNEL PANIC] signature={:#018x} | CPU0 halted.", LUCID_CREATOR_MAGIC);
    arch::halt_forever()
}
