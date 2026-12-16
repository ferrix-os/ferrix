"""Initialize only a new, offline Ferrix image with the administrator hash."""
from pathlib import Path
import struct,zlib,sqlite3
def provision(disk,seed):
    if not __debug__:raise RuntimeError('Assertions required')
    assert disk.stat().st_size==640*1024*1024
    payload=seed.read_bytes()
    assert payload[:16]==b'SQLite format 3\0' and 0<len(payload)<=10920*512
    db=sqlite3.connect(seed.resolve().as_uri()+'?mode=ro&immutable=1',uri=True)
    assert seed.read_bytes()==payload
    assert db.execute('pragma integrity_check').fetchall()==[('ok',)]
    assert db.execute('SELECT server_id,id,length(password),length(cert_hash) FROM account').fetchall()==[(1,0,52,0)]
    db.close()
    header=bytearray(512)
    name=b'starling-data/userdata.db'
    struct.pack_into('<8sI',header,0,b'FXSQL001',len(payload))
    header[12:12+len(name)]=name
    struct.pack_into('<I',header,508,zlib.crc32(header[:508]))
    first=262144
    offset=first*512+4096
    with disk.open('r+b') as f:
        f.seek(462)
        assert f.read(16)==struct.pack('<B3xB3xII',0,0xda,first,1048576)
        f.seek(first*512)
        assert f.read(24)==b'FERRIX-STAR-0001'+struct.pack('<II',first,1048576)
        assert not any(f.read(4096-24))
        assert not any(f.read(96*512+len(payload)))
        f.seek(offset+96*512)
        f.write(payload)
        f.seek(offset)
        f.write(header)
