.section .text
.globl _start
_start:
  ld t0,0(t3)
  ld t1,8(t3)
  ld sp,16(t3)
  ld a0,24(t3)
  li t3,0
  li tp,0
  li s0,0
  li ra,0
  sfence.vma
  csrw satp,t0
  sfence.vma
  jr t1
