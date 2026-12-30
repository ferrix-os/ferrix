//! A shrink of the dentry cache gives back with nothing left to allocate (the
//! kernel's finding F-167).
//!
//! An integration test, so that it can install a global allocator that refuses:
//! the crate itself forbids `unsafe`, and implementing `GlobalAlloc` is.

#![allow(missing_docs, reason = "a test crate")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::any::Any;
use std::cell::Cell;
use std::sync::Arc;

use ferrix_cpio as _;
use ferrix_errno as _;
use ferrix_fallible as _;
use ferrix_kmem as _;
use ferrix_linux_abi as _;
use ferrix_sync::SpinParker;
use ferrix_vfs::tmpfs::{HeapStorage, Tmpfs};
use ferrix_vfs::{
    Clock, Context, Errno, FileSystem, FileType, Inode, Metadata, Namespace, NewNode, OpenFlags,
    Timespec,
};

std::thread_local! {
    /// Whether this thread's allocations are refused.
    static REFUSING: Cell<bool> = const { Cell::new(false) };
    /// How many were.
    static REFUSED: Cell<usize> = const { Cell::new(0) };
}

/// The system allocator, refusing this thread's allocations on request.
struct Refusing;

// SAFETY: every allocation is `System`'s, passed through unchanged, or null.
unsafe impl GlobalAlloc for Refusing {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if REFUSING.try_with(Cell::get).unwrap_or(false) {
            let _ = REFUSED.try_with(|count| count.set(count.get() + 1));
            return std::ptr::null_mut();
        }
        // SAFETY: forwarded with the caller's layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: `pointer` came from `System.alloc` with `layout`.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Refusing = Refusing;

/// What `body` answers with this thread's allocations refused, and how many were.
fn with_no_heap<T>(body: impl FnOnce() -> T) -> (T, usize) {
    REFUSED.with(|count| count.set(0));
    REFUSING.with(|on| on.set(true));
    let answer = body();
    REFUSING.with(|on| on.set(false));
    (answer, REFUSED.with(Cell::get))
}

/// A clock that stands still.
#[derive(Debug)]
struct Still;

impl Clock for Still {
    fn now(&self) -> Timespec {
        Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        }
    }
}

/// An empty memory filesystem.
fn memory() -> Arc<dyn FileSystem> {
    Tmpfs::for_kernel(
        1,
        Arc::new(Still),
        Arc::new(HeapStorage::new(1 << 30)),
        0o755,
    )
}

/// An empty namespace over one.
fn fresh() -> (Namespace, Context) {
    let ns = Namespace::new(memory(), Arc::new(SpinParker));
    let ctx = ns.context();
    (ns, ctx)
}

const RW_CREATE: OpenFlags = OpenFlags {
    read: true,
    write: true,
    create: true,
    exclusive: false,
    truncate: false,
    append: false,
    directory: false,
    nofollow: false,
    path: false,
    nonblock: false,
};

/// Looks up `count` names that are not there, each of which leaves a dentry.
fn miss(ns: &Namespace, ctx: &Context, count: usize) {
    for at in 0..count {
        let found = ns.resolve(ctx, None, format!("/miss{at}").as_bytes(), true);
        assert!(found.is_err(), "/miss{at} is there");
    }
}

#[test]
fn a_shrink_gives_dentries_back_with_nothing_left_to_allocate() {
    let (ns, ctx) = fresh();
    // More than one round's.
    miss(&ns, &ctx, 40);
    let (given, _) = with_no_heap(|| ns.shrink(&|_| true, u64::MAX));
    assert!(given > 0, "a shrink with no heap gave nothing back");
    // The same names again, given back with heap to be had: as many bytes.
    miss(&ns, &ctx, 40);
    assert_eq!(ns.shrink(&|_| true, u64::MAX), given);
    // And part by part, never more than is asked but for the last dentry.
    miss(&ns, &ctx, 40);
    let (part, _) = with_no_heap(|| ns.shrink(&|_| true, 1));
    assert!(part > 0 && part < given, "gave {part} of {given}");
}

/// A memory filesystem's inode whose files say they hold cached pages, as a disk's
/// do once read: the dentry cache keeps such a file's dentry past its bound.
#[derive(Debug)]
struct Paged(Arc<dyn Inode>);

impl Inode for Paged {
    fn metadata(&self) -> Metadata {
        self.0.metadata()
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        self.0.read_at(offset, buf)
    }

    fn write_at(&self, offset: u64, data: &[u8], append: bool) -> Result<(usize, u64), Errno> {
        self.0.write_at(offset, data, append)
    }

    fn lookup(&self, name: &[u8]) -> Result<Arc<dyn Inode>, Errno> {
        let found = self.0.lookup(name)?;
        Ok(Arc::new(Paged(found)))
    }

    fn create(
        &self,
        name: &[u8],
        node: NewNode<'_>,
        permissions: u32,
    ) -> Result<Arc<dyn Inode>, Errno> {
        let made = self.0.create(name, node, permissions)?;
        Ok(Arc::new(Paged(made)))
    }

    fn holds_cached_pages(&self) -> bool {
        self.0.metadata().kind == FileType::Regular
    }
}

/// The filesystem of [`Paged`] inodes.
#[derive(Debug)]
struct PagedFs(Arc<Paged>);

impl FileSystem for PagedFs {
    fn root(&self) -> Arc<dyn Inode> {
        Arc::clone(&self.0) as Arc<dyn Inode>
    }

    fn name(&self) -> &'static str {
        "paged"
    }

    fn device(&self) -> u64 {
        1
    }
}

#[test]
fn a_shrink_with_no_heap_lets_go_of_a_dentry_it_has_no_room_to_keep() {
    let root = Paged(memory().root());
    let ns = Namespace::new(Arc::new(PagedFs(Arc::new(root))), Arc::new(SpinParker));
    let ctx = ns.context();
    let open = |at: usize| {
        let path = format!("/file{at}");
        ns.open(&ctx, None, path.as_bytes(), &RW_CREATE, 0o644)
            .unwrap()
    };
    for at in 0..12 {
        assert_eq!(open(at).write(b"pages"), Ok(5));
    }
    let before = ns.kept_refused();
    let (given, refused) = with_no_heap(|| ns.shrink(&|_| true, u64::MAX));
    // Their files hold pages, so they would be kept, and there is no room to.
    assert!(refused > 0, "nothing was refused: no dentry was to be kept");
    assert!(
        ns.kept_refused() > before,
        "a dentry let go of is not counted"
    );
    assert!(given > 0, "a shrink with no heap gave nothing back");
    // What it let go of is found again, with what was written.
    for at in 0..12 {
        let mut read = [0_u8; 5];
        assert_eq!(open(at).read(&mut read), Ok(5));
        assert_eq!(&read, b"pages");
    }
}
