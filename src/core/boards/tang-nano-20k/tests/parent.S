.option norelax
.global _start
_start:
  addi sp,sp,-64
  li a7,172
  ecall
  li t0,1
  bne a0,t0,fail
  li a7,999
  ecall
  li t0,-38
  bne a0,t0,fail
  li a0,1
  li a1,-1
  li a2,8
  li a7,64
  ecall
  li t0,-14
  bne a0,t0,fail
  li a0,256
  li a7,220
  ecall
  li t0,-22
  bne a0,t0,fail
  li s0,2
again:
  sd s0,0(sp)
  li a0,17
  li a1,0
  li a7,220
  ecall
  beqz a0,child
  bne a0,s0,fail
  li a0,17
  li a1,0
  ecall
  li t0,-11
  bne a0,t0,fail
  li t0,2
  beq s0,t0,wait
  li t0,120000
1: addi t0,t0,-1
  bnez t0,1b
wait:
  mv a0,s0
  li a1,0x10000
  li a2,0
  li a3,0
  li a7,260
  ecall
  li t0,-14
  bne a0,t0,fail
  mv a0,s0
  addi a1,sp,8
  ecall
  bne a0,s0,fail
  lw t0,8(sp)
  li t1,9472
  bne t0,t1,fail
  ld t0,0(sp)
  bne t0,s0,fail
  mv a0,s0
  ecall
  li t0,-10
  bne a0,t0,fail
  addi s0,s0,1
  li t0,4
  bne s0,t0,again
  li a0,0
  j exit
child:
  ld t0,0(sp)
  bne t0,s0,fail
  sd zero,0(sp)
  li a7,172
  ecall
  bne a0,s0,fail
  li a7,173
  ecall
  li t0,1
  bne a0,t0,fail
  li t0,40000
2: addi t0,t0,-1
  bnez t0,2b
  lla a0,path
  sd a0,16(sp)
  sd zero,24(sp)
  addi a1,sp,16
  li a2,0
  li a7,221
  addi a0,a0,1
  ecall
  li t0,-2
  bne a0,t0,fail
  ld a0,16(sp)
  ecall
fail:
  li a0,99
exit:
  li a7,94
  ecall
path: .asciz "/child"
