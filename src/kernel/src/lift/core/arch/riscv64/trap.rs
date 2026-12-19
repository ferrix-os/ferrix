//! A program's registers in a form the load's signal frames know: the kernel's frame,
//! so that the signal frames are the same source.

/// The register state at the point a trap was taken, as K1's context holds it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TrapFrame {
    /// `x0` to `x31`, by number: `x[0]` is never read, `x[2]` is `sp`, `x[4]` `tp`.
    pub x: [u64; 32],
    /// Where the program resumes.
    pub sepc: u64,
    /// Unused by the shim's frames: K1 enters user mode as it does.
    pub sstatus: u64,
    /// Unused by the shim's frames: K1's exit carries the cause.
    pub scause: u64,
    /// As `scause`.
    pub stval: u64,
}
