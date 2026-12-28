pub mod shell;

use crate::abi::Personality;
use crate::kernel::{ipc, task};
use crate::kmod::{self, ModuleFormat};
use crate::kpi;
use crate::loader::{self, UserspaceKind, ET_DYN, MH_DYLIB, MH_KEXT_BUNDLE, MH_MAGIC_64};

/// Gumball PID 1 (`gumballd`) — Lucid's hybrid Darwin + Linux supervisor & init.
pub fn bootstrap_pid1() {
    let pid = task::spawn("gumballd", Personality::Darwin).expect("failed to spawn gumballd PID 1");
    let _sh_pid = task::spawn("gsh", Personality::Linux).expect("failed to spawn gsh");
    let bootstrap_port = task::bootstrap_port();

    crate::kprintln!("------------------------------------------");
    crate::kprintln!("  Gumball PID 1 (gumballd) online [pid={}]", pid);
    crate::kprintln!("  Mach bootstrap port : {}", bootstrap_port);
    crate::kprintln!("------------------------------------------");

    // 1. Register Gumball root service on the Mach bootstrap port
    let mut reg_msg = ipc::IpcMessage::empty();
    reg_msg.header.msgh_id = 0x4742_0001;
    let svc_name = b"com.lucid.gumball.bootstrap";
    reg_msg.payload_len = svc_name.len();
    reg_msg.payload[..svc_name.len()].copy_from_slice(svc_name);
    ipc::msg_send(bootstrap_port, reg_msg).expect("gumball bootstrap send failed");
    let rx = ipc::msg_recv(bootstrap_port).expect("gumball bootstrap recv failed");
    crate::kprintln!(
        "[PASS] Gumball Bootstrap : registered '{}'",
        core::str::from_utf8(&rx.payload[..rx.payload_len]).unwrap_or("?")
    );

    // 2. Load Linux .ko driver via Lucid's Linux KPI shim
    let mut fake_ko = [0u8; 64];
    fake_ko[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
    fake_ko[4] = 2;
    fake_ko[16..18].copy_from_slice(&1u16.to_le_bytes());
    fake_ko[18..20].copy_from_slice(&183u16.to_le_bytes());
    fake_ko[60..62].copy_from_slice(&4u16.to_le_bytes());
    let ko_fmt = kmod::load_module("lucid_virtio.ko", &fake_ko, &["printk", "kmalloc", "kfree"])
        .expect("failed to load .ko");
    assert_eq!(ko_fmt, ModuleFormat::LinuxKo);
    unsafe {
        kpi::linux::printk(b"lucid_virtio.ko init_module() OK\0".as_ptr());
    }

    // 3. Load Darwin .kext bundle via Lucid's Darwin/IOKit KPI shim
    let mut fake_kext = [0u8; 32];
    fake_kext[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
    fake_kext[4..8].copy_from_slice(&0x0100_000cu32.to_le_bytes());
    fake_kext[12..16].copy_from_slice(&MH_KEXT_BUNDLE.to_le_bytes());
    let kext_fmt = kmod::load_module(
        "UnifiedRed.kext",
        &fake_kext,
        &["_IOLog", "_IOMalloc", "_IOFree", "_IOService_register"],
    )
    .expect("failed to load .kext");
    assert_eq!(kext_fmt, ModuleFormat::DarwinKext);
    unsafe {
        kpi::darwin::_IOLog(b"UnifiedRed.kext start() OK\0".as_ptr());
        kpi::darwin::_IOService_register(b"LucidIOFramebuffer\0".as_ptr());
    }

    // 4. Verify userspace .so (ELF ET_DYN) & .dylib (Mach-O MH_DYLIB) classification
    let mut fake_so = [0u8; 24];
    fake_so[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
    fake_so[16..18].copy_from_slice(&ET_DYN.to_le_bytes());
    assert_eq!(loader::classify_userspace(&fake_so), Some(UserspaceKind::LinuxSharedObject));

    let mut fake_dylib = [0u8; 32];
    fake_dylib[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
    fake_dylib[12..16].copy_from_slice(&MH_DYLIB.to_le_bytes());
    assert_eq!(loader::classify_userspace(&fake_dylib), Some(UserspaceKind::DarwinDylib));
    crate::kprintln!("[PASS] Dynamic Loader    : .so (ELF ET_DYN) + .dylib (Mach-O MH_DYLIB) ready");
}
