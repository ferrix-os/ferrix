//! First-process ELF validation, placement and page permissions.
#![no_std]
#![forbid(unsafe_code)]

use ferrix_elf::{Class, Elf, ElfError, PF_W, PF_X, PT_INTERP, Segment};
use ferrix_kernel_interfaces::{FirstImageLoader, ImageTarget};

/// The linked initial image loader.
#[derive(Debug)]
pub struct NativeImage;

/// The most loadable segments a first image may have; a linker makes four.
const MAX_SEGMENTS: usize = 16;

/// Why an image was not loaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused<E> {
    /// The headers are malformed, or a segment is not inside the image.
    Malformed(ElfError),
    /// Another machine's or word width's.
    WrongMachine(u16),
    /// It names a dynamic linker.
    NeedsInterpreter,
    /// No loadable segment.
    Empty,
    /// Its entry or a segment is outside user space, at this address.
    NotUser(u64),
    /// This page would be writable and executable.
    WriteExecute(u64),
    /// The space refused.
    Space(E),
}

impl<E> From<E> for Refused<E> {
    fn from(error: E) -> Self {
        Refused::Space(error)
    }
}

/// A segment moved by the image's bias, every address in user space.
#[derive(Clone, Copy, Debug)]
struct Moved {
    first: u64,
    last: u64,
    flags: u32,
}

const fn page_down<T: ImageTarget>(address: u64) -> u64 {
    address & !(T::PAGE_SIZE - 1)
}

/// `segment`, moved, refused if any of it is outside user space.
fn moved<T: ImageTarget>(segment: &Segment, bias: u64) -> Result<Moved, Refused<T::Error>> {
    let at = segment.vaddr.wrapping_add(bias);
    let end = at
        .checked_add(segment.memsz)
        .filter(|&end| end <= T::USER_END && at < T::USER_END)
        .ok_or(Refused::NotUser(at))?;
    Ok(Moved {
        first: page_down::<T>(at),
        last: page_down::<T>(end.saturating_add(T::PAGE_SIZE - 1)),
        flags: segment.flags,
    })
}

/// The union of what the segments ask of the page at `page`.
fn flags_of<'a>(page: u64, segments: impl Iterator<Item = &'a Moved>) -> u32 {
    segments
        .filter(|segment| segment.first <= page && page < segment.last)
        .fold(0, |flags, segment| flags | segment.flags)
}

/// Read and judge `image`'s headers: its bias, entry and segments moved.
fn plan<'a, T: ImageTarget>(
    image: &'a [u8],
    base: u64,
    segments: &mut [Option<Moved>; MAX_SEGMENTS],
) -> Result<(Elf<'a>, u64, u64), Refused<T::Error>> {
    let elf = Elf::parse(image).map_err(Refused::Malformed)?;
    let wide = matches!(elf.class(), Class::Elf64);
    if elf.machine() != T::machine() || wide != cfg!(target_pointer_width = "64") {
        return Err(Refused::WrongMachine(elf.machine()));
    }
    elf.validate_segments_within(image.len() as u64)
        .map_err(Refused::Malformed)?;
    if elf.segments().any(|segment| segment.kind == PT_INTERP) {
        return Err(Refused::NeedsInterpreter);
    }
    let (low, _) = elf.load_span(T::PAGE_SIZE).ok_or(Refused::Empty)?;
    let bias = if elf.is_pie() {
        base.wrapping_sub(low)
    } else {
        0
    };
    let entry = elf.entry().wrapping_add(bias);
    if entry >= T::USER_END {
        return Err(Refused::NotUser(entry));
    }
    for (slot, segment) in segments.iter_mut().zip(elf.loadable()) {
        *slot = Some(moved::<T>(&segment, bias)?);
    }
    if elf.loadable().count() > MAX_SEGMENTS {
        return Err(Refused::Empty);
    }
    Ok((elf, bias, entry))
}

/// No page W+X: a page's answer can differ from its neighbour's only at a
/// segment's first or last page, so those are the ones judged.
fn no_page_writes_and_executes<T: ImageTarget>(
    segments: &[Option<Moved>],
) -> Result<(), Refused<T::Error>> {
    for segment in segments.iter().flatten() {
        for at in [segment.first, segment.last.saturating_sub(T::PAGE_SIZE)] {
            let flags = flags_of(at, segments.iter().flatten());
            if flags & PF_W != 0 && flags & PF_X != 0 {
                return Err(Refused::WriteExecute(at));
            }
        }
    }
    Ok(())
}

/// Map every segment's pages writable, each page once. Headers ascend, as ELF
/// asks; ones that do not overlap a region and the space refuses them.
fn map_pages<T: ImageTarget>(
    space: &T,
    segments: &[Option<Moved>],
) -> Result<(), Refused<T::Error>> {
    let mut mapped_to = 0;
    for segment in segments.iter().flatten() {
        let from = segment.first.max(mapped_to);
        if from < segment.last {
            space.map_zeroed(from, segment.last - from)?;
            mapped_to = segment.last;
        }
    }
    Ok(())
}

/// Give every page what its segments ask for, a run of pages that agree at a time.
fn apply_permissions<T: ImageTarget>(
    space: &T,
    segments: &[Option<Moved>],
) -> Result<(), Refused<T::Error>> {
    for segment in segments.iter().flatten() {
        let mut from = segment.first;
        while from < segment.last {
            let flags = flags_of(from, segments.iter().flatten());
            let mut to = from + T::PAGE_SIZE;
            while to < segment.last && flags_of(to, segments.iter().flatten()) == flags {
                to += T::PAGE_SIZE;
            }
            space.protect_image(from, to - from, flags)?;
            from = to;
        }
    }
    Ok(())
}

impl<T: ImageTarget> FirstImageLoader<T> for NativeImage {
    type Refusal = Refused<T::Error>;

    fn install(space: &T, image: &[u8], base: u64) -> Result<u64, Self::Refusal> {
        let mut segments: [Option<Moved>; MAX_SEGMENTS] = [None; MAX_SEGMENTS];
        let (elf, bias, entry) = plan::<T>(image, base, &mut segments)?;
        no_page_writes_and_executes::<T>(&segments)?;
        map_pages(space, &segments)?;
        // The file bytes. `.bss` is already zero.
        for segment in elf.loadable() {
            let bytes = elf_bytes(image, &segment)?;
            space.write_image(segment.vaddr.wrapping_add(bias), bytes)?;
        }
        apply_permissions(space, &segments)?;
        Ok(entry)
    }
}

/// `segment`'s file bytes: inside the image, as `validate_segments_within` said.
fn elf_bytes<'a, E>(image: &'a [u8], segment: &Segment) -> Result<&'a [u8], Refused<E>> {
    let start = usize::try_from(segment.offset).ok();
    let len = usize::try_from(segment.filesz).ok();
    start
        .zip(len)
        .and_then(|(start, len)| image.get(start..start.checked_add(len)?))
        .ok_or(Refused::Malformed(ElfError::SegmentOutOfBounds))
}

#[cfg(test)]
mod first_image_service_check;
