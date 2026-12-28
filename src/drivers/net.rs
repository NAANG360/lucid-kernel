//! # Networking & Wireless Drivers (`drivers::net`)
//!
//! Ethernet, USB tethering, and 802.11 Wi-Fi driver stack:
//! - **VirtIO-Net** (QEMU / KVM virtual NIC)
//! - **Intel e1000 / e1000e** (Ubiquitous desktop/VM gigabit Ethernet)
//! - **Realtek RTL8139 / RTL8169** (Consumer PC Ethernet)
//! - **USB CDC-ECM / RNDIS** (USB Ethernet reverse tethering)
//! - **Wi-Fi 802.11 Core** (WLAN MAC/PHY framework for Intel/Qualcomm/Realtek)

use super::{register, BusKind, DriverClass, DriverState};

/// Common network interface contract for Lucid's TCP/IP stack.
pub trait NetDevice {
    fn name(&self) -> &'static str;
    fn mac_address(&self) -> [u8; 6];
    fn link_up(&self) -> bool;
    fn send_frame(&self, frame: &[u8]) -> Result<(), &'static str>;
}

/// Register wired and wireless network drivers.
pub fn init() {
    register("intel-e1000e", DriverClass::Network, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("realtek-r8169", DriverClass::Network, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("usb-cdc-ecm", DriverClass::Network, BusKind::Usb, DriverState::Standby, 0, 0);
    register("virtio-net-drv", DriverClass::Network, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("wifi-80211-core", DriverClass::Wireless, BusKind::Pcie, DriverState::Standby, 0, 0);
}
