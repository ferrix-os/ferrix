#!/usr/bin/env python3
"""Prototype: the RV64 loader's ELF64 static PIE to a PE32+ UEFI application.

The same contract as tools/common/xtask/src/pe.rs's ELF32 path: three adjacent
page-aligned PT_LOADs from 0x1000, a PT_DYNAMIC naming RELA, R_RISCV_RELATIVE
only. Image base 0, so an RVA is a link-time address; each relocation's
addend is written into the image and becomes a DIR64 base relocation."""
import struct, sys

PAGE = 0x1000
data = open(sys.argv[1], 'rb').read()
assert data[:4] == b'\x7fELF' and data[4] == 2 and data[5] == 1, "ELF64 little-endian"
(e_type, e_machine, _, e_entry, e_phoff, e_shoff, _, _, e_phentsize, e_phnum) = struct.unpack_from('<HHIQQQIHHH', data, 16)
assert e_machine == 243 and e_type == 3, "RISC-V PIE"

loads, dynamic = [], None
for i in range(e_phnum):
    p_type, p_flags, p_off, p_vaddr, _, p_filesz, p_memsz, _ = struct.unpack_from('<IIQQQQQQ', data, e_phoff + i * e_phentsize)
    if p_type == 1:
        loads.append((p_flags, p_off, p_vaddr, p_filesz, p_memsz))
    elif p_type == 2:
        dynamic = (p_off, p_filesz)
assert len(loads) == 3 and dynamic
assert loads[0][2] == PAGE
for a, b in zip(loads, loads[1:]):
    assert b[2] == (a[2] + a[4] + PAGE - 1) // PAGE * PAGE, "segments adjacent"

end = loads[-1][2] + loads[-1][4]
image = bytearray((end + PAGE - 1) // PAGE * PAGE)
for _, off, vaddr, filesz, _ in loads:
    image[vaddr:vaddr + filesz] = data[off:off + filesz]

dyn = {}
for i in range(dynamic[1] // 16):
    tag, val = struct.unpack_from('<qQ', data, dynamic[0] + 16 * i)
    if tag == 0:
        break
    dyn[tag] = val
rela, relasz, relaent = dyn.get(7, 0), dyn.get(8, 0), dyn.get(9, 24)
sites = []
for i in range(relasz // relaent):
    r_off, r_info, r_add = struct.unpack_from('<QQq', image, rela + i * relaent)
    assert r_info & 0xffffffff == 3, f"relocation type {r_info & 0xffffffff}"
    struct.pack_into('<Q', image, r_off, r_add)  # ImageBase 0: link address = addend
    sites.append(r_off)

# Base relocations, one block per page.
reloc = bytearray()
pages = {}
for s in sorted(sites):
    pages.setdefault(s & ~0xfff, []).append(s & 0xfff)
for page, offs in sorted(pages.items()):
    entries = [(10 << 12) | o for o in offs]
    if len(entries) % 2:
        entries.append(0)
    reloc += struct.pack('<II', page, 8 + 2 * len(entries)) + struct.pack(f'<{len(entries)}H', *entries)
reloc_rva = len(image)
reloc_raw = bytes(reloc) + b'\0' * (-len(reloc) % PAGE)

names = [b'.text', b'.rdata', b'.data', b'.reloc']
chars = {5: 0x60000020, 4: 0x40000040, 6: 0xC0000040}
sections = []
for (flags, _, vaddr, filesz, memsz), name in zip(loads, names):
    raw = image[vaddr:vaddr + (filesz + PAGE - 1) // PAGE * PAGE]
    sections.append((name, memsz, vaddr, bytes(raw), chars[flags]))
sections.append((b'.reloc', len(reloc), reloc_rva, reloc_raw, 0x42000040))
size_of_image = reloc_rva + len(reloc_raw)

out = bytearray(b'MZ' + b'\0' * 0x3a + struct.pack('<I', 0x40))
out += b'PE\0\0' + struct.pack('<HHIIIHH', 0x5064, len(sections), 0, 0, 0, 240, 0x0022)
code = sum(len(s[3]) for s in sections if s[4] & 0x20)
init = sum(len(s[3]) for s in sections if not s[4] & 0x20)
opt = struct.pack('<HBBIIIII', 0x20B, 0, 0, code, init, 0, e_entry, PAGE)
opt += struct.pack('<QIIHHHHHHIIIIHH', 0, PAGE, PAGE, 0, 0, 0, 0, 0, 0, 0, size_of_image, PAGE, 0, 10, 0x0100)
opt += struct.pack('<QQQQII', 0, 0, 0, 0, 0, 16)
for d in range(16):
    opt += struct.pack('<II', *((reloc_rva, len(reloc)) if d == 5 else (0, 0)))
assert len(opt) == 240
out += opt
file_off = PAGE
table = bytearray()
for name, vsize, rva, raw, ch in sections:
    table += name.ljust(8, b'\0') + struct.pack('<IIIIIIHHI', vsize, rva, len(raw), file_off if raw else 0, 0, 0, 0, 0, ch)
    file_off += len(raw)
out += table
out += b'\0' * (PAGE - len(out))
for _, _, _, raw, _ in sections:
    out += raw
open(sys.argv[2], 'wb').write(out)
print(f"elf2pe64: {len(sections)} sections, {len(sites)} relocations, entry {e_entry:#x}, {len(out)} bytes")
