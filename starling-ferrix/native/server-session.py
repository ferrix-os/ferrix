"""External Mumble clients against the full Ferrix server."""
from udp import Peer,pb
import time

def expect(peer,kind,parse,match):
    for _ in range(50):
        t,body=peer.read()
        if t==12:
            denial=pb.PermissionDenied.FromString(body)
            raise AssertionError(('permission denied',denial.type))
        if t==kind:
            item=parse.FromString(body)
            if match(item):return item
    raise AssertionError(kind)
a=Peer("AliceFX")
b=Peer("BobFX")
try:
    assert a.session!=b.session
    print("PASS two external verified TLS logins and distinct sessions")
    expect(a,9,pb.UserState,lambda x:x.session==b.session and x.name=="BobFX")
    assert a.session in b.users
    a.send(11,pb.TextMessage(channel_id=[0],message='ferrix-channel'))
    expect(b,11,pb.TextMessage,lambda x:x.message=='ferrix-channel' and x.actor==a.session)
    b.send(11,pb.TextMessage(session=[a.session],message='ferrix-direct'))
    expect(a,11,pb.TextMessage,lambda x:x.message=='ferrix-direct' and x.actor==b.session)
    print("PASS user sync, channel message and direct reply")
finally:
    a.close()
    b.close()
