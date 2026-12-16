"""Private one-NIC KVM comparison. Compare free frames, not RSS, across archive release."""
from pathlib import Path
import os,sys
case=sys.argv.pop(1)
assert case in ('cached','demand')
s=Path('server-combined.py').read_text()
s=s.replace("combined-test","cached-test" if case=="cached" else "demand-test")
s=s.replace('    vm=sp.Popen(args','    began=time.monotonic()\n    vm=sp.Popen(args')
s=s.replace('        print("PASS server readiness")','''        print("PASS server readiness",round(time.monotonic()-began,3))
        def measure(phase):
            d=json.loads(web(site,'/metrics.json')[:-1])
            rows=d['services']
            print("RAM",phase,"managed",d['managedKiB'],"free",d['freeKiB'],"sample_min_free",d['managedKiB']-d['peakKiB'],"rss",rows['starling']['rssKiB'],"boot_ms",d['kernelMs'])
        measure('login')''')
s=s.replace('        check_services()',"""        check_services()
        for i in range(5):
            time.sleep(1)
            measure('idle')
        (work/('bench-'+case+'-'+str(iteration)+'.serial')).write_bytes(log.read_bytes())
        if case=='demand':assert 'DEMAND reads=' in log.read_text(errors='replace')
        if case=='cached':assert 'IMG-CACHE ready' in log.read_text(errors='replace')""")
import tempfile
with tempfile.TemporaryDirectory(dir=Path.home()) as tmp:
    path=Path(tmp)/'image.raw'
    data=(Path(os.environ['W'])/'volume/fx/build/x86_64/cached-test/native/native-app').read_bytes()
    assert data==(Path(os.environ['W'])/'volume/fx/build/x86_64/demand-test/native/native-app').read_bytes()
    path.write_bytes(data+bytes(-len(data)%4096))
    del data
    path.chmod(0o400)
    extra=['-drive',f'file={path},if=none,id=pages,format=raw,readonly=on,cache=none','-device','ide-cd,drive=pages,bus=ide.0,unit=0,serial=FXPAGE001']
    s=s.replace('boots=int(', 'args.extend(extra)\nboots=int(')
    exec(compile(s,'server-combined.py','exec'))
