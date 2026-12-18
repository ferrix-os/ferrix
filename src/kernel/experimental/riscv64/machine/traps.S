# Trap frame at mscratch, never on a user stack. No Rust calls or allocation.
# 8..248 x1..x31, 256 original sp, 264 breakpoint index, 272 user index,
# 280 software count, 288 timer count, 296 target, 304 last timestamp.
.option norvc
.option norelax
.option arch,+zicsr
.section .probe,"ax"
probe:
  csrr t0,mstatus
  mret
  ld t0,0(a0)
  sd zero,0(a0)
  sd zero,0(a1)
  ld t0,0(a2)
  sd zero,0(a3)
  ld t0,0(a4)
  jr a5
  jr a6
  nop
  nop
  nop
  nop
  nop
  ecall

.text
.balign 4
.global init_traps
init_traps:
  li t0,0xffff800000005c00
  csrw mscratch,t0
  lla t0,vector
  csrw mtvec,t0
  ret
vector:
  csrrw sp,mscratch,sp
  sd x1,8(sp)
  sd x3,24(sp)
  sd x4,32(sp)
  sd x5,40(sp)
  sd x6,48(sp)
  sd x7,56(sp)
  sd x8,64(sp)
  sd x9,72(sp)
  sd x10,80(sp)
  sd x11,88(sp)
  sd x12,96(sp)
  sd x13,104(sp)
  sd x14,112(sp)
  sd x15,120(sp)
  sd x16,128(sp)
  sd x17,136(sp)
  sd x18,144(sp)
  sd x19,152(sp)
  sd x20,160(sp)
  sd x21,168(sp)
  sd x22,176(sp)
  sd x23,184(sp)
  sd x24,192(sp)
  sd x25,200(sp)
  sd x26,208(sp)
  sd x27,216(sp)
  sd x28,224(sp)
  sd x29,232(sp)
  sd x30,240(sp)
  sd x31,248(sp)
  csrr t0,mscratch
  sd t0,16(sp)
  csrr t0,mcause
  csrr t1,mepc
  csrr t2,mtval
  csrr t3,mstatus
  andi t4,t3,8
  bnez t4,fatal
  li t4,0x1800
  and t4,t4,t3
  beqz t4,from_user
  bltz t0,irq
  li t4,5
  beq t0,t4,demand
  # The third trap checks the return from the second breakpoint.
  ld t4,264(sp)
  li t5,2
  bgtu t4,t5,fatal
  lla t6,breaks
  slli t3,t4,2
  add t6,t6,t3
  bne t1,t6,fatal
  beq t4,t5,check_call
  li t5,3
  bne t0,t5,fatal
  bne t2,t1,fatal
  j canaries
check_call:
  li t5,11
  bne t0,t5,fatal
  bnez t2,fatal
canaries:
  li t5,1
  mv t6,sp
1: ld t3,8(t6)
  bne t3,t5,fatal
  addi t5,t5,1
  addi t6,t6,8
  li t3,32
  bne t5,t3,1b
  addi t4,t4,1
  sd t4,264(sp)
  j advance_pc
demand:
  lla t4,touch
  bne t1,t4,fatal
  ld t4,80(sp)
  bne t2,t4,fatal
  li t4,0xffffff0000000000
  sub t2,t2,t4
  li t4,0x3000
  bgeu t2,t4,fatal
  srli t2,t2,12
  li t4,1
  sll t4,t4,t2
  csrrs t5,0x7c2,t4
  and t5,t5,t4
  bnez t5,fatal
  j restore
from_user:
  # Index by expected fault, never by untrusted PC.
  ld t4,272(sp)
  li t5,10
  bgtu t4,t5,fatal
  lla t5,events
  slli t6,t4,2
  add t5,t5,t6
  lbu t6,0(t5)
  bne t6,t0,fatal
  lb t6,1(t5)
  lla t3,probe
  add t3,t3,t6
  bne t3,t1,fatal
  lbu t6,2(t5)
  beqz t6,illegal_u
  slli t6,t6,3
  add t6,t6,sp
  ld t6,0(t6)
  j check_value
illegal_u:
  lwu t6,0(t1)
check_value:
  bne t6,t2,fatal
  ld t6,40(sp)
  li t3,99
  bne t6,t3,fatal
  addi t4,t4,1
  sd t4,272(sp)
  lbu t6,3(t5)
  lla t1,probe
  add t1,t1,t6
  li t6,8
  bne t0,t6,set_pc
  li t6,0x1800
  csrs mstatus,t6
  lla t1,resumed
  j set_pc
.section .rodata
events:
  # cause, PC offset, mtval source register (0 = opcode), resume offset
  .byte 2,0,0,4, 2,4,0,8, 5,8,10,12, 7,12,10,16
  .byte 7,16,11,20, 5,20,12,24, 7,24,13,28, 5,28,14,32
  .byte 1,-4,15,36, 1,64,16,40, 8,60,17,0
.text
irq:
  andi t3,t3,128
  beqz t3,fatal
  bnez t2,fatal
  li t4,0x8000000000000003
  bne t0,t4,tick
  csrw 0x7c1,zero
  ld t4,280(sp)
  addi t4,t4,1
  sd t4,280(sp)
  j restore
tick:
  addi t4,t4,4
  bne t0,t4,fatal
  rdtime t4
  ld t5,304(sp)
  bgeu t5,t4,fatal
  sd t4,304(sp)
  csrr t5,0x7c0
  bltu t4,t5,fatal
  ld t3,288(sp)
  addi t3,t3,1
  sd t3,288(sp)
  ld t6,296(sp)
  bgtu t3,t6,fatal
  beq t3,t6,disarm
  li t6,27000
  add t5,t5,t6
  bgeu t4,t5,fatal
  csrw 0x7c0,t5
  j restore
disarm:
  li t5,-1
  csrw 0x7c0,t5
  j restore
advance_pc:
  addi t1,t1,4
set_pc:
  csrw mepc,t1
restore:
  ld t0,16(sp)
  csrw mscratch,t0
  ld x1,8(sp)
  ld x3,24(sp)
  ld x4,32(sp)
  ld x5,40(sp)
  ld x6,48(sp)
  ld x7,56(sp)
  ld x8,64(sp)
  ld x9,72(sp)
  ld x10,80(sp)
  ld x11,88(sp)
  ld x12,96(sp)
  ld x13,104(sp)
  ld x14,112(sp)
  ld x15,120(sp)
  ld x16,128(sp)
  ld x17,136(sp)
  ld x18,144(sp)
  ld x19,152(sp)
  ld x20,160(sp)
  ld x21,168(sp)
  ld x22,176(sp)
  ld x23,184(sp)
  ld x24,192(sp)
  ld x25,200(sp)
  ld x26,208(sp)
  ld x27,216(sp)
  ld x28,224(sp)
  ld x29,232(sp)
  ld x30,240(sp)
  ld x31,248(sp)
  csrrw sp,mscratch,sp
  mret
fatal:
  li t0,0xffff800000002000
1: ld t1,0(t0)
  bnez t1,1b
  li t1,33
  sb t1,0(t0)
  ebreak
  j fatal

.global checks
checks:
  addi sp,sp,-256
  sd x1,8(sp)
  sd x3,24(sp)
  sd x4,32(sp)
  sd x8,64(sp)
  sd x9,72(sp)
  sd x18,144(sp)
  sd x19,152(sp)
  sd x20,160(sp)
  sd x21,168(sp)
  sd x22,176(sp)
  sd x23,184(sp)
  sd x24,192(sp)
  sd x25,200(sp)
  sd x26,208(sp)
  sd x27,216(sp)
  csrr t0,mscratch
  sd sp,256(t0)
  sd zero,264(t0)
  sd zero,272(t0)
  sd zero,280(t0)
  sd zero,288(t0)
  sd zero,304(t0)
  li x1,1
  li x2,2
  li x3,3
  li x4,4
  li x5,5
  li x6,6
  li x7,7
  li x8,8
  li x9,9
  li x10,10
  li x11,11
  li x12,12
  li x13,13
  li x14,14
  li x15,15
  li x16,16
  li x17,17
  li x18,18
  li x19,19
  li x20,20
  li x21,21
  li x22,22
  li x23,23
  li x24,24
  li x25,25
  li x26,26
  li x27,27
  li x28,28
  li x29,29
  li x30,30
  li x31,31
breaks:
  ebreak
  ebreak
  ecall
  csrr s0,mscratch
  ld sp,256(s0)
  ld t0,264(s0)
  li t1,3
  bne t0,t1,fatal

  li a0,0xffff800000005c00
  li a1,0xffff800000002008
  li a2,0xffff800000ff0000
  li a3,0xffff800000820000
  li a4,0x5000
  lla a5,probe
  csrw mepc,a5
  addi a6,a5,64
  addi a5,a5,-4
  li a7,0
  li t0,99
  csrw mstatus,zero
  mret
resumed:
  ld t0,272(s0)
  li t1,11
  bne t0,t1,fatal
  # Three fixed, independently enabled, NX aliases of owned SDRAM frames.
  li a0,0xffffff0000002000
  li a1,4
  jal touch
  li a0,0xffffff0000000000
  li a1,5
  jal touch
  li a0,0xffffff0000001000
  li a1,7
  jal touch
  li t0,4096
  sub a0,a0,t0
  li t2,5
  ld t1,0(a0)
  bne t1,t2,fatal
  add a0,a0,t0
  li t2,7
  ld t1,0(a0)
  bne t1,t2,fatal
  add a0,a0,t0
  li t2,4
  ld t1,0(a0)
  bne t1,t2,fatal
  csrw 0x7c2,zero
  li t0,136
  csrw mie,t0
  li t3,1
soft:
  csrci mstatus,8
  csrwi 0x7c1,1
  csrr t0,mip
  andi t0,t0,8
  beqz t0,fatal
  ld t0,280(s0)
  addi t0,t0,1
  bne t0,t3,fatal
  csrsi mstatus,8
  ld t0,280(s0)
  bne t0,t3,failed
  csrr t0,mip
  andi t0,t0,8
  bnez t0,failed
  addi t3,t3,1
  li t0,3
  bne t3,t0,soft
  csrci mstatus,8
  li t0,1
  sd t0,296(s0)
  rdtime t0
  li s1,27000
  add t0,t0,s1
  csrw 0x7c0,t0
  li t2,10000
1: addi t2,t2,-1
  beqz t2,failed
  csrr t0,mip
  andi t0,t0,128
  beqz t0,1b
  ld t0,288(s0)
  bnez t0,fatal
  csrsi mstatus,8
  li t0,270000
  rdtime t1
  add t0,t0,t1
  li t2,30000
1: addi t2,t2,-1
  beqz t2,failed
  rdtime t1
  bltu t1,t0,1b
  ld t0,288(s0)
  li t1,1
  bne t0,t1,failed
  ld t0,280(s0)
  li t1,2
  bne t0,t1,failed
  csrr t0,mstatus
  andi t0,t0,8
  beqz t0,failed
  sd zero,288(s0)
  li t1,250
  sd t1,296(s0)
  rdtime s2
  add t0,s2,s1
  csrw 0x7c0,t0
  li t2,300000
  li t3,0xffff800000820000
  li t4,0
1: addi t2,t2,-1
  beqz t2,failed
  addi t4,t4,1
  sd t4,0(t3)
  ld t5,0(t3)
  bne t4,t5,fatal
  ld t0,288(s0)
  bltu t0,t1,1b
  csrci mstatus,8
  bne t0,t1,failed
  ld a0,304(s0)
  sub a0,a0,s2
  j finish
failed:
  li a0,0
finish:
  csrci mstatus,8
  csrw mie,zero
  li t0,-1
  csrw 0x7c0,t0
  ld x1,8(sp)
  ld x3,24(sp)
  ld x4,32(sp)
  ld x8,64(sp)
  ld x9,72(sp)
  ld x18,144(sp)
  ld x19,152(sp)
  ld x20,160(sp)
  ld x21,168(sp)
  ld x22,176(sp)
  ld x23,184(sp)
  ld x24,192(sp)
  ld x25,200(sp)
  ld x26,208(sp)
  ld x27,216(sp)
  addi sp,sp,256
  ret
touch:
  ld t0,0(a0)
  bnez t0,fatal
  csrr t0,0x7c2
  bne t0,a1,fatal
  sd a1,0(a0)
  ret
