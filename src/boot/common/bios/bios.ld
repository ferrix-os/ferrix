ENTRY(start)
SECTIONS {
    . = 0x100000;
    .text : { KEEP(*(.multiboot)) *(.text.entry) *(.text .text.*) }
    text_end = ALIGN(4096);
    .rodata ALIGN(4096) : { *(.rodata .rodata.*) }
    .data ALIGN(4096) : { *(.data .data.*) *(.got .got.*) }
    .bss ALIGN(4096) (NOLOAD) : { *(.bss .bss.*) *(COMMON) }
    loader_end = ALIGN(4096);
    ASSERT(loader_end < 0x40000000, "loader exceeds bootstrap mapping")
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
