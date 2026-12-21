#!/usr/bin/env python3
"""Check x86 max IORT refusal on QEMU q35 using a test-boot image.

Run after smoke-max.py --arch x86_64 --boot-only. Supply the same EDK2
--code and --vars files used by xtask. Only the early boot is observed.
"""
import argparse
from pathlib import Path
import re
import struct
import subprocess
import time

ROOT = Path(__file__).resolve().parents[3]
CPU = ("qemu64,+pdpe1gb,+smep,+smap,+umip,+rdrand,+rdseed,+ssse3,+sse4.1,+sse4.2,+popcnt,"
       "+cx16,+movbe,+xsave,+xsaveopt,+avx,+avx2,+f16c,+fma,+bmi1,+bmi2,+abm,+pclmulqdq,"
       "+aes,+x2apic,+rdtscp,+rdpid")
REFUSAL = "unsupported IOMMU description for this kernel: IORT"
PROGRAMMED = "1 VT-d units and 0 SMMUv3s translating"
NO_UNIT = "0 VT-d units and 0 SMMUv3s translating"


def iort(node):
    # QEMU supplies the 36-byte ACPI header and checksum. The node layout
    # follows src/lib/platform/acpi/src/iort.rs. No MMIO at this base is needed.
    header = struct.pack("<III", int(node), 48, 0)
    if not node:
        return header
    smmu = bytearray(68)
    struct.pack_into("<BH", smmu, 0, 4, len(smmu))
    struct.pack_into("<Q", smmu, 16, 0x9050000)
    return header + smmu


def run(args, name, vtd, table):
    log = args.out / (name + ".log")
    cmd = [args.qemu, "-accel", "tcg", "-machine", "q35", "-cpu", CPU, "-m", "1024",
           "-smp", "4", "-monitor", "none", "-display", "none", "-serial", "stdio",
           "-no-reboot", "-snapshot", "-net", "none", "-trace", "enable=vtd_reg_write",
           "-drive", f"if=pflash,format=raw,readonly=on,file={args.code}",
           "-drive", f"if=pflash,format=raw,file={args.vars}",
           "-drive", f"format=raw,file={args.image},if=none,id=disk",
           "-device", "ide-hd,drive=disk,bus=ide.0,bootindex=0"]
    if vtd:
        cmd += ["-device", "intel-iommu,intremap=on,eim=off,aw-bits=39"]
    if table is not None:
        payload = args.out / (name + ".bin")
        payload.write_bytes(table)
        cmd += ["-acpitable", f"sig=IORT,rev=1,data={payload.name}"]

    with log.open("wb") as stream, subprocess.Popen(
        cmd, cwd=args.out, stdout=stream, stderr=subprocess.STDOUT
    ) as proc:
        try:
            deadline = time.monotonic() + 100
            while proc.poll() is None and time.monotonic() < deadline:
                text = log.read_text(errors="replace")
                if (any(marker in text for marker in (PROGRAMMED, NO_UNIT, "FERRIX-BOOT-"))
                        or re.search(r"code\s+FX-\d{4}", text)):
                    break
                time.sleep(0.1)
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait()

    text = log.read_text(errors="replace")
    writes = check_trace(text, vtd, table is not None, log)
    print(f"{name} passed, {writes} VT-d register writes after the build line", flush=True)


def check_trace(text, vtd, foreign, log):
    profile = re.search(r"\bprofile=max\b.*\bpersonality=user\b.*\bfs=server\b", text)
    if not profile:
        raise RuntimeError(f"no max build line in {log}")
    kernel = text[profile.start():]
    writes = kernel.count("vtd_reg_write")
    if not foreign:
        expected = PROGRAMMED if vtd else NO_UNIT
        ok = expected in kernel and bool(writes) == vtd and REFUSAL not in kernel
    else:
        ok = ("FERRIX-PANIC " + REFUSAL in kernel and re.search(r"code\s+FX-1003\b", kernel)
              and writes == 0
              and not any(x in kernel for x in ("VT-d units and", "FERRIX-BOOT-", "vt-d unit ")))
    if not ok:
        raise RuntimeError(f"unexpected boot or trace in {log} ({writes} writes)")
    return writes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qemu", default="qemu-system-x86_64")
    parser.add_argument("--code", required=True, type=Path)
    parser.add_argument("--vars", required=True, type=Path)
    parser.add_argument("--image", type=Path, default=ROOT / "build/x86_64/ferrix.img")
    parser.add_argument("--out", type=Path, default=ROOT / "target/iommu-smoke")
    args = parser.parse_args()
    args.code = args.code.resolve(strict=True)
    args.vars = args.vars.resolve(strict=True)
    args.image = args.image.resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=True)
    run(args, "vtd", True, None)
    run(args, "mixed", True, iort(True))
    run(args, "iort-only", False, iort(True))
    run(args, "empty-iort", True, iort(False))
    run(args, "no-unit", False, None)


if __name__ == "__main__":
    main()
