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
print('Uptime',m['kernelMs'],'managed KiB',m['managedKiB'],'used KiB',m['managedKiB']-m['freeKiB'],'CPU bp',m['cpuBp'])
assert m['services']['starling']['running']
assert m['services']['starling']['rssKiB']<58000
assert m['freeKiB']>440000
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
