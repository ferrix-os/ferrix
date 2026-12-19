//! RISC-V RV64 in supervisor mode, under an SBI implementation: the port's
//! arch layer (`docs/riscv64.md`).
//!
//! What the kernel needs to come up on one hart is real here: the trap
//! vector, interrupts, the per-CPU register, the counter and timer through
//! the SBI, TLB maintenance, the context switch, the console and power. What
//! programs need -- user entry, signals, system calls -- and the external
//! interrupt controller are not written yet, and every such entry says so by
//! name through [`not_yet`] rather than pretending: a boot that reaches one
//! stops with the name of what it reached.

use core::sync::atomic::{AtomicU64, Ordering};

use ferrix_bootinfo::{Arch, BootView};
use ferrix_linux_abi::nr::{self, Syscall};
use ferrix_linux_abi::types::{self, OpenFlagBits};

use crate::early::{EarlyError, EarlyMemory};
use crate::irq::Report;

pub mod console;
pub mod cpu;
pub mod exception_check;
pub(crate) mod inspect;
pub(crate) mod mmio;
pub mod programs_check;
pub(crate) mod rehome_check;
mod sbi;
mod signal;
mod smp;
pub(super) mod speculation;
pub mod switch;
pub mod trap;

pub use signal::{SIGNAL_RED_ZONE, UserContext, restore_signal_frame, setup_signal_frame};
pub(crate) use smp::{CpuStarter, describe_cpus, hardware_id};
pub use switch::{UserState, reset_user_state};
pub(crate) use switch::{prepare_stack, restore_user_state, save_user_state, switch_to};
pub use trap::{TrapFrame, UserRegs, breakpoint, enter_user, resume_user, system_call};
pub(crate) use trap::{
    advance_past_breakpoint, classify, exception_code, fault_signal, report_trap,
};

/// Stop on something this port has not written yet, naming it.
#[track_caller]
pub(crate) fn not_yet(what: &str) -> ! {
    panic!("riscv64: {what} is not written for this port yet (docs/riscv64.md)")
}

/// Pages of a kernel stack, and the guard pages below each.
pub(crate) const KERNEL_STACK_PAGES: u64 = 8;
/// Unmapped pages below each kernel stack.
pub(crate) const KERNEL_STACK_LOWER_GUARD_PAGES: u64 = 1;
/// No separate stacks for faults taken on a broken stack yet.
pub(crate) const EMERGENCY_STACKS: bool = false;

/// Name for log lines.
pub const NAME: &str = "riscv64";
/// The architecture the boot info names.
pub const ARCH: Arch = Arch::Riscv64;

/// x86-64's selector skips: none here.
pub const fn selector_skips_total() -> Option<[u64; 3]> {
    None
}

/// The generic `stat` layout, as Linux's asm-generic gives RISC-V.
pub const STAT_LAYOUT: super::StatLayout = super::StatLayout::Generic;
/// `struct epoll_event` is 16 bytes on RISC-V, as on every 64-bit
/// architecture but x86-64.
pub const EPOLL_EVENT_BYTES: usize = 16;
/// The descriptor layout: Sv48.
pub(crate) type PageEncoding = ferrix_paging::riscv64::Riscv64;

/// No fast path for `channel_write_read` here.
pub const FAST_WRITE_READ: bool = false;

/// The per-CPU record's address: `tp`, while the hart runs the kernel.
///
/// # Safety
///
/// (SHARED) `address` is this hart's own `PerCpu` record, which lives for as
/// long as the hart runs.
pub(crate) unsafe fn set_cpu_local(address: u64) {
    // SAFETY: (SHARED) the caller's contract.
    unsafe { cpu::write_tp(address) };
}

/// This hart's per-CPU record.
///
/// # Safety
///
/// (SHARED) [`set_cpu_local`] has run on this hart.
pub(crate) unsafe fn cpu_local() -> u64 {
    cpu::read_tp()
}

/// The register [`cpu_local`] reads, as it holds now.
pub(crate) fn cpu_local_register() -> u64 {
    cpu::read_tp()
}

/// The console: the SBI's until a UART driver is written.
pub fn init_console(view: &BootView<'_>, memory: &mut EarlyMemory) -> Result<(), EarlyError> {
    let _ = (view, memory);
    console::init();
    Ok(())
}

/// Install the trap vector.
///
/// # Safety
///
/// (TRAP) the kernel's text is mapped.
pub unsafe fn init_traps() {
    // SAFETY: (TRAP) the caller's contract.
    unsafe { trap::init() };
}

/// Nothing to set up for speculation on the cores this port targets.
pub(crate) fn init_speculation(_view: &BootView<'_>) {
    speculation::init();
}

/// Drop every translation this hart holds.
pub(crate) fn flush_tlb() {
    cpu::flush_tlb();
}

/// `sfence.vma` reaches this hart alone: another hart's is the SBI's remote
/// fence.
pub const TLB_FLUSH_IS_BROADCAST: bool = false;

/// Make a table just written visible to this hart's walker.
pub(crate) fn publish_tables(address: u64) {
    cpu::flush_tlb_page(address);
}

/// Drop this hart's translation of the page at `address`, and every other
/// hart's through the SBI.
pub(crate) fn flush_tlb_page(address: u64) {
    cpu::flush_tlb_page(address);
    if smp::others_started() {
        sbi::remote_sfence_vma(0, u64::MAX, address & !0xFFF, 0x1000);
    }
}

/// Interrupt the hart `hardware_id` names.
pub(crate) fn send_ipi_to(hardware_id: u64) -> Result<(), &'static str> {
    let (mask, base) = (1, hardware_id);
    sbi::send_ipi(mask, base)
}

/// Interrupt every other hart.
pub(crate) fn send_ipi_to_others() -> Result<(), &'static str> {
    crate::sched::trip::count(crate::sched::trip::Count::Ipi);
    smp::send_to_others()
}

/// The Linux number `number` names, as RISC-V's asm-generic table has it.
pub fn decode_syscall(number: usize) -> Option<Syscall> {
    nr::from_aarch64(super::nospec_index(number, nr::AARCH64_END)?)
}

/// `AUDIT_ARCH_RISCV64`.
pub const fn audit_arch(abi: crate::trap::Abi) -> u32 {
    let _ = abi;
    0xC000_00F3
}

/// What a restarted call's first argument goes back to: the argument.
pub const fn syscall_rollback_value(
    abi: crate::trap::Abi,
    number: usize,
    args: &[u64; 6],
) -> isize {
    let _ = (abi, number);
    args[0] as isize
}

/// The ABI an ELF image is built for: this machine's, or none.
pub fn image_abi(_class: ferrix_elf::Class, machine: u16) -> Option<crate::trap::Abi> {
    (machine == ARCH.elf_machine()).then_some(crate::trap::Abi::Native)
}

/// No compatibility ABI on RISC-V.
pub const COMPAT_USER_END: u64 = ferrix_bootinfo::USER_VIRT_END;

/// No compatibility ABI on RISC-V.
pub const fn decode_compat_syscall(_number: usize) -> Option<Syscall> {
    None
}

/// `open`'s flags, as asm-generic numbers them.
pub const OPEN_FLAGS: OpenFlagBits = types::OPEN_FLAGS_GENERIC;

/// The boot checks' programs, which are written per architecture and are not
/// written for this one yet: empty, which the checks that run them refuse.
pub(crate) const BARE_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub(crate) const BARE_SPIN_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub(crate) const BARE_ARGUMENTS_PROGRAM: Option<&[u8]> = None;
/// As [`BARE_PROGRAM`].
pub const USER_TEST_PROGRAM: &[u8] = &[];
/// The status the test program exits with.
pub const USER_TEST_STATUS: i32 = 42;
/// As [`BARE_PROGRAM`].
pub const USER_ARGUMENT_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_FAULT_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_BOOTSTRAP_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_GETUID_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_FORK_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_NAMESPACE_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_INTO_CGROUP_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_OOM_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_MPROTECT_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_COW_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_SHARED_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_THREAD_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_EXITS_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_SYSLOG_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_DETHREAD_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_STOPPED_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_HANDOFF_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_SIGNAL_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_EXEC_PROGRAM: &[u8] = &[];
/// No single-step on RISC-V's supervisor mode.
pub const USER_STEP_PROGRAM: &[u8] = &[];
/// As [`USER_STEP_PROGRAM`].
pub const USER_STEP_STATUS: i32 = 0;
/// As [`BARE_PROGRAM`].
pub const USER_XSTATE_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_SPIN_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_NATIVE_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_RMAP_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_VDSO_PROGRAM: &[u8] = &[];
/// As [`BARE_PROGRAM`].
pub const USER_KERNEL_TIME_PROGRAM: &[u8] = &[];

/// One byte from the console's input, through the kernel's input buffer.
pub fn read_console_byte() -> Option<u8> {
    crate::console::input::read_byte(console::read_byte)
}

/// One byte from the console's port directly.
pub fn take_console_byte() -> Option<u8> {
    console::read_byte()
}

/// The SBI console does not interrupt: no receive interrupt.
pub(crate) const fn console_receive_irq(_view: &BootView<'_>) -> Option<u32> {
    None
}

/// No receive interrupt to enable.
pub(crate) const fn enable_console_receive(_irq: u32) {}

/// No processor random source is asked for (Zkr is not on QEMU's default).
pub const fn hardware_random() -> Option<u64> {
    None
}

/// A framebuffer is normal uncached memory, as on the Arm pair.
pub(crate) const FRAMEBUFFER_FLAGS: ferrix_paging::MapFlags = ferrix_paging::MapFlags {
    device: false,
    uncached: true,
    write_combining: false,
    ..ferrix_paging::MapFlags::KERNEL_DEVICE
};

/// The framebuffer is not lent to programs here.
pub const LENDS_FRAMEBUFFER: bool = false;

/// No firmware entropy is read yet.
pub const fn firmware_entropy(_view: &BootView<'_>, _out: &mut [u8]) -> usize {
    0
}

/// `AT_HWCAP`: the single-letter extensions a program may use, bit per
/// letter, as Linux gives them: I, M, A, F, D and C, the RV64GC a program is
/// built for.
pub const fn user_hwcaps() -> (u64, u64) {
    const fn letter(c: u8) -> u64 {
        1 << (c - b'a')
    }
    (
        letter(b'i') | letter(b'm') | letter(b'a') | letter(b'f') | letter(b'd') | letter(b'c'),
        0,
    )
}

/// `AT_PLATFORM`: none, as Linux gives none on RISC-V.
pub const fn user_platform(abi: crate::trap::Abi) -> Option<&'static [u8]> {
    let _ = abi;
    None
}

/// Nothing to forget about a root before its first use.
pub(crate) fn prepare_user_root(root: u64) {
    let _ = root;
}

/// The `satp` the kernel's own tree runs under, read once at boot: the
/// loader's root, which maps the kernel's half every program's root shares.
static KERNEL_SATP: AtomicU64 = AtomicU64::new(0);

/// Install `root` as this hart's address space.
///
/// # Safety
///
/// (SYSREG) `root` is a root table that maps the kernel's half as the
/// kernel's own does.
pub(crate) unsafe fn install_user_root(root: u64, _space: u64, _begun: u64, _cpu: usize, key: u64) {
    let _ = key;
    // SAFETY: (SYSREG) the caller's contract.
    unsafe {
        cpu::write_satp(ferrix_paging::riscv64::satp(
            ferrix_paging::PhysAddr(root),
            0,
        ))
    };
}

/// As [`install_user_root`], for a switch between two spaces.
///
/// # Safety
///
/// (SYSREG) as [`install_user_root`].
pub(crate) unsafe fn flip_user_root(root: u64, space: u64, begun: u64, cpu: usize) {
    // SAFETY: (SYSREG) the caller's contract.
    unsafe { install_user_root(root, space, begun, cpu, 0) };
}

/// Go back to the kernel's own tree.
///
/// # Safety
///
/// (SYSREG) nothing running on this hart needs the user root's lower half.
pub(crate) unsafe fn uninstall_user_root() {
    let kernel = KERNEL_SATP.load(Ordering::Relaxed);
    if kernel != 0 {
        // SAFETY: (SYSREG) the kernel's own tree maps everything the kernel
        // runs on.
        unsafe { cpu::write_satp(kernel) };
    }
}

/// No record of root writes is kept here.
pub(crate) const fn last_root_write(_logical: usize) -> Option<(u64, u64, bool)> {
    None
}

/// No address-space tags are used yet: every space is ASID 0.
pub(crate) const fn root_tag_now() -> u64 {
    0
}

/// Nothing to check of tags that are not used.
pub(crate) const fn check_root_tags() -> Result<(), &'static str> {
    Ok(())
}

/// No tag slots.
pub(crate) const ROOT_TAG_SLOTS: usize = 0;

/// A shootdown is a full fence on every hart, which reaches every tag.
pub(crate) const SHOOTDOWN_REACHES_EVERY_TAG: bool = true;

/// No software walk of a user address here yet.
pub(crate) const fn user_address_translates(_at: u64) -> bool {
    false
}

/// One tree for both halves, as on x86-64: no separate identity root.
pub(crate) const fn identity_root(_view: &BootView<'_>) -> Option<u64> {
    None
}

/// True while anything the loader identity mapped still translates: zero,
/// or the kernel's own physical address.
pub fn identity_map_live(view: &BootView<'_>) -> bool {
    crate::mm::translate(0).is_some() || crate::mm::translate(view.raw().kernel_phys).is_some()
}

/// Supervisor mode obeys a read-only leaf always.
pub const fn kernel_write_protected() -> bool {
    true
}

/// The lower half's root slots, the identity map's.
const UPPER_HALF_SLOT: usize = 256;

/// Unmap the loader's identity map: the lower half of the one tree.
///
/// # Safety
///
/// (SYSREG) nothing running needs a lower-half address.
pub unsafe fn drop_identity_map(_view: &BootView<'_>) {
    KERNEL_SATP.store(cpu::read_satp(), Ordering::Relaxed);
    crate::mm::clear_root_slots(0..UPPER_HALF_SLOT);
}

/// The frame pointer, for a backtrace.
#[inline(always)]
pub(crate) fn frame_pointer() -> u64 {
    cpu::frame_pointer()
}

/// Power the machine off through the SBI.
pub fn shutdown() -> ! {
    crate::console::announce_power_off();
    crate::console::drain();
    sbi::system_reset(false);
    crate::console::announce_power_off_failed();
    halt()
}

/// Reset the machine through the SBI.
pub fn reset() -> ! {
    crate::console::drain();
    sbi::system_reset(true);
    crate::console::println!("  power    firmware did not reset the machine; powering off");
    shutdown()
}

/// Wait until the console has sent everything: the SBI's console is
/// synchronous.
pub(crate) const fn drain_console() {}

/// Stop this hart for good.
pub fn halt() -> ! {
    cpu::disable_interrupts();
    loop {
        cpu::wfi();
    }
}

/// The timer's rate, from `/cpus/timebase-frequency`.
static TIMEBASE_HZ: AtomicU64 = AtomicU64::new(0);

/// Bring up the timer and the IPI: both the SBI's and both this hart's own
/// interrupt sources, so there is no controller to program before them.
///
/// # Safety
///
/// (TRAP) [`init_traps`] has run.
pub unsafe fn init_interrupts(view: &BootView<'_>) -> Result<Report, &'static str> {
    let tree = crate::discovery::fdt::open(view)?;
    let hz = tree
        .find_node("/cpus")
        .and_then(|cpus| cpus.property("timebase-frequency"))
        .and_then(|property| property.as_u32())
        .ok_or("the device tree gives no /cpus/timebase-frequency")?;
    TIMEBASE_HZ.store(u64::from(hz), Ordering::Relaxed);
    sbi::set_timer(u64::MAX);
    cpu::enable_sources(cpu::SIE_TIMER | cpu::SIE_SOFTWARE);
    Ok(Report {
        counter: "time CSR",
        counter_hz: u64::from(hz),
        controller: "the hart's own (SBI)",
        timer: "SBI timer",
        timer_hz: u64::from(hz),
    })
}

/// The `satp` of the kernel's own tree: what [`drop_identity_map`] read, or
/// the kernel's root before it ran.
pub(super) fn kernel_satp() -> u64 {
    match KERNEL_SATP.load(Ordering::Relaxed) {
        0 => ferrix_paging::riscv64::satp(ferrix_paging::PhysAddr(crate::mm::root_table()), 0),
        kernel => kernel,
    }
}

/// A secondary hart's own interrupt sources, as [`init_interrupts`] brings up
/// the boot hart's: the SBI timer, quiet until armed, and the IPI.
pub(super) fn secondary_interrupts() {
    sbi::set_timer(u64::MAX);
    cpu::enable_sources(cpu::SIE_TIMER | cpu::SIE_SOFTWARE);
}

/// Unmask interrupts on this hart.
pub fn enable_interrupts() {
    cpu::enable_interrupts();
}

/// Mask interrupts on this hart.
pub fn disable_interrupts() {
    cpu::disable_interrupts();
}

/// Wait for an interrupt with interrupts unmasked, the idle loop's wait.
pub fn wait_for_work() {
    // `wfi` wakes on a pending interrupt even while SIE is clear, so the
    // interrupt that ends the wait is taken by the unmask after it rather
    // than lost between the unmask and the wait.
    cpu::wfi();
    cpu::enable_interrupts();
}

/// Whether interrupts are unmasked on this hart.
pub fn interrupts_enabled() -> bool {
    cpu::read_sstatus() & cpu::SSTATUS_SIE != 0
}

/// Nothing to do on going back to serving interrupts.
pub(crate) const fn returned_to_service(_cpu: usize) {}

/// The IPI's number.
pub(crate) const fn ipi_irq() -> u32 {
    trap::IPI_IRQ
}

/// Masking interrupts on this hart, for the generic locks.
#[derive(Debug)]
pub struct Irq;

// SAFETY: (SHARED) `disable` masks every interrupt on this hart and returns the
// `sstatus` it found; `restore` puts back exactly that value's SIE and nothing
// else, so nesting two critical sections cannot unmask halfway out of the
// outer one.
unsafe impl ferrix_sync::IrqControl for Irq {
    fn disable() -> usize {
        let previous = cpu::read_sstatus();
        cpu::disable_interrupts();
        previous as usize
    }

    fn restore(state: usize) {
        // SAFETY: (SYSREG) `state` is an `sstatus` this hart's `disable` read.
        unsafe { cpu::restore_interrupt_mask(state as u64) };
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

/// Wait for an interrupt.
pub fn wait_for_interrupt() {
    cpu::wfi();
}

/// The `time` CSR.
pub fn counter_now() -> u64 {
    cpu::read_time()
}

/// The `time` CSR's rate.
pub fn counter_hz() -> u64 {
    TIMEBASE_HZ.load(Ordering::Relaxed)
}

/// Programs may read `time` where the SBI lets them (`scounteren`); not
/// claimed until programs run here.
pub const fn ring3_reads_counter() -> bool {
    false
}

/// The cheap counter is the clock itself.
pub(crate) const fn cheap_counter_is_clock() -> bool {
    true
}

/// The cheap counter: `time`.
pub(crate) fn cheap_counter() -> u64 {
    cpu::read_time()
}

/// Raise this hart's timer interrupt `nanos` from now.
pub(crate) fn timer_arm(nanos: u64) {
    let hz = counter_hz();
    let ticks = u128::from(nanos) * u128::from(hz) / 1_000_000_000;
    let at = cpu::read_time().saturating_add(u64::try_from(ticks).unwrap_or(u64::MAX));
    sbi::set_timer(at);
}

/// Put the timer away.
pub(crate) fn timer_disarm() {
    sbi::set_timer(u64::MAX);
}

/// Put away a timer that has fired: the SBI's set clears the pending bit.
pub(crate) fn timer_disarm_fired() {
    sbi::set_timer(u64::MAX);
}

/// The timer's number.
pub(crate) const fn timer_irq() -> u32 {
    trap::TIMER_IRQ
}

/// No MSIs without an interrupt controller driver.
pub fn msi_allocate(_device: u32) -> Result<crate::irq::Msi, &'static str> {
    Err("MSIs need the external interrupt controller, not written for RISC-V yet")
}

/// No MSI doorbell.
pub(crate) const fn msi_doorbell() -> Option<u64> {
    None
}

/// Nothing to check of the machine yet.
pub const fn check_machine() -> Result<(), &'static str> {
    Ok(())
}

/// No distributor: the timer and IPI are the hart's own.
pub fn check_distributor() -> Result<super::DistributorCheck, &'static str> {
    Ok(super::DistributorCheck {
        lines: None,
        rounds: 0,
        lost: 0,
        skipped: Some("no interrupt distributor driver on RISC-V yet"),
    })
}

/// Mask a controller line: no controller driver yet.
pub(crate) fn mask_interrupt(number: u32) -> Result<(), &'static str> {
    match number {
        trap::TIMER_IRQ | trap::IPI_IRQ => Ok(()),
        _ => Err("the external interrupt controller is not written for RISC-V yet"),
    }
}

/// Unmask a controller line: no controller driver yet.
pub(crate) fn unmask_interrupt(number: u32) -> Result<(), &'static str> {
    match number {
        trap::TIMER_IRQ | trap::IPI_IRQ => Ok(()),
        _ => Err("the external interrupt controller is not written for RISC-V yet"),
    }
}

/// Serve the interrupt `frame` was taken for, by its cause.
pub(crate) fn service_interrupts(frame: &mut TrapFrame, handle: fn(u32)) {
    match frame.scause & !(1 << 63) {
        trap::INTERRUPT_TIMER => handle(trap::TIMER_IRQ),
        trap::INTERRUPT_SOFTWARE => {
            cpu::clear_software_pending();
            handle(trap::IPI_IRQ);
        }
        _ => not_yet("serving an external interrupt"),
    }
}

/// No `set_thread_area` on RISC-V: programs set `tp` themselves.
pub const fn set_thread_area(_index: Option<usize>, _descriptor: u64) -> Option<usize> {
    None
}

/// As [`set_thread_area`].
pub const fn thread_area(_index: usize) -> Option<u64> {
    None
}

/// No user base to choose.
pub const fn user_base(_code: u64) -> Option<u64> {
    None
}

/// Supervisor mode may touch user pages.
pub(crate) fn permit_user_access() {
    cpu::permit_user_access();
}

/// Supervisor mode may not touch user pages.
pub(crate) fn forbid_user_access() {
    cpu::forbid_user_access();
}

/// Watchdogs are board support (`crate::hw_watchdog`); none on this port's
/// machines yet.
pub const fn init_watchdogs(_tree: &ferrix_fdt::Fdt<'_>) {}

/// As [`init_watchdogs`].
pub const fn start_watchdogs() {}

/// No vDSO yet.
pub const fn vdso_spec() -> Option<ferrix_vdso::Spec<'static>> {
    None
}

/// As [`vdso_spec`].
pub const fn vdso_can_read_counter() -> bool {
    false
}

/// The hardware identifier the Arm ports call MPIDR: the hart id.
pub(crate) fn mpidr() -> u64 {
    hardware_id()
}

/// No SMT to check.
pub(crate) const fn check_smt() -> Result<(), &'static str> {
    Ok(())
}

/// The stack checks' entry, not written for this port.
pub(crate) const fn check_stack_entry() -> Result<(), &'static str> {
    Ok(())
}

/// Order this hart's memory accesses before a device's.
pub fn dma_barrier() {
    cpu::fence();
}

/// Caches are coherent with devices on the machines this port targets:
/// a fence orders, and there is nothing to clean.
pub fn clean_for_device(_start: u64, _len: u64) {
    cpu::fence();
}

/// As [`clean_for_device`].
pub fn flush_for_device(_start: u64, _len: u64) {
    cpu::fence();
}

/// As [`clean_for_device`], for the table walker.
pub(crate) fn clean_for_walker(_start: u64, _len: u64) {
    cpu::fence();
}

/// As [`clean_for_device`], before a reset.
pub(crate) fn write_back_for_reset(_start: u64, _len: u64) {
    cpu::fence();
}

/// Make code just written visible to this hart's fetches.
pub fn sync_instructions(_start: u64, _len: u64) {
    cpu::fence_i();
}

pub(crate) use inspect::{SWITCH_FRAME, entry_frame};
