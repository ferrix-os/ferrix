"""Report loadable image bytes and nonduplicate attributed text for the live build."""
import subprocess,collections,struct,os,hashlib
from pathlib import Path
w=Path(os.environ['W'])
elf=w/'netport/full/server.elf'
image=w/'volume/fx/build/x86_64/oracle-metrics/native/native-app'
from tempfile import TemporaryDirectory
with TemporaryDirectory(dir=w) as d:
    out=Path(d)/'app'
    subprocess.run(['objcopy','--strip-all',elf,out],check=True)
    assert out.read_bytes()==image.read_bytes()
print('Matched deployed native-app',hashlib.sha256(image.read_bytes()).hexdigest())
with image.open('rb') as f:
    h=f.read(64)
    assert h[:6]==b'\x7fELF\x02\x01'
    f.seek(struct.unpack_from('<Q',h,32)[0])
    pages=set()
    for _ in range(struct.unpack_from('<H',h,56)[0]):
        kind,flags,off,va,pa,n,mem,align=struct.unpack('<IIQQQQQQ',f.read(56))
        if kind!=1:continue
        print('Segment flags',flags,'file bytes',n,'memory bytes',mem)
        pages.update(range(va//4096,(va+n+4095)//4096))
print('Pages touched by segment file copies, KiB',len(pages)*4)
sizes=collections.Counter()
end=0
p=subprocess.Popen(['nm','-n','-S','--demangle',elf],stdout=subprocess.PIPE,text=True,errors='replace')
for line in p.stdout:
    parts=line.split(maxsplit=3)
    if len(parts)!=4 or parts[2] not in ('t','T'):continue
    a,n=int(parts[0],16),int(parts[1],16)
    size=max(0,a+n-max(a,end))
    end=max(end,a+n)
    name=parts[3].lstrip('<').split('::')[0].split('<')[0].strip()
    if name.startswith(('cranelift','wasmtime','wasmparser','wasm_encoder','winch_','pulley_')):name='Wasm engine and compiler'
    if name.startswith(('aws_lc','aws-lc')):name='AWS LC'
    sizes[name]+=size
assert p.wait()==0
print('Non-overlapping text symbol bytes',sum(sizes.values()))
for k,n in sizes.most_common(18):print(k[:60],n)
