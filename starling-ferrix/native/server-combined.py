"""One 512 MiB Linux-ABI-off boot, using lab-only keys and host-loopback ports."""
from pathlib import Path
import json, os, re, secrets, subprocess as sp, sys, time

if not __debug__: raise RuntimeError('Assertions required')
import tempfile,struct
work=Path(os.environ['W'])
root=work/'relay'
os.chdir(root)
image=work/'volume/fx/build/x86_64/combined-test/ferrix-bios-linuxless-web.qcow2'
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
release=os.environ.get('FX_IMAGE')=='release'
if release:
    from provision import provision
    fresh=os.getenv('FX_FRESH_SEED')=='1'
    if fresh:
        # Simulate the operator-side provisioning path with single-use lab data.
        seed=Path(scratch.name)/'userdata.db'
        test_password=secrets.token_hex(24).encode()
        sp.run([sys.executable,'-I',work/'fresh-seed.py',seed],input=test_password+b'\n',check=True)
    else:
        seed=work/'test-provision/userdata.db'
    provision(disk,seed)
clients=Path(os.environ['BASE'])/'clients'
site='live.ferrix-os.org'
alt='nginx.'+site
os.environ['SSL_CERT_FILE']=str(root/'private/chain.pem')
log=root/'cohost.log'
log.write_text('')
nic='user,id=e0,ipv6=off,restrict=off,net=192.0.2.0/24,host=192.0.2.1'
for proto,port,guest in [('tcp',18088,80),('tcp',39453,443),('udp',39453,443),
                         ('tcp',64740,64740),('tcp',64738,64738),('udp',64738,64738)]:
    nic+=f',hostfwd={proto}:127.0.0.1:{port}-192.0.2.2:{guest}'
args=('/usr/bin/qemu-system-x86_64 -machine pc-i440fx-6.1 -accel kvm -cpu host '
      '-smp 1 -m 512 -vga std -display none -monitor none -nic none -no-reboot '
      '-serial file:cohost.log -drive file=DISK,if=none,id=os,format=raw '
      '-device virtio-blk-pci,drive=os,bootindex=1,addr=06.0 -netdev').split()
args=[a.replace('DISK',str(disk)) for a in args]
args.extend([nic,'-device','virtio-net-pci,netdev=e0,addr=03.0','-netdev','user,id=e1,restrict=on',
             '-device','virtio-net-pci,netdev=e1,addr=04.0'])
accel=os.environ.get('FX_ACCEL','kvm')
if accel=='tcg':
    args[args.index('kvm')]='tcg'
    args[args.index('host')]=os.getenv('FX_TCG_CPU','max')
elif accel!='kvm':raise ValueError(accel)
if os.environ.get('FX_SINGLE_NIC')=='1':
    assert args[-1].endswith('addr=04.0')
    del args[-4:]
print('Private guest',accel,'NICs',args.count('-netdev'))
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
def check_services(case='healthy'):
    m=json.loads(web(site,'/metrics.json')[:-1])
    rows=m['services']
    expected=['starling','counter','starling-blk']
    print('Service RSS and CPU',case,[(k,v['rssKiB'],v['cpuNs'],v['restarts']) for k,v in rows.items()])
    assert 'native-app' not in rows
    for name in expected:
        r=rows[name]
        alive=name not in {'disk':['starling','starling-blk'],'server':['starling'],'counter':['counter']}.get(case,[])
        assert r['running']==alive and r['peakKiB']>=r['rssKiB']
        if alive:
            assert r['uptimeMs']>0 and r['rssKiB']>0 and r['cpuNs']>0
        else:assert r['uptimeMs']==r['rssKiB']==r['cpuNs']==0 and r['peakKiB']>0
        assert r['restarts']==int(case=='web' and name!='starling-blk')
    print('PASS service rows',case)
def wait_for(pattern):
    # TCG translates the entire instruction stream in software. Measure it
    # separately and report any miss of the original 72s readiness bound.
    profile=accel=='tcg' and pattern=='STARLING-LOGIN' and os.getenv('FX_PROFILE_TCG')=='1'
    start=time.monotonic()
    for _ in range(2000 if profile else 480):
        assert vm.poll() is None
        found=re.search(pattern,log.read_text(errors='replace'))
        if found:
            if profile:
                elapsed=time.monotonic()-start
                print('TCG readiness seconds',round(elapsed,2),'72s target', 'met' if elapsed<=72 else 'MISSED')
            return found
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
        cert=Path(scratch.name)/'server.pem'
        if iteration:
            assert cert.read_bytes()==certificate
            print("PASS stable server certificate after restart")
        else:cert.write_bytes(certificate)
        client_env={**os.environ,'FX_WEB_CA':os.environ['SSL_CERT_FILE'],'SSL_CERT_FILE':str(cert)}
        testdir=Path(scratch.name)/str(iteration)/'deploy/native'
        testdir.mkdir(parents=True)
        (testdir.parents[1]/'crates').symlink_to(work/'native-upstream/crates',target_is_directory=True)
        udp=(work/'deploy/native/udp.py').read_text().replace('server_hostname=addr[0]',"server_hostname='localhost'")
        if accel=='tcg' and os.getenv('FX_PROFILE_TCG')=='1':
            # Diagnostic only, independently report client deadline misses.
            udp=udp.replace("  self.send(2,", """  import time
  started=time.monotonic()
  self.control.settimeout(50)
  self.send(2,""").replace('   if t==5:',"""   if t==5:
    seconds=time.monotonic()-started
    print('ServerSync after auth seconds',round(seconds,2),'20s target','met' if seconds<=20 else 'MISSED')""")
        # Decode refusal codes only. Do not log payloads, certificates or passwords.
        udp=udp.replace("   if t==7:", """   if t==4:
    raise AssertionError(('authentication rejected',pb.Reject.FromString(b).type))
   if t==7:""")
        (testdir/'udp.py').write_text(udp)
        (testdir/'session.py').write_text((work/'server-session.py').read_text())
        import socket
        with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
            sock.settimeout(1)
            sock.sendto(b'\0'*4+b'fxstatus',('127.0.0.1',64738))
            try:sock.recvfrom(1024)
            except socket.timeout:pass
            else:raise AssertionError('unexpected anonymous legacy ping response')
            sock.settimeout(4)
            ping=bytes([1,8,42])
            sock.sendto(ping,('127.0.0.1',64738))
            pkt,_=sock.recvfrom(1024)
            assert pkt==ping,('unexpected ping response',len(pkt))
            print('PASS anonymous protobuf ping, legacy silent')
        (testdir/'live_doc.py').write_text((work/'server-livedoc.py').read_text())
        (testdir/'admin.py').write_text((work/'server-admin.py').read_text())
        (testdir/'plugins.py').write_text((work/'server-plugins.py').read_text())
        for test in sys.argv[1:] or ['session','udp']:
            assert test in ('session','udp','admin','plugins')
            print('Running external',test,flush=True)
            before=time.monotonic()
            p=sp.Popen([clients/'venv/bin/python','-u',testdir/(test+'.py')],cwd=clients,env=client_env,stdin=sp.PIPE)
            if test=="admin":
                if release:
                    assert not c.execute("SELECT id FROM files WHERE name IN ('/.lab-login','/.diagnostics')").fetchall()
                    password=test_password if fresh else (work/'test-provision/admin').read_bytes()
                else:password=c.execute("SELECT data FROM files WHERE name='/.lab-login'").fetchone()[0]
                if not iteration:original_password=password
                assert password==original_password, "lab account reset during restart"
                p.stdin.write(original_password+b"\n")
            p.stdin.close()
            try:
                check_web()
                assert p.wait(timeout=55)==0
            finally:
                if p.poll() is None:p.terminate();p.wait(timeout=5)
                print(test,'duration seconds',round(time.monotonic()-before,2))
        check_web()
        sp.run([work/'h3/target/debug/cohost-h3'],check=True,timeout=10)
        check_web()
        check_services()
        text=log.read_text(errors='replace')
        assert 'app stopped' not in text and 'STARLING-STOPPED' not in text
        print('PASS native cohost 512 MiB, 1 CPU, linux_abi=off',accel)
    finally:
        vm.terminate()
        vm.wait(timeout=6)
