.section .text
.globl _start
_start:
  li t0,0x10000000
  li t1,77
  sb t1,0(t0)
  la t0,trap
  csrw mtvec,t0
  li t0,0x80002000
  csrw mscratch,t0
  csrr t0,misa
  andi t0,t0,40
  bnez t0,stop
  li t0,2
  csrw mcounteren,t0
  li t0,0x222
  csrw mideleg,t0
  li t0,0xb1fb
  csrw medeleg,t0
  li t0,0x800
  csrw mstatus,t0
  # S-mode enters the reclaimable loader page with translation off.
  li t3,0x80004000
  li t0,0x80004040
  csrw mepc,t0
  mret
.balign 4
trap:
  csrrw sp,mscratch,sp
  sd t0,-8(sp)
  sd t1,-16(sp)
  csrr t0,mcause
  bltz t0,irq
  li t1,2
  beq t0,t1,stop
  li t1,9
  bne t0,t1,stop
  csrr t0,mepc
  addi t0,t0,4
  csrw mepc,t0
  li t0,1
  beq a7,t0,put
  li t0,2
  beq a7,t0,get
  li t0,0x54494d45
  beq a7,t0,time
  li t0,0x48534d
  beq a7,t0,hsm
  li t0,16
  bne a7,t0,unsupported
  li t0,3
  beq a6,t0,probe
  bnez a6,unsupported
  li a1,2
  j ok
hsm:
  li t0,1
  beq a6,t0,park
  li t0,3
  beq a6,t0,unsupported
  bnez a0,nohart
  beqz a6,already
  li t0,2
  bne a6,t0,unsupported
  li a1,0
  j ok
already:
  li a0,-6
  j resume
nohart:
  li a0,-3
  j resume
park:
  csrw mie,zero
  wfi
  j park
probe:
  li t0,0x48534d
  beq a0,t0,present
  li t0,16
  beq a0,t0,present
  li t0,1
  beq a0,t0,present
  li t0,2
  bne a0,t0,check_time
present:
  li a1,1
  j ok
check_time:
  li t0,0x54494d45
  xor t0,t0,a0
  seqz a1,t0
  j ok
time:
  bnez a6,unsupported
  li t0,0x10000008
  sd a0,0(t0)
  fence
  li t0,32
  csrc mip,t0
  li t0,128
  csrs mie,t0
  j ok
irq:
  slli t0,t0,1
  li t1,14
  bne t0,t1,stop
  li t0,128
  csrc mie,t0
  li t0,32
  csrs mip,t0
  j resume
unsupported:
  li a0,-2
  j resume
get:
  li a0,-1
  j resume
put:
  li t0,0x10000000
  sb a0,0(t0)
ok:
  li a0,0
resume:
  ld t0,-8(sp)
  ld t1,-16(sp)
  csrrw sp,mscratch,sp
  mret
stop:
  li t0,0x10000000
  li t1,33
  sb t1,0(t0)
  csrr a0,mcause
  jal hex
  csrr a0,mepc
  jal hex
  csrr a0,mtval
  jal hex
1: j 1b
hex:
  li t2,16
  li t1,32
  sb t1,0(t0)
2:srli t1,a0,60
  addi t1,t1,48
  sltiu t3,t1,58
  bnez t3,3f
  addi t1,t1,7
3:sb t1,0(t0)
  slli a0,a0,4
  addi t2,t2,-1
  bnez t2,2b
  ret
