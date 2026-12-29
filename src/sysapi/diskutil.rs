//! # Disk Utility, Partition Table & SMART Health API (`sysapi::diskutil` / `org.lucid.diskd`)

use crate::kernel::sync::SpinLock;

#[derive(Debug, Clone, Copy)]
pub struct DiskDevice {
    pub id: &'static str,
    pub model: &'static str,
    pub bus: &'static str,
    pub scheme: &'static str,
    pub size_mib: u32,
    pub smart_health: &'static str,
    pub temp_c: u8,
    pub wear_pct: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct VolumeEntry {
    pub id: &'static str,
    pub disk_id: &'static str,
    pub label: &'static str,
    pub fs_type: &'static str,
    pub mount_point: &'static str,
    pub total_mib: u32,
    pub used_mib: u32,
    pub mounted: bool,
    pub read_only: bool,
}

pub const DISKS: [DiskDevice; 4] = [
    DiskDevice { id: "disk0", model: "Lucid NVMe SSD 256GB", bus: "PCIe Gen4 x4", scheme: "GPT", size_mib: 262_144, smart_health: "PASSED", temp_c: 36, wear_pct: 2 },
    DiskDevice { id: "disk1", model: "VirtIO Block Volume",  bus: "VirtIO-MMIO",  scheme: "GPT", size_mib: 32_768,  smart_health: "PASSED", temp_c: 31, wear_pct: 0 },
    DiskDevice { id: "disk2", model: "Lucid Early RamFS",    bus: "RAM",          scheme: "Raw", size_mib: 16,      smart_health: "OK",     temp_c: 30, wear_pct: 0 },
    DiskDevice { id: "disk3", model: "ZRAM Compressed Swap", bus: "RAM-LZ4",      scheme: "Swap",size_mib: 512,     smart_health: "OK",     temp_c: 30, wear_pct: 0 },
];

static VOLUMES: SpinLock<[VolumeEntry; 5]> = SpinLock::new([
    VolumeEntry { id: "disk0s1", disk_id: "disk0", label: "EFI",           fs_type: "FAT32",  mount_point: "/boot/efi", total_mib: 512,     used_mib: 48,     mounted: true,  read_only: false },
    VolumeEntry { id: "disk0s2", disk_id: "disk0", label: "LucidRoot",     fs_type: "APFS",   mount_point: "/",         total_mib: 245_760, used_mib: 14_280, mounted: true,  read_only: false },
    VolumeEntry { id: "disk0s3", disk_id: "disk0", label: "LucidRecovery", fs_type: "APFS",   mount_point: "/recovery", total_mib: 8_192,   used_mib: 1_120,  mounted: false, read_only: true },
    VolumeEntry { id: "disk1s1", disk_id: "disk1", label: "UserData",      fs_type: "ext4",   mount_point: "/home",     total_mib: 32_768,  used_mib: 4_310,  mounted: true,  read_only: false },
    VolumeEntry { id: "disk2s0", disk_id: "disk2", label: "RamFS",         fs_type: "ramfs",  mount_point: "/run",      total_mib: 16,      used_mib: 2,      mounted: true,  read_only: false },
]);

pub fn init() {}

pub fn volumes() -> [VolumeEntry; 5] {
    *VOLUMES.lock()
}

pub fn volume_count() -> usize {
    VOLUMES.lock().iter().filter(|v| v.mounted).count()
}

pub fn set_mounted(vol_id: &str, mount: bool) -> bool {
    let mut vols = VOLUMES.lock();
    for v in vols.iter_mut() {
        if v.id.eq_ignore_ascii_case(vol_id) || v.label.eq_ignore_ascii_case(vol_id) {
            v.mounted = mount;
            return true;
        }
    }
    false
}
