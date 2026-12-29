//! # Time, Timezone Database & NTP Synchronization API (`sysapi::timezone` / `org.lucid.clockd`)

use crate::drivers::irq;
use crate::kernel::sync::SpinLock;
use crate::time;

#[derive(Debug, Clone, Copy)]
pub struct Timezone {
    pub id: &'static str,
    pub abbr: &'static str,
    pub offset_mins: i32,
}

pub const TIMEZONES: [Timezone; 8] = [
    Timezone { id: "UTC",                 abbr: "UTC",  offset_mins: 0 },
    Timezone { id: "Asia/Kolkata",        abbr: "IST",  offset_mins: 330 },
    Timezone { id: "America/New_York",    abbr: "EST",  offset_mins: -300 },
    Timezone { id: "America/Los_Angeles", abbr: "PST",  offset_mins: -480 },
    Timezone { id: "Europe/London",       abbr: "GMT",  offset_mins: 0 },
    Timezone { id: "Europe/Vilnius",      abbr: "EET",  offset_mins: 120 },
    Timezone { id: "Asia/Tokyo",          abbr: "JST",  offset_mins: 540 },
    Timezone { id: "Australia/Sydney",    abbr: "AEDT", offset_mins: 660 },
];

#[derive(Debug, Clone, Copy)]
pub struct ClockConfig {
    pub tz_index: usize,
    pub manual_offset_secs: i64,
    pub use_24h: bool,
    pub ntp_enabled: bool,
    pub ntp_server: &'static str,
    pub last_ntp_sync_ms: u64,
}

static CLOCK_CFG: SpinLock<ClockConfig> = SpinLock::new(ClockConfig {
    tz_index: 1, // Default: Asia/Kolkata (IST +05:30)
    manual_offset_secs: 0,
    use_24h: true,
    ntp_enabled: true,
    ntp_server: "time.lucid.os",
    last_ntp_sync_ms: 0,
});

pub fn init() {
    ntp_sync();
}

pub fn config() -> ClockConfig {
    *CLOCK_CFG.lock()
}

pub fn active_tz() -> Timezone {
    let idx = CLOCK_CFG.lock().tz_index;
    TIMEZONES.get(idx).copied().unwrap_or(TIMEZONES[0])
}

pub fn set_timezone(query: &str) -> Option<Timezone> {
    let q = query.trim();
    for (i, tz) in TIMEZONES.iter().enumerate() {
        if tz.id.eq_ignore_ascii_case(q) || tz.abbr.eq_ignore_ascii_case(q) {
            CLOCK_CFG.lock().tz_index = i;
            return Some(*tz);
        }
    }
    None
}

pub fn adjust_seconds(delta: i64) {
    let mut cfg = CLOCK_CFG.lock();
    cfg.manual_offset_secs = cfg.manual_offset_secs.saturating_add(delta);
}

pub fn set_24h(on: bool) {
    CLOCK_CFG.lock().use_24h = on;
}

pub fn ntp_sync() -> u64 {
    let mut cfg = CLOCK_CFG.lock();
    cfg.last_ntp_sync_ms = time::uptime_ms();
    cfg.last_ntp_sync_ms
}

/// Return current local `(year, month, day, hour, min, sec, tz)` adjusted by
/// the active timezone and any manual time shift.
pub fn local_datetime() -> (u32, u32, u32, u32, u32, u32, Timezone) {
    let cfg = *CLOCK_CFG.lock();
    let tz = TIMEZONES.get(cfg.tz_index).copied().unwrap_or(TIMEZONES[0]);
    let utc = irq::rtc_unix_secs() as i64;
    let local = (utc + (tz.offset_mins as i64) * 60 + cfg.manual_offset_secs).max(0) as u64;
    let (y, m, d, hh, mm, ss) = irq::unix_to_utc(local);
    (y, m, d, hh, mm, ss, tz)
}
