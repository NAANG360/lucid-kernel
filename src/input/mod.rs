//! # Unified Input Event Subsystem (`input`)
//!
//! Hardware-agnostic ring buffer for keyboard, pointer (mouse/trackpad), and
//! touchscreen events. Device drivers (PL011/COM1 UART, PS/2, VirtIO-Input,
//! USB HID, I2C touchscreens) push timestamped [`InputEvent`] records here;
//! `gsh` and future UI compositors consume them cleanly without touching hardware.

use crate::kernel::sync::SpinLock;
use crate::time;

/// Capacity of the lock-protected kernel input ring buffer.
pub const INPUT_QUEUE_CAPACITY: usize = 64;

/// Normalized input event payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEventKind {
    None,
    KeyDown { keycode: u16, ascii: u8 },
    KeyUp { keycode: u16 },
    PointerMove { x: i32, y: i32 },
    PointerButton { button: u8, pressed: bool },
    Touch { slot: u8, x: i32, y: i32, down: bool },
}

/// Timestamped input event stored in the kernel event queue.
#[derive(Debug, Clone, Copy)]
pub struct InputEvent {
    pub timestamp_us: u64,
    pub kind: InputEventKind,
}

impl InputEvent {
    const fn empty() -> Self {
        Self {
            timestamp_us: 0,
            kind: InputEventKind::None,
        }
    }
}

struct InputQueue {
    buf: [InputEvent; INPUT_QUEUE_CAPACITY],
    head: usize,
    tail: usize,
    count: usize,
    total_pushed: u64,
}

impl InputQueue {
    const fn new() -> Self {
        Self {
            buf: [InputEvent::empty(); INPUT_QUEUE_CAPACITY],
            head: 0,
            tail: 0,
            count: 0,
            total_pushed: 0,
        }
    }

    fn push(&mut self, kind: InputEventKind) {
        let ev = InputEvent {
            timestamp_us: time::uptime_us(),
            kind,
        };
        if self.count == INPUT_QUEUE_CAPACITY {
            // Overwrite oldest event on overflow so the UI always sees fresh input.
            self.head = (self.head + 1) % INPUT_QUEUE_CAPACITY;
            self.count -= 1;
        }
        self.buf[self.tail] = ev;
        self.tail = (self.tail + 1) % INPUT_QUEUE_CAPACITY;
        self.count += 1;
        self.total_pushed += 1;
    }

    fn pop(&mut self) -> Option<InputEvent> {
        if self.count == 0 {
            return None;
        }
        let ev = self.buf[self.head];
        self.head = (self.head + 1) % INPUT_QUEUE_CAPACITY;
        self.count -= 1;
        Some(ev)
    }
}

static INPUT_QUEUE: SpinLock<InputQueue> = SpinLock::new(InputQueue::new());

/// Push a hardware-agnostic input event into the global queue with a monotonic timestamp.
pub fn push(kind: InputEventKind) {
    INPUT_QUEUE.lock().push(kind);
}

/// Pop the oldest pending input event, or `None` if the queue is empty.
pub fn pop() -> Option<InputEvent> {
    INPUT_QUEUE.lock().pop()
}

/// Return `(pending_events, total_events_seen)` for diagnostics.
pub fn stats() -> (usize, u64) {
    let q = INPUT_QUEUE.lock();
    (q.count, q.total_pushed)
}
