# GRUB enters in 32-bit protected mode, paging off, with flat data segments.
.section .multiboot,"a"
.balign 8
header:
.long 0xe85250d6, 0, end_header-header, -(0xe85250d6 + end_header-header)
# Optional Multiboot2 linear framebuffer, used by the diagnostic console.
.short 5, 1
.long 20, 1024, 768, 32
.balign 8
.short 0, 0
.long 8
end_header:

.section .text.entry,"ax"
.code32
.globl start
start:
    cli
    cld
    cmpl $0x36d76289, %eax
    jne stop
    movl %ebx, %edi
    # SeaBIOS leaves IRQ0 on vector 8. Ferrix uses the APIC instead.
    movb $0xff, %al
    outb %al, $0x21
    outb %al, $0xa1
    movl $0x80000001, %eax
    cpuid
    andl $0x20100000, %edx  # Long mode and NX.
    cmpl $0x20100000, %edx
    jne stop
    lgdt gdt_ptr
    movl $0x6a0, %eax       # CR4.PAE, PGE, OSFXSR and OSXMMEXCPT
    movl %eax, %cr4
    movl $root, %eax
    movl %eax, %cr3
    movl $0xc0000080, %ecx
    rdmsr
    orl $0x900, %eax        # EFER.LME and NXE
    wrmsr
    movl %cr0, %eax
    orl $0x80010000, %eax   # Paging and supervisor write protection
    movl %eax, %cr0
    ljmp $8, $long_mode
stop:
    hlt
    jmp stop
.code64
long_mode:
    movl %edi, %edi
    movl $16, %eax
    movw %ax, %ds
    movw %ax, %es
    movw %ax, %ss
    movq $stack_top, %rsp
    xorq %rbp, %rbp
    call bios_main

.balign 8
gdt:
    .quad 0, 0x00af9a000000ffff, 0x00cf92000000ffff
gdt_ptr:
    .short 23
    .long gdt

# Temporary identity map. No global leaves survive the handoff's CR3 write.
.section .data,"aw"
.balign 4096
root:
    .quad pdpt + 3
.balign 4096
pdpt:
    .quad directory + 3
.balign 4096
directory:
    .set page, 0
    .rept 512
    .quad page + 0x83
    .set page, page + 0x200000
    .endr

.section .bss,"aw",@nobits
.balign 16
    .skip 65536
stack_top:

.section .rodata.payload,"a"
.globl kernel_start, kernel_end, initrd_start, initrd_end
kernel_start:
.incbin "KERNEL.ELF"
kernel_end:
.balign 4096
initrd_start:
.incbin "INITRD.IMG"
initrd_end:
