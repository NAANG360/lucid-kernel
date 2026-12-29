//! # Unified Device & Driver Framework (`drivers`)
//!
//! Central driver registry and hardware bring-up manager for Lucid Kernel.
//! Organizes every common desktop, workstation, mobile, and virtualized
//! peripheral class behind clean, documented subsystems:
//!
//! - [`bus`]         — PCIe ECAM, VirtIO-MMIO live prober, DTB/ACPI hooks
//! - [`irq`]         — ARM GICv2/v3, x86_64 APIC/IOAPIC, PL031 / CMOS RTC
//! - [`storage`]     — VirtIO-Blk, NVMe, AHCI/SATA, SDHCI/eMMC, UFS
//! - [`net`]         — VirtIO-Net, Intel e1000e, Realtek RTL8169, USB-CDC, Wi-Fi 802.11
//! - [`hid`]         — VirtIO-Input, PS/2 i8042, USB HID, I2C Multitouch
//! - [`usb`]         — xHCI (USB 3.x), EHCI (USB 2.0), DWC3 OTG, I2C, SPI, GPIO, PWM
//! - [`audio`]       — Intel HDA, VirtIO-Sound, I2S / ASoC PCM
//! - [`gpu`]         — QEMU ramfb, VirtIO-GPU, GOP/SimpleFB, DRM/KMS core
//! - [`power`]       — ARM PSCI, ACPI PM, PMIC/Battery, Thermal, Backlight, IMU
//! - [`peripherals`] — Serial (PL011/16550A/GENI), Bluetooth HCI, CSI-2 Camera, DMA, RNG

pub mod audio;
pub mod bus;
pub mod gpu;
pub mod hid;
pub mod hp_bw094au;
pub mod irq;
pub mod net;
pub mod peripherals;
pub mod power;
pub mod storage;
pub mod bluetooth;
pub mod extra;
pub mod usb;
pub mod wifi;

use crate::kernel::sync::SpinLock;

/// Maximum number of registered device/driver entries in the core device tree.
pub const MAX_DEVICES: usize = 256;

/// High-level hardware subsystem class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverClass {
    Bus,
    Interrupt,
    ClockRtc,
    Serial,
    Display,
    Storage,
    Network,
    Wireless,
    Input,
    Usb,
    Audio,
    Power,
    Sensor,
    Camera,
    Dma,
    CryptoRng,
    Bluetooth,
    Security,
    Filesystem,
}

/// Bus / attachment mechanism for a driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusKind {
    Mmio,
    VirtioMmio,
    Pcie,
    Usb,
    I2c,
    Spi,
    Platform,
    PortIo,
}

/// Runtime lifecycle state of a driver instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverState {
    /// Hardware probed and actively driving live MMIO/registers.
    Live,
    /// Driver compiled in, bound to subsystem, awaiting hotplug/bus match.
    Standby,
}

/// Descriptor stored in Lucid's global device registry (`gsh drivers` / `lsdev`).
#[derive(Debug, Clone, Copy)]
pub struct DeviceEntry {
    pub active: bool,
    pub name: &'static str,
    pub class: DriverClass,
    pub bus: BusKind,
    pub state: DriverState,
    pub base_addr: usize,
    pub irq: u16,
}

impl DeviceEntry {
    const fn empty() -> Self {
        Self {
            active: false,
            name: "",
            class: DriverClass::Bus,
            bus: BusKind::Platform,
            state: DriverState::Standby,
            base_addr: 0,
            irq: 0,
        }
    }
}

static DEVICE_TABLE: SpinLock<[DeviceEntry; MAX_DEVICES]> =
    SpinLock::new([DeviceEntry::empty(); MAX_DEVICES]);

/// Register a hardware or standby driver in the global Lucid device table.
pub fn register(
    name: &'static str,
    class: DriverClass,
    bus: BusKind,
    state: DriverState,
    base_addr: usize,
    irq: u16,
) -> bool {
    let mut table = DEVICE_TABLE.lock();
    for slot in table.iter_mut() {
        if !slot.active {
            *slot = DeviceEntry {
                active: true,
                name,
                class,
                bus,
                state,
                base_addr,
                irq,
            };
            return true;
        }
    }
    false
}

/// Return a lock-free snapshot of all registered drivers for `gsh drivers`.
pub fn snapshot() -> [DeviceEntry; MAX_DEVICES] {
    *DEVICE_TABLE.lock()
}

/// Return `(live_count, total_registered)` driver statistics.
pub fn counts() -> (usize, usize) {
    let table = DEVICE_TABLE.lock();
    let mut live = 0usize;
    let mut total = 0usize;
    for d in table.iter() {
        if d.active {
            total += 1;
            if d.state == DriverState::Live {
                live += 1;
            }
        }
    }
    (live, total)
}

/// Initialize and probe all core hardware driver subsystems.
pub fn init_all() {
    bus::init();
    irq::init();
    peripherals::init();
    gpu::init();
    storage::init();
    net::init();
    wifi::init();
    bluetooth::init();
    hid::init();
    usb::init();
    hp_bw094au::init();
    audio::init();
    power::init();
    extra::init();

    let (live, total) = counts();
    crate::kprintln!(
        "[PASS] Driver Stack      : {} registered ({} live hardware, {} standby)",
        total,
        live,
        total - live
    );
}
