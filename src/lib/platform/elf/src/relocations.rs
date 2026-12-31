//! The relative relocations of a static PIE, which a loader applies and the kernel
//! never does.

use super::*;

impl<'a> Elf<'a> {
    /// Map a link-time virtual address back to the file bytes holding it.
    #[must_use]
    pub fn vaddr_to_bytes(&self, vaddr: u64, len: u64) -> Option<&'a [u8]> {
        for segment in self.segments() {
            if segment.kind != PT_LOAD {
                continue;
            }
            let file_end = segment.vaddr.checked_add(segment.filesz)?;
            if vaddr < segment.vaddr || vaddr.checked_add(len)? > file_end {
                continue;
            }
            let delta = vaddr - segment.vaddr;
            let start = usize::try_from(segment.offset.checked_add(delta)?).ok()?;
            let end = start.checked_add(usize::try_from(len).ok()?)?;
            return self.image.get(start..end);
        }
        None
    }

    /// The relative relocations this image needs, if it is a static PIE.
    ///
    /// Returns an empty iterator for a non-relocatable executable, which is
    /// not an error — it is the common case for the kernel itself.
    ///
    /// An image carries a `RELA` table, a `REL` table, or neither; a static
    /// PIE has one. Should a malformed one name both, the `RELA` table is the
    /// one read, and the iterator's [`Addend`]s say so.
    pub fn relocations(&self) -> Result<Relocations<'a>, ElfError> {
        let Some(dynamic) = self.segments().find(|segment| segment.kind == PT_DYNAMIC) else {
            return Ok(Relocations::EMPTY);
        };
        let table = dynamic.data(self.image)?;
        let class = self.header.class;
        let step = class.dyn_size();

        let mut rela = Table::default();
        let mut rel = Table::default();
        for index in 0..(table.len() / step) {
            let base = index * step;
            let (tag, value) = match class {
                Class::Elf32 => (
                    i64::from(u32_at(table, base).ok_or(ElfError::SegmentOutOfBounds)? as i32),
                    u64::from(u32_at(table, base + 4).ok_or(ElfError::SegmentOutOfBounds)?),
                ),
                Class::Elf64 => (
                    u64_at(table, base).ok_or(ElfError::SegmentOutOfBounds)? as i64,
                    u64_at(table, base + 8).ok_or(ElfError::SegmentOutOfBounds)?,
                ),
            };
            match tag {
                DT_NULL => break,
                DT_RELA => rela.addr = value,
                DT_RELASZ => rela.size = value,
                DT_RELAENT => rela.entsize = value,
                DT_REL => rel.addr = value,
                DT_RELSZ => rel.size = value,
                DT_RELENT => rel.entsize = value,
                _ => {}
            }
        }

        let (found, explicit) = if rela.addr != 0 {
            (rela, true)
        } else {
            (rel, false)
        };
        // An absent entry size means the format's own, which is what every
        // linker writes anyway.
        let minimum = class.relocation_size(explicit) as u64;
        let entsize = if found.entsize == 0 {
            minimum
        } else {
            found.entsize
        };
        if found.addr == 0 || found.size == 0 || entsize < minimum {
            return Ok(Relocations::EMPTY);
        }

        let expected = relative_type(self.header.machine)?;

        // DT_RELA and DT_REL are link-time addresses; find the file bytes
        // behind them.
        let bytes = self
            .vaddr_to_bytes(found.addr, found.size)
            .ok_or(ElfError::SegmentOutOfBounds)?;

        Ok(Relocations {
            bytes,
            class,
            explicit,
            entsize: usize::try_from(entsize).map_err(|_| ElfError::SegmentOutOfBounds)?,
            offset: 0,
            expected,
        })
    }
}

/// The relative relocation's type on `machine`, the only type a static PIE
/// holds.
///
/// # Errors
///
/// [`ElfError::BadMachine`] for a machine with none here.
const fn relative_type(machine: u16) -> Result<u32, ElfError> {
    match machine {
        EM_X86_64 => Ok(R_X86_64_RELATIVE),
        EM_AARCH64 => Ok(R_AARCH64_RELATIVE),
        EM_ARM => Ok(R_ARM_RELATIVE),
        EM_RISCV => Ok(R_RISCV_RELATIVE),
        other => Err(ElfError::BadMachine(other)),
    }
}

/// One relocation table as the dynamic section describes it.
#[derive(Clone, Copy, Default, Debug)]
struct Table {
    addr: u64,
    size: u64,
    entsize: u64,
}

/// Where a relocation's addend comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Addend {
    /// A `RELA` entry: the addend is in the entry itself.
    Explicit(i64),
    /// A `REL` entry: the addend is the word stored at the target, which the
    /// linker wrote there and the loader has to read before overwriting it.
    InPlace,
}

/// One `R_*_RELATIVE` relocation: store `bias + addend` at `bias + offset`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Relocation {
    /// Link-time address of the word to patch.
    pub offset: u64,
    /// The value to add the load bias to, or where to find it.
    pub addend: Addend,
}

impl Relocation {
    /// The link-time address to patch, given a load bias.
    #[must_use]
    pub const fn target(&self, bias: u64) -> u64 {
        self.offset.wrapping_add(bias)
    }

    /// The value to store, given a load bias and `stored`, the word the
    /// target held before relocation.
    ///
    /// `stored` is only read for an [`Addend::InPlace`] entry; for an
    /// explicit one it is ignored, because reading it would be treating a
    /// `RELA` image's placeholder as though it meant something.
    #[must_use]
    pub const fn value(&self, bias: u64, stored: u64) -> u64 {
        let addend = match self.addend {
            Addend::Explicit(addend) => addend as u64,
            Addend::InPlace => stored,
        };
        bias.wrapping_add(addend)
    }
}

/// Iterator over an image's relative relocations.
///
/// Yields an error rather than stopping if it meets a relocation type this
/// loader cannot resolve: silently skipping one would produce an image that
/// runs until it follows the pointer that was never patched.
#[derive(Clone, Copy, Debug)]
pub struct Relocations<'a> {
    bytes: &'a [u8],
    class: Class,
    explicit: bool,
    entsize: usize,
    offset: usize,
    expected: u32,
}

impl Relocations<'_> {
    const EMPTY: Relocations<'static> = Relocations {
        bytes: &[],
        class: Class::Elf64,
        explicit: true,
        entsize: RELA_SIZE,
        offset: 0,
        expected: 0,
    };
}

impl Iterator for Relocations<'_> {
    type Item = Result<Relocation, ElfError>;

    fn next(&mut self) -> Option<Result<Relocation, ElfError>> {
        loop {
            let base = self.offset;
            let size = self.class.relocation_size(self.explicit);
            if base.checked_add(size)? > self.bytes.len() {
                return None;
            }
            self.offset = self.offset.checked_add(self.entsize)?;

            let offset = word_at(self.class, self.bytes, base)?;
            // The type is the low 32 bits of an ELF64 `r_info` and the low 8
            // of an ELF32 one; the rest is a symbol index, which a relative
            // relocation does not use.
            let (kind, addend) = match self.class {
                Class::Elf32 => {
                    let info = u32_at(self.bytes, base + 4)?;
                    let addend = if self.explicit {
                        Addend::Explicit(i64::from(u32_at(self.bytes, base + 8)? as i32))
                    } else {
                        Addend::InPlace
                    };
                    (info & 0xFF, addend)
                }
                Class::Elf64 => {
                    let info = u64_at(self.bytes, base + 8)?;
                    let addend = if self.explicit {
                        Addend::Explicit(u64_at(self.bytes, base + 16)? as i64)
                    } else {
                        Addend::InPlace
                    };
                    (info as u32, addend)
                }
            };

            if kind == 0 {
                continue; // R_*_NONE, which is padding rather than work.
            }
            if kind != self.expected {
                return Some(Err(ElfError::UnsupportedRelocation(kind)));
            }
            return Some(Ok(Relocation { offset, addend }));
        }
    }
}
