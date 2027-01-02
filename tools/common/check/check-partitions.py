#!/usr/bin/env python3
"""Judge a partitions description by its bytes (docs/microkernel/BOOT-AUTHORITY.md §5).

T2 / TQL-5, and separate code from the generator (not F-27's independence): it
parses the file itself, reading the images from ROOT, and refuses a digest that is
not its image's, a device named twice, a reservation past the board's memory, and any
malformed field. Service rows and links (docs/microkernel/NATIVE-SERVICES.md §3.4, NS-4a, ledger
11563 D1-D5): each bound of the format is a refusal here
as it is of the kernel's parser, a handed image whose digest is not its file's is
refused, links join rows that exist and of one app, and a service row holds no device.
At most one row is the machine's own partition (docs/microkernel/FIRST-PROCESS.md §3.6): an image the
image holds, its frames, and nothing else. The one version is 4, whose devices are a table behind the
header, all the kernel reads (§9.4): every row's in the rows' order, and none nobody's.
NS-5a (docs/microkernel/NATIVE-SERVICES-MANIFEST.md, ledger 11563 T1, 11725): given
`--policy` it refuses any service row past the platform's policy file, read with the
standard library's own TOML reader; `--claim` refuses every service row (T3, until a grants
file exists); `--render` writes the description it judged, and only one it accepts.
Usage: check-partitions.py FILE ROOT [--memory-pages N] [--policy TOML] [--claim]
[--render OUT [--no-digests]] | --self-test.
"""
import argparse
import hashlib
import os
import struct
import subprocess
import sys
import tempfile
import tomllib

VERSION, HEADER, SERVICE_AT, DEVICE, DEVICES = 4, 32, 168, 112, 8
# What the manager's first message carries beside its job, the debug log and the description.
LISTED_MOST = 61
HANDED, HANDED_AT = 104, 48
SERVICE_PART = HANDED_AT + 4 * HANDED
PARTITION = SERVICE_AT + SERVICE_PART
LINK, MAX_LINKS, MAX_HANDED = 256, 32, 4
ROLE_FILES, ROLE_LINUX, ROLE_SERVICE, ROLE_TPM, ROLE_MACHINE = 1, 2, 3, 5, 6
# What one request to the kernel holds beside the machine's own partition.
FURTHER_MOST = 3
# netd's network ends beside the machine's own: each further partition's and each unit's.
NET_ENDS_MOST = 7
CHANNEL, NET, FILES, TPM, LOG = 1, 2, 3, 4, 5
KIND_TPM = 3
HANDED_DATA, HANDED_PUBLIC = 1, 2
SERVICE_MOST, SERVICES_MOST, MOST_RESTARTS = 1 << 30, 2 << 30, 1000
# NS-12: a service's debug-log rate (bytes a second) when its row gives none, the most a row
# may give, and every service's together at most an eighth of the kernel's 128 KiB ring.
LOG_RATE_DEFAULT, LOG_RATE_MAX, LOG_RATES_MOST = 1024, 2048, 16384
RESERVED_PORTS = {67, 68, 546, 547}
EPHEMERAL = (32768, 60999)


def text(field: bytes, what: str, problems: list[str]) -> str:
    end = field.find(b"\0")
    if end < 0 or field[end:].strip(b"\0"):
        problems.append(f"{what}: not NUL-padded")
        return ""
    return field[:end].decode(errors="replace")


def digest_of(root: str, path: str, what: str, problems: list[str]) -> bytes | None:
    try:
        with open(f"{root}/{path}", "rb") as handle:
            data = handle.read()
    except OSError as error:
        problems.append(f"{what}: {path}: {error}")
        return None
    padded = data + bytes(-len(data) % 4096)
    if not padded:
        padded = bytes(4096)
    return hashlib.sha256(struct.pack("<Q", len(padded)) + padded).digest()


def path_in(field: bytes, what: str, problems: list[str]) -> str:
    """A file's path in the archive: text, of printable bytes alone, which is all the kernel takes."""
    path = text(field, what, problems)
    if any(not 0x21 <= ord(letter) <= 0x7E for letter in path):
        problems.append(f"{what}: {path!r} is a path of other than printable bytes")
    return path


def service(data: bytes, at: int, name: str, role: int, root: str, problems: list[str]) -> dict:
    """A row's service part: zero but for a service row, bounded in one."""
    part = data[at + SERVICE_AT : at + PARTITION]
    if role != ROLE_SERVICE:
        if part.strip(b"\0"):
            problems.append(f"{name}: a service part in a row that is no service")
        return {}
    app = text(part[:32], f"{name}'s app", problems)
    limit, handed, log_rate = struct.unpack_from("<QII", part, 32)
    pages = struct.unpack_from("<Q", data, at + 128)[0]
    restarts, used = struct.unpack_from("<II", data, at + 152)
    if not app:
        problems.append(f"{name}: a service row of no app")
    if used:
        problems.append(f"{name}: a service row with {used} devices")
    if log_rate > LOG_RATE_MAX:
        problems.append(f"{name}: a debug-log rate of {log_rate} bytes a second, past {LOG_RATE_MAX}")
    if not 0 < limit <= SERVICE_MOST:
        problems.append(f"{name}: a limit of {limit} bytes")
    if pages * 4096 > limit:
        problems.append(f"{name}: a promise of {pages} pages past its limit of {limit} bytes")
    if restarts > MOST_RESTARTS:
        problems.append(f"{name}: {restarts} restarts")
    if handed > MAX_HANDED:
        problems.append(f"{name}: {handed} handed images")
        handed = MAX_HANDED
    for slot in range(4):
        one = part[HANDED_AT + slot * HANDED : HANDED_AT + (slot + 1) * HANDED]
        if slot >= handed:
            if one.strip(b"\0"):
                problems.append(f"{name}: handed image {slot} past its count")
            continue
        path = path_in(one[:64], f"{name}'s handed image {slot}", problems)
        flags, zero = struct.unpack_from("<II", one, 96)
        if not path:
            problems.append(f"{name}: handed image {slot} has no path")
            continue
        if flags not in (0, HANDED_DATA, HANDED_PUBLIC) or zero:
            problems.append(f"{name}: handed file {path} of flags {flags}, reserved {zero}")
            continue
        if flags == HANDED_PUBLIC:
            # A public data file (11632 T5): named without a digest, never compared.
            if one[64:96].strip(b"\0"):
                problems.append(f"{name}: the public file {path} carries a digest")
            if not os.path.isfile(f"{root}/{path}"):
                problems.append(f"{name}: the public file {path} is not in the image")
            continue
        real = digest_of(root, path, f"{name}'s handed image", problems)
        if real is not None and real != one[64:96]:
            problems.append(f"{name}: its handed image {path}'s digest is not the file's")
    return {
        "app": app,
        "restarts": restarts,
        "promise": pages * 4096,
        "limit": limit,
        "handed": handed,
        "handed_files": [
            (
                ("image", "data", "public")[min(struct.unpack_from("<I", one, 96)[0], 2)],
                text(one[:64], f"{name}'s handed image", []),
                one[64:96].hex(),
            )
            for slot in range(min(handed, MAX_HANDED))
            for one in [part[HANDED_AT + slot * HANDED : HANDED_AT + (slot + 1) * HANDED]]
        ],
        "log_rate": log_rate or LOG_RATE_DEFAULT,
    }


def spans(payload: bytes, protocol: int) -> list[tuple[int, int]]:
    tcp, udp, ranges = payload[0], payload[1], payload[2]
    out = []
    if protocol == 6:
        out += [(port, port) for port in struct.unpack_from(f"<{min(tcp, 16)}H", payload, 4)]
    else:
        out += [(port, port) for port in struct.unpack_from(f"<{min(udp, 16)}H", payload, 36)]
    for slot in range(min(ranges, 4)):
        kind, _, first, last = struct.unpack_from("<BBHH", payload, 68 + 6 * slot)
        if kind == protocol:
            out.append((first, last))
    return out


def ports(payload: bytes, name: str, problems: list[str]) -> None:
    tcp, udp, ranges, reserved = payload[0], payload[1], payload[2], payload[3]
    if tcp > 16 or udp > 16 or ranges > 4 or reserved:
        problems.append(f"link {name}: counts {tcp}, {udp}, {ranges}, {reserved} past the format's")
        return
    for used, at in ((tcp, 4), (udp, 36)):
        for slot, port in enumerate(struct.unpack_from("<16H", payload, at)):
            if (slot < used) != (port != 0):
                problems.append(f"link {name}: port slot {slot} is {port} with {used} in use")
    for slot in range(4):
        entry = payload[68 + 6 * slot : 74 + 6 * slot]
        if slot >= ranges:
            if entry.strip(b"\0"):
                problems.append(f"link {name}: range {slot} past its count")
            continue
        kind, zero, first, last = struct.unpack("<BBHH", entry)
        if kind not in (6, 17) or zero or first == 0 or first > last:
            problems.append(f"link {name}: range {slot} is {kind}, {first}-{last}")
    if payload[92:].strip(b"\0"):
        problems.append(f"link {name}: bytes past its ports")
    for protocol in (6, 17):
        seen: list[tuple[int, int]] = []
        for first, last in spans(payload, protocol):
            if any(first <= port <= last for port in RESERVED_PORTS) or (
                first <= EPHEMERAL[1] and EPHEMERAL[0] <= last
            ):
                problems.append(f"link {name}: {first}-{last} meets a port no service may have")
            if any(first <= b and a <= last for a, b in seen):
                problems.append(f"link {name}: {first}-{last} declared twice")
            seen.append((first, last))


def grant(payload: bytes, name: str, problems: list[str]) -> str:
    label = text(payload[:64], f"link {name}'s label", problems)
    directory = text(payload[64:192], f"link {name}'s directory", problems)
    mode = struct.unpack_from("<I", payload, 192)[0]
    if not label:
        problems.append(f"link {name}: a grant of no label")
    parts = directory.split("/")
    if not directory or any(part in ("", ".", "..") for part in parts):
        problems.append(f"link {name}: the directory {directory!r} is not relative and inside")
    if mode not in (1, 2):
        problems.append(f"link {name}: mode {mode}")
    if payload[196:].strip(b"\0"):
        problems.append(f"link {name}: bytes past its grant")
    return label


def links(
    data: bytes, at: int, count: int, rows: list[dict], problems: list[str], found: list[dict] | None = None
) -> int:
    """The links table; answers how many `net` links, each a channel the manager holds.
    Each link read whole goes into `found`, for the policy and the rendering."""
    nets = readers = 0
    seen_names: set[tuple[int, str]] = set()
    netted: set[int] = set()
    labels: set = set()
    declared: list[tuple[str, bytes]] = []
    for index in range(count):
        record = data[at + index * LINK : at + (index + 1) * LINK]
        source, target, kind = struct.unpack_from("<HHI", record)
        name = text(record[8:40], f"link {index}'s name", problems) or f"#{index}"
        payload = record[40:]
        if source >= len(rows) or target >= len(rows):
            problems.append(f"link {name}: joins a row that is not there")
            continue
        if rows[source]["role"] != ROLE_SERVICE:
            problems.append(f"link {name}: from a row that is no service unit")
        if (source, name) in seen_names:
            problems.append(f"link {name}: twice from one row")
        seen_names.add((source, name))
        if found is not None:
            found.append({"name": name, "from": source, "to": target, "kind": kind, "payload": payload})
        if kind == CHANNEL:
            if source == target or rows[target]["role"] != ROLE_SERVICE:
                problems.append(f"link {name}: a channel not between two units")
            elif rows[target].get("app") != rows[source].get("app"):
                problems.append(f"link {name}: a channel across apps")
            if payload.strip(b"\0"):
                problems.append(f"link {name}: a channel with a payload")
        elif kind == NET:
            nets += 1
            if source != target:
                problems.append(f"link {name}: a network link to another row")
            if source in netted:
                problems.append(f"link {name}: a second network link of one unit")
            netted.add(source)
            ports(payload, name, problems)
            for other_name, other in declared:
                for protocol in (6, 17):
                    if any(
                        a <= d and c <= b
                        for a, b in spans(payload, protocol)
                        for c, d in spans(other, protocol)
                    ):
                        problems.append(f"link {name}: a port link {other_name} declares too")
            declared.append((name, payload))
        elif kind == LOG:
            if source != target:
                problems.append(f"link {name}: a log link to another row")
            if payload.strip(b"\0"):
                problems.append(f"link {name}: a log link with a payload")
            readers += 1
            if readers > 1:
                problems.append(f"link {name}: a second reader of the kernel log")
        elif kind == TPM:
            slot, mode = payload[0], payload[1]
            if rows[target]["role"] != ROLE_TPM:
                problems.append(f"link {name}: a TPM link not to the TPM row")
            if slot > 7 or mode != 1 or payload[2:].strip(b"\0"):
                problems.append(f"link {name}: TPM slot {slot}, mode {mode}")
            if ("slot", slot) in labels:
                problems.append(f"link {name}: TPM slot {slot} held twice")
            labels.add(("slot", slot))
        elif kind == FILES:
            if rows[target]["role"] != ROLE_FILES:
                problems.append(f"link {name}: a grant not on the file server")
            label = grant(payload, name, problems)
            if label in labels:
                problems.append(f"link {name}: the label {label} granted twice")
            labels.add(label)
        else:
            problems.append(f"link {name}: kind {kind}")
    return nets


def judge(data: bytes, root: str, memory_pages: int | None, read: dict | None = None) -> list[str]:
    """Every refusal of `data`'s bytes; what was read (rows, links) goes into `read`."""
    problems: list[str] = []
    if len(data) < HEADER or data[:4] != b"FXPD":
        return ["no FXPD header"]
    version, count, _processes, _ready_millis, link_count, listed = struct.unpack_from("<HHIIHH", data, 4)
    if version != VERSION:
        return [f"version {version}"]
    if count > 16:
        return [f"{count} partitions"]
    if data[20:HEADER].strip(b"\0"):
        problems.append("the header's reserved bytes are not zero")
    if link_count > MAX_LINKS:
        return problems + [f"{link_count} links"]
    if listed > LISTED_MOST:
        return problems + [f"{listed} devices: more than the manager's first message holds"]
    rows_at = HEADER + listed * DEVICE
    if len(data) != rows_at + count * PARTITION + link_count * LINK:
        return problems + [f"{len(data)} bytes for {listed} devices, {count} partitions and {link_count} links"]
    given = 0
    seen: set[tuple] = set()
    reserve = 0
    servers = 0
    held = 0
    handed = 0
    rows: list[dict] = []
    for index in range(count):
        at = rows_at + index * PARTITION
        name = text(data[at : at + 32], f"partition {index}'s name", problems)
        digest = data[at + 32 : at + 64]
        image = path_in(data[at + 64 : at + 128], f"{name}'s image", problems)
        pages, _budget, _window, _restarts, used = struct.unpack_from("<QQQII", data, at + 128)
        role, reserved = struct.unpack_from("<II", data, at + 160)
        if role not in (0, 1, 2, 3, 5, 6):
            problems.append(f"{name}: role {role}")
        if reserved:
            problems.append(f"{name}: its reserved word is {reserved}")
        reserve += pages
        if role == ROLE_MACHINE:
            # Measured by nobody, so no digest: but the file is there, or the boot would stop.
            if not image or not os.path.isfile(f"{root}/{image}"):
                problems.append(f"{name}: the machine's own image {image!r} is not in the image")
            if digest.strip(b"\0"):
                problems.append(f"{name}: a digest, which nobody compares")
            if data[at + 136 : at + 160].strip(b"\0"):
                problems.append(f"{name}: more than an image and its frames")
        else:
            real = digest_of(root, image, name, problems)
            if real is not None and real != digest:
                problems.append(f"{name}: its digest is not {image}'s")
        row = {"role": role, "devices": used, "name": name, "image": image, "digest": digest.hex(), "pages": pages}
        row.update(service(data, at, name, role, root, problems))
        handed += row.get("handed", 0)
        rows.append(row)
        first, given = given, given + used
        if used > DEVICES or given > listed:
            problems.append(f"{name}: {used} devices, with {listed - first} left in the table")
            continue
        servers += role == ROLE_FILES
        held += used
        for slot in range(used):
            place = HEADER + (first + slot) * DEVICE
            kind, flags, bdf, ids = struct.unpack_from("<IIII", data, place)
            if flags & 1:
                problems.append(f"{name}: device {slot} needs a certified driver: this kernel has no grant")
            if kind not in (1, 2, 3) or flags & ~1:
                problems.append(f"{name}: device {slot} of kind {kind}, flags {flags}")
            # The TPM's node is no disk and no safety partition's: it does not stand
            # against a file server (TPM-SEALED-KEYS.md section 4).
            held -= kind == KIND_TPM
            if (kind == KIND_TPM) != (role == ROLE_TPM):
                problems.append(f"{name}: a TPM's node outside the TPM row, or another device in it")
            # The TPM's record names no place: the ACPI TPM2 table says where the one
            # TPM is (TPM-SEALED-KEYS.md section 4, L.object.379).
            if kind == KIND_TPM and (bdf or ids or any(data[place + 16 : place + 112])):
                problems.append(f"{name}: a TPM's record names a place")
            key = (kind, bdf, data[place + 16 : place + 80])
            if key in seen:
                problems.append(f"{name}: device {slot} is named twice")
            seen.add(key)
            _ = ids
    apps: dict[str, int] = {}
    rates: dict[str, int] = {}
    promised = 0
    for row in rows:
        if row["role"] != ROLE_SERVICE:
            continue
        promised += row["promise"]
        if apps.setdefault(row["app"], row["restarts"]) != row["restarts"]:
            problems.append(f"service {row['app']}: its rows' restart rules differ")
        if rates.setdefault(row["app"], row["log_rate"]) != row["log_rate"]:
            problems.append(f"service {row['app']}: its rows' debug-log rates differ")
    if promised > SERVICES_MOST:
        problems.append(f"services promised {promised} bytes, past {SERVICES_MOST}")
    # NS-12: every service's rate together at most an eighth of the kernel's 128 KiB ring.
    if sum(rates.values()) > LOG_RATES_MOST:
        problems.append(f"services' debug-log rates come to {sum(rates.values())} bytes a second, past {LOG_RATES_MOST}")
    found: list[dict] = []
    nets = links(data, rows_at + count * PARTITION, link_count, rows, problems, found)
    if given != listed:
        problems.append(f"{listed} devices in the table, and the rows have {given}")
    if read is not None:
        read.update({"rows": rows, "links": found})
    if servers > 1:
        problems.append(f"{servers} file servers")
    machines = sum(row["role"] == ROLE_MACHINE for row in rows)
    if machines > 1:
        problems.append(f"{machines} rows for the machine's own partition")
    further = sum(row["role"] == ROLE_LINUX for row in rows)
    if further > FURTHER_MOST:
        problems.append(f"{further} further Linux partitions")
    tpms = sum(row["role"] == ROLE_TPM for row in rows)
    if tpms > 1:
        problems.append(f"{tpms} TPM rows")
    for row in rows:
        if row["role"] == ROLE_TPM and not row.get("devices"):
            problems.append("a TPM row without the TPM's node")
    if servers and held:
        problems.append("a file server beside a safety device: no volume is bound yet")
    # What the kernel answers the manager with in one message: no image of a partition it makes itself.
    images = count - machines - further
    if 2 * servers + images + handed + nets > 64:
        problems.append(f"{images} images and {handed} handed: more than one answer to the manager holds")
    if further + nets > NET_ENDS_MOST:
        problems.append(f"{further + nets} network ends beside the machine's own: netd takes {NET_ENDS_MOST}")
    if memory_pages is not None and reserve > memory_pages:
        problems.append(f"{reserve} pages reserved of {memory_pages}")
    return problems


# The platform's policy (tools/common/data/service-policy.toml, NATIVE-SERVICES-MANIFEST.md §4):
# caps only. A value past the format's own bound is refused as the policy's, never obeyed.
UNITS = {"KiB": 1 << 10, "MiB": 1 << 20, "GiB": 1 << 30}


def size(value: str, what: str, problems: list[str]) -> int:
    for unit, scale in UNITS.items():
        if isinstance(value, str) and value.endswith(unit) and value[: -len(unit)].isdigit():
            return int(value[: -len(unit)]) * scale
    problems.append(f"policy: {what} = {value!r} is not a size")
    return 0


def count(value: str, what: str, problems: list[str]) -> int:
    if isinstance(value, str) and value.isdigit():
        return int(value)
    problems.append(f"policy: {what} = {value!r} is not a number")
    return 0


def span_list(values: list, what: str, problems: list[str], least: int = 1) -> list[tuple[int, int]]:
    out = []
    for value in values if isinstance(values, list) else [values]:
        first, _, last = str(value).partition("-")
        if not first.isdigit() or (last and not last.isdigit()):
            problems.append(f"policy: {what} holds {value!r}, not a port or a range")
            continue
        low, high = int(first), int(last or first)
        if not least <= low <= high <= 65535:
            problems.append(f"policy: {what} holds {value!r}")
            continue
        out.append((low, high))
    return out


def read_policy(path: str, problems: list[str]) -> dict:
    """The policy file, every key known and every value within the format's bound."""
    try:
        with open(path, "rb") as handle:
            raw = tomllib.load(handle)
    except (OSError, tomllib.TOMLDecodeError) as error:
        problems.append(f"policy: {path}: {error}")
        return {}
    known = {
        "ports": {"allowed", "linux-serves"},
        "budget": {"unit-promise", "unit-limit", "app-promise", "all-promise"},
        "log": {"rate", "all"},
        "counts": {"units", "links", "services"},
        "restart": {"most"},
        "tpm": {"slots"},
        "kernel-log": {"readers"},
    }
    for table, keys in raw.items():
        if table not in known or not isinstance(keys, dict):
            problems.append(f"policy: [{table}] is no table of the policy")
            continue
        for key in keys:
            if key not in known[table]:
                problems.append(f"policy: [{table}] {key} is no key of the policy")
    for table, keys in known.items():
        for key in keys:
            if key not in raw.get(table, {}):
                problems.append(f"policy: [{table}] {key} is missing")
    if problems:
        return {}
    budget, log, counts = raw["budget"], raw["log"], raw["counts"]
    policy = {
        "allowed": span_list(raw["ports"]["allowed"], "[ports] allowed", problems),
        "linux": span_list(raw["ports"]["linux-serves"], "[ports] linux-serves", problems),
        "unit_promise": size(budget["unit-promise"], "unit-promise", problems),
        "unit_limit": size(budget["unit-limit"], "unit-limit", problems),
        "app_promise": size(budget["app-promise"], "app-promise", problems),
        "all_promise": size(budget["all-promise"], "all-promise", problems),
        "rate": count(log["rate"], "[log] rate", problems),
        "rates": count(log["all"], "[log] all", problems),
        "units": count(counts["units"], "[counts] units", problems),
        "links": count(counts["links"], "[counts] links", problems),
        "services": count(counts["services"], "[counts] services", problems),
        "restarts": count(raw["restart"]["most"], "[restart] most", problems),
        "readers": count(raw["kernel-log"]["readers"], "[kernel-log] readers", problems),
        "slots": span_list(raw["tpm"]["slots"], "[tpm] slots", problems, 0),
    }
    for key, most in (
        ("unit_promise", SERVICE_MOST), ("unit_limit", SERVICE_MOST), ("app_promise", SERVICES_MOST),
        ("all_promise", SERVICES_MOST), ("rate", LOG_RATE_MAX), ("rates", LOG_RATES_MOST),
        ("restarts", MOST_RESTARTS), ("links", MAX_LINKS), ("services", 16), ("units", 16), ("readers", 1),
    ):
        if policy[key] > most:
            problems.append(f"policy: {key} {policy[key]} is past the format's {most}")
    for first, last in policy["allowed"]:
        if any(first <= port <= last for port in RESERVED_PORTS) or (first <= EPHEMERAL[1] and EPHEMERAL[0] <= last):
            problems.append(f"policy: [ports] allowed {first}-{last} meets a port the format refuses")
    if any(last > 7 for _, last in policy["slots"]):
        problems.append("policy: [tpm] slots past slot 7")
    return policy


def inside(first: int, last: int, allowed: list[tuple[int, int]]) -> bool:
    return any(low <= first and last <= high for low, high in allowed)


def policed(read: dict, policy: dict, claim: bool, from_test: bool = False) -> list[str]:
    """The service rows `judge` read, against the policy (NATIVE-SERVICES-MANIFEST.md §5).
    `from_test`: the rows were made from a test's service file (§7), refused under a claim
    whatever a grants file may later allow there (ledger 11776 D5)."""
    problems: list[str] = []
    rows, found = read.get("rows", []), read.get("links", [])
    units = [row for row in rows if row["role"] == ROLE_SERVICE]
    if claim and from_test and units:
        problems.append("rows made from a test's service file in an image that carries a claim")
    if claim and units:
        problems.append(f"an image that carries a claim has {len(units)} service rows and no grants file")
    apps: dict[str, list[dict]] = {}
    for row in units:
        apps.setdefault(row["app"], []).append(row)
        if row["promise"] > policy["unit_promise"]:
            problems.append(f"{row['name']}: a promise of {row['promise']} bytes past the policy's {policy['unit_promise']}")
        if row["limit"] > policy["unit_limit"]:
            problems.append(f"{row['name']}: a limit of {row['limit']} bytes past the policy's {policy['unit_limit']}")
        if row["restarts"] > policy["restarts"]:
            problems.append(f"{row['name']}: {row['restarts']} restarts past the policy's {policy['restarts']}")
        if row["log_rate"] > policy["rate"]:
            problems.append(f"{row['name']}: a debug-log rate of {row['log_rate']} past the policy's {policy['rate']}")
    if len(apps) > policy["services"]:
        problems.append(f"{len(apps)} services past the policy's {policy['services']}")
    rates = 0
    for app, members in apps.items():
        rates += members[0]["log_rate"]
        if len(members) > policy["units"]:
            problems.append(f"service {app}: {len(members)} units past the policy's {policy['units']}")
        promised = sum(row["promise"] for row in members)
        if promised > policy["app_promise"]:
            problems.append(f"service {app}: {promised} bytes promised past the policy's {policy['app_promise']}")
        indices = {index for index, row in enumerate(rows) if row in members}
        # Not the kernel log's: its readers have a count of their own.
        linked = sum(link["from"] in indices and link["kind"] != LOG for link in found)
        if linked > policy["links"]:
            problems.append(f"service {app}: {linked} links past the policy's {policy['links']}")
    if sum(row["promise"] for row in units) > policy["all_promise"]:
        problems.append(f"services promised {sum(row['promise'] for row in units)} bytes past the policy's {policy['all_promise']}")
    if rates > policy["rates"]:
        problems.append(f"services' debug-log rates come to {rates} past the policy's {policy['rates']}")
    readers = sum(link["kind"] == LOG for link in found)
    if readers > policy["readers"]:
        problems.append(f"{readers} readers of the kernel log past the policy's {policy['readers']}")
    for link in found:
        if link["kind"] == NET:
            for protocol in (6, 17):
                for first, last in spans(link["payload"], protocol):
                    if not inside(first, last, policy["allowed"]):
                        problems.append(f"link {link['name']}: {first}-{last} outside the policy's ports")
                    if any(first <= high and low <= last for low, high in policy["linux"]):
                        problems.append(f"link {link['name']}: {first}-{last} meets a port the platform's Linux side serves")
        elif link["kind"] == TPM and not inside(link["payload"][0], link["payload"][0], policy["slots"]):
            problems.append(f"link {link['name']}: TPM slot {link['payload'][0]} outside the policy's")
    return problems


KINDS_NAMED = {CHANNEL: "channel", NET: "net", FILES: "files", TPM: "tpm", LOG: "log"}
ROLES_NAMED = {0: "plain", ROLE_FILES: "files", ROLE_LINUX: "linux", ROLE_SERVICE: "service", ROLE_TPM: "tpm", ROLE_MACHINE: "machine"}


def render(read: dict, digests: bool) -> str:
    """The description `judge` read and accepted, as text a reader reads instead of its bytes
    (NATIVE-SERVICES-MANIFEST.md §5): the platform's rows, then each service, in the order of
    the bytes. `digests` False leaves the images' digests out (an app's own rendering, §6)."""
    rows, found = read["rows"], read["links"]
    out = ["# The partitions description, rendered by check-partitions.py from the bytes it accepted.", ""]
    shown = (lambda digest: f" sha256-k14 {digest}") if digests else (lambda digest: "")
    for row in rows:
        if row["role"] == ROLE_MACHINE:
            frames = f"{row['pages']} frames" if row["pages"] else "all the frames that are left"
            out.append(f"platform {row['name']}: role machine, image {row['image']} (measured by nobody), {frames}")
        elif row["role"] != ROLE_SERVICE:
            out.append(f"platform {row['name']}: role {ROLES_NAMED.get(row['role'], row['role'])}, image {row['image']}{shown(row['digest'])}")
    seen: list[str] = []
    for row in rows:
        if row["role"] == ROLE_SERVICE and row["app"] not in seen:
            seen.append(row["app"])
    for app in seen:
        members = [(index, row) for index, row in enumerate(rows) if row["role"] == ROLE_SERVICE and row["app"] == app]
        first = members[0][1]
        out += ["", f"service {app}: restarts {first['restarts']}, debug-log rate {first['log_rate']} bytes a second"]
        for index, row in members:
            out.append(f"  unit {row['name']}: image {row['image']}{shown(row['digest'])}, promise {row['promise']} bytes, limit {row['limit']} bytes")
            for kind, path, digest in row["handed_files"]:
                out.append(f"    handed {kind} {path}{'' if kind == 'public' else shown(digest)}")
            for link in found:
                if link["from"] != index:
                    continue
                kind = KINDS_NAMED.get(link["kind"], str(link["kind"]))
                if link["kind"] == NET:
                    tcp = [f"{a}" if a == b else f"{a}-{b}" for a, b in spans(link["payload"], 6)]
                    udp = [f"{a}" if a == b else f"{a}-{b}" for a, b in spans(link["payload"], 17)]
                    out.append(f"    net {link['name']}: tcp {', '.join(tcp) or '-'}; udp {', '.join(udp) or '-'}")
                elif link["kind"] == LOG:
                    out.append(f"    log {link['name']}: reads the kernel log")
                elif link["kind"] == TPM:
                    out.append(f"    tpm {link['name']}: slot {link['payload'][0]} of {rows[link['to']]['name']}")
                elif link["kind"] == FILES:
                    label = link["payload"][:64].split(b"\0")[0].decode(errors="replace")
                    directory = link["payload"][64:192].split(b"\0")[0].decode(errors="replace")
                    mode = {1: "ro", 2: "rw"}.get(struct.unpack_from("<I", link["payload"], 192)[0], "?")
                    out.append(f"    files {link['name']}: {label}:{directory} {mode} on {rows[link['to']]['name']}")
                else:
                    out.append(f"    {kind} {link['name']}: to {rows[link['to']]['name']}")
    return "\n".join(out) + "\n"


# A description for the self-test, written by the generator (separate code):
# its file server, two units of `example` with a channel, a network link and a grant.
SAMPLE = """
[[partition]]
name = "btrfsd"
image = "sbin/btrfsd"
role = "files"

[[partition]]
name = "front"
image = "sbin/front"
role = "service"
app = "example"
reserve_pages = 4
limit_bytes = 1048576
restarts = 2
handed = ["lib/work", { path = "share/table", kind = "data" }, { path = "etc/chain.pem", kind = "public" }]

[[partition]]
name = "vault"
image = "sbin/vault"
role = "service"
app = "example"
reserve_pages = 4
limit_bytes = 1048576
restarts = 2

[[link]]
from = "front"
to = "vault"
kind = "channel"
name = "vault"

[[link]]
from = "front"
kind = "net"
name = "net"
tcp = [443]
ranges = [{ protocol = "tcp", first = 61000, last = 61099 }]

[[link]]
from = "vault"
to = "btrfsd"
kind = "files"
name = "store"
label = "ferrix-secrets"
dir = "services/example"
mode = "rw"
"""

def put(data: bytearray, at: int, value: bytes) -> None:
    data[at : at + len(value)] = value


# Each a change to the sample's bytes and the words its refusal must hold: every bound of
# the format this checker holds, each one shown to refuse (ledger 11563 D2, T1).
ROW1 = HEADER + PARTITION
PART1 = ROW1 + SERVICE_AT
LINKS = HEADER + 3 * PARTITION
PLANTS = [
    ("version 3", lambda d: put(d, 4, b"\x03\x00"), "version 3"),
    ("a space in an image's path", lambda d: d.__setitem__(ROW1 + 64 + 4, 0x20), "a path of other than printable bytes"),
    ("a control byte in a handed path", lambda d: d.__setitem__(PART1 + HANDED_AT + 3, 0x0A), "a path of other than printable bytes"),
    ("version 5", lambda d: put(d, 4, b"\x05\x00"), "version 5"),
    ("header reserved", lambda d: d.__setitem__(20, 1), "reserved bytes"),
    ("33 links", lambda d: put(d, 16, b"\x21\x00"), "33 links"),
    ("no app", lambda d: put(d, PART1, bytes(32)), "no app"),
    ("no limit", lambda d: put(d, PART1 + 32, bytes(8)), "a limit of 0"),
    ("promise past limit", lambda d: d.__setitem__(ROW1 + 129, 1), "past its limit"),
    ("five handed", lambda d: d.__setitem__(PART1 + 40, 5), "5 handed"),
    ("public with a digest", lambda d: d.__setitem__(PART1 + HANDED_AT + 2 * HANDED + 64, 1), "carries a digest"),
    ("data with odd flags", lambda d: d.__setitem__(PART1 + HANDED_AT + HANDED + 96, 7), "of flags 7"),
    ("data's digest", lambda d: d.__setitem__(PART1 + HANDED_AT + HANDED + 64, d[PART1 + HANDED_AT + HANDED + 64] ^ 1), "share/table's digest"),
    ("handed digest", lambda d: d.__setitem__(PART1 + HANDED_AT + 64, d[PART1 + HANDED_AT + 64] ^ 1), "handed image lib/work's digest"),
    ("restarts differ", lambda d: d.__setitem__(ROW1 + PARTITION + 152, 7), "restart rules differ"),
    ("log rate past its most", lambda d: put(d, PART1 + 44, struct.pack("<I", 4096)), "past 2048"),
    ("log rates differ", lambda d: put(d, PART1 + 44, struct.pack("<I", 512)), "debug-log rates differ"),
    ("service part on the server", lambda d: d.__setitem__(HEADER + SERVICE_AT, 1), "no service"),
    ("a unit with a device", lambda d: d.__setitem__(ROW1 + 156, 1), "service row with 1 devices"),
    ("link to nowhere", lambda d: d.__setitem__(LINKS + 2, 9), "not there"),
    ("link from the server", lambda d: put(d, LINKS, b"\x00\x00"), "no service unit"),
    ("odd kind", lambda d: d.__setitem__(LINKS + 4, 9), "kind 9"),
    ("channel payload", lambda d: d.__setitem__(LINKS + 100, 1), "a channel with a payload"),
    ("channel across apps", lambda d: d.__setitem__(ROW1 + PARTITION + SERVICE_AT, ord("E")), "across apps"),
    ("net elsewhere", lambda d: d.__setitem__(LINKS + LINK + 2, 2), "to another row"),
    ("seventeen ports", lambda d: d.__setitem__(LINKS + LINK + 40, 17), "past the format's"),
    ("dhcp port", lambda d: put(d, LINKS + LINK + 44, struct.pack("<H", 67)), "no service may have"),
    ("ephemeral range", lambda d: put(d, LINKS + LINK + 110, struct.pack("<H", 33000)), "no service may have"),
    ("range backwards", lambda d: put(d, LINKS + LINK + 110, struct.pack("<H", 62000)), "range 0"),
    ("grant to a unit", lambda d: d.__setitem__(LINKS + 2 * LINK + 2, 1), "not on the file server"),
    ("grant upward", lambda d: put(d, LINKS + 2 * LINK + 104, b"services/../etc\0"), "not relative"),
    ("grant mode", lambda d: d.__setitem__(LINKS + 2 * LINK + 232, 9), "mode 9"),
    ("cut short", lambda d: d.__delitem__(slice(-1, None)), "bytes for 0 devices, 3 partitions"),
]


# The TPM's row and two holders' links (TPM-SEALED-KEYS.md §4), for the TPM plants.
TPM_SAMPLE = """
[[partition]]
name = "tpmd"
image = "sbin/tpmd"
role = "tpm"
[[partition.devices]]
kind = "tpm"

[[partition]]
name = "front"
image = "sbin/front"
role = "service"
app = "example"
reserve_pages = 4
limit_bytes = 1048576

[[link]]
from = "front"
to = "tpmd"
kind = "tpm"
name = "key"
slot = 3

[[link]]
from = "front"
to = "tpmd"
kind = "tpm"
name = "other"
slot = 4
"""
TPM_ROWS = HEADER + DEVICE
TPM_LINKS = TPM_ROWS + 2 * PARTITION
TPM_PLANTS = [
    ("slot 8", lambda d: d.__setitem__(TPM_LINKS + 40, 8), "TPM slot 8"),
    ("mode 0", lambda d: d.__setitem__(TPM_LINKS + 41, 0), "mode 0"),
    ("one slot twice", lambda d: d.__setitem__(TPM_LINKS + LINK + 40, 3), "TPM slot 3 held twice"),
    ("the node elsewhere", lambda d: d.__setitem__(TPM_ROWS + 160, 0), "outside the TPM row"),
    ("to a unit", lambda d: d.__setitem__(TPM_LINKS + 2, 1), "not to the TPM row"),
    ("a place named", lambda d: d.__setitem__(HEADER + 8, 1), "a TPM's record names a place"),
    ("a device no row's", lambda d: d.__setitem__(TPM_ROWS + 156, 0), "1 devices in the table, and the rows have 0"),
    ("a row with more than the table has", lambda d: d.__setitem__(TPM_ROWS + 156, 2), "2 devices, with 1 left in the table"),
    ("62 devices", lambda d: d.__setitem__(18, 62), "62 devices: more than"),
]


# Two units, one of which reads the kernel log (LODE-USER-KERNEL.md §1a).
LOG_SAMPLE = """
[[partition]]
name = "front"
image = "sbin/front"
role = "service"
app = "example"
reserve_pages = 4
limit_bytes = 1048576

[[partition]]
name = "vault"
image = "sbin/vault"
role = "service"
app = "example"
reserve_pages = 4
limit_bytes = 1048576

[[link]]
from = "front"
kind = "log"
name = "kernel-log"

[[link]]
from = "vault"
to = "front"
kind = "channel"
name = "peer"
"""
LOG_LINKS = HEADER + 2 * PARTITION
LOG_PLANTS = [
    ("a log link elsewhere", lambda d: d.__setitem__(LOG_LINKS + 2, 1), "a log link to another row"),
    ("a log link's payload", lambda d: d.__setitem__(LOG_LINKS + 40, 1), "a log link with a payload"),
    ("two readers", lambda d: (d.__setitem__(LOG_LINKS + LINK + 4, 5), d.__setitem__(LOG_LINKS + LINK + 2, 1)), "a second reader"),
]


# As many network ends as netd takes: seven units with one each, and an eighth unit without.
NET_SAMPLE = "".join(
    f'[[partition]]\nname = "unit{n}"\nimage = "sbin/front"\nrole = "service"\napp = "a{n}"\nreserve_pages = 4\nlimit_bytes = 1048576\n'
    for n in range(8)
) + "".join(f'[[link]]\nfrom = "unit{n}"\nkind = "net"\nname = "net"\ntcp = [{100 + n}]\n' for n in range(7)) + """
[[link]]
from = "unit7"
kind = "log"
name = "log"
"""
NET_LINKS = HEADER + 8 * PARTITION
NET_PLANTS = [
    ("an eighth network end", lambda d: d.__setitem__(NET_LINKS + 7 * LINK + 4, 2), "8 network ends"),
]


# The machine's own partition (FIRST-PROCESS.md §3.6), three further ones and a file server.
MACHINE_SAMPLE = """
[[partition]]
name = "linuxd"
image = "sbin/linuxd"
role = "machine"
reserve_pages = 65536

[[partition]]
name = "btrfsd"
image = "sbin/btrfsd"
role = "files"
""" + "".join(
    f'[[partition]]\nname = "further{n}"\nimage = "sbin/linuxd"\nrole = "linux"\nreserve_pages = 9\n' for n in (1, 2, 3)
)
# Where row 1, the file server's, has its role: made a second machine row, or a fourth further one.
SERVER_ROLE = HEADER + PARTITION + 160
MACHINE_PLANTS = [
    ("no image", lambda d: put(d, HEADER + 64, bytes(64)), "is not in the image"),
    ("an image that is not there", lambda d: put(d, HEADER + 64, b"sbin/linuxe"), "is not in the image"),
    ("a digest", lambda d: d.__setitem__(HEADER + 40, 1), "a digest, which nobody compares"),
    ("a restart", lambda d: d.__setitem__(HEADER + 152, 1), "more than an image and its frames"),
    ("a window", lambda d: d.__setitem__(HEADER + 144, 1), "more than an image and its frames"),
    ("a device", lambda d: put(d, HEADER + 156, b"\x01\0\0\0"), "more than an image and its frames"),
    ("a service part", lambda d: d.__setitem__(HEADER + SERVICE_AT + 9, 1), "no service"),
    ("a second machine row", lambda d: d.__setitem__(SERVER_ROLE, 6), "2 rows for the machine's own partition"),
    ("a fourth further one", lambda d: d.__setitem__(SERVER_ROLE, 2), "4 further Linux partitions"),
]


HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, "..", "..", ".."))
POLICY = os.path.join(REPO, "tools", "common", "data", "service-policy.toml")


def served_by_linux_side() -> set[int]:
    """The ports the image build's own sources have the platform's Linux side serve (P2):
    init's socket units, as xtask writes them, and adbd's default port."""
    import re

    ports: set[int] = set()
    with open(os.path.join(REPO, "tools", "common", "xtask", "src", "init.rs"), encoding="utf-8") as handle:
        ports |= {int(port) for port in re.findall(r"Listen(?:Stream|Datagram)=(?:[0-9.]+:)?([0-9]+)", handle.read())}
    with open(os.path.join(REPO, "src", "user", "system", "linux", "adbd", "src", "main.rs"), encoding="utf-8") as handle:
        ports |= {int(port) for port in re.findall(r"const DEFAULT_PORT: u16 = ([0-9]+);", handle.read())}
    return ports


# Each a change to the policy and the words its refusal on the sample must hold (T1, 11725 P2):
# every refusal of the policy, shown to refuse.
POLICY_PLANTS = [
    ("unit promise", ("budget", "unit-promise", "8KiB"), "past the policy's 8192"),
    ("unit limit", ("budget", "unit-limit", "512KiB"), "a limit of 1048576 bytes past"),
    ("app promise", ("budget", "app-promise", "16KiB"), "bytes promised past"),
    ("all promise", ("budget", "all-promise", "16KiB"), "services promised"),
    ("log rate", ("log", "rate", "512"), "a debug-log rate of 1024 past"),
    ("log rates", ("log", "all", "512"), "debug-log rates come to 1024 past"),
    ("units", ("counts", "units", "1"), "2 units past"),
    ("links", ("counts", "links", "1"), "3 links past"),
    ("services", ("counts", "services", "0"), "1 services past"),
    ("restarts", ("restart", "most", "1"), "2 restarts past"),
    ("a port outside", ("ports", "allowed", ["1-66", "69-442", "444-545", "548-32767", "61000-65535"]), "443-443 outside the policy's ports"),
    ("a Linux side's port", ("ports", "linux-serves", ["443"]), "the platform's Linux side serves"),
    ("past the format", ("budget", "unit-promise", "2GiB"), "past the format's"),
    ("a format's port", ("ports", "allowed", ["1-80"]), "meets a port the format refuses"),
    ("an unknown key", ("ports", "wide", "1"), "no key of the policy"),
]


def policy_plants(root: str) -> int:
    """The repository's policy accepts the generator's samples; each of POLICY_PLANTS, the
    claim, and a TPM slot outside are refused; and the policy holds every port the Linux
    side serves."""
    with open(POLICY, "rb") as handle:
        base = tomllib.load(handle)
    failed = 0
    missing = served_by_linux_side() - {
        port for first, last in span_list(base["ports"]["linux-serves"], "", []) for port in range(first, last + 1)
    }
    if missing:
        print(f"check-partitions: self-test: the policy's linux-serves lacks {sorted(missing)}, which the image build's sources serve")
        failed += 1

    def judged(name: str, raw: dict, claim: bool) -> list[str]:
        problems: list[str] = []
        path = f"{root}/policy-{name}.toml"
        with open(path, "w", encoding="utf-8") as handle:
            for table, keys in raw.items():
                handle.write(f"[{table}]\n")
                for key, value in keys.items():
                    handle.write(f"{key} = {json_value(value)}\n")
        policy = read_policy(path, problems)
        if problems:
            return problems
        with open(f"{root}/{name}", "rb") as handle:
            read: dict = {}
            judge(handle.read(), root, None, read)
        return policed(read, policy, claim)

    for sample in ("services", "tpm", "log", "machine"):
        problems = judged(sample, base, False)
        if problems:
            print(f"check-partitions: self-test: the policy refuses the {sample} sample: {problems}")
            failed += 1
    cases = [(what, change, words, "services") for what, change, words in POLICY_PLANTS]
    cases.append(("a TPM slot outside", ("tpm", "slots", ["0-2"]), "TPM slot 3 outside", "tpm"))
    cases.append(("a reader where none may be", ("kernel-log", "readers", "0"), "1 readers of the kernel log", "log"))
    for what, (table, key, value), words, sample in cases:
        raw = {name: dict(keys) for name, keys in base.items()}
        raw[table][key] = value
        problems = judged(sample, raw, False)
        if not any(words in problem for problem in problems):
            print(f"check-partitions: self-test: {what} was not refused as {words!r}: {problems}")
            failed += 1
    if not any("carries a claim" in problem for problem in judged("services", base, True)):
        print("check-partitions: self-test: a claim image's service rows were not refused")
        failed += 1
    with open(f"{root}/services", "rb") as handle:
        read: dict = {}
        judge(handle.read(), root, None, read)
    problems = policed(read, read_policy(POLICY, []), True, True)
    if not any("from a test's service file" in problem for problem in problems):
        print("check-partitions: self-test: a test's service file's rows under a claim were not refused")
        failed += 1
    return failed


def json_value(value) -> str:
    if isinstance(value, list):
        return "[" + ", ".join(f'"{item}"' for item in value) + "]"
    return f'"{value}"'


def planted(sample: str, plants: list, root: str, name: str) -> int:
    """Generate `sample`, want it accepted, and each of `plants` refused; answers failures."""
    here = os.path.dirname(os.path.abspath(__file__))
    generator = os.path.join(here, "..", "gen", "gen-partitions.py")
    with open(f"{root}/{name}.toml", "w", encoding="utf-8") as handle:
        handle.write(sample)
    subprocess.run([sys.executable, generator, f"{root}/{name}.toml", root, f"{root}/{name}"], check=True)
    with open(f"{root}/{name}", "rb") as handle:
        good = handle.read()
    problems = judge(good, root, None)
    if problems:
        print(f"check-partitions: self-test: the generator's {name} sample is refused: {problems}")
        return 1
    failed = 0
    for what, change, words in plants:
        data = bytearray(good)
        change(data)
        problems = judge(bytes(data), root, None)
        if not any(words in problem for problem in problems):
            print(f"check-partitions: self-test: {what} was not refused as {words!r}: {problems}")
            failed += 1
    return failed


def self_test() -> int:
    with tempfile.TemporaryDirectory(prefix="check-partitions-") as root:
        for path, content in (("sbin/btrfsd", b"server"), ("sbin/front", b"front"), ("sbin/vault", b"vault"), ("lib/work", b"work"), ("share/table", b"table"), ("etc/chain.pem", b"chain"), ("sbin/tpmd", b"tpmd"), ("sbin/linuxd", b"linuxd")):
            os.makedirs(os.path.dirname(f"{root}/{path}"), exist_ok=True)
            with open(f"{root}/{path}", "wb") as handle:
                handle.write(content)
        failed = planted(SAMPLE, PLANTS, root, "services") + planted(TPM_SAMPLE, TPM_PLANTS, root, "tpm")
        failed += planted(LOG_SAMPLE, LOG_PLANTS, root, "log")
        failed += planted(MACHINE_SAMPLE, MACHINE_PLANTS, root, "machine")
        failed += planted(NET_SAMPLE, NET_PLANTS, root, "nets")
        failed += policy_plants(root)
        failed += rendering_plants(root)
        if failed:
            return 1
        count = len(PLANTS) + len(TPM_PLANTS) + len(LOG_PLANTS) + len(MACHINE_PLANTS) + len(NET_PLANTS)
        policed_count = len(POLICY_PLANTS) + 4
        print(
            f"check-partitions: self-test passed: the generator's samples are accepted and {count} plants are refused; "
            f"the policy accepts them, holds the Linux side's ports, and {policed_count} policy plants are refused; "
            "a refused description is not rendered, and a rendering is of the bytes judged"
        )
    return 0


def judged_and_rendered(
    data: bytes, root: str, memory_pages: int | None, policy_path: str | None, claim: bool,
    render_path: str | None, digests: bool, from_test: bool = False,
) -> list[str]:
    """Every refusal of `data`, with the policy and the claim; and only when there is none, its
    rendering written to `render_path` (TOR-5.2: a refused description is never rendered)."""
    read: dict = {}
    problems = judge(data, root, memory_pages, read)
    if policy_path:
        policy = read_policy(policy_path, problems)
        if policy:
            problems += policed(read, policy, claim, from_test)
    elif claim and any(row["role"] == ROLE_SERVICE for row in read.get("rows", [])):
        problems.append("an image that carries a claim has service rows and no grants file")
    if render_path and not problems:
        with open(render_path, "w", encoding="utf-8") as handle:
            handle.write(render(read, digests))
    return problems


def rendering_plants(root: str) -> int:
    """TOR-5.2's control in the self-test (11737 U1): the generator's sample rendered once
    accepted, and of its own bytes (a changed limit and port render changed); neither a refused
    description (a digest planted wrong) nor one past the policy (under a claim) rendered at
    all."""
    with open(f"{root}/services", "rb") as handle:
        good = handle.read()
    failed = 0
    out = f"{root}/rendered.txt"
    if judged_and_rendered(good, root, None, POLICY, False, out, True) or not os.path.isfile(out):
        print("check-partitions: self-test: the accepted sample was not rendered")
        failed += 1
    with open(out, encoding="utf-8") as handle:
        first = handle.read()
    # The rendering is of the bytes judged (11737 U1): the same description with the second
    # unit's limit and the first unit's port changed, both still accepted, renders those values
    # and not the sample's.
    other = bytearray(good)
    put(other, ROW1 + PARTITION + SERVICE_AT + 32, struct.pack("<Q", 2 << 20))
    put(other, LINKS + LINK + 44, struct.pack("<H", 8443))
    if judged_and_rendered(bytes(other), root, None, POLICY, False, out, True):
        print("check-partitions: self-test: the changed sample was refused")
        failed += 1
    with open(out, encoding="utf-8") as handle:
        second = handle.read()
    wanted = (
        "unit vault: image sbin/vault" in second
        and "limit 2097152 bytes" in second
        and "net net: tcp 8443, 61000-61099" in second
        and "net net: tcp 443, 61000-61099" in first
        and "limit 2097152 bytes" not in first
    )
    with open(f"{root}/machine", "rb") as handle:
        machine = handle.read()
    left = bytearray(machine)
    put(left, HEADER + 128, bytes(8))
    for data, words in ((machine, "(measured by nobody), 65536 frames"), (bytes(left), "(measured by nobody), all the frames that are left")):
        problems = judged_and_rendered(data, root, None, POLICY, True, out, True)
        with open(out, encoding="utf-8") as handle:
            wanted = wanted and not problems and f"role machine, image sbin/linuxd {words}" in handle.read()
    if not wanted:
        print("check-partitions: self-test: the rendering is not of the bytes judged")
        failed += 1
    bad = bytearray(good)
    bad[PART1 + HANDED_AT + 64] ^= 1
    for what, data, claim in (("a refused description", bytes(bad), False), ("a claim image's rows", good, True)):
        if os.path.exists(out):
            os.remove(out)
        problems = judged_and_rendered(data, root, None, POLICY, claim, out, True)
        if not problems or os.path.exists(out):
            print(f"check-partitions: self-test: {what} was rendered (problems {problems})")
            failed += 1
    return failed


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    parser = argparse.ArgumentParser()
    parser.add_argument("file")
    parser.add_argument("root")
    parser.add_argument("--memory-pages", type=int)
    parser.add_argument("--policy")
    parser.add_argument("--claim", action="store_true")
    parser.add_argument("--render")
    parser.add_argument("--no-digests", action="store_true")
    parser.add_argument("--from-test", action="store_true")
    args = parser.parse_args()
    with open(args.file, "rb") as handle:
        data = handle.read()
    problems = judged_and_rendered(
        data, args.root, args.memory_pages, args.policy, args.claim, args.render, not args.no_digests,
        args.from_test,
    )
    for problem in problems:
        print(f"check-partitions: {problem}")
    if problems:
        return 1
    print("check-partitions: the description is what its images say" + (", within the policy" if args.policy else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main())
