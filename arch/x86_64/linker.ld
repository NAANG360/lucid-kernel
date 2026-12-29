ENTRY(_start)

KERNEL_BASE = 0xffffffff80000000;

PHDRS
{
    requests PT_LOAD FLAGS((1 << 2));
    text     PT_LOAD FLAGS((1 << 0) | (1 << 2));
    rodata   PT_LOAD FLAGS((1 << 2));
    data     PT_LOAD FLAGS((1 << 1) | (1 << 2));
}

SECTIONS
{
    . = KERNEL_BASE;
    __kernel_start = .;

    .requests : ALIGN(4096) {
        KEEP(*(.requests_start_marker))
        KEEP(*(.requests))
        KEEP(*(.requests_end_marker))
    } :requests

    . = ALIGN(4096);
    .text : ALIGN(4096) {
        *(.text .text.*)
    } :text

    . = ALIGN(4096);
    .rodata : ALIGN(4096) {
        *(.rodata .rodata.*)
    } :rodata

    . = ALIGN(4096);
    .data : ALIGN(4096) {
        *(.data .data.*)
    } :data

    .bss (NOLOAD) : ALIGN(4096) {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(8);
        __bss_end = .;
    } :data

    __kernel_end = .;

    /DISCARD/ : {
        *(.comment)
        *(.eh_frame*)
        *(.note .note.*)
    }
}
