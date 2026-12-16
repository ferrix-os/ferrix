"""Measure private cold startup under emulation without changing the acceptance deadline."""
from pathlib import Path
src=Path(__file__).with_name('server-combined.py').read_text()
exec(compile(src[:src.index('boots=int(')],'server-combined.py','exec'))
assert release and accel=='tcg'
start=time.monotonic()
vm=sp.Popen(args,stdin=sp.DEVNULL)
try:
    fp=wait_for(r'TLS key fingerprint ([0-9a-f]{32})')[1]
    wait_for('linux_abi=off')
    wait_for('STARLING-RELAY')
    sp.run([Path.home()/'.local/share/ferrix/live-acme/venv/bin/python',
            'private/unlock.py','--local','--fingerprint',fp],check=True)
    wait_for('TLS-READY')
    check_web()
    for i in range(60):
        assert vm.poll() is None
        with disk.open('rb') as f:
            f.seek(first*512+4096)
            heads=[f.read(512) for _ in range(96)]
        names=[h[12:].split(b'\0')[0].decode('ascii','replace')[:54] for h in heads if h[:8]==b'FXSQL001']
        stats=Path(f'/proc/{vm.pid}/stat').read_text().split()
        print(round(time.monotonic()-start,1),'CPU ticks',stats[13:15],len(names),'files',names[-3:])
        if 'STARLING-LOGIN' in log.read_text(errors='replace'):
            print('Ready',time.monotonic()-start)
            check_web()
            break
        if i%6==5:check_web()
        time.sleep(5)
finally:
    vm.terminate();vm.wait(timeout=8)
    (work/'tcg-boot.log').write_bytes(log.read_bytes())
