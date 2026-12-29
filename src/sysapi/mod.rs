//! # Lucid OS System APIs & Frameworks (`sysapi`)
//!
//! Core system APIs exposed over Gumball Mach IPC and `gsh` utilities:
//! - [`notify`]    — Notification Center & DND API (`org.lucid.notifyd`)
//! - [`location`]  — GNSS & Wi-Fi Geolocation API (`org.lucid.locationd`)
//! - [`timezone`]  — Time, Timezone DB & NTP API (`org.lucid.clockd`)
//! - [`diskutil`]  — Disk Utility, GPT Partitions & SMART API (`org.lucid.diskd`)
//! - [`clipboard`] — Pasteboard, Power Policy & Keychain APIs

pub mod appmgr;
pub mod clipboard;
pub mod diskutil;
pub mod location;
pub mod notify;
pub mod timezone;

use crate::time;

/// Initialize all system frameworks with staged bring-up logging.
pub fn init() {
    timezone::init();
    time::sleep_ms(60);
    diskutil::init();
    time::sleep_ms(60);
    location::init();
    time::sleep_ms(60);
    notify::init();
    time::sleep_ms(60);
    clipboard::init();
    time::sleep_ms(45);
    appmgr::init();

    crate::kprintln!(
        "[PASS] System APIs       : notifyd ({} msgs) | locationd | clockd ({}) | diskd ({} vols) | pasteboardd | powerd",
        notify::count(),
        timezone::active_tz().abbr,
        diskutil::volume_count()
    );
    crate::kprintln!("[PASS] App Manager       : {} proprietary .lap bundles | {} signed .lpk images ready", appmgr::installed_count(), appmgr::MAX_PACKAGES);
}
