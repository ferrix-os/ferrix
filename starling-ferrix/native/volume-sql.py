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
        boot(disk,'wal-commit',['PAL stage 84','PAL stage 85'])
        assert original==digest(f,start+4096)
        f.seek(start+4096)
        headers=[f.read(512) for _ in range(96)]
        names={h[12:].split(b'\0')[0]:int.from_bytes(h[8:12],'little') for h in headers if h[:8]==b'FXSQL001'}
        print('files at interruption',names,flush=True)
        assert names[b'/data/userdata.db-wal']>32
        import sqlite3
        for i,h in enumerate(headers):
            name=h[12:].split(b'\0')[0]
            if name in [b'/data/'+db+b'.db'+suffix for db in (b'userdata',b'permissions',b'moderation') for suffix in (b'',b'-wal')]:
                f.seek(start+4096+512*(96+i*10920))
                (Path(tmp)/name.decode().split('/')[-1]).write_bytes(f.read(names[name]))
        for service,table,column,expected,n in [('userdata','account','name','native',2),('permissions','channel_acl','acls',bytes([1,0,255]),1),('moderation','ban','count(*)',0,1)]:
            assert names[f'/data/{service}.db-wal'.encode()]>32
            con=sqlite3.connect(Path(tmp)/(service+'.db'))
            try:
                assert con.execute('PRAGMA integrity_check').fetchone()==('ok',)
                assert con.execute('SELECT '+column+' FROM '+table).fetchall()==[(expected,)]
                assert con.execute('SELECT count(*) FROM starling_migration').fetchone()==(n,)
            finally:
                con.close()
        print('PASS independent SQLite recovery of extracted database and WAL',flush=True)
        boot(disk,'wal-recover',['PAL stage 86','PAL stage 3'])
        assert original==digest(f,start+4096)
        boot(disk,'wal-reopen',['PAL stage 86','PAL stage 3'])
        assert original==digest(f,start+4096)
        print('PASS committed account, ACL, ban rollback, integrity check, checkpoint, reopen and boot partition unchanged')
