#![no_std]
#![no_main]

mod abi;
mod arch;
mod gumball;
mod kernel;
mod kmod;
mod kpi;
mod loader;
mod mm;

use core::panic::PanicInfo;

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
    kprintln!("==========================================");
    kprintln!("  Lucid Kernel v0.4.0 ({})", arch::ARCH_NAME);
    kprintln!("  ABI: Lucid | Linux (.so/.ko) | Darwin (.dylib/.kext)");
    kprintln!("==========================================");

    arch::report_boot_state(boot_arg);
    arch::init_arch();
    kernel::task::init();

    // 1. Verify PMM + 4KB 4-level VMM page table mapping & translation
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

    // 2. Execute live hardware ABI traps (Darwin svc #0x80 + Linux svc #0)
    arch::run_abi_selftest();

    // 3. Execute genuine EL1 -> EL0 userspace transition & Darwin syscall return
    arch::run_el0_selftest();

    // 4. Boot Gumball PID 1 (Mach bootstrap, .ko + .kext driver loading)
    gumball::bootstrap_pid1();

    // 5. Launch interactive Gumball Shell (gsh) over PL011 / COM1 UART
    gumball::shell::run();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("\n[PANIC] {}", info);
    arch::halt_forever()
}
