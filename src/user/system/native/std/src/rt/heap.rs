//! Reusable power-of-two blocks backed by native VMOs, as in btrfsd.
//! Each allocation is at least a word. We reject over-page alignment,
//! since the kernel only promises page-aligned mappings.
use crate::sync::{Mutex, PoisonError};
use core::alloc::{GlobalAlloc, Layout};
use core::ptr;
use ferrix_rt::{
    Kernel,
    native::{pending::Protection, vmo},
};

const CHUNK: usize = 64 * 1024;
const PAGE: usize = 4096;
const MAX_CLASS: usize = 24;
const MAX_HEAP: usize = 512 * 1024 * 1024;

#[global_allocator]
static HEAP: Heap = Heap(Mutex::new(State {
    free: [0; MAX_CLASS + 1],
    next: 0,
    end: 0,
    mapped: 0,
}));

struct Heap(Mutex<State>);

struct State {
    free: [usize; MAX_CLASS + 1],
    next: usize,
    end: usize,
    mapped: usize,
}

fn class(layout: Layout) -> Option<(usize, usize)> {
    if layout.align() > PAGE {
        return None;
    }
    let bytes = layout
        .size()
        .max(layout.align())
        .max(size_of::<usize>())
        .checked_next_power_of_two()?;
    let class = bytes.trailing_zeros() as usize;
    (class <= MAX_CLASS).then_some((class, bytes))
}

impl State {
    fn allocate(&mut self, index: usize, bytes: usize) -> Option<usize> {
        let head = self.free.get_mut(index)?;
        let at = *head;
        if at != 0 {
            // SAFETY: dealloc stored the previous head here. The allocation
            // remains mapped, aligned to a word and unused while on the list.
            *head = unsafe { (at as *const usize).read() };
            return Some(at);
        }
        let align = bytes.min(PAGE);
        let start = self.next.checked_next_multiple_of(align)?;
        let end = start.checked_add(bytes)?;
        if end <= self.end {
            self.next = end;
            return Some(start);
        }
        let size = CHUNK.max(bytes);
        let mapped = self.mapped.checked_add(size)?;
        if mapped > MAX_HEAP {
            return None;
        }
        let vmo = vmo::create(Kernel, size).ok()?;
        let base = vmo.map(None, size, Protection::ReadWrite, 0).ok()?;
        self.mapped = mapped;
        if bytes < CHUNK {
            self.end = base.checked_add(size)?;
            self.next = base.checked_add(bytes)?;
        }
        Some(base)
    }
}

// SAFETY: The mutex serializes access. The bump cursor never goes backwards
// inside a mapping. A free block is reused only for the same size class,
// and all members of that class satisfy the same alignment. Native maps
// outlive their handles and stay mapped until exit.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some((index, bytes)) = class(layout) else {
            return ptr::null_mut();
        };
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .allocate(index, bytes)
            .unwrap_or_default() as *mut u8
    }

    #[expect(
        clippy::cast_ptr_alignment,
        reason = "every block is sized and aligned to at least a word"
    )]
    unsafe fn dealloc(&self, object: *mut u8, layout: Layout) {
        let Some((index, _)) = class(layout) else {
            return;
        };
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(head) = state.free.get_mut(index) {
            // SAFETY: GlobalAlloc's caller gives us sole access to a block
            // of this class, sized and aligned to hold at least one word.
            unsafe { object.cast::<usize>().write(*head) };
            *head = object as usize;
        }
    }
}
