//! # Display & GPU Drivers (`drivers::gpu`)
//!
//! Registers the active framebuffer driver (`qemu-ramfb` when live) alongside
//! desktop, virtualized, and mobile GPU/display backends:
//! - **QEMU `ramfb`** (Live 1280x720 XRGB8888)
//! - **VirtIO-GPU** (2D/3D paravirtual GPU)
//! - **UEFI GOP / SimpleFB** (Firmware linear framebuffer)
//! - **DRM/KMS Modeset Core** (Intel/AMD/Adreno/Mali display pipeline hook)

use super::{register, BusKind, DriverClass, DriverState};
use crate::gfx;

/// Register display and GPU drivers.
pub fn init() {
    if let Some(fb) = gfx::info() {
        let state = if fb.base_addr != 0 {
            DriverState::Live
        } else {
            DriverState::Standby
        };
        register(fb.driver_name, DriverClass::Display, BusKind::Mmio, state, fb.base_addr, 0);
    }
    register("virtio-gpu-drv", DriverClass::Display, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("gop-simplefb", DriverClass::Display, BusKind::Platform, DriverState::Standby, 0, 0);
    register("drm-kms-core", DriverClass::Display, BusKind::Pcie, DriverState::Standby, 0, 0);
}
