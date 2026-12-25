//! User programs the checks run: none is written for MIPS32 yet.

// CHECKS-ONLY: syscall/build_check.rs
/// Reads its own stack and exits.
pub const USER_STACK_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/build_check.rs
/// Stores to memory and exits.
pub const STORE: &[u8] = &[];
