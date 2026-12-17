.text
.global memset
memset:
    mv t0,a0
    beqz a2,2f
1:  sb a1,0(t0)
    addi t0,t0,1
    addi a2,a2,-1
    bnez a2,1b
2:  ret
.global bcmp
.global memcmp
bcmp:
memcmp:
    beqz a2,2f
1:  lbu t0,0(a0)
    lbu t1,0(a1)
    bne t0,t1,3f
    addi a0,a0,1
    addi a1,a1,1
    addi a2,a2,-1
    bnez a2,1b
2:  li a0,0
    ret
3:  sub a0,t0,t1
    ret
.global memmove
memmove:
    bleu a0,a1,memcpy
    beqz a2,2f
    add t0,a0,a2
    add t1,a1,a2
1:  lbu t2,-1(t1)
    sb t2,-1(t0)
    addi t0,t0,-1
    addi t1,t1,-1
    addi a2,a2,-1
    bnez a2,1b
2:  ret
.global memcpy
memcpy:
    mv t0,a0
    beqz a2,2f
1:  lbu t1,0(a1)
    sb t1,0(t0)
    addi a1,a1,1
    addi t0,t0,1
    addi a2,a2,-1
    bnez a2,1b
2:  ret
