//! # HP 15-bw094au Hardware Platform & Live x86_64 PCIe Prober (`drivers::hp_bw094au`)
//!
//! Full bare-metal hardware driver table and live PCI configuration-space
//! prober (`0xCF8`/`0xCFC`) targeting the **HP 15-bw094au** (AMD A9-9420 Stoney Ridge):
//! - **GPU:** AMD Radeon R5 Stoney Ridge (`1002:98e4`) + Limine UEFI GOP (`1366x768`)
//! - **Audio:** AMD FCH Azalia HDA (`1022:157a`), AMD Stoney HDMI Audio (`1002:15b3`),
//!   Realtek ALC282 / ALC3227 codec, plus QEMU Intel ICH6/ICH9 HDA (`8086:2668`/`293e`)
//! - **Wi-Fi / BT:** Realtek RTL8723DE 802.11b/g/n PCIe (`10ec:d723`) + BT 4.0 USB (`0bda:b009`)
//! - **Ethernet:** Realtek RTL8111/8168/8411 (RTL8111HSH) GbE (`10ec:8168`)
//! - **Storage:** AMD FCH SATA AHCI (`1022:7901` / `7904`) + Realtek RTS5229 SD (`10ec:5229`)
//! - **USB:** AMD FCH USB 3.0 xHCI (`1022:7914`) + USB 2.0 EHCI (`1022:7908`)
//! - **Chipset / Input:** AMD Stoney Root Complex (`1022:1576`), FCH SMBus (`1022:790b`),
//!   FCH LPC (`1022:790e`), Synaptics PS/2 Touchpad, HP TrueVision UVC Webcam, HP WMI.

use super::{audio, register, BusKind, DriverClass, DriverState};

#[cfg(target_arch = "x86_64")]
const PCI_CFG_ADDR: u16 = 0x0CF8;
#[cfg(target_arch = "x86_64")]
const PCI_CFG_DATA: u16 = 0x0CFC;

#[cfg(target_arch = "x86_64")]
pub fn pci_read_u32(bus: u8, dev: u8, func: u8, offset: u8) -> u32 {
    let addr: u32 = 0x8000_0000
        | ((bus as u32) << 16)
        | (((dev & 0x1F) as u32) << 11)
        | (((func & 0x07) as u32) << 8)
        | ((offset & 0xFC) as u32);
    unsafe {
        crate::arch::outl(PCI_CFG_ADDR, addr);
        crate::arch::inl(PCI_CFG_DATA)
    }
}


#[cfg(target_arch = "x86_64")]
pub fn pci_write_u32(bus: u8, dev: u8, func: u8, offset: u8, val: u32) {
    let addr: u32 = 0x8000_0000
        | ((bus as u32) << 16)
        | (((dev & 0x1F) as u32) << 11)
        | (((func & 0x07) as u32) << 8)
        | ((offset & 0xFC) as u32);
    unsafe {
        crate::arch::outl(PCI_CFG_ADDR, addr);
        crate::arch::outl(PCI_CFG_DATA, val);
    }
}

#[cfg(target_arch = "x86_64")]
fn probe_x86_pci_bus() -> usize {
    let mut found = 0usize;
    let mut hda_bar_found: Option<(u64, &'static str)> = None;

    for bus in 0..8u8 {
        for dev in 0..32u8 {
            let id0 = pci_read_u32(bus, dev, 0, 0x00);
            if (id0 & 0xFFFF) == 0xFFFF {
                continue;
            }
            let hdr_type = ((pci_read_u32(bus, dev, 0, 0x0C) >> 16) & 0xFF) as u8;
            let max_fn = if (hdr_type & 0x80) != 0 { 8 } else { 1 };

            for func in 0..max_fn {
                let id = pci_read_u32(bus, dev, func, 0x00);
                let vid = (id & 0xFFFF) as u16;
                let did = ((id >> 16) & 0xFFFF) as u16;
                if vid == 0xFFFF {
                    continue;
                }
                let class_reg = pci_read_u32(bus, dev, func, 0x08);
                let base_cls = ((class_reg >> 24) & 0xFF) as u8;
                let sub_cls = ((class_reg >> 16) & 0xFF) as u8;
                let bar0_raw = pci_read_u32(bus, dev, func, 0x10);
                let bar0_phys = if (bar0_raw & 0x01) == 0 {
                    let lo = (bar0_raw & !0x0F) as u64;
                    if (bar0_raw & 0x06) == 0x04 {
                        let hi = pci_read_u32(bus, dev, func, 0x14) as u64;
                        lo | (hi << 32)
                    } else {
                        lo
                    }
                } else {
                    (bar0_raw & !0x03) as u64
                };
                let irq = (pci_read_u32(bus, dev, func, 0x3C) & 0xFF) as u16;

                let (name, dclass) = match (vid, did) {
                    // HP 15-bw094au (AMD A9-9420 Stoney Ridge) exact PCI IDs
                    (0x1002, 0x98e4) => ("amdgpu-stoney-r5", DriverClass::Display),
                    (0x1002, 0x15b3) => ("amd-stoney-hdmi-hda", DriverClass::Audio),
                    (0x1022, 0x157a) => ("amd-fch-azalia-hda", DriverClass::Audio),
                    (0x1022, 0x1576) => ("amd-stoney-host", DriverClass::Bus),
                    (0x1022, 0x7901) | (0x1022, 0x7904) => ("amd-fch-ahci", DriverClass::Storage),
                    (0x1022, 0x7914) => ("amd-fch-xhci", DriverClass::Usb),
                    (0x1022, 0x7908) => ("amd-fch-ehci", DriverClass::Usb),
                    (0x1022, 0x790b) => ("amd-fch-smbus", DriverClass::Bus),
                    (0x1022, 0x790e) => ("amd-fch-lpc", DriverClass::Bus),
                    (0x10ec, 0xd723) => ("realtek-rtl8723de", DriverClass::Wireless),
                    (0x10ec, 0x8168) => ("realtek-r8168-gbe", DriverClass::Network),
                    (0x10ec, 0x5229) | (0x10ec, 0x522a) => ("realtek-rts5229-sd", DriverClass::Storage),
                    // QEMU x86_64 common hardware
                    (0x8086, 0x2668) | (0x8086, 0x293e) => ("intel-ich-hda", DriverClass::Audio),
                    (0x8086, 0x100e) => ("intel-e1000-pci", DriverClass::Network),
                    (0x10ec, 0x8139) => ("realtek-rtl8139", DriverClass::Network),
                    (0x1234, 0x1111) => ("bochs-vga-pci", DriverClass::Display),
                    (0x1af4, 0x1000) | (0x1af4, 0x1041) => ("virtio-net-pci", DriverClass::Network),
                    (0x1af4, 0x1001) | (0x1af4, 0x1042) => ("virtio-blk-pci", DriverClass::Storage),
                    (0x1af4, 0x1059) => ("virtio-snd-pci", DriverClass::Audio),
                    _ => match (base_cls, sub_cls) {
                        (0x04, 0x03) => ("pci-hda-audio", DriverClass::Audio),
                        (0x02, 0x00) => ("pci-ethernet-nic", DriverClass::Network),
                        (0x02, 0x80) => ("pci-wireless-nic", DriverClass::Wireless),
                        (0x01, 0x06) => ("pci-ahci-sata", DriverClass::Storage),
                        (0x01, 0x08) => ("pci-nvme-ctrl", DriverClass::Storage),
                        (0x03, _) => ("pci-display-gpu", DriverClass::Display),
                        (0x0C, 0x03) => ("pci-usb-hc", DriverClass::Usb),
                        _ => continue,
                    },
                };

                register(name, dclass, BusKind::Pcie, DriverState::Live, bar0_phys as usize, irq);
                found += 1;

                if dclass == DriverClass::Audio && bar0_phys != 0 && hda_bar_found.is_none() {
                    // Enable PCI Memory Space (bit 1) + Bus Master DMA (bit 2)
                    let cmd = pci_read_u32(bus, dev, func, 0x04);
                    pci_write_u32(bus, dev, func, 0x04, cmd | 0x0006);
                    hda_bar_found = Some((bar0_phys, name));
                }
            }
        }
    }

    if let Some((bar_phys, hda_name)) = hda_bar_found {
        audio::attach_hda_controller(bar_phys, hda_name);
    }
    found
}

/// Register the HP 15-bw094au platform driver catalog and run live PCIe discovery on x86_64.
pub fn init() {
    #[cfg(target_arch = "x86_64")]
    {
        let probed = probe_x86_pci_bus();
        crate::kprintln!("[PASS] x86_64 PCIe Bus   : {} live hardware devices enumerated", probed);
        register("ps2-i8042-kbd", DriverClass::Input, BusKind::PortIo, DriverState::Live, 0x60, 1);
    }

    // HP 15-bw094au board-specific standby drivers (bound automatically on hardware match)
    register("amdgpu-stoney-r5", DriverClass::Display, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("amd-fch-azalia-hda", DriverClass::Audio, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("amd-stoney-hdmi-hda", DriverClass::Audio, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("hda-alc282-codec", DriverClass::Audio, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("realtek-rtl8723de", DriverClass::Wireless, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("bt-usb-rtl8723de", DriverClass::Bluetooth, BusKind::Usb, DriverState::Standby, 0, 0);
    register("realtek-r8168-gbe", DriverClass::Network, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("amd-fch-ahci", DriverClass::Storage, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("amd-fch-xhci", DriverClass::Usb, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("amd-fch-ehci", DriverClass::Usb, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("realtek-rts5229-sd", DriverClass::Storage, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("synaptics-ps2-tp", DriverClass::Input, BusKind::PortIo, DriverState::Standby, 0x60, 12);
    register("hp-truevision-uvc", DriverClass::Camera, BusKind::Usb, DriverState::Standby, 0, 0);
    register("hp-wmi-hotkeys", DriverClass::Power, BusKind::Platform, DriverState::Standby, 0, 0);
    register("amd-k15temp", DriverClass::Sensor, BusKind::Pcie, DriverState::Standby, 0, 0);
}
