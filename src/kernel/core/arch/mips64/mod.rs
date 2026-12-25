//! MIPS64 release 1, little-endian: one processor with a software-filled
//! translation buffer, such as Cambridge's BERI (`docs/mips64.md`).
//!
//! The first boot's layer: the kernel comes up and its timer, exceptions and
//! task switches work. What a program needs is written where it is short, and
//! none has run on it.

pub mod console;
pub mod cpu;
pub mod exception_check;
pub(crate) mod inspect;
pub(crate) mod mmio;
pub mod programs_check;
pub(crate) mod rehome_check;
mod signal;
mod smp;
pub(super) mod speculation;
pub mod switch;
mod timer;
pub mod trap;

use ferrix_bootinfo::{Arch, BootView, is_user_address};
use ferrix_linux_abi::nr::Syscall;
use ferrix_linux_abi::types::{self, OpenFlagBits};
use ferrix_paging::mips64::{KERNEL_ROOT, USER_ROOT, VECTORS, XKPHYS};

use crate::early::{EarlyError, EarlyMemory};
use crate::irq::Report;

pub use signal::{SIGNAL_RED_ZONE, UserContext, restore_signal_frame, setup_signal_frame};
pub(crate) use smp::{CpuStarter, describe_cpus, hardware_id};
pub use switch::{UserState, reset_user_state};
pub(crate) use switch::{prepare_stack, restore_user_state, save_user_state, switch_to};
pub use trap::{TrapFrame, UserRegs, breakpoint, enter_user, resume_user};
pub(crate) use trap::{
    advance_past_breakpoint, classify, exception_code, fault_signal, report_trap, system_call,
};

/// Pages in a kernel stack.
pub(crate) const KERNEL_STACK_PAGES: u64 = 8;
/// Unmapped pages below one.
pub(crate) const KERNEL_STACK_LOWER_GUARD_PAGES: u64 = 1;
/// The generic per-processor emergency stacks are not used: `trap` has its own.
pub(crate) const EMERGENCY_STACKS: bool = false;
/// The stack entry's boot check: not written for this port.
pub(crate) const fn check_stack_entry() -> Result<(), &'static str> {
    Ok(())
}
/// The architecture's name.
pub const NAME: &str = "mips64";
/// The architecture's number in the hand-off.
pub const ARCH: Arch = Arch::Mips64;
/// x86's alone.
pub const fn selector_skips_total() -> Option<[u64; 3]> {
    None
}
/// Linux programs are not served, so these three describe nothing yet.
pub const STAT_LAYOUT: super::StatLayout = super::StatLayout::Stat64;
/// As [`STAT_LAYOUT`].
pub const EPOLL_EVENT_BYTES: usize = 16;
/// As [`STAT_LAYOUT`].
pub const OPEN_FLAGS: OpenFlagBits = types::OPEN_FLAGS_ARM;
/// How page tables are encoded.
pub(crate) type PageEncoding = ferrix_paging::mips64::Mips64;
// CHECKS-ONLY: object/fast_path_check.rs; home: in crate
/// No channel fast path.
pub const FAST_WRITE_READ: bool = false;
#[cfg(ferrix_schedule = "windows")]
compile_error!("schedule=windows is not built for MIPS64: x86-64 and AArch64 only (K9 §4)");

/// Name this processor's record.
///
/// # Safety
///
/// (ENTRY) `address` is the record's, or zero.
pub(crate) unsafe fn set_cpu_local(address: u64) {
    // SAFETY: (SHARED) the caller's guarantee.
    unsafe { cpu::write_cpu_local(address) };
}
/// This processor's record.
///
/// # Safety
///
/// (ENTRY) None is needed here; other architectures need one installed.
pub(crate) unsafe fn cpu_local() -> u64 {
    cpu::read_cpu_local()
}
/// This processor's record, for a report.
pub(crate) fn cpu_local_register() -> u64 {
    cpu::read_cpu_local()
}
/// Use the serial port the device tree names.
pub fn init_console(view: &BootView<'_>, _memory: &mut EarlyMemory) -> Result<(), EarlyError> {
    let tree = crate::discovery::fdt::open(view).map_err(|_| EarlyError::NoConsole)?;
    console::init(&tree)
}
/// Install the exception entry.
///
/// # Safety
///
/// (ENTRY) Once, on the boot processor, before interrupts are let in.
pub unsafe fn init_traps() {
    // SAFETY: (ENTRY) the caller's guarantee.
    unsafe { trap::init() };
}
/// Decide the side-channel defences.
pub(crate) fn init_speculation(_view: &BootView<'_>) {
    speculation::init();
}
/// Drop every translation.
pub(crate) fn flush_tlb() {
    cpu::flush_tlb();
}
/// One processor, so a flush here reaches all of them.
pub const TLB_FLUSH_IS_BROADCAST: bool = true;
/// Make page table writes seen.
pub(crate) fn publish_tables(address: u64) {
    flush_tlb_page(address);
}
/// Drop the translation of `address`.
pub(crate) fn flush_tlb_page(address: u64) {
    cpu::flush_tlb_page(address);
}
/// There is nobody to interrupt.
pub(crate) const fn send_ipi_to(_hardware_id: u64) -> Result<(), &'static str> {
    Ok(())
}
/// There is nobody to interrupt.
pub(crate) const fn send_ipi_to_others() -> Result<(), &'static str> {
    Ok(())
}
/// The first software interrupt, which nothing raises.
pub(crate) const fn ipi_irq() -> u32 {
    0
}
/// No Linux system call is decoded on this port.
pub const fn decode_syscall(_number: usize) -> Option<Syscall> {
    None
}
/// As [`decode_syscall`].
pub const fn decode_compat_syscall(_number: usize) -> Option<Syscall> {
    None
}
/// `AUDIT_ARCH_MIPSEL64`.
pub const fn audit_arch(abi: crate::trap::Abi) -> u32 {
    let _ = abi;
    0xC000_0008
}
// CHECKS-ONLY: syscall/seccomp_check.rs, trap/rehome_check.rs; home: in crate
/// What `v0` held when the call was made: its number.
pub const fn syscall_rollback_value(
    abi: crate::trap::Abi,
    number: usize,
    args: &[u64; 6],
) -> isize {
    let _ = (abi, args);
    number as isize
}
/// The ABI of an image for `machine`.
pub fn image_abi(_class: ferrix_elf::Class, machine: u16) -> Option<crate::trap::Abi> {
    (machine == ARCH.elf_machine()).then_some(crate::trap::Abi::Native)
}
/// There is no second word width.
pub const COMPAT_USER_END: u64 = ferrix_bootinfo::USER_VIRT_END;

// The checks' user programs. None is written for this port, and nothing runs
// one in a kernel built with `checks=off`.
// CHECKS-ONLY: fs/mmap_check.rs, user/rmap_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_RMAP_PROGRAM: &[u8] = &[];
#[allow(missing_docs, reason = "each is documented where it is written")]
pub(crate) const BARE_PROGRAM: &[u8] = &[];
#[allow(missing_docs, reason = "each is documented where it is written")]
pub(crate) const BARE_SPIN_PROGRAM: &[u8] = &[];
#[allow(missing_docs, reason = "each is documented where it is written")]
pub(crate) const BARE_EXIT_PROGRAM: &[u8] = &[];
#[allow(missing_docs, reason = "each is documented where it is written")]
pub(crate) const BARE_ARGUMENTS_PROGRAM: Option<&[u8]> = None;
// CHECKS-ONLY: fs/exec_check.rs, syscall/check.rs, syscall/init_calls_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_TEST_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: fs/namespace_check.rs, fs/pidns_check.rs, syscall/check.rs, object/check.rs, object/exception_check.rs, object/sender_check.rs, syscall/build_check.rs, syscall/native_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_ARGUMENT_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs, object/check.rs, object/exception_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_FAULT_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/init_calls_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_BOOTSTRAP_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: fs/cgroupfs/creator_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_GETUID_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_FORK_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_NAMESPACE_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: fs/cgroupfs/delegation_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_INTO_CGROUP_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: fs/cgroupfs/oom_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_OOM_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_MPROTECT_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs, syscall/bare_side_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_COW_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_SHARED_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_THREAD_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_EXITS_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_SYSLOG_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_DETHREAD_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: fs/cgroupfs/cpu_check.rs, fs/cgroupfs/freeze_check.rs, syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_STOPPED_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_HANDOFF_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_SIGNAL_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs, syscall/init_calls_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_EXEC_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: stages_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_STEP_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_XSTATE_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs, object/check.rs, object/space_check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_SPIN_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: object/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_NATIVE_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: syscall/check.rs; home: super
#[allow(missing_docs, reason = "each is documented where it is written")]
pub const USER_KERNEL_TIME_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: fs/exec_check.rs, syscall/check.rs; home: super
/// What the test program would exit with.
pub const USER_TEST_STATUS: i32 = 42;
// CHECKS-ONLY: stages_check.rs; home: super
/// What the step program would exit with.
pub const USER_STEP_STATUS: i32 = 42;
// CHECKS-ONLY: syscall/vdso_check.rs; home: super
/// No vDSO.
pub const USER_VDSO_PROGRAM: &[u8] = &[];

/// A byte typed at the console, through its queue.
pub fn read_console_byte() -> Option<u8> {
    crate::console::input::read_byte(console::read_byte)
}
// CHECKS-ONLY: iommu/domain_check.rs; home: in crate
/// A byte typed at the console, from the port.
pub fn take_console_byte() -> Option<u8> {
    console::read_byte()
}
/// The console's interrupt line.
pub(crate) fn console_receive_irq(view: &BootView<'_>) -> Option<u32> {
    let tree = crate::discovery::fdt::open(view).ok()?;
    console::receive_interrupt(&tree)
}
/// Let it in.
pub(crate) fn enable_console_receive(irq: u32) {
    set_line(irq, true);
    console::enable_receive_interrupt();
}
/// Wait for the console's last byte to leave.
pub(crate) fn drain_console() {
    console::drain();
}
/// The processor has no source of randomness.
pub const fn hardware_random() -> Option<u64> {
    None
}
/// How a framebuffer is mapped.
pub(crate) const FRAMEBUFFER_FLAGS: ferrix_paging::MapFlags = ferrix_paging::MapFlags {
    device: false,
    uncached: true,
    write_combining: false,
    ..ferrix_paging::MapFlags::KERNEL_DEVICE
};
/// No program is given one.
pub const LENDS_FRAMEBUFFER: bool = false;
/// No firmware is asked for randomness.
pub const fn firmware_entropy(_view: &BootView<'_>, _out: &mut [u8]) -> usize {
    0
}
/// No Linux program asks.
pub const fn user_hwcaps() -> (u64, u64) {
    (0, 0)
}
/// As [`user_hwcaps`].
pub const fn user_platform(abi: crate::trap::Abi) -> Option<&'static [u8]> {
    let _ = abi;
    None
}

mod tags;

/// Name the root for the lower half, and the tag its translations get.
///
/// # Safety
///
/// (TRANSLATE) `root` is a live root, and `tag` is no other root's.
unsafe fn write_user_root(root: u64, tag: u64) {
    let status = cpu::disable_interrupts();
    // SAFETY: (TRANSLATE) a live root the caller installs, by its address in the
    // unmapped segment, as the refill code follows it.
    unsafe { cpu::write_slot(USER_ROOT, XKPHYS | root) };
    // SAFETY: (TRANSLATE) interrupts are masked, and the root was just named.
    unsafe { cpu::write_tag(tag) };
    cpu::restore_interrupts(status);
}
/// A root whose descriptors are all holes.
#[repr(C, align(4096))]
struct EmptyRoot([u64; 512]);
static EMPTY_ROOT: EmptyRoot = EmptyRoot([0; 512]);
/// Name the empty root for the lower half. The image is not in the unmapped
/// segment, so its physical address comes from the kernel's own tables.
fn write_no_user_root() {
    if let Some(root) = crate::mm::translate(EMPTY_ROOT.0.as_ptr().addr() as u64) {
        // SAFETY: (TRANSLATE) the empty root lives for ever, and tag 0 is its own.
        unsafe { write_user_root(root, 0) };
    }
}
/// Before a root is first installed.
pub(crate) fn prepare_user_root(root: u64) {
    crate::arch::speculation::forget_root(root);
}
/// Install a program's address space.
///
/// # Safety
///
/// (TRANSLATE) `root` is a live root table, and stays one until the next.
pub(crate) unsafe fn install_user_root(root: u64, space: u64, begun: u64, cpu: usize, key: u64) {
    // SAFETY: (TRANSLATE) the caller's guarantee.
    unsafe { flip_user_root(root, space, begun, cpu) };
    crate::arch::speculation::entered_space(key);
}
/// Change the root under the running program.
///
/// # Safety
///
/// (TRANSLATE) As [`install_user_root`].
pub(crate) unsafe fn flip_user_root(root: u64, space: u64, begun: u64, _cpu: usize) {
    let tag = tags::for_space(root, space, begun);
    // SAFETY: (TRANSLATE) the caller's guarantee, and `for_space` gives a tag once.
    unsafe { write_user_root(root, tag) };
}
/// Leave no program's address space installed.
///
/// # Safety
///
/// (TRANSLATE) Nothing after this reaches the lower half.
pub(crate) unsafe fn uninstall_user_root() {
    write_no_user_root();
}
/// The record `tags` keeps is not in the form the checks read, so none is
/// offered to them.
pub(crate) const fn last_root_write(_logical: usize) -> Option<(u64, u64, bool)> {
    None
}
/// As [`last_root_write`].
pub(crate) const fn root_tag_now() -> u64 {
    0
}
/// As [`last_root_write`].
pub(crate) const fn check_root_tags() -> Result<(), &'static str> {
    Ok(())
}
/// As [`last_root_write`].
pub(crate) const ROOT_TAG_SLOTS: usize = 0;
/// As [`last_root_write`].
pub(crate) const SHOOTDOWN_REACHES_EVERY_TAG: bool = true;
/// Not asked of the hardware here.
pub(crate) const fn user_address_translates(_at: u64) -> bool {
    false
}
/// The loader runs in the unmapped segment, so it makes no identity map.
pub(crate) const fn identity_root(_view: &BootView<'_>) -> Option<u64> {
    None
}
/// As [`identity_root`].
pub const fn identity_map_live(_view: &BootView<'_>) -> bool {
    false
}
/// Drop what the loader left translated below the split.
///
/// # Safety
///
/// (TRANSLATE) As the other architectures': nothing uses it any more.
pub unsafe fn drop_identity_map(_view: &BootView<'_>) {
    write_no_user_root();
}
/// A read-only page is read only to the kernel too, seen through its own
/// translation. The direct map is no translation, and everything in it can be
/// written (`docs/mips64.md`).
pub const fn kernel_write_protected() -> bool {
    true
}
/// The end of the frame chain: this ABI's frames are no chain to follow.
#[inline(always)]
pub(crate) const fn frame_pointer() -> u64 {
    0
}

/// Stop for good: the port reaches no power switch.
pub fn shutdown() -> ! {
    crate::console::announce_power_off();
    crate::console::drain();
    crate::console::announce_power_off_failed();
    halt()
}
/// As [`shutdown`].
pub fn reset() -> ! {
    crate::console::drain();
    crate::console::println!("  power    this port cannot reset the machine; stopping");
    shutdown()
}
/// Stop, interrupts masked.
pub fn halt() -> ! {
    let _ = cpu::disable_interrupts();
    loop {
        cpu::wait();
    }
}

/// Let line `number` interrupt, or not, here and in every return.
fn set_line(number: u32, on: bool) {
    let status = cpu::disable_interrupts();
    let bit = 1_u64 << (8 + number);
    let lines = cpu::read_slot(cpu::LINES);
    let lines = if on { lines | bit } else { lines & !bit };
    // SAFETY: (SYSREG) bits of `Status.IM` and no others.
    unsafe { cpu::write_slot(cpu::LINES, lines) };
    let masked = cpu::read_status() & !cpu::STATUS_IM;
    // SAFETY: (SYSREG) only the interrupt lines change.
    unsafe { cpu::write_status(masked | lines as u32) };
    cpu::restore_interrupts(status);
}
/// Start the timer and let it interrupt.
///
/// # Safety
///
/// (ENTRY) Once, on the boot processor, after [`init_traps`].
pub unsafe fn init_interrupts(view: &BootView<'_>) -> Result<Report, &'static str> {
    let tree = crate::discovery::fdt::open(view)?;
    timer::init(&tree)?;
    set_line(timer::IRQ, true);
    Ok(Report {
        counter: "CP0 Count",
        counter_hz: timer::counter_hz(),
        controller: "the processor's eight lines",
        timer: "CP0 Compare",
        timer_hz: timer::counter_hz(),
    })
}
/// Let interrupts in.
pub fn enable_interrupts() {
    cpu::enable_interrupts();
}
/// Keep interrupts out.
pub fn disable_interrupts() {
    let _ = cpu::disable_interrupts();
}
// CHECKS-ONLY: stages_check.rs; home: in crate
/// Let interrupts in and sleep until one has been taken.
pub fn wait_for_work() {
    trap::idle();
}
// CHECKS-ONLY: syscall/seccomp/user_dispatch_check.rs, sched/check.rs; home: in crate
/// Whether interrupts are let in.
pub fn interrupts_enabled() -> bool {
    cpu::read_status() & (cpu::STATUS_IE | cpu::STATUS_EXL) == cpu::STATUS_IE
}
// CHECKS-ONLY: stages_check.rs; home: in crate
/// Wait for an interrupt.
pub fn wait_for_interrupt() {
    if interrupts_enabled() {
        cpu::wait();
    }
}
/// Nothing is owed after a service.
pub(crate) const fn returned_to_service(_cpu: usize) {}

/// Masking interrupts, for a lock.
#[derive(Debug)]
pub struct Irq;

// SAFETY: (SHARED) `disable_interrupts` masks every interrupt this processor takes, and
// `restore` lets them in only if they were.
unsafe impl ferrix_sync::IrqControl for Irq {
    fn disable() -> usize {
        cpu::disable_interrupts() as usize
    }
    fn restore(state: usize) {
        cpu::restore_interrupts(state as u32);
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

/// The counter.
pub fn counter_now() -> u64 {
    timer::counter_now()
}
/// Its frequency.
pub fn counter_hz() -> u64 {
    timer::counter_hz()
}
// CHECKS-ONLY: interfaces/block_ring/hop_check.rs; home: in crate
/// A program cannot: `rdhwr` is not enabled, and would read 32 bits.
pub const fn ring3_reads_counter() -> bool {
    false
}
/// The cheap counter is the counter.
pub(crate) const fn cheap_counter_is_clock() -> bool {
    true
}
/// The counter.
pub(crate) fn cheap_counter() -> u64 {
    timer::counter_now()
}
/// Not here: the port keeps the shared path, which no measurement has asked it
/// to leave.
#[cfg(not(ferrix_schedule = "windows"))]
pub(crate) const fn timer_is_register() -> bool {
    false
}
/// Interrupt in `nanos`.
pub(crate) fn timer_arm(nanos: u64) {
    timer::arm(nanos);
}
/// Do not interrupt.
pub(crate) fn timer_disarm() {
    timer::disarm();
}
/// Clear the interrupt just taken.
pub(crate) fn timer_disarm_fired() {
    timer::disarm();
}
/// The timer's line.
pub(crate) const fn timer_irq() -> u32 {
    timer::IRQ
}
/// There are no message-signalled interrupts.
pub const fn msi_allocate(_device: u32) -> Result<crate::irq::Msi, &'static str> {
    Err("this port has no message-signalled interrupts")
}
/// There are no message-signalled interrupts.
pub(crate) const MSI_KNOWS_SEGMENT: bool = false;
/// As [`msi_allocate`].
pub(crate) const fn msi_doorbell() -> Option<u64> {
    None
}
/// The machine's own boot check: nothing to ask yet.
pub const fn check_machine() -> Result<(), &'static str> {
    Ok(())
}
/// No distributor: the lines go straight to the processor.
pub const fn check_distributor() -> Result<super::DistributorCheck, &'static str> {
    Ok(super::DistributorCheck {
        lines: None,
        rounds: 0,
        lost: 0,
        skipped: Some("MIPS64 has no interrupt distributor"),
    })
}
/// Mask a line.
pub(crate) fn mask_interrupt(number: u32) -> Result<(), &'static str> {
    if number > timer::IRQ {
        return Err("not a line the processor has");
    }
    set_line(number, false);
    Ok(())
}
/// Unmask a line.
pub(crate) fn unmask_interrupt(number: u32) -> Result<(), &'static str> {
    if number > timer::IRQ {
        return Err("not a line the processor has");
    }
    set_line(number, true);
    Ok(())
}
/// Hand every raised and unmasked line to `handle`, the timer's first.
pub(crate) fn service_interrupts(_frame: &mut TrapFrame, handle: fn(u32)) {
    loop {
        let raised = (cpu::read_cause() & cpu::read_slot(cpu::LINES) as u32 & cpu::STATUS_IM) >> 8;
        let Some(line) = raised.checked_ilog2() else {
            return;
        };
        handle(line);
    }
}

/// x86's alone.
pub const fn set_thread_area(_index: Option<usize>, _descriptor: u64) -> Option<usize> {
    None
}
/// x86's alone.
pub const fn thread_area(_index: usize) -> Option<u64> {
    None
}
/// x86's alone.
pub const fn user_base(_code: u64) -> Option<u64> {
    None
}
/// The kernel reaches user memory whenever it is mapped: nothing to open.
pub(crate) const fn permit_user_access() {}
/// As [`permit_user_access`].
pub(crate) const fn forbid_user_access() {}
/// No watchdog.
pub const fn init_watchdogs(_tree: &ferrix_fdt::Fdt<'_>) {}
/// No watchdog.
pub const fn start_watchdogs() {}
/// No vDSO.
pub const fn vdso_spec() -> Option<ferrix_vdso::Spec<'static>> {
    None
}
/// No vDSO.
pub const fn vdso_can_read_counter() -> bool {
    false
}
/// No vDSO.
pub const fn lift_reads_counter() -> bool {
    false
}
/// No signal page.
pub const fn sigpage_code() -> Option<&'static [u8]> {
    None
}
/// Nothing to check.
pub(crate) const fn check_user_counter() -> Result<(), &'static str> {
    Ok(())
}
/// Arm's affinity register, which there is none of.
pub(crate) const fn mpidr() -> u64 {
    0
}
/// One thread on one core.
pub(crate) const fn check_smt() -> Result<(), &'static str> {
    Ok(())
}
/// Order memory before a device looks.
pub fn dma_barrier() {
    cpu::sync();
}
/// Write a buffer back for a device.
pub fn clean_for_device(start: u64, len: u64) {
    cpu::write_back(start, len);
}
/// Write a buffer back and forget it.
pub fn flush_for_device(start: u64, len: u64) {
    cpu::write_back(start, len);
}
/// The refill code reads tables through the cache, as they are written.
pub(crate) fn clean_for_walker(_start: u64, _len: u64) {
    cpu::sync();
}
/// Write memory back before a reset.
pub(crate) fn write_back_for_reset(start: u64, len: u64) {
    cpu::write_back(start, len);
}
/// Make written instructions the ones fetched.
pub fn sync_instructions(start: u64, len: u64) {
    cpu::sync_instructions(start, len);
}
/// The root the kernel runs on, for a report.
pub(crate) fn kernel_root() -> u64 {
    cpu::read_slot(KERNEL_ROOT) & !XKPHYS
}

const _: () = assert!(
    !is_user_address(VECTORS),
    "a program must not reach the vector page"
);
