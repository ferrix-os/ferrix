"""Run as the staging user, offline, on a fresh Oracle test image only."""
from pathlib import Path
import os,hashlib,struct,subprocess,mmap
from provision import provision
if not __debug__: raise RuntimeError("Assertions required")
os.umask(0o077)
def digest(path):
    h=hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda:f.read(1024*1024),b''):h.update(chunk)
    return h.hexdigest()
base=Path('ferrix-oci-4c12420a.qcow2')
assert digest(base)=='4c12420a211e0250e0b36317f1f1913488f31e95b0a575060d9df35e3abaddb3'
assert digest(Path('cert.pem'))=='89529231b38ab1be63b600eb9b01b96a7c80ebb769cbb5e19ecfaa65ecf169bc'
disk=Path('test.raw')
with disk.open('xb'):pass
subprocess.run(['qemu-img','convert','-f','qcow2','-O','raw',str(base),str(disk)],check=True)
assert digest(disk)=='c8c71c50a76dcbf5530777e3455e7f096d183a117bb10a48064076dc957004bd'
marker=hashlib.sha256(b'ferrix-oci-metrics-placeholder').digest()
with disk.open('r+b') as f:
    with mmap.mmap(f.fileno(),0) as m:
        pos=m.find(marker)
        assert pos>=1048576 and m.find(marker,pos+1)==-1
        with open('metrics.key','xb') as key:
            m[pos:pos+32]=os.urandom(32)
            key.write(m[pos:pos+32])
    f.seek(462)
    assert f.read(48)==bytes(48)
    first,length=262144,1048576
    f.truncate((first+length)*512)
    f.seek(462)
    f.write(struct.pack('<B3xB3xII',0,0xda,first,length))
    f.seek(first*512)
    f.write(b'FERRIX-STAR-0001'+struct.pack('<II',first,length))
provision(disk,Path('userdata.db'))
print('Private disk provisioned')
