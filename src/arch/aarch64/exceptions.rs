use core::arch::{asm, global_asm};
use crate::abi::{self, Personality, SyscallFrame};

global_asm!(include_str!("../../../arch/aarch64/vectors.S"));

extern "C" {
    static exception_vectors: u8;
    pub fn enter_el0_and_return(entry: usize, user_sp: usize) -> i32;
    fn el1_return_from_el0(exit_code: i32) -> !;
    pub fn el0_gumball_probe();
}

/// Saved register state pushed by `arch/aarch64/vectors.S`.
#[repr(C)]
pub struct TrapFrame {
    pub x: [u64; 31],
    pub elr: u64,
    pub spsr: u64,
    pub esr: u64,
    pub far: u64,
    pub sp_el0: u64,
}

const EC_SVC_AARCH64: u64 = 0x15;
const PSTATE_CARRY: u64 = 1 << 29;

/// Install `VBAR_EL1` pointing to our 2KB-aligned vector table.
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

#[no_mangle]
pub extern "C" fn aarch64_sync_handler(frame: &mut TrapFrame) {
    let ec = (frame.esr >> 26) & 0x3f;
    let iss = frame.esr & 0x01ff_ffff;
    let from_el0 = (frame.spsr & 0xf) == 0;

    if ec == EC_SVC_AARCH64 {
        let imm = (iss & 0xffff) as u16;
        match imm {
            // Linux AArch64 ABI: svc #0, syscall number in x8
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
            // Darwin (macOS / iOS) AArch64 ABI: svc #0x80, x16 (>=0 BSD, <0 Mach)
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
            // Native Lucid ABI: svc #0x4c ('L')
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

#[no_mangle]
pub extern "C" fn aarch64_irq_handler(_frame: &mut TrapFrame) {
    // GICv2/v3 dispatch wires up in Milestone 5
}

#[no_mangle]
pub extern "C" fn aarch64_unhandled_trap(frame: &mut TrapFrame) {
    crate::kprintln!(
        "\n[TRAP] Fatal FIQ/SError: ESR={:#018x} ELR={:#018x} FAR={:#018x}",
        frame.esr, frame.elr, frame.far
    );
    super::halt_forever();
}
