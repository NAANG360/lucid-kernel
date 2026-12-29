//! # Mach-Compatible IPC Core
//!
//! Provides fixed-capacity kernel port tables and message queues modeled on XNU's
//! Mach IPC (`mach_msg_header_t`). Used by Darwin traps (`task_self_trap`,
//! `mach_reply_port`, `mach_msg_trap`) and Gumball's PID 1 bootstrap registry.
//!
//! ## Port Naming Convention
//! - Port `0` is reserved as `MACH_PORT_NULL` and is never allocated.
//! - Valid port names start at `1..MAX_PORTS`.

use super::sync::SpinLock;

pub const MAX_PORTS: usize = 192;
pub const MAX_MSG_QUEUE: usize = 4;
pub const MAX_MSG_SIZE: usize = 128;

/// Userspace-visible Mach port handle (`mach_port_name_t`).
pub type PortName = u32;

/// Binary-compatible `mach_msg_header_t` prefix for IPC messages.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MachMsgHeader {
    pub msgh_bits: u32,
    pub msgh_size: u32,
    pub msgh_remote_port: PortName,
    pub msgh_local_port: PortName,
    pub msgh_voucher_port: PortName,
    pub msgh_id: i32,
}

/// Fixed-size in-kernel IPC message envelope.
#[derive(Clone, Copy)]
pub struct IpcMessage {
    pub header: MachMsgHeader,
    pub payload_len: usize,
    pub payload: [u8; MAX_MSG_SIZE],
}

impl IpcMessage {
    pub const fn empty() -> Self {
        Self {
            header: MachMsgHeader {
                msgh_bits: 0,
                msgh_size: 0,
                msgh_remote_port: 0,
                msgh_local_port: 0,
                msgh_voucher_port: 0,
                msgh_id: 0,
            },
            payload_len: 0,
            payload: [0; MAX_MSG_SIZE],
        }
    }
}

#[derive(Clone, Copy)]
struct PortSlot {
    active: bool,
    owner_pid: u32,
    head: usize,
    tail: usize,
    count: usize,
    queue: [IpcMessage; MAX_MSG_QUEUE],
}

impl PortSlot {
    const fn empty() -> Self {
        Self {
            active: false,
            owner_pid: 0,
            head: 0,
            tail: 0,
            count: 0,
            queue: [IpcMessage::empty(); MAX_MSG_QUEUE],
        }
    }
}

struct PortTable {
    ports: [PortSlot; MAX_PORTS],
}

impl PortTable {
    const fn new() -> Self {
        Self {
            ports: [PortSlot::empty(); MAX_PORTS],
        }
    }

    fn allocate(&mut self, owner_pid: u32) -> Option<PortName> {
        for idx in 1..MAX_PORTS {
            if !self.ports[idx].active {
                self.ports[idx] = PortSlot::empty();
                self.ports[idx].active = true;
                self.ports[idx].owner_pid = owner_pid;
                return Some(idx as PortName);
            }
        }
        None
    }

    fn deallocate(&mut self, port: PortName) -> bool {
        let idx = port as usize;
        if idx == 0 || idx >= MAX_PORTS || !self.ports[idx].active {
            return false;
        }
        self.ports[idx].active = false;
        true
    }

    fn send(&mut self, port: PortName, msg: IpcMessage) -> Result<(), i32> {
        let idx = port as usize;
        if idx == 0 || idx >= MAX_PORTS || !self.ports[idx].active {
            return Err(15); // KERN_INVALID_NAME
        }
        let slot = &mut self.ports[idx];
        if slot.count >= MAX_MSG_QUEUE {
            return Err(0x1000_0004); // MACH_SEND_TIMED_OUT (queue full)
        }
        slot.queue[slot.tail] = msg;
        slot.tail = (slot.tail + 1) % MAX_MSG_QUEUE;
        slot.count += 1;
        Ok(())
    }

    fn recv(&mut self, port: PortName) -> Result<IpcMessage, i32> {
        let idx = port as usize;
        if idx == 0 || idx >= MAX_PORTS || !self.ports[idx].active {
            return Err(15); // KERN_INVALID_NAME
        }
        let slot = &mut self.ports[idx];
        if slot.count == 0 {
            return Err(0x1000_4003); // MACH_RCV_TIMED_OUT (queue empty)
        }
        let msg = slot.queue[slot.head];
        slot.head = (slot.head + 1) % MAX_MSG_QUEUE;
        slot.count -= 1;
        Ok(msg)
    }

    fn active_count(&self) -> usize {
        self.ports.iter().filter(|p| p.active).count()
    }
}

static PORT_TABLE: SpinLock<PortTable> = SpinLock::new(PortTable::new());

/// Allocate a new Mach port owned by `owner_pid`.
pub fn port_allocate(owner_pid: u32) -> Option<PortName> {
    PORT_TABLE.lock().allocate(owner_pid)
}

/// Release a previously allocated Mach port.
pub fn port_deallocate(port: PortName) -> bool {
    PORT_TABLE.lock().deallocate(port)
}

/// Enqueue `msg` onto `port`'s FIFO ring buffer.
pub fn msg_send(port: PortName, msg: IpcMessage) -> Result<(), i32> {
    PORT_TABLE.lock().send(port, msg)
}

/// Dequeue the oldest pending message from `port`.
pub fn msg_recv(port: PortName) -> Result<IpcMessage, i32> {
    PORT_TABLE.lock().recv(port)
}

/// Return the count of currently active Mach ports.
pub fn active_port_count() -> usize {
    PORT_TABLE.lock().active_count()
}
