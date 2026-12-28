//! # Virtual Filesystem & Early RamFS (`fs`)

use crate::kernel::sync::SpinLock;

pub const MAX_NODES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Directory,
    RegularFile,
    CharDevice,
}

#[derive(Debug, Clone, Copy)]
pub struct VfsNode {
    pub active: bool,
    pub path: &'static str,
    pub kind: NodeKind,
    pub data: &'static [u8],
}

impl VfsNode {
    const fn empty() -> Self {
        Self { active: false, path: "", kind: NodeKind::RegularFile, data: &[] }
    }
}

static VFS_TABLE: SpinLock<[VfsNode; MAX_NODES]> = SpinLock::new([VfsNode::empty(); MAX_NODES]);

pub fn init() {
    register_node("/home/lucid/Desktop", NodeKind::Directory, b"");
    register_node("/home/lucid/Documents", NodeKind::Directory, b"");
    register_node("/home/lucid/Downloads", NodeKind::Directory, b"");
    register_node("/home/lucid/Pictures", NodeKind::Directory, b"");
    register_node("/home/lucid/Videos", NodeKind::Directory, b"");
    register_node("/home/lucid/violet_dusk.png", NodeKind::RegularFile, b"PNG:cosmosOS-Violet-1280x720");
    register_node("/home/lucid/lucid_demo.mp4", NodeKind::RegularFile, b"MP4:LucidOS-Preview-01:42");
    register_node("/home/lucid/.Trash", NodeKind::Directory, b"");
    register_node(
        "/home/lucid/README.txt",
        NodeKind::RegularFile,
        b"Welcome to Lucid OS 0.9.6.\nNative frosted-glass desktop with Start popover, Files, Prism, and Settings.\n",
    );
    register_node(
        "/home/lucid/notes.md",
        NodeKind::RegularFile,
        b"# Lucid OS Notes\n- Native formats: .lbin, .llib, .lkx\n- Shell: gsh (PID 1 Gumball)\n",
    );

    register_node("/Applications/Files.lbin", NodeKind::RegularFile, b"LBIN:lucid-files");
    register_node("/Applications/Prism.lbin", NodeKind::RegularFile, b"LBIN:lucid-prism");
    register_node("/Applications/Terminal.lbin", NodeKind::RegularFile, b"LBIN:gsh-term");
    register_node("/Applications/Monitor.lbin", NodeKind::RegularFile, b"LBIN:lucid-monitor");
    register_node("/Applications/Modules.lbin", NodeKind::RegularFile, b"LBIN:lucid-modules");
    register_node("/Applications/Settings.lbin", NodeKind::RegularFile, b"LBIN:lucid-settings");

    register_node(
        "/etc/os-release",
        NodeKind::RegularFile,
        b"NAME=\"Lucid\"\nINIT=\"Gumball\"\nVERSION=\"0.9.6\"\nID=lucid\nFORMATS=\"lkx,llib,lbin\"\n",
    );
    register_node("/etc/hostname", NodeKind::RegularFile, b"lucid\n");
    register_node(
        "/proc/version",
        NodeKind::RegularFile,
        b"Lucid Kernel 0.9.6 (Gumball PID 1)\n",
    );
    register_node("/dev/console", NodeKind::CharDevice, b"");
    register_node("/dev/null", NodeKind::CharDevice, b"");
}

pub fn register_node(path: &'static str, kind: NodeKind, data: &'static [u8]) -> bool {
    let mut table = VFS_TABLE.lock();
    for slot in table.iter_mut() {
        if !slot.active {
            *slot = VfsNode { active: true, path, kind, data };
            return true;
        }
    }
    false
}

pub fn read_file(path: &str) -> Option<&'static [u8]> {
    let table = VFS_TABLE.lock();
    for node in table.iter() {
        if node.active && node.path == path {
            return Some(node.data);
        }
    }
    None
}

pub fn snapshot_nodes() -> [VfsNode; MAX_NODES] {
    *VFS_TABLE.lock()
}

pub fn node_count() -> usize {
    VFS_TABLE.lock().iter().filter(|n| n.active).count()
}
