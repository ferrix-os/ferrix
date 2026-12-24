"""Audit the inline RV64 test programs."""
if not __debug__: raise SystemExit("validation requires Python assertions")
import re
from pathlib import Path
src = Path("src/kernel/src/arch/riscv64/mod.rs").read_text()
programs = re.findall(r'pub const (USER_\w*PROGRAM\w*): &\[u8\] = &\[(.*?)\];',src,re.S)
assert programs
for name,body in programs:
    body=re.sub(r'//.*','',body)
    b=bytes(int(v.strip(),0) for v in body.split(',') if v.strip())
    # Exclude literal strings documented in the inline assembly listings.
    if name=='USER_TEST_PROGRAM':
        assert b[40:]==b'hello from EL0\n'
        b=b[:40]
    if name=='USER_INTO_CGROUP_PROGRAM':
        assert b[420:].startswith(b'/tmp/cgroup-check/')
        b=b[:420]
    if name=='USER_NATIVE_PROGRAM':
        assert b.startswith(bytes.fromhex('6f004002')+b'carried by a handle')
        b=b[:4]+b[36:]
    i=0
    while i<len(b):
        word=int.from_bytes(b[i:i+4],'little')
        if word&3==3:
            assert word&127 not in (7,39,67,71,75,79,83), (name,i,hex(word))
            assert not (word&127==115 and word>>20 in (1,2,3) and word&0x7000), (name,i)
            i+=4
        else:
            assert not (word&3 in (0,2) and (word>>13)&7 in (1,5)),(name,i,hex(word))
            i+=2
print(len(programs),'USER_*PROGRAM* byte arrays checked')
