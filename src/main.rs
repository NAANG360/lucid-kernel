#![no_std]
#![no_main]

mod abi;
mod arch;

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
    kprintln!("  Lucid Kernel v0.1.0 ({})", arch::ARCH_NAME);
    kprintln!("  Multi-ABI: Lucid | Linux | Darwin");
    kprintln!("==========================================");

    arch::report_boot_state(boot_arg);

    let personalities = [
        abi::Personality::Lucid,
        abi::Personality::Linux,
        abi::Personality::Darwin,
    ];
    kprintln!("[abi]  Registered {} execution personalities.", personalities.len());
    kprintln!("[boot] Milestone 1 complete. Halting CPU0.");

    arch::halt_forever()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("\n[PANIC] {}", info);
    arch::halt_forever()
}
