"""Private Mumble client pair. Run via SSH local forwarding to Oracle port 64738."""
import ssl,socket,struct,sys,time
from pathlib import Path
assert __debug__
ctx=ssl.create_default_context(cadata=sys.stdin.read())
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
        self.sock=ctx.wrap_socket(socket.create_connection(('127.0.0.1',64738),timeout=20),server_hostname='localhost')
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
            if t==15:self.setup=parse(b)
            if t==kind:return parse(b)
            if t in (4,12):raise RuntimeError('login or permission denied')
        raise TimeoutError(kind)
    def close(self):
        self.reader.close()
        self.sock.close()

# Single-block Mumble test vectors only. Derive the exact reply bytes from
# the server's negotiated session and compare the entire authenticated packet.
from cryptography.hazmat.primitives.ciphers import Cipher,algorithms,modes
import hmac
def xor(a,b):return bytes(x^y for x,y in zip(a,b))
def double(a):
    n=int.from_bytes(a,'big')
    return (((n<<1)%(1<<128))^(0x87 if n>>127 else 0)).to_bytes(16,'big')
def vector(peer,direction,index,msg):
    assert 0<len(msg)<16
    cipher=Cipher(algorithms.AES(peer.setup[1]),modes.ECB())
    def enc(block):return cipher.encryptor().update(block)
    iv=((int.from_bytes(peer.setup[direction],'little')+index)%(1<<128)).to_bytes(16,'little')
    delta=double(enc(iv))
    pad=enc(xor(delta,(len(msg)*8).to_bytes(16,'big')))
    tag=enc(xor(xor(delta,double(delta)),msg+pad[len(msg):]))
    return iv[:1]+tag[:3]+xor(msg,pad)
def check_ping(p):
    packet=p.udp.recv(1024)
    assert 4<len(packet)<=64
    iv=((int.from_bytes(p.setup[3],'little')+1)%(1<<128)).to_bytes(16,'little')
    assert iv[:1]==packet[:1]
    cipher=Cipher(algorithms.AES(p.setup[1]),modes.ECB())
    def enc(block):return cipher.encryptor().update(block)
    d=enc(iv)
    c=packet[4:]
    raw=b''
    checksum=bytes(16)
    while len(c)>16:
        d=double(d)
        block=xor(d,cipher.decryptor().update(xor(d,c[:16])))
        assert any(block[:-1])
        checksum=xor(checksum,block)
        raw+=block
        c=c[16:]
    d=double(d)
    pad=enc(xor(d,(len(c)*8).to_bytes(16,'big')))
    last=xor(pad,c)
    checksum=xor(checksum,last+pad[len(c):])
    tag=enc(xor(xor(d,double(d)),checksum))
    assert hmac.compare_digest(packet[1:4],tag[:3])
    assert (raw+last).startswith(b'\x20')
def expect(p,index,data):
    msg=p.udp.recv(1024)
    assert hmac.compare_digest(msg,vector(p,3,index,data)),('unexpected packet',len(msg))
a,b=Peer(b'VoiceOne'),Peer(b'VoiceTwo')
for p in (a,b):
    p.udp=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
    p.udp.settimeout(4)
    p.udp.connect(('127.0.0.1',64738))
    p.udp.send(vector(p,2,1,b'\x20\x01'))
    check_ping(p)
print('PASS authenticated UDP pings')
for src,dst in [(a,b),(b,a)]:
    frame=b'\x01\x03\xf8\xff\xfe'
    packet=vector(src,2,2,b'\x80'+frame)
    src.udp.send(packet)
    assert src.session<128
    expect(dst,2,bytes([128,src.session])+frame)
    src.udp.send(packet)
    dst.udp.settimeout(.75)
    try:dst.udp.recv(1024)
    except socket.timeout:pass
    else:raise AssertionError('replay accepted')
    dst.udp.settimeout(4)
print('PASS two-way authenticated Opus silence and replay rejection')
for p in (a,b):p.udp.close();p.close()
