//! A Linux guest for test-vm-max. Built directly against musl.
use std::fs::OpenOptions;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::ptr::{null_mut, read_volatile, write_volatile};

const PAGE: usize = 4096;
const PRIVATE: i32 = 2;
const SHARED: i32 = 1;
const ANON: i32 = 32;
const RW: i32 = 3;
const READ: i32 = 1;
const DISCARD: i32 = 4;
const MOVE: i32 = 1;
const FIXED: i32 = 2;

unsafe extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
    fn mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
    fn madvise(addr: *mut u8, len: usize, advice: i32) -> i32;
    fn mremap(addr: *mut u8, len: usize, new_len: usize, flags: i32, ...) -> *mut u8;
    fn fork() -> i32;
    fn waitpid(child: i32, status: *mut i32, options: i32) -> i32;
    fn pread(fd: i32, buf: *mut u8, len: usize, off: i64) -> isize;
    fn _exit(status: i32) -> !;
}

fn map(pages: usize, flags: i32, fd: i32) -> *mut u8 {
    // SAFETY: ask for a new mapping, without replacing an existing one.
    let p = unsafe { mmap(null_mut(), pages * PAGE, RW, flags, fd, 0) };
    assert_ne!(
        p as usize,
        usize::MAX,
        "mmap: {}",
        std::io::Error::last_os_error()
    );
    assert!(!p.is_null());
    p
}

/// Race a kernel copy into an anonymous page against discard in the same
/// address space. Only inspect the page after both syscalls have returned.
fn concurrent_discard(fd: i32) {
    use std::sync::Barrier;
    let base = map(3, PRIVATE | ANON, -1);
    // SAFETY: the mapping stays live through the join. The worker discards
    // only the middle page. Neither thread holds Rust references into it.
    unsafe {
        let middle = base.add(PAGE);
        let address = middle as usize;
        write_volatile(base, 71);
        write_volatile(base.add(2 * PAGE), 73);
        let gate = Barrier::new(2);
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                for _ in 0..64 {
                    gate.wait();
                    let rc = madvise(address as *mut u8, PAGE, DISCARD);
                    gate.wait();
                    assert_eq!(rc, 0);
                }
            });
            for _ in 0..64 {
                write_volatile(middle, 91);
                gate.wait();
                let n = pread(fd, middle, 1, 0);
                gate.wait();
                assert_eq!(n, 1);
                assert!(matches!(read_volatile(middle), 0 | 19));
                assert_eq!(read_volatile(base), 71);
                assert_eq!(read_volatile(base.add(2 * PAGE)), 73);
            }
            worker.join().unwrap();
        });
        assert_eq!(madvise(middle, PAGE, DISCARD), 0);
        assert_eq!(read_volatile(middle), 0);
        assert_eq!(munmap(base, 3 * PAGE), 0);
    }
    println!("vm-max concurrent discard and refault ok");
}

fn main() {
    let mut file = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open("/tmp/vm-max")
        .unwrap();
    file.write_all(&[17; PAGE]).unwrap();
    let fd = file.as_raw_fd();
    let private = map(2, PRIVATE | ANON, -1);
    let shared = map(1, SHARED | ANON, -1);
    let shadow = map(1, PRIVATE, fd);
    let backing = map(1, SHARED, fd);
    // SAFETY: the four non-overlapping mappings are live and writable.
    // The child uses only inherited memory and _exit. The parent waits before
    // observing the child's changes. All direct accesses stay on live pages.
    unsafe {
        let second = private.add(PAGE);
        assert_eq!(read_volatile(private), 0);
        write_volatile(private, 11);
        write_volatile(second, 12);
        write_volatile(shared, 13);
        assert_eq!(read_volatile(shadow), 17);
        write_volatile(shadow, 18);
        assert_eq!(read_volatile(backing), 17);
        let child = fork();
        assert!(child >= 0);
        if child == 0 {
            if read_volatile(private) != 11 || read_volatile(shadow) != 18 {
                _exit(1);
            }
            write_volatile(private, 31);
            write_volatile(shadow, 32);
            write_volatile(shared, 33);
            if read_volatile(private) != 31 || read_volatile(shadow) != 32 {
                _exit(2);
            }
            _exit(0);
        }
        let mut status = -1;
        assert_eq!(waitpid(child, &mut status, 0), child);
        assert_eq!(status, 0);
        assert_eq!(read_volatile(private), 11);
        assert_eq!(read_volatile(shadow), 18);
        assert_eq!(read_volatile(shared), 33);
        assert_eq!(read_volatile(backing), 17);
        println!("vm-max fork isolation and shared visibility ok");

        assert_eq!(madvise(private, PAGE, DISCARD), 0);
        assert_eq!(read_volatile(private), 0);
        assert_eq!(read_volatile(second), 12);
        assert_eq!(madvise(shadow, PAGE, DISCARD), 0);
        assert_eq!(read_volatile(shadow), 17);
        write_volatile(backing, 19);
        assert_eq!(read_volatile(shadow), 19);
        println!("vm-max anonymous discard and file refault ok");

        assert_eq!(mprotect(second, PAGE, READ), 0);
        // Only the kernel attempts the refused copy into a protected page.
        assert_eq!(pread(fd, second, 1, 0), -1);
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(14));
        assert_eq!(read_volatile(second), 12);
        assert_eq!(mprotect(second, PAGE, RW), 0);
        assert_eq!(pread(fd, second, 1, 0), 1);
        assert_eq!(read_volatile(second), 19);
        println!("vm-max protection refusal and restore ok");

        let target = map(3, PRIVATE | ANON, -1);
        write_volatile(target, 99);
        // An overlapping fixed move must leave both source pages intact.
        let bad = mremap(private, 2 * PAGE, 2 * PAGE, MOVE | FIXED, second);
        assert_eq!(bad as usize, usize::MAX);
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(22));
        assert_eq!(read_volatile(second), 19);
        let moved = mremap(private, 2 * PAGE, 3 * PAGE, MOVE | FIXED, target);
        assert_eq!(moved, target);
        assert_eq!(read_volatile(moved), 0);
        assert_eq!(read_volatile(moved.add(PAGE)), 19);
        assert_eq!(read_volatile(moved.add(2 * PAGE)), 0);
        assert_eq!(mprotect(private, PAGE, READ), -1);
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(12));
        assert_eq!(munmap(moved, 3 * PAGE), 0);
        assert_eq!(munmap(shared, PAGE), 0);
        assert_eq!(munmap(shadow, PAGE), 0);
        assert_eq!(munmap(backing, PAGE), 0);
        println!("vm-max remap rollback growth and retirement ok");
    }
    concurrent_discard(fd);
    std::fs::remove_file("/tmp/vm-max").unwrap();
    println!("vm-max complete");
}
