use super::SyscallFrame;
use crate::kernel::task;

const ENOSYS: i64 = -38;
const EBADF: i64 = -9;

/// Dispatch Linux AArch64 / x86_64 syscalls.
pub fn dispatch(frame: &mut SyscallFrame) {
    let current = task::current();

    #[cfg(target_arch = "aarch64")]
    const SYS_WRITE: i64 = 64;
    #[cfg(target_arch = "aarch64")]
    const SYS_EXIT: i64 = 93;
    #[cfg(target_arch = "aarch64")]
    const SYS_EXIT_GROUP: i64 = 94;
    #[cfg(target_arch = "aarch64")]
    const SYS_GETPID: i64 = 172;

    #[cfg(target_arch = "x86_64")]
    const SYS_WRITE: i64 = 1;
    #[cfg(target_arch = "x86_64")]
    const SYS_EXIT: i64 = 60;
    #[cfg(target_arch = "x86_64")]
    const SYS_EXIT_GROUP: i64 = 231;
    #[cfg(target_arch = "x86_64")]
    const SYS_GETPID: i64 = 39;

    match frame.num {
        SYS_WRITE => {
            let fd = frame.args[0];
            let buf_ptr = frame.args[1] as *const u8;
            let len = frame.args[2] as usize;
            if (fd == 1 || fd == 2) && !buf_ptr.is_null() && len <= 4096 {
                let bytes = unsafe { core::slice::from_raw_parts(buf_ptr, len) };
                if let Ok(s) = core::str::from_utf8(bytes) {
                    crate::kprint!("{}", s);
                }
                frame.ret = len as i64;
            } else {
                frame.ret = EBADF;
            }
        }
        SYS_EXIT | SYS_EXIT_GROUP => {
            crate::kprintln!("[linux] pid={} exit({})", current.pid, frame.args[0] as i32);
            frame.ret = 0;
        }
        SYS_GETPID => {
            frame.ret = current.pid as i64;
        }
        _ => {
            frame.ret = ENOSYS;
        }
    }
}
