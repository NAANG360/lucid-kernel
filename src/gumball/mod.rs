//! # Gumball PID 1 (`gumballd`)
//!
//! Lucid's native init supervisor. Registers the root IPC bootstrap port,
//! loads native `.lkx` kernel extensions first, and initializes optional
//! compatibility loaders (`.ko` / `.kext`) on demand.

pub mod shell;

use crate::abi::Personality;
use crate::kernel::{ipc, task};
use crate::kmod::{self, lucid_lkx::LKX_MAGIC, ModuleFormat};
use crate::kpi;
use crate::loader::{
    self, UserspaceKind, ET_DYN, LBIN_MAGIC, LLIB_MAGIC, MH_DYLIB, MH_KEXT_BUNDLE, MH_MAGIC_64,
};

/// Bootstrap Gumball PID 1 (`gumballd`), native `.lkx` drivers, and compat loaders.
pub fn bootstrap_pid1() {
    let pid = task::spawn("gumballd", Personality::Lucid).expect("failed to spawn gumballd PID 1");
    let _sh_pid = task::spawn("gsh", Personality::Lucid).expect("failed to spawn gsh");
    let bootstrap_port = task::bootstrap_port();

    crate::kprintln!("------------------------------------------");
    crate::kprintln!("  Gumball PID 1 (gumballd) online [pid={}]", pid);
    crate::kprintln!("  IPC bootstrap port  : {}", bootstrap_port);
    crate::kprintln!("------------------------------------------");

    // 1. Register Gumball root service on the IPC bootstrap port
    let mut reg_msg = ipc::IpcMessage::empty();
    reg_msg.header.msgh_id = 0x4742_0001;
    let svc_name = b"org.lucid.gumball.bootstrap";
    reg_msg.payload_len = svc_name.len();
    reg_msg.payload[..svc_name.len()].copy_from_slice(svc_name);
    ipc::msg_send(bootstrap_port, reg_msg).expect("gumball bootstrap send failed");
    let rx = ipc::msg_recv(bootstrap_port).expect("gumball bootstrap recv failed");
    crate::kprintln!(
        "[PASS] Gumball Bootstrap : registered '{}'",
        core::str::from_utf8(&rx.payload[..rx.payload_len]).unwrap_or("?")
    );

    // 2. Load a native Lucid Kernel Extension (.lkx) via native Lucid KPI
    let mut native_lkx = [0u8; 24];
    native_lkx[0..4].copy_from_slice(&LKX_MAGIC);
    native_lkx[4..6].copy_from_slice(&1u16.to_le_bytes()); // ABI v1
    native_lkx[6..8].copy_from_slice(&1u16.to_le_bytes()); // AArch64
    let lkx_fmt = kmod::load_module(
        "lucid_fb.lkx",
        &native_lkx,
        &["lucid_log", "lucid_alloc_page", "lucid_free_page", "lucid_register_device"],
    )
    .expect("failed to load native .lkx");
    assert_eq!(lkx_fmt, ModuleFormat::LucidLkx);
    unsafe {
        kpi::lucid::lucid_log(b"lucid_fb.lkx init() OK\0".as_ptr());
        kpi::lucid::lucid_register_device(b"lucid-display0\0".as_ptr());
    }

    // 3. Verify native userspace binary & library classification (.lbin + .llib)
    assert_eq!(loader::classify_userspace(&LBIN_MAGIC), Some(UserspaceKind::LucidExecutable));
    assert_eq!(loader::classify_userspace(&LLIB_MAGIC), Some(UserspaceKind::LucidSharedLibrary));
    crate::kprintln!("[PASS] Native Loader     : .lbin + .llib + .lkx ready");

    // 4. Initialize optional compatibility layers (Linux .ko/.so + Darwin .kext/.dylib)
    let mut compat_ko = [0u8; 64];
    compat_ko[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
    compat_ko[4] = 2;
    compat_ko[16..18].copy_from_slice(&1u16.to_le_bytes());
    compat_ko[18..20].copy_from_slice(&183u16.to_le_bytes());
    compat_ko[60..62].copy_from_slice(&4u16.to_le_bytes());
    let ko_fmt = kmod::load_module("virtio_net.ko", &compat_ko, &["printk", "kmalloc", "kfree"])
        .expect("failed to load compat .ko");
    assert_eq!(ko_fmt, ModuleFormat::LinuxKo);
    unsafe {
        kpi::linux::printk(b"virtio_net.ko compat init OK\0".as_ptr());
    }

    let mut compat_kext = [0u8; 32];
    compat_kext[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
    compat_kext[4..8].copy_from_slice(&0x0100_000cu32.to_le_bytes());
    compat_kext[12..16].copy_from_slice(&MH_KEXT_BUNDLE.to_le_bytes());
    let kext_fmt = kmod::load_module(
        "UnifiedRed.kext",
        &compat_kext,
        &["_IOLog", "_IOMalloc", "_IOFree", "_IOService_register"],
    )
    .expect("failed to load compat .kext");
    assert_eq!(kext_fmt, ModuleFormat::DarwinKext);
    unsafe {
        kpi::darwin::_IOLog(b"UnifiedRed.kext compat start OK\0".as_ptr());
    }

    let mut fake_so = [0u8; 24];
    fake_so[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
    fake_so[16..18].copy_from_slice(&ET_DYN.to_le_bytes());
    assert_eq!(loader::classify_userspace(&fake_so), Some(UserspaceKind::LinuxSharedObject));

    let mut fake_dylib = [0u8; 32];
    fake_dylib[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
    fake_dylib[12..16].copy_from_slice(&MH_DYLIB.to_le_bytes());
    assert_eq!(loader::classify_userspace(&fake_dylib), Some(UserspaceKind::DarwinDylib));
}
