.section .entry,"ax"
.global board_reset
board_reset:
    .option arch,+zicsr
    csrwi mie,0
    csrwi mstatus,0
    li sp, 0xffff800000008000
    li a0, 0xffff800000018000
    tail _start
