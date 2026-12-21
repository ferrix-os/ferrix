//! Explanations for fatal conditions reported only by x86-64.

use crate::panic::catalog::Explanation;

/// For x86-64's bring-up, when a processor's record does not hold the
/// tables asking the processor answers.
pub(crate) static TABLES_NOT_NOTED: Explanation = Explanation {
    code: "FX-0409",
    title: "a processor's record does not hold its GDT and RSP0",
    meaning: "On x86-64 the switch finds a processor's thread-local slots and its TSS's `RSP0` \
              through the processor's record rather than by `SGDT` and `STR` at every switch \
              (`docs/OPAQUE-KERNEL.md` §9.11, Q4). `gdt::note_tables` puts the processor's own \
              answer there at each load of its GDT and task register made with a record \
              installed, and as the record is installed. At each processor's bring-up, after its \
              last note, the record is compared with a fresh answer; this stop means they differ \
              or one is zero, so the switch would write `RSP0` or the slots through a wrong \
              address, or ask the processor at every switch after all.",
    causes: &[
        "A load of `GDTR` or `TR` made with a record installed and not followed by \
               `gdt::note_tables`.",
        "`set_cpu_local` or `gdt::load` no longer notes the tables, or notes them before the \
               load.",
    ],
    see: "src/kernel/core/arch/x86_64/gdt.rs note_tables; src/kernel/core/arch/x86_64/gdt/check.rs \
          require_tables_noted; docs/OPAQUE-KERNEL.md §9.11",
};

/// For `secondary_start` in `arch/x86_64/smp.rs` (and, as stage 3's error,
/// `apic::init` on the boot processor), when a processor's local APIC is
/// locked in x2APIC mode.
pub(crate) static X2APIC_LOCKED: Explanation = Explanation {
    code: "FX-0408",
    title: "a processor's local APIC is locked in x2APIC mode",
    meaning: "The boot processor chooses the local APIC's mode once: x2APIC, through its MSRs, \
              where firmware locked it (`IA32_XAPIC_DISABLE_STATUS`), left it on, or \
              `ferrix.apic=x2apic` asked; xAPIC, through its MMIO window, otherwise. Every \
              application processor follows it, and in xAPIC mode one firmware left in x2APIC \
              mode is switched back (`docs/NVIDIA.md` section 12.3, condition G6). A processor \
              locked in x2APIC mode while the boot processor runs in xAPIC mode cannot be \
              switched, and the boot stops here by name rather than drive a window that is not \
              there.",
    causes: &[
        "The platform locks some processors' local APICs in x2APIC mode and not the boot \
         processor's, or reports the lock only on some processors.",
        "`ferrix.apic=xapic` on a platform whose application processors are locked in x2APIC \
         mode.",
    ],
    see: "src/kernel/core/arch/x86_64/apic.rs enter_mode; src/kernel/core/arch/x86_64/smp.rs \
          secondary_start; docs/NVIDIA.md section 12.3",
};

/// For `pcid::require_on_secondary`, when a secondary lacks the PCIDs the boot
/// processor turned on.
pub(crate) static SECONDARY_WITHOUT_PCID: Explanation = Explanation {
    code: "FX-0410",
    title: "a processor has no PCIDs and the boot processor turned them on",
    meaning: "The boot processor decides from its own CPUID whether `CR3` writes are tagged \
              with process-context identifiers, sets `CR4.PCIDE`, and every secondary adopts \
              its `CR4` whole (`docs/PCID.md`). PCIDs are on only where every processor has \
              them, so a secondary whose CPUID.1:ECX[17] is clear stops the boot here by name \
              rather than fault on the bit or run with tags its neighbours keep.",
    causes: &[
        "A machine whose processors report different features: a hypervisor offering \
         `pcid` to the first virtual processor only, or mismatched sockets.",
    ],
    see: "src/kernel/core/arch/x86_64/pcid.rs require_on_secondary; \
          src/kernel/core/arch/x86_64/smp.rs secondary_start; docs/PCID.md",
};

/// For `ferrix_paranoid_entry` in `arch/x86_64/paranoid.rs`, a second entry
/// onto an interrupt stack its first is still using.
pub(crate) static NESTED_INTERRUPT_STACK: Explanation = Explanation {
    code: "FX-9006",
    title: "an exception nested on its own interrupt stack",
    meaning: "On x86-64 the NMI, the debug exception, the machine check and the double fault \
              each switch to the top of a stack of their own, per processor, unconditionally. \
              A second one of the same kind taken while the first is still being handled \
              starts at that same top, so it has already overwritten the first one's saved \
              registers and part of its handler's stack, and the first could never return. \
              The entry counts the occupants of each stack and stops here on a second. The \
              registers in the report are the second exception's.",
    causes: &[
        "A handler on one of these stacks took an exception that returned, which lets the \
         processor deliver another NMI before the first one's `iretq`; an NMI handler must \
         not fault, not even on a page the demand window would map.",
        "A hardware breakpoint on the paranoid entry's own instructions, before they clear \
         `DR7`, or on an interrupt stack; nothing may arm one there.",
        "A double fault inside the double-fault handler: that handler's report itself \
         overflowed or faulted.",
    ],
    see: "src/kernel/core/arch/x86_64/paranoid.rs; src/kernel/core/arch/x86_64/trap.rs \
          ferrix_paranoid_common; src/kernel/core/arch/x86_64/gdt.rs",
};
