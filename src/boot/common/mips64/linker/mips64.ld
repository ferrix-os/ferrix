/*
 * One flat image in the cached unmapped segment, 16 MiB into RAM: clear of the
 * exception vectors at the bottom and of the kernel, which the loader places
 * at the top. Firmware copies it there and jumps to its first word.
 */

ENTRY(_start)

STACK_SIZE = 0x10000;

SECTIONS
{
    . = 0xffffffff81000000;
    _head = .;

    .text : {
        KEEP(*(.text.head))
        *(.text .text.*)
    }

    .rodata : ALIGN(4096) {
        *(.rodata .rodata.*)
    }

    .data : ALIGN(16) {
        *(.data .data.*)
        *(.got .got.*)
        . = ALIGN(16);
    }

    .bss (NOLOAD) : ALIGN(16) {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(4096);
        . += STACK_SIZE;
        __stack_top = .;
    }

    _end = .;

    /DISCARD/ : {
        *(.comment)
        *(.eh_frame .eh_frame_hdr)
        *(.note .note.*)
        *(.MIPS.*)
        *(.reginfo)
        *(.pdr)
        *(.mdebug.*)
    }
}
