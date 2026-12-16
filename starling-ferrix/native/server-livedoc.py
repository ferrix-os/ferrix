"""Black-box WSS and Yjs sync test for the private Starling server."""
import base64, hashlib, os, socket, ssl, struct
from urllib.parse import urlsplit
from contextlib import contextmanager

@contextmanager
def connect(url, token, expect=101):
    assert url.scheme=='wss' and url.hostname=='live.ferrix-os.org' and url.port==64740
    assert url.path=='/ws/1/fxcheck' and not url.query
    assert token.isascii() and all(c.isalnum() or c in '-_.' for c in token)
    ctx=ssl.create_default_context(cafile=os.environ['FX_WEB_CA'])
    ctx.set_alpn_protocols(['http/1.1'])
    with socket.create_connection(('127.0.0.1',64740),timeout=7) as tcp:
        with ctx.wrap_socket(tcp,server_hostname=url.hostname) as sock:
            key=base64.b64encode(os.urandom(16))
            req=(f'GET {url.path}?token={token} HTTP/1.1\r\nHost: {url.netloc}\r\n'
                 'Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n'
                 'Sec-WebSocket-Key: ').encode()+key+b'\r\n\r\n'
            sock.sendall(req)
            with sock.makefile('rb') as f:
                status=f.readline(512).split()
                assert len(status)>=2 and int(status[1])==expect, status[:2]
                if expect==101:
                    headers={}
                    for _ in range(32):
                        line=f.readline(4096)
                        if line==b'\r\n':break
                        name,value=line.split(b':',1)
                        headers[name.lower()]=value.strip()
                    accept=hashlib.sha1(key+b'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest()
                    assert headers[b'sec-websocket-accept']==base64.b64encode(accept)
                yield sock,f

def send(ws,data):
    assert len(data)<126
    mask=os.urandom(4)
    ws[0].sendall(bytes((0x82,128+len(data)))+mask+bytes(v^mask[i%4] for i,v in enumerate(data)))

def receive(ws):
    f=ws[1]
    header=f.read(2)
    assert len(header)==2 and header[0]==0x82 and header[1]<126,header
    frame=f.read(header[1])
    assert len(frame)==header[1]
    return frame

def verify(invite):
    url=urlsplit(invite['wsUrl'])
    token=invite['token']
    with connect(url,'bad.token.invalid',401):pass
    print('PASS invalid Live Doc token rejected')
    with connect(url,token) as first,connect(url,token) as second:
        for ws in (first,second):
            assert receive(ws).startswith(b'\0\0')
        # Yjs v1: one string item, client 42, clock 0, root "text".
        update=bytes([1,1,42,0,4,1,4])+b'text'+bytes([5])+b'hello'+bytes([0])
        frame=bytes([0,2,len(update)])+update
        send(first,frame)
        assert receive(second)==frame
        # A new subscriber requests a full snapshot with an empty state vector.
        with connect(url,token) as third:
            assert receive(third).startswith(b'\0\0')
            send(third,bytes([0,0,1,0]))
            for _ in range(6):
                reply=receive(third)
                if reply[:1]==b'\x01':continue # awareness is independent of document state
                # Yrs can append its own SyncStep1 state vector (client 42, clock 5).
                snapshot=bytes([0,1,len(update)])+update
                assert reply in (snapshot,snapshot+bytes([0,0,3,1,42,5])),reply.hex()
                break
            else:raise AssertionError('missing sync reply')
    print('PASS Live Doc WSS edit, broadcast and fresh subscriber sync')
