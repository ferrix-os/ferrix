//! Machine-mode RV64 bindings for the experimental two-hart port.
core::arch::global_asm!(include_str!("traps.S"), options(raw));
core::arch::global_asm!(include_str!("smp.S"), options(raw));
core::arch::global_asm!(include_str!("memory.S"), options(raw));
core::arch::global_asm!(include_str!("switch.S"), options(raw));

pub(crate) fn root(bits: u64) {
    // SAFETY: only hart zero configures the fixed user mappings.
    unsafe {
        core::arch::asm!(".option push",".option arch,+zicsr","csrw 0x7c6, {0}",".option pop",in(reg)bits)
    }
}
pub(crate) fn mtval() -> u64 {
    let v;
    // SAFETY: M-mode, interrupts masked since the last trap.
    unsafe {
        core::arch::asm!(".option push",".option arch,+zicsr","csrr {0}, mtval",".option pop",out(reg)v)
    }
    v
}
