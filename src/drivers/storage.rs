//! # Block Storage Drivers (`drivers::storage`)
//!
//! Unified block-device interface and driver registrations covering all common
//! desktop, server, virtualized, and mobile flash storage controllers:
//! - **VirtIO-Blk** (QEMU / KVM paravirtual block)
//! - **NVMe** (PCIe Gen3/Gen4/Gen5 SSDs)
//! - **AHCI / SATA** (Legacy & desktop SATA drives)
//! - **SDHCI / eMMC** (SD cards & embedded flash)
//! - **UFS** (Modern mobile flash storage)

use super::{register, BusKind, DriverClass, DriverState};

/// Common block device contract implemented by Lucid storage drivers.
pub trait BlockDevice {
    fn name(&self) -> &'static str;
    fn sector_size(&self) -> usize;
    fn sector_count(&self) -> u64;
    fn read_sector(&self, lba: u64, buf: &mut [u8]) -> Result<(), &'static str>;
    fn write_sector(&self, lba: u64, buf: &[u8]) -> Result<(), &'static str>;
}

/// Register the core storage driver stack.
pub fn init() {
    register("nvme-pcie", DriverClass::Storage, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("ahci-sata", DriverClass::Storage, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("sdhci-emmc", DriverClass::Storage, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("ufs-hci", DriverClass::Storage, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("virtio-blk-drv", DriverClass::Storage, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("virtio-scsi-drv", DriverClass::Storage, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("usb-uas-storage", DriverClass::Storage, BusKind::Usb, DriverState::Standby, 0, 0);
    register("dm-crypt-luks", DriverClass::Storage, BusKind::Platform, DriverState::Standby, 0, 0);
    register("zram-swap-blk", DriverClass::Storage, BusKind::Platform, DriverState::Live, 0, 0);
    register("ramfs-root-fs", DriverClass::Filesystem, BusKind::Platform, DriverState::Live, 0, 0);
    register("ext4-fs-drv", DriverClass::Filesystem, BusKind::Platform, DriverState::Standby, 0, 0);
    register("fat32-vfat-fs", DriverClass::Filesystem, BusKind::Platform, DriverState::Standby, 0, 0);
    register("apfs-ro-compat", DriverClass::Filesystem, BusKind::Platform, DriverState::Standby, 0, 0);
    register("squashfs-lz4", DriverClass::Filesystem, BusKind::Platform, DriverState::Standby, 0, 0);
}
