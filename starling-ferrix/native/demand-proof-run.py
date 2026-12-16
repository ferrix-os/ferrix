"""Only disposable disks, no network forwards or credential provision."""
from pathlib import Path
import tempfile
src=Path('server-combined.py').read_text().replace('combined-test','demand-proof')
src=src.replace("log=root/'cohost.log'","log=Path(scratch.name)/'negative.serial'")
exec(compile(src[:src.index('boots=int(')],'server-combined.py','exec'))
args[args.index(nic)] = nic.split(',hostfwd=')[0]
args[args.index('file:cohost.log')]='file:'+str(log)
payload=(image.parent/'native/native-app').read_bytes()
payload+=bytes(-len(payload)%4096)
with tempfile.TemporaryDirectory(dir=Path.home()) as tmp:
    for case,why in [('proof','DEMAND-TEST complete')]:
        data=bytearray(payload)
        serial='FXPAGE001'
        if case=='identity':serial='FXWRONG01'
        if case=='truncated':del data[-4096:]
        if case=='altered':data[4096]^=1
        if case=='swapped':data[4096:8192],data[8192:12288]=data[8192:12288],data[4096:8192]
        path=Path(tmp)/case
        path.write_bytes(data)
        path.chmod(0o400)
        extra=['-drive',f'file={path},if=none,id=pages,format=raw,readonly=on,cache=none','-device',f'ide-cd,drive=pages,bus=ide.0,unit=0,serial={serial}']
        log.write_text('')
        vm=sp.Popen(args+extra,stdin=sp.DEVNULL,stderr=sp.DEVNULL)
        try:
            for _ in range(260):
                msg=log.read_text(errors='replace')
                if any(x in msg for x in ('FERRIX-WEB-STOPPED','app stopped','STARLING-LOGIN')) or vm.poll()!=None:break
                time.sleep(.1)
            assert why in msg,(case,msg[-350:])
            if case=='clean':
                assert 'DEMAND reads=' in msg
            else:
                assert 'STARLING-LOGIN' not in msg
                for check in ('contention','loss','timeout offline'):
                    assert 'DEMAND-TEST '+check+' PASS' in msg
                    print('PASS',check)
                assert 'app stopped' in msg or 'FERRIX-WEB-STOPPED' in msg,(case,msg[-250:])
            print('PASS control',case,why)
        finally:
            if vm.poll()==None:vm.terminate()
            vm.wait(timeout=10)
        path.unlink()
