//! # AArch64 Exception & Syscall Vector Dispatch
//!
//! Installs `VBAR_EL1` pointing to the 2 KB-aligned vector table in
//! `arch/aarch64/vectors.S` and decodes synchronous `SVC` traps into Lucid's
//! multi-ABI router (`src/abi`).
//!
//! ## EL1 <-> EL0 Transition Contract
//! `enter_el0_and_return(entry, user_sp)` saves callee-saved EL1 registers (`x19..x30`)
//! and `sp` into `el1_return_sp`, then `eret`s into EL0t (`SPSR_EL1 = 0x3c0`).
//! When the EL0 task invokes Darwin `SYS_exit` (1) or Linux `SYS_exit`/`exit_group` (93/94),
//! [`aarch64_sync_handler`] unwinds cleanly back to the EL1 caller via `el1_return_from_el0`.

use core::arch::{asm, global_asm};
use crate::abi::{self, Personality, SyscallFrame};

global_asm!(include_str!("../../../arch/aarch64/vectors.S"));

extern "C" {
    static exception_vectors: u8;
    /// Drop from EL1 to EL0 at `entry` with `user_sp`, returning the task's exit code.
    pub fn enter_el0_and_return(entry: usize, user_sp: usize) -> i32;
    /// Unwind an EL0 exit trap back to the saved EL1 stack frame.
    fn el1_return_from_el0(exit_code: i32) -> !;
    /// Built-in minimal EL0 Darwin probe payload (writes to fd 1 and exits 0).
    pub fn el0_gumball_probe();
}

/// Register frame pushed onto the EL1 stack by `SAVE_TRAP_FRAME` in `vectors.S`.
/// Layout must stay strictly synchronized with the assembly offsets (`0..288`).
#[repr(C)]
pub struct TrapFrame {
    pub x: [u64; 31],
    pub elr: u64,
    pub spsr: u64,
    pub esr: u64,
    pub far: u64,
    pub sp_el0: u64,
}

/// `ESR_EL1.EC` value for `SVC` executed in AArch64 state.
const EC_SVC_AARCH64: u64 = 0x15;
/// `PSTATE.C` (Carry) flag bit in `SPSR_EL1` — set on Darwin syscall error.
const PSTATE_CARRY: u64 = 1 << 29;

/// Program `VBAR_EL1` with our exception vector table and synchronize with `isb`.
pub fn init_vectors() {
    let vbar = unsafe { &exception_vectors as *const u8 as u64 };
    unsafe {
        asm!(
            "msr vbar_el1, {vbar}",
            "isb",
            vbar = in(reg) vbar,
            options(nomem, nostack)
        );
    }
}

/// Synchronous exception handler called from `vectors.S`.
#[no_mangle]
pub extern "C" fn aarch64_sync_handler(frame: &mut TrapFrame) {
    let ec = (frame.esr >> 26) & 0x3f;
    let iss = frame.esr & 0x01ff_ffff;
    // SPSR_EL1[3:0] == 0b0000 indicates the exception originated in EL0t (userspace).
    let from_el0 = (frame.spsr & 0xf) == 0;

    if ec == EC_SVC_AARCH64 {
        let imm = (iss & 0xffff) as u16;
        match imm {
            // Linux AArch64 ABI: `svc #0`, syscall number in `x8`
            0x00 => {
                let num = frame.x[8] as i64;
                if from_el0 && (num == 93 || num == 94) {
                    let code = frame.x[0] as i32;
                    crate::kprintln!(
                        "[PASS] EL0 -> EL1 Return : Linux exit({}) from EL0 (SPSR={:#x})",
                        code, frame.spsr
                    );
                    unsafe { el1_return_from_el0(code) };
                }
                let mut sc = SyscallFrame {
                    num,
                    args: [
                        frame.x[0], frame.x[1], frame.x[2],
                        frame.x[3], frame.x[4], frame.x[5],
                    ],
                    ret: 0,
                    carry_err: false,
                };
                abi::dispatch(Personality::Linux, &mut sc);
                frame.x[0] = sc.ret as u64;
                return;
            }
            // Darwin (macOS / iOS) AArch64 ABI: `svc #0x80`, `x16` (>=0 BSD, <0 Mach)
            0x80 => {
                let num = frame.x[16] as i64;
                if from_el0 && num == 1 {
                    let code = frame.x[0] as i32;
                    crate::kprintln!(
                        "[PASS] EL0 -> EL1 Return : Darwin exit({}) from EL0 (SPSR={:#x})",
                        code, frame.spsr
                    );
                    unsafe { el1_return_from_el0(code) };
                }
                let mut sc = SyscallFrame {
                    num,
                    args: [
                        frame.x[0], frame.x[1], frame.x[2],
                        frame.x[3], frame.x[4], frame.x[5],
                    ],
                    ret: 0,
                    carry_err: false,
                };
                abi::dispatch(Personality::Darwin, &mut sc);
                frame.x[0] = sc.ret as u64;
                if sc.carry_err {
                    frame.spsr |= PSTATE_CARRY;
                } else {
                    frame.spsr &= !PSTATE_CARRY;
                }
                return;
            }
            // Native Lucid ABI: `svc #0x4c` ('L')
            0x4c => {
                let mut sc = SyscallFrame {
                    num: frame.x[8] as i64,
                    args: [
                        frame.x[0], frame.x[1], frame.x[2],
                        frame.x[3], frame.x[4], frame.x[5],
                    ],
                    ret: 0,
                    carry_err: false,
                };
                abi::dispatch(Personality::Lucid, &mut sc);
                frame.x[0] = sc.ret as u64;
                return;
            }
            _ => {}
        }
    }

    crate::kprintln!(
        "\n[TRAP] Unhandled AArch64 sync exception: EC={:#04x} ISS={:#09x} ELR={:#018x} FAR={:#018x}",
        ec, iss, frame.elr, frame.far
    );
    super::halt_forever();
}

/// IRQ exception stub (GICv2/v3 timer and peripheral dispatch lands in Milestone 5).
#[no_mangle]
pub extern "C" fn aarch64_irq_handler(_frame: &mut TrapFrame) {}

/// Fatal FIQ / SError handler.
#[no_mangle]
pub extern "C" fn aarch64_unhandled_trap(frame: &mut TrapFrame) {
    crate::kprintln!(
        "\n[TRAP] Fatal FIQ/SError: ESR={:#018x} ELR={:#018x} FAR={:#018x}",
        frame.esr, frame.elr, frame.far
    );
    super::halt_forever();
}
