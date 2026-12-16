"""Specialize only the private split-service KVM study kernel."""
import os
from pathlib import Path
w=Path(os.environ['W'])
d=Path(os.environ['FX'])/'src/kernel/src/discovery'
assert d.resolve()==w/'cache-study/fx/src/kernel/src/discovery'
original=w/'server-volume/fx/src/kernel/src/discovery/first_image.rs'
(d/'first_image.rs').write_text(original.read_text()+'\n'+Path('sealed-image.rs').read_text())
p=d/'appliance.rs'
s=p.read_text()
def replace(start,stop,new):
    global s
    a=s.index(start)
    b=s.index(stop,a)
    s=s[:a]+new+s[b:]
replace('    let at = mm::with_initrd','    let bare =','''    let at = if name==b"native-app" {
        CACHE.get().ok_or("missing image")?.image.load(&space)?
    } else {
        boot_file(name,|data|super::first_image::load(&space,data))
            .ok_or("missing native ELF")?.map_err(|_|"invalid native ELF")?
    };
''')
replace('fn split_mode()', 'impl NativeApp', 'fn split_mode()->bool { CACHE.get().is_some() }\n')
for name in ['starling-block-v1','starling-runtime','starling-store','native-app']:
    a=s.index('mm::with_initrd',s.index('fn volume_mode'))
    b=s.index('.unwrap_or(false)',a)+len('.unwrap_or(false)')
    assert name in s[a:b]
    s=s[:a]+('CACHE.get().is_some()' if name=='native-app' else f'boot_file(b"{name}", |_|()).is_some()')+s[b:]
replace('mm::with_initrd(|archive| {','            if data.len()', 'boot_file(b"lode-id", |data| {\n')
s=s.replace('mib * 1024 * 1024)', 'mib * 1024 * 1024 - CACHE.get().ok_or("image budget")?.image.charge)')
replace('    nic.bind_domain','    let _ = mm::keep_initrd','')
s=s.replace('    if !crate::random::ready_for_signing()', '''    prepare_cache().inspect_err(|e|crate::println!("  IMG-CACHE refused {e}"))?;
    nic.bind_domain(super::devmgr::unisolated_allowed()).map_err(|_|"DMA domain")?;
    if !crate::random::ready_for_signing()''')
s=s.replace('mm::with_initrd(|a|ferrix_cpio::file_named(a,b"test-fault").and_then(|b|b.first().copied())).flatten()', 'boot_file(b"test-fault", |b|b.first().copied()).flatten()')
assert 'mm::with_initrd' not in s and s.count('prepare_cache()')==1
p.write_text(s+'\n'+Path('image-catalog.rs').read_text())
