"""Mutate only a disposable KVM disk. No unlock and no credentials."""
import mmap
from pathlib import Path
src=Path('server-combined.py').read_text().replace('combined-test','cached-test')
src=src.replace("log=root/'cohost.log'","log=Path(scratch.name)/'negative.serial'")
exec(compile(src[:src.index('boots=int(')],'server-combined.py','exec'))
args[args.index(nic)] = nic.split(',hostfwd=')[0]
log=Path(scratch.name)/'negative.serial'
args[args.index('file:cohost.log')]='file:'+str(log)
payload=(image.parent/'native/native-app').read_bytes()
archive=(image.parent/'INITRD.IMG').read_bytes()
with disk.open('r+b') as f, mmap.mmap(f.fileno(),0) as mem:
    start=mem.find(archive)
    assert start>=0 and archive.count(payload)==1
    elf=start+archive.index(payload)
    ph=elf+struct.unpack_from('<Q',payload,32)[0]
    offset,va,_,size=struct.unpack_from('<QQQQ',mem,ph+8)
    trailer=start+archive.rindex(b'TRAILER!!!')-110
    for name,pos,value,reason in [
        ('padding',elf+offset+size,b'X','nonzero image padding'),
        ('machine',elf+18,b'\xb7','invalid ELF'),
        ('entry',elf+24,struct.pack('<Q',va+size),'image entry'),
        ('wx',ph+4,b'\x07','W+X'),
        ('overlap',ph+56+16,struct.pack('<Q',va),'unsupported LOAD'),
        ('overflow',ph+8,struct.pack('<Q',2**64-4096),'invalid ELF'),
        ('truncated',trailer+54,b'7FFFFFFF','invalid archive'),
    ]:
        old=mem[pos:pos+len(value)]
        assert old!=value
        mem[pos:pos+len(value)]=value
        mem.flush()
        log.write_text('')
        vm=sp.Popen(args,stdin=sp.DEVNULL,stderr=sp.DEVNULL)
        try:
            for _ in range(250):
                msg=log.read_text(errors='replace')
                if 'IMG-CACHE' in msg or vm.poll() is not None:break
                time.sleep(.1)
            assert 'IMG-CACHE refused '+reason in msg and 'IMG-CACHE ready' not in msg,(name,msg[-300:])
            print('PASS refused',name,reason)
        finally:
            if vm.poll() is None:vm.terminate()
            vm.wait(timeout=10)
            mem[pos:pos+len(old)]=old
