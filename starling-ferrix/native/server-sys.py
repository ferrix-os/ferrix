#!/usr/bin/env python3
"""Native process defaults for the isolated single-application volume."""
from pathlib import Path
root=Path("rust/std/src/sys")
def patch(name,old,new):
    p=root/name/"unsupported.rs"
    s=p.read_text()
    if new in s:return
    assert old in s, name
    p.write_text(s.replace(old,new,1))
# No process launcher, child processes or shared process namespace. The
# only process in this volume's namespace is its initial process.
patch("process",'panic!("no pids on this platform")','1u32 // appliance-local PID')
patch("paths",'fn getcwd() -> io::Result<PathBuf> {\n    unsupported()', 'fn getcwd() -> io::Result<PathBuf> {\n    Ok(PathBuf::from("/"))')
patch("paths",'panic!("no filesystem on this platform")','PathBuf::from("/tmp")')
patch("paths",'fn home_dir() -> Option<PathBuf> {\n    None','fn home_dir() -> Option<PathBuf> {\n    crate::env::var_os("HOME").map(PathBuf::from)')
patch("stdio","impl io::Write for Stdout {", """unsafe extern "C" {fn fx_console(p:*const u8,n:usize);}
impl io::Write for Stdout {""")
patch("stdio","        Ok(buf.len())","        unsafe {fx_console(buf.as_ptr(),buf.len())};\n        Ok(buf.len())")
patch("stdio","        let total_len = bufs.iter().map(|b| b.len()).sum();","        for b in bufs {self.write_all(b)?;}\n        let total_len = bufs.iter().map(|b| b.len()).sum();")
patch("stdio","fn write_all(&mut self, _buf: &[u8]) -> io::Result<()> {\n        Ok(())","fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {\n        self.write(buf).map(|_|())")
patch("stdio","fn write_all_vectored(&mut self, _bufs: &mut [IoSlice<'_>]) -> io::Result<()> {\n        Ok(())","fn write_all_vectored(&mut self, bufs: &mut [IoSlice<'_>]) -> io::Result<()> {\n        self.write_vectored(bufs).map(|_|())")
# SQLx reserves a native worker per live SQLite connection. Keep TLS
# indexing, stack ownership and the lab task quota in agreement.
for p,name in [(root/"thread_local/key/ferrix.rs","THREADS"),(Path("src/lib.rs"),"MAX")]:
    s=p.read_text()
    old=f"const {name}: usize = 32;"
    new=f"const {name}: usize = 96;"
    assert old in s or new in s
    p.write_text(s.replace(old,new))

# Volume names have a single root, without a Windows drive prefix.
p=root/"path/unix.rs"
s=p.read_text()
needle='if cfg!(any(unix, target_os = "hermit"'
if needle in s:
    p.write_text(s.replace(needle,'if cfg!(any(unix, target_os = "none", target_os = "hermit"'))
assert 'target_os = "none"' in p.read_text()
