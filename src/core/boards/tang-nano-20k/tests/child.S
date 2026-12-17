.global _start
_start:
  ld t0,0(sp)
  li t1,1
  bne t0,t1,1f
  ld t0,8(sp)
  lb t0,0(t0)
  li t1,47
  bne t0,t1,1f
  li a0,37
  li a7,93
  ecall
1: li a0,98
  li a7,94
  ecall
