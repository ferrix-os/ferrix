#!/usr/bin/env python3
"""Boot the Linux-free appliance from UEFI as Oracle's free-tier VM has it.

i440FX, one processor, 1 GiB, no IOMMU, a virtio NIC at 00:03.0, and a virtio-scsi
function at 00:04.0 with the boot disk at target 0 and a data disk at target 1
(docs/ORACLE.md). The net and disk drivers are the product's; `appliance-probe` stands in
for the web, signer, application and counter, so no key, certificate or app is needed.

Each case boots with its own data disk and reads the serial log. The boot disk is a copy of
the stock image, writable, and its bytes are compared around every boot; a case that must be
refused compares the data disk's too.

    python3 tools/common/test/oracle.py [--case NAME]... [--keep DIR]
"""

import argparse
import hashlib
import importlib.util
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[3]
READER = importlib.util.spec_from_file_location(
    "esp_files", ROOT / "tools/common/n150/esp-files.py"
)
esp_files = importlib.util.module_from_spec(READER)
READER.loader.exec_module(esp_files)
SETS = ["linux_abi=off", "personality=none", "fs=none"]
SECTOR = 512
CAPACITY, FIRST, LENGTH = 4096, 1024, 2048
IDENTITY = bytes(range(1, 33))
PATIENCE = 90
OPTIONS = "ferrix.web ferrix.oracle ferrix.unisolated ferrix.panic=reset ferrix.onexit=reset"
DISK_STOPPED = re.compile(r"disk +stopped Some\((\d+)\)")


def sha256(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").digest()


def run(*command, **options):
    subprocess.run([str(part) for part in command], check=True, cwd=ROOT, **options)


def build(out):
    """The loader and kernel of a stock Linux-free build, and the programs beside them."""
    sets = [word for value in SETS for word in ("--set", value)]
    # With an option, so that the image has a CMDLINE.TXT for `boot` to replace.
    sets += ["--no-claim", "--kernel-option", "ferrix.web"]
    run("cargo", "xtask", "build", "--arch", "x86_64", "--strip-kernel", *sets)
    run("cp", "--sparse=always", ROOT / "build/x86_64/ferrix.img", out / "boot.img")
    target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    env = dict(os.environ, RUSTFLAGS="-C relocation-model=static", CARGO_TARGET_DIR=str(target))
    packages = ("ferrix-net-driver", "ferrix-scsi", "ferrix-appliance-probe")
    names = [word for package in packages for word in ("-p", package)]
    run("cargo", "build", "--locked", "--target", "x86_64-unknown-none", *names, env=env)
    programs = {}
    for program in ("net", "scsi", "appliance-probe"):
        stripped = out / program
        built = target / "x86_64-unknown-none/debug" / program
        run("objcopy", "--strip-all", built, stripped)
        programs[program] = stripped.read_bytes()
    return programs


def volume(identity=IDENTITY, capacity=CAPACITY):
    """The block `ferrix_virtio_scsi::Volume::parse` reads."""
    place = struct.pack("<8sBB6xQQQ", b"FXVOL001", 1, 1, capacity, FIRST, LENGTH)
    return place + identity


def disk(path):
    """A data disk whose volume carries the header the image names."""
    header = b"FERRIX-STAR-0001" + struct.pack("<II", FIRST, LENGTH) + IDENTITY
    with path.open("wb") as file:
        file.truncate(CAPACITY * SECTOR)
        file.seek(FIRST * SECTOR)
        file.write(header)


def archive(files):
    """A newc archive of `files`, as the loader's `INITRD.IMG`."""
    out = bytearray()
    for index, (name, data) in enumerate([*files.items(), ("TRAILER!!!", b"")], 1):
        name = name.encode() + b"\0"
        fields = (index, 0o100755, 0, 0, 1, 0, len(data), 0, 0, 0, 0, len(name), 0)
        out += b"070701" + b"".join(b"%08X" % field for field in fields) + name
        out += bytes(-len(out) % 4) + data
        out += bytes(-len(out) % 4)
    return bytes(out)


def replace(image, path, data):
    """Put `data` where the FAT image has the file `path`, in no more clusters than it had."""
    fat = esp_files.Fat(image)
    folder, name = path.split("/")
    (first,) = (entry[2] for entry in fat.entries(fat.root()) if entry[0] == folder)
    (entry,) = (entry for entry in fat.entries(fat.chain(first)) if entry[0] == name)
    size = fat.spc * fat.bps

    def places(cluster):
        while cluster is not None:
            yield (fat.data + (cluster - 2) * fat.spc) * fat.bps
            cluster = fat.next(cluster)

    if len(data) > size * len(list(places(entry[2]))):
        sys.exit(f"{path}: {len(data)} bytes are more than the stock image's file has room for")
    base, extension = name.split(".")
    record = base.ljust(8).encode() + extension.ljust(3).encode()
    with open(image, "r+b") as file:
        for index, place in enumerate(places(entry[2])):
            file.seek(place)
            file.write(data[index * size :][:size])
        for place in places(first):
            file.seek(place)
            listing = file.read(size)
            for at in range(0, size, 32):
                if listing[at : at + 11] == record:
                    file.seek(place + at + 28)
                    file.write(struct.pack("<I", len(data)))


def boot(out, name, files, data, until, *, options=OPTIONS, lun=1, drive="cache=writethrough",
         machine="pc", extra=(), patience=PATIENCE, poke=None):
    """Boot once, until `until` is in the log or the machine has gone, and answer the log."""
    image = out / "boot.img"
    replace(image, "FERRIX/INITRD.IMG", archive(files))
    replace(image, "FERRIX/CMDLINE.TXT", options.encode() + b"\n")
    image_was = sha256(image)
    variables = out / "vars.fd"
    shutil.copy("/usr/share/OVMF/OVMF_VARS_4M.fd", variables)
    log = out / f"{name}.log"
    log.unlink(missing_ok=True)
    accel = ["-accel", "kvm", "-cpu", "host,host-phys-bits=off,phys-bits=40"]
    if not os.access("/dev/kvm", os.W_OK):
        accel = ["-accel", "tcg", "-cpu", "max,phys-bits=40"]
    writes = out / f"{name}.trace"
    writes.unlink(missing_ok=True)
    guest = subprocess.Popen(
        [
            *("qemu-system-x86_64", "-machine", machine, *accel, "-smp", "1", "-m", "1024"),
            *("-no-reboot", "-display", "none", "-monitor", "stdio", "-nic", "none"),
            *("-serial", f"file:{log}"),
            "-drive",
            "if=pflash,format=raw,unit=0,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd",
            *("-drive", f"if=pflash,format=raw,unit=1,file={variables}"),
            *("-netdev", "user,id=e0,restrict=on"),
            *("-device", "virtio-net-pci,netdev=e0,addr=03.0"),
            *("-device", "virtio-scsi-pci,id=scsi,addr=04.0"),
            *("-drive", f"if=none,id=os,format=raw,file={image}"),
            *("-device", "scsi-hd,bus=scsi.0,drive=os,scsi-id=0,lun=1,bootindex=1"),
            *("-drive", f"if=none,id=data,format=raw,file={data},{drive}"),
            *("-device", f"scsi-hd,bus=scsi.0,drive=data,scsi-id=1,lun={lun}"),
            *extra,
            *("-trace", "pci_cfg_write", "-D", str(writes)),
        ],
        stdin=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
        text=True,
    )
    try:
        deadline = time.monotonic() + patience
        while time.monotonic() < deadline:
            gone = guest.poll() is not None
            text = log.read_text(errors="replace") if log.exists() else ""
            if poke and poke[0] in text:
                guest.stdin.write(poke[1])
                guest.stdin.flush()
                poke = None
            if gone or (until is not None and until in text):
                return text, gone
            time.sleep(0.1)
        sys.exit(f"{name}: nothing of {until!r} in {patience} s, see {log}\n{text[-2000:]}")
    finally:
        guest.kill()
        guest.wait()
        if sha256(image) != image_was:
            sys.exit(f"{name}: the boot disk was written")


def require(name, text, *lines):
    """`lines` are in `text`, in this order."""
    at = 0
    for line in lines:
        found = text.find(line, at)
        if found < 0:
            sys.exit(f"{name}: no {line!r} where it belongs\n{text[-3000:]}")
        at = found + len(line)


def mastering(out, name):
    """The disk function's bus mastering went on, and its last COMMAND write has it off."""
    trace = (out / f"{name}.trace").read_text()
    writes = re.findall(r"pci_cfg_write \S+ (?:\S*:)?04[:.]0 @0x4 <- 0x([0-9a-f]+)", trace)
    bits = [int(value, 16) & 4 for value in writes]
    if not any(bits) or bits[-1]:
        sys.exit(f"{name}: bus mastering was left on, or never seen: {writes}")


class Lab:
    def __init__(self, out, programs):
        self.out = out
        self.data = out / "data.raw"
        probe = programs["appliance-probe"]
        self.files = {
            "net": programs["net"],
            "web": probe,
            "signer": probe,
            "native-app": probe,
            "starling-counter": probe,
            "starling-blk": programs["scsi"],
            "starling-block-v1": volume(),
        }

    def digest(self):
        return sha256(self.data)

    def boot(self, name, until, files=None, **how):
        return boot(self.out, name, files or self.files, self.data, until, **how)

    def refused(self, name, statuses, files=None, **how):
        """The disk driver ends with one of `statuses`, and the data is as it was."""
        disk(self.data)
        before = self.digest()
        text, _ = self.boot(name, "probe: sample has the counter", files, **how)
        stopped = DISK_STOPPED.search(text)
        if not stopped or int(stopped[1]) not in statuses:
            sys.exit(f"{name}: the disk driver did not end with {statuses}\n{text[-3000:]}")
        if self.digest() != before:
            sys.exit(f"{name}: the data disk was written")

    def case_good(self):
        disk(self.data)
        text, _ = self.boot("good", "probe: sample has all three")
        # The first web leaves with 7 once the disk answered its first use.
        first = ("TLS-READY probe", "web exit Some(7), restarting")
        for line in ("probe: disk used again", "probe: counter answers"):
            require("good", text, *first, line)
        # What it wrote is there after a cold start, and no byte outside the volume moved.
        text, _ = self.boot("good-again", "probe: sample has all three")
        require("good-again", text, "probe: disk used again")
        bytes_now = self.data.read_bytes()
        inside = slice((FIRST + 8) * SECTOR, (FIRST + LENGTH) * SECTOR)
        disk(self.data)
        fresh = self.data.read_bytes()
        if bytes_now[: inside.start] != fresh[: inside.start] or any(bytes_now[inside.stop :]):
            sys.exit("good: a byte outside the volume's sectors was written")
        if bytes_now[inside][:SECTOR] != bytes([3]) * SECTOR:
            sys.exit("good: the disk does not hold its third use")

    def case_identity(self):
        wrong = volume(identity=IDENTITY[::-1])
        self.refused("identity", {84}, {**self.files, "starling-block-v1": wrong})

    def case_capacity(self):
        wrong = volume(capacity=CAPACITY + 1)
        self.refused("capacity", {83}, {**self.files, "starling-block-v1": wrong})

    def case_target(self):
        self.refused("target", {79, 81}, lun=2)

    def case_block(self):
        self.offline("block", {**self.files, "starling-block-v1": volume()[:-1]})

    def case_second(self):
        """Another virtio-scsi function on the bus: which one holds the disk is unknown."""
        self.offline("second", extra=("-device", "virtio-scsi-pci,id=other,addr=05.0"))

    def case_timeout(self):
        """A disk that stops answering ends its driver and the application, and no more."""
        disk(self.data)
        before = self.digest()
        slow = "cache=writethrough,throttling.bps-total=1"
        text, gone = self.boot("timeout", "probe: sample has the counter", drive=slow)
        require("timeout", text, "probe: disk FAILED", "web exit Some(7), restarting")
        require("timeout", text, "disk     stopped Some(77)", "starling-counter started")
        # The web that came after got a counter and no application.
        if gone or text.count("native-app started") != 1 or self.digest() != before:
            sys.exit("timeout: more than the driver and the application ended")
        mastering(self.out, "timeout")

    def case_breach(self):
        """A BAR rewritten under the driver ends it and the application, and no more."""
        disk(self.data)
        # BAR4's low half, through the ports the kernel itself configures the bus by.
        rewrite = "o/w 0xcf8 0x80002020\no/w 0xcfc 0x7ead0000\n"
        poke = ("probe: sample has all three", rewrite)
        text, gone = self.boot("breach", "application stopped Some(137)", poke=poke)
        require("breach", text, "0000:00:04.0 refused", "disk     stopped Some(137)")
        if gone or "halted" in text:
            sys.exit("breach: the machine did not go on")
        mastering(self.out, "breach")

    def offline(self, name, files=None, **how):
        """No disk driver starts, nor an application without its volume."""
        disk(self.data)
        before = self.digest()
        text, _ = self.boot(name, "probe: sample has the counter", files, **how)
        require(name, text, "  disk     offline: ")
        if "native-app started" in text or self.digest() != before:
            sys.exit(f"{name}: something ran on a disk that was not admitted")

    def case_no_disk(self):
        """Without a volume no driver starts, and the rest runs."""
        disk(self.data)
        left_out = ("starling-block-v1", "starling-blk", "native-app")
        files = {name: data for name, data in self.files.items() if name not in left_out}
        before = self.digest()
        text, _ = self.boot("no-disk", "probe: sample has the counter", files)
        require("no-disk", text, "probe: counter answers")
        if "disk     " in text or self.digest() != before:
            sys.exit("no-disk: a disk was opened that the image does not name")

    def case_reset(self):
        """What cannot come up resets the machine, for the boot entry before it."""
        disk(self.data)
        files = {name: data for name, data in self.files.items() if name != "signer"}
        text, gone = self.boot("reset", None, files)
        require("reset", text, "FERRIX-WEB-STOPPED missing native ELF", "FERRIX-WEB-RESETTING")
        if not gone:
            sys.exit("reset: the machine is still up")

    def case_fault(self):
        """A kernel panic resets the machine, ready or not."""
        disk(self.data)
        # An uncorrected machine check that lost the processor's context.
        fatal = "mce 0 4 0xbe00000000000000 0x4 0x1000 0x8c\n"
        poke = ("probe: sample has all three", fatal)
        text, gone = self.boot("fault", None, poke=poke)
        require("fault", text, "TLS-READY probe", "FERRIX-PANIC")
        if not gone:
            sys.exit("fault: the machine is still up")

    def case_late(self):
        """A web that is never ready gives way after ten minutes, not before."""
        disk(self.data)
        started = time.monotonic()
        # The disk driver as the web: it ends at the first message, each time it is started.
        files = {**self.files, "web": self.files["starling-blk"]}
        text, gone = self.boot("late", None, files, patience=720)
        require("late", text, "FERRIX-WEB-RESETTING not ready in time")
        if not gone or time.monotonic() - started < 590:
            sys.exit("late: the machine did not reset when it was due")

    def not_admitted(self, name, **how):
        """The boot comes up and starts no appliance, and no disk is touched."""
        disk(self.data)
        before = self.digest()
        text, gone = self.boot(name, None, **how)
        require(name, text, "nothing is registered to start a program with")
        if not gone or "power    resetting, as" not in text:
            sys.exit(f"{name}: the refused boot did not reset")
        # Discovery says "web" of each function it admits, well before that line.
        if "  web      " in text or self.digest() != before:
            sys.exit(f"{name}: the appliance started")

    def case_option(self):
        """Without `ferrix.oracle` a UEFI boot starts no appliance."""
        self.not_admitted("option", options=OPTIONS.replace("ferrix.oracle ", ""))

    def case_panic(self):
        """Nor where a panic would leave the machine standing."""
        self.not_admitted("panic", options=OPTIONS.replace(" ferrix.panic=reset", ""))

    def case_isolated(self):
        """Nor without the owner's word that a driver is trusted with all of memory."""
        self.not_admitted("isolated", options=OPTIONS.replace("ferrix.unisolated ", ""))

    def case_iommu(self):
        """Nor where ACPI describes an IOMMU, on the same board."""
        self.not_admitted("iommu", extra=("-device", "virtio-iommu-pci,addr=06.0"))

    def case_q35(self):
        """Nor on a board with ECAM."""
        self.not_admitted("q35", machine="q35")


def main():
    cases = [name[5:] for name in dir(Lab) if name.startswith("case_")]
    parser = argparse.ArgumentParser(description=__doc__.split("\n", maxsplit=1)[0])
    parser.add_argument("--case", action="append", choices=cases)
    parser.add_argument("--keep", type=pathlib.Path, help="work here and leave it")
    arguments = parser.parse_args()
    with tempfile.TemporaryDirectory() as scratch:
        out = arguments.keep or pathlib.Path(scratch)
        out.mkdir(parents=True, exist_ok=True)
        lab = Lab(out, build(out))
        for case in arguments.case or cases:
            getattr(lab, f"case_{case}")()
            print(f"oracle: {case}: PASSED", flush=True)


if __name__ == "__main__":
    main()
