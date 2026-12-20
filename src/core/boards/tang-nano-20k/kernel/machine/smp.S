# Machine-only, stackless two-hart test. All loads/stores complete in order.
# Shared words at 5e00: 0 generation, 8 ack, 16 ready, 24 active object,
# 32/40 objects, 48/56 local work, 64/72 unlocked race, 80 serving,
# 88 protected count, 96 peer failure, 104 hart1 online, 112 go.
# Hart records at 5800 and 5c00: +320 self, +328 id, +336 IRQ count,
# +344 first, +352 last, +360 contended, +368 share. No Rust references.
.option norvc
.option norelax
.option arch,+zicsr
.if 376 > 512
.error "record overlaps mailbox"
.endif
.section .secondary,"ax"
  j secondary
.text
.global smp
smp:
  addi sp,sp,-64
  sd ra,0(sp)
  sd tp,8(sp)
  sd s0,16(sp)
  sd s1,24(sp)
  sd s2,32(sp)
  sd s3,40(sp)
  sd s4,48(sp)
  sd s5,56(sp)
  li s0,0xffff800000005e00
  addi tp,s0,-512
  csrr t0,mscratch
  bne tp,t0,abort
  csrr t0,mhartid
  bnez t0,abort
  li t0,0
1: add t1,s0,t0
  sd zero,0(t1)
  addi t0,t0,8
  li t1,120
  bne t0,t1,1b
  sd tp,320(tp)
  sd zero,328(tp)
  addi t0,tp,-1024
  sd t0,320(t0)
  li t1,1
  sd t1,328(t0)
  sd zero,336(t0)
  li s2,0xffff800000820000
  li s3,0xffffff0000000000
  li t0,100
  sd t0,0(s2)
  csrwi 0x7c2,1
  ld t1,0(s3)
  bne t0,t1,abort
  addi s4,s0,32
  sd s4,24(s0)
  li t0,121
  sd t0,0(s4)
  fence
  csrwi 0x7c3,1
  li s1,1
  li a0,104
  jal wait_word
round:
  li t0,100
  bgt s1,t0,remap
  ld t1,48(s0)
  addi t1,t1,1
  sd t1,48(s0)
  j publish
remap:
  li t0,120
  bgt s1,t0,replace
  andi t0,s1,1
  slli t1,t0,12
  add t1,s2,t1
  sd s1,0(t1)
  slli t0,t0,3
  ori t0,t0,1
  csrw 0x7c2,t0
  ld t0,0(s3)
  bne t0,s1,abort
  j publish
replace:
  li a0,16
  jal wait_word
  ld s4,24(s0)
  xori t0,s4,8
  addi t1,s1,1
  sd t1,0(t0)
  sd t0,24(s0)
publish:
  sd s1,0(s0)
  fence
  csrwi 0x7c4,1
  li a0,8
  jal wait_word
  li t0,120
  ble s1,t0,again
  sd zero,0(s4)
again:
  addi s1,s1,1
  li t0,221
  bne s1,t0,round
  ld t0,48(s0)
  ld t1,56(s0)
  bne t0,t1,abort
  li t1,100
  bne t0,t1,abort
  ld t0,-1200(s0) # 5800+336
  li t1,220
  bne t0,t1,abort
  csrwi 0x7c2,0
  # Both harts have loaded the same unlocked value before either writes.
  ld t2,64(s0)
  li a0,72
  jal wait_word
  addi t2,t2,1
  sd t2,64(s0)
  sd s1,112(s0)
  jal race
  li a0,8
  jal wait_word
  ld t0,64(s0)
  li t1,1
  bne t0,t1,abort
  ld t0,88(s0)
  li t1,50000
  bne t0,t1,abort
  ld t0,80(s0)
  bne t0,t1,abort
  addi t3,tp,-1024
  ld t0,344(tp)
  ld t1,352(t3)
  bgeu t0,t1,abort
  ld t0,344(t3)
  ld t1,352(tp)
  bgeu t0,t1,abort
  ld t0,360(tp)
  ld t1,360(t3)
  or t0,t0,t1
  beqz t0,abort
  ld t0,368(tp)
  ld t1,368(t3)
  bne t0,t1,abort
  li t1,25000
  bne t0,t1,abort
  li a0,1
  j leave
abort:
  li a0,0
leave:
  ld ra,0(sp)
  ld tp,8(sp)
  ld s0,16(sp)
  ld s1,24(sp)
  ld s2,32(sp)
  ld s3,40(sp)
  ld s4,48(sp)
  ld s5,56(sp)
  addi sp,sp,64
  ret

# Compare exact generation, with independent timeout and peer failure.
wait_word:
  add a0,a0,s0
  li t0,200000
1: ld t1,96(s0)
  bnez t1,abort
  ld t1,0(a0)
  beq t1,s1,2f
  bgtu t1,s1,abort
  addi t0,t0,-1
  bnez t0,1b
  j abort
2: ret

secondary:
  li s0,0xffff800000005e00
  addi tp,s0,-1536
  ld t0,320(tp)
  bne t0,tp,broken
  ld t0,328(tp)
  csrr t1,mhartid
  bne t0,t1,broken
  li sp,0xffff800000005c00
  csrw mscratch,tp
  lla t0,remote_irq
  csrw mtvec,t0
  csrwi mie,8
  li s3,0xffffff0000000000
  csrwi 0x7c2,1
  ld t0,0(s3)
  li t1,100
  bne t0,t1,broken
  li s1,1
  sd s1,104(s0)
next:
  li t0,120
  ble s1,t0,sleep
  # Reader enters masked, holding the old object across publication.
  ld s4,24(s0)
  ld t0,0(s4)
  bne t0,s1,broken
  sd s1,16(s0)
sleep:
  wfi
  li t0,120
  ble s1,t0,deliver
  ld t0,24(s0)
  beq t0,s4,broken
  ld t0,0(s4)
  bne t0,s1,broken
deliver:
  csrsi mstatus,8
  csrci mstatus,8
  ld t0,336(tp)
  bne t0,s1,broken
  ld t0,0(s0)
  bne s1,t0,broken
  li t1,100
  bgt s1,t1,flush
  ld t0,56(s0)
  addi t0,t0,1
  sd t0,56(s0)
  j ack
flush:
  li t0,120
  bgt s1,t0,ack
  andi t0,s1,1
  slli t0,t0,3
  ori t0,t0,1
  csrw 0x7c2,t0
  ld t0,0(s3)
  bne t0,s1,broken
  li t0,120
  bne s1,t0,ack
  csrwi 0x7c2,0
ack:
  sd s1,8(s0)
  addi s1,s1,1
  li t0,221
  bne s1,t0,next
  ld t2,64(s0)
  sd s1,72(s0)
  li t1,200000
1: ld t0,112(s0)
  beq s1,t0,2f
  addi t1,t1,-1
  bnez t1,1b
  j broken
2: addi t2,t2,1
  sd t2,64(s0)
  jal race
  sd s1,8(s0)
  j peer_queue
park:
  csrwi mie,0
  wfi
  j park
broken:
  li t0,1
  sd t0,96(s0)
  j park
remote_irq:
  csrrw tp,mscratch,tp
  sd t0,40(tp)
  sd t1,48(tp)
  csrr t0,mcause
  li t1,0x8000000000000003
  bne t0,t1,broken
  csrwi 0x7c1,0
  ld t0,336(tp)
  addi t0,t0,1
  sd t0,336(tp)
  ld t0,40(tp)
  ld t1,48(tp)
  csrrw tp,mscratch,tp
  mret

race:
  li t3,0
  li t4,0
  li t5,25000
1: csrrw t0,0x7c5,zero
  li t6,10000
2: ld t1,80(s0)
  beq t0,t1,3f
  li t4,1
  addi t6,t6,-1
  bnez t6,2b
  csrr t0,mhartid
  bnez t0,broken
  j abort
3: bnez t3,4f
  rdtime t2
  sd t2,344(tp)
4: ld t2,88(s0)
  addi t2,t2,1
  sd t2,88(s0)
  addi t0,t0,1
  sd t0,80(s0)
  addi t3,t3,1
  bne t3,t5,1b
  rdtime t2
  sd t2,352(tp)
  sd t4,360(tp)
  sd t3,368(tp)
  ret
