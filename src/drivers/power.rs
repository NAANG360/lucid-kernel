//! # Power Management, Thermal, Battery & Sensors (`drivers::power`)
//!
//! Platform power control (including real ARM PSCI `SYSTEM_OFF` / `SYSTEM_RESET`),
//! ACPI power management, battery fuel gauge, thermal zones, backlight, and IMU.

use super::{register, BusKind, DriverClass, DriverState};

#[cfg(target_arch = "aarch64")]
const PSCI_SYSTEM_OFF: u32 = 0x8400_0008;
#[cfg(target_arch = "aarch64")]
const PSCI_SYSTEM_RESET: u32 = 0x8400_0009;

/// Register power, thermal, battery, backlight, and sensor drivers.
pub fn init() {
    #[cfg(target_arch = "aarch64")]
    register("arm-psci", DriverClass::Power, BusKind::Platform, DriverState::Live, 0, 0);

    #[cfg(target_arch = "x86_64")]
    register("acpi-pm", DriverClass::Power, BusKind::Platform, DriverState::Standby, 0, 0);

    register("pmic-battery", DriverClass::Power, BusKind::I2c, DriverState::Standby, 0, 0);
    register("thermal-zone", DriverClass::Sensor, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("pwm-backlight", DriverClass::Display, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("imu-accel-gyro", DriverClass::Sensor, BusKind::I2c, DriverState::Standby, 0, 0);
    register("cpufreq-dvfs", DriverClass::Power, BusKind::Platform, DriverState::Live, 0, 0);
    register("usbc-charger-ic", DriverClass::Power, BusKind::I2c, DriverState::Standby, 0, 0);
    register("fan-pwm-thermal", DriverClass::Power, BusKind::Mmio, DriverState::Standby, 0, 0);
    register("als-ambient-light", DriverClass::Sensor, BusKind::I2c, DriverState::Standby, 0, 0);
    register("mag-compass-i2c", DriverClass::Sensor, BusKind::I2c, DriverState::Standby, 0, 0);
    register("prox-tof-sensor", DriverClass::Sensor, BusKind::I2c, DriverState::Standby, 0, 0);
    register("biometric-fpc", DriverClass::Security, BusKind::Spi, DriverState::Standby, 0, 0);
    register("haptics-lra-drv", DriverClass::Power, BusKind::I2c, DriverState::Standby, 0, 0);
}

/// Request a clean hardware power-off via ARM PSCI (falls back to WFE halt).
pub fn power_off() -> ! {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        core::arch::asm!(
            "hvc #0",
            in("x0") PSCI_SYSTEM_OFF as u64,
            options(nostack)
        );
    }
    crate::arch::halt_forever()
}

/// Request a hardware reboot via ARM PSCI (falls back to WFE halt).
pub fn reboot() -> ! {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        core::arch::asm!(
            "hvc #0",
            in("x0") PSCI_SYSTEM_RESET as u64,
            options(nostack)
        );
    }
    crate::arch::halt_forever()
}
