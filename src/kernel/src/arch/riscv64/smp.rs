//! Harts on RISC-V: the list from the device tree's `/cpus`, each `reg` a hart
//! id, and starting one through the SBI's hart state management.
//!
//! Supervisor mode cannot read its own hart id (`mhartid` is machine mode's).
//! The boot hart's is the first the tree lists that is enabled, which is the
//! hart QEMU's `virt` boots on with OpenSBI's default; a secondary is told its
//! own by the SBI in `a0` when it starts, and checks it against the record it
//! was started with before it installs that record. After that a hart's id is
//! its record's: there is no other register to ask.
//!
//! # Starting one
//!
//! `sbi_hart_start` starts a hart at a physical address, in supervisor mode,
//! with translation off, its id in `a0` and one word in `a1`. As on AArch64
//! the first instructions run at an address that means something only with
//! translation off, so they sit on a page mapped at its own physical address
//! too. RISC-V has one root per hart where AArch64 has two, so the tree the
//! entry installs is a copy of the kernel's root, its upper half the kernel's
//! own entries and its lower half the identity map of that page alone; the
//! hart moves to the kernel's own root as soon as it runs in the upper half,
//! and the copy is freed once every hart has left it.
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ferrix_bootinfo::{BootView, PAGE_SIZE};
use ferrix_paging::MapFlags;

use super::{cpu, sbi};
use crate::smp::Described;

/// The boot hart's id, once [`describe_cpus`] has read it.
static BOOT_HART: AtomicU64 = AtomicU64::new(0);
/// Whether any other hart has been started.
static OTHERS: AtomicBool = AtomicBool::new(false);

/// This hart's id: its per-CPU record's once it has one, the boot hart's
/// before (see the module's comment).
pub(crate) fn hardware_id() -> u64 {
    crate::smp::this_cpu().map_or_else(|| BOOT_HART.load(Ordering::Relaxed), |me| me.hardware_id)
}

/// Whether harts other than the boot hart run.
pub(crate) fn others_started() -> bool {
    OTHERS.load(Ordering::Relaxed)
}

/// Interrupt every hart but this one.
pub(crate) fn send_to_others() -> Result<(), &'static str> {
    if !others_started() {
        return Ok(());
    }
    // Every hart, then this one's own interrupt cleared: the SBI has no
    // "all but me".
    sbi::send_ipi(0, u64::MAX)?;
    cpu::clear_software_pending();
    Ok(())
}

/// Which of `ids` this is: `/chosen/boot-hartid`, which EDK2 writes as
/// RISC-V Linux's EFI stub reads it, else the one hart of them the SBI says is
/// started -- the boot hart is the only one running at stage 4 -- else the
/// first. OpenSBI starts on whichever hart wins its lottery, so the first is
/// only a guess.
fn boot_hart(tree: &ferrix_fdt::Fdt<'_>, ids: &[u64]) -> Option<u64> {
    let chosen = tree
        .find_node("/chosen")
        .and_then(|chosen| chosen.property("boot-hartid"))
        .and_then(|property| {
            property
                .as_u64()
                .or_else(|| property.as_u32().map(u64::from))
        });
    if let Some(hart) = chosen.filter(|hart| ids.contains(hart)) {
        return Some(hart);
    }
    let mut started = ids
        .iter()
        .copied()
        .filter(|&hart| sbi::hart_status(hart) == Some(0));
    if let (Some(only), None) = (started.next(), started.next()) {
        return Some(only);
    }
    ids.first().copied()
}

/// The harts the device tree lists, the boot hart first.
pub(crate) fn describe_cpus(view: &BootView<'_>) -> Result<Described, &'static str> {
    let tree = crate::discovery::fdt::open(view)?;
    let cpus = tree
        .find_node("/cpus")
        .ok_or("the device tree has no /cpus node")?;
    let mut ids = Vec::new();
    for node in tree.nodes() {
        let is_cpu = node
            .property("device_type")
            .and_then(|property| property.as_str())
            == Some("cpu");
        let off = node
            .property("status")
            .and_then(|status| status.as_str())
            .is_some_and(|status| status != "okay" && status != "ok");
        if !is_cpu || off {
            continue;
        }
        if let Some(region) = node.reg().next() {
            // FATAL-ALLOC: boot only: stage 4 lists the processors firmware describes, once.
            ids.push(region.address);
        }
    }
    let _ = cpus;
    let boot = boot_hart(&tree, &ids).ok_or("the device tree lists no enabled hart")?;
    // The boot hart first, as `Described` wants it.
    ids.retain(|&id| id != boot);
    // FATAL-ALLOC: boot only: stage 4 lists the processors firmware describes, once.
    ids.insert(0, boot);
    BOOT_HART.store(boot, Ordering::Relaxed);
    Ok(Described {
        id_name: "hart",
        boot,
        ids,
        parked: Vec::new(),
    })
}

// The entry sequence. `a0` is this hart's id, `a1` the physical address of a
// `StartBlock`, and translation is off. All four words are loaded before
// `satp` is written: after it `a1` is a physical address the bring-up tree
// does not map, since its lower half holds this page and nothing else. The
// hart's id goes on in `a0` and its record in `a1`, to `secondary_start`.
core::arch::global_asm!(
    r#"
.section .text
.balign 4096
.globl ferrix_secondary_entry
ferrix_secondary_entry:
    ld   t0, 0(a1)
    ld   sp, 8(a1)
    ld   t1, 16(a1)
    ld   a1, 24(a1)
    li   tp, 0
    sfence.vma
    csrw satp, t0
    sfence.vma
    li   s0, 0
    li   ra, 0
    jr   t1
.globl ferrix_secondary_entry_end
ferrix_secondary_entry_end:
"#
);

unsafe extern "C" {
    /// Where the SBI starts a secondary hart, by its physical address.
    static ferrix_secondary_entry: [u8; 0];
    /// One past the entry sequence's last instruction.
    static ferrix_secondary_entry_end: [u8; 0];
}

/// What a starting hart reads, with translation off, to turn it on.
///
/// Field order is the assembly's, which loads these at fixed offsets.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct StartBlock {
    /// The bring-up tree, as `satp` takes it.
    satp: u64,
    /// The new hart's kernel stack.
    stack_top: u64,
    /// Where to go once translation is on: [`secondary_start`], by virtual
    /// address.
    entry: u64,
    /// Its second argument: the new hart's per-CPU record.
    argument: u64,
}

const _: () = assert!(
    size_of::<StartBlock>() == 32,
    "the entry sequence loads exactly four words from the start block"
);

/// Entries in a root table, and the first of its upper half, the kernel's.
const ROOT_ENTRIES: usize = 512;
/// The first root slot of the kernel's half.
const KERNEL_HALF: usize = 256;

/// Starts secondary harts, one at a time.
#[derive(Debug)]
pub(crate) struct CpuStarter {
    /// Where the SBI starts a hart: the entry sequence's physical address.
    entry_phys: u64,
    /// First byte of the identity-mapped span.
    identity_base: u64,
    /// Bytes of it.
    identity_len: u64,
    /// Root of the bring-up tree.
    bring_up_root: u64,
    /// The frame the start block is written to, by physical address.
    block: u64,
}

impl CpuStarter {
    /// Build the bring-up tree, if the SBI can start harts.
    pub(crate) fn new(view: &BootView<'_>) -> Result<CpuStarter, &'static str> {
        if !sbi::can_start_harts() {
            return Err("the SBI has no hart state management extension");
        }
        let info = view.raw();
        let physical = |virt: u64| virt - info.kernel_virt + info.kernel_phys;
        let entry_phys = physical((&raw const ferrix_secondary_entry) as u64);
        let end_phys = physical((&raw const ferrix_secondary_entry_end) as u64);
        let identity_base = entry_phys - entry_phys % PAGE_SIZE;
        let identity_len = (end_phys - identity_base).next_multiple_of(PAGE_SIZE);

        let root_frame = crate::mm::allocate_frames(0)
            .ok_or("no frame for the secondary harts' bring-up tree")?;
        crate::mm::zero_frame(root_frame);
        let bring_up_root = root_frame * PAGE_SIZE;
        let kernel = crate::mm::direct_map(crate::mm::root_table()) as *const u64;
        let copy = crate::mm::direct_map(bring_up_root) as *mut u64;
        for slot in KERNEL_HALF..ROOT_ENTRIES {
            // SAFETY: (FRAME) both are root tables, a frame of 512 entries
            // each, through the direct map; the copy is a frame this starter
            // allocated and nothing else refers to, and the kernel's root's
            // upper half is read as every program's root copies it.
            unsafe { copy.add(slot).write(kernel.add(slot).read_volatile()) };
        }
        // Not global: these entries belong to one short-lived tree, and a
        // global one would survive in a TLB past the switch that retires it.
        let flags = MapFlags {
            global: false,
            ..MapFlags::KERNEL_CODE
        };
        crate::mm::map_in(
            bring_up_root,
            identity_base,
            identity_base,
            identity_len,
            flags,
        )
        .map_err(|_| "could not identity map the secondary entry sequence")?;

        let block = crate::mm::allocate_frames(0)
            .ok_or("no frame for the secondary start block")?
            * PAGE_SIZE;

        Ok(CpuStarter {
            entry_phys,
            identity_base,
            identity_len,
            bring_up_root,
            block,
        })
    }

    /// Start hart `hardware_id` on `stack_top`, handing it `argument`.
    ///
    /// Returns once the SBI has accepted the request, not once the hart is
    /// running: the caller waits for that, and must before starting another,
    /// because every hart reads the same start block.
    pub(crate) fn start(
        &mut self,
        hardware_id: u64,
        stack_top: u64,
        argument: u64,
    ) -> Result<(), &'static str> {
        let block = StartBlock {
            satp: ferrix_paging::riscv64::satp(ferrix_paging::PhysAddr(self.bring_up_root), 0),
            stack_top,
            entry: secondary_start as extern "C" fn(u64, u64) -> ! as usize as u64,
            argument,
        };
        let at = crate::mm::direct_map(self.block);
        // SAFETY: (FRAME) `self.block` is a frame this starter allocated and
        // nothing else refers to; the direct map makes it writable, and a
        // frame is aligned for anything.
        unsafe { (at as *mut StartBlock).write(block) };
        // The new hart reads it through physical addresses: order the write
        // before the SBI call that starts it. RISC-V's caches are coherent, so
        // nothing is cleaned.
        cpu::fence();
        sbi::hart_start(hardware_id, self.entry_phys, self.block)?;
        OTHERS.store(true, Ordering::Release);
        Ok(())
    }

    /// Take down the bring-up tree and the start block.
    ///
    /// Only once every hart that was started has reported in: each one leaves
    /// the bring-up tree before it does.
    pub(crate) fn finish(self) -> Result<(), &'static str> {
        crate::mm::unmap_unwalked(self.bring_up_root, self.identity_base, self.identity_len)
            .map_err(|_| "could not take down the secondary harts' bring-up tree")?;
        crate::mm::deallocate_frames(self.bring_up_root / PAGE_SIZE, 0);
        crate::mm::deallocate_frames(self.block / PAGE_SIZE, 0);
        Ok(())
    }
}

/// Where a secondary hart arrives once the entry sequence has translation on:
/// in the upper half on its own stack, every interrupt masked, still on the
/// bring-up tree.
extern "C" fn secondary_start(hart: u64, record: u64) -> ! {
    // SAFETY: (SYSREG) the kernel's own tree maps everything the kernel runs
    // on; the bring-up tree's identity page was for the instructions before
    // the jump here.
    unsafe { cpu::write_satp(super::kernel_satp()) };
    // SAFETY: (ENTRY) once on this hart, before anything on it can trap, with
    // every interrupt masked.
    unsafe { super::trap::init() };
    super::secondary_interrupts();
    crate::smp::install_secondary_record(record);
    // What the SBI says this hart is, against the record it was started with:
    // the one place the hardware names a hart to supervisor mode.
    let named = crate::smp::this_cpu().map(|me| me.hardware_id);
    if named != Some(hart) {
        crate::panic::fatal!(
            crate::panic::catalog::SECONDARY_RECORD_MISMATCH,
            "hart {hart} was started with the record of hart {named:?}"
        );
    }
    super::speculation::apply_this_cpu();
    crate::smp::secondary_main(record)
}
