use super::SyscallFrame;
use crate::core::{ipc, task};

// Darwin errno constants
const ENOSYS: i64 = 78;
const EBADF: i64 = 9;
const ENOMEM: i64 = 12;

/// Dispatch Darwin Mach traps (negative syscall number) and BSD syscalls (positive).
pub fn dispatch(frame: &mut SyscallFrame) {
    if frame.num < 0 {
        dispatch_mach_trap(frame);
    } else {
        dispatch_bsd_syscall(frame);
    }
}

fn dispatch_mach_trap(frame: &mut SyscallFrame) {
    let current = task::current();
    frame.carry_err = false;

    match frame.num {
        // mach_reply_port (-26)
        -26 => {
            frame.ret = ipc::port_allocate(current.pid).unwrap_or(0) as i64;
        }
        // task_self_trap (-28)
        -28 => {
            frame.ret = current.task_port as i64;
        }
        // host_self_trap (-29)
        -29 => {
            frame.ret = current.host_port as i64;
        }
        // thread_self_trap (-27)
        -27 => {
            frame.ret = current.tid as i64;
        }
        // mach_msg_trap (-31) / mach_msg2_trap (-47)
        -31 | -47 => {
            // Full copyin/copyout userspace Mach message path wires up with EL0 VMM
            frame.ret = 0; // KERN_SUCCESS stub
        }
        // mach_timebase_info_trap (-89)
        -89 => {
            frame.ret = 0; // KERN_SUCCESS
        }
        _ => {
            frame.carry_err = true;
            frame.ret = ENOSYS;
        }
    }
}

fn dispatch_bsd_syscall(frame: &mut SyscallFrame) {
    let current = task::current();
    frame.carry_err = false;

    match frame.num {
        // SYS_exit (1)
        1 => {
            crate::kprintln!("[darwin] pid={} exit({})", current.pid, frame.args[0] as i32);
            frame.ret = 0;
        }
        // SYS_write (4): write(fd, buf, count)
        4 => {
            let fd = frame.args[0];
            let buf_ptr = frame.args[1] as *const u8;
            let len = frame.args[2] as usize;
            if fd == 1 || fd == 2 {
                if !buf_ptr.is_null() && len <= 4096 {
                    let bytes = unsafe { core::slice::from_raw_parts(buf_ptr, len) };
                    if let Ok(s) = core::str::from_utf8(bytes) {
                        crate::kprint!("{}", s);
                    }
                    frame.ret = len as i64;
                } else {
                    frame.carry_err = true;
                    frame.ret = ENOMEM;
                }
            } else {
                frame.carry_err = true;
                frame.ret = EBADF;
            }
        }
        // SYS_getpid (20)
        20 => {
            frame.ret = current.pid as i64;
        }
        // SYS_getuid (24) / SYS_getgid (47)
        24 | 47 => {
            frame.ret = 0; // root
        }
        // SYS_thread_selfid (372)
        372 => {
            frame.ret = current.tid as i64;
        }
        _ => {
            frame.carry_err = true;
            frame.ret = ENOSYS;
        }
    }
}
