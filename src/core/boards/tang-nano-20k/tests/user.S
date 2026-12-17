.option norvc
.option norelax
.text
.global _start
_start:
  # Ferrix initial stack: argc, argv[0], null.
  ld t0,0(sp)
  li t1,1
  bne t0,t1,fail
  ld t0,8(sp)
  lbu t1,0(t0)
  li t2,47
  bne t1,t2,fail
  ld t0,16(sp)
  bnez t0,fail
  # The first store must fault and resume at this same instruction.
  li s0,0x20000
  li t1,42
  sd t1,0(s0)
  ld t0,0(s0)
  bne t0,t1,fail
  ld t0,8(s0)
  bnez t0,fail
  # The process must not be able to print from a privileged address.
  li a0,1
  li a1,-2147483648
  li a2,8
  li a7,64
  ecall
  li t0,-14
  bne a0,t0,fail
  li a0,1
  lla a1,message
  li a2,23
  li a7,64
  ecall
  li t0,23
  bne a0,t0,fail
  ld a0,0(s0)
  li a7,94
  ecall
fail:
  li a0,1
  li a7,94
  ecall
  j fail
message:
  .ascii "hello from RV64 U-mode\n"
.if (. - message) != 23
.error "message length"
.endif
