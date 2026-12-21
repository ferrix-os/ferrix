#!/usr/bin/env python3
"""Boot max on virt with SMMUv3 or q35 with VT-d and exercise linuxd and btrfsd.

python tools/common/check/smoke-max.py --arch aarch64 --init /path/to/busybox
Use --boot-only for the boot subset. --serial checks a saved test-boot log.
Add --dep-info path/to/ferrix-kernel.d to check the matching Cargo build.
"""
import argparse
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[3]


def check_boot(text, arch):
    """Require actual translation on the default QEMU machine, even if a generic boot can skip it."""
    units = "0 VT-d units and 1 SMMUv3s" if arch == "aarch64" else "1 VT-d units and 0 SMMUv3s"
    required = [
        r"core obj +21 cases of jobs, quotas and a process",
        r"\bprofile=max\b[^\n]*\bpersonality=user\b[^\n]*\bfs=server\b",
        rf"iommu\s+{units} translating, 0 remapping only, 0 left alone",
        rf"iommu\s+{units.replace(' and ', ', ')}; [1-9]\d* PCI functions behind one, "
        r"0 of them untranslated, 0 bypassing(?:, \d+ root complex)?, 0 unresolved",
        r"iommu\s+0 faults recorded in an unchecked boot, 0 of them not a refused DMA access "
        r"\(interrupt requests' included\), across 1 units that translate or remap",
        r"iommu\s+1 units reserved, none of [1-9]\d* published apertures over one or over the memory map, "
        r"and an aperture minted over one withheld",
        r"lift-calls\s+20 refusals held",
        r"btrfs-rw\s+\w+ filled with [1-9]\d* bytes until ENOSPC, synced, emptied and written again",
        r"btrfs-rw\s+\w+ written and remounted: [1-9]\d* files \([1-9]\d* bytes\) and "
        r"[1-9]\d* directories read back as they were written",
        r"linuxd\s+root built",
        r"linuxd\s+booted",
        r"iommu\s+K14 at no memory: pci .*refused attachment gave no domain and left nothing attached",
        r"FERRIX-BOOT-UNCHECKED stages 1-12 brought up, the self-checks that run a Linux program not built: personality=user",
    ]
    if arch == "x86_64":
        required += [
            r"iommu\s+vt-d unit .*queue on, remapping on .*CFIS=0 read back",
            r"remap\s+edu's forged messages refused: .*faulted 0x25 and arrived nowhere, "
            r".*faulted 0x26 and arrived nowhere; its own remapped message delivered",
        ]
    if text.count("FERRIX-BOOT-") != 1:
        raise ValueError("expected one complete micro boot")
    for pattern in required:
        if not re.search(pattern, text):
            raise ValueError(f"{arch} missing boot evidence for {pattern}")


LINKED = ("/kernel/interfaces/lib.rs", "/kernel/services/driver-catalog/lib.rs", "/kernel/services/pci-hosts/lib.rs", "/kernel/services/first-image/lib.rs", "/kernel/services/partition-memory/lib.rs", "/kernel/services/partition-devices/lib.rs", "/kernel/services/boot-authority/lib.rs")


def check_dependencies(text, arch):
    """Use the final binary's Cargo dep-info, including its transitive dependencies."""
    text = text.replace("\\", "/")
    pc = {"vtd", "amdvi", "ivrs", "remapping"}
    arm = {"smmuv3"}
    expected = arm if arch == "aarch64" else pc
    actual = {name for name in pc | arm | {"riscv"} if f"/core/iommu/{name}.rs" in text}
    if actual != expected:
        raise ValueError(f"{arch} expected {sorted(expected)} IOMMU modules, found {sorted(actual)}")
    for path in LINKED:
        if path not in text:
            raise ValueError(f"{arch} missing linked service source {path}")
    for path in ("/src/lib/fs/common/vfs/", "/core/syscall/program.rs"):
        if path in text:
            raise ValueError(f"kernel still depends on {path}")


def check_devices(text, arch):
    """The default test-vm-max disks and handoff, one cold boot only."""
    check_boot(text, arch)
    nodes, disks = (5, "abc") if arch == "aarch64" else (15, "abcd")
    count = len(disks)
    evidence = [
        rf"devices +{nodes} nodes .*? [1-9]\d* refusals as specified; {nodes} published\b",
        r"drv jobs +1 jobs of drivers\.slice read as sealed",
        r"partmgr +btrfsd started, its image's digest checked",
        r"partmgr +ready: 1 partitions, 0 devices held",
        rf"devmgr +given {nodes} devices, 0 of a safety partition's kept back",
        r"devmgr +started: its channels go to linuxd",
        r"devmgr +missing and wrong-type starters refused",
        rf"devmgr +{count} started, 0 failed\b",
        r"btrfs +the fixture is mounted at /mnt",
        r"btrfs-rw +vdc written and remounted:",
        r"vm-max complete",
        r"linuxd +ended with Some\(0\)",
    ]
    for pattern in evidence:
        if len(re.findall(pattern, text)) != 1:
            raise ValueError(f"{arch} expected exactly one {pattern}")
    volumes = re.findall(r"btrfsd +(vd[a-z]) is up;", text)
    if sorted(volumes) != ["vd" + letter for letter in disks]:
        raise ValueError(f"{arch} unexpected volumes {volumes}")
    if len(re.findall(r"served +a next driver accepted;", text)) != count:
        raise ValueError(f"{arch} wrong number of accepted drivers")
    if len(re.findall(r"devmgr +\d+ started, \d+ failed", text)) != 1:
        raise ValueError("conflicting driver reports")


def device_controls(text, arch):
    """Each corrupted copy of a passing serial log must fail independently."""
    check_devices(text, arch)
    changes = [
        (r"devices +\d+ nodes", "devices 0 nodes"),
        (r"drivers\.slice read as sealed", "drivers.slice not sealed"),
        (r"its image's digest checked", "digest skipped"),
        (r"devmgr +given \d+ devices", "devmgr given 0 devices"),
        (r"0 of a safety partition's kept back", "1 of a safety partition's kept back"),
        (r"its channels go to linuxd", "no channels"),
        (r"missing and wrong-type starters refused", "starter accepted"),
        (r"served +a next driver accepted;", "driver missing"),
        (r"vdb is up;", "vda is up;"),
        (r"started, 0 failed", "started, 1 failed"),
        (r"vdc written and remounted:", "vdc never remounted"),
    ]
    for pattern, replacement in changes:
        bad, changed = re.subn(pattern, replacement, text, count=1)
        if changed != 1:
            raise AssertionError(f"control missed {pattern}")
        try:
            check_devices(bad, arch)
        except ValueError:
            continue
        raise AssertionError(f"accepted corrupted device evidence for {pattern}")
    print(f"{arch} device handoff passed and {len(changes)} corrupted logs rejected")


def self_test():
    for arch, pc, arm in (("x86_64", 1, 0), ("aarch64", 0, 1)):
        deps = "/core/iommu/smmuv3.rs" if arm else " ".join(
            f"/core/iommu/{name}.rs" for name in ("vtd", "amdvi", "ivrs", "remapping")
        )
        deps += " " + " ".join(LINKED)
        check_dependencies(deps, arch)
        for bad in ("", *(deps.replace(path, "") for path in LINKED), deps + " /core/iommu/riscv.rs", deps + " /src/lib/fs/common/vfs/src/lib.rs",
                    deps + " /core/syscall/program.rs", deps + " /core/iommu/" + ("vtd.rs" if arm else "smmuv3.rs")):
            try:
                check_dependencies(bad, arch)
            except ValueError:
                continue
            raise AssertionError(f"accepted dep-info {bad}")
        good = f"""build    profile=max level=none personality=user fs=server checks=on
core obj 21 cases of jobs, quotas and a process's core with kernel objects alone
iommu    {pc} VT-d units and {arm} SMMUv3s translating, 0 remapping only, 0 left alone
iommu    {pc} VT-d units, {arm} SMMUv3s; 4 PCI functions behind one, 0 of them untranslated, 0 bypassing, 0 unresolved
iommu    K14 at no memory: pci 0000:00:01.0's refused attachment gave no domain and left nothing attached
iommu    0 faults recorded in an unchecked boot, 0 of them not a refused DMA access (interrupt requests' included), across 1 units that translate or remap
iommu    1 units reserved, none of 4 published apertures over one or over the memory map, and an aperture minted over one withheld
lift-calls 20 refusals held
btrfs-rw vdc filled with 13299712 bytes until ENOSPC, synced, emptied and written again
btrfs-rw vdc written and remounted: 8 files (10997256 bytes) and 2 directories read back as they were written
linuxd   root built
linuxd   booted
FERRIX-BOOT-UNCHECKED stages 1-12 brought up, the self-checks that run a Linux program not built: personality=user"""
        extra = ()
        if pc:
            good += """
iommu    vt-d unit 0xfed90000: translating (three-level), queue on, remapping on (256 entries), CFIS=0 read back
remap    edu's forged messages refused: two faulted 0x25 and arrived nowhere, one faulted 0x26 and arrived nowhere; its own remapped message delivered"""
            extra = (("remapping on (", "remapping off ("), ("0x25", "0x00"),
                     ("0x26", "0x00"), ("message delivered", "message lost"))
        check_boot(good, arch)
        for old, new in extra + (("profile=max", "profile=none"), ("4 PCI", "0 PCI"), ("0 of them untranslated", "1 of them untranslated"),
                         ("0 bypassing", "1 bypassing"), ("0 unresolved", "1 unresolved"),
                         ("no domain", "an untranslated domain"), ("0 faults", "1 faults"),
                         ("1 units reserved", "0 units reserved"), ("20 refusals", "19 refusals"),
                         ("21 cases", "19 cases"), ("ENOSPC", "EIO"), ("8 files", "0 files"),
                         ("BOOT-UNCHECKED", "BOOT-OK"), ("booted", "failed"), ("root built", "failed")):
            try:
                check_boot(good.replace(old, new), arch)
            except ValueError:
                continue
            raise AssertionError(f"accepted {new}")


def main():
    self_test()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arch", choices=("aarch64", "x86_64"), required=True)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--self-test", action="store_true")
    mode.add_argument("--init", type=Path)
    mode.add_argument("--serial", type=Path)
    mode.add_argument("--boot-only", action="store_true")
    mode.add_argument("--devices", action="store_true", help="boot test-vm-max and check device handoff")
    mode.add_argument("--device-log", type=Path, help="check a saved test-vm-max serial log")
    parser.add_argument("--dep-info", type=Path)
    args = parser.parse_args()
    if args.device_log:
        device_controls(args.device_log.read_text(errors="replace"), args.arch)
    if args.dep_info and (args.self_test or args.serial or args.device_log):
        check_dependencies(args.dep_info.read_text(), args.arch)
    if args.self_test or args.device_log:
        return
    if args.serial:
        check_boot(args.serial.read_text(errors="replace"), args.arch)
        return
    common = ["--arch", args.arch, "--kernel-profile", "max", "--memory", "1024", "--accel", "tcg"]
    serial = ROOT / "build" / args.arch / "serial.log"
    if args.devices:
        subprocess.run(["cargo", "xtask", "test-vm-max", *common], cwd=ROOT, check=True)
        device_controls(serial.read_text(errors="replace"), args.arch)
        if args.dep_info:
            check_dependencies(args.dep_info.read_text(), args.arch)
        return
    rows = [("test-boot", [])]
    if args.init:
        for name in ("test-linuxd", "test-btrfsd"):
            rows.append((name, ["--init", str(args.init.resolve(strict=True))]))
    for name, extra in rows:
        subprocess.run(["cargo", "xtask", name, *common, *extra], cwd=ROOT, check=True)
        if name == "test-boot":
            check_boot(serial.read_text(errors="replace"), args.arch)
            if args.dep_info:
                check_dependencies(args.dep_info.read_text(), args.arch)


if __name__ == "__main__":
    main()
