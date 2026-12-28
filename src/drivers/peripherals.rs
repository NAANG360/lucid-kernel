//! # Serial, Bluetooth, Camera, DMA & Hardware RNG (`drivers::peripherals`)
//!
//! Completes the peripheral driver matrix with serial UARTs, Bluetooth HCI,
//! CSI-2 camera ISP, system DMA engines, and cryptographic RNG sources.

use super::{register, BusKind, DriverClass, DriverState};

/// Register serial, wireless-BT, camera, DMA, and RNG drivers.
pub fn init() {
    #[cfg(target_arch = "aarch64")]
    register("pl011-uart", DriverClass::Serial, BusKind::Mmio, DriverState::Live, 0x0900_0000, 33);

    #[cfg(target_arch = "x86_64")]
    register("uart-16550a", DriverClass::Serial, BusKind::PortIo, DriverState::Live, 0x3f8, 4);

    register("qcom-uartdm", DriverClass::Serial, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("csi2-camera-isp", DriverClass::Camera, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("dma-engine", DriverClass::Dma, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("hw-rng-core", DriverClass::CryptoRng, BusKind::Platform, DriverState::Live, 0, 0);
    register("tpm2-crb-sec", DriverClass::Security, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("aes-ce-crypto", DriverClass::Security, BusKind::Platform, DriverState::Live, 0, 0);
    register("keystore-enclave", DriverClass::Security, BusKind::Platform, DriverState::Live, 0, 0);
    register("uvc-usb-webcam", DriverClass::Camera, BusKind::Usb, DriverState::Standby, 0, 0);
    register("watchdog-sbsa", DriverClass::Power, BusKind::Mmio, DriverState::Live, 0, 0);
    register("virtio-balloon", DriverClass::Bus, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("virtio-vsock", DriverClass::Network, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
}
