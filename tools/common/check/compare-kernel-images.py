#!/usr/bin/env python3
"""Compare two kernel images: are the bytes a loader takes the same (finding F-141)?

The kernel's file digest follows the directory it was built in: the debug
information names that directory, and the linker lays the merged string
section out differently with it. So two builds of one commit in two
directories are two files, and a digest of the file cannot say whether they
are one kernel. This reads both ELF files and says where they differ:

  the loaded bytes   the `p_filesz` bytes at `p_offset` of every `PT_LOAD`
                     program header, in program-header order: what a loader
                     copies into memory. Their sha256 is coverage-report.py's
                     `loaded_digest`, the one definition, which the stamp of a
                     coverage file and of a built-checks record carries as
                     `kernel_loaded_sha256`;
  the load fields    the ELF header's entry point, and every field of every
                     program header (type, flags, offset, addresses, file
                     and memory size, alignment): where a loader puts the
                     bytes, how much memory each segment gets and where it
                     starts. The digest holds none of them (ledger 11206:
                     an entry point moved, a segment's address and memory
                     size changed, a boundary between two segments moved by
                     a byte all keep it);
  each section       same, different in so many bytes, or different in size,
                     and whether its bytes lie in a loaded segment;
  the rest           the file's bytes in no section (the headers, padding).

It fails (exit 1) when the loaded bytes or a load field differ, and passes
when they are the same, naming every section that differs outside them. Exit
2 for a file it cannot read as a little-endian ELF image.

What it does not say. Equal loaded bytes and load fields are equal bytes at
equal addresses at load, given one loader that reads the program headers and
nothing else of the file; whether Ferrix's loader or QEMU's reads more (a
section, a symbol) nobody has read for this script. "The rest" is reported
as one line and so many bytes: which header or which padding differs there
it does not say. It builds nothing: which two builds it
is given, and whether they are of one commit, is the caller's to say.
`cargo xtask test-build-directories` is the caller that builds: one commit's
kernel in this checkout and in a second checkout of the commit, each into a
target directory of its own, and this script on the two. Which kernels that
row has been run for is finding F-141's to list, not this text's.

    python3 tools/common/check/compare-kernel-images.py <kernel> <kernel>
    python3 tools/common/check/compare-kernel-images.py --self-test
"""

from __future__ import annotations

import hashlib
import importlib.util
import struct
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
PT_LOAD = 1
SHT_NULL, SHT_NOBITS = 0, 8


class NotAnImage(Exception):
    """Why a file cannot be read as an ELF image."""


def _coverage_report():
    path = HERE.parent / "gen" / "coverage-report.py"
    spec = importlib.util.spec_from_file_location("coverage_report", path)
    module = importlib.util.module_from_spec(spec)
    sys.modules["coverage_report"] = module
    spec.loader.exec_module(module)
    return module


def layout(data: bytes, name: str) -> tuple[list[tuple[int, int]], list[tuple[str, int, int]]]:
    """The file ranges of the image's `PT_LOAD` segments, in program-header
    order, and its sections as (name, offset, size), those with no bytes in
    the file (`NOBITS`, the null section) left out."""
    if data[:4] != b"\x7fELF" or len(data) < 0x34 or data[4] not in (1, 2) or data[5] != 1:
        raise NotAnImage(f"{name} is no little-endian ELF file")
    try:
        if data[4] == 2:
            phoff, shoff = struct.unpack_from("<QQ", data, 0x20)
            phentsize, phnum, shentsize, shnum, shstrndx = struct.unpack_from("<HHHHH", data, 0x36)
            program, picks = "<IIQQQQ", (0, 2, 5)
            section, places = "<IIQQQQ", (0, 1, 4, 5)
        else:
            phoff, shoff = struct.unpack_from("<II", data, 0x1C)
            phentsize, phnum, shentsize, shnum, shstrndx = struct.unpack_from("<HHHHH", data, 0x2A)
            program, picks = "<IIIII", (0, 1, 4)
            section, places = "<IIIIII", (0, 1, 4, 5)
        segments = []
        for index in range(phnum):
            entry = struct.unpack_from(program, data, phoff + index * phentsize)
            kind, offset, size = (entry[pick] for pick in picks)
            if kind == PT_LOAD:
                if offset + size > len(data):
                    raise NotAnImage(f"{name}: loadable segment {index} runs past the end of the file")
                segments.append((offset, size))
        headers = []
        for index in range(shnum):
            entry = struct.unpack_from(section, data, shoff + index * shentsize)
            headers.append(tuple(entry[place] for place in places))
    except struct.error:
        raise NotAnImage(f"{name}: a header lies outside the file") from None
    if not segments:
        raise NotAnImage(f"{name} has no loadable segment")
    names = b""
    if headers and shstrndx < len(headers):
        _, _, offset, size = headers[shstrndx]
        names = data[offset : offset + size]
    sections = []
    for at, kind, offset, size in headers:
        if kind in (SHT_NULL, SHT_NOBITS):
            continue
        if offset + size > len(data):
            raise NotAnImage(f"{name}: a section runs past the end of the file")
        end = names.find(b"\0", at)
        sections.append((names[at : end if end >= 0 else len(names)].decode("ascii", "replace"), offset, size))
    return segments, sections


def load_fields(data: bytes, name: str) -> tuple[int, list[list[tuple[str, int]]]]:
    """The entry point of the ELF header, and every program header as its
    fields by name, in the table's order: what tells a loader where the
    segments' bytes go, how much memory each gets and where to start. Every
    program header, of whatever type, since a loader may read any of them."""
    if data[:4] != b"\x7fELF" or len(data) < 0x34 or data[4] not in (1, 2) or data[5] != 1:
        raise NotAnImage(f"{name} is no little-endian ELF file")
    try:
        if data[4] == 2:
            entry, phoff = struct.unpack_from("<QQ", data, 0x18)
            phentsize, phnum = struct.unpack_from("<HH", data, 0x36)
            layout_of, names = "<IIQQQQQQ", ("p_type", "p_flags", "p_offset", "p_vaddr", "p_paddr", "p_filesz", "p_memsz", "p_align")
        else:
            entry, phoff = struct.unpack_from("<II", data, 0x18)
            phentsize, phnum = struct.unpack_from("<HH", data, 0x2A)
            layout_of, names = "<IIIIIIII", ("p_type", "p_offset", "p_vaddr", "p_paddr", "p_filesz", "p_memsz", "p_flags", "p_align")
        headers = [
            list(zip(names, struct.unpack_from(layout_of, data, phoff + index * phentsize)))
            for index in range(phnum)
        ]
    except struct.error:
        raise NotAnImage(f"{name}: a header lies outside the file") from None
    return entry, headers


def load_differences(first: bytes, second: bytes, names: tuple[str, str]) -> tuple[list[str], list[str]]:
    """The lines to print of the two images' entry points and program
    headers, and what differs between them, each difference by name."""
    (entry_a, headers_a), (entry_b, headers_b) = load_fields(first, names[0]), load_fields(second, names[1])
    lines, differ = [], []
    if entry_a == entry_b:
        lines.append(f"  the entry point: same ({entry_a:#x})")
    else:
        lines.append(f"  the entry point: DIFFERENT ({entry_a:#x} and {entry_b:#x})")
        differ.append("the entry point")
    if len(headers_a) != len(headers_b):
        lines.append(f"  the program headers: DIFFERENT in number ({len(headers_a)} and {len(headers_b)})")
        differ.append("the number of program headers")
    for index, (one, other) in enumerate(zip(headers_a, headers_b)):
        for (field, a), (_, b) in zip(one, other):
            if a != b:
                lines.append(f"  program header {index}: {field} DIFFERENT ({a:#x} and {b:#x})")
                differ.append(f"program header {index}'s {field}")
    if len(headers_a) == len(headers_b) and not any(line.startswith("  program header") for line in lines):
        lines.append(f"  the program headers: {len(headers_a)}, every field of each the same")
    return lines, differ


def outside(data: bytes, ranges) -> bytes:
    """The bytes of the file that lie in none of `ranges`."""
    covered = bytearray(len(data))
    for offset, size in ranges:
        covered[offset : offset + size] = b"\1" * size
    return bytes(byte for byte, taken in zip(data, covered) if not taken)


def differing(one: bytes, other: bytes) -> str:
    if one == other:
        return "same"
    if len(one) != len(other):
        return f"DIFFERENT, and in size ({len(one)} and {len(other)} bytes)"
    return f"DIFFERENT in {sum(1 for a, b in zip(one, other) if a != b)} of {len(one)} bytes"


def compare(first: bytes, second: bytes, names: tuple[str, str], loaded_digest) -> tuple[list[str], bool]:
    """What to print of the two images, and whether they load alike: the
    same loaded bytes, the same entry point, and every field of every
    program header the same. `loaded_digest(data, name)` is
    coverage-report.py's."""
    lines = []
    laid = [layout(data, name) for data, name in zip((first, second), names)]
    digests = [loaded_digest(data, name) for data, name in zip((first, second), names)]
    for data, name, digest, (segments, _) in zip((first, second), names, digests, laid):
        lines.append(
            f"{name}: file sha256 {hashlib.sha256(data).hexdigest()}, {len(data)} bytes; loaded bytes "
            f"sha256 {digest}, {sum(size for _, size in segments)} bytes in {len(segments)} segment(s)"
        )
    same_loaded = digests[0] == digests[1]
    load_lines, load_differ = load_differences(first, second, names)
    lines += load_lines

    def in_segment(offset: int, size: int, segments) -> bool:
        return size > 0 and any(start <= offset and offset + size <= start + length for start, length in segments)

    by_name = [{}, {}]
    for index, (_, sections) in enumerate(laid):
        for name, offset, size in sections:
            # Two sections of one name: keep them apart by their order.
            key, count = name, 1
            while key in by_name[index]:
                count += 1
                key = f"{name} (the {count}. of that name)"
            by_name[index][key] = (offset, size)
    differ_loaded, differ_other = [], []
    for name in list(by_name[0]) + [name for name in by_name[1] if name not in by_name[0]]:
        if name not in by_name[0] or name not in by_name[1]:
            lines.append(f"  {name or '(no name)':24} in {names[0] if name in by_name[0] else names[1]} alone")
            differ_other.append(name)
            continue
        (a_at, a_size), (b_at, b_size) = by_name[0][name], by_name[1][name]
        verdict = differing(first[a_at : a_at + a_size], second[b_at : b_at + b_size])
        loaded = in_segment(a_at, a_size, laid[0][0]) or in_segment(b_at, b_size, laid[1][0])
        lines.append(f"  {name or '(no name)':24} {'loaded' if loaded else 'not loaded':10} {verdict}")
        if verdict != "same":
            (differ_loaded if loaded else differ_other).append(name)
    rest = [
        outside(data, segments + [(offset, size) for _, offset, size in sections])
        for data, (segments, sections) in zip((first, second), laid)
    ]
    verdict = differing(rest[0], rest[1])
    lines.append(f"  {'(in no section or segment)':24} {'':10} {verdict}")
    if verdict != "same":
        differ_other.append("the bytes in no section or segment (headers, padding)")
    if not same_loaded:
        where = ", ".join(differ_loaded) if differ_loaded else "no section, so in a segment's bytes outside every section"
        also = f"; and the load fields DIFFER: {', '.join(load_differ)}" if load_differ else ""
        lines.append(f"the loaded bytes DIFFER: in {where}{also}")
    elif load_differ:
        lines.append(
            f"the load fields DIFFER: {', '.join(load_differ)}; the loaded bytes are the same, and a loader "
            "does not put them in the same place, give them the same memory or start at the same address"
        )
    elif first == second:
        lines.append("the two files are the same bytes")
    else:
        lines.append(
            "the loaded bytes, the entry point and every program header are the same; the files differ "
            "outside them, in "
            + (", ".join(differ_other) if differ_other else "the order or place of their parts alone")
        )
    return lines, same_loaded and not load_differ


def crafted(bits: int, text: bytes, data: bytes, strings: bytes, extra: bytes = b"") -> bytes:
    """A little-endian ELF image of `bits`: `.text` and `.data` each in a
    `PT_LOAD` of its own, `.debug_str` in none, a `.bss` with no bytes in the
    file, and `extra` after the section headers."""
    wide = bits == 64
    ehsize, phentsize, shentsize = (64, 56, 64) if wide else (52, 32, 40)
    table = b"\0.text\0.data\0.debug_str\0.bss\0.shstrtab\0"
    at = ehsize + 2 * phentsize
    bodies = [(".text", 1, 6, text), (".data", 1, 3, data), (".debug_str", 1, 0x30, strings), (".shstrtab", 3, 0, table)]
    placed, offset = {}, at
    for name, _, _, body in bodies:
        placed[name] = offset
        offset += len(body)
    shoff = offset
    programs = b""
    for name, body in ((".text", text), (".data", data)):
        if wide:
            programs += struct.pack("<IIQQQQQQ", PT_LOAD, 5, placed[name], 0x1000, 0x1000, len(body), len(body), 0x1000)
        else:
            programs += struct.pack("<IIIIIIII", PT_LOAD, placed[name], 0x1000, 0x1000, len(body), len(body), 5, 0x1000)

    def header(name: str, kind: int, flags: int, where: int, size: int) -> bytes:
        named = table.index(b"\0" + name.encode() + b"\0") + 1 if name else 0
        if wide:
            return struct.pack("<IIQQQQIIQQ", named, kind, flags, 0, where, size, 0, 0, 1, 0)
        return struct.pack("<IIIIIIIIII", named, kind, flags, 0, where, size, 0, 0, 1, 0)

    sections = header("", SHT_NULL, 0, 0, 0)
    for name, kind, flags, body in bodies[:3]:
        sections += header(name, kind, flags, placed[name], len(body))
    sections += header(".bss", SHT_NOBITS, 3, placed[".shstrtab"], 4096)
    sections += header(".shstrtab", 3, 0, placed[".shstrtab"], len(table))
    ident = b"\x7fELF" + bytes([2 if wide else 1, 1, 1]) + bytes(9)
    if wide:
        head = ident + struct.pack("<HHIQQQIHHHHHH", 2, 183, 1, 0x1000, ehsize, shoff, 0, ehsize, phentsize, 2, shentsize, 6, 5)
    else:
        head = ident + struct.pack("<HHIIIIIHHHHHH", 2, 40, 1, 0x1000, ehsize, shoff, 0, ehsize, phentsize, 2, shentsize, 6, 5)
    return head + programs + b"".join(body for _, _, _, body in bodies) + sections + extra


def patched(image: bytes, at: int, wide: bool, value: int) -> bytes:
    """`image` with the address-sized field at `at` set to `value`."""
    return image[:at] + struct.pack("<Q" if wide else "<I", value) + image[at + (8 if wide else 4) :]


def self_test(loaded_digest) -> int:
    text, data = b"the kernel's instructions", b"its data\0\1\2\3"
    here, there = b"/build/slot-2\0core\0alloc\0", b"alloc\0/build/slot-3\0core\0"
    failed = []
    cases = 0
    for bits in (64, 32):
        base = crafted(bits, text, data, here)
        plants = [
            ("the same file twice", base, True, "the two files are the same bytes"),
            (
                "the build directory's string, and the strings in another order",
                crafted(bits, text, data, there),
                True,
                "the loaded bytes, the entry point and every program header are the same; the files differ outside them, in .debug_str",
            ),
            (
                "a longer string section",
                crafted(bits, text, data, here + b"/a/longer/build/directory\0"),
                True,
                "the files differ outside them, in .debug_str",
            ),
            (
                "bytes after the section headers",
                crafted(bits, text, data, here, extra=b"trailer"),
                True,
                "the bytes in no section or segment",
            ),
            ("one instruction byte changed", crafted(bits, text[:-1] + b"S", data, here), False, "the loaded bytes DIFFER: in .text"),
            ("one data byte changed", crafted(bits, text, data[:-1] + b"\4", here), False, "the loaded bytes DIFFER: in .data"),
            (
                "an instruction byte and the strings changed",
                crafted(bits, b"T" + text[1:], data, there),
                False,
                "the loaded bytes DIFFER: in .text",
            ),
            ("a longer text", crafted(bits, text + b"!", data, here), False, "the loaded bytes DIFFER: in .text"),
        ]
        # The load fields, which the loaded bytes' digest does not hold: each
        # of these keeps every loaded byte and the digest (ledger 11206, C1).
        wide = bits == 64
        ehsize, phentsize = (64, 56) if wide else (52, 32)
        vaddr, filesz, memsz, offset = (16, 32, 40, 8) if wide else (8, 16, 20, 4)
        second = ehsize + phentsize
        moved = patched(patched(base, ehsize + filesz, wide, len(text) + 1), second + offset, wide, ehsize + 2 * phentsize + len(text) + 1)
        moved = patched(moved, second + filesz, wide, len(data) - 1)
        plants += [
            ("the entry point moved", patched(base, 0x18, wide, 0x2000), False, "the load fields DIFFER: the entry point;"),
            (
                "a segment's load address and memory size changed",
                patched(patched(base, second + vaddr, wide, 0x5000), second + memsz, wide, 0x9000),
                False,
                "the load fields DIFFER: program header 1's p_vaddr, program header 1's p_memsz;",
            ),
            (
                "the boundary between the two segments moved by one byte",
                moved,
                False,
                "the load fields DIFFER: program header 0's p_filesz, program header 1's p_offset, program header 1's p_filesz;",
            ),
            (
                "an instruction byte changed and the entry point moved",
                patched(crafted(bits, text[:-1] + b"S", data, here), 0x18, wide, 0x2000),
                False,
                "the loaded bytes DIFFER: in .text; and the load fields DIFFER: the entry point",
            ),
        ]
        for name, other, _, _ in plants[-4:-1]:
            if loaded_digest(other, name) != loaded_digest(base, name):
                failed.append(f"ELF{bits}, {name}: the plant changed the loaded bytes, so it shows nothing of the load fields")
        for name, other, same, expected in plants:
            cases += 1
            lines, equal = compare(base, other, ("first", "second"), loaded_digest)
            if equal is not same or expected not in lines[-1]:
                failed.append(f"ELF{bits}, {name}: said {'same' if equal else 'different'}: {lines[-1]}")
        lines, _ = compare(base, crafted(bits, text, data, there), ("first", "second"), loaded_digest)
        if not any(".bss" not in line and ".debug_str" in line and "not loaded" in line and "DIFFERENT" in line for line in lines):
            failed.append(f"ELF{bits}: the string section's line is not as documented: {lines}")
        if any(".bss" in line for line in lines):
            failed.append(f"ELF{bits}: a section with no bytes in the file was compared")
        wanted = hashlib.sha256(text + data).hexdigest()
        if wanted not in lines[0] or wanted not in lines[1]:
            failed.append(f"ELF{bits}: the loaded bytes' digest is not that of the two segments in order: {lines[:2]}")
    for name, image in (
        ("a text file", b"only text, long enough to be taken for a header if nothing looked at it closely"),
        ("a file cut short", crafted(64, text, data, here)[:100]),
        ("a big-endian image", crafted(64, text, data, here)[:5] + b"\2" + crafted(64, text, data, here)[6:]),
    ):
        cases += 1
        try:
            layout(image, name)
        except NotAnImage:
            continue
        failed.append(f"{name} was read as an image")
    for failure in failed:
        print(f"compare-kernel-images: self-test: {failure}")
    if failed:
        return 1
    print(
        f"compare-kernel-images: self-test: {cases} crafted pairs and files judged as written, on ELF64 and "
        "ELF32: equal loaded bytes and load fields passed with the differing sections named; differing loaded "
        "bytes FIRED, and so did an entry point, a segment's address and memory size and a segment boundary "
        "moved with every loaded byte kept"
    )
    return 0


def main() -> int:
    arguments = sys.argv[1:]
    cov = _coverage_report()
    if arguments == ["--self-test"]:
        return self_test(cov.loaded_digest)
    if len(arguments) != 2 or any(argument.startswith("-") for argument in arguments):
        print(__doc__)
        return 2
    try:
        first, second = (Path(argument).read_bytes() for argument in arguments)
        lines, same = compare(first, second, (arguments[0], arguments[1]), cov.loaded_digest)
    except (NotAnImage, cov.NotStamped, OSError) as why:
        print(f"compare-kernel-images: {why}")
        return 2
    for line in lines:
        print(f"compare-kernel-images: {line}")
    return 0 if same else 1


if __name__ == "__main__":
    sys.exit(main())
