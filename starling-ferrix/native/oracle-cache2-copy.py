"""On the private Oracle host, initialize only a new copy while the guest is stopped."""
from pathlib import Path
import hashlib,os,mmap,struct
if not __debug__:raise SystemExit(1)
os.umask(0o077)
prefix=128*1024*1024
folder=Path('/var/lib/ferrix-starling')
old=folder/'metrics-v1.raw'
new=folder/'cache-v2.raw'
def digest(path,start=0):
    h=hashlib.sha256()
    with path.open('rb') as f:
        f.seek(start)
        for block in iter(lambda:f.read(1048576),b''):h.update(block)
    return h.digest()
assert new.stat().st_size==prefix
assert digest(new).hex()=='6cb7fd1214b633796a3c64e12455f599ee27cc640aad0ce0213782980a138ea3'
assert old.stat().st_size==640*1024*1024
key=Path('/opt/ferrix-starling/metrics.key').read_bytes()
assert len(key)==32
marker=hashlib.sha256(b'ferrix-oci-metrics-placeholder').digest()
with old.open('rb') as src,new.open('r+b') as dst:
    src.seek(446)
    entry=src.read(66)
    assert entry[16:32]==struct.pack('<B3xB3xII',0,0xda,262144,1048576)
    with mmap.mmap(dst.fileno(),0) as m:
        assert m[446:462]==entry[:16] and m[462:510]==bytes(48) and m[510:512]==entry[64:]==b'\x55\xaa'
        pos=m.find(marker)
        assert pos>=1048576 and m.find(marker,pos+1)==-1
        m[pos:pos+32]=key
        m[462:478]=entry[16:32]
        m.flush()
    src.seek(prefix)
    assert src.read(24)==b'FERRIX-STAR-0001'+struct.pack('<II',262144,1048576)
    src.seek(prefix)
    dst.seek(prefix)
    zero=bytes(1048576)
    for block in iter(lambda:src.read(len(zero)),b''):
        if block==zero:dst.seek(len(block),1)
        else:dst.write(block)
    dst.truncate(old.stat().st_size)
    dst.flush()
    os.fsync(dst.fileno())
assert digest(old,prefix)==digest(new,prefix)
print('Verified unchanged 512 MiB Starling data partition',flush=True)
