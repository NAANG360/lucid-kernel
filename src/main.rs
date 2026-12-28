//! # Lucid Kernel Entry Point
//!
//! Lucid Kernel is a dual-architecture (`AArch64` + `x86_64`) `no_std` hybrid kernel
//! built around **Execution Personalities** so native Lucid, Linux (ELF64 / `.so` / `.ko`),
//! and Darwin (Mach-O 64-bit / `.dylib` / `.kext`) workloads can coexist on one kernel core.
//!
//! ## Boot Sequence (`kmain`)
//! 1. Probe live display hardware (`gfx::init` — QEMU `ramfb` or headless fallback).
//! 2. Early serial + graphical framebuffer banner (`PL011` on AArch64, `COM1` on x86_64).
//! 3. Hardware monotonic clock (`time::init`), exception vectors (`arch::init_arch`),
//!    and PID 0 (`kernel_task`).
//! 4. Pre-UI core subsystems: early RamFS (`fs::init`) and unified input event queue (`input`).
//! 5. PMM + 4-level 4 KB VMM self-check.
//! 6. Live hardware ABI trap verification (`svc #0x80` Darwin + `svc #0` Linux).
//! 7. Genuine EL1 -> EL0 userspace transition probe.
//! 8. Gumball PID 1 (`gumballd`) bootstrap + interactive Gumball Shell (`gsh`).

#![no_std]
#![no_main]

mod abi;
mod arch;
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
/// Mirrors classic Unix/Linux kernel magic constants (e.g. `LINUX_REBOOT_MAGIC2`).
pub const LUCID_CREATOR_MAGIC: u64 = 0x4E41_414E_4733_3630;

// Embed the AArch64 Linux `Image` header and EL2 -> EL1 boot stub directly into `.text.boot`.
#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("../arch/aarch64/boot.S"));

/// x86_64 higher-half entry point (invoked by the bootloader in 64-bit Long Mode).
#[cfg(target_arch = "x86_64")]
#[no_mangle]
pub extern "C" fn _start() -> ! {
    arch::early_init();
    kmain(0)
}

/// Architecture-independent kernel entry point.
#[no_mangle]
pub extern "C" fn kmain(boot_arg: usize) -> ! {
    // Attach graphical framebuffer first so the boot banner renders on screen too.
    gfx::init();

    kprintln!("==========================================");
    kprintln!("  Lucid Kernel v0.5.1 ({})", arch::ARCH_NAME);
    kprintln!("  ABI: Lucid | Linux (.so/.ko) | Darwin (.dylib/.kext)");
    kprintln!("==========================================");

    // Bring up monotonic hardware clock, trap vectors, and PID 0 (`kernel_task`).
    time::init();
    arch::report_boot_state(boot_arg);
    arch::init_arch();
    kernel::task::init();

    // Bring up pre-UI foundational subsystems (VFS, Input Queue).
    fs::init();
    input::push(input::InputEventKind::PointerMove { x: 0, y: 0 });
    let _ = input::pop();
    let fb_drv = gfx::info().map(|f| f.driver_name).unwrap_or("none");
    kprintln!(
        "[PASS] Pre-UI Subsystems : clock={} Hz | vfs={} nodes | fb={} | input=ready",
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

    // 2. Execute live hardware ABI traps (Darwin `svc #0x80` + Linux `svc #0`).
    arch::run_abi_selftest();

    // 3. Execute genuine EL1 -> EL0 userspace transition and verify clean Darwin exit.
    arch::run_el0_selftest();

    // 4. Bring up Gumball PID 1 (`gumballd`), Mach bootstrap port, and `.ko`/`.kext` drivers.
    gumball::bootstrap_pid1();

    // 5. Hand control to the interactive Gumball Shell (`gsh`) over serial + framebuffer.
    gumball::shell::run();
}

/// Global `no_std` panic handler. Prints the panic location/message and halts CPU0.
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("\n[KERNEL PANIC] {}", info);
    kprintln!("[KERNEL PANIC] signature={:#018x} | CPU0 halted.", LUCID_CREATOR_MAGIC);
    arch::halt_forever()
}
