.section .text.head, "ax"
.global _head
_head:
    b       _start                  // 0x00: code0 - branch to kernel entry
    .word   0                       // 0x04: code1
    .quad   0x80000                 // 0x08: text_offset (512 KB)
    .quad   __kernel_size           // 0x10: image_size
    .quad   0xA                     // 0x18: flags (LE, 4KB pages, any phys)
    .quad   0                       // 0x20: res2
    .quad   0                       // 0x28: res3
    .quad   0                       // 0x30: res4
    .word   0x644d5241              // 0x38: magic ("ARM\x64")
    .word   0                       // 0x3C: res5

.section .text.boot, "ax"
.global _start
_start:
    // Save DTB pointer passed in x0 by QEMU / Qualcomm ABL
    mov     x19, x0

    // Mask all interrupts (DAIF)
    msr     daifset, #0xf

    // Park secondary cores during early single-core bring-up
    mrs     x1, mpidr_el1
    and     x1, x1, #0xff
    cbnz    x1, .Lpark_core

    // Check CurrentEL and drop from EL2 -> EL1h if needed
    mrs     x1, CurrentEL
    lsr     x1, x1, #2
    cmp     x1, #2
    b.ne    .Lel1_entry

    mov     x1, #(1 << 31)          // HCR_EL2.RW = 1 (EL1 is AArch64)
    msr     hcr_el2, x1

    mov     x1, #3                  // Allow EL1 timer/counter access
    msr     cnthctl_el2, x1
    msr     cntvoff_el2, xzr

    mov     x1, #0x3c5              // SPSR_EL2: DAIF masked, EL1h
    msr     spsr_el2, x1
    adr     x1, .Lel1_entry
    msr     elr_el2, x1
    eret

.Lel1_entry:
    // Zero .bss (8-byte aligned)
    adrp    x1, __bss_start
    add     x1, x1, :lo12:__bss_start
    adrp    x2, __bss_end
    add     x2, x2, :lo12:__bss_end
.Lbss_loop:
    cmp     x1, x2
    b.hs    .Lbss_done
    str     xzr, [x1], #8
    b       .Lbss_loop
.Lbss_done:

    // Set up 64 KB EL1 boot stack
    adrp    x1, __stack_top
    add     x1, x1, :lo12:__stack_top
    mov     sp, x1

    // Jump to Rust: kmain(dtb_ptr: usize)
    mov     x0, x19
    bl      kmain

.Lpark_core:
    wfe
    b       .Lpark_core
