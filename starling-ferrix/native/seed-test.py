"""One 512 MiB Linux-ABI-off boot, using lab-only keys and host-loopback ports."""
from pathlib import Path
import json, os, re, secrets, subprocess as sp, sys, time

if not __debug__: raise RuntimeError('Assertions required')
import tempfile,struct
work=Path(os.environ['W'])
root=work/'relay'
os.chdir(root)
image=root/'lab-admin.qcow2'
scratch=tempfile.TemporaryDirectory(dir=root)
disk=Path(scratch.name)/'lab.raw'
sp.run(['qemu-img','convert','-f','qcow2','-O','raw',str(image),str(disk)],check=True)
first=262144
length=1048576
assert disk.stat().st_size==first*512
with disk.open('r+b') as f:
    f.truncate((first+length)*512)
    f.seek(462)
    f.write(struct.pack('<B3xB3xII',0,0xda,first,length))
    f.seek(first*512)
    f.write(b'FERRIX-STAR-0001'+struct.pack('<II',first,length))
clients=Path(os.environ['BASE'])/'clients'
site='live.ferrix-os.org'
alt='nginx.'+site
os.environ['SSL_CERT_FILE']=str(root/'private/chain.pem')
log=root/'cohost.log'
log.write_text('')
nic='user,id=e0,ipv6=off,restrict=off,net=192.0.2.0/24,host=192.0.2.1'
for proto,port,guest in [('tcp',18088,80),('tcp',39453,443),('udp',39453,443),
                         ('tcp',64738,64738),('udp',64738,64738)]:
    nic+=f',hostfwd={proto}:127.0.0.1:{port}-192.0.2.2:{guest}'
args=('/usr/bin/qemu-system-x86_64 -machine pc-i440fx-6.1 -accel kvm -cpu host '
      '-smp 1 -m 512 -vga std -display none -monitor none -nic none -no-reboot '
      '-serial file:cohost.log -drive file=DISK,if=none,id=os,format=raw '
      '-device virtio-blk-pci,drive=os,bootindex=1,addr=06.0 -netdev').split()
args=[a.replace('DISK',str(disk)) for a in args]
args.extend([nic,'-device','virtio-net-pci,netdev=e0,addr=03.0','-netdev','user,id=e1,restrict=on',
             '-device','virtio-net-pci,netdev=e1,addr=04.0'])
def web(name,path):
    time.sleep(.26)
    return sp.check_output(['curl','-q','-fsS','--noproxy','*','--max-time','5','--http2',
        '--cacert',os.environ['SSL_CERT_FILE'],'--resolve',name+':39453:127.0.0.1',
        '-H','Host: '+name,'-w','%{http_version}','https://'+name+':39453'+path])
def check_web():
    health=web(site,'/health.txt')
    assert health[-1:]==b'2' and health[:-1].strip()==b'Ferrgate on Ferrix'
    assert web(site,'/status.js')==(root/'site/status.js').read_bytes()+b'2'
    nonce=secrets.token_hex(8)
    body=web(site,'/native/'+nonce)
    first=json.loads(body[:-1])
    assert first['nonce']==nonce and first['runtime']=='ferrix-native'
    second=json.loads(web(alt,'/')[:-1])
    assert second['count']>first['count']
    print('HTTP/2 health, status, nonce and second vhost OK',second['count'])
def wait_for(pattern):
    for _ in range(480):
        assert vm.poll() is None
        found=re.search(pattern,log.read_text(errors='replace'))
        if found:return found
        if re.search('app stopped|STARLING-STOPPED|STARLING-PANIC|app unavailable|WEB-STOPPED',log.read_text(errors='replace')):raise RuntimeError('guest stopped')
        time.sleep(.15)
    raise RuntimeError(pattern)
boots=int(os.environ.get("FX_TEST_BOOTS","1"))
assert boots in (1,2)
for iteration in range(boots):
    log.write_text('')
    print("Private boot",iteration+1)
    vm=sp.Popen(args,stdin=sp.DEVNULL)
    try:
        fp=wait_for(r'TLS key fingerprint ([0-9a-f]{32})')[1]
        wait_for('linux_abi=off')
        wait_for('STARLING-RELAY')
        sp.run([Path.home()/'.local/share/ferrix/live-acme/venv/bin/python',
                'private/unlock.py','--local','--fingerprint',fp],check=True)
        wait_for('TLS-READY')
        check_web()
        wait_for("STARLING-LOGIN")
        print("PASS server readiness")
        # Read only the public certificate from the lab's own disk. The guest
        # never sends a trust anchor over the TCP path under test.
        import sqlite3
        with disk.open('rb',buffering=0) as f:
            def snapshot():
                f.seek(first*512+4096)
                headers=[f.read(512) for _ in range(96)]
                files={h[12:].split(b'\0')[0]:i for i,h in enumerate(headers) if h[:8]==b'FXSQL001'}
                if b'fx-catalog.db-journal' in files:return None
                index=files[b'fx-catalog.db']
                f.seek(first*512+4096+512*(96+index*10920))
                return f.read(int.from_bytes(headers[index][8:12],'little'))
            for _ in range(60):
                blob=snapshot()
                time.sleep(.05)
                if blob and blob==snapshot():break
            else:raise RuntimeError('catalog not quiescent')
            c=sqlite3.connect(':memory:')
            c.deserialize(blob)
            assert c.execute("PRAGMA integrity_check").fetchall()==[("ok",)]
            certificate=c.execute("SELECT data FROM files WHERE name='/starling-data/cert.pem'").fetchone()[0]
            assert certificate.startswith(b'-----BEGIN CERTIFICATE-----')
            assert b'PRIVATE KEY' not in certificate
        password=c.execute("SELECT data FROM files WHERE name='/.lab-login'").fetchone()[0]
        assert len(password)==48
        assert b'PRIVATE KEY' not in certificate
    finally:
        vm.terminate()
        vm.wait(timeout=6)
    with disk.open('rb') as f:
        f.seek(first*512+4096)
        headers=[f.read(512) for _ in range(96)]
        names={h[12:].split(b'\0')[0]:i for i,h in enumerate(headers) if h[:8]==b'FXSQL001'}
        print('userdata files:',[n for n in names if b'userdata' in n])
        user=next(n for n in names if b'userdata' in n and not n.endswith((b'-wal',b'-shm',b'-journal')))
        out=Path(scratch.name)
        for suffix in [b'',b'-wal',b'-journal']:
            if user+suffix not in names:continue
            i=names[user+suffix]
            f.seek(first*512+4096+512*(96+i*10920))
            size=int.from_bytes(headers[i][8:12],'little')
            assert size<=10920*512
            (out/('userdata.db'+suffix.decode())).write_bytes(f.read(size))
    db=sqlite3.connect(out/'userdata.db')
    assert db.execute('pragma integrity_check').fetchall()==[('ok',)]
    assert db.execute('select server_id,id,length(password),length(cert_hash) from account').fetchall()==[(1,0,52,0)]
    assert user==b'starling-data/userdata.db'
    for table in ('blob','account_setting','account_device','account_record'):
        assert db.execute('SELECT count(*) FROM '+table).fetchone()==(0,)
    db.execute('VACUUM INTO ?', (str(out/'seed.db'),))
    db.close()
    content=(out/'seed.db').read_bytes()
    assert password not in content and certificate not in content and b'PRIVATE KEY' not in content
    assert content[:16]==b'SQLite format 3\x00' and 0<len(content)<=10920*512
    # Export only the compacted userdata database. The test password stays
    # separate in the private workspace. Never include it in the guest image.
    dest=work/'test-provision'
    dest.mkdir(mode=0o700,exist_ok=False)
    (dest/'userdata.db').write_bytes(content)
    (dest/'admin').write_bytes(password)
    print("PASS one salted administrator credential, no private keys or plaintext in seed",len(content))
