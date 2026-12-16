#!/usr/bin/env python3
"""Read only the public certificate and verify both private hosts and UDP discovery."""
import json, socket, sqlite3, ssl, struct, subprocess, tempfile, time
from pathlib import Path
assert __debug__
def web(name,path):
    time.sleep(.35)
    result=subprocess.check_output(['curl','-q','--noproxy','*','--curves','X25519MLKEM768','-fsS','--max-time','8','--http2','--cacert','cert.pem','--resolve',name+':39454:127.0.0.1','-H','Host: '+name,'-w','%{http_version}','https://'+name+':39454'+path])
    assert result.endswith(b'2')
    return json.loads(result[:-1])
host='live.ferrix-os.org'
m=web(host,'/metrics.json')
print('Uptime',m['uptime'],'managed KiB',m['managedKiB'],'used KiB',m['managedKiB']-m['freeKiB'],'CPU bp',m['cpuBp'])
nonce=__import__('secrets').token_hex(8)
r=web(host,'/native/'+nonce)
assert r['nonce']==nonce and web('nginx.'+host,'/')['count']>r['count']
print('PASS HTTP/2 both hosts and counter')
with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as s:
    s.settimeout(5)
    s.connect(('127.0.0.1',64738))
    s.send(b'\x01\x08\x2a')
    assert s.recv(1024)==b'\x01\x08\x2a'
print('PASS UDP discovery')
with open('/var/lib/ferrix-starling/test.raw','rb',buffering=0) as f:
    def snapshot():
        f.seek(262144*512+4096)
        headers=[f.read(512) for _ in range(96)]
        files={h[12:].split(b'\0')[0]:i for i,h in enumerate(headers) if h[:8]==b'FXSQL001'}
        assert b'fx-catalog.db-journal' not in files
        i=files[b'fx-catalog.db']
        f.seek(262144*512+4096+512*(96+i*10920))
        n=int.from_bytes(headers[i][8:12],'little')
        assert 0<n<=10920*512
        return f.read(n)
    data=snapshot()
    time.sleep(.2)
    assert data==snapshot()
with tempfile.TemporaryDirectory(dir='/run/ferrix-starling') as d:
    path=Path(d)/'catalog'
    path.write_bytes(data)
    db=sqlite3.connect(path.as_uri()+'?mode=ro&immutable=1',uri=True)
    assert db.execute('pragma integrity_check').fetchall()==[('ok',)]
    cert=db.execute("select data from files where name='/starling-data/cert.pem'").fetchone()[0]
    db.close()
assert cert.startswith(b'-----BEGIN CERTIFICATE-----') and b'PRIVATE KEY' not in cert
ctx=ssl.create_default_context(cadata=cert.decode())
with ctx.wrap_socket(socket.create_connection(('127.0.0.1',64738),timeout=10),server_hostname='localhost') as s:
    assert s.getpeercert(binary_form=True)==ssl.PEM_cert_to_DER_cert(cert.decode())
print('PASS Starling TLS matches disk')
pin=Path('starling-public.pem')
if pin.exists():assert pin.read_bytes()==cert
else:
    with pin.open('xb') as f:f.write(cert)
