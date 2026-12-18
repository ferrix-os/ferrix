//! The RISC-V end of the loader: RV64GC in supervisor mode, under an SBI
//! implementation (OpenSBI on QEMU's `virt`) and UEFI firmware above it.
//!
//! UEFI on RISC-V runs with translation off (`satp` is Bare), so the switch is
//! one `satp` write: from physical addresses to the Sv48 tree the loader
//! built, which holds the kernel's half and, as on x86-64, an identity map of
//! the loader's own code in its lower half, through which the instruction after
//! the write is fetched. One tree, so the kernel unmaps the low entries once it
//! runs (`ferrix_bootinfo::IdentityTree`).

use core::arch::asm;

use ferrix_bootinfo::Arch;

use super::Handoff;

/// The architecture the kernel is told it booted on.
pub(crate) const ARCH: Arch = Arch::Riscv64;

/// The `e_machine` a kernel for this architecture must carry.
pub(crate) const ELF_MACHINE: u16 = ferrix_elf::EM_RISCV;

/// The ELF class a kernel for this architecture must be.
pub(crate) const ELF_CLASS: ferrix_elf::Class = ferrix_elf::Class::Elf64;

/// `sstatus.SIE`: supervisor interrupts enabled.
const SSTATUS_SIE: u64 = 1 << 1;

/// Nothing to check while firmware still runs. Whether the hart implements
/// Sv48 is known only by writing `satp` and reading it back, which cannot be
/// tried under firmware: a mode it does not implement leaves `satp` as it
/// was, and the kernel's entry is the first instruction that would notice.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the other architectures' check can fail"
)]
pub(crate) const fn prepare_cpu() -> Result<(), &'static str> {
    Ok(())
}

/// Nothing to clean: the cores this port targets walk page tables through
/// the data cache, and QEMU has none. The fence that orders the walk after
/// the stores that wrote the tables is the `sfence.vma` in [`enter_kernel`].
pub(crate) const fn clean_dcache(_start: u64, _len: u64) {}

/// No processor source of randomness is asked for: the Zkr extension's `seed`
/// CSR is not on QEMU's default core, and reading a CSR a hart does not
/// implement traps into firmware. Firmware's `EFI_RNG_PROTOCOL` is the
/// loader's first choice anyway.
pub(crate) const fn cpu_random() -> Option<u64> {
    None
}

/// The `time` CSR: the loader's last resort for KASLR, and a poor one.
pub(crate) fn counter() -> u64 {
    let now: u64;
    // SAFETY: `rdtime` reads the platform timer, which every SBI
    // implementation lets supervisor mode read (or emulates); it has no side
    // effects.
    unsafe { asm!("rdtime {}", out(reg) now, options(nomem, nostack, preserves_flags)) };
    now
}

/// No machine-check banks on RISC-V: no pages to report.
pub(crate) const fn left_bank_pages(_out: &mut [u32]) -> usize {
    0
}

/// The switch's instructions, for copying to a trampoline page: none here,
/// as on x86-64, since the loader's own image is identity mapped in the
/// kernel's tables.
pub(crate) const fn switch_code() -> Option<&'static [u8]> {
    None
}

/// Install the loader's page tables and jump to the kernel.
///
/// # Safety
///
/// Boot services must already have been exited, and `handoff` must describe
/// one Sv48 tree in which the loader's own code is still identity mapped: the
/// instruction after the `satp` write is fetched through it.
pub(crate) unsafe fn enter_kernel(handoff: Handoff) -> ! {
    debug_assert_eq!(
        handoff.identity_table, handoff.root_table,
        "RISC-V has a single root table for both halves"
    );
    let satp = ferrix_paging::riscv64::satp(ferrix_paging::PhysAddr(handoff.root_table), 0);
    // SAFETY: the caller's contract is the set of conditions that make this
    // sequence sound. Interrupts off first: firmware's handlers stopped
    // existing at `exit_boot_services`, and its timer has not. The fence
    // before the write orders the stores that built the tables before the
    // walk that reads them; the one after drops any translation cached under
    // the old mode.
    unsafe {
        asm!(
            "csrc sstatus, t3",
            "sfence.vma",
            "csrw satp, t2",
            "sfence.vma",
            // From here the loader runs out of its identity mapping in the
            // kernel's tables.
            "mv sp, t1",
            // A null frame pointer and return address end any backtrace the
            // kernel walks, rather than letting it wander into the loader.
            "li s0, 0",
            "li ra, 0",
            "jr t0",
            // Every operand in a named temporary: the sequence zeroes `s0`
            // and `ra`, which a register the allocator chose could be.
            in("t3") SSTATUS_SIE,
            in("t2") satp,
            in("t1") handoff.stack_top,
            in("t0") handoff.entry,
            // The C ABI's first argument register: the kernel entry takes the
            // boot info pointer as its only argument.
            in("a0") handoff.boot_info,
            options(noreturn),
        );
    }
}
