ENTRY(_head)

/* QEMU virt: 0x40080000 | lavender (SDM660): 0x80080000 */
KERNEL_BASE = 0x40080000;

SECTIONS {
    . = KERNEL_BASE;
    __kernel_start = .;

    .text.boot : {
        KEEP(*(.text.head))
        *(.text.boot)
    }

    .text : ALIGN(4096) {
        *(.text .text.*)
    }

    .rodata : ALIGN(4096) {
        *(.rodata .rodata.*)
    }

    .data : ALIGN(4096) {
        *(.data .data.*)
    }

    .bss (NOLOAD) : ALIGN(4096) {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(8);
        __bss_end = .;
    }

    . = ALIGN(4096);
    __stack_bottom = .;
    . += 65536;
    __stack_top = .;

    __kernel_end = .;
    __kernel_size = __kernel_end - __kernel_start;

    /DISCARD/ : {
        *(.comment)
        *(.eh_frame*)
        *(.note*)
    }
}
