#!/usr/bin/env python3
"""Write `.ferrix/partitions` from a TOML (docs/microkernel/BOOT-AUTHORITY.md §5).

Version 1 unless the TOML has a service or TPM row (`role = "service"`, `"tpm"`) or a `[[link]]`;
then version 2 (docs/microkernel/NATIVE-SERVICES.md §3.4, NS-4a), whose form is
`ferrix-partition-desc`'s. Version 3 where a row is `role = "machine"`, the machine's own
partition (docs/microkernel/FIRST-PROCESS.md §3.6): an image, and `reserve_pages`, its frames or 0
for all that is left. It has no digest.

Uncertified: `tools/common/check/check-partitions.py`, separate code, judges the
bytes this writes. Usage: gen-partitions.py TOML ROOT OUT, ROOT being where the
images' paths are relative to; or --self-test.

A net link's ports are refused here too, apart from the checker and the kernel's
parser (docs/microkernel/NATIVE-SERVICES-NET.md section 2 step 4, NET.5): none inside
linuxd's ephemeral range, none of DHCP's or DHCPv6's, none declared twice in or across
links.
"""
import hashlib
import struct
import sys
import tomllib

HEADER = 16
MAX_DEVICES = 8
DEVICE = 112
KINDS = {"pci": 1, "tree": 2, "tpm": 3}
ROLES = {"plain": 0, "files": 1, "linux": 2, "service": 3, "tpm": 5, "machine": 6}
LINK_KINDS = {"channel": 1, "net": 2, "files": 3, "tpm": 4, "log": 5}
HANDED_KINDS = {"image": 0, "data": 1, "public": 2}
HANDED = 104
MODES = {"ro": 1, "rw": 2}
PROTOCOLS = {"tcp": 6, "udp": 17}
# linuxd's ephemeral range (ports.rs's FIRST-LAST) and DHCP's and DHCPv6's ports.
EPHEMERAL = (32768, 60999)
NO_SERVICES = (67, 68, 546, 547)
MAX_HANDED = 4
LINK = 256


def pad(text: str, size: int) -> bytes:
    raw = text.encode()
    if len(raw) >= size:
        raise SystemExit(f"gen-partitions: {text!r} does not fit {size} bytes")
    return raw.ljust(size, b"\0")


def device(entry: dict) -> bytes:
    return (
        struct.pack(
            "<IIII",
            KINDS[entry["kind"]],
            1 if entry.get("needs_certified") else 0,
            entry.get("bdf", 0),
            entry.get("vendor", 0) | entry.get("device", 0) << 16,
        )
        + pad(entry.get("path", ""), 64)
        + pad(entry.get("compatible", ""), 32)
    )


def digest_of(root: str, path: str) -> bytes:
    with open(f"{root}/{path}", "rb") as handle:
        image = handle.read()
    # K14's digest: the length, then the pages zero-padded.
    padded = image + bytes(-len(image) % 4096)
    if not padded:
        padded = bytes(4096)
    return hashlib.sha256(struct.pack("<Q", len(padded)) + padded).digest()


def service_part(entry: dict, root: str) -> bytes:
    if entry.get("role") != "service":
        return bytes(48 + MAX_HANDED * HANDED)
    handed = entry.get("handed", [])
    if len(handed) > MAX_HANDED:
        raise SystemExit("gen-partitions: too many handed images")
    # log_rate: the service's rate on the debug log, bytes a second; 0 for the default (NS-12).
    body = pad(entry["app"], 32) + struct.pack(
        "<QII", entry["limit_bytes"], len(handed), entry.get("log_rate", 0)
    )
    for item in handed:
        # A string is an image; a table says its kind: image, data or public (no digest).
        path, kind = (item, "image") if isinstance(item, str) else (item["path"], item["kind"])
        digest = bytes(32) if kind == "public" else digest_of(root, path)
        body += pad(path, 64) + digest + struct.pack("<II", HANDED_KINDS[kind], 0)
    return body + bytes(HANDED * (MAX_HANDED - len(handed)))


def spans_of(entry: dict) -> list[tuple[int, int, int]]:
    """A net link's ports as (protocol, first, last), each port a span of one."""
    out = [(6, port, port) for port in entry.get("tcp", [])]
    out += [(17, port, port) for port in entry.get("udp", [])]
    out += [(PROTOCOLS[s["protocol"]], s["first"], s["last"]) for s in entry.get("ranges", [])]
    return out


def refuse_ports(links: list[dict]) -> None:
    """Exit naming the first port no service may have, or one declared twice."""
    seen: list[tuple[int, int, int]] = []
    for entry in links:
        if entry.get("kind") != "net":
            continue
        for protocol, first, last in spans_of(entry):
            if first <= EPHEMERAL[1] and EPHEMERAL[0] <= last:
                raise SystemExit(f"gen-partitions: link {entry['name']}: {first}-{last} is inside linuxd's ephemeral range")
            if any(first <= port <= last for port in NO_SERVICES):
                raise SystemExit(f"gen-partitions: link {entry['name']}: {first}-{last} meets DHCP's ports")
            if any(p == protocol and first <= b and a <= last for p, a, b in seen):
                raise SystemExit(f"gen-partitions: link {entry['name']}: {first}-{last} declared twice")
            seen.append((protocol, first, last))


def link(entry: dict, rows: dict[str, int]) -> bytes:
    kind = entry["kind"]
    source = rows[entry["from"]]
    target = rows[entry.get("to", entry["from"])]
    head = struct.pack("<HHI", source, target, LINK_KINDS[kind]) + pad(entry["name"], 32)
    if kind == "net":
        tcp, udp, ranges = entry.get("tcp", []), entry.get("udp", []), entry.get("ranges", [])
        payload = struct.pack("<BBBB", len(tcp), len(udp), len(ranges), 0)
        payload += struct.pack("<16H", *(tcp + [0] * (16 - len(tcp))))
        payload += struct.pack("<16H", *(udp + [0] * (16 - len(udp))))
        for span in ranges:
            payload += struct.pack("<BBHH", PROTOCOLS[span["protocol"]], 0, span["first"], span["last"])
        payload += bytes(6 * (4 - len(ranges)))
    elif kind == "tpm":
        payload = struct.pack("<BB", entry["slot"], 1)
    elif kind == "files":
        payload = pad(entry["label"], 64) + pad(entry["dir"], 128) + struct.pack("<I", MODES[entry["mode"]])
    else:
        payload = b""
    return head + payload + bytes(LINK - len(head) - len(payload))


def partition(entry: dict, root: str, version: int) -> bytes:
    # Nobody measures the machine's own partition, so no digest of it would be compared.
    digest = bytes(32) if entry.get("role") == "machine" else digest_of(root, entry["image"])
    devices = entry.get("devices", [])
    if len(devices) > MAX_DEVICES:
        raise SystemExit("gen-partitions: too many devices")
    body = (
        pad(entry["name"], 32)
        + digest
        + pad(entry["image"], 64)
        + struct.pack(
            "<QQQII",
            entry.get("reserve_pages", 0),
            entry.get("budget_ns", 0),
            entry.get("window_ns", 0),
            entry.get("restarts", 0),
            len(devices),
        )
        + struct.pack("<II", ROLES[entry.get("role", "plain")], 0)
    )
    for item in devices:
        body += device(item)
    body += bytes(DEVICE * (MAX_DEVICES - len(devices)))
    if version != 1:
        body += service_part(entry, root)
    return body


def self_test() -> int:
    """Each of the port refusals, and a link they let by."""
    def net(name: str, **ports) -> dict:
        return {"kind": "net", "name": name, "from": "a", **ports}

    allowed = [net("one", tcp=[7], ranges=[{"protocol": "tcp", "first": 61000, "last": 61099}]),
               net("two", tcp=[61100], udp=[7])]
    refuse_ports(allowed)
    for what, links, words in [
        ("ephemeral range", [net("x", tcp=[33000])], "ephemeral"),
        ("ephemeral range by a range", [net("x", ranges=[{"protocol": "udp", "first": 60990, "last": 61010}])], "ephemeral"),
        ("DHCP's port", [net("x", udp=[68])], "DHCP"),
        ("DHCPv6's port", [net("x", udp=[547])], "DHCP"),
        ("a port twice across links", [net("x", tcp=[7]), net("y", tcp=[7])], "twice"),
        ("a port inside a range twice", [net("x", tcp=[61050], ranges=[{"protocol": "tcp", "first": 61000, "last": 61099}])], "twice"),
    ]:
        try:
            refuse_ports(links)
        except SystemExit as refused:
            if words in str(refused):
                continue
            print(f"gen-partitions: self-test: {what} was refused as {refused}, not {words!r}")
            return 1
        print(f"gen-partitions: self-test: {what} was not refused")
        return 1
    print("gen-partitions: self-test: every port refusal holds")
    return 0


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    toml_path, root, out = sys.argv[1:4]
    with open(toml_path, "rb") as handle:
        config = tomllib.load(handle)
    partitions = config.get("partition", [])
    links = config.get("link", [])
    # A service or TPM row (TPM-SEALED-KEYS.md section 4) is version 2's alone.
    services = any(entry.get("role") in ("service", "tpm") for entry in partitions)
    version = 2 if services or links else 1
    if any(entry.get("role") == "machine" for entry in partitions):
        version = 3
    data = b"FXPD" + struct.pack("<HHII", version, len(partitions), config.get("max_processes", 0), config.get("ready_ms", 0))
    if version != 1:
        data += struct.pack("<H", len(links)) + bytes(14)
    for entry in partitions:
        data += partition(entry, root, version)
    rows = {entry["name"]: index for index, entry in enumerate(partitions)}
    refuse_ports(links)
    for entry in links:
        data += link(entry, rows)
    with open(out, "wb") as handle:
        handle.write(data)
    return 0


if __name__ == "__main__":
    sys.exit(main())
