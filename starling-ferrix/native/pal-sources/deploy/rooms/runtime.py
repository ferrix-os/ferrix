from pathlib import Path
import subprocess as sp,time,sys,os
here=Path(__file__).resolve().parent
os.environ['SSL_CERT_FILE']=str(here/'private/chain.pem')

if not __debug__: raise RuntimeError('Run without -O')
image=Path(sys.argv[1]).resolve()
log=image.parent/'console.log'
log.write_text('')
args='/usr/bin/qemu-system-x86_64 -machine pc-i440fx-6.1 -accel kvm -cpu host -smp 1 -m 512 -vga std -display none -monitor none -nic none -no-reboot'.split()+['-serial',f'file:{log}','-drive',f'file={image},if=none,id=os,format=qcow2,snapshot=on','-device','virtio-blk-pci,drive=os,bootindex=1,addr=06.0','-netdev','user,id=e0,ipv6=off,restrict=off,net=192.0.2.0/24,host=192.0.2.1,hostfwd=tcp:127.0.0.1:64738-192.0.2.2:64738,hostfwd=udp:127.0.0.1:64738-192.0.2.2:64738','-device','virtio-net-pci,netdev=e0,addr=03.0','-netdev','user,id=e1,restrict=on','-device','virtio-net-pci,netdev=e1,addr=04.0']

import tempfile,socket,ssl,secrets
with tempfile.TemporaryDirectory() as path:
 args.extend(['-object',f'memory-backend-file,id=accounts,mem-path={path}/empty,size=1M,share=on','-device','ivshmem-plain,memdev=accounts,addr=05.0'])
 p=sp.Popen(args,stdin=sp.DEVNULL)
 try:
  for _ in range(160):
   time.sleep(.1)
   text=log.read_text(errors='replace')
   if 'PAL stage 3' in text and 'linux_abi=off' in text:break
   if 'app stopped' in text or p.poll()!=None:raise RuntimeError('guest failed')
  else:raise RuntimeError('timed out')
  addr=('127.0.0.1',64738)
  ctx=ssl.create_default_context(cafile=os.environ['SSL_CERT_FILE'])
  with socket.create_connection(addr,timeout=4) as raw,ctx.wrap_socket(raw,server_hostname=addr[0]) as stream,socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as udp:
   udp.connect(addr)
   udp.settimeout(4)
   for size in (1,64,1024,1400):
    a,b=secrets.token_bytes(size),secrets.token_bytes(size)
    stream.sendall(a)
    udp.send(b)
    assert udp.recv(2048)==b
    data=b''
    while len(data)<size:
     part=stream.recv(size-len(data))
     assert part
     data+=part
    assert data==a
   print('PASS',stream.version(),'TCP and UDP through native Tokio channel, 1/64/1024/1400 bytes')
 finally:
  p.terminate()
  p.wait(timeout=5)
