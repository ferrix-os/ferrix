"""Build the experimental RV64 kernel and the corresponding immutable boot record."""
from pathlib import Path
import os, subprocess as sp, re, struct

here=Path(__file__).resolve().parent
os.chdir(here)
out=Path('build')
out.mkdir(exist_ok=True)
src=here.parents[2]
import tomllib
data=src.parent/'tools/common/data'
profile=tomllib.loads((data/'profiles/max.toml').read_text(encoding="utf8"))
flags=tomllib.loads((data/'build-flags.toml').read_text(encoding="utf8"))['flags']
with (out/'max-gap.txt').open('w') as report:
    print('Experimental RV64, level none. Requested max needs',profile['buildable_from'],file=report)
    for k,v in profile['flags'].items():
        rule=flags[k]['values'][v]
        print(k,v,rule['built'],rule.get('requires',[]),file=report)
    print('RV64 link settings:',profile['build']['link'].get('riscv64'),file=report)
assert profile['flags']['checks']=='on' and profile['flags']['runtime_settings']=='fixed'
assert profile['flags']['smt']=='off' and profile['flags']['runtime_trades']=='none'
assert profile['image']['settings_writer']==profile['image']['driver_updates']=='absent'
main=(src/'kernel/src/main.rs').read_text(encoding='utf8')
with (out/'checks.rs').open('w',encoding='utf8') as f:
    for name in ['self_check','check_early_mapper']:
        start=main.index('fn '+name+'(')
        f.write(main[start:main.index('\n}',start)+2]+'\n')

def run(*cmd):
    sp.run(cmd,check=True)
host=sp.check_output(['rustc','-vV'],text=True).split('host: ')[1].splitlines()[0]
tools=Path(sp.check_output(['rustc','--print','sysroot'],text=True).strip())/'lib/rustlib'/host/'bin'
# Compile the original scheduler source. Only its allocation helper is
# isolated from the optional failure-injection policy (requires atomic RMW).
for name in ['sched','fallible']:
    root=out/name
    root.mkdir(exist_ok=True)
    lib='../../../../../lib/kernel/sched/src/lib.rs' if name=='sched' else 'lib.rs'
    manifest=f'[package]\nname="ferrix-{name}"\nversion="0.1.0"\nedition="2024"\n[lib]\npath="{lib}"\n'
    if name=='sched':
        manifest+='[dependencies]\nferrix-fallible={path="../fallible"}\n'
    (root/'Cargo.toml').write_text(manifest)
fallible=(src/'lib/kernel/fallible/src/lib.rs').read_text(encoding="utf8")
start=fallible.index('pub fn try_box<T>')
body=fallible[start:fallible.index('\n}',start)+2]
assert body.count('check()?;')==1
(out/'fallible/lib.rs').write_text('#![no_std]\nextern crate alloc;\nuse alloc::boxed::Box;\nuse core::{alloc::Layout,ptr::NonNull};\npub struct AllocError;\n'+body.replace('check()?;', ''),encoding="utf8")
(out/'Cargo.toml').write_text('''[workspace]
[package]
name="ferrix-rv64-tang"
version="0.1.0"
edition="2024"
[[bin]]
name="kernel"
path="../../../../kernel/experimental/riscv64/main.rs"
[dependencies]
sha2={version="=0.10.9",default-features=false,features=["force-soft"]}
ferrix-bootinfo={path="../../../../lib/proto/bootinfo"}
ferrix-sched={path="sched"}
ferrix-cpio={path="../../../../lib/fs/common/cpio"}
ferrix-elf={path="../../../../lib/platform/elf"}
ferrix-ustack={path="../../../../lib/kernel/ustack"}
ferrix-frame={path="../../../../lib/kernel/frame"}
ferrix-heap={path="../../../../lib/kernel/heap"}
[lints.rust]
unexpected_cfgs={level="warn", check-cfg=['cfg(ferrix_linux_abi, values("on"))']}
[profile.release]
opt-level="z"
lto=true
panic="abort"
overflow-checks=true
codegen-units=1
''')

import hashlib, audit, zlib
shell=(src.parent/'tools/common/xtask/src/shell.rs').read_text(encoding="utf8")
(out/'script.txt').write_bytes(shell.split('SCRIPT: &str = r#"',1)[1].split('"#;',1)[0].encode())
expected=re.findall('"([^"]+)"',shell.split('EXPECTED: &[&str] = &[',1)[1].split('];',1)[0])
assert len(expected)==7 and "STATUS: i32 = 7;" in shell
(out/'expected.txt').write_bytes(('\n'.join(expected)+'\n').encode())
bb=(out/'busybox').read_bytes()
audit.check(bb)
vfs=(src.parent/'tools/common/xtask/src/vfs.rs').read_text(encoding="utf8")
(out/'tmp.txt').write_bytes(vfs.split('TMPFS_SCRIPT: &str = r#"',1)[1].split('"#;',1)[0].encode())
lines=re.findall('"([^"]+)"',vfs.split('status: 8,',1)[1].split('])',1)[0])
assert len(lines)==14
(out/'tmp-expected.txt').write_bytes(('\n'.join(lines)+'\n').encode())
archive=bytearray()
for ino,(name,mode,contents) in enumerate([
    ('bin',0o40755,b''),('etc',0o40755,b''),('tmp',0o41777,b''),
    ('proc',0o40555,b''),('dev',0o40555,b''),
    ('etc/issue',0o100444,b'Ferrix RV64\n'),('bin/busybox',0o100755,bb),('TRAILER!!!',0,b'')],1):
    fields=(ino,mode,0,0,1,0,len(contents),0,0,0,0,len(name)+1,0)
    archive+=('070701'+''.join(f'{x:08x}' for x in fields)+name+'\0').encode()
    archive+=bytes(-len(archive)%4)
    archive+=contents
    archive+=bytes(-len(archive)%4)
assert len(archive)<=262144
digest=hashlib.sha256(archive)
(out/'INITRD.IMG').write_bytes(archive)
(out/'initrd.len').write_text(str(len(archive))+'u64')
base=struct.unpack_from('<Q',bb,64+112+16)[0]
heap=(base+struct.unpack_from('<Q',bb,64+112+40)[0]+4095)&~4095
assert base%4096==0 and base<heap<0xdf000
(out/'params.rs').write_text(f'const N:usize={len(archive)}; const HASH:[u8;32]={list(digest.digest())}; const DATA:u64={base}; const HEAP:u64={heap};')
(out/'layout.vh').write_text(f"localparam [7:0] SHELL_RX=8'h{base>>12:02x};\n")
(out/'maps').write_bytes((f'10000-{base:x} r-xp 00000000 00:01 7 /bin/busybox\n'
 f'{base:x}-df000 rw-p {base-65536:08x} 00:00 0\ne0000-100000 rw-p 00000000 00:00 0 [stack]\n').encode())
target='riscv64im-unknown-none-elf'
env=dict(os.environ,BOARD_DIR=str(here),BOARD_BUILD=str(out.resolve()),RUSTC_BOOTSTRAP='1',CARGO_TARGET_DIR=str(out.resolve()/'target'),
         CARGO_ENCODED_RUSTFLAGS='\x1f'.join(['-Ctarget-feature=-m,-zmmul','-Clink-arg=-T'+str(src/'kernel/linker/tang-nano-20k.ld'),'-Clink-arg=--no-relax']))
sp.run(['cargo','build','--manifest-path','build/Cargo.toml','--release','--offline','--target',target,'-Zbuild-std=core,alloc'],env=env,check=True)
elf=out/'target'/target/'release/kernel'
for name,sections in [('kernel',['.text','.rodata']),('info',['.handoff','.regions'])]:
    run(tools/'llvm-objcopy','-O','binary',*['--only-section='+s for s in sections],elf,out/(name+'.bin'))
asm=sp.check_output([tools/'llvm-objdump','-d',elf],text=True)
(out/'kernel.asm').write_text(asm)
image=(out/'kernel.bin').read_bytes()
info=(out/'info.bin').read_bytes()
assert struct.unpack_from('<I',info,12)[0]==3
assert len(info)<=4096 and 0<len(image)<=131072
print('Image',len(image),'boot record',len(info))
for line in asm.splitlines():
    m=re.match(r'\s*[0-9a-f]+:\s+([0-9a-f]+)\s+',line)
    if m:
        word=int(m[1],16)
        # LLVM uses UNIMP for an unreachable builtins path. The core
        # raises an illegal instruction fault for this illegal instruction.
        if word==0xc0001073 and 'unimp' in line:
            continue
        op=word&127
        if len(m[1])!=8 or op not in (3,15,19,23,27,35,51,55,59,99,103,111,115) or (op in (51,59) and word>>25 not in (0,32)):
            raise ValueError('unsupported instruction: '+line)
padded=image.ljust(131072,b'\0')
(out/'FERRIXS8.BIN').write_bytes(padded)
payload=archive.ljust(262144,b'\0')+padded
(out/'boot.packet').write_bytes(struct.pack('<II',len(payload),zlib.crc32(payload))+payload)
(out/'boot.packet.sha256').write_text(hashlib.sha256((out/'boot.packet').read_bytes()).hexdigest())
# Explicit bit decodes keep bit 31 of the two high-half pointers intact
# on GW2AR-18C with Education 1.9.10.03. Generate from the ABI bytes.
with (out/'info.vh').open('w') as f:
    for bit in range(64):
        hits=[f"(addr[12:3]==10'd{i})" for i,(v,) in enumerate(struct.iter_unpack('<Q',info)) if v&(1<<bit)]
        expr=' || '.join(hits) or "1'b0"
        print(f"info[{bit}] <= {expr};",file=f)
