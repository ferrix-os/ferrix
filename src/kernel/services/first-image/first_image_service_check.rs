//! Exercise the loader without a privileged address space.
extern crate alloc;
use super::*;
use alloc::{vec, vec::Vec};
use core::cell::RefCell;
use ferrix_elf::{PF_R, PT_LOAD};

const PAGE_SIZE: u64 = 4096;
/// A program header: type, flags, offset, address, file size, memory size.
type Header = (u32, u32, u64, u64, u64, u64);

/// Where the check's programs are linked.
const AT: u64 = 0x48_0000;
/// The header sizes this kernel's word width has, and whether it is 64-bit.
const WIDE: bool = cfg!(target_pointer_width = "64");

/// Write `value` in `size` little-endian bytes at `at`.
fn put(file: &mut [u8], at: usize, size: usize, value: u64) {
    let bytes = value.to_le_bytes();
    if let (Some(to), Some(from)) = (file.get_mut(at..at + size), bytes.get(..size)) {
        to.copy_from_slice(from);
    }
}

/// An ELF of this kernel's machine and width: `kind` is `ET_EXEC` or `ET_DYN`.
fn elf(kind: u64, entry: u64, headers: &[Header], size: usize) -> Vec<u8> {
    let (head, phent) = if WIDE { (64, 56) } else { (52, 32) };
    let mut file = vec![0_u8; size.max(head + phent * headers.len())];
    if let Some(start) = file.get_mut(..7) {
        start.copy_from_slice(&[0x7F, b'E', b'L', b'F', if WIDE { 2 } else { 1 }, 1, 1]);
    }
    put(&mut file, 16, 2, kind);
    put(&mut file, 18, 2, u64::from(Space::machine()));
    put(&mut file, 20, 4, 1);
    if WIDE {
        put(&mut file, 24, 8, entry);
        put(&mut file, 32, 8, head as u64);
        put(&mut file, 52, 2, head as u64);
        put(&mut file, 54, 2, phent as u64);
        put(&mut file, 56, 2, headers.len() as u64);
    } else {
        put(&mut file, 24, 4, entry);
        put(&mut file, 28, 4, head as u64);
        put(&mut file, 40, 2, head as u64);
        put(&mut file, 42, 2, phent as u64);
        put(&mut file, 44, 2, headers.len() as u64);
    }
    for (index, h) in headers.iter().enumerate() {
        let at = head + phent * index;
        put(&mut file, at, 4, u64::from(h.0));
        if WIDE {
            put(&mut file, at + 4, 4, u64::from(h.1));
            put(&mut file, at + 8, 8, h.2);
            put(&mut file, at + 16, 8, h.3);
            put(&mut file, at + 24, 8, h.3);
            put(&mut file, at + 32, 8, h.4);
            put(&mut file, at + 40, 8, h.5);
            put(&mut file, at + 48, 8, PAGE_SIZE);
        } else {
            put(&mut file, at + 4, 4, h.2);
            put(&mut file, at + 8, 4, h.3);
            put(&mut file, at + 12, 4, h.3);
            put(&mut file, at + 16, 4, h.4);
            put(&mut file, at + 20, 4, h.5);
            put(&mut file, at + 24, 4, u64::from(h.1));
            put(&mut file, at + 28, 4, PAGE_SIZE);
        }
    }
    file
}

#[derive(Debug, Default)]
struct Space(RefCell<Vec<&'static str>>, Option<&'static str>);

impl Space {
    fn record(&self, step: &'static str) -> Result<(), &'static str> {
        self.0.borrow_mut().push(step);
        if self.1 == Some(step) {
            Err(step)
        } else {
            Ok(())
        }
    }
}

impl ImageTarget for Space {
    type Error = &'static str;
    const PAGE_SIZE: u64 = PAGE_SIZE;
    const USER_END: u64 = 1 << 32;
    fn machine() -> u16 {
        62
    }
    fn map_zeroed(&self, _: u64, _: u64) -> Result<(), Self::Error> {
        self.record("map")
    }
    fn write_image(&self, _: u64, _: &[u8]) -> Result<(), Self::Error> {
        self.record("copy")
    }
    fn protect_image(&self, _: u64, _: u64, _: u32) -> Result<(), Self::Error> {
        self.record("protect")
    }
}

const CODE: Header = (PT_LOAD, PF_R | PF_X, 0, AT, 128, 512);

#[test]
fn rejects_shared_writable_executable_page_before_mapping() {
    let space = Space::default();
    let data = (PT_LOAD, PF_R | PF_W, 512, AT + 512, 16, 512);
    let image = elf(2, AT, &[CODE, data], 4096);
    assert_eq!(
        NativeImage::install(&space, &image, 0),
        Err(Refused::WriteExecute(AT))
    );
    assert!(space.0.borrow().is_empty());
}

#[test]
fn stops_at_the_first_refusal_and_never_uses_the_partial_space_again() {
    let image = elf(2, AT, &[CODE], 4096);
    let steps = ["map", "copy", "protect"];
    for (n, &step) in steps.iter().enumerate() {
        let space = Space(RefCell::default(), Some(step));
        assert_eq!(
            NativeImage::install(&space, &image, 0),
            Err(Refused::Space(step))
        );
        assert_eq!(*space.0.borrow(), steps[..=n]);
    }
    let fresh = Space::default();
    assert_eq!(NativeImage::install(&fresh, &image, 0), Ok(AT));
    assert_eq!(*fresh.0.borrow(), steps);
}

#[test]
fn rejects_bad_machine_interpreter_and_excess_segments_before_mapping() {
    let space = Space::default();
    let mut image = elf(2, AT, &[CODE], 4096);
    put(&mut image, 18, 2, 183);
    assert_eq!(
        NativeImage::install(&space, &image, 0),
        Err(Refused::WrongMachine(183))
    );
    let interp = (PT_INTERP, PF_R, 0, AT, 128, 128);
    let image = elf(2, AT, &[CODE, interp], 4096);
    assert_eq!(
        NativeImage::install(&space, &image, 0),
        Err(Refused::NeedsInterpreter)
    );
    let image = elf(2, AT, &[CODE; MAX_SEGMENTS + 1], 4096);
    assert_eq!(NativeImage::install(&space, &image, 0), Err(Refused::Empty));
    assert!(space.0.borrow().is_empty());
}

#[test]
fn pie_moves_to_base_and_respects_the_user_limit() {
    let image = elf(3, AT, &[CODE], 4096);
    let space = Space::default();
    assert_eq!(
        NativeImage::install(&space, &image, Space::USER_END),
        Err(Refused::NotUser(Space::USER_END))
    );
    assert!(space.0.borrow().is_empty());
    assert_eq!(
        NativeImage::install(&space, &image, PAGE_SIZE),
        Ok(PAGE_SIZE)
    );
}
