"""Verify the plugin host invokes both bundled implementations on login."""
from udp import Peer
from pathlib import Path
from compression import zstd
from google.protobuf import descriptor_pb2,descriptor_pool,message_factory
import subprocess,json
proto=Path(__file__).resolve().parents[2]/'crates/proto/classic/proto'
fd=descriptor_pb2.FileDescriptorSet.FromString(subprocess.check_output(
    ['protoc','--descriptor_set_out=/dev/stdout','Mumble.proto'],cwd=proto)).file[0]
pool=descriptor_pool.DescriptorPool()
pool.Add(fd)
Envelope=message_factory.MessageFactory(pool).GetPrototype(pool.FindMessageTypeByName(fd.package+'.PluginDataTransmission'))
seen=set()
class Probe(Peer):
    def read(self):
        tag,body=super().read()
        if tag==26:
            envelope=Envelope.FromString(body)
            if envelope.dataID=='fancy-plugin-info':
                assert not envelope.HasField("senderSession")
                data=envelope.data
                assert len(data)>=6 and data[0]==1 and data[1] in (0,1)
                size=int.from_bytes(data[2:6],'little')
                assert 0<size<=1024*1024
                raw=zstd.decompress(data[6:]) if data[1] else data[6:]
                assert len(raw)==size
                doc=json.loads(raw)
                assert doc['version'] and isinstance(doc['info'],dict)
                seen.add(doc['name'])
                print('Plugin advertised',doc['name'],doc['version'])
        return tag,body
a=Probe('FxExtensions')
try:
    expected={'fancy-friends','fancy-live-doc'}
    for _ in range(80):
        if expected<=seen:break
        a.read()
    assert expected<=seen
    print('PASS both signed-in plugin info messages')
finally:a.close()
