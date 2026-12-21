"""Load a pinned LP64 PIE, apply relative relocations and construct Sv48 tables."""
import struct as s, hashlib
from pathlib import Path
P=0x80000000
D=0xffff800000000000
K=0xffffffff80000000
A=0x40000
import sys
if not __debug__:
 raise SystemExit("fixture validation requires Python assertions")
mb=int(sys.argv[1])
assert mb in (8,12,16,20,24,32)
size=mb<<20
ram=bytearray(size)
def put(o,b):
 assert o>=0 and o+len(b)<=size
 ram[o:o+len(b)]=b
def words(o,*w): put(o,s.pack('<'+'Q'*len(w),*w))
def read(o): return s.unpack_from('<Q',ram,o)[0]
elf=(Path('nano.elf') if Path('nano.elf').exists() else Path('../nano.elf')).read_bytes()
print(hashlib.sha256(elf).hexdigest())
assert hashlib.sha256(elf).hexdigest()=="ce5c9b5369864ca1fce169dd168d0d00a6b38b4087f815b25c1f12f47b45309d"
def unpack(fmt,o): return s.unpack_from('<'+fmt,elf,o)
assert unpack('Q',24)[0]==K
assert unpack("HH",16)==(3,243)
segments=[]
spans=[]
for i in range(unpack('H',56)[0]):
 t,f,o,v,p,n,m,a=unpack('II6Q',unpack('Q',32)[0]+56*i)
 assert t not in (2,3)
 if t!=1: continue
 spans.append((v,v+m))
 assert v%4096==0 and f in (4,5,6) and n<=m
 base=A+v-K
 end=base+((m+4095)&~4095)
 assert base==(segments[-1][1] if segments else A)
 put(base,elf[o:o+n])
 segments.append((base,end,f))
limit=segments[-1][1]
count=0
for i in range(unpack('H',60)[0]):
 _,t,flags,addr,o,n=unpack('IIQQQQ',unpack('Q',40)[0]+64*i)
 if t==4:
  assert flags&2 and addr>=spans[-1][1] and o+n<=len(elf) and n%24==0 and unpack("Q",unpack("Q",40)[0]+64*i+56)[0]==24
  for j in range(o,o+n,24):
   v,kind,val=unpack('QQQ',j)
   assert kind==3 and K<=v<K+limit-A-7
   assert any(lo<=v and v+8<=hi for lo,hi in spans) and not addr<=val<addr+n
   words(A+v-K,val)
   count+=1
assert count==13248 and limit<size
fw=Path('firmware.bin').read_bytes()
dt=Path('nano.dtb').read_bytes()
assert len(fw)<=4096 and len(dt)<=4096
put(0,fw)
put(0x3000,dt)
words(0x4000,0x9000000000080010,K,D+A,D+0x2000)
tramp=Path('entry.bin').read_bytes()
assert len(tramp)<4096-64
put(0x4040,tramp)
cpio=Path("init.cpio").read_bytes()
init_end=limit+((len(cpio)+4095)&~4095)
assert limit<init_end<size
put(limit,cpio)
words(0x2000+168,P+limit,len(cpio))
regions=[(0,1),(0x2000,12),(0x3000,13),(0x4000,4),(0x5000,1),(0x10000,7),(0x30000,8),(A,5),(limit,6),(init_end,0),(size,None)]
for i,((start,kind),(end,_)) in enumerate(zip(regions,regions[1:])):
 assert 0<=start<end<=size
 words(0x2200+i*24,P+start,end-start,kind)
words(0x2000,0x4645525249584249,10+(3<<32),D+0x2200,len(regions)-1,D,P,size,P+A,K,limit-A,P+0x10000,0,0,0,D+A,65536)
words(0x2000+152,2<<32)
words(0x2000+192,P+0x3000,len(dt))
words(0x2000+288,K,0xffffffef00000000,5)
next_table=0x11000
def map_page(v,p,flags):
 global next_table
 tab=0x10000
 for shift in (39,30,21,12):
  slot=tab+((v>>shift)&511)*8
  if shift==12:
   assert not read(slot)
   words(slot,((P+p)>>2)|flags|0xc1)
  else:
   if not read(slot):
    assert next_table<0x30000
    words(slot,((P+next_table)>>2)|1)
    next_table+=4096
   tab=((read(slot)&~1023)<<2)-P
# Only this temporary low-half supervisor leaf is executable and writable.
map_page(P+0x4000,0x4000,14)
for off in range(0x2000,size,4096):
 if 0x5000<=off<0x10000: continue
 map_page(D+off,off,2 if off<0x4000 or A<=off<limit else 6)
for start,end,f in segments:
 for off in range(start,end,4096):map_page(K+off-A,off,{4:2,5:10,6:6}[f])
print('kernel end',hex(limit),'tables end',hex(next_table),'relocations',count)
# The archive must stay writable through its NX direct alias after reclamation.
Path("virt.bin").write_bytes(ram[:init_end])
