if not __debug__: raise SystemExit("validation requires Python assertions")
from pathlib import Path
src=Path('VexiiRiscv.v').read_text()
for i in range(4):
 key=f'assign MmuPlugin_logic_refill_fetch_{i}_leafAccessFault = '
 assert src.count(key)==1
 src=src.replace(key,key+"!MmuPlugin_logic_refill_load_leaf ? (MmuPlugin_logic_refill_load_readed[53:30] != 24'h0) : ")
Path('core.v').write_bytes(src.replace('\n','\r\n').encode())
