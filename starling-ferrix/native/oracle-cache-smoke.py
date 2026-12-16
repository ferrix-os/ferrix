from pathlib import Path
src=Path('server-combined.py').read_text().replace('combined-test','oracle-cache-v1')
exec(compile(src[:src.index('boots=int(')],'server-combined.py','exec'))
import socket
for i in range(2):
    log.write_text('')
    vm=sp.Popen(args,stdin=sp.DEVNULL)
    try:
        for j in range(600):
            msg=log.read_text(errors='replace')
            if 'STARLING-LOGIN' in msg or vm.poll()!=None:break
            time.sleep(.1)
        assert all(x in msg for x in ('IMG-CACHE ready','STARLING-LOGIN','TLS key fingerprint'))
        assert not any(x in msg for x in ('app stopped','panic','TEST-EXIT'))
        with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as s:
            s.settimeout(4)
            s.connect(('127.0.0.1',64738))
            s.send(bytes([1,8,42]))
            assert s.recv(512)==bytes([1,8,42])
        print('PASS Oracle cache boot and discovery',i+1)
    finally:
        if vm.poll()==None:vm.terminate()
        vm.wait(timeout=10)
