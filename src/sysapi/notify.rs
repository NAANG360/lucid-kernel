//! # Notification Center API (`sysapi::notify` / `org.lucid.notifyd`)

use crate::kernel::sync::SpinLock;
use crate::time;

pub const MAX_NOTIFICATIONS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

#[derive(Debug, Clone, Copy)]
pub struct Notification {
    pub active: bool,
    pub id: u32,
    pub app: &'static str,
    pub title: &'static str,
    pub body: [u8; 64],
    pub body_len: usize,
    pub urgency: Urgency,
    pub timestamp_ms: u64,
    pub read: bool,
}

impl Notification {
    const fn empty() -> Self {
        Self {
            active: false,
            id: 0,
            app: "",
            title: "",
            body: [0; 64],
            body_len: 0,
            urgency: Urgency::Normal,
            timestamp_ms: 0,
            read: false,
        }
    }

    pub fn body_str(&self) -> &str {
        core::str::from_utf8(&self.body[..self.body_len]).unwrap_or("")
    }
}

struct NotifyCenter {
    items: [Notification; MAX_NOTIFICATIONS],
    next_id: u32,
    dnd: bool,
}

impl NotifyCenter {
    const fn new() -> Self {
        Self {
            items: [Notification::empty(); MAX_NOTIFICATIONS],
            next_id: 1,
            dnd: false,
        }
    }
}

static NOTIFY: SpinLock<NotifyCenter> = SpinLock::new(NotifyCenter::new());

pub fn init() {
    push("gumballd", "System Ready", "34 background daemons online", Urgency::Low);
    push("wifid", "Connected to LucidWi-Fi", "5 GHz WPA3-SAE (192.168.1.42)", Urgency::Normal);
    push("diskd", "Volumes Mounted", "LucidRoot (240 GiB) & UserData verified", Urgency::Low);
}

pub fn push(app: &'static str, title: &'static str, body: &str, urgency: Urgency) -> u32 {
    let mut nc = NOTIFY.lock();
    let id = nc.next_id;
    nc.next_id += 1;
    let slot_idx = nc.items.iter().position(|n| !n.active).unwrap_or(0);
    let mut n = Notification::empty();
    n.active = true;
    n.id = id;
    n.app = app;
    n.title = title;
    n.urgency = urgency;
    n.timestamp_ms = time::uptime_ms();
    let bytes = body.as_bytes();
    let copy_len = bytes.len().min(64);
    n.body[..copy_len].copy_from_slice(&bytes[..copy_len]);
    n.body_len = copy_len;
    nc.items[slot_idx] = n;
    id
}

pub fn snapshot() -> ([Notification; MAX_NOTIFICATIONS], bool) {
    let nc = NOTIFY.lock();
    (nc.items, nc.dnd)
}

pub fn count() -> usize {
    NOTIFY.lock().items.iter().filter(|n| n.active).count()
}

pub fn toggle_dnd() -> bool {
    let mut nc = NOTIFY.lock();
    nc.dnd = !nc.dnd;
    nc.dnd
}

pub fn clear_all() {
    let mut nc = NOTIFY.lock();
    for item in nc.items.iter_mut() {
        item.active = false;
    }
}
