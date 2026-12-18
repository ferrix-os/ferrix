/* Link script for the RISC-V loader.
 *
 * As for ARMv7-A, rustc has no UEFI target here, so the loader is linked as an
 * ELF64 static PIE -- its core and alloc compiled position-independent too --
 * and turned into a PE32+ UEFI application by tools/common/xtask/src/pe.rs,
 * whose input contract is this file:
 *
 *   * three PT_LOADs -- read-execute, read-only, read-write -- each starting
 *     on a page and each directly after the last, so that each becomes one PE
 *     section with one set of permissions and the sections are adjacent, as a
 *     PE image's must be;
 *   * nothing below 0x1000, so the first page of the PE image can hold its
 *     headers;
 *   * a PT_DYNAMIC naming the relocation table, whose R_RISCV_RELATIVE entries
 *     become the PE base relocations firmware applies when it loads us.
 *
 * The small-data sections are folded into their large counterparts: nothing
 * defines __global_pointer$, so nothing is addressed relative to gp.
 */

ENTRY(efi_main)

PHDRS
{
    text    PT_LOAD FLAGS(5);     /* read + execute */
    rodata  PT_LOAD FLAGS(4);     /* read only */
    data    PT_LOAD FLAGS(6);     /* read + write */
    dynamic PT_DYNAMIC FLAGS(6);
}

SECTIONS
{
    . = 0x1000;

    .text : ALIGN(4096) {
        *(.text .text.*)
    } :text

    . = ALIGN(4096);
    .rodata : ALIGN(4096) {
        *(.rodata .rodata.*)
        *(.srodata .srodata.*)
    } :rodata
    /* The trust-policy block (docs/SIGNING.md §10.6), a section of its
     * own in the ELF, read-only; xtask finds it there by name. */
    .fxanch : ALIGN(16) { KEEP(*(.fxanch)) } :rodata
    .rela.dyn : { *(.rela.dyn) } :rodata
    .dynsym   : { *(.dynsym) }   :rodata
    .dynstr   : { *(.dynstr) }   :rodata
    .hash     : { *(.hash) }     :rodata
    .gnu.hash : { *(.gnu.hash) } :rodata

    . = ALIGN(4096);
    .data : ALIGN(4096) {
        *(.data.rel.ro .data.rel.ro.*)
        *(.data .data.*)
        *(.sdata .sdata.*)
        *(.got) *(.got.plt)
    } :data
    .dynamic : { *(.dynamic) } :data :dynamic

    /* Firmware zero-fills a section past its raw data, which is how a PE
     * image spells .bss. */
    .bss (NOLOAD) : ALIGN(16) {
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        *(COMMON)
    } :data

    /DISCARD/ : {
        *(.eh_frame*)
        *(.riscv.attributes)
        *(.comment) *(.note*) *(.interp)
    }
}
