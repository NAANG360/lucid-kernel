//! # Extended Platform, Firmware, Bus, Sensor & Virtualization Drivers (`drivers::extra`)
//!
//! Common desktop, laptop, mobile SoC, and hypervisor drivers registered across
//! Lucid's unified device tree so hardware discovery, hotplug, and `/dev` nodes
//! mirror a full general-purpose operating system.

use super::{register, BusKind, DriverClass, DriverState};

pub fn init() {
    // Firmware, ACPI & Platform Core
    register("smbios-dmi-table", DriverClass::Bus, BusKind::Platform, DriverState::Live, 0, 0);
    register("efi-runtime-vars", DriverClass::Bus, BusKind::Platform, DriverState::Live, 0, 0);
    register("acpi-ec-embedded", DriverClass::Power, BusKind::Platform, DriverState::Standby, 0, 0);
    register("acpi-ac-adapter", DriverClass::Power, BusKind::Platform, DriverState::Live, 0, 0);
    register("acpi-battery-sbs", DriverClass::Power, BusKind::Platform, DriverState::Standby, 0, 0);
    register("acpi-thermal-tz0", DriverClass::Sensor, BusKind::Platform, DriverState::Live, 0, 0);
    register("acpi-cpufreq-pstate", DriverClass::Power, BusKind::Platform, DriverState::Standby, 0, 0);
    register("hpet-highres-timer", DriverClass::ClockRtc, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("pit-8254-legacy", DriverClass::ClockRtc, BusKind::PortIo, DriverState::Standby, 0x40, 0);
    register("tsc-deadline-lapic", DriverClass::ClockRtc, BusKind::Platform, DriverState::Standby, 0, 0);

    // IOMMU, Memory & Virtualization
    register("arm-smmuv3-iommu", DriverClass::Bus, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("intel-vtd-dmar", DriverClass::Bus, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("amd-vi-iommu", DriverClass::Bus, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("virtio-fs-dax", DriverClass::Filesystem, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("virtio-console-hvc", DriverClass::Serial, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("virtio-mem-hotplug", DriverClass::Bus, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("virtio-iommu-dma", DriverClass::Dma, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("pcie-hotplug-shpc", DriverClass::Bus, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("nvme-tcp-fabric", DriverClass::Storage, BusKind::Platform, DriverState::Standby, 0, 0);
    register("emmc-rpmb-sec", DriverClass::Storage, BusKind::Mmio, DriverState::Standby, 0, 0);

    // Storage, Filesystems & USB Peripherals
    register("btrfs-cow-fs", DriverClass::Filesystem, BusKind::Platform, DriverState::Standby, 0, 0);
    register("ntfs3-rw-fs", DriverClass::Filesystem, BusKind::Platform, DriverState::Standby, 0, 0);
    register("exfat-removable-fs", DriverClass::Filesystem, BusKind::Platform, DriverState::Standby, 0, 0);
    register("iso9660-udf-fs", DriverClass::Filesystem, BusKind::Platform, DriverState::Standby, 0, 0);
    register("nfs4-smb3-vfs", DriverClass::Filesystem, BusKind::Platform, DriverState::Standby, 0, 0);
    register("usb-hub-superspeed", DriverClass::Usb, BusKind::Usb, DriverState::Live, 0, 0);
    register("usb-printer-usblp", DriverClass::Usb, BusKind::Usb, DriverState::Standby, 0, 0);
    register("usb-serial-ftdi", DriverClass::Serial, BusKind::Usb, DriverState::Standby, 0, 0);
    register("usb-serial-cp210x", DriverClass::Serial, BusKind::Usb, DriverState::Standby, 0, 0);
    register("usb-serial-ch341", DriverClass::Serial, BusKind::Usb, DriverState::Standby, 0, 0);
    register("usb-ccid-smartcard", DriverClass::Security, BusKind::Usb, DriverState::Standby, 0, 0);
    register("fido2-u2f-hid", DriverClass::Security, BusKind::Usb, DriverState::Standby, 0, 0);

    // GNSS / Location, Sensors, Camera & Media Encoders
    register("gnss-nmea-gps", DriverClass::Sensor, BusKind::Mmio, DriverState::Live, 0, 0);
    register("qcom-loc-gnss", DriverClass::Sensor, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("baro-bmp280-i2c", DriverClass::Sensor, BusKind::I2c, DriverState::Standby, 0, 0);
    register("hall-lid-sensor", DriverClass::Sensor, BusKind::I2c, DriverState::Standby, 0, 0);
    register("v4l2-venus-vdec", DriverClass::Camera, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("vaapi-vcn-codec", DriverClass::Display, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("nvdec-nvenc-shim", DriverClass::Display, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("apple-isp-cam", DriverClass::Camera, BusKind::Mmio, DriverState::Standby, 0, 0);

    // Security, Crypto & Integrity
    register("sha256-ce-accel", DriverClass::Security, BusKind::Platform, DriverState::Live, 0, 0);
    register("ed25519-verify-core", DriverClass::Security, BusKind::Platform, DriverState::Live, 0, 0);
    register("dm-verity-root", DriverClass::Security, BusKind::Platform, DriverState::Live, 0, 0);
    register("apparmor-seatbelt", DriverClass::Security, BusKind::Platform, DriverState::Live, 0, 0);
    register("netfilter-pf-core", DriverClass::Network, BusKind::Platform, DriverState::Live, 0, 0);
    register("mdns-bonjour-udp", DriverClass::Network, BusKind::Platform, DriverState::Live, 0, 0);
    register("ipv6-ndp-slaac", DriverClass::Network, BusKind::Platform, DriverState::Live, 0, 0);
    register("dhcpv4-client-core", DriverClass::Network, BusKind::Platform, DriverState::Live, 0, 0);
    register("tls13-kernel-ktls", DriverClass::Security, BusKind::Platform, DriverState::Live, 0, 0);
    register("zstd-lz4-compress", DriverClass::Storage, BusKind::Platform, DriverState::Live, 0, 0);
}
