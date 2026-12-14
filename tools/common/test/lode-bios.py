"""Linux-free Lode smoke test. Run in a disposable BIOS build tree on Linux."""
from contextlib import ExitStack
from pathlib import Path
import http.client
import json
import os
import re
import subprocess as sp
import tempfile
import time
import sys

AUTO = "--auto" in sys.argv

ROOT = Path(__file__).resolve().parents[3]
ADDR = "127.0.0.1:29443"
IMAGE = ROOT / "build/x86_64/bios-linuxless-web/ferrix-bios-linuxless-web.qcow2"


def stop(child):
    if child.poll() is None:
        child.terminate()
        child.wait(timeout=5)


def until(check, timeout=45):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if result := check():
            return result
        time.sleep(0.2)
    raise RuntimeError(f"timed out waiting for {check}")


def request(path, status):
    client = http.client.HTTPConnection("127.0.0.1", 28471, timeout=3)
    try:
        client.request("GET", path, headers={"Host": "live.ferrix-os.org"})
        response = client.getresponse()
        body = response.read()
        if response.status != status:
            raise RuntimeError(f"{path} returned {response.status}")
        return body
    finally:
        client.close()


def run(work, children):
    target = Path(os.environ["CARGO_TARGET_DIR"]).resolve()
    binaries = target / "debug"
    live = binaries / "lode-live"
    pki = work / ".pki"
    sp.run(["cargo", "build", "--locked", "--offline", "--bins", "--target-dir", target],
           cwd=ROOT / "src/user/system/linux/lode-net", check=True)
    pair = [binaries / "lode-receive", "pair", "--root", work,
            "--server-name", "localhost", "--machine", "reader"]
    sp.run(pair, check=True, stdout=sp.DEVNULL)
    for name in ("ca", "server"):
        sp.run(["openssl", "x509", "-in", pki / (name + ".pem"),
                "-outform", "DER", "-out", work / (name + ".der")], check=True)
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), FERRGATE_CIDR="192.0.2.2/24",
               FERRGATE_GATEWAY="192.0.2.1", FERRGATE_LODE_ADDR="192.0.2.1:29443",
               FERRGATE_LODE_NAME="localhost", FERRGATE_LODE_CA=str(work / "ca.der"),
               FERRGATE_LODE_SERVER=str(work / "server.der"))
    if AUTO:
        for command in ("new-device", "new-issuer"):
            sp.run([live, command, pki], check=True)
        env["FERRGATE_LODE_AUTHORITY"] = str(pki / "issuer.pub")
    for name in ("FERRGATE_BOOT_KEY", "FERRGATE_ACTIVATE_KEY", "FERRGATE_ACME_KEY",
                 "FERRGATE_METRICS_KEY", "FERRGATE_SITE", "FERRGATE_ACME_ACCOUNT"):
        env.pop(name, None)
    sp.run(["bash", "tools/common/test/bios.sh", "--linuxless-web"],
           env=env, cwd=ROOT, check=True)
    serial = work / "serial.log"
    serial.touch()
    output = work / "events"
    output.touch()
    audit = work / "audit"
    audit.touch()

    def launch(args, out=sp.DEVNULL):
        with audit.open("ab") as err:
            child = sp.Popen(args, cwd=pki, stdin=sp.DEVNULL, stdout=out, stderr=err)
        children.callback(stop, child)
        return child

    boot = [os.environ.get("LODE_QEMU", "/usr/bin/qemu-system-x86_64"), "-machine", "pc-i440fx-6.1", "-accel", "kvm",
            "-cpu", "host", "-smp", "1", "-m", "512", "-vga", "std", "-display", "none",
            "-nic", "none", "-serial", f"file:{serial}", "-no-reboot", "-drive",
            f"file={IMAGE},if=none,id=os,format=qcow2,snapshot=on", "-device",
            "virtio-blk-pci,drive=os,bootindex=1,addr=06.0", "-netdev",
            "user,id=e0,net=192.0.2.0/24,host=192.0.2.1,hostfwd=tcp:127.0.0.1:28471-192.0.2.2:80",
            "-device", "virtio-net-pci,netdev=e0,addr=03.0"]
    if AUTO:
        boot.extend(["-drive", f"file={pki}/identity.raw,if=none,id=ident,format=raw,readonly=on",
                     "-device", "virtio-blk-pci,drive=ident,addr=07.0"])
        issuer = launch([live, "issuer", pki])
    vm = launch(boot)
    def enrollment():
        if vm.poll() is not None:
            raise RuntimeError(audit.read_text(errors="replace")[-512:])
        return re.search(r"^  lode-pin ([0-9a-f]{320,900})\n",
                         serial.read_text(errors="replace"), re.MULTILINE)

    if AUTO:
        relay = [live, "serve-auto", ADDR, "ca.pem", "server.pem", "server.key",
                 pki, "clients/reader.pem"]
    else:
        try:
            pin = until(enrollment, timeout=15)
        except RuntimeError:
            print(serial.read_text(errors="replace")[-900:])
            raise
        (pki / "boot.hex").write_text(pin[1])
        relay = [live, "serve-bios", ADDR, "ca.pem", "server.pem", "server.key",
                 "boot.hex", "clients/reader.pem"]
    watch = [live, "watch", ADDR, "localhost", "ca.pem", "clients/reader.pem",
             "clients/reader.key", "server.pem"]

    def subscribe():
        with output.open("ab") as dest:
            viewer = launch([*watch, "web", "info"], dest)
        time.sleep(0.5)
        return viewer if viewer.poll() is None else None

    def observe():
        before = len(output.read_bytes())
        request("/health.txt", 200)
        request("/absent", 404)
        until(lambda: b'"status":404' in output.read_bytes()[before:], timeout=6)

    server = launch(relay)
    if AUTO:
        try:
            until(lambda: (pki / "current").exists(), timeout=24)
        except RuntimeError:
            print(serial.read_text(errors="replace")[-1700:], audit.read_text()[-950:])
            raise
        initial = (pki / "current").read_bytes()
        print("first enrollment passed")
        stop(issuer)
        issuer = launch([live, "issuer", pki])
        stop(vm)
        vm = launch(boot)
        until(lambda: (pki / "current").read_bytes() != initial, timeout=24)
        print("unattended reboot passed")
        time.sleep(3)
    viewer = until(subscribe)
    observe()
    rejected = launch([*watch, "net", "info"])
    if rejected.wait(timeout=4) == 0:
        raise RuntimeError("unexpected driver access")
    stop(viewer)
    before_idle = (pki / "current").read_bytes() if AUTO else None
    time.sleep(48)
    if AUTO and "--expect-renewal" in sys.argv:
        assert (pki / "current").read_bytes()[40:72] != before_idle[40:72]
        print("scheduled renewal with fresh transport key passed")
    viewer = until(subscribe)
    observe()
    stop(server)
    viewer.wait(timeout=5)
    request("/health.txt", 200)
    launch(relay)
    until(subscribe)
    observe()
    if AUTO:
        (pki / "device.pub").rename(pki / "revoked")
        until(lambda: b"revoked" in audit.read_bytes(), timeout=6)
        request("/health.txt", 200)
        print("active revocation and HTTP independence passed")
    metrics = json.loads(request("/metrics.json", 200))
    if metrics["logResets"] or metrics["services"]["lode"]["restarts"]:
        raise RuntimeError("logger restarted")
    for line in output.read_text().splitlines():
        event = json.loads(line)
        if event["source"] != "web" or set(event) != {
            "source", "seq", "realtime_us", "priority", "event", "status", "lost"
        }:
            raise RuntimeError("unexpected projection")
    print("BIOS live web, scope denial, idle resubscription and relay recovery passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory, ExitStack() as children:
        try:
            run(Path(directory), children)
        except Exception:
            audit = Path(directory) / "audit"
            if audit.exists():
                print(audit.read_text(errors="replace")[-1400:])
            raise
