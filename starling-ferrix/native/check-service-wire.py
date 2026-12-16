"""Compile and exercise the release decoder, including rejected lengths/handles."""
import subprocess,tempfile
from pathlib import Path
src=Path('relay/tree/src/user/apps/ferrgate/deploy/bios/src')
s=(src/'counters.rs').read_text()
assert 'sample[m.bytes..].fill(0);' in (src/'main.rs').read_text()
test=s[s.index('pub const SAMPLE_BYTES:'):s.index('pub struct Counters')]+'''
fn main(){
    let mut packet=[0u8;SAMPLE_BYTES];
    assert!(!accept_sample(0,424,&packet));
    packet[272..280].copy_from_slice(b"FX-SVC01");
    for n in 0..=425 {
        assert_eq!(accept_sample(0,n,&packet),matches!(n,272|360|424));
        for h in 1..=2 {assert!(!accept_sample(h,n,&packet));}
    }
    for i in [280,328,376] {
        packet[i]=1;
        assert!(accept_sample(0,424,&packet));
        packet[i]=2;
        assert!(!accept_sample(0,424,&packet));
        packet[i]=0;
    }
    println!("PASS sample sizes, no handles, tag and three presence flags");
}
'''
with tempfile.TemporaryDirectory(dir='.') as tmp:
    path=Path(tmp)/'wire.rs'
    path.write_text(test)
    subprocess.run(['rustc','--edition=2024',str(path),'-o',str(path.with_suffix(''))],check=True)
    subprocess.run([str(path.with_suffix(''))],check=True)
