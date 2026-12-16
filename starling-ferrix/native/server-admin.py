"""Private administrator test. A temporary credential arrives via stdin."""
from udp import Peer,pb
import sys
password=sys.stdin.readline().strip()
assert len(password)==48
class FancyPeer(Peer):
    def send(self,t,p):
        # Starling Version.fancy_protocol, field 1000, epoch 1.
        if t==0:p.MergeFromString(bytes([0xc0,0x3e,1]))
        super().send(t,p)
from udp import ctx
from pathlib import Path
import subprocess
base=Path(__file__).parent
cert=base/'client.pem'
key=base/'client.key'
subprocess.run(['openssl','req','-x509','-newkey','ec','-pkeyopt','ec_paramgen_curve:prime256v1','-nodes','-days','1','-subj','/CN=FXLab','-keyout',key,'-out',cert],check=True,stderr=subprocess.DEVNULL)
ctx.load_cert_chain(cert,key)
admin=FancyPeer("SuperUser",password)
assert admin.session
print("PASS authenticated SuperUser")
guest=Peer("VisitorFX")

def read(peer,kind,message):
    for _ in range(64):
        t,b=peer.read()
        if t==kind:return message.FromString(b)
        if t==12:raise AssertionError(('unexpected denial',pb.PermissionDenied.FromString(b).type))
    raise AssertionError(kind)
# ServerSync intentionally advertises all bits, effective permissions
# arrive separately in PermissionQuery.
for peer,is_admin in ((admin,True),(guest,False)):
    peer.send(20,pb.PermissionQuery(channel_id=0))
    grant=read(peer,20,pb.PermissionQuery)
    print("Effective root permissions",hex(grant.permissions))
    assert grant.channel_id==0 and bool(grant.permissions&1)==is_admin
guest.send(13,pb.ACL(channel_id=0,query=True))
denial=read(guest,12,pb.PermissionDenied)
print("PASS unprivileged ACL request rejected",denial.type)
admin.send(13,pb.ACL(channel_id=0,query=True))
assert read(admin,13,pb.ACL).channel_id==0
print("PASS administrator ACL query")
admin.send(8,pb.UserRemove(session=guest.session,reason="lab removal",ban=False))
kick=read(admin,8,pb.UserRemove)
assert kick.session==guest.session and not kick.ban
print("PASS administrative kick")
guest.close()
from pathlib import Path
import subprocess,json
from google.protobuf import descriptor_pb2,descriptor_pool,message_factory
proto=Path(__file__).resolve().parents[2]/'crates/proto/fancy/proto'
defs=descriptor_pb2.FileDescriptorSet.FromString(subprocess.check_output(
    ['protoc','--include_imports','--descriptor_set_out=/dev/stdout','fancy/feature.proto'],cwd=proto))
pool=descriptor_pool.DescriptorPool()
for fd in defs.file:pool.Add(fd)
Envelope=message_factory.MessageFactory(pool).GetPrototype(pool.FindMessageTypeByName('starling.fancy.feature.v1.PluginsEnvelope'))
def request(name,kind,data,expected):
    msg=Envelope()
    msg.opaque.plugin=name
    msg.opaque.payload_type=kind
    msg.opaque.payload=json.dumps(data).encode()
    admin.control.settimeout(7)
    admin.send(1010,msg)
    for _ in range(24):
        reply=read(admin,1010,Envelope)
        print('Reply',reply.WhichOneof("body"),reply.opaque.plugin,reply.opaque.payload_type)
        if reply.opaque.plugin==name and reply.opaque.payload_type==expected:
            return json.loads(reply.opaque.payload)
    raise AssertionError(expected)
query=Envelope()
query.query.SetInParent()
admin.send(1010,query)
assert read(admin,1010,Envelope).HasField('registry')
print('PASS plugin registry query')
invite=request('fancy-live-doc','OpenRequest',dict(channelId=0,slug='fxcheck',title='Lab',mode='private'),'Invite')
assert invite['slug']=='fxcheck' and invite['token'] and invite['wsUrl']
print('PASS Live Doc invite')
room=request('fancy-friends','friends.open',{},'friends.room')
assert room['channelId']>0 and room['peerUserId']==0
print('PASS Friends self-notepad room')
import live_doc
live_doc.verify(invite)
# One identity for the lifetime of the disposable disk across cold boots.
identity=base.parents[2]
assert base.parent.name=='deploy' and base.parents[1].name in ('0','1')
account=identity/'member.id'
key=identity/'member.key'
cert=identity/'member.pem'
if base.parents[1].name=='0':
    assert not cert.exists()
    subprocess.run(['openssl','req','-x509','-newkey','ec','-pkeyopt','ec_paramgen_curve:prime256v1','-nodes','-days','1','-subj','/CN=FXMember','-keyout',key,'-out',cert],check=True,stderr=subprocess.DEVNULL)
ctx.load_cert_chain(cert,key)
member=Peer("MemberFX")
state=member.users[member.session]
if base.parents[1].name=='0':
    assert not state.HasField("user_id")
    admin.send(9,pb.UserState(session=member.session,user_id=0))
    for _ in range(24):
        state=read(member,9,pb.UserState)
        if state.session==member.session and state.HasField('user_id'):break
    assert state.HasField('user_id') and 0<state.user_id<2**31
    account.write_text(str(state.user_id))
    print("PASS registration of a separate client certificate")
else:
    assert state.HasField('user_id') and state.user_id==int(account.read_text())
    print("PASS registered client certificate and account ID after cold boot")
member.close()
admin.close()
