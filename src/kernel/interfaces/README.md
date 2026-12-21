# Kernel service interfaces

This crate defines the traits shared by the
kernel and [service crates](../services/). Keep the contracts independent
of kernel internals so a caller can use either a linked implementation or
a future IPC adapter.
