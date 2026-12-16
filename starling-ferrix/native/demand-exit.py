"""Exercise supervised restart on the separate test-only paging kernel."""
from pathlib import Path
import os
s=Path("check-exits.py").read_text().replace("exit-test","demand-exit-test")
import tempfile
with tempfile.TemporaryDirectory(dir=Path.home()) as tmp:
    path=Path(tmp)/'image.raw'
    data=(Path(os.environ['W'])/'volume/fx/build/x86_64/cached-test/native/native-app').read_bytes()
    path.write_bytes(data+bytes(-len(data)%4096))
    del data
    path.chmod(0o400)
    extra=['-drive',f'file={path},if=none,id=pages,format=raw,readonly=on,cache=none','-device','ide-cd,drive=pages,bus=ide.0,unit=0,serial=FXPAGE001']
    assert s.count("vm=sp.Popen(args,")==1
    s=s.replace("vm=sp.Popen(args,", "vm=sp.Popen(args+extra,")
    exec(compile(s,'check-exits.py','exec'))
    assert 'DEMAND reads=' in log.read_text(errors='replace')
