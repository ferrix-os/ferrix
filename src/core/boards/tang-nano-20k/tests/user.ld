ENTRY(_start)
PHDRS { rx PT_LOAD FILEHDR PHDRS FLAGS(5); }
SECTIONS {
 . = 0x10000 + SIZEOF_HEADERS;
 .text : { *(.text*) } :rx
 /DISCARD/ : { *(.riscv.attributes) *(.comment) }
}
