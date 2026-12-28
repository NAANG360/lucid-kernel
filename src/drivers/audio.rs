//! # Audio & PCM Drivers (`drivers::audio`)
//!
//! Digital audio output/capture driver stack:
//! - **Intel HDA** (High Definition Audio — standard PC/laptop codec bus)
//! - **VirtIO-Sound** (QEMU / KVM paravirtual PCM)
//! - **I2S / ASoC** (Mobile & embedded speaker/microphone codecs)

use super::{register, BusKind, DriverClass, DriverState};

/// PCM stream configuration.
#[derive(Debug, Clone, Copy)]
pub struct PcmFormat {
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub bits_per_sample: u8,
}

/// Register audio hardware drivers.
pub fn init() {
    register("intel-hda", DriverClass::Audio, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("virtio-snd-drv", DriverClass::Audio, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("i2s-asoc-pcm", DriverClass::Audio, BusKind::Mmio, DriverState::Standby, 0, 0);
}
