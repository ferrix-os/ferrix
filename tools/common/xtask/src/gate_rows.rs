//! `cargo xtask gate-rows --since <ref>`: which of `docs/BACKLOG.md`'s gate
//! rows a change has to run, from the paths it changes (`docs/TEST-TIME.md`,
//! Phase 3, B1).
//!
//! The table *What a landing runs* says, by what a change touches, which
//! gates land it. Applying it by hand is where time went: a docs edit paid
//! the whole `check`, and a branch rebased onto a moved `main` ran its whole
//! row again whether or not the commits that moved it came near its files.
//! This reads the table's columns as code and prints the commands. It never
//! checks less than the table: a path no row names gets the image row, the
//! widest, and says so, and what the table leaves to judgement ("a stage 7
//! change also runs ...") is printed as a question beside the rows.
//!
//! With `--moved <old main>` it answers the rebase question instead: whether
//! the commits between the old base and `main` touched any file the branch
//! does. None, and the gate stands (`docs/CONVENTIONS.md`, splitting rule 3).

use std::collections::BTreeSet;
use std::process::Command;

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result};

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "gate-rows",
    help_at: 1020,
    help: &[
        "gate-rows --since <ref> [--moved <old main>]",
        "              The gate rows docs/BACKLOG.md asks of the changes since <ref>; with",
        "              --moved, whether a rebase from <old main> asks for a gate again",
    ],
    run: |_, args| run(args),
}];

/// What a change's paths ask of its gate.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Rows {
    /// The commands, in the order to run them.
    pub(crate) commands: Vec<String>,
    /// Why each part of the gate is there, one line a reason.
    pub(crate) reasons: Vec<String>,
    /// What the table leaves to whoever knows the change.
    pub(crate) questions: Vec<String>,
}

impl Rows {
    fn add(&mut self, commands: &[&str]) {
        for command in commands {
            if !self.commands.iter().any(|known| known == command) {
                self.commands.push((*command).to_owned());
            }
        }
    }

    fn ask(&mut self, question: &str) {
        if !self.questions.iter().any(|known| known == question) {
            self.questions.push(question.to_owned());
        }
    }
}

/// Stage 13's exit test (`docs/BACKLOG.md`, *What a landing runs*).
const TEST_CONTAINER: &str = "test-container --arch all";

/// The memory-pressure row (`docs/BACKLOG.md`, *What a landing runs*;
/// consultant ledger 2026-10-17 line 2314 (7)): its default form, about
/// 2.5 min. The starved form depends on the host and is never a row.
const TEST_BTRFS_PRESSURE: &str = "test-btrfs-pressure --arch x86_64 --accel kvm \
     --init ~/.local/share/ferrix/busybox/{arch}/bin/busybox.static";

/// [`TEST_BTRFS_PRESSURE`] where linuxd keeps the cache inside its own arena and btrfsd
/// serves the volume (`docs/certification/FINDINGS.md`, F-165).
const TEST_BTRFS_PRESSURE_MAX: &str = "test-btrfs-pressure --arch x86_64 --accel kvm \
     --kernel-profile max";

/// The same where nothing is promised to linuxd or to btrfsd (F-166).
const TEST_BTRFS_PRESSURE_FAST: &str = "test-btrfs-pressure --arch x86_64 --accel kvm \
     --kernel-profile fast";

/// The least machine the minimal image starts on, and the size it refuses
/// (`docs/SMALL-MEMORY.md`). It needs GRUB's BIOS modules (`GRUB_PC_DIR`).
const TEST_MINIMAL: &str = "test-minimal --arch x86_64 --kernel-profile max --set checks=off";

/// Linux started by the native init (`docs/microkernel/NINIT.md`).
const TEST_NINIT: &str = "test-ninit --arch x86_64 --accel kvm --kernel-profile max \
     --init PATH/{arch}/busybox";

/// What asks for [`TEST_NINIT`]: the init, what it hands on and to whom, and the kernel's
/// half, which gives it that.
const NINIT: &[&str] = &[
    "src/user/system/native/ninit/",
    "src/user/system/native/linuxd/",
    "src/lib/proto/linux-start/",
    "src/kernel/core/partition_start.rs",
    "src/kernel/services/boot-authority/",
    "tools/common/xtask/src/ninit.rs",
];

/// What asks for [`TEST_MINIMAL`]: what a small machine's memory goes to before its init
/// runs, the loader that starts it, and the image.
const MINIMAL: &[&str] = &[
    "src/boot/common/bios/",
    "src/kernel/core/partition_archive.rs",
    "src/kernel/core/partition_start.rs",
    "src/kernel/core/mm.rs",
    "src/kernel/core/mm/",
    "src/lib/fs/common/cpio/",
    "src/kernel/services/partition-memory/",
    "src/user/system/native/linuxd/",
    "tools/common/xtask/src/minimal.rs",
];

/// The checked benchmark on a failing disk (`btrfs_stress.rs`): one seed, five
/// boots, about 5 min.
const TEST_BTRFS_STRESS: &str = "test-btrfs-stress --arch x86_64 --accel kvm --seeds 1";

/// What asks for [`TEST_BTRFS_STRESS`]: btrfs, its half in the Linux
/// personality, and the test.
const STRESSED: &[&str] = &[
    "src/lib/fs/btrfs/",
    "src/tests/btrfs-stress/",
    "tools/common/xtask/src/btrfs_stress.rs",
    "tools/common/xtask/src/faulty_disk.rs",
];

/// The large exit's row (F-112, consultant ledger 9112 E5): a process of
/// 60,000 regions ended by `_exit`, `SIGKILL` and `SIGPIPE`, about 2.5 min.
const TEST_EXIT_REGIONS: &str = "test-exit-regions --arch x86_64 --release --accel kvm";

/// What asks for [`TEST_EXIT_REGIONS`]: the address space and its objects,
/// whose unmap an exit runs over every region, and the sort it orders them
/// with.
const UNMAPPED: &[&str] = &[
    "src/kernel/core/user/space.rs",
    "src/kernel/core/user/vmo.rs",
    "src/kernel/core/user/rss.rs",
    "src/lib/kernel/fallible/src/sort.rs",
    "src/lib/kernel/vma/",
    "src/tests/exit-regions/",
    "tools/common/xtask/src/exit_regions.rs",
];

/// What asks for [`TEST_BTRFS_PRESSURE`]: the page cache and its reclaim,
/// the frame allocator and its watermark, btrfs, and the job's memory charge.
const PRESSURED: &[&str] = &[
    // How the memory is shared between linuxd, btrfsd and the rest (F-166).
    "src/kernel/core/partition_start.rs",
    "src/kernel/services/partition-memory/",
    "src/lib/proto/native-abi/src/filecache.rs",
    "src/user/system/native/btrfsd/",
    "src/user/system/native/linuxd/",
    "src/user/system/native/ninit/",
    "src/kernel/core/user/cache.rs",
    "src/kernel/core/user/vmo.rs",
    "src/kernel/core/mm.rs",
    "src/kernel/core/mm/",
    "src/lib/fs/btrfs/",
    "src/kernel/core/object/quota.rs",
];

/// [`PRESSURED`]'s files of the Linux personality, by their path beneath its
/// part (`docs/microkernel/CRATE-SPLIT.md` S5): the page cache and btrfs.
const PRESSURED_LINUX: &[&str] = &["fs/pages.rs", "fs/btrfs"];

/// The Intel GPU's restart row (`docs/BACKLOG.md`, *What a landing runs*;
/// `docs/INTEL-GPU.md` §11, §12.8): its worker killed twice under a running
/// Vulkan program on the QEMU stand-in, which must never know; its keeper
/// killed twice, whose program's device is lost; and Mesa's start-up on the
/// node it serves.
const TEST_GPU_RESTART: &[&str] = &[
    "test-restart --boot intel",
    "test-restart --boot intel-keeper",
    "test-intel-uapi",
    // The release build the box boots: the rows above hold their dev
    // builds to their stacks, and no boot reaches the GT's driver's
    // front end (2026-11-12).
    "check-native-stacks --release",
];

/// The driver model's own row (`docs/DRIVER-MODEL.md` §8, D23): a device the
/// kernel never named served on an unchanged kernel, which only a
/// `personality=user` kernel shows (ledger 5896 C.2).
const TEST_DRIVER_MODEL: &[&str] = &["test-driver-model --arch aarch64 --personality user"];

/// What asks for [`TEST_DRIVER_MODEL`]: generic publication, the kernel's
/// half of devmgr's start, devmgr's generic match, the test's driver and
/// the test itself.
const DRIVER_MODEL: &[&str] = &[
    "src/kernel/core/discovery/tree.rs",
    "src/kernel/core/discovery/board.rs",
    "src/kernel/core/discovery/devmgr.rs",
    "src/kernel/core/device/generic_check.rs",
    "src/user/system/native/devmgr/src/generic.rs",
    "src/user/system/native/drivers/test/seconds/",
    "tools/common/xtask/src/driver_model.rs",
];

/// K16.5's static check, its own row (ledger 10834 L6): every landing that touches the
/// kernel, the tool or its EXEMPT runs it.
const TEST_FATAL_ALLOC: &str = "check-fatal-alloc --personality user --set kernel_memory=retyped";

/// What asks for [`TEST_GPU_RESTART`]: the Intel driver, its fake and its
/// library, devmgr, which starts it again, the chardev core its clients
/// reach it through, and the gate's own program and judge.
const GPU_RESTARTED: &[&str] = &[
    "src/user/system/native/drivers/gpu/intel/",
    "src/user/system/native/drivers/gpu/intel-fake/",
    "src/lib/drivers/gpu/intel-xelp/",
    "src/user/system/native/devmgr/",
    "src/user/system/linux/drivers/nvrm/test/vk-survive.c",
    "tools/common/xtask/src/restart/intel.rs",
    "tools/common/xtask/src/intel_uapi.rs",
    "tools/common/check/check-native-stacks.py",
];

/// The table's image row: anything the image contains, and the default.
/// Both `x86_64` accelerators are named, so the row means the same thing on
/// every host (`docs/BACKLOG.md`, *Name the accelerator*).
const IMAGE_ROW: &[&str] = &[
    "check",
    "check-stack-depth --arch all",
    "check-stack-depth --arch x86_64 --kernel-profile desktop",
    "check-frames --arch all",
    "test-msync --arch x86_64 --accel kvm",
    "test-msync --arch aarch64",
    "check-frames --arch all --release",
    "check-frames --arch all --kernel-profile desktop",
    "check-frames --arch all --kernel-profile desktop --release",
    "build --arch all --release",
    "test-boot --arch x86_64 --accel tcg",
    "test-boot --arch x86_64 --accel kvm",
    "test-boot --arch aarch64",
    "test-boot --arch armv7a",
    "test-boot --arch armv7a --smp 2",
    "test-ring0-budget",
    // K16.5: no FATAL-ALLOC site reached after the seal, from the retyped images (ledger
    // 10834 L6); every landing in the image row touches the kernel, the tool or xtask.
    TEST_FATAL_ALLOC,
];

/// The core quarantine row (`docs/CORE-QUARANTINE.md` §7, ledger 4932):
/// lode takes a processor out, the surface says so, and root brings it
/// back, on four processors and on two, under both accelerators; a
/// compatibility-format message refuses (VT-d remapping off); and test-nvrm,
/// whose unremapped boot runs the native check's refusal arm (ledger 4992).
const TEST_QUARANTINE: &[&str] = &[
    "test-quarantine --arch x86_64 --accel kvm",
    "test-quarantine --arch x86_64 --accel tcg",
    "test-quarantine-smp2 --arch x86_64 --accel kvm",
    "test-quarantine-unremapped --arch x86_64 --accel kvm",
    "test-nvrm --arch x86_64",
];

/// The DMA gate's row (`docs/DMA-GATE.md`): a refused disk gets no driver from
/// devmgr nor from the kernel's boot check.
const TEST_DMA_REFUSED: &[&str] = &["test-dma-refused --arch x86_64 --accel kvm"];

/// A virtio disk that goes round its IOMMU, on each unit that translates.
const TEST_IOMMU_BYPASS: &[&str] = &[
    "test-iommu-bypass --arch x86_64 --accel kvm",
    "test-iommu-bypass --arch x86_64 --accel kvm --kernel-profile fast",
    "test-iommu-bypass --arch x86_64 --accel kvm --kernel-profile max",
    "test-iommu-bypass --arch aarch64",
    "test-iommu-bypass --arch aarch64 --kernel-profile max",
    "test-iommu-bypass --arch riscv64 --kernel-profile max",
];

/// A controller asked whether its IOMMU is in its way, on each unit that
/// translates.
const TEST_IOMMU_CANARY: &[&str] = &[
    "test-iommu-canary --arch x86_64 --accel kvm --kernel-profile fast",
    "test-iommu-canary --arch x86_64 --accel kvm --kernel-profile fast --amd-vi",
    "test-iommu-canary --arch x86_64 --accel kvm --kernel-profile max",
    "test-iommu-canary --arch aarch64 --kernel-profile max",
    "test-iommu-canary --arch riscv64 --kernel-profile max",
];

/// What the kernel reads of the PCIe ports above a device, and the safety
/// device it holds back by it.
const TEST_PCI_ACS: &[&str] = &[
    "test-pci-acs --accel kvm --kernel-profile fast",
    "test-pci-acs --accel kvm --kernel-profile max",
    "test-first-processes --personality user",
];

/// Whether `path` decides how far a PCI function's requests are held.
fn reaches_pci_acs(path: &str) -> bool {
    [
        "src/kernel/core/boot_authority.rs",
        "src/kernel/core/device/canary.rs",
        "src/kernel/core/discovery/pci.rs",
        "src/kernel/core/iommu.rs",
        "src/kernel/core/iommu/pc.rs",
        "src/kernel/core/iommu/smmu.rs",
        "src/kernel/core/iommu/riscv_routes.rs",
        "src/kernel/services/partition-devices/",
        "src/lib/platform/pci/src/acs.rs",
        "tools/common/xtask/src/pci_acs.rs",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
}

/// Whether `path` is on the way of a controller asked for its unit.
fn reaches_iommu_canary(path: &str) -> bool {
    [
        "src/kernel/core/iommu.rs",
        "src/kernel/core/iommu/",
        "src/kernel/core/device.rs",
        "src/kernel/core/device/canary.rs",
        "src/kernel/core/discovery/pci.rs",
        "src/kernel/core/syscall/native.rs",
        "src/lib/drivers/block/nvme-regs/src/",
        "src/lib/platform/fdt/src/routes.rs",
        "tools/common/xtask/src/iommu_canary.rs",
        "tools/common/xtask/src/dma_faults.rs",
    ]
    .iter()
    .any(|part| path.starts_with(part))
}

/// A device whose queues the kernel holds, where there is no IOMMU
/// (`docs/DMA-MEDIATION.md` §11), and the drivers of one.
const TEST_HELD_QUEUE: &[&str] = &["test-held-queue --arch x86_64"];

/// Whether `path` is on a held device's way to memory.
fn reaches_held_queue(path: &str) -> bool {
    [
        "src/kernel/core/held/",
        "src/kernel/core/config_space/",
        "src/kernel/core/discovery/pci/ports.rs",
        "src/kernel/core/arch/x86_64/config_ports.rs",
        "src/lib/kernel/held-queue/src/",
        "src/lib/proto/native-abi/src/queue.rs",
        "src/lib/proto/native/src/queue.rs",
        "src/lib/drivers/virtio/src/",
        "src/lib/drivers/block/virtio-scsi/src/lun.rs",
        "src/user/system/native/blk-rogue/",
        "src/user/system/native/driver/src/held.rs",
        "src/user/system/native/drivers/block/virtio-blk/src/",
        "src/user/system/native/drivers/block/virtio-scsi-disk/",
        "src/user/system/native/drivers/net/virtio-net/src/",
        "tools/common/test/held_queue.py",
    ]
    .iter()
    .any(|part| path.starts_with(part))
        || reaches_iommu_placement(path)
}

/// Whether `path` decides which functions an IOMMU confines.
fn reaches_iommu_placement(path: &str) -> bool {
    [
        "src/kernel/core/iommu.rs",
        "src/kernel/core/iommu/pc.rs",
        "src/kernel/core/iommu/smmu.rs",
        "src/kernel/core/iommu/riscv_routes.rs",
        "src/kernel/core/discovery/pci.rs",
        "src/kernel/core/discovery/pci/platform.rs",
        "src/lib/drivers/virtio/src/pci.rs",
        "src/lib/drivers/virtio/src/pci/offer.rs",
        "tools/common/xtask/src/dma_refused.rs",
    ]
    .contains(&path)
}

/// Whether `path` reaches who may be handed a device: devmgr, its rule, the
/// kernel's own start of a block driver, or the gate itself.
fn reaches_dma_gate(path: &str) -> bool {
    [
        "src/lib/proto/devmgr-proto/src/admission.rs",
        "src/lib/proto/devmgr-proto/src/admission/opt_out.rs",
        "src/user/system/native/devmgr/src/main.rs",
        "tools/common/xtask/src/dma_refused.rs",
    ]
    .contains(&path)
        || crate::workspace::linux_part_file(path) == Some("interfaces/block_ring/driver_check.rs")
}

/// Whether `path` reaches core quarantine: the service, the scheduler's
/// placement and park, the messages' aim and retarget, the doors, lode's
/// policy, or the gate itself.
fn reaches_quarantine(path: &str) -> bool {
    [
        "src/kernel/core/smp/service.rs",
        "src/kernel/core/sched/mod.rs",
        "src/kernel/core/sched/queue.rs",
        "src/kernel/core/sched/task.rs",
        "src/kernel/core/arch/x86_64/msi.rs",
        "src/kernel/core/iommu/remapping.rs",
        "src/kernel/core/iommu/vtd.rs",
        "src/kernel/core/iommu/amdvi.rs",
        "src/kernel/core/init.rs",
        "src/lib/log/lode/src/quarantine.rs",
        "src/user/system/native/lode/src/quarantine.rs",
        "tools/common/xtask/src/quarantine.rs",
    ]
    .contains(&path)
        // The run-time cpu online/offline entry, in the settings part
        // (docs/microkernel/CRATE-SPLIT.md S1), its place read from the one
        // constant.
        || path.strip_prefix(crate::workspace::KERNEL_PARTS_PLACE)
            == Some("/settings/settings/cpu_online.rs")
        || crate::workspace::linux_part_file(path) == Some("fs/sysfs.rs")
        || path.starts_with("src/tests/quarantine/")
}

/// The RAM scrubber's row (`docs/RAM-SCRUBBER.md` §7, ledger 5057): a full
/// sweep under the gate's override and the stand-down without it, under
/// both accelerators on x86-64 and on AArch64, with the facade's pinned
/// disassembly; ARMv7-A's stand-down.
const TEST_SCRUB: &[&str] = &[
    "test-scrub --arch x86_64 --accel kvm",
    "test-scrub --arch x86_64 --accel tcg",
    "test-scrub --arch aarch64",
    "test-scrub --arch armv7a",
];

/// Whether `path` reaches the RAM scrubber: the batch, the facade, the
/// type-16 decode, the frame allocator's block look-up, the token's call,
/// the service, or the gate itself.
fn reaches_scrub(path: &str) -> bool {
    [
        "src/kernel/core/mm/scrub.rs",
        "src/kernel/core/arch/x86_64/scrub.rs",
        "src/kernel/core/arch/aarch64/scrub.rs",
        "src/lib/platform/smbios/src/lib.rs",
        "src/lib/kernel/frame/src/lib.rs",
        "src/user/system/linux/init/units/memscrub.service",
        "tools/common/xtask/src/scrub.rs",
    ]
    .contains(&path)
        || path.starts_with("src/user/system/native/memscrub/")
}

/// memkeep's row (`docs/MEMKEEP.md`): the boot where a disk file's cache
/// fills the machine and the service lifts free memory back to its low mark,
/// and the same boot without the unit, whose free memory must stay under it.
const TEST_MEMKEEP: &[&str] = &["test-memkeep --arch x86_64 --accel kvm"];

/// Whether `path` reaches memkeep: the service, its unit, or the gate.
fn reaches_memkeep(path: &str) -> bool {
    [
        "src/user/system/linux/init/units/memkeep.service",
        "tools/common/xtask/src/memkeep.rs",
    ]
    .contains(&path)
        || path.starts_with("src/user/system/native/memkeep/")
}

/// The machine check at a system call's copy (`docs/MACHINE-CHECK-COPY.md`
/// §6, ledger 5216): the recovery under both accelerators and at two
/// processors, and every mode that must stop or leave it alone.
const TEST_MCE_COPY: &[&str] = &[
    "test-mce-copy --arch x86_64 --accel kvm",
    "test-mce-copy --arch x86_64 --accel tcg",
    "test-mce-copy --arch x86_64 --accel kvm --smp 2",
    "test-mce-copy-kill --arch x86_64 --accel kvm",
    "test-mce-copy-tcc --arch x86_64 --accel kvm",
    "test-mce-copy-page --arch x86_64 --accel kvm",
    "test-mce-copy-off --arch x86_64 --accel kvm",
    "test-mce-copy-outside --arch x86_64 --accel kvm",
    "test-mce-copy-environ --arch x86_64 --accel kvm",
    "test-mce-copy-intel --arch x86_64 --accel kvm",
    "test-mce-copy-file --arch x86_64 --accel kvm",
];

/// Whether `path` reaches the copy's recovery: the copy, the decision and
/// the handler, the readers of a program's memory, the poison record and
/// its way out, or the gate.
fn reaches_mce_copy(path: &str) -> bool {
    [
        "src/kernel/core/arch/x86_64/copy_mc.rs",
        "src/kernel/core/arch/x86_64/mce.rs",
        "src/kernel/core/arch/x86_64/mce/decode.rs",
        "src/kernel/core/syscall/uaccess.rs",
        "src/kernel/core/sched/task.rs",
        "src/kernel/core/trap.rs",
        "tools/common/xtask/src/mce_copy.rs",
    ]
    .contains(&path)
        || path.starts_with("src/tests/mce-copy/")
}

/// Poison in the page cache (`docs/MACHINE-CHECK-PAGECACHE.md` §6, ledger
/// 5294): a clean page's read and mapping under KVM with AMD's records, the
/// dirty modes, the poll under TCG with Intel's UCNA record, and the copy
/// from a clean file's mapping.
const TEST_MCE_PAGECACHE: &[&str] = &[
    "test-mce-pagecache --arch x86_64 --accel kvm",
    "test-mce-pagecache --arch x86_64 --accel tcg",
    "test-mce-pagecache-mapped --arch x86_64 --accel kvm",
    "test-mce-pagecache-dirty --arch x86_64 --accel kvm",
    "test-mce-pagecache-poll --arch x86_64 --accel tcg",
    "test-mce-copy-file --arch x86_64 --accel kvm",
];

/// Whether `path` reaches the page cache's poison: the drop, the cache read,
/// the fill loop, the ring-3 and poll paths, or the gate.
fn reaches_mce_pagecache(path: &str) -> bool {
    [
        "src/kernel/core/user/cache.rs",
        "src/kernel/core/user/vmo.rs",
        "src/kernel/core/arch/x86_64/mce.rs",
        "src/kernel/core/trap.rs",
        "tools/common/xtask/src/mce_pagecache.rs",
    ]
    .contains(&path)
        || matches!(
            crate::workspace::linux_part_file(path),
            Some("fs/pages.rs" | "fs/btrfs_write_check/poison_check.rs")
        )
        || path.starts_with("src/tests/mce-pagecache/")
}

/// A warm restart after a fatal machine check (`docs/MACHINE-CHECK-RESTART.md`
/// §5, ledger 5467): the stop word, the pstore table, the loader's keep-out,
/// the kernel's leave-out.
const TEST_MCE_RESTART: &[&str] = &[
    "test-mce-restart --arch x86_64 --accel tcg",
    "test-mce-restart-retired --arch x86_64 --accel tcg",
    "test-mce-restart-power --arch x86_64 --accel tcg",
    "test-mce-restart-reset --arch x86_64 --accel tcg --kernel-profile desktop",
    "test-mce-restart-off --arch x86_64 --accel tcg --kernel-profile desktop",
];

/// Whether `path` reaches the restart after a machine check: the pstore
/// table, the stop word, the loader's bank read and keep-out, the event log's
/// bad-frame set, the allocator's leave-out, the machine check's stop, or
/// the gate.
fn reaches_mce_restart(path: &str) -> bool {
    [
        "src/lib/proto/bootinfo/src/pstore.rs",
        "src/lib/proto/bootinfo/src/pstore/found.rs",
        "src/kernel/core/console/pstore.rs",
        "src/kernel/core/panic.rs",
        "src/kernel/core/mm.rs",
        "src/kernel/core/arch/x86_64/mce.rs",
        "src/boot/common/uefi/src/badframes.rs",
        "src/boot/common/uefi/src/pstore.rs",
        "src/boot/common/uefi/src/events.rs",
        "src/boot/common/uefi/src/main.rs",
        "src/boot/common/uefi/build.rs",
        "src/lib/proto/eventlog/src/badframes.rs",
        "src/lib/proto/eventlog/src/lib.rs",
        "tools/common/xtask/src/mce_restart.rs",
    ]
    .contains(&path)
}

/// A ring-3 driver's poison (`docs/MACHINE-CHECK-DRIVER.md` §3, ledger
/// 5444): Own and Kill under both accelerators, Copy under KVM with AMD's
/// records, Bystander under TCG with Intel's.
const TEST_MCE_DRIVER: &[&str] = &[
    "test-mce-driver --arch x86_64 --accel kvm",
    "test-mce-driver --arch x86_64 --accel tcg",
    "test-mce-driver-kill --arch x86_64 --accel kvm",
    "test-mce-driver-kill --arch x86_64 --accel tcg",
    "test-mce-driver-copy --arch x86_64 --accel kvm",
    "test-mce-driver-bystander --arch x86_64 --accel tcg",
];

/// Whether `path` reaches a driver's poison: the pin quarantine, the victim
/// driver, or the gate.
fn reaches_mce_driver(path: &str) -> bool {
    [
        "src/kernel/core/object/pin.rs",
        "tools/common/xtask/src/mce_driver.rs",
    ]
    .contains(&path)
        || path.starts_with("src/user/system/native/mce-victim/")
}

/// CMCI (`docs/MACHINE-CHECK-CMCI.md` §5, ledger 5348): every mode under
/// TCG on QEMU with patch 0008, which no other machine here can run.
const TEST_MCE_CMCI: &[&str] = &[
    "test-mce-cmci --arch x86_64 --accel tcg",
    "test-mce-cmci-ucna --arch x86_64 --accel tcg",
    "test-mce-cmci-storm --arch x86_64 --accel tcg",
    "test-mce-cmci-window --arch x86_64 --accel tcg",
    "test-mce-cmci-off --arch x86_64 --accel tcg",
    "test-mce-cmci-unoffered --arch x86_64 --accel tcg",
    "test-mce-cmci-parked --arch x86_64 --accel tcg",
];

/// Whether `path` reaches CMCI: the claim, the handler and the poll's
/// loop, the local APIC's entry, the return-to-service hook, the QEMU patch,
/// or the gate.
fn reaches_mce_cmci(path: &str) -> bool {
    [
        "src/kernel/core/arch/x86_64/mce.rs",
        "src/kernel/core/arch/x86_64/mce/cmci.rs",
        "src/kernel/core/arch/x86_64/apic.rs",
        "tools/common/data/qemu/0008-target-i386-CMCI-under-TCG.patch",
        "tools/common/xtask/src/mce_cmci.rs",
    ]
    .contains(&path)
}

/// The machine-check row (F-73, `docs/MACHINE-CHECK.md`): a fatal machine
/// check injected into every processor must stop the kernel as FX-9005, and
/// the log's and recovery's modes must hold, under both accelerators. Under
/// KVM on a host whose processor model has no `MCG_SER_P` (nazuna's AMD) the
/// recovery modes require the fail-closed stop instead.
const TEST_MCE: &[&str] = &[
    "test-mce --arch x86_64 --accel kvm",
    "test-mce --arch x86_64 --accel tcg",
    "test-mce-corrected --arch x86_64 --accel kvm",
    "test-mce-corrected --arch x86_64 --accel tcg",
    "test-mce-srar --arch x86_64 --accel kvm",
    "test-mce-srar --arch x86_64 --accel tcg",
    "test-mce-broadcast --arch x86_64 --accel kvm",
    "test-mce-broadcast --arch x86_64 --accel tcg",
    "test-mce-srao --arch x86_64 --accel kvm",
    "test-mce-srao --arch x86_64 --accel tcg",
    "test-mce-left --arch x86_64 --accel kvm",
    "test-mce-left --arch x86_64 --accel tcg",
    "test-mce-recover-off --arch x86_64 --accel kvm",
    "test-mce-recover-off --arch x86_64 --accel tcg",
    "test-mce-kill --arch x86_64 --accel kvm",
    "test-mce-kill --arch x86_64 --accel tcg",
    "test-mce-amd-srar --arch x86_64 --accel kvm",
    "test-mce-amd-srar --arch x86_64 --accel tcg",
    "test-mce-amd-kill --arch x86_64 --accel kvm",
    "test-mce-amd-kill --arch x86_64 --accel tcg",
    "test-mce-amd-tcc --arch x86_64 --accel kvm",
    "test-mce-amd-tcc --arch x86_64 --accel tcg",
    "test-mce-amd-eipv --arch x86_64 --accel kvm",
    "test-mce-amd-eipv --arch x86_64 --accel tcg",
    "test-mce-amd-pcc --arch x86_64 --accel kvm",
    "test-mce-amd-pcc --arch x86_64 --accel tcg",
    "test-mce-amd-nosuccor --arch x86_64 --accel kvm",
    "test-mce-amd-nosuccor --arch x86_64 --accel tcg",
    "test-mce-amd-over --arch x86_64 --accel kvm",
    "test-mce-amd-over --arch x86_64 --accel tcg",
    "test-mce-amd-deferred --arch x86_64 --accel kvm",
    "test-mce-amd-deferred --arch x86_64 --accel tcg",
    "test-mce-amd-ring0 --arch x86_64 --accel kvm",
    "test-mce-amd-ring0 --arch x86_64 --accel tcg",
    "test-mce-amd-corrected --arch x86_64 --accel kvm",
    "test-mce-amd-corrected --arch x86_64 --accel tcg",
    "test-mce-amd-recover-off --arch x86_64 --accel kvm",
    "test-mce-amd-recover-off --arch x86_64 --accel tcg",
];

/// Whether a change to `path` reaches the machine check: x86-64's `CR4`
/// setup, its paranoid entry and their check, the trap gates, the
/// secondaries' start, the machine-check log and recovery, and their gate
/// and guest program (`docs/BACKLOG.md`, *What a landing runs*).
fn reaches_machine_check(path: &str) -> bool {
    [
        "src/kernel/core/arch/x86_64/cpu.rs",
        "src/kernel/core/arch/x86_64/paranoid.rs",
        "src/kernel/core/arch/x86_64/paranoid/check.rs",
        "src/kernel/core/arch/x86_64/trap.rs",
        "src/kernel/core/arch/x86_64/smp.rs",
        "src/kernel/core/arch/x86_64/mce.rs",
        "src/kernel/core/arch/x86_64/mce/check.rs",
        "src/kernel/core/arch/x86_64/mce/decode.rs",
        "tools/common/xtask/src/machine_check.rs",
    ]
    .contains(&path)
        || path.starts_with("src/tests/mce/")
}

/// The `smt=off` rows (DF4, `L.x86_64.183`-`185`): two cores of two threads
/// with the siblings parked, under both accelerators, and a machine check
/// injected into a parked thread; the variant is built by no profile today.
const TEST_SMT: &[&str] = &[
    "test-flags --arch x86_64 --accel kvm --set smt=off --no-claim --smp 4 --smp-threads 2",
    "test-flags --arch x86_64 --accel tcg --set smt=off --no-claim --smp 4 --smp-threads 2",
    "test-mce --arch x86_64 --accel kvm --set smt=off --no-claim --smp 4 --smp-threads 2",
];

/// Whether a change to `path` reaches `smt=off`'s parking or its checks: the
/// processors' records and start, x86-64's start and topology, and the Arm
/// topology readers' kernel side.
fn reaches_smt(path: &str) -> bool {
    path == "src/kernel/core/smp.rs"
        || path.starts_with("src/kernel/core/arch/arm_common/smt")
        || path.starts_with("src/kernel/core/arch/x86_64/smp")
}

/// The `mitigations=off` row: a build that decides no barrier at a restricted exit,
/// so K1's count check is read against what the build decides (ledger 6773).
const TEST_MITIGATIONS_OFF: &[&str] =
    &["test-flags --arch x86_64 --accel kvm --set mitigations=off --no-claim"];

/// Whether a change to `path` reaches what `mitigations=off` turns off at a
/// restricted exit: the region check, the speculation decisions, restricted mode.
fn reaches_mitigations_off(path: &str) -> bool {
    path == "src/kernel/core/syscall/region_check.rs"
        || path.ends_with("/speculation.rs")
        || path.ends_with("/restricted.rs")
}

/// The rows a change to the processors' bring-up adds to the image row:
/// `smt=off`'s, and `mitigations=off`'s for a restricted exit's barrier.
fn processor_rows(path: &str, rows: &mut Rows) {
    if reaches_mitigations_off(path) {
        rows.add(TEST_MITIGATIONS_OFF);
        rows.reasons.push(format!(
            "{path}: a restricted exit's barrier: the build that decides none"
        ));
    }
    if reaches_smt(path) {
        rows.add(TEST_SMT);
        rows.reasons.push(format!(
            "{path}: smt=off's parking or checks: the parked variant's rows"
        ));
    }
}

/// Whether `path` is documentation only: under `docs/`, or a Markdown file
/// at the top of the tree.
fn is_docs(path: &str) -> bool {
    path.starts_with("docs/") || (!path.contains('/') && path.ends_with(".md"))
}

/// The rows for `changed`, given the directories (relative, with `/`) of the
/// crates the kernel and the loader build.
pub(crate) fn rows(changed: &[String], image_crates: &BTreeSet<String>) -> Rows {
    let mut rows = Rows::default();
    if changed.is_empty() {
        rows.reasons
            .push("nothing committed changes anything (gate-rows reads commits)".to_owned());
        return rows;
    }
    if changed.iter().all(|path| is_docs(path)) {
        rows.add(&["check-docs"]);
        rows.reasons
            .push("only docs/ and top-level Markdown: the steps that read them".to_owned());
        return rows;
    }
    for path in changed.iter().filter(|path| !is_docs(path)) {
        rows_for(path, image_crates, &mut rows);
    }
    rows
}

/// The machine check's, the DMA gate's and core quarantine's rows `path` reaches.
fn machine_rows(path: &str, rows: &mut Rows) {
    if reaches_machine_check(path) {
        rows.add(TEST_MCE);
        rows.reasons.push(format!(
            "{path}: the machine check's code: test-mce under KVM and TCG"
        ));
    }
    if reaches_dma_gate(path) {
        rows.add(TEST_DMA_REFUSED);
        rows.reasons.push(format!(
            "{path}: who may be handed a device: test-dma-refused"
        ));
    }
    if reaches_iommu_placement(path) {
        rows.add(TEST_IOMMU_BYPASS);
        rows.reasons.push(format!(
            "{path}: which functions an IOMMU confines: test-iommu-bypass"
        ));
    }
    if reaches_iommu_canary(path) {
        rows.add(TEST_IOMMU_CANARY);
        rows.reasons.push(format!(
            "{path}: a controller asked whether its IOMMU is in its way: test-iommu-canary"
        ));
    }
    if reaches_pci_acs(path) {
        rows.add(TEST_PCI_ACS);
        rows.reasons.push(format!(
            "{path}: which PCI functions their ports confine: test-pci-acs, test-first-processes"
        ));
    }
    if reaches_held_queue(path) {
        rows.add(TEST_HELD_QUEUE);
        rows.reasons.push(format!(
            "{path}: what a device without an IOMMU reaches: test-held-queue"
        ));
    }
    if reaches_quarantine(path) {
        rows.add(TEST_QUARANTINE);
        rows.reasons.push(format!(
            "{path}: core quarantine's code: test-quarantine under KVM and TCG"
        ));
    }
}

/// What one path adds to `rows`.
#[allow(
    clippy::too_many_lines,
    reason = "one arm an option or row, in one place"
)]
fn rows_for(path: &str, image_crates: &BTreeSet<String>, rows: &mut Rows) {
    let under = |prefix: &str| path.starts_with(prefix);
    let image_crate = image_crates
        .iter()
        .any(|dir| path.starts_with(&format!("{dir}/")));
    let reason = |rows: &mut Rows, why: &str| rows.reasons.push(format!("{path}: {why}"));
    // Each judged by its own lines, since a `personality=user` kernel prints
    // FERRIX-BOOT-UNCHECKED (BOOT-AUTHORITY.md BA.13, M6.md §3), on top of the kernel's rows.
    if path.ends_with("src/kernel/core/boot_authority.rs")
        || path.ends_with("src/kernel/core/first_rows.rs")
        || path.ends_with("src/kernel/core/partition_start.rs")
        || under("src/user/system/native/partmgr/")
        || under("src/lib/proto/partition-desc/")
    {
        rows.add(&[
            "test-first-processes --personality user",
            "test-kernel-shape --personality user",
        ]);
        reason(rows, "the first processes' row");
    }
    // The shape check and the roots it classes by: rustc's dep-info read under
    // personality=user, and the ring-0 budget (ledger 7573 L4.2).
    if path == "tools/common/check/check-kernel-shape.py"
        || path == "tools/common/check/kernel_roots.py"
        || path == "tools/common/check/kernel_units.py"
    {
        rows.add(&["test-kernel-shape --personality user", "test-ring0-budget"]);
        reason(
            rows,
            "the kernel's shape and its ring-0 budget read rustc's lists by these",
        );
    }
    if path.ends_with("src/kernel/core/mm/seal.rs")
        || path.ends_with("src/kernel/core/mm/seal_check.rs")
    {
        rows.add(&[
            "test-first-processes --personality user --set kernel_memory=retyped",
            "test-rustc --personality user --set kernel_memory=retyped",
        ]);
        reason(rows, "K16's seal, no-claim rows");
    }
    if under("src/user/system/native/netd/") || under("src/lib/proto/netswitch/") {
        rows.add(&[
            "test-netd --personality user",
            "test-partitions --personality user",
        ]);
        reason(rows, "netd's row");
    }
    if under("src/user/system/native/btrfsd/")
        || under("src/lib/fs/fsproto/")
        || under("src/lib/fs/blkclient/")
        || crate::workspace::linux_part_file(path) == Some("fs/served.rs")
    {
        rows.add(&[
            "test-btrfsd --personality user --set fs=server",
            "test-btrfsd-withheld --kernel-profile max",
            "test-btrfsd-restart --personality user --set fs=server",
            "test-btrfs --personality user --set fs=server",
            "test-powerfail --personality user --set fs=server",
            "test-rustc --personality user --set fs=server",
        ]);
        reason(rows, "btrfsd's row");
    }
    if under("src/user/system/linux/ferrousli/") {
        rows.add(&[
            "check --ferrousli",
            "busybox",
            "test-shell --arch x86_64 --init ferrousli",
            "test-vfs --arch x86_64 --init ferrousli",
            "uutils",
        ]);
        reason(rows, "ferrousli's row");
        if under("src/user/system/linux/ferrousli/tools/ports/") {
            rows.add(&[
                "ports",
                "test-net --arch x86_64 --init ferrousli",
                "ports --arch aarch64",
                "ports --arch armv7a",
                "test-net --arch all",
            ]);
            reason(rows, "ferrousli's ports");
        }
    } else if under("src/user/system/linux/zinc/") {
        rows.add(&["check --fast --zinc"]);
        reason(rows, "zinc's row");
        rows.ask(
            "zinc: does the change alter what zinc does at boot? then test-boot --arch x86_64",
        );
        rows.ask(
            "zinc: does it change how zinc starts, waits for or signals a process? then \
             test-shell --arch all and test-jobs",
        );
    } else if under("src/user/system/linux/init/") || under("src/lib/init/svc/") {
        rows.add(&["check", "test-init --arch all"]);
        reason(rows, "init's row");
    } else if under("src/user/system/linux/settingsd/")
        || path == "tools/common/xtask/src/settingsd.rs"
    {
        rows.add(&["check", "test-settings"]);
        reason(rows, "the settings writer's row: check, then test-settings");
    } else if under("src/user/system/linux/auth/") || path == "tools/common/xtask/src/auth.rs" {
        rows.add(IMAGE_ROW);
        rows.add(&["test-auth --arch all", "test-settings"]);
        reason(rows, "authd's row: the image row, then test-auth");
        rows.ask(
            "authd: does it change what authd refuses? then test-auth --arch x86_64 \
             --sabotage NAME for each name in src/user/system/linux/auth/authd/src/sabotage.rs",
        );
    } else if under("src/tests/container/") {
        rows.add(&["check", TEST_CONTAINER]);
        reason(rows, "stage 13's exit program: check, then test-container");
    } else if path == "tools/common/xtask/src/container.rs" {
        rows.add(IMAGE_ROW);
        rows.add(&[TEST_CONTAINER]);
        reason(
            rows,
            "test-container's judge: the image row, then test-container",
        );
    } else if under("src/kernel/")
        || under(&format!("{}/", crate::workspace::KERNEL_PARTS_PLACE))
        || under("src/boot/common/uefi/")
        || under("tools/common/xtask/")
        || image_crate
        || path == "Cargo.toml"
        || path == "Cargo.lock"
        || under(".cargo/")
    {
        rows.add(IMAGE_ROW);
        reason(rows, "in the image: the image row");
        machine_rows(path, rows);
        processor_rows(path, rows);
        rows.ask(
            "stage 7 or 8? then test-shell --arch x86_64 (zinc, --init ferrousli, the musl and \
             the glibc busybox) and test-vfs --arch x86_64 (ferrousli and musl busybox)",
        );
        rows.ask("stage 7? then test-threads --arch all");
        rows.ask(
            "stage 13 (namespaces, cgroups, reclaim, the OOM kill, seccomp)? then \
             test-container --arch all",
        );
        rows.ask("the loader, exec or ferrousli? then test-shell with Debian's dynamic busybox");
    } else if under("src/lib/") {
        rows.add(&["check", "test-boot --arch armv7a --smp 2"]);
        reason(rows, "a library no image crate uses: check and one boot");
    } else {
        rows.add(IMAGE_ROW);
        reason(
            rows,
            "no row of the table names this path, so the widest one; narrow it by hand if \
             you know better, and say why",
        );
    }
    area_rows(path, rows);
}

/// [`TEST_NINIT`], for what it is there to hold.
fn what_starts_linux(path: &str, rows: &mut Rows) {
    if NINIT.iter().any(|prefix| path.starts_with(prefix)) {
        rows.add(&[TEST_NINIT]);
        rows.reasons
            .push(format!("{path}: what starts Linux: test-ninit"));
    }
}

/// The rows an area of the tree adds to whatever its kind of path asked:
/// the memory-pressure row, the RAM scrubber's row, the driver model's row
/// and the Intel GPU's restart row.
fn area_rows(path: &str, rows: &mut Rows) {
    let under = |prefix: &str| path.starts_with(prefix);
    let reason = |rows: &mut Rows, why: &str| rows.reasons.push(format!("{path}: {why}"));
    let linux = crate::workspace::linux_part_file(path);
    if PRESSURED.iter().any(|prefix| under(prefix))
        || linux.is_some_and(|rel| PRESSURED_LINUX.iter().any(|prefix| rel.starts_with(prefix)))
    {
        rows.add(&[
            TEST_BTRFS_PRESSURE,
            TEST_BTRFS_PRESSURE_MAX,
            TEST_BTRFS_PRESSURE_FAST,
        ]);
        reason(
            rows,
            "the page cache, reclaim, the frame allocator, btrfs or the memory charge: \
             test-btrfs-pressure (docs/BTRFS-PRESSURE.md)",
        );
    }
    what_starts_linux(path, rows);
    if MINIMAL.iter().any(|prefix| under(prefix)) {
        rows.add(&[TEST_MINIMAL]);
        reason(
            rows,
            "what the least machine's memory goes to: test-minimal (docs/SMALL-MEMORY.md)",
        );
    }
    if STRESSED.iter().any(|prefix| under(prefix))
        || linux.is_some_and(|rel| rel.starts_with("fs/btrfs"))
    {
        rows.add(&[TEST_BTRFS_STRESS]);
        reason(rows, "btrfs: test-btrfs-stress, on a disk that fails");
    }
    if UNMAPPED.iter().any(|prefix| under(prefix)) {
        rows.add(&[TEST_EXIT_REGIONS]);
        reason(
            rows,
            "an address space's unmap, which an exit runs over every region: \
             test-exit-regions (F-112)",
        );
    }
    if reaches_mce_restart(path) {
        rows.add(TEST_MCE_RESTART);
        reason(
            rows,
            "a warm restart after a machine check: test-mce-restart",
        );
    }
    if reaches_mce_driver(path) {
        rows.add(TEST_MCE_DRIVER);
        reason(rows, "a driver's poison: test-mce-driver and its modes");
    }
    if reaches_mce_cmci(path) {
        rows.add(TEST_MCE_CMCI);
        reason(rows, "CMCI: test-mce-cmci and its modes");
    }
    if reaches_mce_pagecache(path) {
        rows.add(TEST_MCE_PAGECACHE);
        reason(
            rows,
            "the page cache's poison: test-mce-pagecache and its modes",
        );
    }
    if reaches_mce_copy(path) {
        rows.add(TEST_MCE_COPY);
        reason(
            rows,
            "the copy's machine-check recovery: test-mce-copy and its modes",
        );
    }
    if reaches_scrub(path) {
        rows.add(TEST_SCRUB);
        reason(
            rows,
            "the RAM scrubber's code: test-scrub on every architecture",
        );
    }
    if reaches_memkeep(path) {
        rows.add(TEST_MEMKEEP);
        reason(
            rows,
            "memkeep, the free-memory pacer: test-memkeep and its control",
        );
    }
    if DRIVER_MODEL.iter().any(|prefix| under(prefix)) {
        rows.add(TEST_DRIVER_MODEL);
        reason(
            rows,
            "the driver model: a device the kernel never named, on a personality=user kernel",
        );
    }
    if GPU_RESTARTED.iter().any(|prefix| under(prefix))
        || linux.is_some_and(|rel| rel.starts_with("interfaces/chardev/"))
    {
        rows.add(TEST_GPU_RESTART);
        reason(
            rows,
            "the Intel GPU's driver, its restart or its clients' path: test-restart --boot intel \
             and --boot intel-keeper, and test-intel-uapi (docs/INTEL-GPU.md §11, §12)",
        );
    }
}

/// The directories of the crates the kernel and the loader build, relative
/// to the workspace, from `cargo tree` for each architecture's two targets.
/// The kernel's graph is read with the run's build flags given to rustc as
/// its builds give them, since its manifest keys a table on one
/// (`docs/microkernel/CORE-WITHOUT-EXTENSIONS.md` §2): the reference
/// configuration's, every part in it, unless `--kernel-profile` or `--set`
/// chose otherwise.
fn image_crates() -> Result<BTreeSet<String>> {
    let root = paths::workspace_root();
    let configs = crate::cargo::manifest_cfg_configs(crate::flags::this_run()?);
    let mut found = BTreeSet::new();
    for arch in Arch::ALL {
        for (package, target) in [
            ("ferrix-kernel", arch.kernel_target()),
            ("ferrix-boot", arch.loader_target()),
        ] {
            let mut command = Command::new(crate::cargo::cargo());
            let _ = command
                .current_dir(&root)
                .args(["tree", "-q", "-p", package, "--target", target]);
            for config in &configs {
                let _ = command.args(["--config", config.as_str()]);
            }
            let output = command
                .args(["-e", "normal,build", "--prefix", "none"])
                .output()
                .map_err(|error| Error::new(format!("could not run cargo tree: {error}")))?;
            crate::cargo::finished(output.status, "cargo tree")?;
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let Some(path) = line
                    .rsplit_once('(')
                    .and_then(|(_, rest)| rest.strip_suffix(')'))
                else {
                    continue;
                };
                let path = std::path::Path::new(path.trim_end_matches(" (*)"));
                if let Ok(relative) = path.strip_prefix(&root) {
                    let _ = found.insert(relative.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    Ok(found)
}

/// What BACKLOG's landing rule calls cross-cutting: "nothing cross-cutting
/// (locks, the scheduler, the trap or system-call entry, memory
/// management)". A `main` that moved in any of these asks for the gate
/// again, whichever files the branch touches. Each entry is a module of
/// `src/kernel/core` (its `.rs` and its directory) or, ending in `/`, a
/// directory.
const CROSS_CUTTING: &[&str] = &[
    "src/kernel/core/sched",
    "src/kernel/core/trap",
    "src/kernel/core/mm",
    "src/kernel/core/user/",
    "src/kernel/core/smp",
    "src/kernel/core/sync",
    "src/lib/kernel/sync/",
];

/// The parts of an architecture's code that are the trap and system-call
/// entry and the switch: `src/kernel/core/arch/<arch>/<one of these>`.
const CROSS_CUTTING_ARCH: &[&str] = &["trap", "syscall", "entry", "switch"];

/// Whether a change to `path` is cross-cutting in BACKLOG's sense.
fn cross_cutting(path: &str) -> bool {
    let module = |name: &str| path == format!("{name}.rs") || path.starts_with(&format!("{name}/"));
    let listed = CROSS_CUTTING.iter().any(|entry| {
        if entry.ends_with('/') {
            path.starts_with(entry)
        } else {
            module(entry)
        }
    });
    let arch = path
        .strip_prefix("src/kernel/core/arch/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, part)| CROSS_CUTTING_ARCH.iter().any(|name| part.starts_with(name)));
    listed || arch
}

/// The certification item's manifest, whose `core` and `item` rings name
/// the kernel files, and whose `crates` the library crates, a change to
/// which the consultant reviews.
const MANIFEST: &str = "tools/common/data/certification-item.json";

/// The paths of `changed` that need the certification consultant's review
/// before `land.sh take` (`docs/CONVENTIONS.md`, *Changes to the certified
/// item go through review*): the manifest, `docs/certification/`,
/// `docs/sysml/`, `tools/common/data/`, a kernel file in the `core` or
/// `item` ring (`members`, relative to `src/kernel/core`, exact or `dir/**`),
/// any file of a `core` or `item` crate (`crates`, its directory: sources,
/// tests and `Cargo.toml` alike), and every path in `added_unsafe`.
fn needs_review(
    changed: &[String],
    members: &[String],
    crates: &[String],
    added_unsafe: &[String],
) -> Vec<String> {
    let in_ring = |path: &str| {
        path.strip_prefix("src/kernel/core/")
            .is_some_and(|relative| {
                members
                    .iter()
                    .any(|member| match member.strip_suffix("/**") {
                        Some(dir) => relative.starts_with(&format!("{dir}/")),
                        None => relative == member,
                    })
            })
    };
    changed
        .iter()
        .filter(|path| {
            path.as_str() == MANIFEST
                || path.starts_with("docs/certification/")
                || path.starts_with("docs/sysml/")
                || path.starts_with("tools/common/data/")
                || in_ring(path)
                || crates
                    .iter()
                    .any(|dir| path.starts_with(&format!("{}/", dir.trim_end_matches('/'))))
                || added_unsafe.contains(path)
        })
        .cloned()
        .collect()
}

/// The `core` and `item` rings' members, and the directories of the `core`
/// and `item` crates, read from the manifest itself.
fn ring_members() -> Result<(Vec<String>, Vec<String>)> {
    let interpreter = crate::check::python_interpreter()
        .ok_or_else(|| Error::new("no working Python interpreter on PATH"))?;
    let output = Command::new(interpreter)
        .current_dir(paths::workspace_root())
        .args([
            "-c",
            "import json, sys\n\
             manifest = json.load(open(sys.argv[1], encoding='utf-8'))\n\
             rings = manifest['rings']\n\
             crates = manifest.get('crates', {}).get('members', {}).values()\n\
             print('\\n'.join(['file ' + m for r in ('core', 'item') for m in rings[r]['members']]\n\
                 + ['crate ' + c['path'] for c in crates if c['ring'] in ('core', 'item')]))",
            MANIFEST,
        ])
        .output()
        .map_err(|error| Error::new(format!("could not read {MANIFEST}: {error}")))?;
    crate::cargo::finished(output.status, "reading the certification item's rings")?;
    let mut members = Vec::new();
    let mut crates = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some(member) = line.strip_prefix("file ") {
            members.push(member.to_owned());
        } else if let Some(dir) = line.strip_prefix("crate ") {
            crates.push(dir.to_owned());
        }
    }
    Ok((members, crates))
}

/// The kernel files to which the commits since `since` add a line holding
/// `unsafe`.
fn added_unsafe(since: &str) -> Result<Vec<String>> {
    let output = Command::new("git")
        .current_dir(paths::workspace_root())
        .args([
            "diff",
            "--unified=0",
            &format!("{since}...HEAD"),
            "--",
            "src/kernel",
            crate::workspace::KERNEL_PARTS_PLACE,
        ])
        .output()
        .map_err(|error| Error::new(format!("could not run git diff: {error}")))?;
    crate::cargo::finished(output.status, "git diff")?;
    let mut found = Vec::new();
    let mut file = None;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some(path) = line.strip_prefix("+++ b/") {
            file = Some(path.to_owned());
        } else if line.starts_with('+')
            && !line.starts_with("+++")
            && line.contains("unsafe")
            && let Some(path) = file.take()
        {
            found.push(path);
        }
    }
    Ok(found)
}

/// The files changed between `from` and `to`.
fn changed(from: &str, to: &str) -> Result<Vec<String>> {
    let output = Command::new("git")
        .current_dir(paths::workspace_root())
        .args(["diff", "--name-only", &format!("{from}...{to}")])
        .output()
        .map_err(|error| Error::new(format!("could not run git diff: {error}")))?;
    crate::cargo::finished(output.status, "git diff --name-only")?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect())
}

/// `gate-rows`: print the rows for the branch's changes since `--since`, or
/// with `--moved`, whether a rebase onto `main` asks for a gate again.
///
/// # Errors
///
/// No `--since`, or git or cargo failing.
pub(crate) fn run(args: &Args) -> Result<()> {
    let since = args
        .since
        .as_deref()
        .ok_or_else(|| Error::new("gate-rows needs --since <ref>, the branch's base (develop)"))?;
    let branch = changed(since, "HEAD")?;
    // First, since it holds whether the gate stands or not.
    let (members, crates) = ring_members()?;
    let review = needs_review(&branch, &members, &crates, &added_unsafe(since)?);
    if !review.is_empty() {
        println!(
            "needs the certification consultant's review before land.sh take \
             (docs/CONVENTIONS.md):"
        );
        for path in &review {
            println!("  {path}");
        }
    }
    if let Some(old) = args.moved.as_deref() {
        let moved = changed(old, since)?;
        let both: Vec<&String> = branch.iter().filter(|path| moved.contains(path)).collect();
        let crossing: Vec<&String> = moved.iter().filter(|path| cross_cutting(path)).collect();
        for path in &crossing {
            println!(
                "re-gate: {since} moved in {path}, cross-cutting (docs/BACKLOG.md, Landing on main)"
            );
        }
        if both.is_empty() && crossing.is_empty() {
            println!(
                "none of the {} files changed between {old} and {since} is one of the branch's {}: \
                 the gate stands (docs/CONVENTIONS.md, rule 3); say so in the report",
                moved.len(),
                branch.len()
            );
            return Ok(());
        }
        if !both.is_empty() {
            println!("{since} moved in files the branch changes; gate again:");
            for path in both {
                println!("  {path}");
            }
        }
    }
    let rows = rows(&branch, &image_crates()?);
    println!(
        "{} paths changed since {since}; docs/BACKLOG.md, What a landing runs:",
        branch.len()
    );
    for reason in &rows.reasons {
        println!("  {reason}");
    }
    println!("\nrun:");
    for command in &rows.commands {
        println!("  cargo xtask {command}");
    }
    if !rows.questions.is_empty() {
        println!("\nand if the change is one of these, add what it says:");
        for question in &rows.questions {
            println!("  {question}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restricted_exits_barrier_owes_the_build_that_decides_none() {
        let rows = rows_of(&["src/kernel/core/syscall/region_check.rs"]);
        assert!(
            rows.commands
                .iter()
                .any(|row| row.contains("mitigations=off"))
        );
    }

    fn rows_of(paths: &[&str]) -> Rows {
        let crates = BTreeSet::from(["src/lib/proto/blkring".to_owned()]);
        rows(
            &paths
                .iter()
                .map(|path| (*path).to_owned())
                .collect::<Vec<_>>(),
            &crates,
        )
    }

    #[test]
    fn the_moved_cpu_online_entry_still_reaches_quarantine() {
        // CRATE-SPLIT.md S1: the settings part's file keeps its row.
        let moved = format!(
            "{}/settings/settings/cpu_online.rs",
            crate::workspace::KERNEL_PARTS_PLACE
        );
        assert!(reaches_quarantine(&moved));
        assert!(!reaches_quarantine(
            "src/kernel/core/settings/cpu_online.rs"
        ));
    }

    #[test]
    fn a_docs_change_runs_only_the_docs_steps() {
        let rows = rows_of(&[
            "docs/BACKLOG.md",
            "README.md",
            "docs/sysml/10-roadmap.sysml",
        ]);
        assert_eq!(rows.commands, ["check-docs"]);
    }

    #[test]
    fn docs_beside_code_change_nothing_about_the_code_row() {
        let rows = rows_of(&["docs/BACKLOG.md", "src/kernel/core/main.rs"]);
        assert_eq!(rows.commands, IMAGE_ROW);
    }

    #[test]
    fn a_kernel_crate_in_src_lib_is_the_image_row_and_another_lib_one_boot() {
        assert_eq!(
            rows_of(&["src/lib/proto/blkring/src/lib.rs"]).commands,
            IMAGE_ROW
        );
        assert_eq!(
            rows_of(&["src/lib/proto/other/src/lib.rs"]).commands,
            ["check", "test-boot --arch armv7a --smp 2"]
        );
    }

    #[test]
    fn the_page_cache_and_btrfs_add_the_pressure_row_and_other_kernel_code_does_not() {
        for path in [
            &crate::workspace::linux_part_path("fs/pages.rs"),
            "src/kernel/core/user/cache.rs",
            "src/kernel/core/mm.rs",
            &crate::workspace::linux_part_path("fs/btrfs_write_check.rs"),
            "src/lib/fs/btrfs/vfs/src/rw.rs",
            "src/kernel/core/object/quota.rs",
        ] {
            let rows = rows_of(&[path]);
            assert!(
                rows.commands.iter().any(|c| c == TEST_BTRFS_PRESSURE),
                "{path}"
            );
        }
        let rows = rows_of(&["src/kernel/core/main.rs"]);
        assert!(!rows.commands.iter().any(|c| c == TEST_BTRFS_PRESSURE));
    }

    #[test]
    fn the_least_machines_memory_adds_the_minimal_row() {
        for path in [
            "src/kernel/core/mm/initrd_cut.rs",
            "src/boot/common/bios/main.rs",
            "tools/common/xtask/src/minimal.rs",
        ] {
            assert!(
                rows_of(&[path]).commands.iter().any(|c| c == TEST_MINIMAL),
                "{path}"
            );
        }
        let rows = rows_of(&["src/kernel/core/main.rs"]);
        assert!(!rows.commands.iter().any(|c| c == TEST_MINIMAL));
    }

    #[test]
    fn what_starts_linux_adds_the_native_inits_row() {
        for path in [
            "src/user/system/native/ninit/src/main.rs",
            "src/user/system/native/linuxd/src/main.rs",
            "src/lib/proto/linux-start/src/lib.rs",
            "src/kernel/core/partition_start.rs",
        ] {
            assert!(
                rows_of(&[path]).commands.iter().any(|c| c == TEST_NINIT),
                "{path}"
            );
        }
    }

    #[test]
    fn btrfs_and_its_stress_test_add_the_stress_row() {
        for path in [
            "src/lib/fs/btrfs/write/src/fs.rs",
            &crate::workspace::linux_part_path("fs/btrfs.rs"),
            "src/tests/btrfs-stress/src/main.rs",
            "tools/common/xtask/src/faulty_disk.rs",
        ] {
            let rows = rows_of(&[path]);
            assert!(
                rows.commands.iter().any(|c| c == TEST_BTRFS_STRESS),
                "{path}"
            );
        }
        let rows = rows_of(&["src/kernel/core/user/cache.rs"]);
        assert!(!rows.commands.iter().any(|c| c == TEST_BTRFS_STRESS));
    }

    #[test]
    fn the_copys_recovery_adds_its_row() {
        for path in [
            "src/kernel/core/syscall/uaccess.rs",
            "src/kernel/core/arch/x86_64/copy_mc.rs",
            "src/tests/mce-copy/src/main.rs",
        ] {
            let rows = rows_of(&[path]);
            assert!(
                TEST_MCE_COPY
                    .iter()
                    .all(|row| rows.commands.iter().any(|c| c == row)),
                "{path}"
            );
        }
        let rows = rows_of(&["src/kernel/core/main.rs"]);
        assert!(!rows.commands.iter().any(|c| c == TEST_MCE_COPY[0]));
    }

    #[test]
    fn the_scrubber_adds_its_row_and_other_kernel_code_does_not() {
        for path in [
            "src/kernel/core/mm/scrub.rs",
            "src/kernel/core/arch/aarch64/scrub.rs",
            "src/user/system/native/memscrub/src/main.rs",
        ] {
            let rows = rows_of(&[path]);
            assert!(
                TEST_SCRUB
                    .iter()
                    .all(|row| rows.commands.iter().any(|c| c == row)),
                "{path}"
            );
        }
        let rows = rows_of(&["src/kernel/core/main.rs"]);
        assert!(!rows.commands.iter().any(|c| c == TEST_SCRUB[0]));
    }

    #[test]
    fn memkeep_adds_its_row_and_memscrub_does_not() {
        for path in [
            "src/user/system/native/memkeep/src/main.rs",
            "src/user/system/linux/init/units/memkeep.service",
            "tools/common/xtask/src/memkeep.rs",
        ] {
            let rows = rows_of(&[path]);
            assert!(rows.commands.iter().any(|c| c == TEST_MEMKEEP[0]), "{path}");
        }
        let rows = rows_of(&["src/user/system/native/memscrub/src/main.rs"]);
        assert!(!rows.commands.iter().any(|c| c == TEST_MEMKEEP[0]));
    }

    #[test]
    fn the_kernel_and_the_tool_add_check_fatal_alloc() {
        for path in [
            "src/kernel/core/object/job.rs",
            "tools/common/check/check-fatal-alloc-boot.py",
            "tools/common/xtask/src/fatal_alloc.rs",
        ] {
            let rows = rows_of(&[path]);
            assert!(
                rows.commands.iter().any(|c| c == TEST_FATAL_ALLOC),
                "{path}"
            );
        }
        let rows = rows_of(&["docs/BACKLOG.md"]);
        assert!(!rows.commands.iter().any(|c| c == TEST_FATAL_ALLOC));
    }

    #[test]
    fn generic_publication_and_devmgrs_start_add_the_driver_model_row() {
        for path in [
            "src/kernel/core/discovery/tree.rs",
            "src/kernel/core/discovery/devmgr.rs",
            "src/user/system/native/devmgr/src/generic.rs",
            "src/user/system/native/drivers/test/seconds/src/main.rs",
            "tools/common/xtask/src/driver_model.rs",
        ] {
            let rows = rows_of(&[path]);
            assert!(
                rows.commands.iter().any(|c| c == TEST_DRIVER_MODEL[0]),
                "{path}"
            );
        }
        let rows = rows_of(&["src/user/system/native/devmgr/src/main.rs"]);
        assert!(!rows.commands.iter().any(|c| c == TEST_DRIVER_MODEL[0]));
    }

    #[test]
    fn the_intel_driver_and_its_restart_path_add_the_gpu_restart_row() {
        for path in [
            "src/user/system/native/drivers/gpu/intel/src/main.rs",
            "src/lib/drivers/gpu/intel-xelp/src/backend.rs",
            "src/user/system/native/devmgr/src/main.rs",
            &crate::workspace::linux_part_path("interfaces/chardev/mod.rs"),
            "tools/common/xtask/src/restart/intel.rs",
        ] {
            let rows = rows_of(&[path]);
            for row in TEST_GPU_RESTART {
                assert!(rows.commands.iter().any(|c| c == row), "{path}: {row}");
            }
        }
        let rows = rows_of(&["src/kernel/core/main.rs"]);
        assert!(!rows.commands.iter().any(|c| c == TEST_GPU_RESTART[0]));
    }

    #[test]
    fn a_path_the_table_does_not_name_gets_the_widest_row() {
        let rows = rows_of(&["src/user/apps/no-such-app/build.sh"]);
        assert_eq!(rows.commands, IMAGE_ROW);
        assert!(rows.reasons[0].contains("no row of the table"));
    }

    #[test]
    fn rows_are_joined_without_repeats() {
        let rows = rows_of(&[
            "src/user/system/linux/auth/authd/src/main.rs",
            "src/kernel/core/main.rs",
        ]);
        assert_eq!(rows.commands.iter().filter(|c| *c == "check").count(), 1);
        assert_eq!(
            rows.commands.last().map(String::as_str),
            Some("test-settings")
        );
    }

    #[test]
    fn stage_13s_exit_program_and_its_judge_run_test_container() {
        assert_eq!(
            rows_of(&["src/tests/container/src/main.rs"]).commands,
            ["check", "test-container --arch all"]
        );
        let judge = rows_of(&["tools/common/xtask/src/container.rs"]);
        assert_eq!(
            judge.commands.last().map(String::as_str),
            Some("test-container --arch all")
        );
        assert!(
            judge
                .commands
                .iter()
                .any(|c| c == "build --arch all --release")
        );
    }

    #[test]
    fn the_first_processes_and_the_servers_have_their_rows() {
        let rows = rows_of(&["src/kernel/core/boot_authority.rs"]);
        assert!(
            rows.commands
                .iter()
                .any(|c| c == "test-first-processes --personality user")
        );
        let rows = rows_of(&["src/lib/fs/fsproto/src/wire.rs"]);
        assert!(
            rows.commands
                .iter()
                .any(|c| c == "test-btrfsd --personality user --set fs=server")
        );
        let rows = rows_of(&["src/lib/proto/netswitch/src/lib.rs"]);
        assert!(
            rows.commands
                .iter()
                .any(|c| c == "test-netd --personality user")
        );
    }

    #[test]
    fn ferrousli_ports_add_the_network_rows() {
        let rows = rows_of(&["src/user/system/linux/ferrousli/tools/ports/curl/build.sh"]);
        assert!(rows.commands.iter().any(|c| c == "test-net --arch all"));
        assert_eq!(rows.commands[0], "check --ferrousli");
    }

    #[test]
    fn a_main_moved_in_locks_scheduling_traps_or_memory_is_cross_cutting() {
        for path in [
            "src/kernel/core/sched/queue.rs",
            "src/kernel/core/sched.rs",
            "src/kernel/core/mm.rs",
            "src/kernel/core/mm/space.rs",
            "src/kernel/core/trap.rs",
            "src/kernel/core/sync.rs",
            "src/kernel/core/smp/ipi.rs",
            "src/kernel/core/user/copy.rs",
            "src/kernel/core/arch/x86_64/syscall.rs",
            "src/kernel/core/arch/aarch64/trap/vectors.rs",
            "src/kernel/core/arch/armv7a/switch.rs",
            "src/lib/kernel/sync/src/lib.rs",
        ] {
            assert!(cross_cutting(path), "{path}");
        }
        for path in [
            "src/kernel/core/mmio.rs",
            "src/kernel/core/fs/tmpfs.rs",
            "src/kernel/core/arch/x86_64/cpu.rs",
            "docs/BACKLOG.md",
        ] {
            assert!(!cross_cutting(path), "{path}");
        }
    }

    #[test]
    fn review_is_asked_for_the_rings_the_evidence_and_new_unsafe() {
        let members = vec!["audit.rs".to_owned(), "arch/**".to_owned()];
        let crates = vec!["src/lib/fs/btrfs/format".to_owned()];
        let changed: Vec<String> = [
            "src/lib/fs/btrfs/format/Cargo.toml",
            "src/lib/fs/btrfs/vfs/src/lib.rs",
            "src/kernel/core/audit.rs",
            "src/kernel/core/arch/x86_64/cpu.rs",
            "src/kernel/core/fs/tmpfs.rs",
            "src/kernel/core/net/tcp.rs",
            "docs/certification/ITEM.md",
            "docs/sysml/10-roadmap.sysml",
            "tools/common/data/certification-item.json",
            "docs/BACKLOG.md",
            "tools/common/xtask/src/main.rs",
        ]
        .map(str::to_owned)
        .to_vec();
        let unsafe_added = vec!["src/kernel/core/net/tcp.rs".to_owned()];
        assert_eq!(
            needs_review(&changed, &members, &crates, &unsafe_added),
            [
                "src/lib/fs/btrfs/format/Cargo.toml",
                "src/kernel/core/audit.rs",
                "src/kernel/core/arch/x86_64/cpu.rs",
                "src/kernel/core/net/tcp.rs",
                "docs/certification/ITEM.md",
                "docs/sysml/10-roadmap.sysml",
                "tools/common/data/certification-item.json",
            ]
        );
    }

    #[test]
    fn the_machine_checks_code_adds_test_mce() {
        let rows = rows_of(&["src/kernel/core/arch/x86_64/paranoid/check.rs"]);
        assert!(
            rows.commands.ends_with(
                &TEST_MCE
                    .iter()
                    .map(|row| (*row).to_owned())
                    .collect::<Vec<_>>()
            )
        );
        assert_eq!(
            rows_of(&["src/kernel/core/arch/x86_64/pcid.rs"]).commands,
            IMAGE_ROW
        );
        assert!(
            rows_of(&["src/kernel/core/arch/x86_64/apic.rs"])
                .commands
                .ends_with(
                    &TEST_MCE_CMCI
                        .iter()
                        .map(|row| (*row).to_owned())
                        .collect::<Vec<_>>()
                )
        );
    }

    #[test]
    fn the_parking_code_adds_the_smt_rows() {
        let rows = rows_of(&["src/kernel/core/arch/x86_64/smp/topology.rs"]);
        assert!(
            rows.commands.ends_with(
                &TEST_SMT
                    .iter()
                    .map(|row| (*row).to_owned())
                    .collect::<Vec<_>>()
            )
        );
        assert!(rows_of(&["src/kernel/core/smp/check.rs"]).commands == IMAGE_ROW);
    }

    #[test]
    fn both_x86_accelerators_are_named_in_the_image_row() {
        assert!(IMAGE_ROW.contains(&"test-boot --arch x86_64 --accel tcg"));
        assert!(IMAGE_ROW.contains(&"test-boot --arch x86_64 --accel kvm"));
    }
}
