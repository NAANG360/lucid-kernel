//! # USB & Embedded Bus Controllers (`drivers::usb`)
//!
//! Host/OTG USB controllers and low-level board buses:
//! - **xHCI** (USB 3.x / 2.0 / 1.1 unified host controller)
//! - **EHCI** (Legacy USB 2.0 host controller)
//! - **DWC3** (Mobile USB-C Dual-Role / OTG controller)
//! - **I2C / SPI / GPIO / PWM** (SoC & motherboard peripheral buses)

use super::{register, BusKind, DriverClass, DriverState};

/// Register USB host/OTG and low-level bus controllers.
pub fn init() {
    register("usb-xhci", DriverClass::Usb, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("usb-ehci", DriverClass::Usb, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("usb-dwc3-otg", DriverClass::Usb, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("i2c-master", DriverClass::Bus, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("spi-master", DriverClass::Bus, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("gpio-pinctrl", DriverClass::Bus, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("pwm-ctrl", DriverClass::Bus, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("usb-ohci", DriverClass::Usb, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("usb-typec-pd", DriverClass::Usb, BusKind::I2c, DriverState::Standby, 0, 0);
    register("usb4-thunderbolt", DriverClass::Usb, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("smbus-i801", DriverClass::Bus, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("pcie-aer-port", DriverClass::Bus, BusKind::Pcie, DriverState::Standby, 0, 0);
    register("virtio-pci-modern", DriverClass::Bus, BusKind::Pcie, DriverState::Standby, 0, 0);
}
