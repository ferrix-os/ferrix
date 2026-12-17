"""Host-side admission checks for this exact static LP64 layout."""
import struct
from pathlib import Path
from collections import Counter

def check(blob):
    def get(fmt, offset):
        return struct.unpack_from('<'+fmt,blob,offset)
    assert blob[:7]==b'\x7fELF\x02\x01\x01'
    assert get('HHI',16)==(2,243,1)
    entry,ph,sh,flags,ehsize,phe,phn,she,shn=get('QQQIHHHHH',24)
    assert (ph,flags,ehsize,phe,phn,she)==(64,0,64,56,4,64)
    attr,rx,rw,stack=[get('IIQQQQQQ',ph+phe*i) for i in range(phn)]
    assert attr[0]==0x70000003 and stack[:2]==(0x6474e551,6)
    assert rx[:4]==(1,5,0,0x10000) and rw[:2]==(1,6)
    assert rw[2]+0x10000==rw[3] and rw[3]%4096==0
    assert 0<rx[5]<=rx[6]<=rw[2] and 0<rw[5]<=rw[6]<=65536
    assert rx[7]==rw[7]==4096 and rw[2]+rw[5]<=len(blob)<0x100000
    text=[get('IIQQQQ',sh+i*she) for i in range(shn) if get('Q',sh+i*she+8)[0]&4]
    assert len(text)==1
    _,kind,attr,addr,offset,n=text[0]
    assert kind==1 and attr==6 and addr==offset+0x10000 and offset+n<=rx[5]
    assert addr<=entry<addr+n and entry%4==0 and n%4==0
    count=Counter()
    for pos in range(offset,offset+n,4):
        word,=get('I',pos)
        op=word&127
        f=(word>>12)&7
        assert op in (3,15,19,23,27,35,47,51,55,59,99,103,111,115),hex(word)
        if op in (51,59):
            assert word>>25==0 or (word>>25==32 and f in (0,5))
            assert op!=59 or f in (0,1,5)
        if op in (19,27) and f in (1,5):
            assert word>>26==0 or (word>>26==16 and f==5)
            assert op!=27 or not word&(1<<25)
        if op==115: assert word in (0x73,0x100073)  # ECALL / EBREAK
        if op==15: assert f==0
        if op==47:
            assert f==2 and word>>27 in (2,3)
            if word>>27==2:
                assert word>>20&31==0 and get('I',pos+8)[0]>>27==3
            count[word>>27]+=1
    assert count[2]==count[3]
    print('LP64 static shell',n//4,'instructions,',count[2],'LR.W / SC.W pairs')

if __name__=='__main__':
    check(Path('build/busybox').read_bytes())
