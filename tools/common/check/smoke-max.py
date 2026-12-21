#!/usr/bin/env python3
"""Boot max on virt with SMMUv3 or q35 with VT-d and exercise linuxd and btrfsd.

python tools/common/check/smoke-max.py --arch aarch64 --init /path/to/busybox
Use --boot-only for the boot subset. --serial checks a saved test-boot log.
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
        r"\bprofile=max\b[^\n]*\bpersonality=user\b[^\n]*\bfs=server\b",
        rf"iommu\s+{units} translating, 0 remapping only, 0 left alone",
        rf"iommu\s+{units.replace(' and ', ', ')}; [1-9]\d* PCI functions behind one, "
        r"0 of them untranslated, 0 bypassing(?:, \d+ root complex)?, 0 unresolved",
        r"iommu\s+0 DMA faults recorded that no check provoked, 0 of them unit events other "
        r"than a refused access, across 1 units that translate or remap \(1 translating\)",
        r"iommu\s+K14 at no memory: pci .*refused attachment gave no domain and left nothing attached",
        r"FERRIX-BOOT-OK stages 1-12",
    ]
    if text.count("FERRIX-BOOT-OK") != 1:
        raise ValueError("expected one complete checked boot")
    for pattern in required:
        if not re.search(pattern, text):
            raise ValueError(f"{arch} missing boot evidence for {pattern}")


def self_test():
    for arch, pc, arm in (("x86_64", 1, 0), ("aarch64", 0, 1)):
        good = f"""build    profile=max level=none personality=user fs=server checks=on
iommu    {pc} VT-d units and {arm} SMMUv3s translating, 0 remapping only, 0 left alone
iommu    {pc} VT-d units, {arm} SMMUv3s; 4 PCI functions behind one, 0 of them untranslated, 0 bypassing, 0 unresolved
iommu    K14 at no memory: pci 0000:00:01.0's refused attachment gave no domain and left nothing attached
iommu    0 DMA faults recorded that no check provoked, 0 of them unit events other than a refused access, across 1 units that translate or remap (1 translating)
FERRIX-BOOT-OK stages 1-12"""
        check_boot(good, arch)
        for old, new in (("profile=max", "profile=none"), ("4 PCI", "0 PCI"), ("0 of them untranslated", "1 of them untranslated"),
                         ("0 bypassing", "1 bypassing"), ("0 unresolved", "1 unresolved"),
                         ("no domain", "an untranslated domain"), ("0 DMA", "1 DMA"),
                         ("1 translating", "0 translating"), ("BOOT-OK", "BOOT-UNCHECKED")):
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
    args = parser.parse_args()
    if args.self_test:
        return
    if args.serial:
        check_boot(args.serial.read_text(errors="replace"), args.arch)
        return
    common = ["--arch", args.arch, "--kernel-profile", "max", "--memory", "1024", "--accel", "tcg"]
    serial = ROOT / "build" / args.arch / "serial.log"
    rows = [("test-boot", [])]
    if args.init:
        for name in ("test-linuxd", "test-btrfsd"):
            rows.append((name, ["--init", str(args.init.resolve(strict=True))]))
    for name, extra in rows:
        subprocess.run(["cargo", "xtask", name, *common, *extra], cwd=ROOT, check=True)
        if name == "test-boot":
            check_boot(serial.read_text(errors="replace"), args.arch)


if __name__ == "__main__":
    main()
