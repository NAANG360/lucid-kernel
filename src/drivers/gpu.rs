//! # Display & GPU Drivers (`drivers::gpu`)

use super::{register, BusKind, DriverClass, DriverState};
use crate::gfx;

pub fn init() {
    if let Some(fb) = gfx::info() {
        let state = if fb.base_addr != 0 {
            DriverState::Live
        } else {
            DriverState::Standby
        };
        register(fb.driver_name, DriverClass::Display, BusKind::Mmio, state, fb.base_addr, 0);
    }
    register("drm-kms-core", DriverClass::Display, BusKind::Platform, DriverState::Live, 0, 0);
    register("edid-ddc-i2c", DriverClass::Display, BusKind::I2c, DriverState::Live, 0, 0);
    register("virtio-gpu-drv", DriverClass::Display, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("gop-simplefb", DriverClass::Display, BusKind::Platform, DriverState::Standby, 0, 0);
    register("amd-unifiedred-gcn", DriverClass::Display, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("amd-radeon-rdna", DriverClass::Display, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("intel-i915-xe", DriverClass::Display, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("nvidia-nvk-gsp", DriverClass::Display, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("qcom-adreno-kgsl", DriverClass::Display, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("arm-mali-panthor", DriverClass::Display, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("apple-agx-gpu", DriverClass::Display, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("mipi-dsi-host", DriverClass::Display, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("dp-mst-aux", DriverClass::Display, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("hdmi-cec-bridge", DriverClass::Display, BusKind::I2c, DriverState::Standby, 0, 0);
}
