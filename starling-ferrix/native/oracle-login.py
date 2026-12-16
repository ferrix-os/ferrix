"""Private Mumble client pair. Run via SSH local forwarding to Oracle port 64738."""
import ssl,socket,struct,sys,time
from pathlib import Path
assert __debug__
ctx=ssl.create_default_context(cafile=str(Path(sys.argv[1])))
def num(n):
    return bytes([n]) if n<128 else bytes([128|(n&127)])+num(n>>7)
def field(n,s):
    return num(n*8+2)+num(len(s))+s
def val(buf):
    r=0
    for i,b in enumerate(buf[:10]):
        r|=(b&127)<<(7*i)
        if b<128:return r,buf[i+1:]
    raise ValueError()
def parse(buf):
    fields={}
    while buf:
        tag,buf=val(buf)
        if tag%8==0:v,buf=val(buf)
        elif tag%8==2:
            n,buf=val(buf)
            v,buf=buf[:n],buf[n:]
        else:raise ValueError(tag)
        fields[tag//8]=v
    return fields
class Peer:
    def __init__(self,name,password=b''):
        t=time.monotonic()
        self.sock=ctx.wrap_socket(socket.create_connection(('127.0.0.1',int(sys.argv[2])),timeout=20),server_hostname='localhost')
        self.reader=self.sock.makefile('rb')
        self.send(0,b'\x08'+num(0x10400))
        self.send(2,field(1,name)+field(2,password)+b'\x28\x01')
        self.session=self.read(5)[1]
        print('PASS login',name.decode(),round(time.monotonic()-t,2),'seconds')
    def send(self,t,b):
        self.sock.sendall(struct.pack('!HI',t,len(b))+b)
    def read(self,kind):
        for _ in range(96):
            h=self.reader.read(6)
            if not h:raise EOFError(kind)
            t,n=struct.unpack('!HI',h)
            assert n<=1024*1024
            b=self.reader.read(n)
            if t==kind:return parse(b)
            if t in (4,12):raise RuntimeError('login or permission denied')
        raise TimeoutError(kind)
    def close(self):
        self.reader.close()
        self.sock.close()
if __name__=='__main__':
    a=Peer(b'OracleOne')
    b=Peer(b'OracleTwo')
    assert a.session!=b.session
    a.send(11,b'\x10'+num(b.session)+field(5,b'private-check'))
    msg=b.read(11)
    assert msg[1]==a.session and msg[5]==b'private-check'
    print('PASS private message')
    b.close()
    secret=sys.stdin.buffer.readline().strip()
    if secret:
        assert len(secret)==48
        admin=Peer(b'SuperUser',secret)
        for peer,privileged in [(admin,True),(a,False)]:
            peer.send(20,b'\x08\x00')
            perms=peer.read(20)
            assert perms[1]==0 and bool(perms[2]&1)==privileged
        print('PASS administrator and visitor permissions')
        admin.close()
    a.close()
