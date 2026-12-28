//! # Multi-ABI Syscall Router
//!
//! Architecture trap handlers (`AArch64` `VBAR_EL1` and `x86_64` `LSTAR`) normalize
//! hardware registers into [`SyscallFrame`] and hand off to [`dispatch`].
//!
//! ## Calling Convention Summary
//! | Personality | AArch64 Trap | AArch64 Number Reg | x86_64 Number Reg | Error Signaling |
//! |---|---|---|---|---|
//! | **Linux** | `svc #0` | `x8` | `rax` | Negative `-errno` in `x0` / `rax` |
//! | **Darwin** | `svc #0x80` | `x16` (`>=0` BSD, `<0` Mach) | `rax` (class-tagged upper byte) | Carry flag (`PSTATE.C` / `RFLAGS.CF`) + positive `errno` |
//! | **Lucid** | `svc #0x4c` | `x8` | Reserved | Negative `-errno` |

pub mod darwin;
pub mod linux;

/// Execution personality assigned to each process by the binary loader (`src/loader`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Personality {
    /// Native Lucid capability & Mach-port-based ABI.
    Lucid,
    /// Linux ELF64 ABI (`syscall` on x86_64, `svc #0` on AArch64).
    Linux,
    /// Darwin Mach-O 64-bit ABI (BSD syscalls + Mach traps).
    Darwin,
}

/// Architecture-independent normalized syscall frame.
///
/// Trap handlers populate `num` and `args`, call [`dispatch`], and write `ret`
/// (and `carry_err` for Darwin) back into the saved user register context.
#[derive(Debug, Default, Clone, Copy)]
pub struct SyscallFrame {
    /// Normalized syscall number (for Darwin, negative values denote Mach traps).
    pub num: i64,
    /// Up to 6 raw register arguments (`x0..x5` on AArch64, `rdi/rsi/rdx/r10/r8/r9` on x86_64).
    pub args: [u64; 6],
    /// Return value written back to `x0` / `rax`.
    pub ret: i64,
    /// If `true`, the Darwin trap return sets the CPU Carry flag (`PSTATE.C` / `RFLAGS.CF`).
    pub carry_err: bool,
}

/// Route a normalized syscall to the active process's [`Personality`] handler.
pub fn dispatch(personality: Personality, frame: &mut SyscallFrame) {
    match personality {
        Personality::Lucid => dispatch_lucid(frame),
        Personality::Linux => linux::dispatch(frame),
        Personality::Darwin => darwin::dispatch(frame),
    }
}

/// Native Lucid ABI dispatcher (placeholder until capability syscalls are defined).
fn dispatch_lucid(frame: &mut SyscallFrame) {
    frame.ret = -38; // -ENOSYS
}
