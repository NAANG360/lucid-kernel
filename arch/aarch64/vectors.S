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
