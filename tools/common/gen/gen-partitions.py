#!/usr/bin/env python3
"""Write `.ferrix/partitions` from a TOML (docs/microkernel/BOOT-AUTHORITY.md §5).

Version 1 unless the TOML has a service or TPM row (`role = "service"`, `"tpm"`) or a `[[link]]`;
then version 2 (docs/microkernel/NATIVE-SERVICES.md §3.4, NS-4a), whose form is
`ferrix-partition-desc`'s.

Uncertified: `tools/common/check/check-partitions.py`, separate code, judges the
bytes this writes. Usage: gen-partitions.py TOML ROOT OUT, ROOT being where the
images' paths are relative to.
"""
import hashlib
import struct
import sys
import tomllib

HEADER = 16
MAX_DEVICES = 8
DEVICE = 112
KINDS = {"pci": 1, "tree": 2, "tpm": 3}
ROLES = {"plain": 0, "files": 1, "linux": 2, "service": 3, "tpm": 5}
LINK_KINDS = {"channel": 1, "net": 2, "files": 3, "tpm": 4}
HANDED_KINDS = {"image": 0, "data": 1, "public": 2}
HANDED = 104
MODES = {"ro": 1, "rw": 2}
PROTOCOLS = {"tcp": 6, "udp": 17}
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
    digest = digest_of(root, entry["image"])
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
    if version == 2:
        body += service_part(entry, root)
    return body


def main() -> int:
    toml_path, root, out = sys.argv[1:4]
    with open(toml_path, "rb") as handle:
        config = tomllib.load(handle)
    partitions = config.get("partition", [])
    links = config.get("link", [])
    # A service or TPM row (TPM-SEALED-KEYS.md section 4) is version 2's alone.
    services = any(entry.get("role") in ("service", "tpm") for entry in partitions)
    version = 2 if services or links else 1
    data = b"FXPD" + struct.pack("<HHII", version, len(partitions), config.get("max_processes", 0), config.get("ready_ms", 0))
    if version == 2:
        data += struct.pack("<H", len(links)) + bytes(14)
    for entry in partitions:
        data += partition(entry, root, version)
    rows = {entry["name"]: index for index, entry in enumerate(partitions)}
    for entry in links:
        data += link(entry, rows)
    with open(out, "wb") as handle:
        handle.write(data)
    return 0


if __name__ == "__main__":
    sys.exit(main())
