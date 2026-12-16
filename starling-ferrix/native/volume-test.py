from pathlib import Path
import subprocess as sp, tempfile, time, sys, os, struct, hashlib
if not __debug__: raise RuntimeError("run without -O")
root=Path(os.environ['FX'])/'build/x86_64/volume-test'
image=root/'ferrix-bios-linuxless-web.qcow2'
first=262144
length=1048576
start=first*512
end=(first+length)*512
def digest(file, size):
    h=hashlib.sha256()
    file.seek(0)
    while size:
        b=file.read(min(size,1024*1024))
        if not b: raise RuntimeError('short image')
        h.update(b)
        size-=len(b)
    return h.digest()

def boot(disk,name,expected,extra=()):
    log=root/(name+'.log')
    log.write_text('')
    args=['/usr/bin/qemu-system-x86_64','-machine','pc-i440fx-6.1','-accel','kvm','-cpu','host',
        '-smp','1','-m','512','-vga','std','-display','none','-monitor','none',
        '-nic','none','-no-reboot','-serial',f'file:{log}',
        '-drive',f'file={disk},if=none,id=os,format=raw,cache=writeback',
        '-device','virtio-blk-pci,drive=os,bootindex=1,addr=06.0',
        '-netdev','user,id=e0,restrict=on,ipv6=off,net=192.0.2.0/24,host=192.0.2.1',
        '-device','virtio-net-pci,netdev=e0,addr=03.0',*extra]
    with sp.Popen(args,stdin=sp.DEVNULL,stderr=sp.PIPE) as p:
        try:
            for _ in range(160):
                time.sleep(.1)
                s=log.read_text(errors='replace')
                if all(t in s for t in expected) and 'linux_abi=off' in s:
                    print('PASS',name,*expected,flush=True)
                    return
                if p.poll() is not None or any(t in s for t in ['disk     stopped','app stopped','panicked','WEB-STOPPED','disk     offline']): break
            print(s[-950:])
            if p.poll() is not None: print(p.stderr.read()[-350:])
            raise RuntimeError('failed '+name)
        finally:
            p.terminate()
            p.wait(timeout=5)

with tempfile.TemporaryDirectory(dir=root) as tmp:
    disk=Path(tmp)/'lab.raw'
    sp.run(['qemu-img','convert','-f','qcow2','-O','raw',str(image),str(disk)],check=True)
    assert disk.stat().st_size==start
    with disk.open('r+b',buffering=0) as f:
        f.truncate(end)
        f.seek(462)
        f.write(struct.pack('<B3xB3xII',0,0xda,first,length))
        f.seek(start)
        f.write(b'FERRIX-STAR-0001'+struct.pack('<II',first,length))
        original=digest(f,start+4096)
        boot(disk,'fresh',['PAL stage 71','PAL stage 73','PAL stage 3'])
        assert original==digest(f,start+4096)
        boot(disk,'restart',['PAL stage 72','PAL stage 73','PAL stage 3'])
        assert original==digest(f,start+4096)
        f.seek(start+4096)
        assert f.read(512)==bytes((i*31+3)%256 for i in range(512))
        print('PASS boot image and volume header unchanged, persisted sector matches host')
        for name,offset,value,reason in [('unprovisioned',462,bytes(16),59),('marker',start,b'X',61),('overlap',470,struct.pack('<I',2048),59),('range',474,struct.pack('<I',0xffffffff),59)]:
            f.seek(offset)
            prev=f.read(len(value))
            f.seek(offset)
            f.write(value)
            before=digest(f,end)
            boot(disk,name,[f'disk     stopped Some({reason})'])
            assert before==digest(f,end)
            f.seek(offset)
            f.write(prev)
        before=digest(f,end)
        boot(disk,'ambiguous',['disk     offline: no validated disk'],['-drive','if=none,id=other,driver=null-co,size=1G','-device','virtio-blk-pci,drive=other,addr=07.0'])
        assert before==digest(f,end)
