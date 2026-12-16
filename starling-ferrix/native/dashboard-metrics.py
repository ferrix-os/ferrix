"""Adapt the lab web consumer and dashboard to the split status frame."""
from pathlib import Path
src=Path('tree/src/user/apps/ferrgate/deploy/bios/src')
dst=Path('relay')/src
def change(s,a,b):
    assert s.count(a)==1,a
    return s.replace(a,b)
p=dst/'main.rs'
s=p.read_text()
s=change(s,'Ok(m) if m.bytes == 34 * 8 || m.bytes == sample.len() => {','''Ok(m) if counters::accept_sample(m.handles,m.bytes,&sample) => {
                        sample[m.bytes..].fill(0);''')
p.write_text(s)
s=(src/'counters.rs').read_text()
s=change(s,'pub const SAMPLE_BYTES: usize = 45 * 8;', '''pub const SAMPLE_BYTES: usize = 53 * 8;
pub fn accept_sample(handles:usize,bytes:usize,data:&[u8;SAMPLE_BYTES])->bool{
    handles==0 && (bytes==272 || bytes==360 ||
        (bytes==SAMPLE_BYTES && &data[272..280]==b"FX-SVC01" &&
        data[280..].chunks_exact(48).all(|row| row[0]<=1 && row[1..8]==[0;7])))
}''')
s=change(s,'        if w[40] != 0 {','''        if &c.sample[272..280]==b"FX-SVC01" {
            for (name,row) in ["starling","counter","starling-blk"].into_iter().zip(w[35..].chunks_exact(6)){
                let _=write!(services,
                    r#","{name}":{{"running":{},"uptimeMs":{},"cpuNs":{},"rssKiB":{},"peakKiB":{},"restarts":{}}}"#,
                    row[0]==1,row[1],row[2],row[3].saturating_mul(4),row[4].saturating_mul(4),row[5]);
            }
        } else if w[40] != 0 {''')
(dst/'counters.rs').write_text(s)
s=Path('site/status.js').read_text()
s=change(s,"'lode','native-app'","'lode','starling','counter','starling-blk','native-app'")
s=change(s,'[name,(s.uptimeMs/1000)',"[s.running===false ? name+' (stopped)' : name,(s.uptimeMs/1000)")
s=change(s,"const mib = kib => (kib / 1024).toFixed(1) + ' MiB';",'''const units = ['B','KiB','MiB','GiB','TiB','PiB','EiB','ZiB','YiB'];
function bytes(n) {
  let index = 0;
  while (n >= 1024 && index < units.length - 1) {
    n /= 1024;
    index++;
  }
  const value = n.toLocaleString('en-US', {maximumFractionDigits: 1});
  return value + ' ' + units[index];
}
const fromKiB = kib => bytes(kib * 1024);''')
s=change(s,"const bytes = n => n < 1048576 ? (n / 1024).toFixed(1) + ' KiB' : mib(n / 1024);","")
s=change(s,"  const memory=n=>n<1024?num(n)+' B':n<1048576?(n/1024).toFixed(1)+' KiB':(n/1048576).toFixed(2)+' MiB';","  const memory=bytes;")
s=s.replace("num(s.rssKiB)+' KiB'","fromKiB(s.rssKiB)").replace("num(s.peakKiB)+' KiB'","fromKiB(s.peakKiB)").replace('mib(', 'fromKiB(')
assert 'fromKiB(s.rssKiB),fromKiB(s.peakKiB)' in s
Path('relay/site/status.js').write_text(s)
