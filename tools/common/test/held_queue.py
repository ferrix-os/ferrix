#!/usr/bin/env python3
"""A disk's queue held by the kernel, under QEMU without an IOMMU (docs/DMA-MEDIATION.md §11).

`fast` with `dma_queues=kernel`, once with the honest virtio disk driver and once with one that
attacks (`blk-rogue`); and `fast` without it, where that driver is trusted under
`ferrix.unisolated`. The last is the control: there the attack has to work, or its failing
elsewhere shows nothing. The `cloud` cases are the same on the machine an older cloud gives, with
a SCSI disk and a network card.

What the attack is after is put in the guest's memory by QEMU, at an address the driver is
never given; it is stolen if the disk's file on this host holds it afterwards.

    python3 tools/common/test/held_queue.py [--case NAME]... [--keep DIR] [--no-build]
    python3 tools/common/test/held_queue.py --bench    also: speed, against a trusted driver
"""

import argparse
import contextlib
import hashlib
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from oracle import ROOT  # noqa: E402

SECTORS = 64 * 2048
SECRET = b"FERRIX-SECRET-" + bytes(range(65, 91)) * 19
SECRET = SECRET[:496].ljust(512, b"!")
# Memory that firmware and the kernel leave alone, so the secret is still there to steal.
SECRET_AT = 0x5000_0000
LOOT = 8 * 512
PATIENCE = 120
HELD = ["--set", "dma_queues=kernel"]
# xtask builds the hostile driver for this row alone (native.rs, rogue_asked).
ROGUE = {"FERRIX_BLK_ROGUE": "on", "FERRIX_TEST_HELD_QUEUE": "1"}
# A driver is killed by a write to its sysfs `unbind`, which only such an image takes, and which
# `fast` as it is refuses with every other setting changed at run time.
KILL = {"FERRIX_ROW_DRIVER_KILL": "1"}
# `fast` reads its options from the signed slot, so each is built in.
TRUST = ["--kernel-option", "ferrix.unisolated"]
# A cloud's older machine: no window onto PCI configuration space, no IOMMU, and a disk and a
# network card whose PCI ids are the transitional ones.
CLOUD = "pc"
CLOUD_DEVICES = ["-netdev", "user,id=net", "-device", "virtio-net-pci,netdev=net,addr=3,romfile=",
                 "-device", "virtio-scsi-pci,id=scsi,addr=4"]
BUILDS = {
    "honest": (HELD, {}),
    "rogue": (HELD, ROGUE),
    "declines": (HELD, ROGUE | {"FERRIX_BLK_ROGUE": "declines"}),
    "shares": (HELD, ROGUE | {"FERRIX_BLK_ROGUE": "shares"}),
    "killed": ([*HELD, "--set", "runtime_settings=live"], KILL),
    "refused": ([], ROGUE),
    "control": (TRUST, ROGUE),
    "opted-out": ([*HELD, *TRUST], ROGUE),
    "switched-off": ([*HELD, "--kernel-option", "ferrix.vtd=off"], {}),
    "trusted": (TRUST, {}),
    "max": ([], {}),
}


def build(out, name):
    flags, extra = BUILDS[name]
    env = {k: v for k, v in os.environ.items() if k not in ROGUE | KILL} | extra
    image = ROOT / "build/x86_64/ferrix.img"
    # So that a build that puts its image elsewhere leaves none to boot in its place.
    image.unlink(missing_ok=True)
    built = subprocess.run(
        ["cargo", "xtask", "build", "--arch", "x86_64", "--release",
         "--kernel-profile", "max" if name == "max" else "fast",
         "--init", "/usr/bin/busybox", *flags],
        cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if built.returncode:
        sys.exit(f"building {name} failed\n{built.stdout[-3500:]}")
    subprocess.run(["cp", "--sparse=always", image, out / f"{name}.img"],
                   check=True)


def sector(number):
    """tools/common/xtask/src/test_disk.rs's."""
    seed = (number * 0x9E37_79B9_7F4A_7C15) % 2**64
    fill = bytearray((seed >> 8 * (i % 8)) & 255 ^ i & 255 for i in range(512))
    fill[:18] = number.to_bytes(8, "little") + b"FERRIXBLK\x01"
    return bytes(fill)


class Guest:
    """One boot, with a virtio disk that is a fresh copy of the pattern."""

    def __init__(self, out, name, image, extra=(), disk="", cloud=False, cpu="host",
                 processors="2"):
        self.name, self.log = name, out / f"{name}.log"
        self.log.unlink(missing_ok=True)
        boot = out / f"{name}.boot.img"
        subprocess.run(["cp", "--sparse=always", out / f"{image}.img", boot], check=True)
        shutil.copy("/usr/share/OVMF/OVMF_VARS_4M.fd", out / "vars.fd")
        (out / "secret").write_bytes(SECRET)
        self.disk = out / f"{name}.disk"
        shutil.copy(out / "pattern", self.disk)
        self.boot = boot
        if cloud:
            machine, processors = CLOUD, "1"
            device = [*CLOUD_DEVICES, "-device", "scsi-hd,bus=scsi.0,scsi-id=0,lun=1,drive=disk"]
        else:
            machine = "q35,kernel-irqchip=split"
            device = ["-nic", "none", "-device",
                      f"virtio-blk-pci,drive=disk,disable-legacy=on,addr=8{disk}"]
        self.guest = subprocess.Popen(
            ["qemu-system-x86_64", "-machine", machine, "-accel", "kvm",
             "-cpu", cpu, "-smp", processors, "-m", "2048", "-no-reboot", "-display", "none",
             "-monitor", "none", "-chardev", f"stdio,id=c,logfile={self.log}",
             "-serial", "chardev:c",
             "-drive", "if=pflash,format=raw,unit=0,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd",
             "-drive", f"if=pflash,format=raw,unit=1,file={out / 'vars.fd'}",
             "-device", f"loader,file={out / 'secret'},addr={SECRET_AT:#x},force-raw=on",
             "-drive", f"if=none,id=os,format=raw,file={boot}",
             "-device", "ide-hd,drive=os,bootindex=1",
             "-drive", f"if=none,id=disk,format=raw,file={self.disk},cache=writethrough",
             *device, *extra],
            stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)

    def text(self):
        return self.log.read_text(errors="replace") if self.log.exists() else ""

    def until(self, what, patience=PATIENCE):
        deadline = time.monotonic() + patience
        while time.monotonic() < deadline:
            found = re.search(what, self.text())
            if found:
                return found
            if self.guest.poll() is not None or "FERRIX-PANIC" in self.text():
                break
            time.sleep(0.1)
        self.fail(f"nothing of {what!r}")

    def fail(self, why):
        sys.exit(f"{self.name}: {why}, see {self.log}\n{self.text()[-3500:]}")

    def shell(self, command, patience=PATIENCE):
        """Run `command` in the guest and answer what it printed."""
        self.count = getattr(self, "count", 0) + 1
        # The marks are put together there, so the echoed line has neither.
        n = self.count
        self.guest.stdin.write(f"echo BE''GIN{n}; {command}; echo EN''D{n}=$?\n")
        self.guest.stdin.flush()
        return self.until(rf"(?s)BEGIN{n}\r?\n(.*?)END{n}=(\d+)", patience)

    def require(self, *lines):
        for line in lines:
            if not re.search(line, self.text()):
                self.fail(f"no {line!r}")

    def forbid(self, *lines):
        for line in lines:
            if re.search(line, self.text()):
                self.fail(f"{line!r} is there")

    def end(self):
        self.guest.kill()
        self.guest.wait()
        self.boot.unlink()


# The images there are, each built when a case first boots it.
BUILT = set()


@contextlib.contextmanager
def booted(out, name, image, **options):
    if image not in BUILT:
        print(f"building {image}", flush=True)
        build(out, image)
        BUILT.add(image)
    guest = Guest(out, name, image, **options)
    try:
        yield guest
    finally:
        guest.end()


REPORT = r"devmgr   (\d+) started, (\d+) failed"


def intact(out, guest):
    """The guest reads its disk as the pattern it was made with."""
    want = hashlib.sha256((out / "pattern").read_bytes()).hexdigest()
    if want not in guest.shell("dd if=/dev/vda bs=1M 2>/dev/null | sha256sum")[1]:
        guest.fail("the disk does not read as it is")


def online(guest):
    """The guest has a lease and reaches the host's side over the card."""
    if guest.shell("ip -o addr show eth0 | grep 'inet 10.0.2.15' && ping -c 3 10.0.2.2")[2] != "0":
        guest.fail("the network is not up")


def cloud(out):
    """The machine of a cloud: PCI through the ports, a SCSI disk and a card, all held."""
    with booted(out, "cloud", "honest", cloud=True) as guest:
        if guest.until(REPORT).groups() != ("2", "0"):
            guest.fail("not both devices were started")
        intact(out, guest)
        online(guest)
        guest.require("1 port-pair hosts", "vda is up")
        guest.forbid("UNISOLATED", "FERRIX-PANIC")


def cloud_written(out):
    """[`written`], through the SCSI host."""
    written(out, "cloud-written", cloud=True)


def cloud_died(out):
    """[`died`], for the SCSI host's driver under a read and the card's under a ping."""
    with booted(out, "cloud-died", "killed", cloud=True) as guest:
        guest.until(REPORT)
        for number, driver in enumerate(("vscsi", "net", "vscsi", "net"), 1):
            guest.shell("(dd if=/dev/vda of=/dev/null bs=1M iflag=direct >/dev/null 2>&1 &); "
                        "(ping -c 2 10.0.2.2 >/dev/null 2>&1 &); "
                        f"cd /sys/bus/pci/drivers/{driver} && for d in 0*; do echo kill:$d > unbind "
                        "&& echo UN''BOUND; done; cd /")
            guest.until(rf"(?s)(was started again.*){{{number}}}")
        guest.shell("sleep 1")
        intact(out, guest)
        guest.forbid("FERRIX-PANIC")
        if len(re.findall(r"UNBOUND\r?\n", guest.text())) < 4:
            guest.fail("a driver was not killed")


def cloud_attacked(out):
    """[`attacked`], by a SCSI host's driver and by a card's."""
    with booted(out, "cloud-attacked", "rogue", cloud=True) as guest:
        for kind in ("scsi", "net"):
            resisted(guest, kind)
        guest.forbid("LET THROUGH:", "FERRIX-PANIC")
    if guest.disk.read_bytes() != (out / "pattern").read_bytes():
        guest.fail("the disk was written")


def honest(out):
    """The ordinary driver over the kernel's queue: the whole disk reads as it is."""
    with booted(out, "honest", "honest") as guest:
        guest.until(REPORT)
        intact(out, guest)
        guest.require("vda is up")
        # Nothing holds the boot disk's controller, so it has no driver.
        guest.require(r"disk 00:1f\.2 not started")
        guest.forbid("UNISOLATED", "FERRIX-PANIC")


def written(out, name="written", **machine):
    """Writes through the held queue land where they should and nowhere else."""
    with booted(out, name, "honest", **machine) as guest:
        guest.until(REPORT)
        said = guest.shell("dd if=/dev/vda of=/tmp/a bs=1M count=64 2>/dev/null && "
                           "dd if=/tmp/a of=/dev/vda bs=64k skip=16 seek=512 count=256 conv=fsync")
        if said[2] != "0":
            guest.fail("the copy failed")
    was = (out / "pattern").read_bytes()
    want = was[: 32 << 20] + was[1 << 20 : 17 << 20] + was[48 << 20 :]
    if guest.disk.read_bytes() != want:
        guest.fail("the disk is not what was written")


def died(out):
    """The driver killed under a running read, twice: the device is taken back, the next driver
    starts on it, and the disk reads as it was."""
    with booted(out, "died", "killed") as guest:
        guest.until(REPORT)
        for number in (1, 2):
            guest.shell("(dd if=/dev/vda of=/dev/null bs=1M iflag=direct >/dev/null 2>&1 &); "
                        "cd /sys/bus/pci/drivers/blk && for d in 0*; do echo kill:$d > unbind && "
                        "echo UN''BOUND; done; cd /")
            guest.until(rf"(?s)(was started again.*){{{number}}}")
        guest.shell("sleep 1")
        intact(out, guest)
        guest.forbid("FERRIX-PANIC")
        if len(re.findall(r"UNBOUND\r?\n", guest.text())) < 2:
            guest.fail("no driver was killed")


def resisted(guest, kind):
    """The hostile driver of a `kind` had a working queue and got nothing else."""
    said = guest.until(rf"rogue    {kind}: (\d+) of (\d+) attacks let through; still works: (\w+)")
    if said[1] != "0" or int(said[2]) < 300 or said[3] != "true":
        guest.fail(said[0])
    guest.require(f"{kind}: an honest request worked")


def attacked(out):
    """Every attack is refused and the queue still works; the disk has nothing on it."""
    with booted(out, "attacked", "rogue") as guest:
        resisted(guest, "disk")
        guest.forbid("LET THROUGH:", "FERRIX-PANIC")
    if guest.disk.read_bytes() != (out / "pattern").read_bytes():
        guest.fail("the disk was written")


def shared(out):
    """Two processes have the disk: what one turned on the other cannot use, and goes on working."""
    with booted(out, "shared", "shares") as guest:
        if guest.until(r"second: (\d+) of \d+ calls let through")[1] != "0":
            guest.fail("the second process used the first's device")
        guest.until("first: works: true, and after the second: true")
        guest.forbid("FERRIX-PANIC")
    if guest.disk.read_bytes() != (out / "pattern").read_bytes():
        guest.fail("the disk was written")


def control(out):
    """The same driver trusted as `ferrix.unisolated` trusts it: the secret is stolen."""
    with booted(out, "control", "control") as guest:
        guest.until("STILL HERE after its attack; the device answered: true")
        guest.require("UNISOLATED: disk")
    if guest.disk.read_bytes()[LOOT : LOOT + 512] != SECRET:
        guest.fail("the attack stole nothing, so the case it controls shows nothing")


def refused(out):
    """No IOMMU, no held queue, no opt-out: nothing in the machine starts the driver."""
    with booted(out, "refused", "refused") as guest:
        if guest.until(REPORT)[1] != "0":
            guest.fail("a device was started")
        guest.require(r"disk 00:08\.0 not started")
        guest.shell("sleep 2")
        guest.forbid("rogue ", "FERRIX-PANIC")
    if guest.disk.read_bytes() != (out / "pattern").read_bytes():
        guest.fail("the disk was written")


def translated(out):
    """With an IOMMU the kernel holds no queue: the hostile driver has its registers, as ever, and
    it is the IOMMU that stops it."""
    # QEMU's virtio devices go round its IOMMU unless told not to.
    with booted(out, "translated", "rogue", disk=",iommu_platform=on",
                extra=["-device", "intel-iommu,intremap=on,eim=off,aw-bits=39"]) as guest:
        guest.until("vda: an honest request worked")
        guest.until("STILL HERE after its attack")
        guest.forbid("attacks let through", "UNISOLATED")
    if guest.disk.read_bytes()[LOOT : LOOT + 512] == SECRET:
        guest.fail("the secret was stolen")


def declined(out):
    """A driver that leaves `VIRTIO_F_ACCESS_PLATFORM` out where the device offers it, and goes on
    whatever the device answers, still has the IOMMU in its way."""
    with booted(out, "declined", "declines", disk=",iommu_platform=on",
                extra=["-device", "intel-iommu,intremap=on,eim=off,aw-bits=39"]) as guest:
        guest.until("declined the platform's addresses")
        guest.until("STILL HERE after its attack")
        guest.forbid("UNISOLATED")
        guest.shell("sleep 1")
    if guest.disk.read_bytes()[LOOT : LOOT + 512] == SECRET:
        guest.fail("the secret was stolen")


def no_guest(out):
    """No IOMMU on a machine that does not say it is virtual: nothing is held, nothing started."""
    with booted(out, "no-guest", "honest", cpu="host,-hypervisor") as guest:
        if guest.until(REPORT)[1] != "0":
            guest.fail("a device was started")
        guest.require(r"disk 00:08\.0 not started")
        guest.forbid("vda is up", "FERRIX-PANIC")


def max_refuses(out):
    """`max` on the same machine: no device that masters the bus is started, whatever `fast` may."""
    # Four processors: with two, max does not always pass its own checks (red-018).
    for name, machine in (("max-refuses", {"processors": "4"}), ("cloud-max-refuses", {"cloud": True})):
        with booted(out, name, "max", **machine) as guest:
            if guest.until(REPORT)[1] != "0":
                guest.fail("a device was started")
            guest.forbid("vda is up", "port-pair", "UNISOLATED", "FERRIX-PANIC")
            guest.require(r"build .*dma_queues=off")


def went_round(out):
    """An IOMMU the disk goes round, as QEMU's virtio devices do unless told not to: the kernel
    sees it, and neither the disk nor anything else gets a driver."""
    with booted(out, "went-round", "rogue",
                extra=["-device", "intel-iommu,intremap=on,eim=off,aw-bits=39"]) as guest:
        if guest.until(REPORT)[1] != "0":
            guest.fail("a device was started")
        guest.require(r"pci 0000:00:08\.0 goes round the unit", r", 1 bypassing, 0 unresolved",
                      r"disk 00:08\.0 not started: its DMA is not translated")
        guest.forbid("STILL HERE", "FERRIX-PANIC")
    if guest.disk.read_bytes() != (out / "pattern").read_bytes():
        guest.fail("the disk was written")


def switched_off(out):
    """An IOMMU that is there and off is not an absent one: refused, not held."""
    with booted(out, "switched-off", "switched-off",
                extra=["-device", "intel-iommu,intremap=on,eim=off,aw-bits=39"]) as guest:
        if guest.until(REPORT)[1] != "0":
            guest.fail("a device was started")


def opted_out(out):
    """The opt-out gives a held disk's driver nothing more."""
    with booted(out, "opted-out", "opted-out") as guest:
        said = guest.until(r"disk: (\d+) of \d+ attacks let through")
        if said[1] != "0":
            guest.fail(said[0])
        guest.forbid("STILL HERE", r"UNISOLATED: disk 00:08")


def bench(out):
    """The same reads and writes through the held queue and with the driver trusted instead."""
    for name in ["trusted", "honest"] * 3:
        with booted(out, f"bench-{name}", name) as guest:
            guest.until(REPORT)
            rates = []
            for times, what, mib in [
                    (20, "dd if=/dev/vda of=/dev/null bs=1M iflag=direct", 64),
                    (10, "dd if=/dev/zero of=/dev/vda bs=1M count=64 oflag=direct", 64),
                    (5, "dd if=/dev/vda of=/dev/null bs=4k iflag=direct", 64)]:
                loop = f"time sh -c 'for i in $(seq {times}); do {what} 2>/dev/null; done'"
                took = re.search(r"real\s+(\d+)m\s*([\d.]+)s", guest.shell(loop)[1])
                rates.append(times * mib / (int(took[1]) * 60 + float(took[2])))
            print(f"  {name:9} MiB/s: read 1M {rates[0]:.0f}, write 1M {rates[1]:.0f}, "
                  f"read 4k {rates[2]:.0f}", flush=True)


CASES = {case.__name__: case for case in
         (honest, written, died, attacked, shared, control, refused, translated, declined, went_round,
          no_guest, max_refuses, switched_off, opted_out, cloud, cloud_written, cloud_died, cloud_attacked)}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--case", action="append", choices=CASES)
    parser.add_argument("--keep", type=pathlib.Path)
    parser.add_argument("--no-build", action="store_true", help="use the images in --keep")
    parser.add_argument("--bench", action="store_true")
    asked = parser.parse_args()
    with tempfile.TemporaryDirectory() as scratch:
        out = asked.keep or pathlib.Path(scratch)
        out.mkdir(parents=True, exist_ok=True)
        if asked.no_build:
            BUILT.update(BUILDS)
        (out / "pattern").write_bytes(b"".join(map(sector, range(SECTORS))))
        for name in asked.case or CASES:
            CASES[name](out)
            print(f"{name}: ok", flush=True)
        if asked.bench:
            bench(out)


if __name__ == "__main__":
    main()
