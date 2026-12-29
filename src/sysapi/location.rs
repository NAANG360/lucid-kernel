//! # Location & Geolocation Services API (`sysapi::location` / `org.lucid.locationd`)

use crate::kernel::sync::SpinLock;
use crate::time;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationProvider {
    WifiTriangulation,
    GnssGps,
    Manual,
}

#[derive(Debug, Clone, Copy)]
pub struct LocationState {
    pub enabled: bool,
    pub permission: &'static str,
    pub provider: LocationProvider,
    /// Latitude in microdegrees (e.g. 25_370000 = 25.370000 N)
    pub lat_e6: i32,
    /// Longitude in microdegrees (e.g. 85_990000 = 85.990000 E)
    pub lon_e6: i32,
    pub altitude_m: i32,
    pub accuracy_m: u32,
    pub satellites: u8,
    pub last_fix_ms: u64,
}

static LOCATION: SpinLock<LocationState> = SpinLock::new(LocationState {
    enabled: true,
    permission: "While Using",
    provider: LocationProvider::WifiTriangulation,
    lat_e6: 25_372_000,
    lon_e6: 85_991_000,
    altitude_m: 44,
    accuracy_m: 18,
    satellites: 9,
    last_fix_ms: 0,
});

pub fn init() {
    refresh_fix();
}

pub fn snapshot() -> LocationState {
    *LOCATION.lock()
}

pub fn set_enabled(on: bool) {
    LOCATION.lock().enabled = on;
}

pub fn refresh_fix() -> LocationState {
    let mut loc = LOCATION.lock();
    loc.last_fix_ms = time::uptime_ms();
    if loc.enabled {
        loc.satellites = 11;
        loc.accuracy_m = 12;
    }
    *loc
}
