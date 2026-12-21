//! Fatal conditions reported only by AArch64.

use crate::panic::catalog::Explanation;

/// The `max` profile's stop on a core its exit barrier does not cover
/// (`docs/certification/SPECULATION.md`; ledger 10312 J1, 10522 (D), 10848 S3).
pub(crate) static MAX_UNCOVERED_PROCESSOR: Explanation = Explanation {
    code: "FX-0015",
    title: "max does not start on a processor its exit barrier does not cover",
    meaning: "A kernel of the `max` profile decides a barrier against branch target injection \
              (Spectre v2) at every restricted exit. Each core that comes up is in one of three \
              states, decided from its own register and firmware's answer about it: it issues \
              the barrier; it is unaffected, by its own `CSV2` or by firmware saying this core \
              needs no workaround (assumption of use AoU-49); or neither. This core is in the \
              third, so the exit's barrier would cover nothing here, and `max` stops by name \
              before the core runs a program, at every level. Arm's list of unaffected part \
              numbers does not count for `max`. Other profiles report the exposure and start.",
    causes: &[
        "The core has no `CSV2` and firmware offers no `ARCH_WORKAROUND_1` for it, or there is \
         no firmware to ask: QEMU's default Cortex-A72 is such a machine, and `max`'s rows \
         boot QEMU's Neoverse N1 (`tools/common/data/profiles/max.toml`'s `qemu_cpu`).",
        "A machine of mixed cores one of which is such a core: one is enough.",
        "Firmware answered something SMCCC gives no meaning for this workaround.",
        "With the self-checks on, the check of the stop itself: after every processor has \
         started, one recorded a state that does not start and ran, or its barrier disagrees \
         with its state (`check_exit_cover`; the message says which). The stop did not hold: \
         a fault in the kernel, not in the machine.",
    ],
    see: "src/kernel/core/arch/aarch64/speculation.rs stop_if_uncovered, report_once_started; \
          src/lib/kernel/speculation/src/lib.rs; docs/certification/SPECULATION.md",
};
