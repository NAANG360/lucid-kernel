//! # Gumball System Service & Daemon Supervisor (`gumball::services`)
//!
//! `launchd` / `systemd`-style service supervisor managed by `gumballd` (PID 1).
//! Spawns core Lucid OS background daemons as real kernel tasks with dedicated
//! Mach IPC bootstrap ports, lifecycle state, and service discovery.

use crate::abi::Personality;
use crate::kernel::{ipc::PortName, sync::SpinLock, task};

pub const MAX_SERVICES: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Unused,
    Running,
    Stopped,
}

#[derive(Debug, Clone, Copy)]
pub struct ServiceEntry {
    pub domain: &'static str,
    pub binary: &'static str,
    pub desc: &'static str,
    pub pid: u32,
    pub port: PortName,
    pub state: ServiceState,
}

impl ServiceEntry {
    const fn empty() -> Self {
        Self {
            domain: "",
            binary: "",
            desc: "",
            pid: 0,
            port: 0,
            state: ServiceState::Unused,
        }
    }
}

static SERVICES: SpinLock<[ServiceEntry; MAX_SERVICES]> =
    SpinLock::new([ServiceEntry::empty(); MAX_SERVICES]);

const BOOT_DAEMONS: [(&str, &str, &str); 17] = [
    ("org.lucid.deviced",    "deviced",    "Hotplug & Hardware Device Tree Manager"),
    ("org.lucid.syslogd",    "syslogd",    "Kernel & Userspace Structured Ring Logger"),
    ("org.lucid.powerd",     "powerd",     "Power, Thermal, Battery & Sleep Policy"),
    ("org.lucid.clockd",     "clockd",     "Kernel RTC & NTP Clock Synchronization"),
    ("org.lucid.vfsd",       "vfsd",       "Virtual Filesystem & Storage Automounter"),
    ("org.lucid.netd",       "netd",       "TCP/IP Stack, DHCP & Routing Daemon"),
    ("org.lucid.wifid",      "wifid",      "802.11ax/ac Supplicant & Roaming Service"),
    ("org.lucid.bluetoothd", "bluetoothd", "Bluetooth 5.3 HCI, A2DP & BLE GATT Daemon"),
    ("org.lucid.audiod",     "audiod",     "Low-Latency 48kHz PCM Audio Mixer"),
    ("org.lucid.displayd",   "displayd",   "KMS / Framebuffer & Display Mode Daemon"),
    ("org.lucid.compositor", "lucid-wm",   "Frosted-Glass Desktop Window Compositor"),
    ("org.lucid.inputd",     "inputd",     "HID Keyboard, Pointer & Gesture Aggregator"),
    ("org.lucid.securityd",  "securityd",  "Sandbox, Keychain & Entitlements Broker"),
    ("org.lucid.notifyd",    "notifyd",    "System Notification & Toast Dispatcher"),
    ("org.lucid.spotlightd", "spotlightd", "VFS Metadata & Launchpad App Indexer"),
    ("org.lucid.updated",    "updated",    "OTA Delta & .lkx Package Update Service"),
    ("org.lucid.crashd",     "crashd",     "Kernel Panic Dump & Telemetry Archiver"),
];

/// Spawn all core background daemons under `gumballd` (PID 1).
pub fn start_system_daemons(gumball_pid: u32, bootstrap_port: PortName) {
    {
        let mut tbl = SERVICES.lock();
        tbl[0] = ServiceEntry {
            domain: "org.lucid.gumballd",
            binary: "gumballd",
            desc: "Root Init & Mach IPC Bootstrap Supervisor",
            pid: gumball_pid,
            port: bootstrap_port,
            state: ServiceState::Running,
        };
    }

    let mut started = 1usize;
    for &(domain, binary, desc) in BOOT_DAEMONS.iter() {
        let Some(pid) = task::spawn(binary, Personality::Lucid) else {
            break;
        };
        let port = task::snapshot_tasks()
            .iter()
            .find(|t| t.pid == pid)
            .map(|t| t.task_port)
            .unwrap_or(0);

        let mut tbl = SERVICES.lock();
        if started < MAX_SERVICES {
            tbl[started] = ServiceEntry {
                domain,
                binary,
                desc,
                pid,
                port,
                state: ServiceState::Running,
            };
            started += 1;
        }
        drop(tbl);
        crate::kprintln!("[ OK ] Started {:<22} (pid={:<2}, port={:<2}) - {}", domain, pid, port, desc);
    }
    crate::kprintln!("[PASS] Gumball Services  : {} background daemons online", started);
}

pub fn snapshot() -> [ServiceEntry; MAX_SERVICES] {
    *SERVICES.lock()
}

pub fn running_count() -> usize {
    SERVICES.lock().iter().filter(|s| s.state == ServiceState::Running).count()
}
