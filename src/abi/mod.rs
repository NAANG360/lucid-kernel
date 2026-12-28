/// Execution personality assigned to each process by the binary loader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Personality {
    /// Native Lucid capability & port-based ABI.
    Lucid,
    /// Linux ELF64 ABI (`syscall` / `svc #0`).
    Linux,
    /// Darwin Mach-O 64-bit ABI (BSD syscalls + Mach traps).
    Darwin,
}

/// Architecture-independent normalized syscall frame.
#[derive(Debug, Default, Clone, Copy)]
pub struct SyscallFrame {
    pub num: i64,
    pub args: [u64; 6],
    pub ret: i64,
    pub carry_err: bool,
}

/// Unified syscall router invoked from x86_64 LSTAR or AArch64 EL1 SVC handler.
pub fn dispatch(personality: Personality, frame: &mut SyscallFrame) {
    match personality {
        Personality::Lucid => dispatch_lucid(frame),
        Personality::Linux => dispatch_linux(frame),
        Personality::Darwin => dispatch_darwin(frame),
    }
}

fn dispatch_lucid(frame: &mut SyscallFrame) {
    // -ENOSYS placeholder until native capability syscalls are wired up
    frame.ret = -38;
}

fn dispatch_linux(frame: &mut SyscallFrame) {
    // Linux returns negative -errno in x0 / rax (-ENOSYS = -38)
    frame.ret = -38;
}

fn dispatch_darwin(frame: &mut SyscallFrame) {
    // Darwin signals error via Carry flag (PSTATE.C / RFLAGS.CF) + positive errno (ENOSYS = 78)
    frame.carry_err = true;
    frame.ret = 78;
}
