# Linked kernel services

Linked policy crates live here, one directory per service with `Cargo.toml`
and `lib.rs` side by side. They depend on [interfaces](../interfaces/)
and receive privileged operations through generic parameters. Their code
counts toward the ring 0 verification scope while linked into the kernel.
