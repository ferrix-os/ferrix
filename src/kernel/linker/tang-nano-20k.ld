ENTRY(_start)
SECTIONS {
  .handoff 0x18000 : { KEEP(*(.handoff)) }
 .regions 0x18400 : { KEEP(*(.regions)) }
 . = 0xffffffff80000000;
 .text : { KEEP(*(.entry)) . = 0xffffffff80000040; KEEP(*(.probe))
 ASSERT(. == 0xffffffff80000080, "U probe must fill its window") KEEP(*(.secondary)) *(.text .text.*) }
 .rodata : { *(.rodata* .srodata*) }
 .data : { *(.data* .sdata* .bss* .sbss* .got*) }
 ASSERT(SIZEOF(.data) == 0, "stage 8 has no writable globals")
 ASSERT(. <= 0xffffffff80020000, "stage 8 exceeds 128 KiB")
 /DISCARD/ : { *(.eh_frame*) }
}
