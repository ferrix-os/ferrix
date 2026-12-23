//! A disk filesystem's rows, timed: run as init by `cargo xtask bench-io`
//! over a volume it made and mounted at `/data` (`docs/microkernel/BTRFSD.md`).
//!
//! `bench-rows` times one page's miss. What a served volume costs beside a
//! kernel's shows in the rows it has none of: a stream, many small files, a
//! writeback. Each row is one pass over work a boot can do once, printed as
//! `IO row name=<what> ns_per_op=<n> ops=<n>` with, for a stream,
//! `mib_per_s=<n>`; then `IO mem at=<where> free_kib= available_kib=
//! cached_kib=` after each stage, and `IO done`. `IO error <what>: <why>`
//! and status 1 on a failure, wrong bytes included.
//!
//! * `read-cold-stream`: `/data/stream` read 128 KiB at a time, its first
//!   read in this boot, and its bytes summed against `/data/stream.sum`.
//! * `read-warm-stream`: the same again, from the page cache.
//! * `stat-cold`: `stat` of every file of `/data/many`, none looked up before.
//! * `open-read-cold`: each of those opened, read whole and closed.
//! * `readdir`: that directory listed.
//! * `write-stream`: a new file written 128 KiB at a time; `write-stream-sync`
//!   beside it with the `fsync` at its end.
//! * `write-4k`: that file overwritten 4 KiB at a time, in order.
//! * `msync-shared`: a shared mapping of it dirtied a byte a page, `msync`ed.
//! * `create-small`: new files of 4 KiB, each made, written and closed.
//! * `rename-small`, `unlink-small`: those renamed, then removed.
//! * `sync`: `sync(2)` after them.

use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::os::fd::AsRawFd as _;
use std::time::Instant;

/// One read or write of a stream.
const PIECE: usize = 128 * 1024;
/// The bytes the write rows write.
const WRITTEN: usize = 64 * 1024 * 1024;
/// The files the small-file rows make.
const SMALL: usize = 1000;
/// A page.
const PAGE: usize = 4096;
/// A mebibyte.
const MIB: u128 = 1024 * 1024;

/// A failure: its line, and the status 1.
fn fail(what: &str, why: &dyn core::fmt::Display) -> ! {
    println!("IO error {what}: {why}");
    let _ = std::io::stdout().flush();
    std::process::exit(1)
}

/// `result`'s value, or the failure `what`.
fn need<T, E: core::fmt::Display>(what: &str, result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(why) => fail(what, &why),
    }
}

/// A row's line: `ops` operations, and `bytes` for a stream, since `start`.
fn row(name: &str, start: Instant, ops: usize, bytes: usize) {
    let ns = start.elapsed().as_nanos().max(1);
    let per_op = ns / (ops.max(1) as u128);
    if bytes == 0 {
        println!("IO row name={name} ns_per_op={per_op} ops={ops}");
    } else {
        let rate = (bytes as u128) * 1_000_000_000 / ns / MIB;
        println!("IO row name={name} ns_per_op={per_op} ops={ops} mib_per_s={rate}");
    }
    let _ = std::io::stdout().flush();
}

/// The memory line: what `/proc/meminfo` says at `at`.
fn memory(at: &str) {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let field = |name: &str| {
        text.lines()
            .find(|line| line.starts_with(name))
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("?")
            .to_owned()
    };
    println!(
        "IO mem at={at} free_kib={} available_kib={} cached_kib={}",
        field("MemFree:"),
        field("MemAvailable:"),
        field("Cached:")
    );
}

/// The sum the volume's maker wrote beside the stream: its little-endian
/// words added, wrapping. Every stream is whole words.
fn sum(bytes: &[u8]) -> u64 {
    let (words, _) = bytes.as_chunks::<8>();
    words
        .iter()
        .fold(0, |sum, word| sum.wrapping_add(u64::from_le_bytes(*word)))
}

/// `/data/stream` read once, timed as `name`; the reads alone are timed.
fn stream(name: &str, expected: u64) {
    let mut file = need("open stream", File::open("/data/stream"));
    let mut piece = vec![0_u8; PIECE];
    let (mut bytes, mut reads, mut found) = (0_usize, 0_usize, 0_u64);
    let mut spent = std::time::Duration::ZERO;
    let mut each = Vec::new();
    loop {
        let start = Instant::now();
        let got = need("read stream", file.read(&mut piece));
        let took = start.elapsed();
        spent += took;
        each.push(took.as_micros());
        if got == 0 {
            break;
        }
        found = found.wrapping_add(sum(piece.get(..got).unwrap_or(&[])));
        bytes += got;
        reads += 1;
    }
    if found != expected {
        fail(name, &format!("the bytes add to {found}, not {expected}"));
    }
    let ns = spent.as_nanos().max(1);
    println!(
        "IO row name={name} ns_per_op={} ops={reads} mib_per_s={}",
        ns / (reads.max(1) as u128),
        (bytes as u128) * 1_000_000_000 / ns / MIB
    );
    // Where a mean hides it: a few long waits, or every read slow.
    each.sort_unstable();
    let at = |of: usize| {
        each.get(each.len().saturating_sub(1) * of / 1000)
            .copied()
            .unwrap_or(0)
    };
    println!(
        "IO spread name={name} p10_us={} p50_us={} p90_us={} p99_us={} p999_us={} most_us={}",
        at(100),
        at(500),
        at(900),
        at(990),
        at(999),
        at(1000)
    );
}

/// The rows that read what the volume came with.
fn reads() {
    let expected = need(
        "read stream.sum",
        fs::read_to_string("/data/stream.sum")
            .map_err(|why| why.to_string())
            .and_then(|text| text.trim().parse::<u64>().map_err(|why| why.to_string())),
    );
    stream("read-cold-stream", expected);
    memory("read-cold");
    stream("read-warm-stream", expected);

    let start = Instant::now();
    let names: Vec<_> = need("readdir", fs::read_dir("/data/many"))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    row("readdir", start, names.len(), 0);

    let start = Instant::now();
    for name in &names {
        let _ = need("stat", fs::metadata(name));
    }
    row("stat-cold", start, names.len(), 0);

    let start = Instant::now();
    let mut held = Vec::with_capacity(PAGE);
    for name in &names {
        held.clear();
        let mut file = need("open small", File::open(name));
        let _ = need("read small", file.read_to_end(&mut held));
    }
    row("open-read-cold", start, names.len(), 0);
    memory("many");
}

/// Byte `at` of what the write rows write, so that a page in the wrong place
/// is seen.
fn pattern(page: usize, seed: u64) -> [u8; 8] {
    (page as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(seed)
        .to_le_bytes()
}

/// Mark every page of `piece`, which begins at page `first` of its file.
fn mark(piece: &mut [u8], first: usize, seed: u64) {
    for (index, page) in piece.chunks_mut(PAGE).enumerate() {
        if let Some(head) = page.get_mut(..8) {
            head.copy_from_slice(&pattern(first + index, seed));
        }
    }
}

/// The file holds what was marked with `seed`, by reading.
fn check(file: &mut File, seed: u64, what: &str) {
    let mut piece = vec![0_u8; PIECE];
    let _ = need(what, file.seek(SeekFrom::Start(0)));
    for first in (0..WRITTEN / PAGE).step_by(PIECE / PAGE) {
        need(what, file.read_exact(&mut piece));
        for (index, page) in piece.chunks(PAGE).enumerate() {
            if page.get(..8) != Some(&pattern(first + index, seed)[..]) {
                fail(what, &format!("page {} reads wrong", first + index));
            }
        }
    }
}

/// The rows that write one large file.
fn writes() {
    let mut file = need(
        "create written",
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open("/data/written"),
    );
    let mut piece = vec![0_u8; PIECE];
    for (index, byte) in piece.iter_mut().enumerate() {
        *byte = (index.wrapping_mul(31) >> 3) as u8;
    }
    let start = Instant::now();
    for first in (0..WRITTEN / PAGE).step_by(PIECE / PAGE) {
        mark(&mut piece, first, 1);
        need("write stream", file.write_all(&piece));
    }
    row("write-stream", start, WRITTEN / PIECE, WRITTEN);
    need("fsync", file.sync_all());
    row("write-stream-sync", start, WRITTEN / PIECE, WRITTEN);
    memory("written");
    check(&mut file, 1, "written back");

    let _ = need("seek", file.seek(SeekFrom::Start(0)));
    let mut page = vec![7_u8; PAGE];
    let start = Instant::now();
    for index in 0..WRITTEN / PAGE {
        mark(&mut page, index, 2);
        need("write 4k", file.write_all(&page));
    }
    row("write-4k", start, WRITTEN / PAGE, WRITTEN);
    need("fsync", file.sync_all());
    check(&mut file, 2, "overwritten");

    // SAFETY: a shared mapping of a file this program alone writes.
    let at = unsafe {
        libc::mmap(
            core::ptr::null_mut(),
            WRITTEN,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            file.as_raw_fd(),
            0,
        )
    };
    if at == libc::MAP_FAILED {
        fail("mmap", &std::io::Error::last_os_error());
    }
    // SAFETY: the mapping made above, `WRITTEN` bytes, unmapped after the last use.
    let mapped = unsafe { core::slice::from_raw_parts_mut(at.cast::<u8>(), WRITTEN) };
    mark(mapped, 0, 3);
    let start = Instant::now();
    // SAFETY: the same mapping.
    if unsafe { libc::msync(at, WRITTEN, libc::MS_SYNC) } != 0 {
        fail("msync", &std::io::Error::last_os_error());
    }
    row("msync-shared", start, WRITTEN / PAGE, WRITTEN);
    // SAFETY: as above; `mapped` is not used again.
    let _ = unsafe { libc::munmap(at, WRITTEN) };
    check(&mut file, 3, "mapped");
    memory("msynced");
}

/// The rows over many new files.
fn small() {
    need("mkdir", fs::create_dir("/data/small"));
    let page = vec![9_u8; PAGE];
    let start = Instant::now();
    for index in 0..SMALL {
        let mut file = need("create", File::create(format!("/data/small/f{index}")));
        need("write", file.write_all(&page));
    }
    row("create-small", start, SMALL, 0);
    let start = Instant::now();
    for index in 0..SMALL {
        need(
            "rename",
            fs::rename(
                format!("/data/small/f{index}"),
                format!("/data/small/g{index}"),
            ),
        );
    }
    row("rename-small", start, SMALL, 0);
    let start = Instant::now();
    // SAFETY: no arguments.
    unsafe { libc::sync() };
    row("sync", start, 1, 0);
    let start = Instant::now();
    for index in 0..SMALL {
        need("unlink", fs::remove_file(format!("/data/small/g{index}")));
    }
    row("unlink-small", start, SMALL, 0);
    need("rmdir", fs::remove_dir("/data/small"));
}

fn main() {
    println!("IO start");
    memory("start");
    reads();
    writes();
    small();
    memory("end");
    println!("IO done");
    let _ = std::io::stdout().flush();
}
