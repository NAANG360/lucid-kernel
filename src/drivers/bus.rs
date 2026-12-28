//! # System Bus Enumeration (`drivers::bus`)
//!
//! Probes live VirtIO-MMIO transport slots on AArch64 QEMU `virt`
//! (`0x0a00_0000..0x0a00_3e00`) and registers PCIe ECAM, DTB, and ACPI bus
//! frameworks for desktop and mobile platforms.

use super::{register, BusKind, DriverClass, DriverState};

#[cfg(target_arch = "aarch64")]
const VIRTIO_MMIO_BASE: usize = 0x0a00_0000;
#[cfg(target_arch = "aarch64")]
const VIRTIO_MMIO_STRIDE: usize = 0x200;
#[cfg(target_arch = "aarch64")]
const VIRTIO_MMIO_SLOTS: usize = 32;
#[cfg(target_arch = "aarch64")]
const VIRTIO_MAGIC: u32 = 0x7472_6976; // "virt"

/// Probe VirtIO-MMIO slots (AArch64) and register core system bus drivers.
pub fn init() {
    register("pcie-ecam", DriverClass::Bus, BusKind::Pcie, DriverState::Standby, 0x4010_0000_00, 0);
    register("acpi-dtb-bus", DriverClass::Bus, BusKind::Platform, DriverState::Live, 0, 0);

    #[cfg(target_arch = "aarch64")]
    probe_virtio_mmio();
}

#[cfg(target_arch = "aarch64")]
fn probe_virtio_mmio() {
    for slot in 0..VIRTIO_MMIO_SLOTS {
        let base = VIRTIO_MMIO_BASE + slot * VIRTIO_MMIO_STRIDE;
        let magic = unsafe { core::ptr::read_volatile(base as *const u32) };
        if magic != VIRTIO_MAGIC {
            continue;
        }
        let dev_id = unsafe { core::ptr::read_volatile((base + 0x08) as *const u32) };
        if dev_id == 0 {
            continue;
        }
        let irq = (48 + slot) as u16;
        match dev_id {
            1 => { register("virtio-net", DriverClass::Network, BusKind::VirtioMmio, DriverState::Live, base, irq); }
            2 => { register("virtio-blk", DriverClass::Storage, BusKind::VirtioMmio, DriverState::Live, base, irq); }
            3 => { register("virtio-console", DriverClass::Serial, BusKind::VirtioMmio, DriverState::Live, base, irq); }
            4 => { register("virtio-rng", DriverClass::CryptoRng, BusKind::VirtioMmio, DriverState::Live, base, irq); }
            16 => { register("virtio-gpu", DriverClass::Display, BusKind::VirtioMmio, DriverState::Live, base, irq); }
            18 => { register("virtio-input", DriverClass::Input, BusKind::VirtioMmio, DriverState::Live, base, irq); }
            25 => { register("virtio-snd", DriverClass::Audio, BusKind::VirtioMmio, DriverState::Live, base, irq); }
            _ => { register("virtio-dev", DriverClass::Bus, BusKind::VirtioMmio, DriverState::Live, base, irq); }
        }
    }
}
