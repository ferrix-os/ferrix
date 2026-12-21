#[cfg(target_arch = "aarch64")]
pub mod aarch64;
// The lift does not handle processor traps or bring up secondary CPUs.
pub(crate) mod panic_catalog {}
pub mod percpu;
#[cfg(target_arch = "riscv64")]
pub mod riscv64;
pub mod speculation;
#[cfg(target_arch = "x86_64")]
pub mod x86_64;
#[cfg(target_arch = "aarch64")]
pub use aarch64::*;
pub use percpu::this_cpu_add;
#[cfg(target_arch = "riscv64")]
pub use riscv64::*;
pub use speculation::HARDENED;
pub use speculation::switch_barriers;
#[cfg(target_arch = "x86_64")]
pub use x86_64::*;
// The vDSO is lift_reuse's file in the composition root's `arch::x86_64`.
#[cfg(target_arch = "x86_64")]
pub use crate::arch::x86_64::vdso::{vdso_can_read_counter, vdso_spec};
/// Which `struct stat` the stat calls fill in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatLayout {
    Legacy,
    Generic,
    Stat64,
}
pub const CAN_MOVE_INTERRUPTS: bool = cfg!(target_arch = "x86_64");
#[cfg(not(target_arch = "x86_64"))]
pub const fn thread_core(_hardware_id: u64) -> Option<(u64, u32)> {
    None
}
#[cfg(not(target_arch = "x86_64"))]
pub const fn cpuid(_leaf: u32, _subleaf: u32) -> Option<[u32; 4]> {
    None
}
#[cfg(not(target_arch = "x86_64"))]
pub const fn user_extended_state() -> u64 {
    0
}
pub const fn midr_of(_logical: usize) -> Option<u32> {
    None
}
pub const fn sigpage_code() -> Option<&'static [u8]> {
    None
}
pub const fn user_combining() -> bool {
    false
}
/// `index` if it is below `end`, with no speculation past the test (defence in depth
/// only: linuxd is outside the TSF).
pub fn nospec_index(index: usize, end: usize) -> Option<usize> {
    (index < end).then_some(index)
}

/// The kernel's local page invalidation, reached only after `mm::allow_write_in`,
/// which the lift refuses: nothing to do here (R5).
pub fn flush_tlb_page(_address: u64) {}
