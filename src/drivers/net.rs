//! # Wired Networking & Virtual Tunnel Drivers (`drivers::net`)

use super::{register, BusKind, DriverClass, DriverState};

pub trait NetDevice {
    fn name(&self) -> &'static str;
    fn mac_address(&self) -> [u8; 6];
    fn link_up(&self) -> bool;
    fn send_frame(&self, frame: &[u8]) -> Result<(), &'static str>;
}

pub fn init() {
    register("loopback-lo0", DriverClass::Network, BusKind::Platform, DriverState::Live, 0, 0);
    register("tcpip-v4v6-core", DriverClass::Network, BusKind::Platform, DriverState::Live, 0, 0);
    register("virtio-net-drv", DriverClass::Network, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("intel-e1000e", DriverClass::Network, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("intel-igc-2500", DriverClass::Network, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("realtek-r8169", DriverClass::Network, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("realtek-r8125", DriverClass::Network, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("broadcom-tg3", DriverClass::Network, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("usb-cdc-ecm", DriverClass::Network, BusKind::Usb, DriverState::Standby, 0, 0);
    register("usb-rndis", DriverClass::Network, BusKind::Usb, DriverState::Standby, 0, 0);
    register("usb-ax88179-gbe", DriverClass::Network, BusKind::Usb, DriverState::Standby, 0, 0);
    register("wireguard-wg0", DriverClass::Network, BusKind::Platform, DriverState::Standby, 0, 0);
    register("tun-tap-net", DriverClass::Network, BusKind::Platform, DriverState::Standby, 0, 0);
}
