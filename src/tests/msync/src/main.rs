//! The guest half of `cargo xtask test-msync`, run as init on two boots of one disk.
//!
//! On a disk with no [`PATH`] (boot 1): a file of [`PAGES`] pages is written, synced, mapped
//! shared, written through the mapping and `msync(MS_SYNC)`ed, and `msync: synced` is printed, at
//! which the host cuts the power. On a disk with one (boot 2): every word is read back:
//! `msync: survived`, or `msync: lost <page>` at the first page the mapping's write did not reach
//! the disk for.
//!
//! Before that, boot 1 does the same to [`FULL_PATH`] on a disk with room for part of it: that
//! `msync` must fail, and once the disk has room a second one must write what the first could
//! not. A page the first took for written is one the second does not send, and boot 2 finds it
//! lost.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::io::AsRawFd as _;
use std::process::ExitCode;

/// The file's pages.
const PAGES: usize = 64;
/// A page.
const PAGE: usize = 4096;
/// Every word after the mapping's write: its page's index over this.
const MAGIC: u64 = 0x4d53_594e;
/// What the file holds before it.
const BEFORE: u8 = 0x5a;
/// The file, on the writable disk the kernel mounts at stage 12.
const PATH: &str = "/mnt-rw/msync-test";
/// The file the disk has too little room for, and its pages.
const FULL_PATH: &str = "/mnt-rw/msync-full";
const FULL_PAGES: usize = 256;
/// What fills the disk, and how many pages are taken from it again: room for a part of
/// [`FULL_PATH`] that ends inside a run of 32 pages.
const FILLER: &str = "/mnt-rw/msync-filler";
const ROOM: u64 = 45;

fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
    let _ = std::io::stdout().flush();
}

/// What page `page` holds in each word once written through the mapping.
fn word(page: usize) -> u64 {
    MAGIC | ((page as u64) << 32)
}

/// Create `path`.
fn create(path: &str) -> Result<File, &'static str> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            say(&format!("msync: create {path} {error}"));
            "create"
        })
}

/// A shared mapping of a file's first pages, for as long as the program runs.
struct Mapped {
    at: *mut libc::c_void,
    pages: usize,
}

impl Mapped {
    fn new(file: &File, pages: usize) -> Result<Mapped, &'static str> {
        // SAFETY: a fresh shared mapping of a file of this length, at no fixed address.
        let at = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                pages * PAGE,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if at == libc::MAP_FAILED {
            return Err("mmap");
        }
        Ok(Mapped { at, pages })
    }

    /// Write every word of it.
    fn write(&self) {
        let words = self.at.cast::<u64>();
        for page in 0..self.pages {
            for at in 0..PAGE / 8 {
                // SAFETY: inside the mapping, which is writable and aligned to a page.
                unsafe { words.add(page * (PAGE / 8) + at).write_volatile(word(page)) };
            }
        }
    }

    /// `msync(MS_SYNC)` all of it.
    fn sync(&self) -> std::io::Result<()> {
        // SAFETY: the whole of the mapping.
        match unsafe { libc::msync(self.at, self.pages * PAGE, libc::MS_SYNC) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        }
    }
}

/// Commit what the volumes hold.
fn sync_all() {
    // SAFETY: no arguments.
    unsafe { libc::sync() };
}

/// Write to `file` in pieces of `piece` until the disk has no room for one: how much.
fn fill(file: &mut File, piece: usize) -> Result<u64, &'static str> {
    let bytes = vec![BEFORE; piece];
    let mut wrote = 0;
    loop {
        match file.write(&bytes) {
            Ok(0) => return Ok(wrote),
            Ok(some) => wrote += some as u64,
            Err(error) if error.kind() == ErrorKind::StorageFull => return Ok(wrote),
            Err(error) => {
                say(&format!("msync: filler {error}"));
                return Err("filler");
            }
        }
    }
}

/// Map a file with no room on the disk for all of it, write it, and sync it twice.
fn on_a_full_disk() -> Result<(), &'static str> {
    let file = create(FULL_PATH)?;
    file.set_len((FULL_PAGES * PAGE) as u64)
        .map_err(|_| "set_len")?;
    let mapped = Mapped::new(&file, FULL_PAGES)?;
    let mut filler = create(FILLER)?;
    let filled = fill(&mut filler, 1 << 20)? + fill(&mut filler, PAGE)?;
    filler
        .set_len(filled.saturating_sub(ROOM * PAGE as u64))
        .map_err(|_| "cut the filler")?;
    filler.sync_all().map_err(|_| "sync the filler")?;
    say(&format!("msync: filled {filled} bytes and gave back {ROOM} pages"));
    mapped.write();
    match mapped.sync() {
        Err(error) if error.kind() == ErrorKind::StorageFull => {}
        Err(error) => {
            say(&format!("msync: on a full disk {error}"));
            return Err("the wrong error of a full disk");
        }
        Ok(()) => return Err("a full disk took it all"),
    }
    drop(filler);
    std::fs::remove_file(FILLER).map_err(|_| "remove the filler")?;
    sync_all();
    mapped.sync().map_err(|_| "msync once there was room")?;
    say("msync: a full disk said so, and took the rest later");
    Ok(())
}

/// Write it, map it, msync it.
fn first_boot() -> Result<(), &'static str> {
    on_a_full_disk()?;
    let mut file = create(PATH)?;
    file.write_all(&[BEFORE; PAGES * PAGE])
        .map_err(|_| "write")?;
    file.sync_all().map_err(|_| "fsync")?;
    sync_all();
    let mapped = Mapped::new(&file, PAGES)?;
    mapped.write();
    mapped.sync().map_err(|_| "msync")?;
    say("msync: synced");
    Ok(())
}

/// The first page of `path` that does not hold what was written.
fn first_lost(path: &str, pages: usize) -> Result<Option<usize>, &'static str> {
    let mut file = File::open(path).map_err(|_| "open")?;
    let mut bytes = vec![0_u8; pages * PAGE];
    file.read_exact(&mut bytes).map_err(|_| "read")?;
    Ok(bytes.chunks_exact(PAGE).enumerate().position(|(page, chunk)| {
        let want = word(page).to_ne_bytes();
        chunk.chunks_exact(8).any(|word| word != want)
    }))
}

/// Read it back.
fn second_boot() -> Result<(), &'static str> {
    for (path, pages) in [(FULL_PATH, FULL_PAGES), (PATH, PAGES)] {
        if let Some(page) = first_lost(path, pages)? {
            say(&format!("msync: lost {page} of {path}"));
            return Ok(());
        }
    }
    say("msync: survived");
    Ok(())
}

fn main() -> ExitCode {
    say("msync: started");
    let seen = std::fs::metadata(PATH);
    say(&format!(
        "msync: {PATH} {:?}",
        seen.as_ref().map(std::fs::Metadata::len)
    ));
    let done = if seen.is_ok() {
        second_boot()
    } else {
        first_boot()
    };
    if let Err(what) = done {
        say(&format!("msync: FAILED {what}"));
        return ExitCode::FAILURE;
    }
    // Held here: init ending ends the machine, and boot 1 is ended by its power.
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}
