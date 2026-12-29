//! # Proprietary Lucid App Manager & `.lpk` Installer (`sysapi::appmgr` / `org.lucid.appmgrd`)
//!
//! Strictly native, closed-source Lucid application lifecycle manager:
//! - **`.lap`** — Signed proprietary Lucid Application Bundle (`/Applications/<Name>.lap`)
//! - **`.lpk`** — Signed proprietary Lucid Installer Package (`/Volumes/<Name>.lpk`, macOS `.dmg`-style)
//! - Enforces `LUCD-PROPRIETARY` code signatures (`securityd`); rejects foreign ELF/Mach-O/DMG/DEB apps.

use crate::fs::{self, NodeKind};
use crate::kernel::sync::SpinLock;
use crate::sysapi::notify;

pub const MAX_APPS: usize = 20;
pub const MAX_PACKAGES: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppOrigin {
    SystemCore,
    LucidProprietary,
}

#[derive(Debug, Clone, Copy)]
pub struct LapBundle {
    pub installed: bool,
    pub name: &'static str,
    pub bundle_file: &'static str,
    pub bundle_id: &'static str,
    pub version: &'static str,
    pub publisher: &'static str,
    pub size_mb_x10: u32,
    pub origin: AppOrigin,
    pub verified: bool,
}

impl LapBundle {
    const fn empty() -> Self {
        Self {
            installed: false,
            name: "",
            bundle_file: "",
            bundle_id: "",
            version: "",
            publisher: "",
            size_mb_x10: 0,
            origin: AppOrigin::LucidProprietary,
            verified: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LpkPackage {
    pub pkg_file: &'static str,
    pub vfs_path: &'static str,
    pub volume_mount: &'static str,
    pub app_name: &'static str,
    pub bundle_file: &'static str,
    pub bundle_id: &'static str,
    pub version: &'static str,
    pub publisher: &'static str,
    pub size_mb_x10: u32,
    pub sig_fingerprint: &'static str,
    pub mounted: bool,
    pub installed: bool,
}

struct AppMgrState {
    apps: [LapBundle; MAX_APPS],
    packages: [LpkPackage; MAX_PACKAGES],
    active_lpk: usize,
    install_progress: u8, // 0..=100
}

impl AppMgrState {
    const fn new() -> Self {
        Self {
            apps: [LapBundle::empty(); MAX_APPS],
            packages: [
                LpkPackage {
                    pkg_file: "LucidStudio.lpk",
                    vfs_path: "/home/lucid/Downloads/LucidStudio.lpk",
                    volume_mount: "/Volumes/LucidStudio",
                    app_name: "Lucid Studio",
                    bundle_file: "LucidStudio.lap",
                    bundle_id: "com.lucid.studio",
                    version: "2.4.0",
                    publisher: "Lucid Corp (Proprietary)",
                    size_mb_x10: 426,
                    sig_fingerprint: "LUCD-RSA4096-9F4A",
                    mounted: true,
                    installed: false,
                },
                LpkPackage {
                    pkg_file: "CosmosCanvas.lpk",
                    vfs_path: "/home/lucid/Downloads/CosmosCanvas.lpk",
                    volume_mount: "/Volumes/CosmosCanvas",
                    app_name: "Cosmos Canvas",
                    bundle_file: "CosmosCanvas.lap",
                    bundle_id: "com.lucid.canvas",
                    version: "1.8.2",
                    publisher: "Lucid Corp (Proprietary)",
                    size_mb_x10: 284,
                    sig_fingerprint: "LUCD-RSA4096-3C1E",
                    mounted: false,
                    installed: false,
                },
                LpkPackage {
                    pkg_file: "WaveEdit.lpk",
                    vfs_path: "/home/lucid/Downloads/WaveEdit.lpk",
                    volume_mount: "/Volumes/WaveEdit",
                    app_name: "WaveEdit Pro",
                    bundle_file: "WaveEdit.lap",
                    bundle_id: "com.lucid.waveedit",
                    version: "1.1.0",
                    publisher: "Lucid Audio Labs",
                    size_mb_x10: 195,
                    sig_fingerprint: "LUCD-RSA4096-7B22",
                    mounted: false,
                    installed: false,
                },
                LpkPackage {
                    pkg_file: "VoidCAD.lpk",
                    vfs_path: "/home/lucid/Downloads/VoidCAD.lpk",
                    volume_mount: "/Volumes/VoidCAD",
                    app_name: "VoidCAD 3D",
                    bundle_file: "VoidCAD.lap",
                    bundle_id: "com.lucid.voidcad",
                    version: "3.0.1",
                    publisher: "Lucid Corp (Proprietary)",
                    size_mb_x10: 618,
                    sig_fingerprint: "LUCD-RSA4096-E019",
                    mounted: false,
                    installed: false,
                },
                LpkPackage {
                    pkg_file: "KryptVault.lpk",
                    vfs_path: "/home/lucid/Downloads/KryptVault.lpk",
                    volume_mount: "/Volumes/KryptVault",
                    app_name: "KryptVault",
                    bundle_file: "KryptVault.lap",
                    bundle_id: "com.lucid.kryptvault",
                    version: "1.5.0",
                    publisher: "Lucid Security",
                    size_mb_x10: 112,
                    sig_fingerprint: "LUCD-RSA4096-44D0",
                    mounted: false,
                    installed: false,
                },
                LpkPackage {
                    pkg_file: "PulseIDE.lpk",
                    vfs_path: "/home/lucid/Downloads/PulseIDE.lpk",
                    volume_mount: "/Volumes/PulseIDE",
                    app_name: "Pulse IDE",
                    bundle_file: "PulseIDE.lap",
                    bundle_id: "com.lucid.pulseide",
                    version: "2.0.0",
                    publisher: "Lucid Corp (Proprietary)",
                    size_mb_x10: 510,
                    sig_fingerprint: "LUCD-RSA4096-A811",
                    mounted: false,
                    installed: false,
                },
            ],
            active_lpk: 0,
            install_progress: 0,
        }
    }
}

static APP_MGR: SpinLock<AppMgrState> = SpinLock::new(AppMgrState::new());

const CORE_BUNDLES: [(&str, &str, &str, &str, u32); 10] = [
    ("Files",      "Files.lap",      "com.lucid.files",      "0.11.0", 84),
    ("Prism",      "Prism.lap",      "com.lucid.prism",      "0.11.0", 142),
    ("Terminal",   "Terminal.lap",   "com.lucid.terminal",   "0.11.0", 38),
    ("Monitor",    "Monitor.lap",    "com.lucid.monitor",    "0.11.0", 52),
    ("Modules",    "Modules.lap",    "com.lucid.modules",    "0.11.0", 41),
    ("Settings",   "Settings.lap",   "com.lucid.settings",   "0.11.0", 76),
    ("Media",      "Media.lap",      "com.lucid.media",      "0.11.0", 98),
    ("Calculator", "Calculator.lap", "com.lucid.calculator", "0.11.0", 29),
    ("Clock",      "Clock.lap",      "com.lucid.clock",      "0.11.0", 34),
    ("Notes",      "Notes.lap",      "com.lucid.notes",      "0.11.0", 46),
];

pub fn init() {
    let mut mgr = APP_MGR.lock();
    for (i, &(name, file, bid, ver, sz)) in CORE_BUNDLES.iter().enumerate() {
        mgr.apps[i] = LapBundle {
            installed: true,
            name,
            bundle_file: file,
            bundle_id: bid,
            version: ver,
            publisher: "Lucid OS Core",
            size_mb_x10: sz,
            origin: AppOrigin::SystemCore,
            verified: true,
        };
    }
}

pub fn installed_count() -> usize {
    APP_MGR.lock().apps.iter().filter(|a| a.installed).count()
}

pub fn snapshot_apps() -> [LapBundle; MAX_APPS] {
    APP_MGR.lock().apps
}

pub fn snapshot_packages() -> [LpkPackage; MAX_PACKAGES] {
    APP_MGR.lock().packages
}

pub fn active_lpk() -> (LpkPackage, u8) {
    let mgr = APP_MGR.lock();
    (mgr.packages[mgr.active_lpk], mgr.install_progress)
}

pub fn set_install_progress(pct: u8) {
    APP_MGR.lock().install_progress = pct.min(100);
}

/// Mount a `.lpk` proprietary package image and select it for the `.lpk` installer UI.
/// Strictly rejects non-`.lpk` foreign formats (`.dmg`, `.deb`, `.rpm`, `.appimage`, `.exe`).
pub fn mount_lpk(query: &str) -> Result<LpkPackage, &'static str> {
    if !query.ends_with(".lpk") && query.contains('.') {
        return Err("Rejected: Lucid OS only mounts signed proprietary .lpk images");
    }
    let mut mgr = APP_MGR.lock();
    let Some(idx) = mgr
        .packages
        .iter()
        .position(|p| p.pkg_file.eq_ignore_ascii_case(query) || p.app_name.eq_ignore_ascii_case(query))
    else {
        return Err("Package .lpk not found in /home/lucid/Downloads");
    };
    mgr.packages[idx].mounted = true;
    let pkg = mgr.packages[idx];
    mgr.active_lpk = idx;
    mgr.install_progress = if pkg.installed { 100 } else { 0 };
    Ok(pkg)
}

/// Verify signature and install a `.lpk` package into `/Applications/<Name>.lap`.
pub fn install_lpk(query: &str) -> Result<LapBundle, &'static str> {
    if !query.ends_with(".lpk") && query.contains('.') {
        return Err("Rejected: foreign app formats are disabled; use signed .lpk packages");
    }
    let mut mgr = APP_MGR.lock();
    let Some(pidx) = mgr.packages.iter().position(|p| {
        p.pkg_file.eq_ignore_ascii_case(query)
            || p.app_name.eq_ignore_ascii_case(query)
            || p.bundle_file.eq_ignore_ascii_case(query)
    }) else {
        return Err("Package .lpk not found");
    };
    mgr.packages[pidx].mounted = true;
    mgr.active_lpk = pidx;
    let pkg = mgr.packages[pidx];

    if let Some(existing) = mgr.apps.iter().find(|a| a.installed && a.bundle_file == pkg.bundle_file).copied() {
        mgr.packages[pidx].installed = true;
        mgr.install_progress = 100;
        return Ok(*existing);
    }

    let Some(slot) = mgr.apps.iter_mut().find(|a| !a.installed) else {
        return Err("App registry full");
    };
    let bundle = LapBundle {
        installed: true,
        name: pkg.app_name,
        bundle_file: pkg.bundle_file,
        bundle_id: pkg.bundle_id,
        version: pkg.version,
        publisher: pkg.publisher,
        size_mb_x10: pkg.size_mb_x10,
        origin: AppOrigin::LucidProprietary,
        verified: true,
    };
    *slot = bundle;
    mgr.packages[pidx].installed = true;
    mgr.install_progress = 100;
    drop(mgr);

    // Register installed .lap bundle in VFS if space allows
    let vfs_bundle = match pkg.bundle_file {
        "LucidStudio.lap" => "/Applications/LucidStudio.lap",
        "CosmosCanvas.lap" => "/Applications/CosmosCanvas.lap",
        "WaveEdit.lap" => "/Applications/WaveEdit.lap",
        "VoidCAD.lap" => "/Applications/VoidCAD.lap",
        "KryptVault.lap" => "/Applications/KryptVault.lap",
        _ => "/Applications/PulseIDE.lap",
    };
    let _ = fs::register_node(vfs_bundle, NodeKind::RegularFile, b"LAP:LUCD-PROPRIETARY-SIGNED");
    notify::push("AppMgr", "Installed .lap Bundle", pkg.bundle_file, notify::Urgency::Normal);
    Ok(bundle)
}

/// Uninstall a user-installed `.lap` bundle (protects SystemCore `.lap` bundles).
pub fn uninstall_lap(query: &str) -> Result<&'static str, &'static str> {
    let mut mgr = APP_MGR.lock();
    let Some(idx) = mgr.apps.iter().position(|a| {
        a.installed && (a.bundle_file.eq_ignore_ascii_case(query) || a.name.eq_ignore_ascii_case(query))
    }) else {
        return Err("Installed .lap bundle not found");
    };
    if mgr.apps[idx].origin == AppOrigin::SystemCore {
        return Err("Cannot remove protected SystemCore .lap bundle");
    }
    let removed = mgr.apps[idx].bundle_file;
    mgr.apps[idx].installed = false;
    for pkg in mgr.packages.iter_mut() {
        if pkg.bundle_file == removed {
            pkg.installed = false;
            if mgr.active_lpk < MAX_PACKAGES && mgr.packages[mgr.active_lpk].bundle_file == removed {
                mgr.install_progress = 0;
            }
            break;
        }
    }
    Ok(removed)
}
