#!/usr/bin/env python3
"""Where a kernel of `personality=user` allocates, against K16's audit
(`docs/microkernel/K16.md` §3, ledger 5942 K16.3, 6226 A.1-A.7).

K16 means no shared kernel heap and no shared frame pool after the seal, so every
place that draws on either has to say who pays. The audit is by file, in
`tools/common/data/kernel-alloc-audit.json`, each with a bucket, its worst site's, and
the count of its sites. This fails on a file of the kernel's source that allocates and
is not listed, on a listed one that no longer does, on a count that moved (a new site
in a listed file is unread until someone reads it), and on an unknown bucket.

A site is what `check-fallible-alloc.py` flags, marked or not, and what it does not:
the frame allocator's calls, `vmap`, and the wrappers of `fallible`.

It reads source, so it is a map and proves nothing: the count check K16.3 asks for
needs K12b. The architectures not yet read are named in UNREAD and reported on every
run, so they cannot pass as audited.

With `--built TARGET/ARCH/PROFILE` it also holds NOT_BUILT against what rustc read for
ring 0 (M.5's dep-info): a file read that this skips fails. `test-kernel-shape` runs that,
and names the build with `--units FILE`, cargo's messages for it (kernel_units.py): a
directory that holds more than one configuration's dep-info is refused without it.

Usage: check-kernel-alloc-audit.py [ROOT] [--built DIR [--units FILE]] | --self-test
"""
import glob
import importlib.util
import json
import os
import re
import sys
sys.path.insert(0, str(__import__("pathlib").Path(__file__).resolve().parent))
import kernel_roots  # noqa: E402  (docs/microkernel/CRATE-SPLIT.md S0)
import kernel_units  # noqa: E402  (the dep-info of the build that is judged)

SOURCE = "src/kernel/core"
AUDIT = "tools/common/data/kernel-alloc-audit.json"
BUCKETS = {"boot", "job", "pool", "frames", "none", "nojob"}
FRAMES = re.compile(
    r"allocate_frames(?:_below)?\(|allocate_frame_run\(|allocate_user_(?:frame|run)\("
    r"|allocate_program_frames\(|fallible::\w+|Buffer::zeroed|vmap::\w+\(|\.try_reserve\w*\("
)
# Not ring 0 under this shape: the load ring's, the lift's. `--built` checks this.
NOT_BUILT = re.compile(
    r"^(fs/|net/|interfaces/|lift/|lift_|kernel_load|tty|cgroup|init"
    r"|syscall/(?!native|program\.rs|uaccess\.rs|mod\.rs)"
    r"|console/screen\.rs|panic/screen\.rs|discovery/powerctl|discovery/firmware\.rs"
    r"|discovery/devmgr/hybrid\.rs$|user/space/linux_policy\.rs$|claim/held\.rs$"
    r"|arch/x86_64/powerctl)"
)
# The board glue's parts: no `personality=user` kernel depends on them (src/kernel/Cargo.toml's
# keyed table), so they are not built, and `--built` fails where cargo names one of their
# crates among the build's units. check-kernel-shape.py's LEFT_CRATES holds their symbols out
# of the image besides, by nm (R.4, ledger 7017, 10421 I2; 12882 R4).
GLUE = re.compile(r"^(platform/st/|platform/google/gs201/usb\.rs)")
# Each part, a file of it, and its crate; and each crate's root file, by which its unit is known.
GLUE_CRATES = {
    "platform/st/stm32mp1.rs": "ferrix_kernel_board_stm32mp1",
    "platform/google/gs201/usb.rs": "ferrix_kernel_board_gs201_usb",
}
GLUE_ROOTS = {
    "ferrix_kernel_board_stm32mp1": f"{kernel_roots.parts_place()}/board/stm32mp1/lib.rs",
    "ferrix_kernel_board_gs201_usb": f"{kernel_roots.parts_place()}/board/gs201-usb/lib.rs",
}
# Read for no claim yet (A.1): armv7a with a row. platform/ was read for R.4
# (ledger 10421): what it builds is in the audit, the board glue in GLUE,
# and a new file there is unread until the audit names it.
UNREAD = ("arch/armv7a/",)



def fallible_gate():
    here = os.path.dirname(os.path.abspath(__file__))
    spec = importlib.util.spec_from_file_location(
        "check_fallible_alloc", os.path.join(here, "check-fallible-alloc.py")
    )
    module = importlib.util.module_from_spec(spec)
    sys.modules["check_fallible_alloc"] = module
    spec.loader.exec_module(module)
    return module


def sites_in(text: str, gate) -> int:
    count = len(gate.scan_source(text))
    for line in text.split("\n"):
        if line.lstrip().startswith("//"):
            continue
        count += len(FRAMES.findall(line))
    return count


def is_check(path: str) -> bool:
    name = os.path.basename(path)
    return "check" in name or "/check/" in f"/{path}" or name == "tests.rs"


def problems(found: dict, listed: dict) -> list[str]:
    out = []
    for path in sorted(set(found) - set(listed)):
        out.append(f"{path}: {found[path]} sites, and K16's audit does not say who pays")
    for path in sorted(set(listed) - set(found)):
        out.append(f"{path}: in K16's audit, and allocates nothing or is gone")
    for path, entry in sorted(listed.items()):
        if entry.get("bucket") not in BUCKETS:
            out.append(f"{path}: no bucket K16 §3 has")
        if path in found and entry.get("sites") != found[path]:
            out.append(f"{path}: {found[path]} sites, the audit read {entry.get('sites')}: read it again")
    return out


def self_test(gate) -> int:
    failed = []
    if sites_in("let a = fallible::try_box(1);", gate) != 1 or sites_in("// fallible::try_box(1)", gate):
        failed.append("the frame pattern")
    if not sites_in("fn f() { let a = Box::new(1); }", gate):
        failed.append("Box::new")
    if not problems({"a.rs": 1}, {}):
        failed.append("an unlisted file")
    if not problems({}, {"a.rs": {"bucket": "job", "sites": 1}}):
        failed.append("a listed file with none")
    if not problems({"a.rs": 2}, {"a.rs": {"bucket": "job", "sites": 1}}):
        failed.append("a moved count")
    if not problems({"a.rs": 1}, {"a.rs": {"bucket": "made up", "sites": 1}}):
        failed.append("a bad bucket")
    # R.4 (ledger 10421 I3): a new file under platform/ is unread until the audit
    # names it, so it fails rather than passing as unread.
    if "platform/google/new.rs".startswith(UNREAD) or not problems({"platform/google/new.rs": 1}, {}):
        failed.append("a new platform/ file")
    # V2 (ledger 10522): every GLUE path is a part whose crate check-kernel-shape.py
    # holds out of the image by nm (LEFT_CRATES), so the two lists cannot part.
    shape = importlib.util.spec_from_file_location(
        "shape", os.path.join(os.path.dirname(os.path.abspath(__file__)), "check-kernel-shape.py")
    )
    held = importlib.util.module_from_spec(shape)
    shape.loader.exec_module(held)
    for path, crate in GLUE_CRATES.items():
        if not GLUE.match(path) or crate not in held.LEFT_CRATES:
            failed.append(f"{path}: GLUE with no crate in LEFT_CRATES")
        # From cargo's own words, so that a crate the units' reader leaves out would show here.
        said = json.dumps({"reason": "compiler-artifact", "filenames": [],
                           "target": {"name": crate, "src_path": "/t/" + GLUE_ROOTS.get(crate, "none")}})
        if glue_built(said) != [crate] or glue_built(said.replace(crate, "ferrix_kernel_core")):
            failed.append(f"{crate}: built for ring 0")
    if not GLUE_CRATES:
        failed.append("GLUE names no part")
    # I2: the board glue is not built, so not read; nothing else under platform/ is left out.
    if not GLUE.match("platform/st/stm32mp1.rs") or GLUE.match("platform/google/gs201/watchdog.rs"):
        failed.append("the board glue's class")
    for path in ("discovery/devmgr/hybrid.rs", "user/space/linux_policy.rs"):
        windows = "C:\\out\\kernel.d: src\\kernel\\core\\" + path.replace("/", "\\")
        if path not in source_files(windows) or not NOT_BUILT.match(path):
            failed.append(f"{path}: missed hybrid dependency")
    if NOT_BUILT.match("user/space/placed.rs") or NOT_BUILT.match("discovery/devmgr.rs"):
        failed.append("a micro allocation file excluded")
    for what in failed:
        print(f"check-kernel-alloc-audit: self-test: {what} did not fire")
    if failed:
        return 1
    print("check-kernel-alloc-audit: self-test: allocation and build dependency controls passed")
    return 0


def scan(root: str, gate) -> tuple[dict, list[str]]:
    found = {}
    unread = []
    # Every kernel source root (kernel_source_roots), SOURCE's files named
    # relative to it and a part's by its repo path, as check-item-boundary does.
    for source in kernel_roots.roots():
        base = os.path.join(root, source)
        for directory, _, names in os.walk(base):
            for name in names:
                if not name.endswith(".rs"):
                    continue
                full = os.path.join(directory, name)
                kernel_roots.note_walked("check-kernel-alloc-audit", [os.path.abspath(full)])
                # A part's file keeps its module path within its root, and the
                # classes below (NOT_BUILT, UNREAD) are module paths, so they are
                # matched on that; it is reported by its repo path (S2).
                module = os.path.relpath(full, base).replace(os.sep, "/")
                rel = module if source == SOURCE else f"{source}/{module}"
                if is_check(rel) or NOT_BUILT.match(module) or GLUE.match(module):
                    continue
                with open(full, encoding="utf-8", errors="replace") as handle:
                    count = sites_in(handle.read(), gate)
                if not count:
                    continue
                if module.startswith(UNREAD):
                    unread.append(rel)
                else:
                    found[rel] = count
    return found, sorted(unread)


def source_files(first: str) -> set[str]:
    """Read the prerequisites, allowing a Windows drive letter in the target."""
    paths = (os.path.normpath(token.replace("\\", "/")).replace(os.sep, "/")
             for token in first.split(": ", 1)[1].split())
    return {p.split("src/kernel/core/", 1)[1] for p in paths
            if p.endswith(".rs") and "src/kernel/core/" in p}


def built_files(directory: str, units: dict[str, list[str]] | None = None) -> set[str]:
    """What rustc read for ring 0 in the build judged: the units cargo names (`units`,
    kernel_units), or the only build the directory holds."""
    read = set()
    for crate, root in kernel_units.ROOTS.items():
        best = kernel_units.dep_info(directory, crate, root, units)
        if best is None:
            continue
        with open(best, encoding="utf-8", errors="replace") as handle:
            first = handle.readline()
        read.update(source_files(first))
    return read


def glue_built(messages: str) -> list[str]:
    """The board glue's crates among the units cargo's `messages` name for a ring-0 build."""
    return sorted(kernel_units.named_units(messages, GLUE_ROOTS))


def main() -> int:
    gate = fallible_gate()
    arguments = sys.argv[1:]
    if "--self-test" in arguments:
        return self_test(gate)
    built = None
    if "--built" in arguments:
        at = arguments.index("--built")
        built = arguments[at + 1]
        del arguments[at : at + 2]
    units, messages = None, ""
    if "--units" in arguments:
        at = arguments.index("--units")
        with open(arguments[at + 1], encoding="utf-8", errors="replace") as handle:
            messages = handle.read()
        units = kernel_units.named_units(messages)
        del arguments[at : at + 2]
    root = arguments[0] if arguments else "."
    with open(os.path.join(root, AUDIT), encoding="utf-8") as handle:
        listed = json.load(handle)["files"]
    found, unread = scan(root, gate)
    out = problems(found, listed)
    if built is not None:
        for path in sorted(built_files(built, units)):
            if NOT_BUILT.match(path) and not is_check(path):
                out.append(f"{path}: rustc read it for ring 0, and this calls it not built")
        for crate in glue_built(messages):
            out.append(f"{crate}: built for ring 0, and this calls the board glue not built")
    for line in out:
        print(line)
    if out:
        print(f"check-kernel-alloc-audit: {len(out)} problem(s)")
        print(
            "check-kernel-alloc-audit: read the new sites, edit the row by hand in this commit and say so in "
            'its message ("audit: <file> n to m, <bucket>"): docs/BACKLOG.md, What a landing runs; ledger 6803 BL.10'
        )
        return 1
    print(
        f"check-kernel-alloc-audit: {len(listed)} files with who pays; "
        f"NOT read, no claim for them: {len(unread)} files of {', '.join(UNREAD)}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
