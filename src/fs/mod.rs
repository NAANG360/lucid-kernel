//! # Virtual Filesystem & Early RamFS (`fs`)
//!
//! Lightweight `no_std` in-memory filesystem providing the core POSIX/Darwin
//! directory hierarchy needed before userspace services and a UI launch:
//! - `/etc/os-release` — OS identification metadata
//! - `/etc/hostname`   — Default host name (`lucid`)
//! - `/proc/version`   — Kernel build & ABI banner
//! - `/dev/console`    — Primary serial/framebuffer console device node
//! - `/dev/null`       — Bit-bucket device node
//!
//! ## Future Team Notes
//! Replace the fixed `MAX_NODES` table with a heap-backed `Vnode` tree and mount
//! table once `alloc` + block storage (VirtIO-Blk / NVMe / UFS) are enabled.

use crate::kernel::sync::SpinLock;

pub const MAX_NODES: usize = 24;

/// Classification of a VFS node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    RegularFile,
    CharDevice,
}

/// Static VFS node descriptor.
#[derive(Debug, Clone, Copy)]
pub struct VfsNode {
    pub active: bool,
    pub path: &'static str,
    pub kind: NodeKind,
    pub data: &'static [u8],
}

impl VfsNode {
    const fn empty() -> Self {
        Self {
            active: false,
            path: "",
            kind: NodeKind::RegularFile,
            data: &[],
        }
    }
}

static VFS_TABLE: SpinLock<[VfsNode; MAX_NODES]> = SpinLock::new([VfsNode::empty(); MAX_NODES]);

/// Mount the default early RamFS tree (`/etc`, `/proc`, `/dev`).
pub fn init() {
    register_node(
        "/etc/os-release",
        NodeKind::RegularFile,
        b"NAME=\"Lucid OS\"\nINIT=\"Gumball\"\nVERSION=\"0.5.0\"\nID=lucid\nABIS=\"darwin,linux\"\n",
    );
    register_node("/etc/hostname", NodeKind::RegularFile, b"lucid\n");
    register_node(
        "/proc/version",
        NodeKind::RegularFile,
        b"Lucid Kernel 0.5.0 Hybrid (Darwin Mach-O/.kext + Linux ELF64/.ko)\n",
    );
    register_node("/dev/console", NodeKind::CharDevice, b"");
    register_node("/dev/null", NodeKind::CharDevice, b"");
}

/// Register a new static file or device node in the VFS table.
pub fn register_node(path: &'static str, kind: NodeKind, data: &'static [u8]) -> bool {
    let mut table = VFS_TABLE.lock();
    for slot in table.iter_mut() {
        if !slot.active {
            *slot = VfsNode {
                active: true,
                path,
                kind,
                data,
            };
            return true;
        }
    }
    false
}

/// Read the byte slice of a regular file by absolute path.
pub fn read_file(path: &str) -> Option<&'static [u8]> {
    let table = VFS_TABLE.lock();
    for node in table.iter() {
        if node.active && node.path == path {
            return Some(node.data);
        }
    }
    None
}

/// Return a snapshot of all registered VFS nodes for directory listing (`gsh ls`).
pub fn snapshot_nodes() -> [VfsNode; MAX_NODES] {
    *VFS_TABLE.lock()
}

/// Return the number of active nodes currently mounted in the VFS.
pub fn node_count() -> usize {
    VFS_TABLE.lock().iter().filter(|n| n.active).count()
}
