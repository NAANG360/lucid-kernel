#![no_std]
#![no_main]

mod abi;
mod arch;
mod core;
mod loader;
mod mm;

use ::core::panic::PanicInfo;

#[cfg(target_arch = "aarch64")]
::core::arch::global_asm!(include_str!("../arch/aarch64/boot.S"));

#[cfg(target_arch = "x86_64")]
#[no_mangle]
pub extern "C" fn _start() -> ! {
    arch::early_init();
    kmain(0)
}

#[no_mangle]
pub extern "C" fn kmain(boot_arg: usize) -> ! {
    kprintln!("==========================================");
    kprintln!("  Lucid Kernel v0.2.0 ({})", arch::ARCH_NAME);
    kprintln!("  Multi-ABI: Lucid | Linux | Darwin");
    kprintln!("==========================================");

    arch::report_boot_state(boot_arg);
    arch::init_arch();
    core::task::init();

    // Verify PMM page allocation & deallocation
    let page = mm::alloc_page().expect("PMM alloc_page failed");
    let (free_after_alloc, total) = mm::stats();
    assert!(mm::free_page(page));
    kprintln!(
        "[PASS] PMM Frame Alloc   : page={:#x} ({}/{} pages free)",
        page, free_after_alloc, total
    );

    // Verify Mach-style IPC port send/recv round-trip
    let port = core::ipc::port_allocate(0).expect("IPC port_allocate failed");
    let mut msg = core::ipc::IpcMessage::empty();
    msg.header.msgh_id = 0x1337;
    msg.payload_len = 5;
    msg.payload[..5].copy_from_slice(b"LUCID");
    core::ipc::msg_send(port, msg).expect("IPC msg_send failed");
    let rx = core::ipc::msg_recv(port).expect("IPC msg_recv failed");
    assert_eq!(rx.header.msgh_id, 0x1337);
    kprintln!(
        "[PASS] Mach IPC Port     : port={} msgh_id={:#x} payload={}",
        port,
        rx.header.msgh_id,
        ::core::str::from_utf8(&rx.payload[..rx.payload_len]).unwrap_or("?")
    );

    // Verify Mach-O 64-bit & ELF64 personality detection
    let fake_macho = [0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0x00, 0x00, 0x01];
    let fake_elf = [0x7f, b'E', b'L', b'F'];
    assert_eq!(loader::detect_personality(&fake_macho), Some(abi::Personality::Darwin));
    assert_eq!(loader::detect_personality(&fake_elf), Some(abi::Personality::Linux));
    kprintln!("[PASS] Binary Loader     : Mach-O 64 -> Darwin, ELF64 -> Linux");

    // Spawn a Lucid Darwin init task (PID 1)
    let init_pid = core::task::spawn(abi::Personality::Darwin).expect("spawn init failed");
    kprintln!("[PASS] Task Manager      : spawned Lucid Darwin init (pid={})", init_pid);

    // Execute live hardware ABI traps (Darwin svc #0x80 + Linux svc #0)
    arch::run_abi_selftest();

    kprintln!("[boot] Lucid Kernel v0.2.0 ready for Lucid Darwin bring-up. Halting CPU0.");
    arch::halt_forever()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    kprintln!("\n[PANIC] {}", info);
    arch::halt_forever()
}
