//! # Interrupt Controllers & Real-Time Clocks (`drivers::irq`)
//!
//! Registers ARM GICv2/v3, x86_64 APIC/IOAPIC, and reads live wall-clock Unix
//! epoch seconds from the ARM PrimeCell PL031 RTC (`0x0901_0000` on QEMU `virt`).

use super::{register, BusKind, DriverClass, DriverState};

#[cfg(target_arch = "aarch64")]
const PL031_BASE: usize = 0x0901_0000;

/// Initialize interrupt controller and real-time clock drivers.
pub fn init() {
    #[cfg(target_arch = "aarch64")]
    {
        register("arm-gicv2", DriverClass::Interrupt, BusKind::Mmio, DriverState::Live, 0x0800_0000, 0);
        register("arm-arch-timer", DriverClass::ClockRtc, BusKind::Platform, DriverState::Live, 0, 30);
        register("pl031-rtc", DriverClass::ClockRtc, BusKind::Mmio, DriverState::Live, PL031_BASE, 34);
    }

    #[cfg(target_arch = "x86_64")]
    {
        register("x86-lapic", DriverClass::Interrupt, BusKind::Mmio, DriverState::Live, 0xfee0_0000, 0);
        register("x86-ioapic", DriverClass::Interrupt, BusKind::Mmio, DriverState::Standby, 0xfec0_0000, 0);
        register("cmos-rtc", DriverClass::ClockRtc, BusKind::PortIo, DriverState::Standby, 0x70, 8);
    }
}

/// Read live wall-clock Unix timestamp (seconds since 1970-01-01 UTC) from hardware RTC.
pub fn rtc_unix_secs() -> u64 {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        core::ptr::read_volatile(PL031_BASE as *const u32) as u64
    }

    #[cfg(not(target_arch = "aarch64"))]
    {
        0
    }
}

/// Convert Unix epoch seconds to `(year, month, day, hour, minute, second)` UTC.
pub fn unix_to_utc(secs: u64) -> (u32, u32, u32, u32, u32, u32) {
    let sec = (secs % 60) as u32;
    let min = ((secs / 60) % 60) as u32;
    let hour = ((secs / 3600) % 24) as u32;
    let z = (secs / 86400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as u32, m as u32, d as u32, hour, min, sec)
}
