"""One 512 MiB Linux-ABI-off boot, using lab-only keys and host-loopback ports."""
from pathlib import Path
import json, os, re, secrets, subprocess as sp, sys, time

if not __debug__: raise RuntimeError('Assertions required')
root=Path.cwd()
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
      '-serial file:cohost.log -drive file=cohost.qcow2,if=none,id=os,format=qcow2,snapshot=on '
      '-device virtio-blk-pci,drive=os,bootindex=1,addr=06.0 -netdev').split()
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
    for _ in range(120):
        assert vm.poll() is None
        found=re.search(pattern,log.read_text(errors='replace'))
        if found:return found
        time.sleep(.15)
    raise RuntimeError(pattern)
vm=sp.Popen(args,stdin=sp.DEVNULL)
try:
    fp=wait_for(r'TLS key fingerprint ([0-9a-f]{32})')[1]
    wait_for('linux_abi=off')
    wait_for('STARLING-READY')
    sp.run([Path.home()/'.local/share/ferrix/live-acme/venv/bin/python',
            'private/unlock.py','--local','--fingerprint',fp],check=True)
    wait_for('STARLING-TLS')
    check_web()
    for test in sys.argv[1:] or ['guests','rooms','udp','check']:
        path=root/'deploy/native'/(test+'.py')
        print('Running',test)
        time.sleep(1)
        p=sp.Popen(['venv/bin/python','-u',path],cwd=clients)
        try:
            if test in ['udp','check']:
                sp.run(['h3/target/debug/cohost-h3'],check=True,timeout=8)
            check_web()
            assert p.wait(timeout=55)==0
        finally:
            if p.poll() is None:p.terminate();p.wait(timeout=5)
        check_web()
    text=log.read_text(errors='replace')
    assert 'app stopped' not in text and 'STARLING-STOPPED' not in text
    print('PASS native cohost 512 MiB, 1 CPU, linux_abi=off')
finally:
    vm.terminate()
    vm.wait(timeout=6)
