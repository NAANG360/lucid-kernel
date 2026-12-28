//! # Human Interface & Input Drivers (`drivers::hid`)
//!
//! Keyboard, mouse, trackpad, and capacitive touchscreen drivers feeding
//! Lucid's unified `src/input` event ring buffer:
//! - **VirtIO-Input** (QEMU keyboard, mouse, tablet)
//! - **PS/2 i8042** (x86_64 legacy keyboard & mouse)
//! - **USB HID** (Boot & report-protocol USB keyboards/mice/gamepads)
//! - **I2C Capacitive Touch** (Goodix/FocalTech/Synaptics multitouch)

use super::{register, BusKind, DriverClass, DriverState};

/// Register HID and touchscreen drivers.
pub fn init() {
    register("virtio-input-drv", DriverClass::Input, BusKind::VirtioMmio, DriverState::Standby, 0, 0);
    register("ps2-i8042", DriverClass::Input, BusKind::PortIo, DriverState::Standby, 0x60, 1);
    register("usb-hid-core", DriverClass::Input, BusKind::Usb, DriverState::Standby, 0, 0);
    register("i2c-multitouch", DriverClass::Input, BusKind::I2c, DriverState::Standby, 0, 0);
}
