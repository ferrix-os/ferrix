#!/usr/bin/env python3
"""Scope each shipped plugin's two public ABI names at final static link."""
from pathlib import Path
import tempfile, subprocess as sp,sys,os
rust=Path(sp.check_output(['rustc','--print','sysroot'],text=True).strip())
lld=rust/'lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld'
args=sys.argv[1:]
with tempfile.TemporaryDirectory(dir=os.environ['TMPDIR']) as d:
    for label in ('friends','live_doc'):
        archives=[i for i,p in enumerate(args) if Path(p).name=='libmumble_'+label+'.rlib']
        if len(archives)!=1:raise SystemExit(f'Expected exactly one {label} plugin archive, found {len(archives)}')
        idx=archives[0]
        dest=Path(d)/Path(args[idx]).name
        sp.run(['objcopy','--redefine-sym','__mumble_plugin_abi_version=fx_'+label+'_version',
            '--redefine-sym','_1as_0lib_1header_0root_bmodule_bloader=fx_'+label+'_header',args[idx],dest],check=True)
        args[idx]=str(dest)
    sys.exit(sp.call([lld,*args]))
