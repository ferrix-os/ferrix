# Task context in low 320 bytes of each 4 KiB frame:
# PC, x1..x31, scheduler SP, start, elapsed, mstatus, guard, ID, completion.
.option norvc
.option norelax
.option arch,+zicsr
.text
.global enter_queue
enter_queue:
  mv t0,sp
  addi sp,a1,-48
  sd t0,0(sp)
  sd ra,8(sp)
  csrr t0,mtvec
  sd t0,16(sp)
  csrr t0,mscratch
  sd t0,24(sp)
  csrr t0,mie
  sd t0,32(sp)
  csrr t0,mstatus
  sd t0,40(sp)
  call schedule
  ld t0,16(sp)
  csrw mtvec,t0
  ld t0,24(sp)
  csrw mscratch,t0
  ld t0,32(sp)
  csrw mie,t0
  ld t0,40(sp)
  csrw mstatus,t0
  ld ra,8(sp)
  ld sp,0(sp)
  ret

.global dispatch
dispatch:
  addi sp,sp,-128
  sd x1,0(sp)
  sd x3,8(sp)
  sd x4,16(sp)
  sd x8,24(sp)
  sd x9,32(sp)
  sd x18,40(sp)
  sd x19,48(sp)
  sd x20,56(sp)
  sd x21,64(sp)
  sd x22,72(sp)
  sd x23,80(sp)
  sd x24,88(sp)
  sd x25,96(sp)
  sd x26,104(sp)
  sd x27,112(sp)
  sd sp,256(a0)
  csrw mscratch,a0
  lla t0,task_trap
  csrw mtvec,t0
  ld t0,0(a0)
  csrw mepc,t0
  ld t0,280(a0)
  csrw mstatus,t0
  mv t0,a0
  li t1,128
  csrw mie,t1
  mv t1,a1
  ld x1,8(t0)
  ld x2,16(t0)
  ld x3,24(t0)
  ld x4,32(t0)
  ld x8,64(t0)
  ld x9,72(t0)
  ld x10,80(t0)
  ld x11,88(t0)
  ld x12,96(t0)
  ld x13,104(t0)
  ld x14,112(t0)
  ld x15,120(t0)
  ld x16,128(t0)
  ld x17,136(t0)
  ld x18,144(t0)
  ld x19,152(t0)
  ld x20,160(t0)
  ld x21,168(t0)
  ld x22,176(t0)
  ld x23,184(t0)
  ld x24,192(t0)
  ld x25,200(t0)
  ld x26,208(t0)
  ld x27,216(t0)
  ld x28,224(t0)
  ld x29,232(t0)
  ld x30,240(t0)
  ld x31,248(t0)
  rdtime t2
  sd t2,264(t0)
  add t2,t2,t1
  csrw 0x7c0,t2
  ld t2,56(t0)
  ld t1,48(t0)
  ld t0,40(t0)
  mret

task_trap:
  csrrw t0,mscratch,t0
  sd t1,48(t0)
  rdtime t1
  sd t2,56(t0)
  li t2,-1
  csrw 0x7c0,t2
  csrw mie,zero
  ld t2,264(t0)
  sub t1,t1,t2
  sd t1,272(t0)
  csrr t1,mscratch
  sd t1,40(t0)
  sd x1,8(t0)
  sd x2,16(t0)
  sd x3,24(t0)
  sd x4,32(t0)
  sd x8,64(t0)
  sd x9,72(t0)
  sd x10,80(t0)
  sd x11,88(t0)
  sd x12,96(t0)
  sd x13,104(t0)
  sd x14,112(t0)
  sd x15,120(t0)
  sd x16,128(t0)
  sd x17,136(t0)
  sd x18,144(t0)
  sd x19,152(t0)
  sd x20,160(t0)
  sd x21,168(t0)
  sd x22,176(t0)
  sd x23,184(t0)
  sd x24,192(t0)
  sd x25,200(t0)
  sd x26,208(t0)
  sd x27,216(t0)
  sd x28,224(t0)
  sd x29,232(t0)
  sd x30,240(t0)
  sd x31,248(t0)
  csrr t1,mstatus
  sd t1,280(t0)
  csrr t1,mepc
  csrr a0,mcause
  li t2,11
  bne a0,t2,1f
  addi t1,t1,4
1: sd t1,0(t0)
  ld sp,256(t0)
  li t1,0x1800
  csrw mstatus,t1
  lla t1,task_exit
  csrw mepc,t1
  mret
task_exit:
  ld x1,0(sp)
  ld x3,8(sp)
  ld x4,16(sp)
  ld x8,24(sp)
  ld x9,32(sp)
  ld x18,40(sp)
  ld x19,48(sp)
  ld x20,56(sp)
  ld x21,64(sp)
  ld x22,72(sp)
  ld x23,80(sp)
  ld x24,88(sp)
  ld x25,96(sp)
  ld x26,104(sp)
  ld x27,112(sp)
  addi sp,sp,128
  ret

.global worker
worker:
  addi sp,sp,-16
  sd s0,0(sp)
  li a0,1
  ecall
  ld t0,0(sp)
  bne t0,s0,bad_task
  andi t0,s0,1
  addi a0,t0,2
  ecall
  ld t0,0(sp)
  bne t0,s0,bad_task
  li a0,4
  ecall
bad_task:
  li a0,0
  ecall
  j bad_task

.global spinner
spinner:
  addi sp,sp,-16
  sd s0,0(sp)
  rdtime s2
  li s3,54000000
1: addi s1,s1,1
  ld t0,0(sp)
  bne t0,s0,bad_task
  rdtime t1
  sub t1,t1,s2
  bltu t1,s3,1b
  j bad_task

.global claim_pair
claim_pair:
  csrrw a0,0x7c5,zero
  ret
.global start_queues
start_queues:
  li t0,0xffff800000005f00
  sd zero,8(t0)
  sd a0,0(t0)
  fence
  csrwi 0x7c4,1
  ret
.global peer_queue
peer_queue:
  wfi
  csrwi 0x7c1,0
  csrwi mie,0
  li t0,0xffff800000005f00
  ld a0,0(t0)
  li a1,0xffff800000d10000
  call enter_queue
  li t0,0xffff800000005f00
  fence
  sd a0,8(t0)
1: wfi
  j 1b
