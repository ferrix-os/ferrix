"""Freestanding platform adapters, applied to private Cargo copies only."""
from pathlib import Path
import shutil, os
root=Path(os.environ['W'])
reg=next((Path.home()/'.cargo/registry/src').glob('*/wasmtime-48.0.8')).parent
def vendor(name,v):
    d=Path(name)
    shutil.copytree(reg/f'{name}-{v}',d,dirs_exist_ok=True)
    return d

def patch(p,old,new):
    s=p.read_text()
    assert old in s,(p,old)
    p.write_text(s.replace(old,new,1))

d=vendor('filetime','0.2.29')
patch(d/'src/lib.rs','if #[cfg(target_os = "redox")] {','''if #[cfg(target_os="none")] {
        #[path="ferrix.rs"]
        mod imp;
    } else if #[cfg(target_os = "redox")] {''')
(d/'src/ferrix.rs').write_text("""
use crate::FileTime;
use std::{fs,io,path::Path};
pub fn open(p:&Path)->io::Result<fs::File>{
    fs::OpenOptions::new().write(true).open(p)
}
pub fn from_last_modification_time(m:&fs::Metadata)->FileTime{
    m.modified().map(FileTime::from_system_time).unwrap_or_else(|_|FileTime::zero())
}
pub fn from_last_access_time(m:&fs::Metadata)->FileTime{
    m.accessed().map(FileTime::from_system_time).unwrap_or_else(|_|FileTime::zero())
}
pub fn from_creation_time(m:&fs::Metadata)->Option<FileTime>{
    m.created().ok().map(FileTime::from_system_time)
}
pub fn set_symlink_file_times(_: &Path,_: FileTime,_: FileTime)->io::Result<()>{
    Err(io::ErrorKind::Unsupported.into())
}
""")
d=vendor('wasmtime','48.0.8')
patch(d/'build.rs','let has_host_compiler_backend = match','let has_host_compiler_backend = !cfg_is("target_os", "none") && match')
patch(d/'src/runtime/vm.rs','#[cfg(feature = "std")]\npub use crate::runtime::vm::sys::mmap::open_file_for_mmap;', '''#[cfg(all(feature="std",has_virtual_memory))]
pub use crate::runtime::vm::sys::mmap::open_file_for_mmap;
#[cfg(all(feature="std",not(has_virtual_memory)))]
pub fn open_file_for_mmap(path: &std::path::Path) -> crate::Result<std::fs::File> {
    Ok(std::fs::File::open(path)?)
}''')
patch(d/'src/runtime/vm/mmap_vec.rs','''    #[cfg(feature = "std")]
    pub fn from_file(file: File) -> Result<MmapVec> {''','''    #[cfg(all(feature="std",not(has_virtual_memory)))]
    pub fn from_file(mut file: File) -> Result<MmapVec> {
        use std::io::Read;
        let mut bytes=Vec::new();
        file.read_to_end(&mut bytes)?;
        Self::from_slice(&bytes)
    }
    #[cfg(all(feature="std",has_virtual_memory))]
    pub fn from_file(file: File) -> Result<MmapVec> {''')
d=vendor('libloading','0.7.4')
shutil.copyfile(root/'ferrix-library.rs',d/'src/ferrix.rs')
with (d/'src/lib.rs').open('a') as f:f.write('''
#[cfg(target_os="none")]
mod ferrix;
#[cfg(target_os="none")]
pub use self::ferrix::{Library,Symbol,register_ferrix_library};
''')

d=vendor('tar','0.4.46')
for name in ['entry.rs','header.rs']:
    p=d/'src'/name
    s=p.read_text().replace('target_arch = "wasm32"', 'any(target_arch = "wasm32",target_os = "none")')
    if name=='header.rs':
        s=s.replace('        unimplemented!();','''        self.set_uid(0);
        self.set_gid(0);
        self.set_mode(if meta.is_dir(){0o755}else{0o644});
        self.set_mtime(match mode{
            HeaderMode::Deterministic=>1153704088,
            HeaderMode::Complete=>meta.modified().ok().and_then(|d|d.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0,|d|d.as_secs()),
        });
        self.set_entry_type(if meta.is_dir(){EntryType::dir()}else if meta.is_symlink(){EntryType::symlink()}else{EntryType::file()});''')
    p.write_text(s)
d=vendor('wasmtime-wasi','48.0.8')
p=d/'Cargo.toml'
s=p.read_text()
s=s[:s.index('[dependencies.public-cap-primitives]')]+s[s.index('[dependencies.rand]'):]
p.write_text(s.replace('default = [\n    "p1",\n    "p2",\n]', 'default = ["p2"]'))
shutil.copyfile(root/'wasi-pal.rs',d/'src/lib.rs')
shutil.copyfile(root/'wasi-sandbox.rs',d/'src/sandbox.rs')
