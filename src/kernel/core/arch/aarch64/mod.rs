//! The `AArch64` end of the kernel.

pub(crate) mod asid;
mod check;
pub(crate) use check::check_stack_entry;
/// Pages in a kernel stack, not counting the guards: `vmap::STACK_PAGES`.
pub(crate) const KERNEL_STACK_PAGES: u64 = 6;
/// Unmapped pages directly below a kernel stack: `vmap::STACK_LOWER_GUARD_PAGES`.
pub(crate) const KERNEL_STACK_LOWER_GUARD_PAGES: u64 = 1;
/// Whether each processor holds an emergency stack in its record (`H.FAIL.15`): x86-64's
/// `IST` is the same idea in hardware.
pub(crate) const EMERGENCY_STACKS: bool = true;
pub mod console;
mod cpu;
pub(crate) mod rehome_check;
pub use cpu::dma_barrier;
pub(crate) mod catalog;
pub mod exception_check;
mod gic;
pub(crate) mod mmio;
// CHECKS-ONLY: syscall/build_check.rs
pub mod programs_check;
pub(crate) mod restricted;
pub(crate) mod scrub;
mod signal;
mod smp;
pub(super) mod speculation;
mod switch;
mod timer;
pub mod trap;
mod trng;

#[cfg(ferrix_shape = "micro")]
pub use super::no_linux::{decode_compat_syscall, decode_syscall};
/// Clean and drop a buffer's lines, for memory about to be shared with such a
/// device through a mapping that bypasses the caches.
pub use cpu::clean_invalidate_to_poc as flush_for_device;
/// Clean a buffer out of the data cache for a device that reads memory past
/// it (see [`crate::arch::clean_for_device`]).
pub use cpu::clean_to_poc as clean_for_device;
/// The same for an IOMMU's table walk that does not snoop the caches (see
/// [`crate::arch::clean_for_walker`]): to the point of coherency, and waited for.
pub(crate) use cpu::clean_to_poc as clean_for_walker;
/// The same for the region the kernel log is kept in across a reset, before a
/// reset may discard the caches (see [`crate::arch::write_back_for_reset`]):
/// the region's lines only.
pub(crate) use cpu::clean_to_poc as write_back_for_reset;
pub use cpu::hardware_random;
pub use cpu::sync_instructions;
pub use signal::{SIGNAL_RED_ZONE, UserContext};
#[cfg(not(ferrix_shape = "micro"))]
pub use signal::{restore_signal_frame, setup_signal_frame};

use core::sync::atomic::{AtomicBool, Ordering};

use ferrix_bootinfo::{Arch, BootView};
use ferrix_linux_abi::nr::{self, Syscall};
use ferrix_linux_abi::types::{self, OpenFlagBits};

use crate::early::{EarlyError, EarlyMemory};
use crate::hw_watchdog as watchdog;
use crate::irq::Report;

/// Name for log lines.
pub const NAME: &str = "aarch64";

/// This machine, as the hand-off structure names it.
///
/// The kernel needs it for the same reason the loader does: to refuse an ELF
/// image built for a different architecture. `src/boot/common/uefi/src/arch/` has carried the
/// same constant since stage 1; this is the kernel's copy, and the two are
/// checked against each other by the image simply booting.
pub const ARCH: Arch = Arch::AArch64;

/// Which `struct stat` the stat calls fill in: the generic one, 128 bytes,
/// from `include/uapi/asm-generic/stat.h`, as on every architecture added
/// after 2011.
/// The switches that left `DS` and `ES` unloaded (x86-64's `DS`/`ES` skip,
/// `docs/OPAQUE-KERNEL.md` §9.8, 3b): none here, which has no segments.
pub const fn selector_skips_total() -> Option<[u64; 3]> {
    None
}

/// DOC-OWED
pub const STAT_LAYOUT: super::StatLayout = super::StatLayout::Generic;

/// AArch64's `struct epoll_event`, 16 bytes: not packed, so `data` is
/// aligned at offset 8.
pub const EPOLL_EVENT_BYTES: usize = 16;

/// The page table descriptor layout this machine uses.
pub(crate) type PageEncoding = ferrix_paging::aarch64::AArch64;

/// Bring up the early console.
///
/// Unlike x86-64, this has real work to do: the PL011 is `MMIO` and has to be
/// mapped as device memory before a single byte can go out. Its address is
/// still the `virt` machine's, rather than the SPCR's or the device tree's,
/// unless the command line names a `ramoops` zone instead.
pub fn init_console(view: &BootView<'_>, memory: &mut EarlyMemory) -> Result<(), EarlyError> {
    console::init(view, memory)
}

pub(crate) use smp::{CpuStarter, describe_cpus, hardware_id};

/// Point this CPU's per-CPU register at `address`.
///
/// # Safety
///
/// (SHARED) `address` must be this processor's own `PerCpu` record, which must live for
/// the rest of the system's life: `cpu_local` hands it back as a reference.
pub(crate) unsafe fn set_cpu_local(address: u64) {
    cpu::write_tpidr_el1(address);
    // Zero whenever a lower level runs: only the kernel fault entry holds a value
    // here, for an instant, so that no value crosses a switch and no
    // firmware's reaches a program (`docs/microkernel/K1.md` §8).
    cpu::zero_tpidrro();
}

/// The address [`set_cpu_local`] installed on this CPU.
///
/// # Safety
///
/// (SHARED) [`set_cpu_local`] must have run on this CPU. Until it has, `TPIDR_EL1`
/// holds whatever it held at reset, which the architecture leaves unknown.
pub(crate) unsafe fn cpu_local() -> u64 {
    cpu::read_tpidr_el1()
}

/// This CPU's per-CPU register, read from the register rather than through it.
///
/// Safe where [`cpu_local`] is not: before [`set_cpu_local`] has run the value
/// is whatever reset left there, but reading it cannot fault. For a failure
/// report, which has to name the processor without trusting it.
pub(crate) fn cpu_local_register() -> u64 {
    cpu::read_tpidr_el1()
}
pub use trap::UserRegs;
pub use trap::breakpoint;
pub use trap::{TrapFrame, enter_user, resume_user};
pub(crate) use trap::{
    advance_past_breakpoint, classify, exception_code, fault_signal, report_trap, system_call,
};

/// Install the exception vector table.
///
/// Until this runs the CPU is still pointing at firmware's vectors, which
/// stopped existing at `exit_boot_services`: any fault before it is a jump into
/// reclaimed memory.
///
/// # Safety
///
/// (ENTRY) Must be called exactly once, on the boot CPU, before interrupts are
/// unmasked.
pub unsafe fn init_traps() {
    // SAFETY: (ENTRY) called once from `kmain`, before anything faults deliberately.
    unsafe { trap::init() };
    // After the vectors, so a fault this turns on is reported rather than
    // taken with no handler, and before user mode so it covers every program.
    let pan = cpu::enable_user_access_protection();
    crate::console::println!(
        "  cpu      EL1 kept out of user pages: PAN {}",
        if pan { "on" } else { "unavailable" },
    );
}

/// How the kernel maps a framebuffer: normal memory the caches do not hold,
/// write-combining, so stores may gather into bursts where a device mapping
/// sends each one out alone. On the Pixel 7 the boot console drawing through
/// a device mapping cost about 21 of a boot's 95 seconds.
pub(crate) const FRAMEBUFFER_FLAGS: ferrix_paging::MapFlags = ferrix_paging::MapFlags {
    device: false,
    uncached: true,
    write_combining: false,
    ..ferrix_paging::MapFlags::KERNEL_DEVICE
};

/// Whether `ferrix.efifb` may lend the framebuffer to a ring-3 driver: no.
/// [`FRAMEBUFFER_FLAGS`] map it normal non-cacheable, which no user mapping
/// of an aperture can match yet (`discovery::firmware`).
pub const LENDS_FRAMEBUFFER: bool = false;

/// Fill `out` with full-entropy bytes from firmware's TRNG, through SMCCC,
/// and say how many: 0 where firmware offers none. See `trng.rs`.
pub fn firmware_entropy(view: &BootView<'_>, out: &mut [u8]) -> usize {
    trng::fill(view, out)
}

/// Decide which side-channel defences this machine gets, apply them on the
/// boot core, and say so. Every secondary applies the same as it starts.
///
/// Before the second core starts and before the first program. Needs the
/// machine's description for how firmware is reached, which it asks about
/// the workarounds only it can apply.
pub(crate) fn init_speculation(view: &BootView<'_>) {
    speculation::init(view);
}

/// Publish page table writes and invalidate the whole TLB — every core's.
pub(crate) fn flush_tlb() {
    cpu::flush_tlb();
}

/// Whether [`flush_tlb`] reaches every processor's TLB.
///
/// Yes: `tlbi vmalle1is` is broadcast to the inner shareable domain, which
/// every core of the machine is in, and the `dsb ish` after it does not
/// complete until every one of them has done it. The TLB shootdown x86-64
/// needs interrupts for, this architecture does in hardware.
pub const TLB_FLUSH_IS_BROADCAST: bool = true;

/// Make page table writes that only turn invalid descriptors valid, for the
/// pages from `address`, visible to every processor's table walker: the
/// barriers of [`flush_tlb_page`], whose one broadcast invalidation of
/// `address` drops nothing, since a translation fault is never cached. For the
/// kernel's large-request area (`mm::large`, `docs/ROBUSTNESS.md` §2.6),
/// whose leaves go from invalid to valid only; a barrier pair of its own
/// would be new assembly (`docs/ASSEMBLY.md`) for one invalidation's saving.
pub(crate) fn publish_tables(address: u64) {
    flush_tlb_page(address);
}

/// Whether `schedule=windows`' boot check judges a window's overrun and a late stamp by this
/// architecture's timer (K9 §4, WX.4): no, every AArch64 gate is TCG, whose window-end interrupt
/// arrives up to tens of milliseconds late at gate load; BACKLOG owes the judged form on an honest
/// Arm timer (WY.11).
#[cfg(all(ferrix_schedule = "windows", ferrix_checks = "on"))]
pub(crate) const WINDOW_TIMER_HONEST: bool = false;

/// x86-64's reading of a late WN.4 stamp as a host stall (F-148) is not used here: this
/// architecture's timer is not judged (`WINDOW_TIMER_HONEST`), so the answer is never read.
#[cfg(all(ferrix_schedule = "windows", ferrix_checks = "on"))]
pub(crate) const fn window_check_under_hypervisor() -> bool {
    false
}

/// Invalidate the translation of the page holding `address` — on every core,
/// as [`flush_tlb`] does.
pub(crate) fn flush_tlb_page(address: u64) {
    cpu::flush_tlb_page(address);
}

/// Interrupt one processor.
///
/// Sent as the broadcast [`send_ipi_to_others`] is: nothing on this
/// architecture needs one core alone yet, since its TLB shootdown is done in
/// hardware, and every reason an interrupt is sent is answered by whoever
/// takes it. A processor that did not need it looks, finds nothing, and goes
/// back to what it was doing.
pub(crate) fn send_ipi_to(_hardware_id: u64) -> Result<(), &'static str> {
    send_ipi_to_others()
}

/// The reverse map check's program, as x86-64's `USER_RMAP_PROGRAM` describes
/// it: role from the argument count, a sixteen-byte slot per role in the
/// control page at `0x7000_1000`, and commands 0 to 4.
///
/// ```text
///   ldr w9, [sp] ; sub w9, w9, #1                       ; role
///   movz x10, #0x7000, lsl #16 ; x11 = x10 + 0x1000 + role << 4
///   w12 = 0x5EED0000 + role ; w13 = 0xDEADBEEF
/// top: w0 = [x11] ; dmb ish ; switch w0
///   0: ldr w1, [x10] ; cmp w1, w13 ; b.ne top ; exit 7
///   1: dmb ish ; [x11, #4] = 1 ; b top
///   2: w1 = [x10] ; [x10] = w12 ; w2 = [x10] ; [x11, #8] = w1 ; [x11, #12] = w2
///      [x11] = 0 ; dmb ish ; [x11, #4] = 2 ; b top
///   3: w1 = [x10] ; [x11, #8] = w1 ; [x11] = 0 ; dmb ish ; [x11, #4] = 3 ; b top
///   4: exit 0 ; otherwise exit 9
/// ```
///
/// The `dmb ish` after reading a command and before writing an answer are
/// the program's half of the handshake, an acquire and a release. Without
/// them a real Arm core may read page 0 before it has read the command that
/// says to, and make its answer visible before its write to page 0. On the
/// Pixel 7's eight cores the parent then read page 0 before the child's
/// marker reached it, and wrote its own over it. QEMU on an x86 host keeps
/// stores in order, so it never showed. The kernel's half is ordered by the
/// object's lock, which every read and write of the control page takes.
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_RMAP_PROGRAM: &[u8] = &[
    0xe9, 0x03, 0x40, 0xb9, 0x29, 0x05, 0x00, 0x51, 0x0a, 0x00, 0xae, 0xd2, 0x4b, 0x05, 0x40, 0x91,
    0x6b, 0x11, 0x09, 0x8b, 0xac, 0xdd, 0xab, 0x52, 0x8c, 0x01, 0x09, 0x0b, 0xed, 0xdd, 0x97, 0x52,
    0xad, 0xd5, 0xbb, 0x72, 0x60, 0x01, 0x40, 0xb9, 0xbf, 0x3b, 0x03, 0xd5, 0x60, 0x01, 0x00, 0x34,
    0x1f, 0x04, 0x00, 0x71, 0xc0, 0x01, 0x00, 0x54, 0x1f, 0x08, 0x00, 0x71, 0x00, 0x02, 0x00, 0x54,
    0x1f, 0x0c, 0x00, 0x71, 0x00, 0x03, 0x00, 0x54, 0x1f, 0x10, 0x00, 0x71, 0xa0, 0x03, 0x00, 0x54,
    0x20, 0x01, 0x80, 0xd2, 0x1c, 0x00, 0x00, 0x14, 0x41, 0x01, 0x40, 0xb9, 0x3f, 0x00, 0x0d, 0x6b,
    0x21, 0xfe, 0xff, 0x54, 0xe0, 0x00, 0x80, 0xd2, 0x17, 0x00, 0x00, 0x14, 0x21, 0x00, 0x80, 0x52,
    0xbf, 0x3b, 0x03, 0xd5, 0x61, 0x05, 0x00, 0xb9, 0xeb, 0xff, 0xff, 0x17, 0x41, 0x01, 0x40, 0xb9,
    0x4c, 0x01, 0x00, 0xb9, 0x42, 0x01, 0x40, 0xb9, 0x61, 0x09, 0x00, 0xb9, 0x62, 0x0d, 0x00, 0xb9,
    0x7f, 0x01, 0x00, 0xb9, 0x43, 0x00, 0x80, 0x52, 0xbf, 0x3b, 0x03, 0xd5, 0x63, 0x05, 0x00, 0xb9,
    0xe1, 0xff, 0xff, 0x17, 0x41, 0x01, 0x40, 0xb9, 0x61, 0x09, 0x00, 0xb9, 0x7f, 0x01, 0x00, 0xb9,
    0x63, 0x00, 0x80, 0x52, 0xbf, 0x3b, 0x03, 0xd5, 0x63, 0x05, 0x00, 0xb9, 0xda, 0xff, 0xff, 0x17,
    0x00, 0x00, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x14,
];

/// Fold an AArch64 system call number onto the call it means.
///
/// AArch64 uses the generic table from `include/uapi/asm-generic/unistd.h`,
/// which has no `open`, no `fork` and no `dup2` -- musl reaches all three
/// through the `*at` or flag-taking forms. This is the only place in the
/// kernel that knows which of the three tables applies; `crate::syscall`
/// dispatches on the answer.
///
/// The number is a program's, and the table is a `match` the compiler makes a
/// jump table of, so it is bounded and clamped first: a processor that
/// mispredicts the table's own bounds check then jumps through slot zero
/// rather than through whatever lies past the table (Spectre variant 1).
#[cfg(not(ferrix_shape = "micro"))]
pub fn decode_syscall(number: usize) -> Option<Syscall> {
    nr::from_aarch64(super::nospec_index(number, nr::AARCH64_END)?)
}

/// The `AUDIT_ARCH_*` token a system call carries in `seccomp_data.arch`:
/// `EM_AARCH64` | `__AUDIT_ARCH_64BIT` | `__AUDIT_ARCH_LE`. One ABI here.
pub const fn audit_arch(abi: crate::trap::Abi) -> u32 {
    let _ = abi;
    0xC000_00B7
}

/// The value to put in the return register of a call that is not run, so that
/// the frame reads as it did when the program made the call: Linux's
/// `syscall_rollback`. `x8` still holds the number, and `x0` held the first
/// argument (`docs/SECCOMP.md` §3.6).
pub const fn syscall_rollback_value(
    abi: crate::trap::Abi,
    number: usize,
    args: &[u64; 6],
) -> isize {
    let _ = (abi, number);
    args[0] as isize
}

/// The ABI a program image runs in, or `None` for one this machine cannot
/// run: this machine's own images, natively. There is no second ABI here.
pub fn image_abi(_class: ferrix_elf::Class, machine: u16) -> Option<crate::trap::Abi> {
    (machine == ARCH.elf_machine()).then_some(crate::trap::Abi::Native)
}

/// One past the highest address a compatibility-mode program's space may
/// hold: this architecture has none, so it is the native bound, never asked.
pub const COMPAT_USER_END: u64 = ferrix_bootinfo::USER_VIRT_END;

/// A compatibility-mode call: none on this architecture, which has no
/// second ABI to run. Every entry here is [`crate::trap::Abi::Native`], so
/// this is never asked; it answers as `ENOSYS` would if it were.
#[cfg(not(ferrix_shape = "micro"))]
pub const fn decode_compat_syscall(_number: usize) -> Option<Syscall> {
    None
}

/// The `open` flag bits that differ between architectures, as this one
/// numbers them. AArch64 uses the generic *call* table but not the generic
/// flags: `arch/arm64/include/uapi/asm/fcntl.h` keeps 32-bit Arm's, so that a
/// compat program's flags mean the same thing to both kernels.
pub const OPEN_FLAGS: OpenFlagBits = types::OPEN_FLAGS_ARM;

/// `syscall::bare_side_check`'s program, read back with `objcopy`.
pub(crate) const BARE_PROGRAM: &[u8] = &[
    0x33, 0x08, 0xa0, 0xd2, 0x74, 0x02, 0x40, 0xb9, 0xd4, 0x00, 0x00, 0x34, 0x08, 0x00, 0x82, 0xd2,
    0x00, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x94, 0x06, 0x00, 0x71, 0x81, 0xff, 0xff, 0x54,
    0x74, 0x06, 0x40, 0xb9, 0xf4, 0x00, 0x00, 0x34, 0x15, 0x00, 0xaa, 0xd2, 0x36, 0x00, 0x80, 0x52,
    0xb6, 0x02, 0x00, 0x39, 0xb5, 0x06, 0x40, 0x91, 0x94, 0x06, 0x00, 0x71, 0xa1, 0xff, 0xff, 0x54,
    0x77, 0x0a, 0x40, 0xb9, 0x77, 0x00, 0x00, 0x34, 0xf7, 0x06, 0x00, 0x71, 0xe1, 0xff, 0xff, 0x54,
    0x48, 0x13, 0x82, 0xd2, 0x60, 0x0e, 0x40, 0xb9, 0x21, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x00, 0x00, 0x00, 0x14,
];

/// `syscall::bare_side_check`'s spinning program: a jump to itself.
pub(crate) const BARE_SPIN_PROGRAM: &[u8] = &[0x00, 0x00, 0x00, 0x14];

/// `syscall::bare_side_check`'s worker: `thread_exit(0, 0)`, its thread's end alone.
pub(crate) const BARE_EXIT_PROGRAM: &[u8] = &[
    0x48, 0x13, 0x82, 0xd2, 0x00, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x00, 0x00, 0x00, 0x14,
];

/// No such program here: the case is x86-64's (`L.x86_64.55`, `L.x86_64.68`).
pub(crate) const BARE_ARGUMENTS_PROGRAM: Option<&[u8]> = None;

/// A whole program, in machine code, for the self-check to run at EL0.
///
/// `write(1, "hello from EL0\n", 15)` then `exit_group(42)`, using the generic
/// table's numbers — `write` is 64 and `exit_group` 94 on this architecture, not
/// x86-64's 1 and 231. Position-independent: the string is found with `adr`, so
/// the page can be mapped anywhere.
///
/// Assembled by rustc's own LLVM from `global_asm!` and read back out of the
/// object file, rather than encoded by hand, so the bytes cannot disagree with
/// the assembler that builds the rest of the kernel.
pub const USER_TEST_PROGRAM: &[u8] = &[
    0x08, 0x08, 0x80, 0xd2, // mov  x8, #64      // write
    0x20, 0x00, 0x80, 0xd2, // mov  x0, #1       // fd 1
    0xe1, 0x00, 0x00, 0x10, // adr  x1, msg
    0xe2, 0x01, 0x80, 0xd2, // mov  x2, #15      // length
    0x01, 0x00, 0x00, 0xd4, // svc  #0
    0xc8, 0x0b, 0x80, 0xd2, // mov  x8, #94      // exit_group
    0x40, 0x05, 0x80, 0xd2, // mov  x0, #42      // status
    0x01, 0x00, 0x00, 0xd4, // svc  #0
    0x00, 0x00, 0x00, 0x14, // b    .            // never reached
    // "hello from EL0\n"
    0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x20, 0x66, 0x72, 0x6f, 0x6d, 0x20, 0x45, 0x4c, 0x30, 0x0a,
];

/// The status [`USER_TEST_PROGRAM`] exits with.
pub const USER_TEST_STATUS: i32 = 42;

/// A program that exits with whatever its first argument register held when it
/// entered user mode: the start argument a native process's bootstrap handle
/// arrives in.
///
/// ```text
///   mov x8, #94   ; exit_group
///   svc #0        ; with x0, the start argument, as the status
/// ```
///
/// Two instructions, checked against the host's disassembler.
pub const USER_ARGUMENT_PROGRAM: &[u8] = &[0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4];

/// A program that writes through a null pointer, and exits with 98 if that did
/// not fault.
///
/// For the check that a program ended by its own fault is ended, heard by
/// whoever watches it, and freed: a kill forced from a trap, which has to run
/// with interrupts open.
///
/// ```text
///   mov x0, #0
///   str x0, [x0]    ; SIGSEGV
///   mov x8, #94     ; exit_group
///   mov x0, #98
///   svc #0
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_FAULT_PROGRAM: &[u8] = &[
    0x00, 0x00, 0x80, 0xd2, // mov  x0, #0
    0x00, 0x00, 0x00, 0xf9, // str  x0, [x0]
    0xc8, 0x0b, 0x80, 0xd2, // mov  x8, #94
    0x40, 0x0c, 0x80, 0xd2, // mov  x0, #98
    0x01, 0x00, 0x00, 0xd4, // svc  #0
];

/// A program that takes its bootstrap handle with `process_bootstrap`, closes
/// it with `handle_close`, and exits with what the close returned: 0 when it
/// was given a handle, `-EBADF & 0xFF` (247) when `process_bootstrap`
/// answered zero, which names nothing (`docs/INIT.md` §6, K3). A Linux
/// program making native calls by number, as a musl program's `syscall()`
/// makes them.
///
/// ```text
///   mov x8, #0x1033 ; svc #0   ; process_bootstrap(), its answer in x0
///   mov x8, #0x1000 ; svc #0   ; handle_close(x0)
///   mov x8, #94     ; svc #0   ; exit_group(what the close said)
/// ```
///
/// Assembled by the host's GNU assembler for AArch64 and read back with its
/// disassembler.
pub const USER_BOOTSTRAP_PROGRAM: &[u8] = &[
    0x68, 0x06, 0x82, 0xd2, // mov x8, #0x1033
    0x01, 0x00, 0x00, 0xd4, // svc #0
    0x08, 0x00, 0x82, 0xd2, // mov x8, #0x1000
    0x01, 0x00, 0x00, 0xd4, // svc #0
    0xc8, 0x0b, 0x80, 0xd2, // mov x8, #94
    0x01, 0x00, 0x00, 0xd4, // svc #0
];

/// A program that asks `getuid` who it runs as and exits with the answer, so
/// its exit status is the low byte of its real user id: 0 for root, 232 for
/// uid 1000. Made with `process_create` by a uid-1000 process in the check of
/// `docs/AUTH.md` §7's P0 (`fs/cgroupfs/creator_check.rs`), where a child
/// that became root would exit 0.
///
/// ```text
///   mov x8, #174 ; svc #0   ; getuid(), its answer in x0
///   mov x8, #94  ; svc #0   ; exit_group(it)
/// ```
///
/// Assembled by the host's GNU assembler for AArch64 and read back with its
/// disassembler.
pub const USER_GETUID_PROGRAM: &[u8] = &[
    0xc8, 0x15, 0x80, 0xd2, // mov x8, #174
    0x01, 0x00, 0x00, 0xd4, // svc #0
    0xc8, 0x0b, 0x80, 0xd2, // mov x8, #94
    0x01, 0x00, 0x00, 0xd4, // svc #0
];

/// A program that forks, has its child exit with 23, waits for it, and exits
/// with the child's exit code plus one: 24 when `fork`, the child's copy of
/// its parent's registers and `wait4`'s status word are all right, 99 when
/// `wait4` reports the wrong child.
///
/// ```text
///   mov x8, #220 ; mov x0, #17 ; mov x1..x4, #0 ; svc #0   ; clone(SIGCHLD)
///   cbnz x0, 1f
///   mov x8, #94 ; mov x0, #23 ; svc #0                     ; the child exits 23
/// 1: mov x19, x0 ; sub sp, sp, #16 ; mov x1, sp ; mov x2, #0 ; mov x3, #0
///   mov x8, #260 ; svc #0                                  ; wait4
///   cmp x0, x19 ; b.ne 2f
///   ldr w0, [sp] ; lsr w0, w0, #8 ; add w0, w0, #1 ; mov x8, #94 ; svc #0
/// 2: mov x8, #94 ; mov x0, #99 ; svc #0
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_FORK_PROGRAM: &[u8] = &[
    0x88, 0x1b, 0x80, 0xd2, 0x20, 0x02, 0x80, 0xd2, 0x01, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x80, 0xd2,
    0x03, 0x00, 0x80, 0xd2, 0x04, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x80, 0x00, 0x00, 0xb5,
    0xc8, 0x0b, 0x80, 0xd2, 0xe0, 0x02, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xf3, 0x03, 0x00, 0xaa,
    0xff, 0x43, 0x00, 0xd1, 0xe1, 0x03, 0x00, 0x91, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2,
    0x88, 0x20, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x00, 0x13, 0xeb, 0xc1, 0x00, 0x00, 0x54,
    0xe0, 0x03, 0x40, 0xb9, 0x00, 0x7c, 0x08, 0x53, 0x00, 0x04, 0x00, 0x11, 0xc8, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0xc8, 0x0b, 0x80, 0xd2, 0x60, 0x0c, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x00, 0x00, 0x00, 0x14,
];

/// A program that asks `clone` for namespaces and must be refused: exits with
/// 44 when both calls answer `EINVAL`, 98 when the first was allowed and 97
/// when the second was.
///
/// The two calls between them name every `CLONE_NEW*` flag `clone` can reach:
/// the first `CLONE_NEWUSER | CLONE_NEWPID | CLONE_NEWNS | CLONE_NEWNET | CLONE_FS`,
/// refused because a user or a mount namespace cannot be asked with a shared fs
/// context (U5); the second `CLONE_NEWCGROUP | CLONE_NEWUTS | CLONE_NEWIPC |
/// CLONE_NEWNET | CLONE_SYSVSEM`, refused because a new IPC namespace excludes shared
/// semaphore undo. Every namespace exists now (`fs/smallns_check.rs`,
/// `fs/netns_check.rs`, the pid and time lines); what the program shows is that
/// `clone` judges the flags before it makes anything.
/// Each carries `SIGCHLD`, so nothing but the namespaces can be what is
/// refused. A kernel that ignored the flags would answer the first with a
/// child's pid, and both the parent and that child would exit 98.
///
/// ```text
///   mov w8, #220 ; mov w0, #0x70020211 ; mov x1..x4, xzr ; svc #0
///   mov w8, #220 ; mov w0, #0x4e040011 ; mov x1..x4, xzr ; svc #0
///   cmp/cmn against -22 ; exit_group(44), or 98 and 97 for a call allowed
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_NAMESPACE_PROGRAM: &[u8] = &[
    0x88, 0x1b, 0x80, 0x52, 0x20, 0x42, 0x80, 0x52, 0x40, 0x00, 0xae, 0x72, 0xe1, 0x03, 0x1f, 0xaa,
    0xe2, 0x03, 0x1f, 0xaa, 0xe3, 0x03, 0x1f, 0xaa, 0xe4, 0x03, 0x1f, 0xaa, 0x01, 0x00, 0x00, 0xd4,
    0x1f, 0x58, 0x00, 0xb1, 0xa1, 0x01, 0x00, 0x54, 0x88, 0x1b, 0x80, 0x52, 0x20, 0x02, 0x80, 0x52,
    0x80, 0xc0, 0xa9, 0x72, 0xe1, 0x03, 0x1f, 0xaa, 0xe2, 0x03, 0x1f, 0xaa, 0xe3, 0x03, 0x1f, 0xaa,
    0xe4, 0x03, 0x1f, 0xaa, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x58, 0x00, 0xb1, 0xa1, 0x00, 0x00, 0x54,
    0x80, 0x05, 0x80, 0x52, 0x04, 0x00, 0x00, 0x14, 0x40, 0x0c, 0x80, 0x52, 0x02, 0x00, 0x00, 0x14,
    0x20, 0x0c, 0x80, 0x52, 0xc8, 0x0b, 0x80, 0x52, 0x01, 0x00, 0x00, 0xd4, 0x20, 0x00, 0x20, 0xd4,
];

/// A program that starts a child in a cgroup with `clone3`'s
/// `CLONE_INTO_CGROUP`, and has the child read its own `/proc/self/cgroup` as
/// the first thing it does: exits with 44 when the child found itself in
/// `/check-g` and both refusals were `EBADF`.
///
/// It opens `/tmp/cgroup-check/check-g`, a cgroupfs directory stage 13's check
/// made, and passes it in `struct clone_args` (`CLONE_ARGS_SIZE_VER2`, 88
/// bytes; `CLONE_INTO_CGROUP` is `0x200000000`, `SIGCHLD` 17). The child
/// exits 0 only if what it read is `0::/check-g\n`, byte for byte, and 1
/// otherwise; the parent exits 2 if the child did not exit 0. Then the same
/// call with descriptor 1000, which is not open, must answer `EBADF`, else 3;
/// and with a descriptor of `/tmp`, which is not a cgroup, `EBADF` again, as
/// Linux's `cgroup_get_from_file` answers, else 4. 5 is a failed open, 6 a
/// refused `clone3`.
///
/// ```text
///   openat(AT_FDCWD, "/tmp/cgroup-check/check-g", O_RDONLY) -> x19
///   zero 96 bytes at sp ; flags = 0x200000000 ; exit_signal = 17 ; cgroup = x19
///   clone3(sp, 88) ; child: openat("/proc/self/cgroup"), read 64 into sp + 128,
///     require 12 bytes equal to "0::/check-g\n" (ldrb loop), exit_group(0 or 1)
///   parent: wait4(pid, sp + 96, 0, 0) ; status 0 or exit_group(2)
///   cgroup = 1000 ; clone3 must be -9, else 3 ; cgroup = openat("/tmp") ; -9, else 4
///   exit_group(44)
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_INTO_CGROUP_PROGRAM: &[u8] = &[
    0x08, 0x07, 0x80, 0xd2, 0x60, 0x0c, 0x80, 0x92, 0xa1, 0x0b, 0x00, 0x10, 0x02, 0x00, 0x80, 0xd2,
    0x03, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x00, 0x00, 0xf1, 0x4b, 0x0a, 0x00, 0x54,
    0xf3, 0x03, 0x00, 0xaa, 0xff, 0x03, 0x04, 0xd1, 0xff, 0x7f, 0x00, 0xa9, 0xff, 0x7f, 0x01, 0xa9,
    0xff, 0x7f, 0x02, 0xa9, 0xff, 0x7f, 0x03, 0xa9, 0xff, 0x7f, 0x04, 0xa9, 0xff, 0x7f, 0x05, 0xa9,
    0x49, 0x00, 0xc0, 0xd2, 0xe9, 0x03, 0x00, 0xf9, 0x29, 0x02, 0x80, 0xd2, 0xe9, 0x13, 0x00, 0xf9,
    0xf3, 0x2b, 0x00, 0xf9, 0x68, 0x36, 0x80, 0xd2, 0xe0, 0x03, 0x00, 0x91, 0x01, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x1f, 0x00, 0x00, 0xf1, 0x2b, 0x08, 0x00, 0x54, 0xe0, 0x03, 0x00, 0x54,
    0xe1, 0x83, 0x01, 0x91, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2, 0x88, 0x20, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0xe9, 0x63, 0x40, 0xb9, 0x29, 0x06, 0x00, 0x35, 0x09, 0x7d, 0x80, 0xd2,
    0xe9, 0x2b, 0x00, 0xf9, 0x68, 0x36, 0x80, 0xd2, 0xe0, 0x03, 0x00, 0x91, 0x01, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x1f, 0x24, 0x00, 0xb1, 0x61, 0x05, 0x00, 0x54, 0x08, 0x07, 0x80, 0xd2,
    0x60, 0x0c, 0x80, 0x92, 0x01, 0x07, 0x00, 0x50, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0xe0, 0x2b, 0x00, 0xf9, 0x68, 0x36, 0x80, 0xd2, 0xe0, 0x03, 0x00, 0x91,
    0x01, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x24, 0x00, 0xb1, 0x01, 0x04, 0x00, 0x54,
    0x80, 0x05, 0x80, 0xd2, 0x23, 0x00, 0x00, 0x14, 0x08, 0x07, 0x80, 0xd2, 0x60, 0x0c, 0x80, 0x92,
    0x41, 0x05, 0x00, 0x70, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xe1, 0x03, 0x02, 0x91, 0x02, 0x08, 0x80, 0xd2, 0xe8, 0x07, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x1f, 0x30, 0x00, 0xf1, 0x81, 0x01, 0x00, 0x54, 0xaa, 0x04, 0x00, 0x30, 0xeb, 0x03, 0x02, 0x91,
    0x8c, 0x01, 0x80, 0xd2, 0x4d, 0x15, 0x40, 0x38, 0x6e, 0x15, 0x40, 0x38, 0xbf, 0x01, 0x0e, 0x6b,
    0xa1, 0x00, 0x00, 0x54, 0x8c, 0x05, 0x00, 0xf1, 0x61, 0xff, 0xff, 0x54, 0x00, 0x00, 0x80, 0xd2,
    0x0c, 0x00, 0x00, 0x14, 0x20, 0x00, 0x80, 0xd2, 0x0a, 0x00, 0x00, 0x14, 0x40, 0x00, 0x80, 0xd2,
    0x08, 0x00, 0x00, 0x14, 0x60, 0x00, 0x80, 0xd2, 0x06, 0x00, 0x00, 0x14, 0x80, 0x00, 0x80, 0xd2,
    0x04, 0x00, 0x00, 0x14, 0xa0, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x00, 0x14, 0xc0, 0x00, 0x80, 0xd2,
    0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x20, 0xd4, 0x2f, 0x74, 0x6d, 0x70,
    0x2f, 0x63, 0x67, 0x72, 0x6f, 0x75, 0x70, 0x2d, 0x63, 0x68, 0x65, 0x63, 0x6b, 0x2f, 0x63, 0x68,
    0x65, 0x63, 0x6b, 0x2d, 0x67, 0x00, 0x2f, 0x74, 0x6d, 0x70, 0x00, 0x2f, 0x70, 0x72, 0x6f, 0x63,
    0x2f, 0x73, 0x65, 0x6c, 0x66, 0x2f, 0x63, 0x67, 0x72, 0x6f, 0x75, 0x70, 0x00, 0x30, 0x3a, 0x3a,
    0x2f, 0x63, 0x68, 0x65, 0x63, 0x6b, 0x2d, 0x67, 0x0a,
];

/// A program that maps 8 MiB of anonymous memory and writes a byte to each
/// page of it: stage 13's scoped OOM kill check runs it in a cgroup whose
/// `memory.max` is far smaller, where it must be ended by `SIGKILL` part of
/// the way through. It exits with 0 if every page was written, and with 1
/// if the `mmap` was refused.
///
/// ```text
///   mmap(NULL, 0x800000, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) -> x0
///   loop: strb w2, [x0] ; add x0, x0, #4096 ; until x0 is 0x800000 past the start
///   exit_group(0), or exit_group(1) for a refused mmap
/// ```
///
/// Assembled with binutils' `as` and read back out of the object file.
pub const USER_OOM_PROGRAM: &[u8] = &[
    0x00, 0x00, 0x80, 0xd2, 0x01, 0x10, 0xa0, 0xd2, 0x62, 0x00, 0x80, 0xd2, 0x43, 0x04, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x1f, 0x04, 0x40, 0xb1, 0x28, 0x01, 0x00, 0x54, 0x01, 0x00, 0x60, 0x91, 0x22, 0x00, 0x80, 0x52,
    0x02, 0x00, 0x00, 0x39, 0x00, 0x04, 0x40, 0x91, 0x1f, 0x00, 0x01, 0xeb, 0xa3, 0xff, 0xff, 0x54,
    0x00, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x00, 0x14, 0x20, 0x00, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x20, 0xd4,
];

/// A program that narrows its own mapping and writes through it: ended by
/// `SIGSEGV` when right, and exiting with 1 when the write went through.
///
/// The first write faults the page in and is retried, which leaves the
/// processor holding a writable translation for it. `mprotect` then makes the
/// page read-only, and the second write must fault. It can only fault if the
/// kernel invalidated that cached translation: the tables no longer allow the
/// write, but a processor that still holds the old entry never looks at them.
/// 97 is a refused `mmap`, 98 a refused `mprotect`.
///
/// ```text
///   mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) -> x19
///   mov x9, #1 ; str x9, [x19]             ; faulted in writable, then cached
///   mprotect(x19, 4096, PROT_READ)         ; must return 0
///   mov x9, #2 ; str x9, [x19]             ; must fault
///   exit_group(1)
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_MPROTECT_PROGRAM: &[u8] = &[
    0x00, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x82, 0xd2, 0x62, 0x00, 0x80, 0xd2, 0x43, 0x04, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x1f, 0xfc, 0x3f, 0xb1, 0xc2, 0x01, 0x00, 0x54, 0xf3, 0x03, 0x00, 0xaa, 0x29, 0x00, 0x80, 0xd2,
    0x69, 0x02, 0x00, 0xf9, 0xe0, 0x03, 0x13, 0xaa, 0x01, 0x00, 0x82, 0xd2, 0x22, 0x00, 0x80, 0xd2,
    0x48, 0x1c, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xe0, 0x00, 0x00, 0xb5, 0x49, 0x00, 0x80, 0xd2,
    0x69, 0x02, 0x00, 0xf9, 0x20, 0x00, 0x80, 0xd2, 0x04, 0x00, 0x00, 0x14, 0x20, 0x0c, 0x80, 0xd2,
    0x02, 0x00, 0x00, 0x14, 0x40, 0x0c, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x00, 0x00, 0x00, 0x14,
];

/// A program that forks with two private pages holding `A` and has each side
/// write one of them while the other still shares it: 61 when neither write
/// reaches the other side.
///
/// A pipe orders the two halves. The parent reads the second page, writes `C`
/// into it and only then writes a byte to the pipe; the child, blocked on the
/// pipe until then, must still read `A` there. The child then reads the first
/// page and writes `B` into it, which the parent -- after `wait4` -- must still
/// read as `A`. Each write lands on a page that was mapped read-only a moment
/// before, so each is the copy-on-write fault replacing a live translation.
///
/// The child's status is its own diagnosis: 1 a failed `read`, 2 the parent's
/// write showed through, 3 its own write did not stick. The parent exits with
/// 10 plus that, or with 4 when its page was not `A` after the fork, 5 when the
/// child's write showed through, 6 when its own write did not stick, 97 for a
/// refused `mmap`, 98 for any other refused call.
///
/// ```text
///   mmap(NULL, 8192, RW, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) -> x19
///   str 'A', [x19] ; str 'A', [x19, #4096]             ; committed before the fork
///   pipe2(fds, 0) ; clone(SIGCHLD)
/// parent:
///   [x19, #4096] == 'A' ; str 'C', [x19, #4096] ; == 'C'
///   write(fds[1], buf, 1) ; wait4(child, &status, 0, NULL)
///   status == 0 ; [x19] == 'A' ; [x19, #4096] == 'C' ; exit_group(61)
/// child:
///   read(fds[0], buf, 1)
///   [x19, #4096] == 'A' ; [x19] == 'A' ; str 'B', [x19] ; == 'B' ; exit_group(0)
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_COW_PROGRAM: &[u8] = &[
    0xff, 0x83, 0x00, 0xd1, 0x00, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x84, 0xd2, 0x62, 0x00, 0x80, 0xd2,
    0x43, 0x04, 0x80, 0xd2, 0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x1f, 0xfc, 0x3f, 0xb1, 0x02, 0x0b, 0x00, 0x54, 0xf3, 0x03, 0x00, 0xaa,
    0x29, 0x08, 0x80, 0xd2, 0x69, 0x02, 0x00, 0xf9, 0x69, 0x02, 0x08, 0xf9, 0xe0, 0x03, 0x00, 0x91,
    0x01, 0x00, 0x80, 0xd2, 0x68, 0x07, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x20, 0x0a, 0x00, 0xb5,
    0x20, 0x02, 0x80, 0xd2, 0x01, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0xd2, 0x88, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x20, 0x09, 0xf8, 0xb7,
    0xc0, 0x04, 0x00, 0xb4, 0xf4, 0x03, 0x00, 0xaa, 0x69, 0x02, 0x48, 0xf9, 0x3f, 0x05, 0x01, 0xf1,
    0x81, 0x07, 0x00, 0x54, 0x69, 0x08, 0x80, 0xd2, 0x69, 0x02, 0x08, 0xf9, 0x69, 0x02, 0x48, 0xf9,
    0x3f, 0x0d, 0x01, 0xf1, 0x61, 0x07, 0x00, 0x54, 0xe0, 0x07, 0x40, 0xb9, 0xe1, 0x23, 0x00, 0x91,
    0x22, 0x00, 0x80, 0xd2, 0x08, 0x08, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x04, 0x00, 0xf1,
    0x01, 0x07, 0x00, 0x54, 0xe0, 0x03, 0x14, 0xaa, 0xe1, 0x23, 0x00, 0x91, 0x02, 0x00, 0x80, 0xd2,
    0x03, 0x00, 0x80, 0xd2, 0x88, 0x20, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x00, 0x14, 0xeb,
    0x01, 0x06, 0x00, 0x54, 0xe0, 0x0b, 0x40, 0xb9, 0x20, 0x01, 0x00, 0x35, 0x69, 0x02, 0x40, 0xf9,
    0x3f, 0x05, 0x01, 0xf1, 0xa1, 0x04, 0x00, 0x54, 0x69, 0x02, 0x48, 0xf9, 0x3f, 0x0d, 0x01, 0xf1,
    0x81, 0x04, 0x00, 0x54, 0xa0, 0x07, 0x80, 0xd2, 0x27, 0x00, 0x00, 0x14, 0x00, 0x7c, 0x08, 0x53,
    0x00, 0x28, 0x00, 0x11, 0x24, 0x00, 0x00, 0x14, 0xe0, 0x03, 0x40, 0xb9, 0xe1, 0x23, 0x00, 0x91,
    0x22, 0x00, 0x80, 0xd2, 0xe8, 0x07, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x04, 0x00, 0xf1,
    0xc1, 0x01, 0x00, 0x54, 0x69, 0x02, 0x48, 0xf9, 0x3f, 0x05, 0x01, 0xf1, 0xa1, 0x01, 0x00, 0x54,
    0x69, 0x02, 0x40, 0xf9, 0x3f, 0x05, 0x01, 0xf1, 0x41, 0x01, 0x00, 0x54, 0x49, 0x08, 0x80, 0xd2,
    0x69, 0x02, 0x00, 0xf9, 0x69, 0x02, 0x40, 0xf9, 0x3f, 0x09, 0x01, 0xf1, 0xe1, 0x00, 0x00, 0x54,
    0x00, 0x00, 0x80, 0xd2, 0x10, 0x00, 0x00, 0x14, 0x20, 0x00, 0x80, 0xd2, 0x0e, 0x00, 0x00, 0x14,
    0x40, 0x00, 0x80, 0xd2, 0x0c, 0x00, 0x00, 0x14, 0x60, 0x00, 0x80, 0xd2, 0x0a, 0x00, 0x00, 0x14,
    0x80, 0x00, 0x80, 0xd2, 0x08, 0x00, 0x00, 0x14, 0xa0, 0x00, 0x80, 0xd2, 0x06, 0x00, 0x00, 0x14,
    0xc0, 0x00, 0x80, 0xd2, 0x04, 0x00, 0x00, 0x14, 0x20, 0x0c, 0x80, 0xd2, 0x02, 0x00, 0x00, 0x14,
    0x40, 0x0c, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x14,
];

/// A program that forks with a two-page `MAP_SHARED` anonymous mapping and a
/// one-page `MAP_PRIVATE` one: 62 when the child's writes to the shared pages
/// reach the parent and its write to the private page does not.
///
/// The first shared page and the private page hold `A` before the fork; the
/// second shared page is first touched by the child, so the page it commits
/// has to land in the object both sides name. The child writes `B` to all
/// three and exits 0; the parent waits and reads them back.
///
/// 2 is the committed shared page not seen, 3 the page the child committed not
/// seen, 4 the private write seen. A child that did not exit 0 is 10 plus its
/// code; 97 is a refused `mmap` and 98 any other refused call.
///
/// ```text
///   mmap(NULL, 8192, RW, MAP_SHARED | MAP_ANONYMOUS, -1, 0) -> x19
///   mmap(NULL, 4096, RW, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) -> x21
///   str 'A', [x19] ; str 'A', [x21] ; clone(SIGCHLD)
/// parent:
///   wait4(child, &status, 0, NULL) ; status == 0
///   [x19] == 'B' ; [x19, #4096] == 'B' ; [x21] == 'A' ; exit_group(62)
/// child:
///   str 'B', [x19] ; str 'B', [x19, #4096] ; str 'B', [x21] ; exit_group(0)
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_SHARED_PROGRAM: &[u8] = &[
    0xff, 0x43, 0x00, 0xd1, 0x00, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x84, 0xd2, 0x62, 0x00, 0x80, 0xd2,
    0x23, 0x04, 0x80, 0xd2, 0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x1f, 0xfc, 0x3f, 0xb1, 0xa2, 0x07, 0x00, 0x54, 0xf3, 0x03, 0x00, 0xaa,
    0x00, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x82, 0xd2, 0x62, 0x00, 0x80, 0xd2, 0x43, 0x04, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x1f, 0xfc, 0x3f, 0xb1, 0x42, 0x06, 0x00, 0x54, 0xf5, 0x03, 0x00, 0xaa, 0x29, 0x08, 0x80, 0xd2,
    0x69, 0x02, 0x00, 0xf9, 0xa9, 0x02, 0x00, 0xf9, 0x20, 0x02, 0x80, 0xd2, 0x01, 0x00, 0x80, 0xd2,
    0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2, 0x04, 0x00, 0x80, 0xd2, 0x88, 0x1b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x05, 0xf8, 0xb7, 0x20, 0x03, 0x00, 0xb4, 0xf4, 0x03, 0x00, 0xaa,
    0xe1, 0x03, 0x00, 0x91, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2, 0x88, 0x20, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x1f, 0x00, 0x14, 0xeb, 0xe1, 0x03, 0x00, 0x54, 0xe0, 0x03, 0x40, 0xb9,
    0x80, 0x01, 0x00, 0x35, 0x69, 0x02, 0x40, 0xf9, 0x3f, 0x09, 0x01, 0xf1, 0x41, 0x02, 0x00, 0x54,
    0x69, 0x02, 0x48, 0xf9, 0x3f, 0x09, 0x01, 0xf1, 0x21, 0x02, 0x00, 0x54, 0xa9, 0x02, 0x40, 0xf9,
    0x3f, 0x05, 0x01, 0xf1, 0x01, 0x02, 0x00, 0x54, 0xc0, 0x07, 0x80, 0xd2, 0x13, 0x00, 0x00, 0x14,
    0x00, 0x7c, 0x08, 0x53, 0x00, 0x28, 0x00, 0x11, 0x10, 0x00, 0x00, 0x14, 0x49, 0x08, 0x80, 0xd2,
    0x69, 0x02, 0x00, 0xf9, 0x69, 0x02, 0x08, 0xf9, 0xa9, 0x02, 0x00, 0xf9, 0x00, 0x00, 0x80, 0xd2,
    0x0a, 0x00, 0x00, 0x14, 0x40, 0x00, 0x80, 0xd2, 0x08, 0x00, 0x00, 0x14, 0x60, 0x00, 0x80, 0xd2,
    0x06, 0x00, 0x00, 0x14, 0x80, 0x00, 0x80, 0xd2, 0x04, 0x00, 0x00, 0x14, 0x20, 0x0c, 0x80, 0xd2,
    0x02, 0x00, 0x00, 0x14, 0x40, 0x0c, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x00, 0x00, 0x00, 0x14,
];

/// A program that makes threads, and exits with 42 when `clone` with
/// `CLONE_VM` alone is `ENOSYS`; a thread made with `CLONE_THREAD` ran in its
/// process's memory, ended alone through `exit`, had its tid written to
/// `parent_tid` and cleared from `child_tid`, and that tid is not the pid; and
/// a second thread made without `CLONE_CHILD_CLEARTID` left its word alone, so
/// a 50 ms wait on it times out. 5 or 6 if a thread's `exit` ended the process;
/// 95, 96, 97, 98, 99 for the `ENOSYS`, a cleared word, the shared word,
/// `parent_tid` and the tid.
///
/// ```text
///   clone(CLONE_VM | SIGCHLD, 0, 0, 0, 0)          ; must be -ENOSYS
///   x19 = mmap(0, 64 KiB, RW, private anonymous)
///   child_tid = -1
///   clone(VM|FS|FILES|SIGHAND|THREAD|PARENT_SETTID|CHILD_CLEARTID,
///         x19 + 64 KiB, &parent_tid, tls = 0x5a5a, &child_tid)
///   thread: word = 42 ; exit(5)
///   while child_tid != 0: futex(&child_tid, FUTEX_WAIT, child_tid, NULL)
///   word == 42, parent_tid == tid, getpid() != tid
///   word2 = -1 ; clone(the same without CHILD_CLEARTID, ..., tls, &word2)
///   thread: exit(6)
///   futex(&word2, FUTEX_WAIT, -1, &{0, 50 ms})     ; must be -ETIMEDOUT
///   exit_group(42)
/// ```
///
/// The unused thread pointer is a distinct value, so a kernel that read
/// `child_tid` from its register would clear the wrong word and the first wait
/// would never end. Assembled by rustc's LLVM and read back out of the object
/// file.
pub const USER_THREAD_PROGRAM: &[u8] = &[
    0x20, 0x22, 0x80, 0xd2, 0x01, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0xd2, 0x88, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x98, 0x00, 0xb1,
    0x41, 0x09, 0x00, 0x54, 0x00, 0x00, 0x80, 0xd2, 0x21, 0x00, 0xa0, 0xd2, 0x62, 0x00, 0x80, 0xd2,
    0x43, 0x04, 0x80, 0xd2, 0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0xf3, 0x03, 0x00, 0xaa, 0x09, 0x00, 0x80, 0x12, 0x69, 0x0e, 0x00, 0xb9,
    0x00, 0xe0, 0x81, 0xd2, 0x20, 0x06, 0xa0, 0xf2, 0x61, 0x42, 0x40, 0x91, 0x62, 0x22, 0x00, 0x91,
    0x43, 0x4b, 0x8b, 0xd2, 0x64, 0x32, 0x00, 0x91, 0x88, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xc0, 0x00, 0x00, 0xb5, 0x49, 0x05, 0x80, 0x52, 0x69, 0x02, 0x00, 0xb9, 0xa0, 0x00, 0x80, 0xd2,
    0xa8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xf4, 0x03, 0x00, 0xaa, 0x62, 0x0e, 0x40, 0xb9,
    0xe2, 0x00, 0x00, 0x34, 0x60, 0x32, 0x00, 0x91, 0x01, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2,
    0x48, 0x0c, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xf9, 0xff, 0xff, 0x17, 0x69, 0x02, 0x40, 0xb9,
    0x3f, 0xa9, 0x00, 0x71, 0x61, 0x05, 0x00, 0x54, 0x69, 0x0a, 0x40, 0xb9, 0x3f, 0x01, 0x14, 0x6b,
    0x61, 0x05, 0x00, 0x54, 0x88, 0x15, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x00, 0x14, 0xeb,
    0x40, 0x05, 0x00, 0x54, 0x09, 0x00, 0x80, 0x12, 0x69, 0x16, 0x00, 0xb9, 0x00, 0xe0, 0x81, 0xd2,
    0x20, 0x02, 0xa0, 0xf2, 0x61, 0x42, 0x40, 0x91, 0x62, 0x22, 0x00, 0x91, 0x43, 0x4b, 0x8b, 0xd2,
    0x64, 0x52, 0x00, 0x91, 0x88, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x80, 0x00, 0x00, 0xb5,
    0xc0, 0x00, 0x80, 0xd2, 0xa8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x7f, 0x0e, 0x00, 0xf9,
    0x09, 0x10, 0x9e, 0xd2, 0x49, 0x5f, 0xa0, 0xf2, 0x69, 0x12, 0x00, 0xf9, 0x60, 0x52, 0x00, 0x91,
    0x01, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x80, 0x12, 0x63, 0x62, 0x00, 0x91, 0x48, 0x0c, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x1f, 0xb8, 0x01, 0xb1, 0xe1, 0x00, 0x00, 0x54, 0x40, 0x05, 0x80, 0xd2,
    0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xe0, 0x0b, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x0c, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x20, 0x0c, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x40, 0x0c, 0x80, 0xd2,
    0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x60, 0x0c, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x00,
];

/// A program whose last two threads call `exit` at the same instant: the main
/// thread makes one thread, which marks itself ready and spins on a go word;
/// the main thread spins until it sees ready, sets go, and both call `exit`
/// with no other call between, each on its own processor, the thread with 9
/// and the main thread with 7. Whichever leaves last, the process must end
/// with 7, the status its first thread left with and not the last thread's;
/// a kernel that decided "last thread" before counting itself gone would leave
/// it running with no thread. It races only with two processors.
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_EXITS_PROGRAM: &[u8] = &[
    0x00, 0x00, 0x80, 0xd2, 0x21, 0x00, 0xa0, 0xd2, 0x62, 0x00, 0x80, 0xd2, 0x43, 0x04, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xf3, 0x03, 0x00, 0xaa, 0x7f, 0x02, 0x00, 0xb9, 0x7f, 0x06, 0x00, 0xb9, 0x00, 0xe0, 0x81, 0xd2,
    0x20, 0x00, 0xa0, 0xf2, 0x61, 0x42, 0x40, 0x91, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0xd2, 0x88, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x20, 0x01, 0x00, 0xb5,
    0x29, 0x00, 0x80, 0x52, 0x69, 0x06, 0x00, 0xb9, 0x3f, 0x20, 0x03, 0xd5, 0x69, 0x02, 0x40, 0xb9,
    0xc9, 0xff, 0xff, 0x34, 0x20, 0x01, 0x80, 0xd2, 0xa8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x3f, 0x20, 0x03, 0xd5, 0x69, 0x06, 0x40, 0xb9, 0xc9, 0xff, 0xff, 0x34, 0x29, 0x00, 0x80, 0x52,
    0x69, 0x02, 0x00, 0xb9, 0xe0, 0x00, 0x80, 0xd2, 0xa8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x00, 0x00, 0x00, 0x00,
];

/// A program that blocks in `syslog`'s read, which the check keeps from ever
/// returning by parking the reader past the log: for the check that a program
/// killed there with no signal is still released. Exits 1 if the read returns.
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_SYSLOG_PROGRAM: &[u8] = &[
    0xff, 0x03, 0x01, 0xd1, 0x88, 0x0e, 0x80, 0xd2, 0x40, 0x00, 0x80, 0xd2, 0xe1, 0x03, 0x00, 0x91,
    0x02, 0x08, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x20, 0x00, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x00,
];

/// A program whose second thread replaces the program while its first waits:
/// the main thread makes a thread with `CLONE_CHILD_CLEARTID` and waits in
/// `FUTEX_WAIT` on a word nobody wakes, for ever; the thread calls
/// `execve("/exec-target", ["/exec-target"], NULL)`. The kernel must end the
/// main thread and run the target, whose status the process ends with. 96 is
/// a refused `clone`, 97 an `execve` that returned.
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_DETHREAD_PROGRAM: &[u8] = &[
    0x00, 0x00, 0x80, 0xd2, 0x21, 0x00, 0xa0, 0xd2, 0x62, 0x00, 0x80, 0xd2, 0x43, 0x04, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xf3, 0x03, 0x00, 0xaa, 0x7f, 0x02, 0x00, 0xb9, 0x09, 0x00, 0x80, 0x12, 0x69, 0x06, 0x00, 0xb9,
    0x00, 0xe0, 0x81, 0xd2, 0x20, 0x04, 0xa0, 0xf2, 0x61, 0x42, 0x40, 0x91, 0x02, 0x00, 0x80, 0xd2,
    0x03, 0x00, 0x80, 0xd2, 0x64, 0x12, 0x00, 0x91, 0x88, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x60, 0x02, 0xf8, 0xb7, 0x60, 0x01, 0x00, 0xb5, 0xa0, 0x02, 0x00, 0x10, 0xff, 0x43, 0x00, 0xd1,
    0xe0, 0x7f, 0x00, 0xa9, 0xe1, 0x03, 0x00, 0x91, 0x02, 0x00, 0x80, 0xd2, 0xa8, 0x1b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x20, 0x0c, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xe0, 0x03, 0x13, 0xaa, 0x01, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2,
    0x48, 0x0c, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xfa, 0xff, 0xff, 0x17, 0x00, 0x0c, 0x80, 0xd2,
    0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x00, 0x2f, 0x65, 0x78, 0x65,
    0x63, 0x2d, 0x74, 0x61, 0x72, 0x67, 0x65, 0x74, 0x00,
];

/// A program of three threads on a page at `0x6000_0000`: the main thread
/// counts at 0 and a second thread at 4, each for ever, and a third waits in
/// `FUTEX_WAIT` with no timeout on the word at 8, recording at 12 what the wait
/// returned -- 1 until it does -- and exiting if it ever does. 96 is a refused
/// `mmap` or `clone`.
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_STOPPED_PROGRAM: &[u8] = &[
    0x00, 0x00, 0xac, 0xd2, 0x01, 0x00, 0x82, 0xd2, 0x62, 0x00, 0x80, 0xd2, 0x43, 0x06, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x09, 0x00, 0xac, 0xd2, 0x1f, 0x00, 0x09, 0xeb, 0x81, 0x06, 0x00, 0x54, 0xf3, 0x03, 0x00, 0xaa,
    0x29, 0x00, 0x80, 0x52, 0x69, 0x0e, 0x00, 0xb9, 0x00, 0x00, 0x80, 0xd2, 0x41, 0x00, 0xa0, 0xd2,
    0x62, 0x00, 0x80, 0xd2, 0x43, 0x04, 0x80, 0xd2, 0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2,
    0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x05, 0xf8, 0xb7, 0xf4, 0x03, 0x00, 0xaa,
    0x00, 0xe0, 0x81, 0xd2, 0x20, 0x00, 0xa0, 0xf2, 0x81, 0x42, 0x40, 0x91, 0x02, 0x00, 0x80, 0xd2,
    0x03, 0x00, 0x80, 0xd2, 0x04, 0x00, 0x80, 0xd2, 0x88, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xc0, 0x03, 0xf8, 0xb7, 0xe0, 0x01, 0x00, 0xb4, 0x00, 0xe0, 0x81, 0xd2, 0x20, 0x00, 0xa0, 0xf2,
    0x81, 0x82, 0x40, 0x91, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2, 0x04, 0x00, 0x80, 0xd2,
    0x88, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x80, 0x02, 0xf8, 0xb7, 0x20, 0x01, 0x00, 0xb4,
    0x69, 0x02, 0x40, 0xb9, 0x29, 0x05, 0x00, 0x11, 0x69, 0x02, 0x00, 0xb9, 0xfd, 0xff, 0xff, 0x17,
    0x69, 0x06, 0x40, 0xb9, 0x29, 0x05, 0x00, 0x11, 0x69, 0x06, 0x00, 0xb9, 0xfd, 0xff, 0xff, 0x17,
    0x60, 0x22, 0x00, 0x91, 0x01, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2,
    0x48, 0x0c, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x60, 0x0e, 0x00, 0xb9, 0x00, 0x00, 0x80, 0xd2,
    0xa8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x0c, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x00,
];

/// A program of two threads with two handlers, on a page at `0x6000_0000`:
/// `SIGUSR1`'s handler writes `gettid()` at 0; `SIGUSR2`'s, whose mask blocks
/// `SIGUSR1`, waits in 10 ms timed futex waits -- 300 at most -- for that word
/// to be set. The main thread records its id at 12 and waits in `FUTEX_WAIT`
/// on the word at 8 for ever; the second records its id at 4 and spins. 96 is
/// a refused `mmap`, `rt_sigaction` or `clone`.
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_HANDOFF_PROGRAM: &[u8] = &[
    0x00, 0x00, 0xac, 0xd2, 0x01, 0x00, 0x82, 0xd2, 0x62, 0x00, 0x80, 0xd2, 0x43, 0x06, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x09, 0x00, 0xac, 0xd2, 0x1f, 0x00, 0x09, 0xeb, 0x01, 0x0b, 0x00, 0x54, 0xf3, 0x03, 0x00, 0xaa,
    0x00, 0x00, 0x80, 0xd2, 0x21, 0x00, 0xa0, 0xd2, 0x62, 0x00, 0x80, 0xd2, 0x43, 0x04, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xc0, 0x09, 0xf8, 0xb7, 0xf4, 0x03, 0x00, 0xaa, 0x7f, 0x0e, 0x00, 0xf9, 0x09, 0xd0, 0x92, 0xd2,
    0x09, 0x13, 0xa0, 0xf2, 0x69, 0x12, 0x00, 0xf9, 0x69, 0x06, 0x00, 0x10, 0x69, 0x22, 0x00, 0xf9,
    0x0a, 0x80, 0xa0, 0xd2, 0x6a, 0x26, 0x00, 0xf9, 0x2b, 0x08, 0x00, 0x10, 0x6b, 0x2a, 0x00, 0xf9,
    0x7f, 0x2e, 0x00, 0xf9, 0x29, 0x06, 0x00, 0x10, 0x69, 0x32, 0x00, 0xf9, 0x6a, 0x36, 0x00, 0xf9,
    0x6b, 0x3a, 0x00, 0xf9, 0x09, 0x40, 0x80, 0xd2, 0x69, 0x3e, 0x00, 0xf9, 0x40, 0x01, 0x80, 0xd2,
    0x61, 0x02, 0x01, 0x91, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x01, 0x80, 0xd2, 0xc8, 0x10, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0xa0, 0x06, 0x00, 0xb5, 0x80, 0x01, 0x80, 0xd2, 0x61, 0x82, 0x01, 0x91,
    0x02, 0x00, 0x80, 0xd2, 0x03, 0x01, 0x80, 0xd2, 0xc8, 0x10, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xc0, 0x05, 0x00, 0xb5, 0x48, 0x16, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x60, 0x0e, 0x00, 0xb9,
    0x00, 0xe0, 0x81, 0xd2, 0x20, 0x00, 0xa0, 0xf2, 0x81, 0x42, 0x40, 0x91, 0x02, 0x00, 0x80, 0xd2,
    0x03, 0x00, 0x80, 0xd2, 0x04, 0x00, 0x80, 0xd2, 0x88, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x40, 0x04, 0xf8, 0xb7, 0x00, 0x01, 0x00, 0xb4, 0x60, 0x22, 0x00, 0x91, 0x01, 0x00, 0x80, 0xd2,
    0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2, 0x48, 0x0c, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xfa, 0xff, 0xff, 0x17, 0x48, 0x16, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x60, 0x06, 0x00, 0xb9,
    0x00, 0x00, 0x00, 0x14, 0x48, 0x16, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x09, 0x00, 0xac, 0xd2,
    0x20, 0x01, 0x00, 0xb9, 0xc0, 0x03, 0x5f, 0xd6, 0x8d, 0x25, 0x80, 0xd2, 0x09, 0x00, 0xac, 0xd2,
    0x2a, 0x01, 0x40, 0xb9, 0x2a, 0x01, 0x00, 0x35, 0xe0, 0x03, 0x09, 0xaa, 0x01, 0x00, 0x80, 0xd2,
    0x02, 0x00, 0x80, 0xd2, 0x23, 0x61, 0x00, 0x91, 0x48, 0x0c, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xad, 0x05, 0x00, 0xf1, 0xc1, 0xfe, 0xff, 0x54, 0xc0, 0x03, 0x5f, 0xd6, 0x68, 0x11, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x80, 0xd2, 0xc8, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x00,
];

/// A program that signals itself and exits with what its handler did: 77 when
/// the handler ran on a frame of its own, saw the right `siginfo` and mask, and
/// `rt_sigreturn` put back the registers the frame held -- including the one
/// the handler changed through the `ucontext`. 7 if the handler never ran or
/// the change did not come back; 98 if the handler saw something wrong; 99 if
/// a call or the mask after the return was wrong.
///
/// ```text
///   rt_sigaction(SIGUSR1, {handler, SA_SIGINFO | SA_RESTORER, restorer, 0}, NULL, 8)
///   mov x19, #7
///   tgkill(getpid(), getpid(), SIGUSR1)         ; must return 0
///   rt_sigprocmask(SIG_BLOCK, NULL, &old, 8)    ; old must be empty
///   exit_group(x19)
/// handler:                                      ; x0 = 10, x1 = siginfo, x2 = ucontext
///   cmp x0, #10 ; ldr w3, [x1] ; cmp w3, #10
///   rt_sigprocmask(SIG_BLOCK, NULL, &mask, 8)   ; mask must be SIGUSR1's bit
///   ldr x0, [x2, #336] ; add x0, x0, #70 ; str  ; uc_mcontext.regs[19] += 70
///   ret                                         ; x30, the restorer
/// restorer: mov x8, #139 ; svc #0               ; rt_sigreturn
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_SIGNAL_PROGRAM: &[u8] = &[
    0xff, 0x83, 0x00, 0xd1, 0xa0, 0x04, 0x00, 0x10, 0xe0, 0x03, 0x00, 0xf9, 0x80, 0x00, 0x80, 0xd2,
    0x00, 0x80, 0xa0, 0xf2, 0xe0, 0x07, 0x00, 0xf9, 0x00, 0x07, 0x00, 0x10, 0xe0, 0x0b, 0x00, 0xf9,
    0xff, 0x0f, 0x00, 0xf9, 0x40, 0x01, 0x80, 0xd2, 0xe1, 0x03, 0x00, 0x91, 0x02, 0x00, 0x80, 0xd2,
    0x03, 0x01, 0x80, 0xd2, 0xc8, 0x10, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x80, 0x02, 0x00, 0xb5,
    0xf3, 0x00, 0x80, 0xd2, 0x88, 0x15, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xe1, 0x03, 0x00, 0xaa,
    0x42, 0x01, 0x80, 0xd2, 0x68, 0x10, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x80, 0x01, 0x00, 0xb5,
    0x00, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x80, 0xd2, 0xe2, 0x03, 0x00, 0x91, 0x03, 0x01, 0x80, 0xd2,
    0xe8, 0x10, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xe0, 0x03, 0x40, 0xf9, 0x80, 0x00, 0x00, 0xb5,
    0xe0, 0x03, 0x13, 0xaa, 0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x60, 0x0c, 0x80, 0xd2,
    0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x28, 0x00, 0xf1, 0x81, 0x02, 0x00, 0x54,
    0x23, 0x00, 0x40, 0xb9, 0x7f, 0x28, 0x00, 0x71, 0x21, 0x02, 0x00, 0x54, 0xf4, 0x03, 0x02, 0xaa,
    0xff, 0x43, 0x00, 0xd1, 0x00, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x80, 0xd2, 0xe2, 0x03, 0x00, 0x91,
    0x03, 0x01, 0x80, 0xd2, 0xe8, 0x10, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xe0, 0x03, 0x40, 0xf9,
    0xff, 0x43, 0x00, 0x91, 0x1f, 0x00, 0x08, 0xf1, 0xa1, 0x00, 0x00, 0x54, 0x80, 0xaa, 0x40, 0xf9,
    0x00, 0x18, 0x01, 0x91, 0x80, 0xaa, 0x00, 0xf9, 0xc0, 0x03, 0x5f, 0xd6, 0x40, 0x0c, 0x80, 0xd2,
    0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x68, 0x11, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x00, 0x00, 0x00, 0x14,
];

/// None: nothing a program can set changes how it enters the kernel.
///
/// x86-64 needs a program that sets its trap flag and makes a call, because a
/// flag left set would single-step the kernel's first instruction. The nearest
/// thing here, `PSTATE.SS`, is armed only through `MDSCR_EL1` and the
/// `SPSR_EL1` an exception return loads, and EL0 can write neither.
pub const USER_STEP_PROGRAM: &[u8] = &[];

/// x86-64's `XSAVE` signal-frame check has no counterpart here: the
/// frame carries no `XSAVE` header to poison.
pub const USER_XSTATE_PROGRAM: &[u8] = &[];

/// What [`USER_STEP_PROGRAM`] would exit with; unused while it is empty.
pub const USER_STEP_STATUS: i32 = 0;

/// A program that `execve`s `/exec-target` and, if that returns, exits with
/// the error number: the target's own status when it exists, 2 (`ENOENT`) when
/// it does not.
///
/// ```text
///   adr x0, path ; stp x0, xzr, [sp, #-16]! ; mov x1, sp ; mov x2, #0
///   mov x8, #221 ; svc #0                          ; execve(path, [path], NULL)
///   neg x0, x0 ; mov x8, #94 ; svc #0              ; exit with errno
/// path: "/exec-target\0"
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file.
pub const USER_EXEC_PROGRAM: &[u8] = &[
    0x40, 0x01, 0x00, 0x10, 0xe0, 0x7f, 0xbf, 0xa9, 0xe1, 0x03, 0x00, 0x91, 0x02, 0x00, 0x80, 0xd2,
    0xa8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0xe0, 0x03, 0x00, 0xcb, 0xc8, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x14, 0x2f, 0x65, 0x78, 0x65, 0x63, 0x2d, 0x74, 0x61,
    0x72, 0x67, 0x65, 0x74, 0x00,
];

/// A program that spins, then writes a tagged line and exits with a status it
/// reads out of its own image.
///
/// For the check that two programs run at once: it spins long enough to be
/// preempted in EL0, which a program run with interrupts masked never is. The
/// last ten bytes are the layout every architecture's copy shares, so the check
/// patches them without knowing the instruction set -- the tag character and
/// the newline, then the loop count and the exit status as little-endian
/// words, both loaded PC-relative with `ldr`.
///
/// Its stack pointer is recorded before the loop and compared after, and a
/// program whose stack pointer changed while it was preempted exits with 99
/// instead.
///
/// ```text
///   mov   x10, sp
///   ldr   w9, count
/// 1: subs x9, x9, #1
///   b.ne  1b
///   mov   x11, sp ; cmp x10, x11 ; b.ne 2f
///   mov   x8, #64 ; mov x0, #1 ; adr x1, msg ; mov x2, #16 ; svc #0
///   mov   x8, #94 ; ldr w0, status ; svc #0
/// 2: mov exit_group ; status 99 ; svc #0
///   b     .
/// msg: "spinning task ?\n"   count: .word   status: .word
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file, as
/// [`USER_TEST_PROGRAM`] was.
pub const USER_SPIN_PROGRAM: &[u8] = &[
    0xea, 0x03, 0x00, 0x91, 0xc9, 0x02, 0x00, 0x18, 0x29, 0x05, 0x00, 0xf1, 0xe1, 0xff, 0xff, 0x54,
    0xeb, 0x03, 0x00, 0x91, 0x5f, 0x01, 0x0b, 0xeb, 0x21, 0x01, 0x00, 0x54, 0x08, 0x08, 0x80, 0xd2,
    0x20, 0x00, 0x80, 0xd2, 0x41, 0x01, 0x00, 0x10, 0x02, 0x02, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0xc8, 0x0b, 0x80, 0xd2, 0x60, 0x01, 0x00, 0x18, 0x01, 0x00, 0x00, 0xd4, 0xc8, 0x0b, 0x80, 0xd2,
    0x60, 0x0c, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x14, 0x73, 0x70, 0x69, 0x6e,
    0x6e, 0x69, 0x6e, 0x67, 0x20, 0x74, 0x61, 0x73, 0x6b, 0x20, 0x3f, 0x0a, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00,
];

/// The stage 9 exit test's program: one side of a conversation over a channel,
/// spoken entirely in the native ABI.
///
/// Two copies run as two processes, told apart by a role byte the check
/// patches in. The sender (`s`) creates a VMO, writes a secret into it, sends
/// `ping` with the VMO's handle over its bootstrap channel, waits for the
/// reply, and exits 0 only if the reply is the secret. The receiver (any other
/// role) waits, reads the message and the handle, reads the secret back out of
/// the VMO through the handle it was given, and sends that as the reply.
///
/// A failure exits with the number of the step that failed, so the status is
/// the diagnosis: the sender's calls are 1 to 5 and its comparison 6; the
/// receiver's calls are 11 to 14, and a message without exactly one handle is
/// 20. The number is kept in a register the kernel preserves across a call and
/// no call takes as an argument.
///
/// The layout every architecture's copy shares, so the check patches it
/// without knowing the instruction set: a branch padded to four bytes, the
/// secret at 4, `ping` at 23, and eight bytes at 28 -- the role, a newline, two
/// zero bytes, and the bootstrap handle as a little-endian word. The data comes
/// first rather than last because ARM state's `adr` reaches only what an 8-bit
/// rotated immediate can express, and data after the code was out of that
/// reach.
///
/// ```text
///   b start ; secret: "carried by a handle" ; ping: "ping" ; role: '?' '\n' 0 0 ; handle: .long
/// start:
///   load the handle and the role; reserve 256 bytes of stack for buffers
///   sender:   vmo_create(64) ; vmo_write(vmo, secret, 19, &0)
///             channel_write(h, ping, 4, &vmo, 1)
///             object_wait_one(h, READABLE | PEER_CLOSED, null, null)
///             channel_read(h, buf, 64, handles, 4, &actual)
///             exit(actual.bytes == 19 && buf == secret ? 0 : 1)
///   receiver: object_wait_one(h, READABLE, null, null)
///             channel_read(h, buf, 64, handles, 4, &actual)
///             vmo_read(handles[0], reply, 19, &0) ; channel_write(h, reply, 19, null, 0)
///             exit(0)
/// ```
///
/// Assembled by rustc's LLVM and read back out of the object file, as
/// [`USER_SPIN_PROGRAM`] was.
pub const USER_NATIVE_PROGRAM: &[u8] = &[
    0x09, 0x00, 0x00, 0x14, 0x63, 0x61, 0x72, 0x72, 0x69, 0x65, 0x64, 0x20, 0x62, 0x79, 0x20, 0x61,
    0x20, 0x68, 0x61, 0x6e, 0x64, 0x6c, 0x65, 0x70, 0x69, 0x6e, 0x67, 0x00, 0x3f, 0x0a, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0xc9, 0xff, 0xff, 0x10, 0x34, 0x01, 0x40, 0x39, 0x33, 0x05, 0x40, 0xb9,
    0xff, 0x03, 0x04, 0xd1, 0xff, 0x4f, 0x00, 0xf9, 0x9f, 0xce, 0x01, 0x71, 0x61, 0x07, 0x00, 0x54,
    0x36, 0x00, 0x80, 0xd2, 0x08, 0x04, 0x82, 0xd2, 0x00, 0x08, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x1f, 0x00, 0x00, 0xf1, 0xcd, 0x0b, 0x00, 0x54, 0xf5, 0x03, 0x00, 0x2a, 0x56, 0x00, 0x80, 0xd2,
    0x48, 0x04, 0x82, 0xd2, 0xe0, 0x03, 0x15, 0xaa, 0xe1, 0xfc, 0xff, 0x10, 0x62, 0x02, 0x80, 0xd2,
    0xe3, 0x63, 0x02, 0x91, 0x01, 0x00, 0x00, 0xd4, 0xa0, 0x0a, 0x00, 0xb5, 0xf5, 0xa3, 0x00, 0xb9,
    0x76, 0x00, 0x80, 0xd2, 0x28, 0x02, 0x82, 0xd2, 0xe0, 0x03, 0x13, 0xaa, 0x41, 0xfc, 0xff, 0x70,
    0x82, 0x00, 0x80, 0xd2, 0xe3, 0x83, 0x02, 0x91, 0x24, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x60, 0x09, 0x00, 0xb5, 0x96, 0x00, 0x80, 0xd2, 0x08, 0x01, 0x82, 0xd2, 0xe0, 0x03, 0x13, 0xaa,
    0xa1, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x60, 0x08, 0x00, 0xb5, 0xb6, 0x00, 0x80, 0xd2, 0x48, 0x02, 0x82, 0xd2, 0xe0, 0x03, 0x13, 0xaa,
    0xe1, 0x03, 0x00, 0x91, 0x02, 0x08, 0x80, 0xd2, 0xe3, 0x03, 0x02, 0x91, 0x84, 0x00, 0x80, 0xd2,
    0xe5, 0x43, 0x02, 0x91, 0x01, 0x00, 0x00, 0xd4, 0x20, 0x07, 0x00, 0xb5, 0xd6, 0x00, 0x80, 0xd2,
    0xe9, 0x93, 0x40, 0xb9, 0x3f, 0x4d, 0x00, 0x71, 0xa1, 0x06, 0x00, 0x54, 0x4a, 0xf8, 0xff, 0x10,
    0xeb, 0x03, 0x00, 0x91, 0x6c, 0x02, 0x80, 0x52, 0x4d, 0x15, 0x40, 0x38, 0x6e, 0x15, 0x40, 0x38,
    0xbf, 0x01, 0x0e, 0x6b, 0xc1, 0x05, 0x00, 0x54, 0x8c, 0x05, 0x00, 0x71, 0x61, 0xff, 0xff, 0x54,
    0x00, 0x00, 0x80, 0xd2, 0x2b, 0x00, 0x00, 0x14, 0x76, 0x01, 0x80, 0xd2, 0x08, 0x01, 0x82, 0xd2,
    0xe0, 0x03, 0x13, 0xaa, 0x21, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x40, 0x04, 0x00, 0xb5, 0x96, 0x01, 0x80, 0xd2, 0x48, 0x02, 0x82, 0xd2,
    0xe0, 0x03, 0x13, 0xaa, 0xe1, 0x03, 0x00, 0x91, 0x02, 0x08, 0x80, 0xd2, 0xe3, 0x03, 0x02, 0x91,
    0x84, 0x00, 0x80, 0xd2, 0xe5, 0x43, 0x02, 0x91, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x03, 0x00, 0xb5,
    0x96, 0x02, 0x80, 0xd2, 0xe9, 0x97, 0x40, 0xb9, 0x3f, 0x05, 0x00, 0x71, 0x81, 0x02, 0x00, 0x54,
    0xb6, 0x01, 0x80, 0xd2, 0x28, 0x04, 0x82, 0xd2, 0xe0, 0x83, 0x40, 0xb9, 0xe1, 0x03, 0x01, 0x91,
    0x62, 0x02, 0x80, 0xd2, 0xe3, 0x63, 0x02, 0x91, 0x01, 0x00, 0x00, 0xd4, 0x80, 0x01, 0x00, 0xb5,
    0xd6, 0x01, 0x80, 0xd2, 0x28, 0x02, 0x82, 0xd2, 0xe0, 0x03, 0x13, 0xaa, 0xe1, 0x03, 0x01, 0x91,
    0x62, 0x02, 0x80, 0xd2, 0x03, 0x00, 0x80, 0xd2, 0x04, 0x00, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x60, 0x00, 0x00, 0xb5, 0x00, 0x00, 0x80, 0xd2, 0x02, 0x00, 0x00, 0x14, 0xe0, 0x03, 0x16, 0xaa,
    0xc8, 0x0b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x14,
];

/// One byte from the console, if one has arrived: from the receive ring once
/// the port's interrupt is installed, straight from the port before then.
pub fn read_console_byte() -> Option<u8> {
    crate::console::input::read_byte(console::read_byte)
}

/// One byte straight from the console port, for its receive interrupt.
pub fn take_console_byte() -> Option<u8> {
    console::read_byte()
}

/// The interrupt QEMU's `virt` machine wires its PL011 to: SPI 1.
///
/// **A stand-in, as [`console`]'s address is.** This architecture boots through
/// ACPI and reads no SPCR table, which is where the console's interrupt belongs
/// to come from; when the SPCR is parsed, its GSIV replaces this, and the
/// address beside it.
const QEMU_VIRT_UART0_INTERRUPT: u32 = 33;

/// The GIC interrupt the console port receives on, or `None` for a
/// `ramoops` record, which receives nothing -- and on whose machine SPI 1 is
/// some other device's line -- or for the 16550, which is polled.
pub(crate) fn console_receive_irq(_view: &BootView<'_>) -> Option<u32> {
    (!console::is_ramoops() && !console::is_ns16550()).then_some(QEMU_VIRT_UART0_INTERRUPT)
}

/// Enable the console port's receive interrupt `irq`, at the GIC and in the
/// port. On the calling processor, like the timer's: a shared interrupt goes
/// to the core that enables it.
pub(crate) fn enable_console_receive(irq: u32) {
    gic::enable(irq);
    console::enable_receive_interrupt();
}

/// `AT_HWCAP` and `AT_HWCAP2` for a program started on this machine: what the
/// core's identification registers say it has, in the bits
/// `arch/arm64/include/uapi/asm/hwcap.h` numbers, and only the features a
/// program can use without more from the kernel. See `ferrix_linux_abi::hwcap`.
pub fn user_hwcaps() -> (u64, u64) {
    use ferrix_linux_abi::hwcap::aarch64::{IdRegisters, hwcap, hwcap2};
    let ids = IdRegisters {
        pfr0: cpu::read_id_aa64pfr0(),
        isar0: cpu::read_id_aa64isar0(),
        isar1: cpu::read_id_aa64isar1(),
    };
    (hwcap(ids), hwcap2(ids))
}

/// `AT_PLATFORM` for a program started on this machine: none.
///
/// `arch/arm64/include/asm/elf.h` defines no `ELF_PLATFORM` string, unlike
/// ARMv7-A and x86, where it distinguishes cores an ABI otherwise treats
/// alike. `AT_HWCAP` and `AT_HWCAP2` already say what this core can do; a
/// linker that wants a platform-specific library path has nothing here to
/// build one from, and glibc's `dl_platform` stays null on this architecture.
/// There is no second ABI here, so `abi` is always the native one.
pub const fn user_platform(abi: crate::trap::Abi) -> Option<&'static [u8]> {
    let _ = abi;
    None
}

/// Make a freshly allocated user root usable.
///
/// Nothing to do to the tables: the kernel's half is reached through `TTBR1_EL1` and
/// a user root is only ever installed in `TTBR0`, so the two never share a
/// tree and a user root has nothing of the kernel's to be given. x86-64, which
/// keeps both halves in one root, is the architecture that exists for. What is
/// done is forget the root in every core's record of the space it last ran,
/// since a root reused for a new space is a new program; see
/// `crate::arch::speculation::forget_root`.
pub(crate) fn prepare_user_root(root: u64) {
    crate::arch::speculation::forget_root(root);
}

/// Translate this processor's lower half through the tables at `root`.
///
/// A user root goes in `TTBR0_EL1` and the kernel stays in `TTBR1_EL1`, so
/// unlike x86-64 there is no moment at which the kernel's own translations are
/// in question: the register being written is not the one the code doing the
/// writing is translated through.
///
/// A write to `TTBR0_EL1` drops nothing, so the next user access would be
/// answered from whatever its ASID holds: [`asid::install`] gives each root a tag
/// of its own, and invalidates a tag that changes hands.
///
/// # Safety
///
/// (TRANSLATE) `root` must root a live set of tables for the lower half, and they must
/// stay live until another root replaces them on this processor. Interrupts masked.
pub(crate) unsafe fn install_user_root(root: u64, space: u64, _begun: u64, cpu: usize, key: u64) {
    // SAFETY: (TRANSLATE) the caller guarantees the tables are live.
    unsafe { asid::install(root, space, cpu) };
    // Firmware's branch predictor invalidation, if this is another program's
    // space than the one this core last ran and the plan has it.
    crate::arch::speculation::entered_space(key);
}

/// How many tags a processor has.
pub(crate) const ROOT_TAG_SLOTS: usize = asid::SLOTS;

/// Whether a shootdown reaches a space's translations under its tag while it is on
/// no processor: yes, since all are broadcast and name no ASID, so a hit after one
/// keeps what is left.
pub(crate) const SHOOTDOWN_REACHES_EVERY_TAG: bool = true;

/// The record of the last root write, with the bit that says it kept and that the
/// machine tags: `TTBR0_EL1` has no keep bit, so this is what [`asid`] noted.
pub(crate) fn last_root_write(logical: usize) -> Option<(u64, u64, bool)> {
    asid::last_write(logical)
}

/// The tag the running processor's root register holds.
pub(crate) fn root_tag_now() -> u64 {
    asid::tag_now()
}

/// The ASID slot rule's check, on a table of its own.
pub(crate) fn check_root_tags() -> Result<(), &'static str> {
    asid::check::check_slot_rule()
}

/// Whether user address `at` translates on this processor now: `false` for one no
/// root in force maps, and for any with no user root.
pub(crate) fn user_address_translates(at: u64) -> bool {
    cpu::translates(at)
}

/// Stop translating the lower half at all.
///
/// What a processor picking up a kernel thread does. `EPD0` makes a walk
/// through `TTBR0_EL1` fault rather than merely find nothing, so a stray user
/// address in the kernel is a fault at the instruction that made it. `EPD0`
/// governs walks and not the `TLB`, and nothing is invalidated: `disable_ttbr0`
/// writes `TTBR0_EL1` zero, so ASID 0 is in force, and no user translation is
/// ever tagged 0 (`L.aarch64.78`).
///
/// # Safety
///
/// (TRANSLATE) Nothing may still need a user address on this processor.
pub(crate) unsafe fn uninstall_user_root() {
    // SAFETY: (TRANSLATE) the caller guarantees no user address is wanted; the kernel is
    // reached entirely through `TTBR1_EL1`.
    unsafe { cpu::disable_ttbr0() };
}

/// Root of the loader's identity map, while it still exists.
///
/// `Some` on `AArch64` because the identity map is a second translation regime
/// with its own root, which nothing walking the kernel's tables would ever
/// see. The W^X sweep asks for this so that it sweeps the whole of what the
/// hardware can translate rather than the half the kernel happens to own.
pub(crate) fn identity_root(view: &BootView<'_>) -> Option<u64> {
    let ttbr0 = view.raw().ttbr0_phys;
    // SAFETY-free: this is a read of a `u64` the loader filled in, and zero is
    // how the loader says "the identity map is in the kernel's own table".
    (ttbr0 != 0 && !IDENTITY_DROPPED.load(Ordering::Relaxed)).then_some(ttbr0)
}

/// Set once [`drop_identity_map`] has run.
static IDENTITY_DROPPED: AtomicBool = AtomicBool::new(false);

/// True while anything the loader identity mapped still translates.
///
/// Read from the hardware, because nothing in software can answer: the
/// identity map is the `TTBR0_EL1` regime, and a walk of the kernel's tables
/// never reaches it. Live if walks through `TTBR0_EL1` are enabled, or if the
/// register still holds the loader's root, which clearing `EPD0` for a user
/// process would bring straight back.
pub fn identity_map_live(view: &BootView<'_>) -> bool {
    let loader_root = view.raw().ttbr0_phys;
    cpu::read_tcr() & cpu::TCR_EPD0 == 0
        || (loader_root != 0 && cpu::read_ttbr0() & cpu::TTBR_ADDRESS == loader_root)
}

/// True if the kernel faults when it writes through a read-only mapping.
///
/// Always, at EL1: the access permissions in a descriptor bind the kernel, and
/// there is no switch to turn that off.
pub const fn kernel_write_protected() -> bool {
    true
}

/// Drop the loader's identity map.
///
/// # Safety
///
/// (TRANSLATE) Nothing may still be executing or reading through the lower half of the
/// address space. See [`cpu::disable_ttbr0`].
pub unsafe fn drop_identity_map(_view: &BootView<'_>) {
    // SAFETY: (TRANSLATE) the caller guarantees the lower half is unused, and the kernel
    // has been running entirely in the upper half since its first instruction.
    unsafe { cpu::disable_ttbr0() };
    // What the walk cached, as a secondary core drops it: under ASID 0 the map's own
    // entries are what `L.aarch64.78` says that tag holds none of, and no uninstall
    // invalidates any more.
    cpu::flush_tlb();
    IDENTITY_DROPPED.store(true, Ordering::Relaxed);
}

/// Where a backtrace starts: this function's frame pointer.
#[inline(always)]
pub(crate) fn frame_pointer() -> u64 {
    cpu::frame_pointer()
}

/// Stop the machine, once the console has sent its last line.
pub fn shutdown() -> ! {
    crate::console::announce_power_off();
    crate::console::drain();
    // Where board support registered a watchdog that found one, a watchdog
    // reset instead: on the Pixel 7, powered off, the phone would lose the
    // `ramoops` record that is its whole console. Returns anywhere else. So
    // there the power-off line is followed by a reset, by design: no gate
    // runs there to read it.
    watchdog::reset_now();
    cpu::psci_system_off();
    crate::console::announce_power_off_failed();
    halt()
}

/// Find the watchdogs the device tree lists that firmware left running --
/// the Pixel 7's two, where board support for them is built in
/// (`crate::hw_watchdog`) -- and feed them once. Nothing elsewhere.
pub fn init_watchdogs(tree: &ferrix_fdt::Fdt<'_>) {
    watchdog::init(tree);
}

/// Start the task that keeps feeding them, once the scheduler can run one.
pub fn start_watchdogs() {
    watchdog::start();
}

/// Reset the machine, once the console has sent its last line.
///
/// A firmware without PSCI `SYSTEM_RESET` returns, and the machine is powered
/// off instead: one that stops when asked to come back is noticed, one that
/// carries on as though it had reset is not.
pub fn reset() -> ! {
    crate::console::drain();
    watchdog::reset_now();
    cpu::psci_system_reset();
    crate::console::println!("  power    firmware did not reset the machine; powering off");
    shutdown()
}

/// Wait until the console port has sent everything written to it.
pub(crate) fn drain_console() {
    console::drain();
}

/// Stop this CPU permanently.
pub fn halt() -> ! {
    cpu::disable_interrupts();
    loop {
        cpu::wfi();
    }
}

/// Bring up the interrupt controller and the generic timer.
///
/// # Safety
///
/// (DEVICE) Must be called exactly once, on the boot CPU, after [`init_traps`] and
/// while interrupts are masked.
pub unsafe fn init_interrupts(view: &BootView<'_>) -> Result<Report, &'static str> {
    // ACPI when the loader found an RSDP, which every QEMU boot does; the
    // device tree when it did not, which is the Pixel 7's loader. Decided by
    // the RSDP rather than by trying ACPI first, so a machine with ACPI whose
    // tables are broken says so instead of quietly booting from a tree that
    // may describe something else.
    let version = if view.raw().rsdp == 0 {
        let tree = crate::discovery::fdt::open(view)?;
        // SAFETY: (DEVICE) called once from `kmain`, on the boot CPU, after the vector
        // table is installed and with interrupts masked.
        let version = unsafe { gic::init_from_tree(&tree)? };
        timer::init_from_tree(&tree)?;
        version
    } else {
        let firmware = crate::discovery::acpi::Firmware::open(view)
            .map_err(|_| "the machine has no readable ACPI tables")?;
        let acpi = firmware.acpi();
        // SAFETY: (DEVICE) as above.
        let version = unsafe { gic::init(&acpi)? };
        timer::init(&acpi)?;
        version
    };

    // The timer is a private peripheral interrupt, so enabling it is a
    // distributor operation like any other — it is only *private* in that
    // each core has its own copy of the number.
    gic::enable(timer::irq());
    // And the inter-processor interrupt, whose enable bit is this core's
    // own: every secondary turns on its copy in `gic::init_this_cpu`.
    gic::enable(gic::IPI_SGI);

    Ok(Report {
        counter: "generic timer",
        counter_hz: timer::counter_hz(),
        controller: match version {
            2 => "GICv2",
            3 => "GICv3",
            _ => "GIC",
        },
        timer: "virtual timer",
        timer_hz: timer::counter_hz(),
    })
}

/// Unmask `IRQ` on this CPU.
pub fn enable_interrupts() {
    cpu::enable_interrupts();
}

/// Mask every interrupt on this CPU.
pub fn disable_interrupts() {
    cpu::disable_interrupts();
}

/// With interrupts masked, wait for one and then unmask, so one that arrived
/// since they were masked wakes the wait instead of being lost before it.
/// Returns with `IRQ` unmasked.
pub fn wait_for_work() {
    cpu::wait_then_enable_interrupts();
}

/// Whether this processor is taking interrupts right now.
pub fn interrupts_enabled() -> bool {
    // Bit 7 of DAIF is the IRQ mask, set when masked.
    cpu::read_daif() & (1 << 7) == 0
}

/// Processor `cpu` is back in service: nothing held for it here, where no
/// interrupt waits for a processor's return.
pub(crate) const fn returned_to_service(_cpu: usize) {}

/// The interrupt number inter-processor interrupts arrive on.
pub(crate) const fn ipi_irq() -> u32 {
    gic::IPI_SGI
}

/// Interrupt every core but this one.
///
/// Cannot fail here — it is one write to the distributor — but can on x86-64,
/// where the local APIC has to accept the command. The barrier is here rather
/// than in the shared driver because it is an instruction, and each
/// architecture spells its own.
pub(crate) fn send_ipi_to_others() -> Result<(), &'static str> {
    crate::sched::trip::count(crate::sched::trip::Count::Ipi);
    cpu::dsb_ishst();
    gic::send_sgi_to_others();
    Ok(())
}

/// How `ferrix_sync`'s interrupt-masking lock masks interrupts here.
#[derive(Debug)]
pub struct Irq;

// SAFETY: (SHARED) `disable` masks every interrupt on this CPU and returns the `DAIF`
// value it found; `restore` puts exactly that value back, so nesting two
// critical sections cannot unmask halfway out of the outer one. `DAIF` is
// four bits wide and fits a `usize` on every target this kernel builds for.
unsafe impl ferrix_sync::IrqControl for Irq {
    fn disable() -> usize {
        let previous = cpu::read_daif();
        cpu::disable_interrupts();
        previous as usize
    }

    fn restore(state: usize) {
        // SAFETY: (SYSREG) `state` is a `DAIF` value this CPU's `disable` returned a
        // moment ago, which is exactly `write_daif`'s contract.
        unsafe { cpu::write_daif(state as u64) };
    }

    #[cfg(debug_assertions)]
    #[inline(always)]
    fn guard_made() {
        crate::sched::irq_guard_made();
    }

    #[cfg(debug_assertions)]
    #[inline(always)]
    fn guard_dropped() {
        crate::sched::irq_guard_dropped();
    }
}

/// Wait until an interrupt arrives.
pub fn wait_for_interrupt() {
    cpu::wfi();
}

/// The free-running counter.
pub fn counter_now() -> u64 {
    timer::counter_now()
}

/// How fast it counts.
pub fn counter_hz() -> u64 {
    timer::counter_hz()
}

/// Whether a program can read the counter [`counter_now`] reads: always.
/// That is `CNTVCT_EL0`, and every processor sets `CNTKCTL_EL1.EL0VCTEN` as
/// it starts (`cpu::allow_user_counter`), as Linux does for its vDSO. What a
/// driver's own timings, in its counter's ticks, need to mean something here.
pub fn ring3_reads_counter() -> bool {
    true
}

/// Whether [`counter_now`] is one register read: always, so the kernel-time
/// stamps at every entry from user mode and every return (`sched::vtime`)
/// take it.
pub(crate) fn cheap_counter_is_clock() -> bool {
    true
}

/// [`counter_now`], for the kernel-time stamps.
pub(crate) fn cheap_counter() -> u64 {
    timer::counter_now()
}

/// Fire the timer interrupt once, `nanos` from now.
pub(crate) fn timer_arm(nanos: u64) {
    timer::arm(nanos);
}

/// Not here: an arm may be an exit under a hypervisor, which `timer::ARMED` spares.
#[cfg(not(ferrix_schedule = "windows"))]
pub(crate) const fn timer_is_register() -> bool {
    false
}

/// Stop the timer.
pub(crate) fn timer_disarm() {
    timer::disarm();
}

/// Stop a one-shot that has just fired: the generic timer's line is level
/// triggered and stays asserted while its comparator is in the past.
pub(crate) fn timer_disarm_fired() {
    timer::disarm();
}

/// The interrupt number the timer arrives on.
pub(crate) fn timer_irq() -> u32 {
    timer::irq()
}

/// Whether [`msi_allocate`] tells two functions of one requester ID on two
/// segments apart: an ITS device ID is 16 bits here.
pub(crate) const MSI_KNOWS_SEGMENT: bool = false;

/// Take an interrupt the device whose writes carry requester ID `device` can
/// raise by message: from the `GICv2m` frame, which ignores who writes, or
/// from a GICv3's ITS, which translates by it.
///
/// # Errors
///
/// No usable frame or ITS, or every vector it has already taken.
pub fn msi_allocate(device: u32) -> Result<crate::irq::Msi, &'static str> {
    gic::msi_allocate(device)
}

/// The page a device's MSI writes land in, which an IOMMU domain must map.
pub(crate) fn msi_doorbell() -> Option<u64> {
    gic::msi_doorbell()
}

/// Check what this architecture decodes and decides on its own: see
/// [`check::check`]. After interrupt bring-up, because part of it is the
/// controller's masking.
///
/// # Errors
///
/// What did not hold.
pub fn check_machine() -> Result<(), &'static str> {
    check::check()
}

/// Two cores changing neighbouring distributor lines at once, on a GICv2:
/// see `arm_common::gicv2::check`. A GICv3's distributor is another driver's,
/// and the check says it did not run rather than that it passed.
///
/// # Errors
///
/// What did not hold.
pub fn check_distributor() -> Result<super::DistributorCheck, &'static str> {
    if gic::is_v3() {
        return Ok(super::DistributorCheck {
            skipped: Some(
                "the GIC is a GICv3, whose distributor the GICv2 driver does not program",
            ),
            ..super::DistributorCheck::default()
        });
    }
    crate::arch::arm_common::gicv2::check::concurrent_enables()
}

/// Stop interrupt `number` being delivered until [`unmask_interrupt`] lets
/// it through again.
///
/// # Errors
///
/// If `number` is not a line the interrupt controller has.
pub(crate) fn mask_interrupt(number: u32) -> Result<(), &'static str> {
    if number >= gic::FIRST_SPECIAL_ID {
        return Err("not a line the interrupt controller has");
    }
    gic::disable(number);
    Ok(())
}

/// Let interrupt `number` be delivered again after [`mask_interrupt`].
///
/// # Errors
///
/// If `number` is not a line the interrupt controller has.
pub(crate) fn unmask_interrupt(number: u32) -> Result<(), &'static str> {
    if number >= gic::FIRST_SPECIAL_ID {
        return Err("not a line the interrupt controller has");
    }
    gic::enable(number);
    Ok(())
}

/// Claim every pending interrupt, dispatch it, and retire it.
///
/// A loop rather than a single claim: the exception is taken once however many
/// interrupts are pending, so returning after one would leave the rest
/// asserted and take the exception again immediately. Reading `GICC_IAR` until
/// it reports a special identifier is how the controller says it has no more.
pub(crate) fn service_interrupts(_frame: &mut TrapFrame, handle: fn(u32)) {
    while let Some((id, acknowledgement)) = gic::claim() {
        handle(id);
        gic::complete(acknowledgement);
    }
}

pub use switch::{UserState, reset_user_state};
/// The context switch, and the stack layout a new task starts on.
pub(crate) use switch::{prepare_stack, restore_user_state, save_user_state, switch_to};

/// Install a thread-local segment descriptor: i386's `set_thread_area`, which
/// this architecture has no segments for. Never asked, since no table here
/// maps the call; answered as a full set of slots would be.
pub const fn set_thread_area(_index: Option<usize>, _descriptor: u64) -> Option<usize> {
    None
}

/// Read a thread-local segment descriptor back: none here, as for
/// [`set_thread_area`].
pub const fn thread_area(_index: usize) -> Option<u64> {
    None
}

/// The `FS` or `GS` base `arch_prctl`'s `code` asks for: x86-64's, which
/// this architecture has neither of. Never asked, since no table here maps
/// the call.
pub const fn user_base(_code: u64) -> Option<u64> {
    None
}

/// Permit this processor to touch user pages until [`forbid_user_access`].
///
/// Clears `PSTATE.PAN`. `cpu::permit_user_access` explains why almost nothing
/// needs it.
pub(crate) fn permit_user_access() {
    cpu::permit_user_access();
}

/// Refuse user pages to this processor again.
pub(crate) fn forbid_user_access() {
    cpu::forbid_user_access();
}

/// The vDSO's code: `__kernel_rt_sigreturn` alone, the trampoline a signal
/// handler without `SA_RESTORER` returns through, as Linux's AArch64 vDSO
/// has it -- a `nop` first, which Linux keeps so that an unwinder looking one
/// instruction back from the return address lands in the trampoline, then
/// `mov x8, #139` (`rt_sigreturn`) and `svc #0`. Instruction words, little
/// endian, rather than assembly: the kernel never runs them, a program does
/// wherever the page lands, and nothing in them names an address.
///
/// No clock functions: a C library asking for `__kernel_clock_gettime`
/// finds none and makes the system call, as it did before.
const VDSO_CODE: [u8; 12] = {
    const NOP: u32 = 0xd503_201f;
    const MOV_X8_RT_SIGRETURN: u32 = 0xd280_0000 | (139 << 5) | 8;
    const SVC_0: u32 = 0xd400_0001;
    let [a, b, c, d] = NOP.to_le_bytes();
    let [e, f, g, h] = MOV_X8_RT_SIGRETURN.to_le_bytes();
    let [i, j, k, l] = SVC_0.to_le_bytes();
    [a, b, c, d, e, f, g, h, i, j, k, l]
};

/// What the vDSO exports: the trampoline, after its `nop`.
const VDSO_FUNCTIONS: &[ferrix_vdso::Function<'static>] = &[ferrix_vdso::Function {
    name: ferrix_vdso::SIGRETURN,
    alias: None,
    offset: 4,
}];

/// The vDSO, which here is the signal return trampoline and nothing else.
pub fn vdso_spec() -> Option<ferrix_vdso::Spec<'static>> {
    Some(ferrix_vdso::Spec {
        machine: ferrix_elf::EM_AARCH64,
        code: &VDSO_CODE,
        functions: VDSO_FUNCTIONS,
    })
}

/// The vDSO has no clock functions, so nothing in a program reads the
/// counter through it.
pub fn vdso_can_read_counter() -> bool {
    false
}

/// Whether the lift reads the counter itself, and so is told its rate: when
/// the vDSO can, which it cannot here.
pub fn lift_reads_counter() -> bool {
    vdso_can_read_counter()
}

/// No clock program to check the vDSO with: it has no clock.
pub const USER_VDSO_PROGRAM: &[u8] = &[];

/// A program for the kernel-time checks (`syscall::check`, `L.sched.80` to
/// `L.sched.82`): `calls` `getppid` calls in a loop, then `pages` anonymous
/// pages mapped and each touched once, a page fault each, then a spin of
/// `spins` iterations in user mode, then `exit_group` with `status` -- 98
/// if the `mmap` was refused. Any of the three counts may be zero.
///
/// The last sixteen bytes are the layout every architecture's copy shares,
/// so the check patches them without knowing the instruction set: `calls`,
/// `pages`, `spins` and `status`, little-endian words loaded PC-relative,
/// `????` each as built. The counter of the first two loops lives in a
/// register the kernel keeps across a call.
///
/// ```text
///   ldr w19, calls ; cbz w19, 2f
/// 1: mov x8, #173 ; svc #0 ; subs w19, w19, #1 ; b.ne 1b   ; getppid
/// 2: ldr w19, pages ; cbz w19, 4f
///   mmap(0, pages << 12, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0)
///   cmn x0, #4096 ; b.hs 6f
/// 3: strb w10, [x0] ; add x0, x0, #4096 ; subs w19, w19, #1 ; b.ne 3b
/// 4: ldr w9, spins ; cbz w9, 5f
/// 7: subs w9, w9, #1 ; b.ne 7b
/// 5: exit_group(status)
/// 6: exit_group(98)
/// calls: .word   pages: .word   spins: .word   status: .word
/// ```
///
/// Assembled by the host's GNU cross assembler (`aarch64-linux-gnu-as`) and read back out of the object file.
pub const USER_KERNEL_TIME_PROGRAM: &[u8] = &[
    0x53, 0x04, 0x00, 0x18, 0xb3, 0x00, 0x00, 0x34, 0xa8, 0x15, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x73, 0x06, 0x00, 0x71, 0xa1, 0xff, 0xff, 0x54, 0xb3, 0x03, 0x00, 0x18, 0x13, 0x02, 0x00, 0x34,
    0x00, 0x00, 0x80, 0xd2, 0x61, 0x7e, 0x74, 0xd3, 0x62, 0x00, 0x80, 0xd2, 0x43, 0x04, 0x80, 0xd2,
    0x04, 0x00, 0x80, 0x92, 0x05, 0x00, 0x80, 0xd2, 0xc8, 0x1b, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4,
    0x1f, 0x04, 0x40, 0xb1, 0xa2, 0x01, 0x00, 0x54, 0x2a, 0x00, 0x80, 0x52, 0x0a, 0x00, 0x00, 0x39,
    0x00, 0x04, 0x40, 0x91, 0x73, 0x06, 0x00, 0x71, 0xa1, 0xff, 0xff, 0x54, 0xa9, 0x01, 0x00, 0x18,
    0x69, 0x00, 0x00, 0x34, 0x29, 0x05, 0x00, 0x71, 0xe1, 0xff, 0xff, 0x54, 0xc8, 0x0b, 0x80, 0xd2,
    0x20, 0x01, 0x00, 0x18, 0x01, 0x00, 0x00, 0xd4, 0xc8, 0x0b, 0x80, 0xd2, 0x40, 0x0c, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x00, 0x14, 0x3f, 0x3f, 0x3f, 0x3f, 0x3f, 0x3f, 0x3f, 0x3f,
    0x3f, 0x3f, 0x3f, 0x3f, 0x3f, 0x3f, 0x3f, 0x3f,
];

// What `sched::inspect` reads of a task that is not running (`docs/DEBUG.md`).
pub(crate) mod inspect;

/// This processor's `MPIDR`, whole: for `smt`'s check, which reads its `MT`
/// bit.
pub(crate) fn mpidr() -> u64 {
    cpu::read_mpidr()
}

/// Stage 4's look at how many threads of a core run work: see
/// [`super::arm_common::smt::check::check_arm_smt`].
///
/// # Errors
///
/// Under `smt=off`, a core listing two threads, a malformed table, or no
/// table where `MPIDR.MT` is set.
pub(crate) fn check_smt() -> Result<(), &'static str> {
    super::arm_common::smt::check::check_arm_smt()
}

/// [`install_user_root`] without the speculation decision: a shared process's
/// flip between its two roots (`docs/microkernel/K1.md` §6).
///
/// # Safety
///
/// (TRANSLATE) As [`install_user_root`].
pub(crate) unsafe fn flip_user_root(root: u64, space: u64, _begun: u64, cpu: usize) {
    // SAFETY: (TRANSLATE) the caller's guarantee.
    unsafe { asid::install(root, space, cpu) };
}

/// Whether this architecture's system-call entry has the fast path for `channel_write_read` to take, so
/// that its stage-9 cases, answered by the general path in an image built without it, run here.
pub const FAST_WRITE_READ: bool = false;
