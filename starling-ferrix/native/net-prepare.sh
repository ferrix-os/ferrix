#!/bin/bash
set -euo pipefail
umask 077
cd "$W"
mkdir -p netport
cp -r "$BASE"/pal/{src,hooks,prepare.py,build.rs,Cargo.toml.in,entry.rs} netport/
cd netport
sed "s|@FX@|$FX|g" Cargo.toml.in >Cargo.toml
sed -i 's/from_micros(unsafe { fx_clock(6) })/from_secs(unsafe { fx_clock(1) })/' prepare.py
RUSTC_BOOTSTRAP=1 rustc -Zunstable-options --print target-spec-json --target x86_64-unknown-none | python3 -c 'import json,sys; p=json.load(sys.stdin);del p["rustc-abi"];p["features"]="+sse,+sse2";p.pop("metadata",None);print(json.dumps(p))' > x86_64-ferrix-none.json
python3 prepare.py
p=rust/std/src
sed -i '/^    target_os = "none" => { mod ferrix_net;/d; /^cfg_select! {/a\    target_os = "none" => { mod ferrix_net; #[unstable(feature="ferrix_net",issue="none")] pub use ferrix_net::*; }' "$p/sys/net/connection/mod.rs"
if ! grep -q 'pub use crate::sys::net::ferrix' "$p/net/mod.rs"; then
   printf '\n#[cfg(target_os="none")]\n#[unstable(feature="ferrix_net",issue="none")]\npub use crate::sys::net::ferrix;\n' >> "$p/net/mod.rs"
fi
sed '/^pub mod ferrix {/,$ { /^\(    \)\?pub /i\#[unstable(feature="ferrix_net",issue="none")]
}' "$W/ferrix-net.rs" > "$p/sys/net/connection/ferrix_net.rs"
sed -i '/^#\[cfg_attr(target_os="none",unstable(feature="ferrix_net",issue="none"))\]/d;s|^pub use connection::\*;|#[cfg_attr(target_os="none",unstable(feature="ferrix_net",issue="none"))]\npub use connection::*;|' "$p/sys/net/mod.rs"
