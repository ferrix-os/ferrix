"""Two independent native-wire peers. No TCP audio is sent or consumed."""
import socket, ssl, struct, os, math, time
from pymumble_py3.crypto import CryptStateOCB2
from pymumble_py3 import mumble_pb2 as pb
import opuslib
addr=('127.0.0.1',64739)
# Ephemeral local VM only. Do not send a password to an untrusted guest.
ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
ctx.check_hostname=False
ctx.verify_mode=ssl.CERT_NONE
pins=set()
if not __debug__: raise RuntimeError('run without -O')
class Peer:
 def __init__(self,name,password='',modern=False):
  self.control=ctx.wrap_socket(socket.create_connection(addr,timeout=20),server_hostname=addr[0])
  pins.add(self.control.getpeercert(binary_form=True))
  if len(pins)!=1 or password: raise ValueError('local guests only')
  self.stream=self.control.makefile('rb')
  self.voice=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
  self.voice.settimeout(2)
  self.voice.connect(addr)
  self.crypto=CryptStateOCB2()
  self.channels={}
  self.users={}
  self.send(0,pb.Version(version=0x10500 if modern else 0x10400))
  self.send(2,pb.Authenticate(username=name,password=password,opus=True))
  while True:
   t,b=self.read()
   if t==7:
    channel=pb.ChannelState.FromString(b)
    self.channels[channel.channel_id]=channel
   if t==9:
    user=pb.UserState.FromString(b)
    self.users[user.session]=user
   if t==15:
    setup=pb.CryptSetup.FromString(b)
    self.crypto.set_key(setup.key,bytearray(setup.client_nonce),bytearray(setup.server_nonce))
   if t==5:
    sync=pb.ServerSync.FromString(b)
    self.session=sync.session
    self.perms=sync.permissions
    break
 def send(self,t,p):
  b=p.SerializeToString()
  self.control.sendall(struct.pack('!HI',t,len(b))+b)
 def read(self):
  h=self.stream.read(6)
  if not h: raise EOFError
  t,n=struct.unpack('!HI',h)
  return t,self.stream.read(n)
 def ping(self):
  # Registration at the voice service is asynchronous with ServerSync.
  self.voice.settimeout(.35)
  try:
   for i in range(10):
    plain=bytes([32,1+i])
    self.voice.send(self.crypto.encrypt(plain)[:len(plain)+4])
    try:
     assert self.recv()[0]==32
     return
    except socket.timeout:pass
   raise TimeoutError('no encrypted UDP ping response')
  finally:self.voice.settimeout(2)
 def recv(self):
  b=self.voice.recv(2048)
  return self.crypto.decrypt(b,len(b)-4)
 def close(self):
  self.voice.close()
  self.stream.close()
  self.control.close()
def packet_for(a):
 pcm=struct.pack('<960h',*(int(9000*math.sin(2*math.pi*440*i/48000)) for i in range(960)))
 enc=opuslib.Encoder(48000,1,'voip')
 enc.bitrate=24000
 payload=enc.encode(pcm,960)
 assert len(payload)<128
 # pymumble 1.6.1 returns padded ciphertext. The wire is plaintext length + 4.
 return a.crypto.encrypt(bytes([128,1,len(payload)])+payload)[:7+len(payload)]
if __name__=="__main__":
 a=Peer("VoiceA")
 b=Peer("VoiceB")
 time.sleep(.25)
 a.ping()
 b.ping()
 pcm=struct.pack('<960h',*(int(9000*math.sin(2*math.pi*440*i/48000)) for i in range(960)))
 enc=opuslib.Encoder(48000,1,'voip')
 enc.bitrate=24000
 payload=enc.encode(pcm,960)
 assert len(payload)<128
 packet=a.crypto.encrypt(bytes([128,1,len(payload)])+payload)[:7+len(payload)]
 a.voice.send(packet)
 data=b.recv()
 assert data==bytes([128,a.session,1,len(payload)])+payload,(data[:9],len(data))
 out=opuslib.Decoder(48000,1).decode(bytes(data[4:]),960)
 assert max(struct.unpack('<960h',out))>1000
 print("Direct UDP authenticated Opus OK",len(out))
 a.voice.send(packet)
 b.voice.settimeout(.35)
 try:b.recv()
 except socket.timeout:print("UDP replay dropped")
 else:raise AssertionError('duplicate')
 # Exercise 1.5 protobuf framing and cross-format fanout with the same Opus payload.
 import subprocess
 from google.protobuf import descriptor_pb2,descriptor_pool,message_factory
 from pathlib import Path
 here=Path(__file__).resolve().parent
 proto=Path(os.environ['STARLING_SOURCE'])/'crates/proto/classic/proto'
 fd=descriptor_pb2.FileDescriptorSet.FromString(subprocess.check_output(
    ['protoc','--descriptor_set_out=/dev/stdout','MumbleUDP.proto'],cwd=proto)).file[0]
 pool=descriptor_pool.DescriptorPool()
 pool.Add(fd)
 factory=message_factory.MessageFactory(pool)
 def message(name):return factory.GetPrototype(pool.FindMessageTypeByName(fd.package+'.'+name))
 Audio=message('Audio')
 Ping=message('Ping')
 modern=Peer("VoiceModern",modern=True)
 def transmit(kind,obj):
  raw=bytes([kind])+obj.SerializeToString()
  modern.voice.send(modern.crypto.encrypt(raw)[:len(raw)+4])
 transmit(1,Ping(timestamp=4242))
 reply=modern.recv()
 assert reply[0]==1 and Ping.FromString(bytes(reply[1:])).timestamp==4242
 a.voice.send(packet_for(a))
 raw=modern.recv()
 assert raw[0]==0
 received=Audio.FromString(bytes(raw[1:]))
 assert received.sender_session==a.session and received.opus_data==payload
 transmit(0,Audio(frame_number=3,opus_data=payload,target=0))
 assert a.recv()==bytes([128,modern.session,3,len(payload)])+payload
 print("Modern protobuf UDP ping and bidirectional legacy/modern Opus OK")
 modern.close()
 a.close()
 b.close()
