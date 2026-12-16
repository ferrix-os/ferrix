"""Supervised service exits on an isolated throwaway disk."""
from pathlib import Path
import socket, sys, os
case=sys.argv[1]
assert case in ('web','counter','server','disk')
base=Path(__file__).with_name('server-combined.py').read_text().replace('combined-test','exit-test')
exec(compile(base[:base.index('boots=int(')],'server-combined.py','exec'))
def expect(pattern,n=1):
    for _ in range(500):
        assert vm.poll() is None
        values=re.findall(pattern,log.read_text(errors='replace'))
        if len(values)>=n:return values[-1]
        time.sleep(.1)
    raise RuntimeError(pattern)
def unlock(n):
    fp=expect(r'TLS key fingerprint ([0-9a-f]{32})',n)
    sp.run([Path.home()/'.local/share/ferrix/live-acme/venv/bin/python',
            'private/unlock.py','--local','--fingerprint',fp],check=True)
    expect('TLS-READY',n)
def ping(alive):
    with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
        sock.settimeout(2)
        ping=bytes([1,8,42])
        sock.sendto(ping,('127.0.0.1',64738))
        try:assert sock.recv(256)==ping and alive
        except socket.timeout:assert not alive
log.write_text('')
vm=sp.Popen(args,stdin=sp.DEVNULL)
try:
    unlock(1)
    expect('STARLING-LOGIN')
    check_web()
    ping(True)
    expect('TEST-EXIT '+str(ord(case[0])))
    if case=='web':
        expect('isolated app started',2)
        expect('STARLING-LOGIN',2)
        if log.read_text(errors='replace').count('TLS key fingerprint')>1:unlock(2)
    else:
        expect({'disk':r'disk +stopped','counter':r'counter stopped','server':r'app stopped'}[case])
    time.sleep(1)
    ping(case in ('web','counter'))
    if case!='counter':check_web()
    else:assert web(site,'/health.txt')[:-1].strip()==b'Ferrgate on Ferrix'
    check_services(case)
    s=log.read_text(errors='replace')
    assert s.count('isolated app started')==1+(case=='web')
    assert s.count('isolated counter started')==1+(case=='web')
    assert 'panic' not in s.lower()
    print('PASS supervised exit',case)
finally:
    vm.terminate();vm.wait(timeout=6)
    (work/('exit-'+case+'.log')).write_text(log.read_text(errors='replace'))
