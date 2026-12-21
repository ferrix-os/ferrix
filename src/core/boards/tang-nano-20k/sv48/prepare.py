import sys
from pathlib import Path
mb=int(sys.argv[1])
assert mb in (8,12,16,20,24,32)
size=mb<<20
fw=Path("firmware.S").read_text().replace("0x10000008","0x2004000").replace("0xb1fb","0xb1ff")
fw=fw.replace("  li t0,0x800\n", """  li t0,-1
  csrw pmpaddr0,t0
  li t0,15
  csrw pmpcfg0,t0
  li t0,0x800
""")
Path("virt.rs").write_text('#![no_std]\ncore::arch::global_asm!(r#"'+fw+'"#);\n')
Path("virt.dts").write_text(Path("nano.dts").read_text().replace("27000000","10000000").replace(" 0x800000>"," "+hex(size)+">").replace("Tang Nano 20K VexiiRiscv","QEMU RV64IMAC bench"))
