#!/usr/bin/env python3
"""Check the read-only Starling inputs and separate Ferrix entry point."""
import hashlib
import tempfile
import shutil
from pathlib import Path
import subprocess as sp
import sys
import tomllib

revision="b5921315cd9074191176eb50579fd368534adcb1"
repo,source,pal=(Path(x).resolve() for x in sys.argv[1:4])
def git(*args):
    return sp.check_output(["git","-C",str(repo),*args])
expected={}
for line in git("ls-tree","-rz",revision,"--","Cargo.lock","Cargo.toml","crates").split(b"\0"):
    if not line: continue
    info,name=line.split(b"\t",1)
    mode,kind,oid=info.split()
    if kind!=b"blob" or mode==b"120000": raise SystemExit(f"unexpected entry {name!r}")
    expected[name.decode()]=oid.decode()
actual={}
for p in [source/"Cargo.toml",source/"Cargo.lock",*(source/"crates").rglob("*")]:
    if p.is_symlink(): raise SystemExit(f"unexpected link {p}")
    if not p.is_file(): continue
    data=p.read_bytes()
    actual[p.relative_to(source).as_posix()]=hashlib.sha1(b"blob "+str(len(data)).encode()+b"\0"+data).hexdigest()
bad=sorted(p for p in set(expected)|set(actual) if expected.get(p)!=actual.get(p))
if bad: raise SystemExit(f"{len(bad)} differing files: {bad[:12]}")
print(f"PASS {len(actual)} files identical to {revision} (Cargo.toml, Cargo.lock, crates/)")
staged=pal.parent/"native-upstream"
if staged.is_symlink(): raise SystemExit("linked staging tree")
staged.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=pal) as d:
    fresh=Path(d)/"input"
    shutil.copytree(source,fresh)
    (fresh/"starling.example.toml").write_bytes(git("show",revision+":starling.example.toml"))
    patch=Path(__file__).resolve().with_name("starling-port.patch")
    sp.run(["git","apply","--no-index","--whitespace=error",str(patch)],cwd=fresh,check=True)
    changed=[name for name in actual if (fresh/name).read_bytes()!=(source/name).read_bytes()]
    if sorted(changed)!=["crates/plugin-host/plugins/live-doc/src/config.rs","crates/runtime/src/transport/mod.rs"]: raise SystemExit(f"unexpected changes {changed}")
    for p in fresh.rglob("*"):
        dest=staged/p.relative_to(fresh)
        if p.is_dir():dest.mkdir(parents=True,exist_ok=True)
        elif not dest.exists() or dest.read_bytes()!=p.read_bytes():shutil.copyfile(p,dest)
    if {p.relative_to(staged) for p in staged.rglob("*") if p.is_file()}!={p.relative_to(fresh) for p in fresh.rglob("*") if p.is_file()}:raise SystemExit("extra staged files")
    print("Generated platform delta:",*changed)
manifest=tomllib.loads((pal/"full/Cargo.toml").read_text())
if Path(manifest["dependencies"]["starling"]["path"]).resolve()!=staged/"crates/starling": raise SystemExit("wrong Starling dependency")
if any(name.startswith("starling") for entries in manifest.get("patch",{}).values() for name in entries): raise SystemExit("patched Starling dependency")
main=(source/"crates/starling/src/main.rs").read_bytes()
if (pal/"full/main.rs").read_bytes()!=b"#![no_main]\n"+(b"#![feature(ferrix_net)]\n" if len(sys.argv)==5 else b"")+main+(Path(sys.argv[4]) if len(sys.argv)==5 else pal/"entry.rs").read_bytes():
    raise SystemExit("unexpected generated main")
print("PASS original main.rs body, Ferrix entry wrapper in separate build directory")
