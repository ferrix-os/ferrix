set_device -name GW2AR-18C GW2AR-LV18QN88C8/I7
add_file ../../riscv64/cpu.v
add_file sdram.v
add_file front.v
add_file top.v
add_file pins.cst
add_file clock.sdc
set_option -top_module top
run all
