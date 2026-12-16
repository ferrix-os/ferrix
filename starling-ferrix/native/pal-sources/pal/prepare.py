from pathlib import Path
import shutil,subprocess,os
root=Path(subprocess.check_output(['rustc','--print','sysroot'],text=True).strip())/'lib/rustlib/src/rust/library'
lib=Path("rust")
if not lib.exists():shutil.copytree(root,lib)
s=lib/'std/src/sys'
def edit(path,src,rep):
 p=s/path
 t=p.read_text()
 if rep in t:return
 assert src in t,path
 p.write_text(t.replace(src,rep,1))
def module(name,extra):
 edit(name+'/mod.rs','cfg_select! {','cfg_select! {\n    target_os = "none" => { mod ferrix; '+extra+' }')
 shutil.copyfile(Path("hooks")/(name.split('/')[-1]+'.rs'),s/name/'ferrix.rs')
module('alloc','use ferrix as imp;')
module('random','pub use ferrix::fill_bytes;')
module('thread','pub use ferrix::*;')
module('sync/futex','pub use ferrix::*;')
edit('io/error/mod.rs','target_os = "vexos",','target_os = "none", target_os = "vexos",')
for name in ['mutex','condvar','once','rwlock','thread_parking']:
 edit('sync/'+name+'/mod.rs','target_os = "linux",','target_os = "none", target_os = "linux",')
edit('thread_local/mod.rs','pub(crate) mod key {\n    cfg_select! {','''pub(crate) mod key {
    cfg_select! {
        target_os = "none" => {
            mod racy;
            mod ferrix;
            pub(super) use racy::LazyKey;
            pub(super) use ferrix::{Key,get,set};
            use ferrix::{create,destroy};
            pub(crate) use ferrix::cleanup;
        }''')
shutil.copyfile('hooks/key.rs',s/'thread_local/key/ferrix.rs')
t=(root/'std/src/sys/time/unsupported.rs').read_text().replace('panic!("time not implemented on this platform")','Instant(Duration::from_nanos(unsafe { fx_clock(0) }))',1).replace('panic!("time not implemented on this platform")','SystemTime(Duration::from_micros(unsafe { fx_clock(6) }))')
Path('hooks/time.rs').write_text('unsafe extern "C" {fn fx_clock(id:usize)->u64;}\n'+t)
module('time','use ferrix as imp;')

edit('../..//build.rs','if target_os == "linux"','if target_os == "none" || target_os == "linux"')
for name in ['args','env']:
 edit(name+'/mod.rs','#[cfg(any(', '#[cfg(any(\n    target_os = "none",')
 module(name,'pub use ferrix::*;')
