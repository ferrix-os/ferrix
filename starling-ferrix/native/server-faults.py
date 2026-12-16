"""Fault controls, booting only throwaway loopback disks from server-combined."""
from pathlib import Path
import sys,os,hashlib
if not __debug__:raise RuntimeError('Assertions required')
base=Path(__file__).resolve().with_name('server-combined.py').read_text()
exec(compile(base[:base.index('boots=int(')],'server-combined.py','exec'))
import socket
def digest():
    with disk.open('rb') as f:return hashlib.file_digest(f,'sha256').digest()
def expect_line(expr):
    for _ in range(160):
        s=log.read_text(errors='replace')
        assert vm.poll() is None
        m=re.search(expr,s)
        if m:return m
        time.sleep(.1)
    raise RuntimeError(expr)
if os.getenv('FX_IMAGE'):raise RuntimeError('Fault tests must start without a seed')
cases=sys.argv[1:] or ['marker','extent','ambiguous','readonly','unseeded']
for case in cases:
    cmd=args.copy()
    with disk.open('r+b') as f:
        f.seek(462)
        f.write(struct.pack('<B3xB3xII',0,0xda,first,length-(case=='extent')))
        f.seek(first*512)
        f.write((b'X' if case=='marker' else b'F')+b'ERRIX-STAR-0001')
    if case=='ambiguous':
        second=Path(scratch.name)/'second.raw'
        with second.open('wb') as f:f.truncate(8*1024*1024)
        cmd+=['-drive',f'file={second},if=none,id=other,format=raw','-device','virtio-blk-pci,drive=other,addr=07.0']
    elif case=='readonly':
        cmd=[v+',readonly=on' if v.startswith('file='+str(disk)) else v for v in cmd]
    elif case not in ('marker','extent','unseeded'):raise ValueError(case)
    before=digest()
    log.write_text('')
    vm=sp.Popen(cmd,stdin=sp.DEVNULL)
    try:
        fp=expect_line(r'TLS key fingerprint ([0-9a-f]{32})')[1]
        expect_line('linux_abi=off')
        expect_line('isolated counter started')
        if case=='unseeded':expect_line(r'app +stopped')
        else:expect_line(r'disk +(?:offline|stopped)')
        sp.run([Path.home()/'.local/share/ferrix/live-acme/venv/bin/python',
                'private/unlock.py','--local','--fingerprint',fp],check=True)
        expect_line('TLS-READY')
        check_web()
        with socket.create_connection(('127.0.0.1',64738),timeout=3) as sock:
            try:assert not sock.recv(1)
            except ConnectionResetError:pass
        sp.run([work/'h3/target/debug/cohost-h3'],check=True,timeout=10)
        check_web()
        s=log.read_text(errors='replace')
        assert not any(b in s for b in ('STARLING-LOGIN','counter stopped','WEB-STOPPED'))
    finally:
        vm.terminate();vm.wait(timeout=6)
        (work/('fault-'+case+'.log')).write_text(log.read_text(errors='replace'))
    assert digest()==before
    print('PASS',case,'both sites served, disk unchanged, no Starling login')
