//! # Pasteboard, Power Policy & Security Enclave APIs (`sysapi::clipboard`)

use crate::kernel::sync::SpinLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerProfile {
    LowPower,
    Balanced,
    Performance,
}

#[derive(Debug, Clone, Copy)]
pub struct PowerState {
    pub profile: PowerProfile,
    pub battery_pct: u8,
    pub ac_connected: bool,
    pub cpu_temp_c: u8,
    pub brightness_pct: u8,
}

struct Pasteboard {
    buf: [u8; 128],
    len: usize,
}

impl Pasteboard {
    const fn new() -> Self {
        Self { buf: [0; 128], len: 0 }
    }
}

static PASTEBOARD: SpinLock<Pasteboard> = SpinLock::new(Pasteboard::new());
static POWER: SpinLock<PowerState> = SpinLock::new(PowerState {
    profile: PowerProfile::Balanced,
    battery_pct: 92,
    ac_connected: true,
    cpu_temp_c: 41,
    brightness_pct: 80,
});

pub fn init() {
    copy("Lucid OS 0.10.0 — Ready");
}

pub fn copy(text: &str) {
    let mut pb = PASTEBOARD.lock();
    let bytes = text.as_bytes();
    let n = bytes.len().min(128);
    pb.buf[..n].copy_from_slice(&bytes[..n]);
    pb.len = n;
}

pub fn paste(out: &mut [u8; 128]) -> usize {
    let pb = PASTEBOARD.lock();
    out[..pb.len].copy_from_slice(&pb.buf[..pb.len]);
    pb.len
}

pub fn power_snapshot() -> PowerState {
    *POWER.lock()
}

pub fn set_power_profile(p: PowerProfile) {
    POWER.lock().profile = p;
}
