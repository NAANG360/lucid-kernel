//! # Human Interface & Input Drivers (`drivers::hid`)

use super::{register, BusKind, DriverClass, DriverState};

pub fn init() {
    register("evdev-input-core", DriverClass::Input, BusKind::Platform, DriverState::Live, 0, 0);
    register("virtio-input-drv", DriverClass::Input, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("ps2-i8042", DriverClass::Input, BusKind::PortIo, DriverState::Standby, 0x60, 1);
    register("usb-hid-core", DriverClass::Input, BusKind::Usb, DriverState::Standby, 0, 0);
    register("i2c-multitouch", DriverClass::Input, BusKind::I2c, DriverState::Standby, 0, 0);
    register("synaptics-rmi4-tp", DriverClass::Input, BusKind::I2c, DriverState::Standby, 0, 0);
    register("elan-i2c-touchpad", DriverClass::Input, BusKind::I2c, DriverState::Standby, 0, 0);
    register("goodix-gt9xx-ts", DriverClass::Input, BusKind::I2c, DriverState::Standby, 0, 0);
    register("focaltech-ft5x06", DriverClass::Input, BusKind::I2c, DriverState::Standby, 0, 0);
    register("wacom-pen-digitizer", DriverClass::Input, BusKind::Usb, DriverState::Standby, 0, 0);
    register("hid-gamepad-xinput", DriverClass::Input, BusKind::Usb, DriverState::Standby, 0, 0);
    register("hid-dualsense-bt", DriverClass::Input, BusKind::Usb, DriverState::Standby, 0, 0);
    register("acpi-lid-pwrbtn", DriverClass::Input, BusKind::Platform, DriverState::Live, 0, 0);
    register("logitech-hidpp-bolt", DriverClass::Input, BusKind::Usb, DriverState::Standby, 0, 0);
}
