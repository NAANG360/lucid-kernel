use super::ipc::{self, PortName};
use super::sync::SpinLock;
use crate::abi::Personality;

pub const MAX_TASKS: usize = 96;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Unused,
    Ready,
    Running,
    Exited(i32),
}

#[derive(Debug, Clone, Copy)]
pub struct Task {
    pub pid: u32,
    pub tid: u32,
    pub name: &'static str,
    pub personality: Personality,
    pub task_port: PortName,
    pub host_port: PortName,
    pub bootstrap_port: PortName,
    pub state: TaskState,
}

impl Task {
    const fn empty() -> Self {
        Self {
            pid: 0,
            tid: 0,
            name: "",
            personality: Personality::Lucid,
            task_port: 0,
            host_port: 0,
            bootstrap_port: 0,
            state: TaskState::Unused,
        }
    }
}

struct TaskManager {
    tasks: [Task; MAX_TASKS],
    current: usize,
    next_pid: u32,
    host_port: PortName,
    bootstrap_port: PortName,
}

impl TaskManager {
    const fn new() -> Self {
        Self {
            tasks: [Task::empty(); MAX_TASKS],
            current: 0,
            next_pid: 1,
            host_port: 0,
            bootstrap_port: 0,
        }
    }
}

static TASK_MGR: SpinLock<TaskManager> = SpinLock::new(TaskManager::new());

/// Initialize kernel task (PID 0), global host port, and Gumball bootstrap port.
pub fn init() {
    let host_port = ipc::port_allocate(0).expect("failed to allocate host_port");
    let bootstrap_port = ipc::port_allocate(0).expect("failed to allocate bootstrap_port");
    let kernel_task_port = ipc::port_allocate(0).expect("failed to allocate kernel_task_port");

    let mut mgr = TASK_MGR.lock();
    mgr.host_port = host_port;
    mgr.bootstrap_port = bootstrap_port;
    mgr.tasks[0] = Task {
        pid: 0,
        tid: 1,
        name: "kernel_task",
        personality: Personality::Lucid,
        task_port: kernel_task_port,
        host_port,
        bootstrap_port,
        state: TaskState::Running,
    };
    mgr.current = 0;
}

pub fn spawn(name: &'static str, personality: Personality) -> Option<u32> {
    let mut mgr = TASK_MGR.lock();
    let pid = mgr.next_pid;
    let host_port = mgr.host_port;
    let bootstrap_port = mgr.bootstrap_port;
    let task_port = ipc::port_allocate(pid)?;

    for slot in mgr.tasks.iter_mut() {
        if slot.state == TaskState::Unused {
            *slot = Task {
                pid,
                tid: pid * 10 + 1,
                name,
                personality,
                task_port,
                host_port,
                bootstrap_port,
                state: TaskState::Ready,
            };
            mgr.next_pid += 1;
            return Some(pid);
        }
    }
    None
}

pub fn current() -> Task {
    let mgr = TASK_MGR.lock();
    mgr.tasks[mgr.current]
}

pub fn bootstrap_port() -> PortName {
    TASK_MGR.lock().bootstrap_port
}

pub fn snapshot_tasks() -> [Task; MAX_TASKS] {
    TASK_MGR.lock().tasks
}
