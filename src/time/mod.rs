//! # Hardware Timekeeping & Monotonic Clock (`time`)
//!
//! Provides a high-resolution monotonic clock backed by the CPU's architectural
//! counter:
//! - **AArch64**: ARM Generic Timer (`CNTPCT_EL0` / `CNTFRQ_EL0`)
//! - **x86_64**: Time Stamp Counter (`RDTSC`)
//!
//! ## Consumers
//! - **Darwin ABI**: `mach_absolute_time()` and `mach_timebase_info_trap()`
//! - **Linux ABI**: `clock_gettime(CLOCK_MONOTONIC)`
//! - **UI / Compositor**: Frame pacing, cursor blink, and input event timestamps.

use core::sync::atomic::{AtomicU64, Ordering};

static BOOT_TICKS: AtomicU64 = AtomicU64::new(0);
static TIMER_FREQ_HZ: AtomicU64 = AtomicU64::new(1_000_000_000);

/// Read the raw architectural monotonic cycle/tick counter.
#[inline]
pub fn raw_ticks() -> u64 {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        let cnt: u64;
        core::arch::asm!("mrs {}, cntpct_el0", out(reg) cnt, options(nomem, nostack, preserves_flags));
        cnt
    }

    #[cfg(target_arch = "x86_64")]
    unsafe {
        let lo: u32;
        let hi: u32;
        core::arch::asm!("rdtsc", out("eax") lo, out("edx") hi, options(nomem, nostack, preserves_flags));
        ((hi as u64) << 32) | (lo as u64)
    }
}

/// Read the architectural counter frequency in Hz.
#[inline]
fn detect_freq_hz() -> u64 {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        let freq: u64;
        core::arch::asm!("mrs {}, cntfrq_el0", out(reg) freq, options(nomem, nostack, preserves_flags));
        if freq == 0 { 62_500_000 } else { freq }
    }

    #[cfg(target_arch = "x86_64")]
    {
        // Conservative 1 GHz fallback until PIT/APIC TSC calibration is wired in.
        1_000_000_000
    }
}

/// Initialize the monotonic clock baseline at kernel boot.
pub fn init() {
    let freq = detect_freq_hz();
    TIMER_FREQ_HZ.store(freq, Ordering::Relaxed);
    BOOT_TICKS.store(raw_ticks(), Ordering::Relaxed);
}

/// Return the hardware counter frequency in Hz.
pub fn freq_hz() -> u64 {
    TIMER_FREQ_HZ.load(Ordering::Relaxed)
}

/// Return elapsed hardware ticks since [`init`].
pub fn elapsed_ticks() -> u64 {
    raw_ticks().saturating_sub(BOOT_TICKS.load(Ordering::Relaxed))
}

/// Return monotonic uptime in microseconds.
pub fn uptime_us() -> u64 {
    let ticks = elapsed_ticks() as u128;
    let freq = freq_hz().max(1) as u128;
    ((ticks * 1_000_000) / freq) as u64
}

/// Return monotonic uptime in milliseconds.
pub fn uptime_ms() -> u64 {
    uptime_us() / 1_000
}

/// Return monotonic uptime in whole seconds.
pub fn uptime_secs() -> u64 {
    uptime_us() / 1_000_000
}

/// Return Darwin-compatible `(numer, denom)` ratio converting raw ticks to nanoseconds.
pub fn darwin_timebase_info() -> (u32, u32) {
    let freq = freq_hz().max(1);
    (1_000_000_000u32, freq as u32)
}

/// Sleep for `ms` milliseconds using the monotonic hardware counter.
/// Bounded with a spin safety cap so emulators with stalled timers never hang.
pub fn sleep_ms(ms: u64) {
    if ms == 0 {
        return;
    }
    let start = uptime_us();
    let target = start.saturating_add(ms.saturating_mul(1_000));
    let mut spins = 0u64;
    while uptime_us() < target && spins < 50_000_000 {
        core::hint::spin_loop();
        spins += 1;
    }
}
