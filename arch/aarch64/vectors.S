.section .text.vectors, "ax"
.balign 2048
.global exception_vectors
exception_vectors:
    // =========================================================================
    // Group 0: Current EL with SP0
    // =========================================================================
    .balign 128
    b       .Lsync_trap
    .balign 128
    b       .Lirq_trap
    .balign 128
    b       .Lfiq_trap
    .balign 128
    b       .Lserror_trap

    // =========================================================================
    // Group 1: Current EL with SPx
    // =========================================================================
    .balign 128
    b       .Lsync_trap
    .balign 128
    b       .Lirq_trap
    .balign 128
    b       .Lfiq_trap
    .balign 128
    b       .Lserror_trap

    // =========================================================================
    // Group 2: Lower EL using AArch64 (EL0 userspace Linux & Darwin binaries)
    // =========================================================================
    .balign 128
    b       .Lsync_trap
    .balign 128
    b       .Lirq_trap
    .balign 128
    b       .Lfiq_trap
    .balign 128
    b       .Lserror_trap

    // =========================================================================
    // Group 3: Lower EL using AArch32
    // =========================================================================
    .balign 128
    b       .Lsync_trap
    .balign 128
    b       .Lirq_trap
    .balign 128
    b       .Lfiq_trap
    .balign 128
    b       .Lserror_trap

.macro SAVE_TRAP_FRAME
    sub     sp, sp, #288
    stp     x0,  x1,  [sp, #0]
    stp     x2,  x3,  [sp, #16]
    stp     x4,  x5,  [sp, #32]
    stp     x6,  x7,  [sp, #48]
    stp     x8,  x9,  [sp, #64]
    stp     x10, x11, [sp, #80]
    stp     x12, x13, [sp, #96]
    stp     x14, x15, [sp, #112]
    stp     x16, x17, [sp, #128]
    stp     x18, x19, [sp, #144]
    stp     x20, x21, [sp, #160]
    stp     x22, x23, [sp, #176]
    stp     x24, x25, [sp, #192]
    stp     x26, x27, [sp, #208]
    stp     x28, x29, [sp, #224]

    mrs     x0, elr_el1
    stp     x30, x0,  [sp, #240]

    mrs     x0, spsr_el1
    mrs     x1, esr_el1
    stp     x0,  x1,  [sp, #256]

    mrs     x0, far_el1
    mrs     x1, sp_el0
    stp     x0,  x1,  [sp, #272]
.endm

.macro RESTORE_TRAP_FRAME
    ldp     x0,  x1,  [sp, #256]
    msr     spsr_el1, x0

    ldp     x30, x0,  [sp, #240]
    msr     elr_el1, x0

    ldr     x0, [sp, #280]
    msr     sp_el0, x0

    ldp     x28, x29, [sp, #224]
    ldp     x26, x27, [sp, #208]
    ldp     x24, x25, [sp, #192]
    ldp     x22, x23, [sp, #176]
    ldp     x20, x21, [sp, #160]
    ldp     x18, x19, [sp, #144]
    ldp     x16, x17, [sp, #128]
    ldp     x14, x15, [sp, #112]
    ldp     x12, x13, [sp, #96]
    ldp     x10, x11, [sp, #80]
    ldp     x8,  x9,  [sp, #64]
    ldp     x6,  x7,  [sp, #48]
    ldp     x4,  x5,  [sp, #32]
    ldp     x2,  x3,  [sp, #16]
    ldp     x0,  x1,  [sp, #0]
    add     sp, sp, #288
    eret
.endm

.Lsync_trap:
    SAVE_TRAP_FRAME
    mov     x0, sp
    bl      aarch64_sync_handler
    RESTORE_TRAP_FRAME

.Lirq_trap:
    SAVE_TRAP_FRAME
    mov     x0, sp
    bl      aarch64_irq_handler
    RESTORE_TRAP_FRAME

.Lfiq_trap:
.Lserror_trap:
    SAVE_TRAP_FRAME
    mov     x0, sp
    bl      aarch64_unhandled_trap
    RESTORE_TRAP_FRAME

// =============================================================================
// EL1 -> EL0 userspace transition & clean exit trampoline
// extern "C" fn enter_el0_and_return(entry: usize, user_sp: usize) -> i32
// =============================================================================
.section .text, "ax"
.balign 4
.global enter_el0_and_return
enter_el0_and_return:
    sub     sp, sp, #96
    stp     x19, x20, [sp, #0]
    stp     x21, x22, [sp, #16]
    stp     x23, x24, [sp, #32]
    stp     x25, x26, [sp, #48]
    stp     x27, x28, [sp, #64]
    stp     x29, x30, [sp, #80]

    adrp    x2, el1_return_sp
    add     x2, x2, :lo12:el1_return_sp
    mov     x3, sp
    str     x3, [x2]

    msr     sp_el0, x1
    msr     elr_el1, x0
    mov     x2, #0x3c0              // EL0t (bits [3:0]=0), AArch64, DAIF masked
    msr     spsr_el1, x2
    isb
    eret

.global el1_return_from_el0
el1_return_from_el0:
    adrp    x2, el1_return_sp
    add     x2, x2, :lo12:el1_return_sp
    ldr     x3, [x2]
    mov     sp, x3

    ldp     x19, x20, [sp, #0]
    ldp     x21, x22, [sp, #16]
    ldp     x23, x24, [sp, #32]
    ldp     x25, x26, [sp, #48]
    ldp     x27, x28, [sp, #64]
    ldp     x29, x30, [sp, #80]
    add     sp, sp, #96
    ret

// =============================================================================
// Minimal EL0 Darwin userspace payload (executes in unprivileged EL0t)
// =============================================================================
.balign 4
.global el0_gumball_probe
el0_gumball_probe:
    // 1. Darwin BSD SYS_write (4): write(1, msg, len)
    mov     x16, #4
    mov     x0, #1
    adr     x1, .Lel0_msg
    mov     x2, #(.Lel0_msg_end - .Lel0_msg)
    svc     #0x80

    // 2. Darwin BSD SYS_exit (1): exit(0)
    mov     x16, #1
    mov     x0, #0
    svc     #0x80

.Lel0_hang:
    b       .Lel0_hang

.Lel0_msg:
    .ascii  "[el0-darwin] Hello from genuine EL0 userspace!\n"
.Lel0_msg_end:

.section .bss
.balign 8
el1_return_sp:
    .quad   0
