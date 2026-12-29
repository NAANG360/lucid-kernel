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
        register("cmos-rtc", DriverClass::ClockRtc, BusKind::PortIo, DriverState::Live, 0x70, 8);
    }
}

/// Read live wall-clock Unix timestamp (seconds since 1970-01-01 UTC) from hardware RTC.
pub fn rtc_unix_secs() -> u64 {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        core::ptr::read_volatile(PL031_BASE as *const u32) as u64
    }

    #[cfg(target_arch = "x86_64")]
    {
        cmos_rtc_unix_secs()
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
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


#[cfg(target_arch = "x86_64")]
fn cmos_read(reg: u8) -> u8 {
    unsafe {
        crate::arch::outb(0x70, reg);
        crate::arch::inb(0x71)
    }
}

#[cfg(target_arch = "x86_64")]
fn bcd_to_bin(v: u8) -> u8 {
    (v & 0x0F) + ((v >> 4) * 10)
}

#[cfg(target_arch = "x86_64")]
fn cmos_rtc_unix_secs() -> u64 {
    let mut spins = 0u32;
    while (cmos_read(0x0A) & 0x80) != 0 && spins < 100_000 {
        spins += 1;
    }
    let reg_b = cmos_read(0x0B);
    let mut sec = cmos_read(0x00);
    let mut min = cmos_read(0x02);
    let mut hour = cmos_read(0x04);
    let mut day = cmos_read(0x07);
    let mut month = cmos_read(0x08);
    let mut year = cmos_read(0x09);
    if (reg_b & 0x04) == 0 {
        sec = bcd_to_bin(sec);
        min = bcd_to_bin(min);
        hour = bcd_to_bin(hour & 0x7F) | (hour & 0x80);
        day = bcd_to_bin(day);
        month = bcd_to_bin(month);
        year = bcd_to_bin(year);
    }
    if (reg_b & 0x02) == 0 && (hour & 0x80) != 0 {
        hour = ((hour & 0x7F) + 12) % 24;
    }
    let full_year = 2000u64 + (year as u64);
    let m = (month as u64).clamp(1, 12);
    let d = (day as u64).clamp(1, 31);
    // Civil date to Unix epoch days
    let y = if m <= 2 { full_year - 1 } else { full_year };
    let era = y / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = (era * 146_097 + doe).saturating_sub(719_468);
    days * 86_400 + (hour as u64) * 3600 + (min as u64) * 60 + (sec as u64)
}
