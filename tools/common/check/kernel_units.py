"""The dep-info rustc wrote for the ring-0 crates of the kernel build that is judged.

`check-kernel-shape.py` and `check-kernel-alloc-audit.py --built` read rustc's
own list of the files it read for ring 0. One target directory holds a unit
for every configuration built in it: personality, linux_abi and board_glue
are on rustc's command line (xtask's MANIFEST_FLAGS), so each configuration's
kernel crates get a hash and a dep-info of their own, and a build cargo finds
fresh rewrites nothing. The newest file is then whichever configuration was
compiled last, not the one judged: on 2026-11-26 a user kernel that was not
rebuilt was judged by a `present` kernel's list (docs/backlog/flakes.md,
n27a-m-kshape). So the unit is the one cargo names for that build, in its
`--message-format=json` output (`cargo xtask test-kernel-shape` writes it
beside the kernel and gives it as `--units`); with none named, a lone file is
read and a choice between several is refused.

`check-kernel-shape.py --self-test` builds the case, two configurations in
one directory, and holds every refusal.
"""
import filecmp
import glob
import json
import os
import re

import kernel_roots

# Each ring-0 crate and its root file.
ROOTS = {
    "ferrix_kernel_core": "kernel_core.rs",
    "ferrix_kernel_item": "kernel_item.rs",
    "ferrix_kernel": "main.rs",
}

# Linked services and their interfaces are ring-0 units too. Keep their full
# root paths because these packages all use the file name lib.rs.
for package, entry in json.loads(kernel_roots.MANIFEST.read_text(encoding="utf-8"))["kernel_crates"].items():
    if not package.startswith("//") and entry["root"].startswith(("src/kernel/services/", "src/kernel/interfaces/")):
        ROOTS[package.replace("-", "_")] = entry["root"]

UNIT_FILE = re.compile(r"^(?:lib)?(?P<crate>[A-Za-z0-9_]+)-(?P<hash>[0-9a-f]{8,})(?:\.[A-Za-z0-9]+)?$")


def named_units(messages: str, roots: dict[str, str] = ROOTS) -> dict[str, list[str]]:
    """The files cargo's own messages name for each ring-0 crate's unit.

    `messages` is the standard output of the judged build's cargo call under
    `--message-format=json`: one `compiler-artifact` line a unit, the fresh ones
    included. A unit is one of the requested roots when its crate and its root file are that
    entry's, so a host build of the same name is not taken for it."""
    units: dict[str, list[str]] = {}
    for line in messages.splitlines():
        if not line.startswith("{"):
            continue
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if message.get("reason") != "compiler-artifact":
            continue
        target = message.get("target") or {}
        crate = str(target.get("name", "")).replace("-", "_")
        source = str(target.get("src_path", "")).replace("\\", "/")
        if crate in roots and source.endswith("/" + roots[crate]):
            if crate in units:
                raise SystemExit(
                    f"kernel-units: cargo named two units of {crate} in one build: refused, not guessed"
                )
            units[crate] = [str(name) for name in message.get("filenames", [])]
    return units


def same_file(one: str, other: str) -> bool:
    """Whether cargo's link `other` is `one`: the same file, or where a link could
    not be made and cargo copied, the same bytes."""
    if not os.path.isfile(one) or not os.path.isfile(other):
        return False
    return os.path.samefile(one, other) or filecmp.cmp(one, other, shallow=False)


def unit_dep_info(directory: str, crate: str, files: list[str]) -> str:
    """The dep-info of the unit whose files cargo named, or a refusal.

    A library's file is `deps/lib<crate>-<hash>.rlib`, and names its hash. The
    kernel's own file is named where cargo links it, beside `deps/`, under no
    hash: the unit is the `deps/<crate>-<hash>` that is that same file."""
    deps = os.path.join(directory, "deps")
    hashes = set()
    for name in files:
        match = UNIT_FILE.match(os.path.basename(name))
        if match and match.group("crate") == crate and os.path.basename(os.path.dirname(name)) == "deps":
            hashes.add(match.group("hash"))
            continue
        for candidate in glob.glob(f"{deps}/{crate}-*"):
            match = UNIT_FILE.match(os.path.basename(candidate))
            if match and "." not in os.path.basename(candidate) and same_file(candidate, name):
                hashes.add(match.group("hash"))
    if len(hashes) != 1:
        raise SystemExit(
            f"kernel-units: cargo's files for {crate} ({', '.join(files) or 'none'}) name "
            f"{len(hashes)} units under {deps}: refused, not guessed"
        )
    path = os.path.join(deps, f"{crate}-{hashes.pop()}.d")
    if not os.path.exists(path):
        raise SystemExit(f"kernel-units: the judged build's unit of {crate} has no dep-info at {path}")
    return path


def dep_info(directory: str, crate: str, root: str, units: dict[str, list[str]] | None = None) -> str | None:
    """The dep-info rustc wrote for `crate` in the build that is judged: the unit's
    cargo names in `units` (named_units), or with `units` None the only one there
    is. `None` when there is none at all; every other doubt is refused."""
    if units is not None:
        if crate not in units:
            raise SystemExit(f"kernel-units: cargo's messages name no unit of {crate}: refused")
        path = unit_dep_info(directory, crate, units[crate])
        with open(path, encoding="utf-8", errors="replace") as handle:
            text = handle.read().replace("\\", "/")
        if f"/{root}:" not in text and f"\n{root}:" not in text and f"src/{root}" not in text:
            raise SystemExit(f"kernel-units: {path} does not list {root}: not {crate}'s dep-info")
        return path
    found = []
    for path in sorted(glob.glob(f"{directory}/deps/{crate}-*.d")):
        with open(path, encoding="utf-8", errors="replace") as handle:
            text = handle.read().replace("\\", "/")
        if f"/{root}:" in text or f"\n{root}:" in text or f"src/{root}" in text:
            found.append(path)
    if len(found) > 1:
        raise SystemExit(
            f"kernel-units: {len(found)} builds' dep-info for {crate} under {directory}/deps "
            f"({', '.join(os.path.basename(path) for path in found)}) and the build to judge is not named: "
            "refused, not guessed; give --units, cargo's messages for that build"
        )
    return found[0] if found else None
