//! The supervisor-mode registers this architecture's code reads and writes,
//! one function each, so that every `asm!` the port has is here or in an
//! entry sequence.

use core::arch::asm;

/// `sstatus.SIE`: supervisor interrupts enabled.
pub(crate) const SSTATUS_SIE: u64 = 1 << 1;
/// `sstatus.SPIE`: the interrupt enable `sret` restores.
pub(crate) const SSTATUS_SPIE: u64 = 1 << 5;
/// `sstatus.SPP`: the trap came from supervisor mode.
pub(crate) const SSTATUS_SPP: u64 = 1 << 8;
/// `sstatus.SUM`: supervisor mode may read and write user pages.
pub(crate) const SSTATUS_SUM: u64 = 1 << 18;
/// `sie.SSIE`, `sie.STIE`, `sie.SEIE`: software, timer and external.
pub(crate) const SIE_SOFTWARE: u64 = 1 << 1;
/// The timer's enable.
pub(crate) const SIE_TIMER: u64 = 1 << 5;
/// The external interrupt controller's enable.
pub(crate) const SIE_EXTERNAL: u64 = 1 << 9;

/// `sstatus`.
pub(crate) fn read_sstatus() -> u64 {
    let value: u64;
    // SAFETY: (SYSREG) reading `sstatus` has no side effects.
    unsafe { asm!("csrr {}, sstatus", out(reg) value, options(nomem, nostack, preserves_flags)) };
    value
}

/// Mask supervisor interrupts on this hart.
pub(crate) fn disable_interrupts() {
    // SAFETY: (SYSREG) clearing `SIE` only defers interrupts.
    unsafe { asm!("csrc sstatus, {}", in(reg) SSTATUS_SIE, options(nostack, preserves_flags)) };
}

/// Unmask supervisor interrupts on this hart.
pub(crate) fn enable_interrupts() {
    // SAFETY: (SYSREG) setting `SIE` lets a pending interrupt be taken, which
    // `stvec`'s handler, installed by `init_traps`, is ready for.
    unsafe { asm!("csrs sstatus, {}", in(reg) SSTATUS_SIE, options(nostack, preserves_flags)) };
}

/// Put `SIE` back as `saved` had it, and nothing else.
///
/// # Safety
///
/// (SYSREG) `saved` is an `sstatus` this hart read.
pub(crate) unsafe fn restore_interrupt_mask(saved: u64) {
    if saved & SSTATUS_SIE != 0 {
        enable_interrupts();
    }
}

/// Enable the interrupt sources `bits` names in `sie`.
pub(crate) fn enable_sources(bits: u64) {
    // SAFETY: (SYSREG) `sie` only selects which pending sources trap.
    unsafe { asm!("csrs sie, {}", in(reg) bits, options(nostack, preserves_flags)) };
}

/// Clear the pending supervisor software interrupt in `sip`.
pub(crate) fn clear_software_pending() {
    // SAFETY: (SYSREG) `sip.SSIP` is supervisor-writable and only says an
    // IPI is waiting.
    unsafe { asm!("csrc sip, {}", in(reg) SIE_SOFTWARE, options(nostack, preserves_flags)) };
}

/// Wait for an interrupt.
pub(crate) fn wfi() {
    // SAFETY: (SYSREG) `wfi` stalls until an interrupt is pending, or not at
    // all; it changes no state.
    unsafe { asm!("wfi", options(nomem, nostack, preserves_flags)) };
}

/// Drop every translation this hart holds.
pub(crate) fn flush_tlb() {
    // SAFETY: (SYSREG) `sfence.vma` only discards cached translations.
    unsafe { asm!("sfence.vma", options(nostack, preserves_flags)) };
}

/// Drop this hart's translations of the page at `address`.
pub(crate) fn flush_tlb_page(address: u64) {
    // SAFETY: (SYSREG) as in `flush_tlb`.
    unsafe { asm!("sfence.vma {}, zero", in(reg) address, options(nostack, preserves_flags)) };
}

/// The `time` CSR: the platform timer every hart reads.
pub(crate) fn read_time() -> u64 {
    let now: u64;
    // SAFETY: (SYSREG) `rdtime` reads the platform timer; no side effects.
    unsafe { asm!("rdtime {}", out(reg) now, options(nomem, nostack, preserves_flags)) };
    now
}

/// `satp`.
pub(crate) fn read_satp() -> u64 {
    let value: u64;
    // SAFETY: (SYSREG) reading `satp` has no side effects.
    unsafe { asm!("csrr {}, satp", out(reg) value, options(nomem, nostack, preserves_flags)) };
    value
}

/// Install `value` in `satp` and drop the translations made under the old one.
///
/// # Safety
///
/// (SYSREG) the tree `value` names maps the code running now, its stack and
/// everything it touches next.
pub(crate) unsafe fn write_satp(value: u64) {
    // SAFETY: (SYSREG) the caller's contract.
    unsafe {
        asm!("csrw satp, {}", "sfence.vma", in(reg) value, options(nostack, preserves_flags));
    }
}

/// `tp`, which holds this hart's per-CPU record while it runs the kernel.
pub(crate) fn read_tp() -> u64 {
    let value: u64;
    // SAFETY: (SYSREG) reading a register.
    unsafe { asm!("mv {}, tp", out(reg) value, options(nomem, nostack, preserves_flags)) };
    value
}

/// Set `tp`.
///
/// # Safety
///
/// (SHARED) nothing on this hart reads `tp` as another record's address.
pub(crate) unsafe fn write_tp(value: u64) {
    // SAFETY: (SHARED) the caller's contract.
    unsafe { asm!("mv tp, {}", in(reg) value, options(nomem, nostack, preserves_flags)) };
}

/// The frame pointer, `s0`.
pub(crate) fn frame_pointer() -> u64 {
    let value: u64;
    // SAFETY: (SYSREG) reading a register.
    unsafe { asm!("mv {}, s0", out(reg) value, options(nomem, nostack, preserves_flags)) };
    value
}

/// Order this hart's earlier memory accesses before its later ones, as a
/// device sees them.
pub(crate) fn fence() {
    // SAFETY: (SYSREG) a fence only orders.
    unsafe { asm!("fence iorw, iorw", options(nostack, preserves_flags)) };
}

/// Make this hart's instruction fetches see its earlier stores.
pub(crate) fn fence_i() {
    // SAFETY: (SYSREG) `fence.i` only orders fetches after stores.
    unsafe { asm!("fence.i", options(nostack, preserves_flags)) };
}

/// Supervisor mode may touch user pages (`sstatus.SUM`).
pub(crate) fn permit_user_access() {
    // SAFETY: (SYSREG) `SUM` widens only what supervisor loads and stores
    // reach, for a copy the caller bounds.
    unsafe { asm!("csrs sstatus, {}", in(reg) SSTATUS_SUM, options(nostack, preserves_flags)) };
}

/// Supervisor mode may not touch user pages.
pub(crate) fn forbid_user_access() {
    // SAFETY: (SYSREG) narrows what supervisor accesses reach.
    unsafe { asm!("csrc sstatus, {}", in(reg) SSTATUS_SUM, options(nostack, preserves_flags)) };
}
